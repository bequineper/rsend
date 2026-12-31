//! Motor Nativo Rust de Download Segmentado de Alto Desempenho (Fase III).
//!
//! Características:
//! - HTTP Range paralelo (`Range: bytes=S-E`) com validação estrita RFC 9110 (`206` + `Content-Range`);
//! - `Accept-Encoding: identity` e `no_decompression()` para garantir integridade de offsets;
//! - Dynamic tail splitting (padrão Hydra) usando limites atômicos (`AtomicU64`) para eliminar cauda longa;
//! - Escrita posicional direta em `.part` (Unix `write_all_at` / Windows `seek_write`) sem cópia extra;
//! - Mapa durável de intervalos (`.state.json`) para retomada verdadeira com múltiplos fluxos;
//! - Detecção de mutação remota (ETag / headRevisionId / tamanho) e fallback seguro quando `200 OK` ignora Range;
//! - Verificação final nativa MD5/SHA-256 em Rust (cross-platform) + publicação atômica sem sobrescrita;
//! - Integrado ao `MemoryBudget` global e ao `AdaptiveController`.

use super::adaptive::{
    AdaptiveConfig, AdaptiveController, Observation, TransferDirection, WorkloadKind,
};
use super::metrics::{MetricsCollector, TransferTelemetry};
use super::resource::{MemoryBudget, PerformanceMode};
use futures_util::StreamExt;
use md5::Md5;
use reqwest::header::{ACCEPT_ENCODING, AUTHORIZATION, CONTENT_RANGE, ETAG, RANGE};
use reqwest::{Client, StatusCode, Version};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

const KIB_256: u64 = 256 * 1024;
const MIB: u64 = 1024 * 1024;
const MIN_SPLIT_BYTES: u64 = 2 * MIB;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HttpProtocol {
    #[default]
    Http1Only,
    Http2PriorKnowledge,
    Auto,
}

#[derive(Clone, Debug)]
pub struct DownloadSpec {
    pub url: String,
    pub bearer_token: Option<String>,
    pub destination: PathBuf,
    pub total_size: u64,
    pub expected_md5: Option<String>,
    pub expected_sha256: Option<String>,
    pub remote_revision: Option<String>,
    pub initial_streams: usize,
    pub max_streams: usize,
    pub chunk_bytes: u64,
    pub adaptive: bool,
    pub mode: PerformanceMode,
    pub protocol: HttpProtocol,
    pub resume: bool,
    pub reference_capacity_bps: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    /// Exclusivo (`start < end`).
    pub end: u64,
}

impl ByteRange {
    pub fn len(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Conjunto normalizado e não-sobreposto de intervalos já baixados e gravados em disco.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct IntervalSet {
    pub ranges: Vec<ByteRange>,
}

impl IntervalSet {
    pub fn insert(&mut self, start: u64, end: u64) {
        if start >= end {
            return;
        }
        self.ranges.push(ByteRange { start, end });
        self.ranges.sort_by_key(|r| (r.start, r.end));
        let mut merged: Vec<ByteRange> = Vec::with_capacity(self.ranges.len());
        for r in self.ranges.drain(..) {
            if let Some(last) = merged.last_mut()
                && r.start <= last.end
            {
                last.end = last.end.max(r.end);
                continue;
            }
            merged.push(r);
        }
        self.ranges = merged;
    }

    pub fn completed_bytes(&self) -> u64 {
        self.ranges.iter().map(ByteRange::len).sum()
    }

    pub fn missing_ranges(&self, total_size: u64) -> Vec<ByteRange> {
        let mut out = Vec::new();
        let mut cursor = 0u64;
        for r in &self.ranges {
            let s = r.start.min(total_size);
            let e = r.end.min(total_size);
            if s > cursor {
                out.push(ByteRange { start: cursor, end: s });
            }
            cursor = cursor.max(e);
        }
        if cursor < total_size {
            out.push(ByteRange {
                start: cursor,
                end: total_size,
            });
        }
        out
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadStateFile {
    version: u32,
    total_size: u64,
    remote_revision: Option<String>,
    expected_md5: Option<String>,
    expected_sha256: Option<String>,
    completed: IntervalSet,
}

/// Tarefa ativa de um worker; `end_exclusive` pode ser encolhido atomicamente por tail-splitting!
struct ActiveTask {
    id: u64,
    cursor: AtomicU64,
    end_exclusive: AtomicU64,
}

struct Scheduler {
    pending: VecDeque<ByteRange>,
    active: Vec<Arc<ActiveTask>>,
    completed: IntervalSet,
    next_id: u64,
    total_size: u64,
    observed_etag: Option<String>,
    fallback_single_stream: bool,
}

impl Scheduler {
    fn new(total_size: u64, chunk_bytes: u64, completed: IntervalSet) -> Self {
        let mut pending = VecDeque::new();
        let step = chunk_bytes.max(KIB_256);
        for gap in completed.missing_ranges(total_size) {
            let mut s = gap.start;
            while s < gap.end {
                let e = (s + step).min(gap.end);
                pending.push_back(ByteRange { start: s, end: e });
                s = e;
            }
        }
        Self {
            pending,
            active: Vec::new(),
            completed,
            next_id: 1,
            total_size,
            observed_etag: None,
            fallback_single_stream: false,
        }
    }

    fn claim_next(&mut self) -> Option<Arc<ActiveTask>> {
        if let Some(range) = self.pending.pop_front() {
            let task = Arc::new(ActiveTask {
                id: self.next_id,
                cursor: AtomicU64::new(range.start),
                end_exclusive: AtomicU64::new(range.end),
            });
            self.next_id += 1;
            self.active.push(task.clone());
            return Some(task);
        }

        // Dynamic tail splitting (padrão Hydra): encontra o worker mais lento com maior resto
        let mut best_idx = None;
        let mut best_remaining = 0u64;
        for (i, t) in self.active.iter().enumerate() {
            let cur = t.cursor.load(Ordering::Acquire);
            let end = t.end_exclusive.load(Ordering::Acquire);
            let rem = end.saturating_sub(cur);
            if rem >= MIN_SPLIT_BYTES && rem > best_remaining {
                best_remaining = rem;
                best_idx = Some(i);
            }
        }

        let idx = best_idx?;
        let victim = self.active[idx].clone();
        loop {
            let cur = victim.cursor.load(Ordering::Acquire);
            let end = victim.end_exclusive.load(Ordering::Acquire);
            let rem = end.saturating_sub(cur);
            if rem < MIN_SPLIT_BYTES {
                return None;
            }
            // Alinha ponto de corte para 256 KiB
            let raw_mid = cur + rem / 2;
            let aligned_mid = raw_mid.div_ceil(KIB_256) * KIB_256;
            if aligned_mid <= cur || aligned_mid >= end {
                return None;
            }
            if victim
                .end_exclusive
                .compare_exchange(end, aligned_mid, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let stolen = Arc::new(ActiveTask {
                    id: self.next_id,
                    cursor: AtomicU64::new(aligned_mid),
                    end_exclusive: AtomicU64::new(end),
                });
                self.next_id += 1;
                self.active.push(stolen.clone());
                return Some(stolen);
            }
        }
    }

    fn finish_task(&mut self, task: &Arc<ActiveTask>, requeue_remainder: bool) {
        self.active.retain(|t| t.id != task.id);
        let cur = task.cursor.load(Ordering::Acquire);
        let end = task.end_exclusive.load(Ordering::Acquire);
        if requeue_remainder && cur < end {
            self.pending.push_front(ByteRange { start: cur, end });
        }
    }

    fn mark_written(&mut self, start: u64, end: u64) {
        self.completed.insert(start, end);
    }

    fn has_pending_or_splittable(&self) -> bool {
        if !self.pending.is_empty() {
            return true;
        }
        self.active.iter().any(|t| {
            let cur = t.cursor.load(Ordering::Acquire);
            let end = t.end_exclusive.load(Ordering::Acquire);
            end.saturating_sub(cur) >= MIN_SPLIT_BYTES
        })
    }

    fn is_complete(&self) -> bool {
        self.completed.completed_bytes() >= self.total_size
    }
}

/// Constrói cliente HTTP persistente otimizado para download bruto de mídia.
pub fn build_download_client(protocol: HttpProtocol, pool_max: usize) -> Result<Client, String> {
    let mut builder = Client::builder()
        .no_decompression()
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(pool_max.clamp(4, 64))
        .pool_idle_timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(45));

    builder = match protocol {
        HttpProtocol::Http1Only => builder.http1_only(),
        HttpProtocol::Http2PriorKnowledge => builder
            .http2_prior_knowledge()
            .http2_initial_stream_window_size(Some(4 * 1024 * 1024))
            .http2_initial_connection_window_size(Some(16 * 1024 * 1024))
            .http2_adaptive_window(true),
        HttpProtocol::Auto => builder
            .http2_initial_stream_window_size(Some(4 * 1024 * 1024))
            .http2_initial_connection_window_size(Some(16 * 1024 * 1024))
            .http2_adaptive_window(true),
    };

    builder
        .build()
        .map_err(|e| format!("Falha ao inicializar cliente HTTP de download: {e}"))
}

#[derive(Clone, Debug)]
pub struct DownloadOutcome {
    pub destination: PathBuf,
    pub total_size: u64,
    pub resumed_bytes: u64,
    pub verified_hash: Option<String>,
    pub telemetry: TransferTelemetry,
    pub fallback_single_stream: bool,
}

#[derive(Clone, Debug)]
pub struct ProgressSnapshot {
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub resumed_bytes: u64,
    pub speed_bps: f64,
    pub active_connections: u16,
    pub buffer_memory_bytes: u64,
}

/// Executa o download segmentado completo de um arquivo com verificação de integridade e retomada.
pub async fn download_file<F>(
    client: &Client,
    spec: DownloadSpec,
    budget: MemoryBudget,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<DownloadOutcome, String>
where
    F: FnMut(ProgressSnapshot) + Send + 'static,
{
    if spec.destination.exists() {
        return Err(
            "Arquivo de destino já existe. O RSend nunca sobrescreve arquivos existentes."
                .to_string(),
        );
    }

    let proto_label = match spec.protocol {
        HttpProtocol::Http1Only => "HTTP/1.1",
        HttpProtocol::Http2PriorKnowledge => "HTTP/2",
        HttpProtocol::Auto => "HTTP/auto",
    };
    let mut metrics = MetricsCollector::new("native-rust-download", proto_label);

    let (part_path, state_path) = sidecar_paths(&spec.destination);
    if let Some(parent) = spec.destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Falha ao criar pasta de destino: {e}"))?;
    }

    // Arquivo de tamanho zero: cria, sincroniza e publica diretamente.
    if spec.total_size == 0 {
        metrics.mark_transfer_start();
        let f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&part_path)
            .map_err(|e| format!("Falha ao criar arquivo temporário: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("Falha ao sincronizar arquivo vazio: {e}"))?;
        drop(f);
        publish_without_overwrite(&part_path, &spec.destination)?;
        let _ = fs::remove_file(&state_path);
        let tel = metrics.finalize(false);
        return Ok(DownloadOutcome {
            destination: spec.destination,
            total_size: 0,
            resumed_bytes: 0,
            verified_hash: spec.expected_sha256.or(spec.expected_md5),
            telemetry: tel,
            fallback_single_stream: false,
        });
    }

    // Restaura mapa de intervalos para retomada multi-stream se válido
    let mut initial_completed = IntervalSet::default();
    if spec.resume
        && part_path.exists()
        && state_path.exists()
        && let Ok(raw) = fs::read_to_string(&state_path)
        && let Ok(saved) = serde_json::from_str::<DownloadStateFile>(&raw)
    {
        let part_len = fs::metadata(&part_path).map_or(0, |m| m.len());
        let compatible = saved.version == 1
            && saved.total_size == spec.total_size
            && part_len == spec.total_size
            && (spec.remote_revision.is_none() || saved.remote_revision == spec.remote_revision)
            && (spec.expected_md5.is_none() || saved.expected_md5 == spec.expected_md5)
            && (spec.expected_sha256.is_none() || saved.expected_sha256 == spec.expected_sha256);
        if compatible {
            initial_completed = saved.completed;
        }
    }

    let resumed_bytes = initial_completed.completed_bytes().min(spec.total_size);
    if let Some(parent) = spec.destination.parent().filter(|p| !p.as_os_str().is_empty()) {
        super::space::require(parent, spec.total_size.saturating_sub(resumed_bytes))?;
    }
    metrics.set_resumed_bytes(resumed_bytes);

    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&part_path)
        .map_err(|e| format!("Falha ao abrir arquivo parcial: {e}"))?;
    if file
        .metadata()
        .map_err(|e| format!("Falha ao ler metadados do arquivo parcial: {e}"))?
        .len()
        != spec.total_size
    {
        file.set_len(spec.total_size)
            .map_err(|e| format!("Falha ao pré-alocar espaço em disco: {e}"))?;
        initial_completed = IntervalSet::default();
    }
    let file = Arc::new(file);

    let max_streams = spec.max_streams.clamp(1, 48);
    let init_streams = spec.initial_streams.clamp(1, max_streams);
    let target_streams = Arc::new(AtomicUsize::new(init_streams));
    let active_workers = Arc::new(AtomicUsize::new(0));
    let goodput_bytes = Arc::new(AtomicU64::new(0));
    let retry_bytes = Arc::new(AtomicU64::new(0));
    let retries_count = Arc::new(AtomicU64::new(0));
    let rate_limit_hits = Arc::new(AtomicU64::new(0));
    let transient_errors = Arc::new(AtomicU64::new(0));
    let last_ttfb_ms = Arc::new(AtomicU64::new(0));
    let negotiated_proto = Arc::new(Mutex::new(String::from(proto_label)));
    let fatal_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    let scheduler = Arc::new(Mutex::new(Scheduler::new(
        spec.total_size,
        spec.chunk_bytes,
        initial_completed,
    )));

    let mut adaptive_cfg = AdaptiveConfig::default_for(
        TransferDirection::Download,
        WorkloadKind::SingleLarge,
        spec.mode,
        budget.capacity_bytes(),
    );
    adaptive_cfg.initial_concurrency = init_streams;
    adaptive_cfg.max_concurrency = max_streams;
    let mut controller = AdaptiveController::new(adaptive_cfg);

    metrics.mark_transfer_start();

    // Se já estava 100% baixado em `.part` (retomada após queda na verificação), pula direto para hash!
    let already_done = scheduler
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_complete();

    if !already_done {
        let mut handles = Vec::with_capacity(max_streams);
        for worker_idx in 0..max_streams {
            let client = client.clone();
            let spec_url = spec.url.clone();
            let token = spec.bearer_token.clone();
            let total_size = spec.total_size;
            let file = file.clone();
            let scheduler = scheduler.clone();
            let budget = budget.clone();
            let cancel = cancel.clone();
            let target_streams = target_streams.clone();
            let active_workers = active_workers.clone();
            let goodput_bytes = goodput_bytes.clone();
            let retry_bytes = retry_bytes.clone();
            let retries_count = retries_count.clone();
            let rate_limit_hits = rate_limit_hits.clone();
            let transient_errors = transient_errors.clone();
            let last_ttfb_ms = last_ttfb_ms.clone();
            let negotiated_proto = negotiated_proto.clone();
            let fatal_error = fatal_error.clone();

            handles.push(tokio::spawn(async move {
                loop {
                    if cancel.load(Ordering::Relaxed)
                        || fatal_error
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .is_some()
                    {
                        break;
                    }

                    // Controlador adaptativo governa quantos workers permanecem ativos
                    let allowed = target_streams.load(Ordering::Relaxed).max(1);
                    if worker_idx >= allowed {
                        let done = scheduler
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .is_complete();
                        if done {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(80)).await;
                        continue;
                    }

                    let maybe_task = {
                        let mut sched = scheduler.lock().unwrap_or_else(|e| e.into_inner());
                        if sched.fallback_single_stream && worker_idx > 0 {
                            None
                        } else {
                            sched.claim_next()
                        }
                    };
                    let Some(task) = maybe_task else {
                        let done = {
                            let sched = scheduler.lock().unwrap_or_else(|e| e.into_inner());
                            sched.is_complete() || sched.active.is_empty()
                        };
                        if done {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(25)).await;
                        continue;
                    };

                    active_workers.fetch_add(1, Ordering::Relaxed);
                    let res = execute_range_task(
                        &client,
                        &spec_url,
                        token.as_deref(),
                        total_size,
                        &file,
                        &task,
                        &scheduler,
                        &budget,
                        &cancel,
                        &goodput_bytes,
                        &retry_bytes,
                        &retries_count,
                        &rate_limit_hits,
                        &transient_errors,
                        &last_ttfb_ms,
                        &negotiated_proto,
                    )
                    .await;
                    active_workers.fetch_sub(1, Ordering::Relaxed);

                    match res {
                        Ok(TaskResult::Finished) => {
                            scheduler
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .finish_task(&task, false);
                        }
                        Ok(TaskResult::FallbackSingleStreamDone) => {
                            let mut sched = scheduler.lock().unwrap_or_else(|e| e.into_inner());
                            sched.fallback_single_stream = true;
                            sched.pending.clear();
                            sched.mark_written(0, total_size);
                            sched.finish_task(&task, false);
                            break;
                        }
                        Err(TaskError::Retryable) => {
                            scheduler
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .finish_task(&task, true);
                        }
                        Err(TaskError::Fatal(msg)) => {
                            scheduler
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .finish_task(&task, true);
                            let mut err_slot =
                                fatal_error.lock().unwrap_or_else(|e| e.into_inner());
                            if err_slot.is_none() {
                                *err_slot = Some(msg);
                            }
                            break;
                        }
                    }
                }
            }));
        }

        // Loop supervisor: coleta métricas, persiste estado de retomada e alimenta o controlador adaptativo
        let mut last_tick = Instant::now();
        let mut last_goodput = 0u64;
        let mut last_rl = 0u64;
        let mut last_te = 0u64;
        let mut last_state_save = Instant::now();

        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let now = Instant::now();
            let dt = now.duration_since(last_tick);
            last_tick = now;

            let gp_total = goodput_bytes.load(Ordering::Relaxed);
            let active = active_workers.load(Ordering::Relaxed);
            let mem_used = budget.reserved_bytes();
            let rl_now = rate_limit_hits.load(Ordering::Relaxed);
            let te_now = transient_errors.load(Ordering::Relaxed);
            let ttfb = last_ttfb_ms.load(Ordering::Relaxed);
            if ttfb > 0 {
                metrics.record_ttfb(ttfb);
            }

            let delta_gp = gp_total.saturating_sub(last_goodput);
            last_goodput = gp_total;
            let delta_rl = rl_now.saturating_sub(last_rl) as u32;
            last_rl = rl_now;
            let delta_te = te_now.saturating_sub(last_te) as u32;
            last_te = te_now;

            let instant_bps = if dt.as_secs_f64() > 0.01 {
                delta_gp as f64 / dt.as_secs_f64()
            } else {
                0.0
            };

            metrics.record_progress(
                gp_total,
                active as u16,
                1,
                mem_used,
                spec.reference_capacity_bps,
            );

            let (done, has_work, completed_bytes) = {
                let sched = scheduler.lock().unwrap_or_else(|e| e.into_inner());
                (
                    sched.is_complete(),
                    sched.has_pending_or_splittable(),
                    sched.completed.completed_bytes(),
                )
            };

            if spec.adaptive && !done {
                let decision = controller.observe(Observation {
                    dt,
                    goodput_bps: instant_bps,
                    active_workers: active,
                    sample_ttfb_ms: (ttfb > 0).then_some(ttfb as f64),
                    rate_limit_hits: delta_rl,
                    transient_errors: delta_te,
                    memory_utilization: budget.utilization_ratio(),
                    has_pending_work: has_work,
                });
                target_streams.store(decision.target_concurrency, Ordering::Relaxed);
            }

            on_progress(ProgressSnapshot {
                completed_bytes: completed_bytes.min(spec.total_size),
                total_bytes: spec.total_size,
                resumed_bytes,
                speed_bps: metrics.telemetry.ewma_bps.max(instant_bps),
                active_connections: active as u16,
                buffer_memory_bytes: mem_used,
            });

            if spec.resume && now.duration_since(last_state_save) >= Duration::from_secs(2) {
                let snapshot = scheduler
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .completed
                    .clone();
                let _ = save_state(&state_path, &spec, &snapshot);
                last_state_save = now;
            }

            let err_now = fatal_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some();
            if done || cancel.load(Ordering::Relaxed) || err_now || handles.iter().all(|h| h.is_finished()) {
                break;
            }
        }

        for h in handles {
            let _ = h.await;
        }
    }

    // Sincroniza contadores de retry/rate-limit no MetricsCollector
    let total_retries = retries_count.load(Ordering::Relaxed) as u32;
    let total_rl = rate_limit_hits.load(Ordering::Relaxed) as u32;
    metrics.telemetry.retries = total_retries;
    metrics.telemetry.rate_limit_hits = total_rl;
    metrics.telemetry.retry_bytes = retry_bytes.load(Ordering::Relaxed);
    metrics.telemetry.wire_bytes =
        metrics.telemetry.goodput_bytes.saturating_add(metrics.telemetry.retry_bytes);
    metrics.set_protocol(
        negotiated_proto
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
    );

    if cancel.load(Ordering::Relaxed) {
        if spec.resume {
            let snapshot = scheduler
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .completed
                .clone();
            let _ = save_state(&state_path, &spec, &snapshot);
        }
        return Err("Download interrompido. O progresso parcial foi preservado para retomada.".into());
    }

    if let Some(err) = fatal_error.lock().unwrap_or_else(|e| e.into_inner()).take() {
        if spec.resume {
            let snapshot = scheduler
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .completed
                .clone();
            let _ = save_state(&state_path, &spec, &snapshot);
        }
        return Err(err);
    }

    let (is_complete, fallback_single) = {
        let sched = scheduler.lock().unwrap_or_else(|e| e.into_inner());
        (sched.is_complete(), sched.fallback_single_stream)
    };
    if !is_complete {
        if spec.resume {
            let snapshot = scheduler
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .completed
                .clone();
            let _ = save_state(&state_path, &spec, &snapshot);
        }
        return Err("Download incompleto: nem todos os intervalos foram confirmados.".into());
    }

    // Flush durável antes da verificação
    file.sync_all()
        .map_err(|e| format!("Falha ao sincronizar arquivo baixado no disco: {e}"))?;
    drop(file);

    // Verificação criptográfica nativa (SHA-256 ou MD5)
    let verify_start = Instant::now();
    let verified_hash = verify_downloaded_file(
        &part_path,
        spec.total_size,
        spec.expected_sha256.as_deref(),
        spec.expected_md5.as_deref(),
    )?;
    metrics.add_verify_ms(verify_start.elapsed().as_millis() as u64);

    // Publicação atômica sem sobrescrever arquivo existente
    publish_without_overwrite(&part_path, &spec.destination)?;
    let _ = fs::remove_file(&state_path);

    let telemetry = metrics.finalize(controller.is_saturated());
    Ok(DownloadOutcome {
        destination: spec.destination,
        total_size: spec.total_size,
        resumed_bytes,
        verified_hash,
        telemetry,
        fallback_single_stream: fallback_single,
    })
}

enum TaskResult {
    Finished,
    FallbackSingleStreamDone,
}

enum TaskError {
    Retryable,
    Fatal(String),
}

#[allow(clippy::too_many_arguments)]
async fn execute_range_task(
    client: &Client,
    url: &str,
    bearer_token: Option<&str>,
    total_size: u64,
    file: &Arc<File>,
    task: &Arc<ActiveTask>,
    scheduler: &Arc<Mutex<Scheduler>>,
    budget: &MemoryBudget,
    cancel: &Arc<AtomicBool>,
    goodput_bytes: &Arc<AtomicU64>,
    retry_bytes: &Arc<AtomicU64>,
    retries_count: &Arc<AtomicU64>,
    rate_limit_hits: &Arc<AtomicU64>,
    transient_errors: &Arc<AtomicU64>,
    last_ttfb_ms: &Arc<AtomicU64>,
    negotiated_proto: &Arc<Mutex<String>>,
) -> Result<TaskResult, TaskError> {
    const MAX_ATTEMPTS: u32 = 8;

    for attempt in 0..MAX_ATTEMPTS {
        if cancel.load(Ordering::Relaxed) {
            return Err(TaskError::Fatal("Download cancelado.".into()));
        }

        let start = task.cursor.load(Ordering::Acquire);
        let end_excl = task.end_exclusive.load(Ordering::Acquire);
        if start >= end_excl {
            return Ok(TaskResult::Finished);
        }
        let end_incl = end_excl - 1;

        let req_started = Instant::now();
        let mut req = client
            .get(url)
            .header(RANGE, format!("bytes={start}-{end_incl}"))
            .header(ACCEPT_ENCODING, "identity");
        if let Some(tok) = bearer_token {
            req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                retries_count.fetch_add(1, Ordering::Relaxed);
                transient_errors.fetch_add(1, Ordering::Relaxed);
                if attempt + 1 >= MAX_ATTEMPTS {
                    return Err(TaskError::Fatal(format!("Falha de rede no download: {e}")));
                }
                backoff_sleep(attempt, None).await;
                continue;
            }
        };

        let ttfb = req_started.elapsed().as_millis() as u64;
        last_ttfb_ms.store(ttfb, Ordering::Relaxed);

        let proto = match resp.version() {
            Version::HTTP_2 => "HTTP/2",
            Version::HTTP_3 => "HTTP/3",
            _ => "HTTP/1.1",
        };
        if let Ok(mut g) = negotiated_proto.lock() {
            *g = proto.to_string();
        }

        let status = resp.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            retries_count.fetch_add(1, Ordering::Relaxed);
            rate_limit_hits.fetch_add(1, Ordering::Relaxed);
            if attempt + 1 >= MAX_ATTEMPTS {
                return Err(TaskError::Fatal(
                    "Limite de taxa (HTTP 429) excedido repetidamente durante o download.".into(),
                ));
            }
            backoff_sleep(attempt, retry_after).await;
            continue;
        }

        if status.is_server_error() {
            retries_count.fetch_add(1, Ordering::Relaxed);
            transient_errors.fetch_add(1, Ordering::Relaxed);
            if attempt + 1 >= MAX_ATTEMPTS {
                return Err(TaskError::Fatal(format!(
                    "Servidor remoto retornou erro HTTP {} repetidamente.",
                    status.as_u16()
                )));
            }
            backoff_sleep(attempt, None).await;
            continue;
        }

        // Verifica consistência de ETag entre segmentos para detectar mutação remota
        if let Some(etag) = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
        {
            let mut sched = scheduler.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = &sched.observed_etag {
                if prev != &etag {
                    return Err(TaskError::Fatal(
                        "O arquivo remoto foi alterado durante o download (ETag divergente)."
                            .into(),
                    ));
                }
            } else {
                sched.observed_etag = Some(etag);
            }
        }

        // Servidor ignorou Range e devolveu 200 OK com arquivo inteiro: fallback seguro para single-stream!
        if status == StatusCode::OK {
            if start != 0 {
                // Só um worker no offset 0 assume o fallback completo
                scheduler
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .fallback_single_stream = true;
                return Err(TaskError::Retryable);
            }
            return stream_full_fallback(
                resp,
                total_size,
                file,
                budget,
                cancel,
                goodput_bytes,
            )
            .await;
        }

        if status != StatusCode::PARTIAL_CONTENT {
            return Err(TaskError::Fatal(format!(
                "Resposta inesperada do servidor para Range: HTTP {}",
                status.as_u16()
            )));
        }

        // Validação estrita RFC 9110 de `Content-Range: bytes S-E/TOTAL`
        let cr_hdr = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| {
                TaskError::Fatal("Resposta HTTP 206 sem cabeçalho Content-Range.".into())
            })?;
        validate_content_range(cr_hdr, start, end_incl, total_size)
            .map_err(TaskError::Fatal)?;

        // Leitura em streaming com escrita posicional e respeito ao limite atômico (tail splitting!)
        let mut body = resp.bytes_stream();
        let mut cursor = start;
        let mut stream_err = false;
        // Acumula até 512 KiB por syscall de escrita posicional (reduz overhead de I/O no SSD)
        let write_batch_cap: usize = 512 * 1024;
        let _permit = budget
            .acquire(write_batch_cap as u64)
            .await
            .map_err(TaskError::Fatal)?;
        let mut write_buf = Vec::with_capacity(write_batch_cap);
        let mut buf_start = cursor;

        while let Some(chunk_res) = body.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Err(TaskError::Fatal("Download cancelado.".into()));
            }
            let current_limit = task.end_exclusive.load(Ordering::Acquire);
            if cursor >= current_limit {
                // Nosso sufixo foi dividido (stolen) por outro worker! Parar exatamente no novo limite.
                break;
            }
            let bytes = match chunk_res {
                Ok(b) => b,
                Err(_) => {
                    stream_err = true;
                    break;
                }
            };
            if bytes.is_empty() {
                continue;
            }
            let allowed = (current_limit - cursor) as usize;
            let take = bytes.len().min(allowed);
            let slice = &bytes[..take];

            if write_buf.is_empty() {
                buf_start = cursor;
            }
            write_buf.extend_from_slice(slice);
            cursor += take as u64;

            if write_buf.len() >= write_batch_cap || cursor >= current_limit {
                let to_write = std::mem::take(&mut write_buf);
                let write_len = to_write.len() as u64;
                let f_clone = file.clone();
                let pos = buf_start;
                tokio::task::spawn_blocking(move || write_all_positional(&f_clone, pos, &to_write))
                    .await
                    .map_err(|e| TaskError::Fatal(format!("Falha na thread de escrita: {e}")))?
                    .map_err(|e| TaskError::Fatal(format!("Falha ao gravar no disco: {e}")))?;

                task.cursor.store(pos + write_len, Ordering::Release);
                goodput_bytes.fetch_add(write_len, Ordering::Relaxed);
                scheduler
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .mark_written(pos, pos + write_len);
                write_buf = Vec::with_capacity(write_batch_cap);
            }
            if take < bytes.len() {
                // Atingimos o novo limite de tail-splitting; encerra o stream limpo.
                break;
            }
        }

        if !write_buf.is_empty() {
            let write_len = write_buf.len() as u64;
            let f_clone = file.clone();
            let pos = buf_start;
            tokio::task::spawn_blocking(move || write_all_positional(&f_clone, pos, &write_buf))
                .await
                .map_err(|e| TaskError::Fatal(format!("Falha na thread de escrita: {e}")))?
                .map_err(|e| TaskError::Fatal(format!("Falha ao gravar no disco: {e}")))?;
            task.cursor.store(pos + write_len, Ordering::Release);
            goodput_bytes.fetch_add(write_len, Ordering::Relaxed);
            scheduler
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .mark_written(pos, pos + write_len);
        }

        let final_cur = task.cursor.load(Ordering::Acquire);
        let final_end = task.end_exclusive.load(Ordering::Acquire);
        if final_cur >= final_end {
            return Ok(TaskResult::Finished);
        }

        // Truncamento mid-body ou queda de conexão: retoma exatamente do cursor gravado!
        let _ = stream_err;
        retries_count.fetch_add(1, Ordering::Relaxed);
        transient_errors.fetch_add(1, Ordering::Relaxed);
        retry_bytes.fetch_add(0, Ordering::Relaxed);
        if attempt + 1 >= MAX_ATTEMPTS {
            return Err(TaskError::Fatal(
                "Conexão interrompida repetidamente antes do fim do segmento.".into(),
            ));
        }
        backoff_sleep(attempt, None).await;
    }

    Err(TaskError::Retryable)
}

async fn stream_full_fallback(
    resp: reqwest::Response,
    total_size: u64,
    file: &Arc<File>,
    budget: &MemoryBudget,
    cancel: &Arc<AtomicBool>,
    goodput_bytes: &Arc<AtomicU64>,
) -> Result<TaskResult, TaskError> {
    let _permit = budget
        .acquire(512 * 1024)
        .await
        .map_err(TaskError::Fatal)?;
    let mut body = resp.bytes_stream();
    let mut offset = 0u64;
    while let Some(chunk_res) = body.next().await {
        if cancel.load(Ordering::Relaxed) {
            return Err(TaskError::Fatal("Download cancelado.".into()));
        }
        let bytes = chunk_res.map_err(|e| TaskError::Fatal(format!("Queda no fallback HTTP 200: {e}")))?;
        if bytes.is_empty() {
            continue;
        }
        if offset + bytes.len() as u64 > total_size {
            return Err(TaskError::Fatal(
                "Servidor enviou mais bytes do que o tamanho esperado.".into(),
            ));
        }
        let data = bytes.to_vec();
        let len = data.len() as u64;
        let f_clone = file.clone();
        let pos = offset;
        tokio::task::spawn_blocking(move || write_all_positional(&f_clone, pos, &data))
            .await
            .map_err(|e| TaskError::Fatal(format!("Falha na escrita: {e}")))?
            .map_err(|e| TaskError::Fatal(format!("Falha ao gravar arquivo: {e}")))?;
        offset += len;
        goodput_bytes.fetch_add(len, Ordering::Relaxed);
    }
    if offset != total_size {
        return Err(TaskError::Fatal(format!(
            "Fallback HTTP 200 truncado: recebido {offset} de {total_size} bytes."
        )));
    }
    Ok(TaskResult::FallbackSingleStreamDone)
}

pub fn validate_content_range(
    raw: &str,
    expected_start: u64,
    expected_end_incl: u64,
    expected_total: u64,
) -> Result<(), String> {
    let spec = raw
        .strip_prefix("bytes ")
        .ok_or_else(|| format!("Content-Range inválido: {raw}"))?;
    let (range_part, total_part) = spec
        .split_once('/')
        .ok_or_else(|| format!("Content-Range sem total: {raw}"))?;
    let total: u64 = total_part
        .parse()
        .map_err(|_| format!("Total inválido em Content-Range: {raw}"))?;
    let (s, e) = range_part
        .split_once('-')
        .ok_or_else(|| format!("Intervalo inválido em Content-Range: {raw}"))?;
    let start: u64 = s
        .parse()
        .map_err(|_| format!("Início inválido em Content-Range: {raw}"))?;
    let end: u64 = e
        .parse()
        .map_err(|_| format!("Fim inválido em Content-Range: {raw}"))?;
    if start != expected_start || end != expected_end_incl || total != expected_total {
        return Err(format!(
            "Content-Range divergente: recebido {start}-{end}/{total}, esperado {expected_start}-{expected_end_incl}/{expected_total}"
        ));
    }
    Ok(())
}

fn write_all_positional(file: &File, mut offset: u64, mut buf: &[u8]) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        while !buf.is_empty() {
            let n = file.write_at(buf, offset)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "write_at retornou 0 bytes",
                ));
            }
            offset += n as u64;
            buf = &buf[n..];
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        while !buf.is_empty() {
            let n = file.seek_write(buf, offset)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "seek_write retornou 0 bytes",
                ));
            }
            offset += n as u64;
            buf = &buf[n..];
        }
        Ok(())
    }
}

fn verify_downloaded_file(
    part_path: &Path,
    expected_size: u64,
    expected_sha256: Option<&str>,
    expected_md5: Option<&str>,
) -> Result<Option<String>, String> {
    let meta =
        fs::metadata(part_path).map_err(|e| format!("Falha ao inspecionar arquivo parcial: {e}"))?;
    if meta.len() != expected_size {
        return Err(format!(
            "Tamanho final incorreto: esperado {expected_size} bytes, obtido {} bytes.",
            meta.len()
        ));
    }
    if expected_sha256.is_none() && expected_md5.is_none() {
        return Ok(None);
    }

    let mut f = File::open(part_path)
        .map_err(|e| format!("Falha ao abrir arquivo parcial para verificação: {e}"))?;
    let mut sha = expected_sha256.map(|_| Sha256::new());
    let mut md5 = expected_md5.map(|_| Md5::new());
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Falha ao ler arquivo para checksum: {e}"))?;
        if n == 0 {
            break;
        }
        if let Some(h) = sha.as_mut() {
            h.update(&buf[..n]);
        }
        if let Some(h) = md5.as_mut() {
            h.update(&buf[..n]);
        }
    }

    if let (Some(expected), Some(h)) = (expected_sha256, sha) {
        let actual: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "Falha de integridade SHA-256: esperado {expected}, obtido {actual}."
            ));
        }
        return Ok(Some(actual));
    }

    if let (Some(expected), Some(h)) = (expected_md5, md5) {
        let actual: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "Falha de integridade MD5: esperado {expected}, obtido {actual}."
            ));
        }
        return Ok(Some(actual));
    }

    Ok(None)
}

fn publish_without_overwrite(part_path: &Path, destination: &Path) -> Result<(), String> {
    if destination.exists() {
        return Err(
            "Arquivo de destino surgiu durante o download; cópia preservada sem sobrescrever."
                .into(),
        );
    }
    // `hard_link` falha atomicamente com EEXIST se `destination` já existir!
    match fs::hard_link(part_path, destination) {
        Ok(()) => {
            let _ = fs::remove_file(part_path);
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(
            "Arquivo de destino já existe; cópia preservada sem sobrescrever.".into(),
        ),
        Err(_) => {
            // Fallback para filesystems sem hard_link (ex: exFAT em SSD externo)
            if destination.exists() {
                return Err(
                    "Arquivo de destino já existe; cópia preservada sem sobrescrever.".into(),
                );
            }
            fs::rename(part_path, destination)
                .map_err(|e| format!("Falha ao publicar arquivo baixado: {e}"))
        }
    }
}

pub fn sidecar_paths(destination: &Path) -> (PathBuf, PathBuf) {
    let name = destination
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let part = destination.with_file_name(format!(".{name}.rsend-dl.part"));
    let state = destination.with_file_name(format!(".{name}.rsend-dl.state.json"));
    (part, state)
}

fn save_state(path: &Path, spec: &DownloadSpec, completed: &IntervalSet) -> Result<(), String> {
    let state = DownloadStateFile {
        version: 1,
        total_size: spec.total_size,
        remote_revision: spec.remote_revision.clone(),
        expected_md5: spec.expected_md5.clone(),
        expected_sha256: spec.expected_sha256.clone(),
        completed: completed.clone(),
    };
    let tmp = path.with_extension("json.tmp");
    let raw = serde_json::to_vec(&state).map_err(|e| e.to_string())?;
    fs::write(&tmp, raw).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

async fn backoff_sleep(attempt: u32, retry_after_secs: Option<u64>) {
    let base_ms = if let Some(s) = retry_after_secs {
        s.min(30) * 1000
    } else {
        (250u64 << attempt.min(6)).min(15_000)
    };
    let jitter = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_millis()) as u64)
        % 200;
    tokio::time::sleep(Duration::from_millis(base_ms + jitter)).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::net_sim::{FaultPlan, NetworkProfile, SimServer, SyntheticFile};

    fn make_spec(server: &SimServer, file: &SyntheticFile, dest: PathBuf) -> DownloadSpec {
        DownloadSpec {
            url: format!("{}/drive/v3/files/{}?alt=media", server.base_url(), file.id),
            bearer_token: None,
            destination: dest,
            total_size: file.size,
            expected_md5: Some(file.md5_hex.clone()),
            expected_sha256: Some(file.sha256_hex.clone()),
            remote_revision: Some(file.revision.clone()),
            initial_streams: 4,
            max_streams: 8,
            chunk_bytes: 2 * MIB,
            adaptive: true,
            mode: PerformanceMode::Automatic,
            protocol: HttpProtocol::Http1Only,
            resume: true,
            reference_capacity_bps: None,
        }
    }

    #[tokio::test]
    async fn downloads_segmented_file_with_non_multiple_size_and_verifies_sha256() {
        let size = 11 * MIB + 137_219; // tamanho não-múltiplo
        let f = SyntheticFile::new("f-seg", "clip.mov", size, 19);
        let server = SimServer::start(NetworkProfile::unlimited(), vec![f.clone()])
            .await
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("clip.mov");
        let client = build_download_client(HttpProtocol::Http1Only, 16).unwrap();
        let budget = MemoryBudget::new(32 * MIB);
        let cancel = Arc::new(AtomicBool::new(false));

        let out = download_file(&client, make_spec(&server, &f, dest.clone()), budget.clone(), cancel, |_| {})
            .await
            .unwrap();
        assert_eq!(out.total_size, size);
        assert_eq!(out.verified_hash.as_deref(), Some(f.sha256_hex.as_str()));
        assert_eq!(fs::metadata(&dest).unwrap().len(), size);
        assert_eq!(budget.reserved_bytes(), 0);
        assert!(budget.peak_bytes() <= budget.capacity_bytes());
    }

    #[tokio::test]
    async fn handles_zero_byte_file_and_refuses_overwrite() {
        let f = SyntheticFile::new("f-zero", "empty.txt", 0, 1);
        let server = SimServer::start(NetworkProfile::unlimited(), vec![f.clone()])
            .await
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("empty.txt");
        let client = build_download_client(HttpProtocol::Http1Only, 4).unwrap();
        let out = download_file(
            &client,
            make_spec(&server, &f, dest.clone()),
            MemoryBudget::new(16 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out.total_size, 0);
        assert_eq!(fs::metadata(&dest).unwrap().len(), 0);

        // Segunda tentativa deve recusar sobrescrita
        let err = download_file(
            &client,
            make_spec(&server, &f, dest),
            MemoryBudget::new(16 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err.contains("já existe"));
    }

    #[tokio::test]
    async fn recovers_from_429_503_and_mid_body_connection_drop() {
        let f = SyntheticFile::new("f-fault", "raw.braw", 6 * MIB + 777, 42);
        let mut profile = NetworkProfile::unlimited();
        profile.faults = FaultPlan {
            inject_429_count: 1,
            inject_503_count: 1,
            drop_connection_once: true,
            ..FaultPlan::default()
        };
        let server = SimServer::start(profile, vec![f.clone()]).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("raw.braw");
        let client = build_download_client(HttpProtocol::Http1Only, 8).unwrap();

        let out = download_file(
            &client,
            make_spec(&server, &f, dest.clone()),
            MemoryBudget::new(32 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out.verified_hash.as_deref(), Some(f.sha256_hex.as_str()));
        assert!(out.telemetry.retries >= 2);
        assert!(out.telemetry.rate_limit_hits >= 1);
    }

    #[tokio::test]
    async fn falls_back_cleanly_when_server_ignores_range_with_200() {
        let f = SyntheticFile::new("f-200", "full.bin", 3 * MIB + 33, 5);
        let mut profile = NetworkProfile::unlimited();
        profile.faults.ignore_range_with_200 = true;
        let server = SimServer::start(profile, vec![f.clone()]).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("full.bin");
        let client = build_download_client(HttpProtocol::Http1Only, 8).unwrap();

        let out = download_file(
            &client,
            make_spec(&server, &f, dest),
            MemoryBudget::new(32 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert!(out.fallback_single_stream);
        assert_eq!(out.verified_hash.as_deref(), Some(f.sha256_hex.as_str()));
    }

    #[tokio::test]
    async fn detects_remote_file_mutation_and_invalid_content_range() {
        let f = SyntheticFile::new("f-mut", "changing.mov", 8 * MIB, 11);
        let mut p1 = NetworkProfile::unlimited();
        p1.faults.mutate_remote_after_first_get = true;
        let s1 = SimServer::start(p1, vec![f.clone()]).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let client = build_download_client(HttpProtocol::Http1Only, 8).unwrap();
        let mut spec1 = make_spec(&s1, &f, dir.path().join("mut.mov"));
        spec1.initial_streams = 2;
        spec1.max_streams = 2;
        let err1 = download_file(
            &client,
            spec1,
            MemoryBudget::new(16 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err1.contains("alterado") || err1.contains("integridade"));

        let mut p2 = NetworkProfile::unlimited();
        p2.faults.invalid_content_range = true;
        let s2 = SimServer::start(p2, vec![f.clone()]).await.unwrap();
        let err2 = download_file(
            &client,
            make_spec(&s2, &f, dir.path().join("badcr.mov")),
            MemoryBudget::new(16 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err2.contains("Content-Range"));
    }

    #[tokio::test]
    async fn resumes_multi_stream_download_after_cancellation() {
        let f = SyntheticFile::new("f-res", "resume.bin", 12 * MIB, 23);
        let profile = NetworkProfile::from_mbps(80, 40, 10);
        let server = SimServer::start(profile, vec![f.clone()]).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("resume.bin");
        let client = build_download_client(HttpProtocol::Http1Only, 8).unwrap();

        // 1ª execução: cancela no meio assim que passar de 2 MiB
        let cancel1 = Arc::new(AtomicBool::new(false));
        let cancel_trigger = cancel1.clone();
        let err = download_file(
            &client,
            make_spec(&server, &f, dest.clone()),
            MemoryBudget::new(32 * MIB),
            cancel1,
            move |p| {
                if p.completed_bytes >= 2 * MIB {
                    cancel_trigger.store(true, Ordering::Relaxed);
                }
            },
        )
        .await
        .unwrap_err();
        assert!(err.contains("interrompido"));
        assert!(!dest.exists());

        // 2ª execução: retoma aproveitando o que já foi gravado!
        let out = download_file(
            &client,
            make_spec(&server, &f, dest.clone()),
            MemoryBudget::new(32 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert!(out.resumed_bytes > 0);
        assert_eq!(out.verified_hash.as_deref(), Some(f.sha256_hex.as_str()));
        assert_eq!(fs::metadata(&dest).unwrap().len(), f.size);
    }

    #[tokio::test]
    async fn supports_http2_prior_knowledge_against_sim_server() {
        let f = SyntheticFile::new("f-h2", "h2.bin", 6 * MIB + 512, 9);
        let server = SimServer::start(NetworkProfile::unlimited(), vec![f.clone()])
            .await
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("h2.bin");
        let client = build_download_client(HttpProtocol::Http2PriorKnowledge, 8).unwrap();
        let mut spec = make_spec(&server, &f, dest);
        spec.protocol = HttpProtocol::Http2PriorKnowledge;
        let out = download_file(
            &client,
            spec,
            MemoryBudget::new(32 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out.telemetry.protocol, "HTTP/2");
        assert_eq!(out.verified_hash.as_deref(), Some(f.sha256_hex.as_str()));
    }
}
