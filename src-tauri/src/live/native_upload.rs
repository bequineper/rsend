//! Motor Nativo Rust de Upload Resumível em Pipeline (Fase IV).
//!
//! Projetado especificamente para a semântica oficial da Google Drive API v3:
//! - Upload resumível de 1 arquivo é estritamente sequencial, em múltiplos de 256 KiB (exceto o bloco final);
//! - **Double-buffering assíncrono** (producer lendo SSD em `spawn_blocking` enquanto consumer envia o bloco anterior);
//! - **SHA-256 incremental inline na 1ª passagem** — elimina 100% da leitura prévia bloqueante do RSend 0.6.0!
//! - Mantém 3 cursores separados (`read_offset`, `hash_offset`, `acked_offset`) para que retries ou ACKs `308`
//!   parciais jamais corrompam o hash incremental;
//! - Cliente HTTP persistente (HTTP/1.1 padrão + opção HTTP/2 para comparação A/B);
//! - Recuperação automática via sondagem `Content-Range: bytes */TOTAL`, backoff exponencial + jitter em 429/5xx,
//!   e reinício seguro de sessão expirada (`404`/`410`);
//! - Integrado ao `MemoryBudget` global e dimensionamento dinâmico de chunk do `AdaptiveController`.

use super::adaptive::{
    AdaptiveConfig, AdaptiveController, Observation, TransferDirection, WorkloadKind, align_chunk_bytes,
};
use super::metrics::{MetricsCollector, TransferTelemetry};
use super::native_download::HttpProtocol;
use super::resource::{MemoryBudget, PerformanceMode};
use reqwest::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, LOCATION, RANGE};
use reqwest::{Client, StatusCode, Version};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

const KIB_256: u64 = 256 * 1024;
const MIB: u64 = 1024 * 1024;

#[derive(Clone, Debug)]
pub struct UploadSpec {
    /// URL base do endpoint resumível, ex: `https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&supportsAllDrives=true&fields=id,name,size,sha256Checksum,md5Checksum`
    pub initiate_url: String,
    pub bearer_token: Option<String>,
    pub source: PathBuf,
    pub remote_name: String,
    pub parent_id: Option<String>,
    pub chunk_bytes: u64,
    pub adaptive: bool,
    pub mode: PerformanceMode,
    pub protocol: HttpProtocol,
    pub resume_state_path: Option<PathBuf>,
    pub reference_capacity_bps: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct UploadOutcome {
    pub remote_id: String,
    pub total_size: u64,
    pub resumed_bytes: u64,
    pub sha256_hex: String,
    pub telemetry: TransferTelemetry,
    pub session_restarts: u32,
}

#[derive(Clone, Debug)]
pub struct UploadProgress {
    pub acked_bytes: u64,
    pub total_bytes: u64,
    pub resumed_bytes: u64,
    pub speed_bps: f64,
    pub current_chunk_bytes: u64,
    pub buffer_memory_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedUploadSession {
    version: u32,
    source_size: u64,
    source_mtime_secs: u64,
    remote_name: String,
    session_uri: String,
    acked_offset: u64,
}

/// Constrói cliente HTTP persistente otimizado para upload resumível (sem seguir 308 como redirect!).
pub fn build_upload_client(protocol: HttpProtocol, pool_max: usize) -> Result<Client, String> {
    let mut builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(pool_max.clamp(4, 32))
        .pool_idle_timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(180));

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
        .map_err(|e| format!("Falha ao inicializar cliente HTTP de upload: {e}"))
}

/// Executa upload resumível em pipeline double-buffered com SHA-256 inline de passagem única.
pub async fn upload_file<F>(
    client: &Client,
    spec: UploadSpec,
    budget: MemoryBudget,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<UploadOutcome, String>
where
    F: FnMut(UploadProgress) + Send + 'static,
{
    let meta = fs::metadata(&spec.source)
        .map_err(|e| format!("Falha ao inspecionar arquivo local de origem: {e}"))?;
    if !meta.is_file() {
        return Err("Origem de upload não é um arquivo regular.".into());
    }
    let total_size = meta.len();
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());

    let proto_label = match spec.protocol {
        HttpProtocol::Http1Only => "HTTP/1.1",
        HttpProtocol::Http2PriorKnowledge => "HTTP/2",
        HttpProtocol::Auto => "HTTP/auto",
    };
    let mut metrics = MetricsCollector::new("native-rust-upload", proto_label);

    let mut adaptive_cfg = AdaptiveConfig::default_for(
        TransferDirection::Upload,
        WorkloadKind::SingleLarge,
        spec.mode,
        budget.capacity_bytes(),
    );
    let max_chunk_by_budget = (budget.capacity_bytes() / 2).clamp(KIB_256, 128 * MIB);
    adaptive_cfg.max_chunk_bytes = adaptive_cfg.max_chunk_bytes.min(max_chunk_by_budget);
    let initial_chunk = align_chunk_bytes(
        spec.chunk_bytes,
        KIB_256,
        adaptive_cfg.max_chunk_bytes,
    );
    adaptive_cfg.initial_chunk_bytes = initial_chunk;
    let mut controller = AdaptiveController::new(adaptive_cfg);
    let mut current_chunk = initial_chunk;

    // Tenta restaurar sessão resumível existente
    let mut session_uri: Option<String> = None;
    let mut acked_offset = 0u64;
    let mut resumed_bytes = 0u64;

    if let Some(state_path) = &spec.resume_state_path
        && let Ok(raw) = fs::read_to_string(state_path)
        && let Ok(saved) = serde_json::from_str::<SavedUploadSession>(&raw)
        && saved.version == 1
        && saved.source_size == total_size
        && saved.source_mtime_secs == mtime_secs
        && saved.remote_name == spec.remote_name
        && let Ok(ProbeResult::Offset(off)) =
            probe_session(client, &saved.session_uri, spec.bearer_token.as_deref(), total_size)
                .await
    {
        session_uri = Some(saved.session_uri);
        acked_offset = off.min(total_size);
        resumed_bytes = acked_offset;
    }

    metrics.set_resumed_bytes(resumed_bytes);

    let auth_start = Instant::now();
    let mut session_uri = match session_uri {
        Some(uri) => uri,
        None => initiate_session(client, &spec, total_size, &mut metrics).await?,
    };
    metrics.add_auth_and_list_ms(auth_start.elapsed().as_millis() as u64);

    if let Some(state_path) = &spec.resume_state_path {
        let _ = save_upload_state(state_path, total_size, mtime_secs, &spec.remote_name, &session_uri, acked_offset);
    }

    // Arquivo de tamanho zero: finaliza diretamente com `bytes */0`
    if total_size == 0 {
        metrics.mark_transfer_start();
        let meta_json = finalize_zero_byte_upload(client, &session_uri, spec.bearer_token.as_deref()).await?;
        let empty_sha: String = Sha256::digest([]).iter().map(|b| format!("{b:02x}")).collect();
        verify_remote_metadata(&meta_json, 0, &empty_sha)?;
        if let Some(p) = &spec.resume_state_path {
            let _ = fs::remove_file(p);
        }
        let tel = metrics.finalize(false);
        return Ok(UploadOutcome {
            remote_id: meta_json["id"].as_str().unwrap_or("").to_owned(),
            total_size: 0,
            resumed_bytes: 0,
            sha256_hex: empty_sha,
            telemetry: tel,
            session_restarts: 0,
        });
    }

    // Prepara o hasher incremental: se retomou de > 0, alimenta os bytes [0..acked_offset) uma vez.
    let mut hasher = Sha256::new();
    let mut hash_offset = 0u64;
    if acked_offset > 0 {
        let h_start = Instant::now();
        let src_clone = spec.source.clone();
        let prefix_len = acked_offset;
        hasher = tokio::task::spawn_blocking(move || hash_prefix(&src_clone, prefix_len))
            .await
            .map_err(|e| format!("Falha ao calcular hash do prefixo retomado: {e}"))??;
        hash_offset = acked_offset;
        metrics.add_hash_ms(h_start.elapsed().as_millis() as u64);
    }

    metrics.mark_transfer_start();

    let mut session_restarts = 0u32;
    const MAX_SESSION_RESTARTS: u32 = 2;
    const MAX_CHUNK_RETRIES: u32 = 8;

    let mut goodput_sent = 0u64;
    let mut completed_meta: Option<serde_json::Value> = None;

    // Pré-leitura assíncrona (double-buffering):
    // Enquanto o consumer envia `current_buf`, `prefetch_task` já lê o próximo chunk do SSD!
    type PrefetchHandle = tokio::task::JoinHandle<Result<(u64, Vec<u8>), String>>;
    let mut prefetch_task: Option<PrefetchHandle> = None;

    while acked_offset < total_size {
        if cancel.load(Ordering::Relaxed) {
            if let Some(p) = &spec.resume_state_path {
                let _ = save_upload_state(p, total_size, mtime_secs, &spec.remote_name, &session_uri, acked_offset);
            }
            return Err("Upload interrompido. A sessão resumível foi salva para retomada.".into());
        }

        // Reserva memória no orçamento global para o bloco atual
        let chunk_len = ((total_size - acked_offset).min(current_chunk)) as usize;
        let _cur_permit = budget.acquire(chunk_len as u64).await?;

        // Obtém dados de [acked_offset .. acked_offset + chunk_len): reaproveita prefetch se alinhado!
        let chunk_data = match prefetch_task.take() {
            Some(handle) => {
                let (pref_off, pref_buf) = handle
                    .await
                    .map_err(|e| format!("Falha na thread de pré-leitura do SSD: {e}"))??;
                if pref_off == acked_offset && pref_buf.len() == chunk_len {
                    pref_buf
                } else {
                    read_chunk_blocking(spec.source.clone(), acked_offset, chunk_len).await?
                }
            }
            None => read_chunk_blocking(spec.source.clone(), acked_offset, chunk_len).await?,
        };

        // Atualiza SHA-256 inline SEM duplicar bytes em caso de retry ou ACK parcial!
        let chunk_end = acked_offset + chunk_data.len() as u64;
        if chunk_end > hash_offset {
            let fresh_start = hash_offset.saturating_sub(acked_offset) as usize;
            if fresh_start < chunk_data.len() {
                let h_t0 = Instant::now();
                hasher.update(&chunk_data[fresh_start..]);
                hash_offset = chunk_end;
                metrics.add_hash_ms(h_t0.elapsed().as_millis() as u64);
            }
        }

        // Dispara pré-leitura do PRÓXIMO bloco em paralelo com o PUT HTTP (double-buffering!)
        let next_offset = chunk_end;
        let next_len = ((total_size - next_offset).min(current_chunk)) as usize;
        let _next_permit = if next_len > 0 {
            if let Some(p) = budget.try_acquire(next_len as u64) {
                let src_for_prefetch = spec.source.clone();
                prefetch_task = Some(tokio::task::spawn_blocking(move || {
                    read_exact_at(&src_for_prefetch, next_offset, next_len)
                        .map(|b| (next_offset, b))
                }));
                Some(p)
            } else {
                None
            }
        } else {
            None
        };

        // Envia o chunk atual com retry, sondagem 308 e recuperação de 404/410
        let mut attempt = 0u32;
        let mut chunk_acked = false;
        let mut chunk_rate_limits = 0u32;
        let mut chunk_errors = 0u32;
        let send_started = Instant::now();

        while !chunk_acked {
            if cancel.load(Ordering::Relaxed) {
                if let Some(p) = &spec.resume_state_path {
                    let _ = save_upload_state(p, total_size, mtime_secs, &spec.remote_name, &session_uri, acked_offset);
                }
                return Err("Upload interrompido. A sessão resumível foi salva para retomada.".into());
            }

            let range_end = acked_offset + chunk_data.len() as u64 - 1;
            let content_range = format!("bytes {acked_offset}-{range_end}/{total_size}");
            let mut req = client
                .put(&session_uri)
                .header(CONTENT_LENGTH, chunk_data.len().to_string())
                .header(CONTENT_RANGE, &content_range)
                .body(chunk_data.clone());
            if let Some(tok) = &spec.bearer_token {
                req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
            }

            let req_t0 = Instant::now();
            match req.send().await {
                Ok(resp) => {
                    let ttfb_ms = req_t0.elapsed().as_millis() as u64;
                    metrics.record_ttfb(ttfb_ms);
                    let proto = match resp.version() {
                        Version::HTTP_2 => "HTTP/2",
                        Version::HTTP_3 => "HTTP/3",
                        _ => "HTTP/1.1",
                    };
                    metrics.set_protocol(proto);

                    let status = resp.status();
                    if status == StatusCode::OK || status == StatusCode::CREATED {
                        let json: serde_json::Value = resp
                            .json()
                            .await
                            .map_err(|e| format!("Falha ao decodificar resposta final do upload: {e}"))?;
                        goodput_sent += chunk_data.len() as u64;
                        acked_offset = total_size;
                        completed_meta = Some(json);
                        chunk_acked = true;
                    } else if status.as_u16() == 308 {
                        let new_ack = parse_308_range(resp.headers().get(RANGE))
                            .unwrap_or(acked_offset);
                        if new_ack <= acked_offset {
                            // Servidor não avançou: tratar como retry transitório
                            attempt += 1;
                            chunk_errors += 1;
                            metrics.record_retry(chunk_data.len() as u64, false);
                            if attempt >= MAX_CHUNK_RETRIES {
                                return Err("Servidor 308 não confirmou avanço do bloco enviado.".into());
                            }
                            backoff_sleep(attempt, None).await;
                            continue;
                        }
                        let advanced = new_ack.saturating_sub(acked_offset);
                        goodput_sent += advanced;
                        // Se foi ACK parcial, contabiliza a porção não confirmada como retry_bytes
                        if new_ack < chunk_end {
                            let wasted = chunk_end - new_ack;
                            metrics.record_retry(wasted, false);
                            // Prefetch atual não está mais alinhado ao novo offset parcial!
                            if let Some(h) = prefetch_task.take() {
                                h.abort();
                            }
                        }
                        acked_offset = new_ack;
                        chunk_acked = true;
                    } else if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
                        // Sessão expirada: reinicia sessão limpa desde offset 0 (até MAX_SESSION_RESTARTS)
                        if session_restarts >= MAX_SESSION_RESTARTS {
                            return Err(format!(
                                "Sessão de upload expirou repetidamente (HTTP {}).",
                                status.as_u16()
                            ));
                        }
                        session_restarts += 1;
                        metrics.record_retry(acked_offset + chunk_data.len() as u64, false);
                        if let Some(h) = prefetch_task.take() {
                            h.abort();
                        }
                        session_uri =
                            initiate_session(client, &spec, total_size, &mut metrics).await?;
                        acked_offset = 0;
                        chunk_acked = true; // sai do loop do chunk para reiniciar em 0
                    } else if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                        let is_rl = status == StatusCode::TOO_MANY_REQUESTS;
                        let retry_after = resp
                            .headers()
                            .get("retry-after")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.parse::<u64>().ok());
                        attempt += 1;
                        if is_rl {
                            chunk_rate_limits += 1;
                        } else {
                            chunk_errors += 1;
                        }
                        metrics.record_retry(chunk_data.len() as u64, is_rl);
                        if attempt >= MAX_CHUNK_RETRIES {
                            return Err(format!(
                                "Erro HTTP {} persistente durante upload resumível.",
                                status.as_u16()
                            ));
                        }
                        backoff_sleep(attempt, retry_after).await;
                        // Sonda o offset real no servidor antes de reenviar!
                        match probe_session(
                            client,
                            &session_uri,
                            spec.bearer_token.as_deref(),
                            total_size,
                        )
                        .await
                        {
                            Ok(ProbeResult::Completed(json)) => {
                                goodput_sent += total_size.saturating_sub(acked_offset);
                                acked_offset = total_size;
                                completed_meta = Some(json);
                                chunk_acked = true;
                            }
                            Ok(ProbeResult::Offset(off)) if off > acked_offset => {
                                goodput_sent += off - acked_offset;
                                acked_offset = off;
                                if let Some(h) = prefetch_task.take() {
                                    h.abort();
                                }
                                chunk_acked = true;
                            }
                            Ok(ProbeResult::Expired) => {
                                if session_restarts >= MAX_SESSION_RESTARTS {
                                    return Err("Sessão de upload expirada durante recuperação.".into());
                                }
                                session_restarts += 1;
                                if let Some(h) = prefetch_task.take() {
                                    h.abort();
                                }
                                session_uri =
                                    initiate_session(client, &spec, total_size, &mut metrics)
                                        .await?;
                                acked_offset = 0;
                                chunk_acked = true;
                            }
                            _ => {}
                        }
                    } else {
                        return Err(format!(
                            "Resposta inesperada durante upload: HTTP {}",
                            status.as_u16()
                        ));
                    }
                }
                Err(e) => {
                    attempt += 1;
                    chunk_errors += 1;
                    metrics.record_retry(chunk_data.len() as u64, false);
                    if attempt >= MAX_CHUNK_RETRIES {
                        return Err(format!("Falha de rede durante upload resumível: {e}"));
                    }
                    backoff_sleep(attempt, None).await;
                    if let Ok(ProbeResult::Offset(off)) = probe_session(
                        client,
                        &session_uri,
                        spec.bearer_token.as_deref(),
                        total_size,
                    )
                    .await
                        && off > acked_offset
                    {
                        goodput_sent += off - acked_offset;
                        acked_offset = off;
                        if let Some(h) = prefetch_task.take() {
                            h.abort();
                        }
                        chunk_acked = true;
                    }
                }
            }
        }

        let elapsed = send_started.elapsed();
        let mem_used = budget.reserved_bytes();
        metrics.record_progress(
            goodput_sent,
            1,
            1,
            mem_used,
            spec.reference_capacity_bps,
        );

        if spec.adaptive && acked_offset < total_size {
            let chunk_bps = if elapsed.as_secs_f64() > 0.005 {
                chunk_data.len() as f64 / elapsed.as_secs_f64()
            } else {
                0.0
            };
            let decision = controller.observe(Observation {
                dt: elapsed,
                goodput_bps: chunk_bps,
                active_workers: 1,
                sample_ttfb_ms: metrics.telemetry.ttfb_ms.map(|v| v as f64),
                rate_limit_hits: chunk_rate_limits,
                transient_errors: chunk_errors,
                memory_utilization: budget.utilization_ratio(),
                has_pending_work: acked_offset < total_size,
            });
            current_chunk = decision.recommended_chunk_bytes;
        }

        if let Some(p) = &spec.resume_state_path {
            let _ = save_upload_state(p, total_size, mtime_secs, &spec.remote_name, &session_uri, acked_offset);
        }

        on_progress(UploadProgress {
            acked_bytes: acked_offset.min(total_size),
            total_bytes: total_size,
            resumed_bytes,
            speed_bps: metrics.telemetry.ewma_bps.max(metrics.telemetry.mean_goodput_bps),
            current_chunk_bytes: current_chunk,
            buffer_memory_bytes: mem_used,
        });
    }

    if let Some(h) = prefetch_task.take() {
        h.abort();
    }

    // Se algum suffix ainda não entrou no hasher (ex: retomada já no fim), garante hash completo
    if hash_offset < total_size {
        let h_start = Instant::now();
        let src_clone = spec.source.clone();
        let tail = read_chunk_blocking(src_clone, hash_offset, (total_size - hash_offset) as usize).await?;
        hasher.update(&tail);
        metrics.add_hash_ms(h_start.elapsed().as_millis() as u64);
    }
    let sha256_hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();

    let meta_json = completed_meta.ok_or_else(|| {
        "Upload atingiu o final do arquivo sem metadados de confirmação do servidor.".to_string()
    })?;

    let verify_t0 = Instant::now();
    verify_remote_metadata(&meta_json, total_size, &sha256_hex)?;
    metrics.add_verify_ms(verify_t0.elapsed().as_millis() as u64);

    if let Some(p) = &spec.resume_state_path {
        let _ = fs::remove_file(p);
    }

    let telemetry = metrics.finalize(controller.is_saturated());
    Ok(UploadOutcome {
        remote_id: meta_json["id"].as_str().unwrap_or("").to_owned(),
        total_size,
        resumed_bytes,
        sha256_hex,
        telemetry,
        session_restarts,
    })
}

async fn initiate_session(
    client: &Client,
    spec: &UploadSpec,
    total_size: u64,
    metrics: &mut MetricsCollector,
) -> Result<String, String> {
    let mut body = serde_json::json!({ "name": spec.remote_name });
    if let Some(parent) = &spec.parent_id {
        body["parents"] = serde_json::json!([parent]);
    }
    const MAX_INIT_ATTEMPTS: u32 = 6;
    for attempt in 0..MAX_INIT_ATTEMPTS {
        let mut req = client
            .post(&spec.initiate_url)
            .header(CONTENT_TYPE, "application/json; charset=UTF-8")
            .header("X-Upload-Content-Type", "application/octet-stream")
            .header("X-Upload-Content-Length", total_size.to_string())
            .json(&body);
        if let Some(tok) = &spec.bearer_token {
            req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
        }
        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                return resp
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        "Resposta de início de upload sem cabeçalho Location.".to_string()
                    });
            }
            Ok(resp)
                if resp.status() == StatusCode::TOO_MANY_REQUESTS
                    || resp.status().is_server_error() =>
            {
                let is_rl = resp.status() == StatusCode::TOO_MANY_REQUESTS;
                let retry_after = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok());
                metrics.record_retry(0, is_rl);
                if attempt + 1 >= MAX_INIT_ATTEMPTS {
                    return Err(format!(
                        "Falha ao iniciar sessão de upload após retentativas: HTTP {}",
                        resp.status().as_u16()
                    ));
                }
                backoff_sleep(attempt, retry_after).await;
            }
            Ok(resp) => {
                return Err(format!(
                    "Falha ao iniciar sessão de upload: HTTP {}",
                    resp.status().as_u16()
                ));
            }
            Err(e) => {
                metrics.record_retry(0, false);
                if attempt + 1 >= MAX_INIT_ATTEMPTS {
                    return Err(format!("Falha ao iniciar sessão de upload resumível: {e}"));
                }
                backoff_sleep(attempt, None).await;
            }
        }
    }
    Err("Falha ao iniciar sessão de upload resumível.".to_string())
}

enum ProbeResult {
    Offset(u64),
    Completed(serde_json::Value),
    Expired,
}

async fn probe_session(
    client: &Client,
    session_uri: &str,
    bearer_token: Option<&str>,
    total_size: u64,
) -> Result<ProbeResult, String> {
    let mut req = client
        .put(session_uri)
        .header(CONTENT_LENGTH, "0")
        .header(CONTENT_RANGE, format!("bytes */{total_size}"));
    if let Some(tok) = bearer_token {
        req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Falha na sondagem de sessão resumível: {e}"))?;
    let status = resp.status();
    if status == StatusCode::OK || status == StatusCode::CREATED {
        let json: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("Falha ao ler confirmação na sondagem: {e}"))?;
        return Ok(ProbeResult::Completed(json));
    }
    if status.as_u16() == 308 {
        let off = parse_308_range(resp.headers().get(RANGE)).unwrap_or(0);
        return Ok(ProbeResult::Offset(off));
    }
    if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
        return Ok(ProbeResult::Expired);
    }
    Err(format!("Sondagem retornou HTTP {}", status.as_u16()))
}

async fn finalize_zero_byte_upload(
    client: &Client,
    session_uri: &str,
    bearer_token: Option<&str>,
) -> Result<serde_json::Value, String> {
    let mut req = client
        .put(session_uri)
        .header(CONTENT_LENGTH, "0")
        .header(CONTENT_RANGE, "bytes */0");
    if let Some(tok) = bearer_token {
        req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Falha ao finalizar upload de 0 bytes: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Servidor rejeitou upload de 0 bytes: HTTP {}",
            resp.status().as_u16()
        ));
    }
    resp.json::<serde_json::Value>()
        .await
        .map_err(|e| format!("Resposta inválida em upload de 0 bytes: {e}"))
}

pub fn parse_308_range(header: Option<&reqwest::header::HeaderValue>) -> Option<u64> {
    let raw = header?.to_str().ok()?;
    let spec = raw.strip_prefix("bytes=")?;
    let (start_s, end_s) = spec.split_once('-')?;
    let start: u64 = start_s.parse().ok()?;
    let end: u64 = end_s.parse().ok()?;
    if start != 0 {
        return None;
    }
    end.checked_add(1)
}

fn verify_remote_metadata(
    meta: &serde_json::Value,
    expected_size: u64,
    expected_sha256: &str,
) -> Result<(), String> {
    if let Some(size_str) = meta["size"].as_str() {
        let remote_size: u64 = size_str
            .parse()
            .map_err(|_| format!("Tamanho remoto inválido: {size_str}"))?;
        if remote_size != expected_size {
            return Err(format!(
                "Tamanho confirmado pelo servidor ({remote_size}) diverge do arquivo local ({expected_size})."
            ));
        }
    }
    if let Some(remote_sha) = meta["sha256Checksum"].as_str()
        && !remote_sha.eq_ignore_ascii_case(expected_sha256)
    {
        return Err(format!(
            "Falha de integridade SHA-256 no upload: local={expected_sha256}, remoto={remote_sha}."
        ));
    }
    Ok(())
}

async fn read_chunk_blocking(path: PathBuf, offset: u64, len: usize) -> Result<Vec<u8>, String> {
    tokio::task::spawn_blocking(move || read_exact_at(&path, offset, len))
        .await
        .map_err(|e| format!("Falha na thread de leitura do SSD: {e}"))?
}

fn read_exact_at(path: &Path, offset: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut f = File::open(path).map_err(|e| format!("Falha ao abrir arquivo de origem: {e}"))?;
    f.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("Falha ao posicionar leitura do arquivo: {e}"))?;
    let mut buf = vec![0u8; len];
    let mut read_total = 0usize;
    while read_total < len {
        let n = f
            .read(&mut buf[read_total..])
            .map_err(|e| format!("Falha ao ler arquivo de origem: {e}"))?;
        if n == 0 {
            return Err("Arquivo local foi truncado durante o upload.".into());
        }
        read_total += n;
    }
    Ok(buf)
}

fn hash_prefix(path: &Path, len: u64) -> Result<Sha256, String> {
    let mut f = File::open(path).map_err(|e| format!("Falha ao abrir origem para hash: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        let n = f
            .read(&mut buf[..want])
            .map_err(|e| format!("Falha ao ler prefixo para hash: {e}"))?;
        if n == 0 {
            return Err("Arquivo local menor que o offset retomado.".into());
        }
        hasher.update(&buf[..n]);
        remaining -= n as u64;
    }
    Ok(hasher)
}

fn save_upload_state(
    path: &Path,
    size: u64,
    mtime_secs: u64,
    remote_name: &str,
    session_uri: &str,
    acked_offset: u64,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let st = SavedUploadSession {
        version: 1,
        source_size: size,
        source_mtime_secs: mtime_secs,
        remote_name: remote_name.to_owned(),
        session_uri: session_uri.to_owned(),
        acked_offset,
    };
    let tmp = path.with_extension("json.tmp");
    let raw = serde_json::to_vec(&st).map_err(|e| e.to_string())?;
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
    use crate::live::net_sim::{FaultPlan, NetworkProfile, SimServer, fill_deterministic, hex_lower};

    fn write_test_file(dir: &Path, name: &str, size: u64, seed: u8) -> (PathBuf, String) {
        let p = dir.join(name);
        let mut f = File::create(&p).unwrap();
        let mut hasher = Sha256::new();
        let mut offset = 0u64;
        let mut buf = vec![0u8; 256 * 1024];
        while offset < size {
            let n = ((size - offset) as usize).min(buf.len());
            fill_deterministic(&mut buf[..n], offset, seed);
            std::io::Write::write_all(&mut f, &buf[..n]).unwrap();
            hasher.update(&buf[..n]);
            offset += n as u64;
        }
        (p, hex_lower(&hasher.finalize()))
    }

    fn make_spec(server: &SimServer, src: PathBuf, state: Option<PathBuf>) -> UploadSpec {
        UploadSpec {
            initiate_url: format!("{}/upload/drive/v3/files?uploadType=resumable", server.base_url()),
            bearer_token: None,
            source: src,
            remote_name: "video.mov".into(),
            parent_id: None,
            chunk_bytes: 2 * MIB,
            adaptive: true,
            mode: PerformanceMode::Automatic,
            protocol: HttpProtocol::Http1Only,
            resume_state_path: state,
            reference_capacity_bps: None,
        }
    }

    #[tokio::test]
    async fn uploads_non_multiple_file_with_double_buffering_and_single_pass_sha256() {
        let dir = tempfile::tempdir().unwrap();
        let (src, expected_sha) = write_test_file(dir.path(), "clip.mov", 9 * MIB + 123_457, 31);
        let server = SimServer::start(NetworkProfile::unlimited(), vec![])
            .await
            .unwrap();
        let client = build_upload_client(HttpProtocol::Http1Only, 8).unwrap();
        let budget = MemoryBudget::new(32 * MIB);

        let out = upload_file(
            &client,
            make_spec(&server, src, None),
            budget.clone(),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out.sha256_hex, expected_sha);
        assert_eq!(out.total_size, 9 * MIB + 123_457);
        assert_eq!(budget.reserved_bytes(), 0);
        assert!(budget.peak_bytes() <= budget.capacity_bytes());
    }

    #[tokio::test]
    async fn handles_zero_byte_upload_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let (src, expected_sha) = write_test_file(dir.path(), "empty.bin", 0, 0);
        let server = SimServer::start(NetworkProfile::unlimited(), vec![])
            .await
            .unwrap();
        let client = build_upload_client(HttpProtocol::Http1Only, 4).unwrap();
        let out = upload_file(
            &client,
            make_spec(&server, src, None),
            MemoryBudget::new(16 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out.total_size, 0);
        assert_eq!(out.sha256_hex, expected_sha);
    }

    #[tokio::test]
    async fn recovers_from_partial_308_ack_429_503_and_410_session_expiry() {
        let dir = tempfile::tempdir().unwrap();
        let (src, expected_sha) = write_test_file(dir.path(), "resilient.mov", 5 * MIB + 999, 17);
        let mut profile = NetworkProfile::unlimited();
        profile.faults = FaultPlan {
            inject_429_count: 1,
            inject_503_count: 1,
            partial_upload_ack_once: true,
            expire_upload_session_once: true,
            ..FaultPlan::default()
        };
        let server = SimServer::start(profile, vec![]).await.unwrap();
        let client = build_upload_client(HttpProtocol::Http1Only, 8).unwrap();

        let out = upload_file(
            &client,
            make_spec(&server, src, None),
            MemoryBudget::new(32 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out.sha256_hex, expected_sha);
        assert_eq!(out.session_restarts, 1);
        assert!(out.telemetry.retries >= 2);
        assert!(out.telemetry.rate_limit_hits >= 1);
    }

    #[tokio::test]
    async fn resumes_upload_from_saved_state_after_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let (src, expected_sha) = write_test_file(dir.path(), "resume_up.mov", 8 * MIB + 512, 88);
        let state_path = dir.path().join("upload.state.json");
        let server = SimServer::start(NetworkProfile::from_mbps(80, 80, 10), vec![])
            .await
            .unwrap();
        let client = build_upload_client(HttpProtocol::Http1Only, 8).unwrap();

        let cancel1 = Arc::new(AtomicBool::new(false));
        let trigger = cancel1.clone();
        let err = upload_file(
            &client,
            make_spec(&server, src.clone(), Some(state_path.clone())),
            MemoryBudget::new(32 * MIB),
            cancel1,
            move |p| {
                if p.acked_bytes >= 2 * MIB {
                    trigger.store(true, Ordering::Relaxed);
                }
            },
        )
        .await
        .unwrap_err();
        assert!(err.contains("interrompido"));
        assert!(state_path.exists());

        // Retomada
        let out = upload_file(
            &client,
            make_spec(&server, src, Some(state_path.clone())),
            MemoryBudget::new(32 * MIB),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
        assert!(out.resumed_bytes >= 2 * MIB);
        assert_eq!(out.sha256_hex, expected_sha);
        assert!(!state_path.exists());
    }
}
