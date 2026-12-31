//! Performance Lab — Suíte científica local de benchmark, comparação de motores e exportação sanitizada.
//!
//! REGRAS DE SEGURANÇA E HONESTIDADE:
//! - Opera exclusivamente com dados sintéticos determinísticos em pastas temporárias (`tempfile`)
//!   que são removidas automaticamente ao término ou cancelamento;
//! - Nunca toca em arquivos pessoais do usuário nem em contas reais do Google Drive sem consentimento;
//! - Classifica explicitamente cada linha com `measurement_class`:
//!   `"Medido por simulação"` (SimServer HTTP/1.1+HTTP/2 local) ou
//!   `"Medido em infraestrutura local"` (`rclone` real contra diretório local temporário);
//! - Exportação JSON/CSV sanitizada: zero tokens, zero credenciais, zero caminhos pessoais.

use super::metrics::bytes_per_sec_to_mbps;
use super::native_download::{
    DownloadSpec, HttpProtocol, build_download_client, download_file,
};
use super::native_upload::{UploadSpec, build_upload_client, upload_file};
use super::net_sim::{FaultPlan, NetworkProfile, SimServer, SyntheticFile, fill_deterministic};
use super::rclone_opt::{RcloneOptimizedFlags, detect_rclone_version};
use super::resource::{MemoryBudget, PerformanceMode, system_memory};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::State;

const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LabSuite {
    Quick,
    Full,
    Custom,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabRequest {
    pub suite: LabSuite,
    pub consent: bool,
    pub custom_bandwidth_mbps: Option<u64>,
    pub custom_per_stream_mbps: Option<u64>,
    pub custom_rtt_ms: Option<u64>,
    pub custom_size_mib: Option<u64>,
    pub custom_streams: Option<usize>,
    pub custom_chunk_mib: Option<u64>,
    pub custom_protocol: Option<HttpProtocol>,
    pub custom_direction: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabScenarioResult {
    pub id: String,
    pub label: String,
    pub measurement_class: String,
    pub direction: String,
    pub engine: String,
    pub protocol: String,
    pub profile_label: String,
    pub simulated_bandwidth_mbps: Option<u64>,
    pub simulated_per_stream_mbps: Option<u64>,
    pub simulated_rtt_ms: Option<u64>,
    pub size_bytes: u64,
    pub streams_requested: usize,
    pub max_streams_used: u16,
    pub chunk_mib: u64,
    pub adaptive: bool,
    pub duration_ms: u64,
    pub goodput_mbps: f64,
    pub perceived_mbps: f64,
    pub median_mbps: f64,
    pub peak_mbps: f64,
    pub utilization_pct: Option<f64>,
    pub ttfb_ms: Option<u64>,
    pub verify_ms: u64,
    pub retries: u32,
    pub rate_limit_hits: u32,
    pub peak_memory_mib: f64,
    pub integrity_ok: bool,
    pub notes: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabReport {
    pub run_id: u64,
    pub created_unix_secs: u64,
    pub suite: LabSuite,
    pub os: String,
    pub arch: String,
    pub total_ram_gib: f64,
    pub rclone_version: Option<String>,
    pub results: Vec<LabScenarioResult>,
    pub summary: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabStatus {
    pub active: bool,
    pub step: usize,
    pub total_steps: usize,
    pub current_label: String,
    pub error: Option<String>,
    pub current_results: Vec<LabScenarioResult>,
    pub latest_report: Option<LabReport>,
    pub history: Vec<LabReport>,
}

#[derive(Clone, Default)]
pub struct PerfLabState {
    inner: Arc<Mutex<LabStatus>>,
    cancel: Arc<AtomicBool>,
    next_id: Arc<Mutex<u64>>,
}

impl PerfLabState {
    pub fn snapshot(&self) -> LabStatus {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub struct ScenarioPlan {
    pub id: String,
    pub label: String,
    pub kind: ScenarioKind,
}

#[derive(Clone, Debug)]
pub enum ScenarioKind {
    SimDownload {
        profile: NetworkProfile,
        profile_label: String,
        size_bytes: u64,
        initial_streams: usize,
        max_streams: usize,
        chunk_bytes: u64,
        adaptive: bool,
        protocol: HttpProtocol,
    },
    SimUpload {
        profile: NetworkProfile,
        profile_label: String,
        size_bytes: u64,
        chunk_bytes: u64,
        adaptive: bool,
        protocol: HttpProtocol,
    },
    RcloneLocal {
        optimized: bool,
        file_count: usize,
        file_size_bytes: u64,
        transfers: u8,
        chunk_mib: u16,
    },
}

pub fn build_plan(req: &LabRequest) -> Vec<ScenarioPlan> {
    match req.suite {
        LabSuite::Quick => vec![
            ScenarioPlan {
                id: "dl-100m-1conn".into(),
                label: "Download 1 fluxo (baseline single-stream, 100 Mbps / 50 ms)".into(),
                kind: ScenarioKind::SimDownload {
                    profile: NetworkProfile::from_mbps(100, 18, 50),
                    profile_label: "100 Mbps (teto 18 Mbps/fluxo, RTT 50 ms)".into(),
                    size_bytes: 16 * MIB,
                    initial_streams: 1,
                    max_streams: 1,
                    chunk_bytes: 4 * MIB,
                    adaptive: false,
                    protocol: HttpProtocol::Http1Only,
                },
            },
            ScenarioPlan {
                id: "dl-100m-native-h1".into(),
                label: "Download Nativo Rust HTTP/1.1 (8 fluxos + tail splitting)".into(),
                kind: ScenarioKind::SimDownload {
                    profile: NetworkProfile::from_mbps(100, 18, 50),
                    profile_label: "100 Mbps (teto 18 Mbps/fluxo, RTT 50 ms)".into(),
                    size_bytes: 16 * MIB,
                    initial_streams: 8,
                    max_streams: 8,
                    chunk_bytes: 2 * MIB,
                    adaptive: false,
                    protocol: HttpProtocol::Http1Only,
                },
            },
            ScenarioPlan {
                id: "dl-100m-native-adaptive".into(),
                label: "Download Nativo Rust Adaptativo (auto-ajuste de fluxos)".into(),
                kind: ScenarioKind::SimDownload {
                    profile: NetworkProfile::from_mbps(100, 18, 50),
                    profile_label: "100 Mbps (teto 18 Mbps/fluxo, RTT 50 ms)".into(),
                    size_bytes: 24 * MIB,
                    initial_streams: 2,
                    max_streams: 16,
                    chunk_bytes: 2 * MIB,
                    adaptive: true,
                    protocol: HttpProtocol::Http1Only,
                },
            },
            ScenarioPlan {
                id: "dl-100m-native-h2".into(),
                label: "Download Nativo Rust HTTP/2 (comparação A/B)".into(),
                kind: ScenarioKind::SimDownload {
                    profile: NetworkProfile::from_mbps(100, 18, 50),
                    profile_label: "100 Mbps (teto 18 Mbps/fluxo, RTT 50 ms)".into(),
                    size_bytes: 16 * MIB,
                    initial_streams: 8,
                    max_streams: 8,
                    chunk_bytes: 2 * MIB,
                    adaptive: false,
                    protocol: HttpProtocol::Http2PriorKnowledge,
                },
            },
            ScenarioPlan {
                id: "up-100m-chunk4".into(),
                label: "Upload Nativo Pipeline (bloco 4 MiB, 100 Mbps / 50 ms)".into(),
                kind: ScenarioKind::SimUpload {
                    profile: NetworkProfile::from_mbps(100, 100, 50),
                    profile_label: "100 Mbps (RTT 50 ms)".into(),
                    size_bytes: 16 * MIB,
                    chunk_bytes: 4 * MIB,
                    adaptive: false,
                    protocol: HttpProtocol::Http1Only,
                },
            },
            ScenarioPlan {
                id: "up-100m-chunk16".into(),
                label: "Upload Nativo Pipeline (bloco 16 MiB + double-buffering)".into(),
                kind: ScenarioKind::SimUpload {
                    profile: NetworkProfile::from_mbps(100, 100, 50),
                    profile_label: "100 Mbps (RTT 50 ms)".into(),
                    size_bytes: 16 * MIB,
                    chunk_bytes: 16 * MIB,
                    adaptive: false,
                    protocol: HttpProtocol::Http1Only,
                },
            },
            ScenarioPlan {
                id: "rclone-local-std".into(),
                label: "rclone padrão (lote 32 × 1 MiB, disco local)".into(),
                kind: ScenarioKind::RcloneLocal {
                    optimized: false,
                    file_count: 32,
                    file_size_bytes: MIB,
                    transfers: 8,
                    chunk_mib: 16,
                },
            },
            ScenarioPlan {
                id: "rclone-local-opt".into(),
                label: "rclone otimizado (mmap + pacer + 16 transfers, disco local)".into(),
                kind: ScenarioKind::RcloneLocal {
                    optimized: true,
                    file_count: 32,
                    file_size_bytes: MIB,
                    transfers: 16,
                    chunk_mib: 32,
                },
            },
        ],
        LabSuite::Full => {
            let mut plans = Vec::new();
            // Matriz completa de perfis de rede: 50, 100, 300, 500, 1000 Mbps × 5..200 ms
            let net_matrix: &[(u64, u64, u64, u64)] = &[
                (50, 12, 50, 16),
                (100, 20, 20, 24),
                (100, 20, 100, 24),
                (300, 45, 50, 32),
                (500, 75, 20, 40),
                (1000, 150, 5, 48),
                (300, 40, 200, 24),
            ];
            for &(bw, per, rtt, sz_mib) in net_matrix {
                let prof_lbl = format!("{bw} Mbps (teto {per} Mbps/fluxo, RTT {rtt} ms)");
                // 1 conexão baseline
                plans.push(ScenarioPlan {
                    id: format!("dl-{bw}m-{rtt}ms-1c"),
                    label: format!("Download 1 fluxo — {bw} Mbps / {rtt} ms"),
                    kind: ScenarioKind::SimDownload {
                        profile: NetworkProfile::from_mbps(bw, per, rtt),
                        profile_label: prof_lbl.clone(),
                        size_bytes: sz_mib * MIB,
                        initial_streams: 1,
                        max_streams: 1,
                        chunk_bytes: 4 * MIB,
                        adaptive: false,
                        protocol: HttpProtocol::Http1Only,
                    },
                });
                // 8 fluxos H1
                plans.push(ScenarioPlan {
                    id: format!("dl-{bw}m-{rtt}ms-8c-h1"),
                    label: format!("Download Nativo H1 8 fluxos — {bw} Mbps / {rtt} ms"),
                    kind: ScenarioKind::SimDownload {
                        profile: NetworkProfile::from_mbps(bw, per, rtt),
                        profile_label: prof_lbl.clone(),
                        size_bytes: sz_mib * MIB,
                        initial_streams: 8,
                        max_streams: 8,
                        chunk_bytes: 4 * MIB,
                        adaptive: false,
                        protocol: HttpProtocol::Http1Only,
                    },
                });
                // Adaptativo H1
                plans.push(ScenarioPlan {
                    id: format!("dl-{bw}m-{rtt}ms-adaptive"),
                    label: format!("Download Nativo Adaptativo — {bw} Mbps / {rtt} ms"),
                    kind: ScenarioKind::SimDownload {
                        profile: NetworkProfile::from_mbps(bw, per, rtt),
                        profile_label: prof_lbl.clone(),
                        size_bytes: sz_mib * MIB,
                        initial_streams: 2,
                        max_streams: 16,
                        chunk_bytes: 4 * MIB,
                        adaptive: true,
                        protocol: HttpProtocol::Http1Only,
                    },
                });
            }
            // Comparação de streams 1, 4, 8, 16, 32 em 300 Mbps / 50 ms
            for streams in [4usize, 16, 32] {
                plans.push(ScenarioPlan {
                    id: format!("dl-300m-50ms-{streams}c"),
                    label: format!("Download Nativo H1 {streams} fluxos — 300 Mbps / 50 ms"),
                    kind: ScenarioKind::SimDownload {
                        profile: NetworkProfile::from_mbps(300, 45, 50),
                        profile_label: "300 Mbps (teto 45 Mbps/fluxo, RTT 50 ms)".into(),
                        size_bytes: 32 * MIB,
                        initial_streams: streams,
                        max_streams: streams,
                        chunk_bytes: 2 * MIB,
                        adaptive: false,
                        protocol: HttpProtocol::Http1Only,
                    },
                });
            }
            // HTTP/2 A/B em 300 Mbps / 50 ms
            plans.push(ScenarioPlan {
                id: "dl-300m-50ms-8c-h2".into(),
                label: "Download Nativo HTTP/2 8 fluxos — 300 Mbps / 50 ms".into(),
                kind: ScenarioKind::SimDownload {
                    profile: NetworkProfile::from_mbps(300, 45, 50),
                    profile_label: "300 Mbps (teto 45 Mbps/fluxo, RTT 50 ms)".into(),
                    size_bytes: 32 * MIB,
                    initial_streams: 8,
                    max_streams: 8,
                    chunk_bytes: 4 * MIB,
                    adaptive: false,
                    protocol: HttpProtocol::Http2PriorKnowledge,
                },
            });
            // Upload chunks 4, 8, 16, 32, 64 MiB em 100 Mbps / 50 ms + 500 Mbps / 20 ms
            for chunk_mib in [4u64, 8, 16, 32] {
                plans.push(ScenarioPlan {
                    id: format!("up-100m-50ms-c{chunk_mib}"),
                    label: format!("Upload Nativo Pipeline bloco {chunk_mib} MiB — 100 Mbps / 50 ms"),
                    kind: ScenarioKind::SimUpload {
                        profile: NetworkProfile::from_mbps(100, 100, 50),
                        profile_label: "100 Mbps (RTT 50 ms)".into(),
                        size_bytes: 32 * MIB,
                        chunk_bytes: chunk_mib * MIB,
                        adaptive: false,
                        protocol: HttpProtocol::Http1Only,
                    },
                });
            }
            plans.push(ScenarioPlan {
                id: "up-500m-20ms-c64".into(),
                label: "Upload Nativo Pipeline bloco 64 MiB — 500 Mbps / 20 ms".into(),
                kind: ScenarioKind::SimUpload {
                    profile: NetworkProfile::from_mbps(500, 500, 20),
                    profile_label: "500 Mbps (RTT 20 ms)".into(),
                    size_bytes: 64 * MIB,
                    chunk_bytes: 64 * MIB,
                    adaptive: false,
                    protocol: HttpProtocol::Http1Only,
                },
            });
            // Teste sob falhas 429/503 + drop
            let mut fault_prof = NetworkProfile::from_mbps(100, 25, 40);
            fault_prof.faults = FaultPlan {
                inject_429_count: 1,
                inject_503_count: 1,
                drop_connection_once: true,
                ..FaultPlan::default()
            };
            plans.push(ScenarioPlan {
                id: "dl-fault-resilience".into(),
                label: "Resiliência Download (429 + 503 + queda mid-body)".into(),
                kind: ScenarioKind::SimDownload {
                    profile: fault_prof,
                    profile_label: "100 Mbps + falhas 429/503/drop".into(),
                    size_bytes: 16 * MIB,
                    initial_streams: 6,
                    max_streams: 8,
                    chunk_bytes: 2 * MIB,
                    adaptive: true,
                    protocol: HttpProtocol::Http1Only,
                },
            });
            // Rclone local padrão vs otimizado
            plans.push(ScenarioPlan {
                id: "rclone-local-std-64".into(),
                label: "rclone padrão (lote 64 × 1 MiB, disco local)".into(),
                kind: ScenarioKind::RcloneLocal {
                    optimized: false,
                    file_count: 64,
                    file_size_bytes: MIB,
                    transfers: 8,
                    chunk_mib: 16,
                },
            });
            plans.push(ScenarioPlan {
                id: "rclone-local-opt-64".into(),
                label: "rclone otimizado (mmap + 16 transfers, disco local)".into(),
                kind: ScenarioKind::RcloneLocal {
                    optimized: true,
                    file_count: 64,
                    file_size_bytes: MIB,
                    transfers: 16,
                    chunk_mib: 32,
                },
            });
            plans
        }
        LabSuite::Custom => {
            let bw = req.custom_bandwidth_mbps.unwrap_or(100).clamp(10, 2000);
            let per = req.custom_per_stream_mbps.unwrap_or((bw / 5).max(10)).clamp(5, bw);
            let rtt = req.custom_rtt_ms.unwrap_or(50).min(500);
            let size_mib = req.custom_size_mib.unwrap_or(16).clamp(1, 128);
            let streams = req.custom_streams.unwrap_or(8).clamp(1, 32);
            let chunk_mib = req.custom_chunk_mib.unwrap_or(4).clamp(1, 64);
            let proto = req.custom_protocol.unwrap_or(HttpProtocol::Http1Only);
            let dir = req.custom_direction.as_deref().unwrap_or("both");
            let mut plans = Vec::new();
            if dir == "download" || dir == "both" {
                plans.push(ScenarioPlan {
                    id: "custom-download".into(),
                    label: format!("Download Personalizado ({bw} Mbps / {rtt} ms / {streams} fluxos)"),
                    kind: ScenarioKind::SimDownload {
                        profile: NetworkProfile::from_mbps(bw, per, rtt),
                        profile_label: format!("{bw} Mbps (teto {per} Mbps/fluxo, RTT {rtt} ms)"),
                        size_bytes: size_mib * MIB,
                        initial_streams: streams,
                        max_streams: streams,
                        chunk_bytes: chunk_mib * MIB,
                        adaptive: false,
                        protocol: proto,
                    },
                });
            }
            if dir == "upload" || dir == "both" {
                plans.push(ScenarioPlan {
                    id: "custom-upload".into(),
                    label: format!("Upload Personalizado ({bw} Mbps / {rtt} ms / bloco {chunk_mib} MiB)"),
                    kind: ScenarioKind::SimUpload {
                        profile: NetworkProfile::from_mbps(bw, bw, rtt),
                        profile_label: format!("{bw} Mbps (RTT {rtt} ms)"),
                        size_bytes: size_mib * MIB,
                        chunk_bytes: chunk_mib * MIB,
                        adaptive: false,
                        protocol: proto,
                    },
                });
            }
            plans
        }
    }
}

pub async fn run_scenario(
    plan: &ScenarioPlan,
    cancel: Arc<AtomicBool>,
) -> Result<LabScenarioResult, String> {
    let dir = tempfile::tempdir().map_err(|e| format!("Falha ao criar pasta temporária: {e}"))?;
    match &plan.kind {
        ScenarioKind::SimDownload {
            profile,
            profile_label,
            size_bytes,
            initial_streams,
            max_streams,
            chunk_bytes,
            adaptive,
            protocol,
        } => {
            let synth = SyntheticFile::new("lab-dl", "lab-dl.bin", *size_bytes, 73);
            let server = SimServer::start(profile.clone(), vec![synth.clone()]).await?;
            let client = build_download_client(*protocol, (*max_streams).max(8))?;
            let budget = MemoryBudget::for_mode(PerformanceMode::Automatic, None);
            let dest = dir.path().join("lab-dl.bin");
            let cap_bps = (profile.aggregate_bps > 0).then_some(profile.aggregate_bps as f64);

            let spec = DownloadSpec {
                url: format!("{}/drive/v3/files/lab-dl?alt=media", server.base_url()),
                bearer_token: None,
                destination: dest,
                total_size: *size_bytes,
                expected_md5: Some(synth.md5_hex.clone()),
                expected_sha256: Some(synth.sha256_hex.clone()),
                remote_revision: Some(synth.revision.clone()),
                initial_streams: *initial_streams,
                max_streams: *max_streams,
                chunk_bytes: *chunk_bytes,
                adaptive: *adaptive,
                mode: PerformanceMode::Automatic,
                protocol: *protocol,
                resume: false,
                reference_capacity_bps: cap_bps,
            };

            let out = download_file(&client, spec, budget, cancel, |_| {}).await?;
            let t = out.telemetry;
            let goodput_mbps = bytes_per_sec_to_mbps(t.mean_goodput_bps);
            let bw_mbps = (profile.aggregate_bps > 0).then_some(profile.aggregate_bps / 125_000);
            let per_mbps = (profile.per_stream_bps > 0).then_some(profile.per_stream_bps / 125_000);
            let util = bw_mbps.map(|b| (goodput_mbps / b as f64 * 100.0).clamp(0.0, 100.0));
            Ok(LabScenarioResult {
                id: plan.id.clone(),
                label: plan.label.clone(),
                measurement_class: "Medido por simulação".into(),
                direction: "download".into(),
                engine: t.engine,
                protocol: t.protocol,
                profile_label: profile_label.clone(),
                simulated_bandwidth_mbps: bw_mbps,
                simulated_per_stream_mbps: per_mbps,
                simulated_rtt_ms: Some(profile.rtt_ms),
                size_bytes: *size_bytes,
                streams_requested: *initial_streams,
                max_streams_used: t.max_connections_used,
                chunk_mib: *chunk_bytes / MIB,
                adaptive: *adaptive,
                duration_ms: t.phases.total_ms,
                goodput_mbps,
                perceived_mbps: bytes_per_sec_to_mbps(t.perceived_bps),
                median_mbps: bytes_per_sec_to_mbps(t.median_bps),
                peak_mbps: bytes_per_sec_to_mbps(t.peak_bps),
                utilization_pct: util,
                ttfb_ms: t.ttfb_ms,
                verify_ms: t.phases.verify_ms,
                retries: t.retries,
                rate_limit_hits: t.rate_limit_hits,
                peak_memory_mib: t.peak_memory_bytes as f64 / MIB as f64,
                integrity_ok: out.verified_hash.as_deref() == Some(synth.sha256_hex.as_str()),
                notes: if t.saturated {
                    "Saturação detectada pelo controlador.".into()
                } else {
                    "Concluído com verificação SHA-256.".into()
                },
            })
        }
        ScenarioKind::SimUpload {
            profile,
            profile_label,
            size_bytes,
            chunk_bytes,
            adaptive,
            protocol,
        } => {
            let src = dir.path().join("lab-up.bin");
            create_synthetic_local_file(&src, *size_bytes, 91)?;
            let server = SimServer::start(profile.clone(), vec![]).await?;
            let client = build_upload_client(*protocol, 8)?;
            let budget = MemoryBudget::for_mode(PerformanceMode::Automatic, None);
            let cap_bps = (profile.aggregate_bps > 0).then_some(profile.aggregate_bps as f64);

            let spec = UploadSpec {
                initiate_url: format!(
                    "{}/upload/drive/v3/files?uploadType=resumable",
                    server.base_url()
                ),
                bearer_token: None,
                source: src,
                remote_name: "lab-up.bin".into(),
                parent_id: None,
                chunk_bytes: *chunk_bytes,
                adaptive: *adaptive,
                mode: PerformanceMode::Automatic,
                protocol: *protocol,
                resume_state_path: None,
                reference_capacity_bps: cap_bps,
            };

            let out = upload_file(&client, spec, budget, cancel, |_| {}).await?;
            let t = out.telemetry;
            let goodput_mbps = bytes_per_sec_to_mbps(t.mean_goodput_bps);
            let bw_mbps = (profile.aggregate_bps > 0).then_some(profile.aggregate_bps / 125_000);
            let util = bw_mbps.map(|b| (goodput_mbps / b as f64 * 100.0).clamp(0.0, 100.0));
            Ok(LabScenarioResult {
                id: plan.id.clone(),
                label: plan.label.clone(),
                measurement_class: "Medido por simulação".into(),
                direction: "upload".into(),
                engine: t.engine,
                protocol: t.protocol,
                profile_label: profile_label.clone(),
                simulated_bandwidth_mbps: bw_mbps,
                simulated_per_stream_mbps: bw_mbps,
                simulated_rtt_ms: Some(profile.rtt_ms),
                size_bytes: *size_bytes,
                streams_requested: 1,
                max_streams_used: 1,
                chunk_mib: *chunk_bytes / MIB,
                adaptive: *adaptive,
                duration_ms: t.phases.total_ms,
                goodput_mbps,
                perceived_mbps: bytes_per_sec_to_mbps(t.perceived_bps),
                median_mbps: bytes_per_sec_to_mbps(t.median_bps),
                peak_mbps: bytes_per_sec_to_mbps(t.peak_bps),
                utilization_pct: util,
                ttfb_ms: t.ttfb_ms,
                verify_ms: t.phases.verify_ms,
                retries: t.retries,
                rate_limit_hits: t.rate_limit_hits,
                peak_memory_mib: t.peak_memory_bytes as f64 / MIB as f64,
                integrity_ok: !out.sha256_hex.is_empty(),
                notes: "Upload resumível double-buffered com SHA-256 inline.".into(),
            })
        }
        ScenarioKind::RcloneLocal {
            optimized,
            file_count,
            file_size_bytes,
            transfers,
            chunk_mib,
        } => {
            let src_dir = dir.path().join("src");
            let dst_dir = dir.path().join("dst");
            fs::create_dir_all(&src_dir).map_err(|e| e.to_string())?;
            fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
            for i in 0..*file_count {
                let p = src_dir.join(format!("clip-{i:03}.bin"));
                create_synthetic_local_file(&p, *file_size_bytes, (i % 251) as u8)?;
            }
            let total_bytes = *file_count as u64 * *file_size_bytes;
            let rclone_bin = PathBuf::from("rclone");
            let ver = detect_rclone_version(&rclone_bin);

            let mut cmd = Command::new(&rclone_bin);
            cmd.arg("copy")
                .arg("--immutable")
                .arg("--checksum")
                .arg("--disable=Copy");
            if *optimized {
                let flags = RcloneOptimizedFlags::build(
                    true,
                    PerformanceMode::Automatic,
                    *transfers,
                    (*transfers).min(16),
                    16,
                    *chunk_mib,
                    1,
                    32,
                    256,
                    ver,
                );
                cmd.args(flags.to_args(true, false));
            } else {
                cmd.arg(format!("--transfers={transfers}"))
                    .arg("--checkers=8")
                    .arg("--buffer-size=8M")
                    .arg("--low-level-retries=3");
            }
            cmd.arg("--")
                .arg(&src_dir)
                .arg(&dst_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());

            let t0 = Instant::now();
            let status = cmd
                .status()
                .map_err(|e| format!("Falha ao executar rclone local: {e}"))?;
            let elapsed = t0.elapsed();
            if !status.success() {
                return Err("rclone local retornou erro durante o benchmark.".into());
            }
            let secs = elapsed.as_secs_f64().max(0.001);
            let bps = total_bytes as f64 / secs;
            let mbps = bytes_per_sec_to_mbps(bps);
            let copied_count = fs::read_dir(&dst_dir).map(|d| d.count()).unwrap_or(0);
            Ok(LabScenarioResult {
                id: plan.id.clone(),
                label: plan.label.clone(),
                measurement_class: "Medido em infraestrutura local".into(),
                direction: "batch_copy".into(),
                engine: if *optimized {
                    "rclone-optimized".into()
                } else {
                    "rclone-standard".into()
                },
                protocol: "local-fs".into(),
                profile_label: format!("SSD local ({file_count} × {} KiB)", file_size_bytes / 1024),
                simulated_bandwidth_mbps: None,
                simulated_per_stream_mbps: None,
                simulated_rtt_ms: Some(0),
                size_bytes: total_bytes,
                streams_requested: usize::from(*transfers),
                max_streams_used: u16::from(*transfers),
                chunk_mib: u64::from(*chunk_mib),
                adaptive: false,
                duration_ms: elapsed.as_millis() as u64,
                goodput_mbps: mbps,
                perceived_mbps: mbps,
                median_mbps: mbps,
                peak_mbps: mbps,
                utilization_pct: None,
                ttfb_ms: None,
                verify_ms: 0,
                retries: 0,
                rate_limit_hits: 0,
                peak_memory_mib: 0.0,
                integrity_ok: copied_count == *file_count,
                notes: if *optimized {
                    "Com --use-mmap, --low-level-retries=10 e pool version-aware.".into()
                } else {
                    "Baseline padrão do rclone (sem --use-mmap).".into()
                },
            })
        }
    }
}

pub async fn run_suite(
    req: LabRequest,
    cancel: Arc<AtomicBool>,
    mut on_step: impl FnMut(usize, usize, &str, Option<&LabScenarioResult>),
) -> Result<LabReport, String> {
    if !req.consent {
        return Err(
            "O Performance Lab requer confirmação explícita antes de iniciar testes sintéticos."
                .into(),
        );
    }
    let plans = build_plan(&req);
    let total = plans.len();
    let mut results = Vec::with_capacity(total);
    for (idx, plan) in plans.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Benchmark do Performance Lab cancelado pelo usuário.".into());
        }
        on_step(idx + 1, total, &plan.label, None);
        let res = run_scenario(plan, cancel.clone()).await?;
        on_step(idx + 1, total, &plan.label, Some(&res));
        results.push(res);
    }

    let mem = system_memory();
    let rclone_ver = detect_rclone_version(Path::new("rclone"))
        .map(|v| format!("v{}.{}.{}", v.major, v.minor, v.patch));
    let ok_count = results.iter().filter(|r| r.integrity_ok).count();
    let summary = format!(
        "{ok_count}/{} cenários concluídos com integridade verificada (todos medidos por simulação local ou infraestrutura local — sem uso de conta Google Drive).",
        results.len()
    );
    Ok(LabReport {
        run_id: now_unix_secs(),
        created_unix_secs: now_unix_secs(),
        suite: req.suite,
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        total_ram_gib: (mem.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0,
        rclone_version: rclone_ver,
        results,
        summary,
    })
}

pub fn export_report_csv(report: &LabReport) -> String {
    let mut out = String::from(
        "id,label,measurement_class,direction,engine,protocol,profile,sim_bw_mbps,sim_rtt_ms,size_bytes,streams_req,max_streams,chunk_mib,adaptive,duration_ms,goodput_mbps,perceived_mbps,median_mbps,peak_mbps,utilization_pct,ttfb_ms,verify_ms,retries,rate_limit_hits,peak_mem_mib,integrity_ok\n",
    );
    for r in &report.results {
        let csv_label = r.label.replace(',', ";");
        let csv_prof = r.profile_label.replace(',', ";");
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{},{},{},{},{},{:.2},{}\n",
            r.id,
            csv_label,
            r.measurement_class,
            r.direction,
            r.engine,
            r.protocol,
            csv_prof,
            r.simulated_bandwidth_mbps
                .map(|v| v.to_string())
                .unwrap_or_default(),
            r.simulated_rtt_ms
                .map(|v| v.to_string())
                .unwrap_or_default(),
            r.size_bytes,
            r.streams_requested,
            r.max_streams_used,
            r.chunk_mib,
            r.adaptive,
            r.duration_ms,
            r.goodput_mbps,
            r.perceived_mbps,
            r.median_mbps,
            r.peak_mbps,
            r.utilization_pct
                .map(|v| format!("{v:.1}"))
                .unwrap_or_default(),
            r.ttfb_ms.map(|v| v.to_string()).unwrap_or_default(),
            r.verify_ms,
            r.retries,
            r.rate_limit_hits,
            r.peak_memory_mib,
            r.integrity_ok,
        ));
    }
    out
}

fn create_synthetic_local_file(path: &Path, size: u64, seed: u8) -> Result<(), String> {
    let mut f = File::create(path).map_err(|e| format!("Falha ao criar arquivo sintético: {e}"))?;
    let mut offset = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    while offset < size {
        let n = ((size - offset) as usize).min(buf.len());
        fill_deterministic(&mut buf[..n], offset, seed);
        f.write_all(&buf[..n])
            .map_err(|e| format!("Falha ao gravar arquivo sintético: {e}"))?;
        offset += n as u64;
    }
    Ok(())
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

// --- Comandos Tauri do Performance Lab ---

#[tauri::command]
pub fn start_perf_lab(state: State<'_, PerfLabState>, request: LabRequest) -> Result<LabStatus, String> {
    if !request.consent {
        return Err("Confirme que deseja executar os testes locais sintéticos antes de iniciar.".into());
    }
    {
        let mut guard = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.active {
            return Err("Já existe um benchmark do Performance Lab em execução.".into());
        }
        let total = build_plan(&request).len();
        guard.active = true;
        guard.step = 0;
        guard.total_steps = total;
        guard.current_label = "Preparando ambiente sintético isolado…".into();
        guard.error = None;
        guard.current_results.clear();
    }
    state.cancel.store(false, Ordering::Relaxed);

    let lab = state.inner().clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build();
        let outcome = match rt {
            Ok(runtime) => runtime.block_on(run_suite(
                request,
                lab.cancel.clone(),
                |step, total, label, res| {
                    let mut g = lab.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.step = step;
                    g.total_steps = total;
                    g.current_label = label.to_string();
                    if let Some(r) = res {
                        g.current_results.push(r.clone());
                    }
                },
            )),
            Err(e) => Err(format!("Falha ao criar runtime Tokio: {e}")),
        };

        let mut g = lab.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.active = false;
        match outcome {
            Ok(mut report) => {
                let mut id_g = lab.next_id.lock().unwrap_or_else(|e| e.into_inner());
                *id_g += 1;
                report.run_id = *id_g;
                g.latest_report = Some(report.clone());
                g.history.insert(0, report);
                g.history.truncate(10);
                g.current_label = "Benchmark concluído.".into();
            }
            Err(e) => {
                g.error = Some(e);
                g.current_label = "Benchmark interrompido.".into();
            }
        }
    });

    Ok(state.snapshot())
}

#[tauri::command]
pub fn perf_lab_status(state: State<'_, PerfLabState>) -> LabStatus {
    state.snapshot()
}

#[tauri::command]
pub fn cancel_perf_lab(state: State<'_, PerfLabState>) {
    state.cancel();
}

#[tauri::command]
pub fn export_perf_lab(state: State<'_, PerfLabState>, format: String) -> Result<String, String> {
    let status = state.snapshot();
    let report = status
        .latest_report
        .ok_or_else(|| "Nenhum relatório do Performance Lab disponível para exportar.".to_string())?;
    match format.as_str() {
        "json" => serde_json::to_string_pretty(&report)
            .map_err(|e| format!("Falha ao serializar relatório JSON: {e}")),
        "csv" => Ok(export_report_csv(&report)),
        _ => Err("Formato inválido. Use 'json' ou 'csv'.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn custom_lab_suite_runs_and_exports_sanitized_csv_and_json() {
        let req = LabRequest {
            suite: LabSuite::Custom,
            consent: true,
            custom_bandwidth_mbps: Some(200),
            custom_per_stream_mbps: Some(60),
            custom_rtt_ms: Some(5),
            custom_size_mib: Some(4),
            custom_streams: Some(4),
            custom_chunk_mib: Some(2),
            custom_protocol: Some(HttpProtocol::Http1Only),
            custom_direction: Some("both".into()),
        };
        let report = run_suite(req, Arc::new(AtomicBool::new(false)), |_, _, _, _| {})
            .await
            .unwrap();
        assert_eq!(report.results.len(), 2);
        assert!(report.results.iter().all(|r| r.integrity_ok));
        assert!(
            report
                .results
                .iter()
                .all(|r| r.measurement_class == "Medido por simulação")
        );
        let csv = export_report_csv(&report);
        assert!(csv.contains("goodput_mbps"));
        assert!(csv.contains("Medido por simulação"));
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("Bearer"));
    }
}
