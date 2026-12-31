//! Servidor HTTP/1.1 + HTTP/2 local em 127.0.0.1 para simulação fiel da Google Drive API v3
//! e condições realistas de rede (50 Mbps–1 Gbps, latência 5 ms–200 ms, teto por conexão,
//! 429, 500/502/503, perda de conexão, expiração de sessão, Range ignorado e mutação remota).
//!
//! Todos os resultados produzidos por este módulo devem ser identificados explicitamente como
//! "Medido por simulação", nunca como "Medido no Google Drive real".

use bytes::Bytes;
use futures_util::stream;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{CONTENT_LENGTH, CONTENT_RANGE, ETAG, LOCATION, RANGE};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as AutoBuilder;
use md5::Md5;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

type BoxBody = http_body_util::combinators::BoxBody<Bytes, std::io::Error>;

#[derive(Clone, Debug)]
pub struct FaultPlan {
    /// Injeta respostas 429 nas primeiras N requisições (0 = desligado).
    pub inject_429_count: u64,
    /// Injeta respostas 503 nas primeiras N requisições (0 = desligado).
    pub inject_503_count: u64,
    /// Força o servidor a ignorar Range e devolver 200 OK com arquivo inteiro.
    pub ignore_range_with_200: bool,
    /// Trunca o corpo na primeira requisição de Range para testar recuperação mid-body.
    pub drop_connection_once: bool,
    /// Expira a sessão de upload com 410 Gone após receber ao menos 1 chunk.
    pub expire_upload_session_once: bool,
    /// Confirma apenas metade do primeiro chunk de upload (partial 308 ACK).
    pub partial_upload_ack_once: bool,
    /// Altera o conteúdo/ETag remoto após a 1ª requisição de download para testar detecção.
    pub mutate_remote_after_first_get: bool,
    /// Devolve Content-Range malformado/inválido para testar validação RFC 9110.
    pub invalid_content_range: bool,
}

impl Default for FaultPlan {
    fn default() -> Self {
        Self {
            inject_429_count: 0,
            inject_503_count: 0,
            ignore_range_with_200: false,
            drop_connection_once: false,
            expire_upload_session_once: false,
            partial_upload_ack_once: false,
            mutate_remote_after_first_get: false,
            invalid_content_range: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NetworkProfile {
    /// Largura de banda total agregada simulada (bytes/s). 0 = ilimitada (velocidade local).
    pub aggregate_bps: u64,
    /// Teto simulado por fluxo individual (bytes/s), modelando limite TCP/BDP por conexão. 0 = ilimitado.
    pub per_stream_bps: u64,
    /// Latência RTT artificial por requisição/resposta.
    pub rtt_ms: u64,
    pub faults: FaultPlan,
}

impl NetworkProfile {
    pub fn from_mbps(total_mbps: u64, per_stream_mbps: u64, rtt_ms: u64) -> Self {
        Self {
            aggregate_bps: total_mbps * 125_000,
            per_stream_bps: per_stream_mbps * 125_000,
            rtt_ms,
            faults: FaultPlan::default(),
        }
    }

    pub fn unlimited() -> Self {
        Self {
            aggregate_bps: 0,
            per_stream_bps: 0,
            rtt_ms: 0,
            faults: FaultPlan::default(),
        }
    }
}

/// Token bucket simples e thread-safe para shaping agregado de banda.
struct BandwidthShaper {
    rate_bps: u64,
    next_available: Mutex<Instant>,
}

impl BandwidthShaper {
    fn new(rate_bps: u64) -> Self {
        Self {
            rate_bps,
            next_available: Mutex::new(Instant::now()),
        }
    }

    async fn pace(&self, bytes: usize) {
        if self.rate_bps == 0 || bytes == 0 {
            return;
        }
        let duration = Duration::from_secs_f64(bytes as f64 / self.rate_bps as f64);
        let sleep_until = {
            let mut guard = self.next_available.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let base = if *guard > now { *guard } else { now };
            let target = base + duration;
            *guard = target;
            target
        };
        let now = Instant::now();
        if sleep_until > now {
            tokio::time::sleep(sleep_until - now).await;
        }
    }
}

/// Conteúdo determinístico sintético (evita alocar centenas de MB na RAM para arquivos grandes!).
#[derive(Clone)]
pub struct SyntheticFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub seed: u8,
    pub revision: String,
    pub md5_hex: String,
    pub sha256_hex: String,
}

impl SyntheticFile {
    pub fn new(id: impl Into<String>, name: impl Into<String>, size: u64, seed: u8) -> Self {
        let mut md5 = Md5::new();
        let mut sha = Sha256::new();
        let mut offset = 0u64;
        let mut buf = vec![0u8; 256 * 1024];
        while offset < size {
            let n = ((size - offset) as usize).min(buf.len());
            fill_deterministic(&mut buf[..n], offset, seed);
            md5.update(&buf[..n]);
            sha.update(&buf[..n]);
            offset += n as u64;
        }
        Self {
            id: id.into(),
            name: name.into(),
            size,
            seed,
            revision: format!("rev-{seed}-1"),
            md5_hex: hex_lower(&md5.finalize()),
            sha256_hex: hex_lower(&sha.finalize()),
        }
    }

    pub fn slice_bytes(&self, start: u64, len: usize) -> Bytes {
        let mut buf = vec![0u8; len];
        fill_deterministic(&mut buf, start, self.seed);
        Bytes::from(buf)
    }
}

pub fn fill_deterministic(buf: &mut [u8], start_offset: u64, seed: u8) {
    for (i, b) in buf.iter_mut().enumerate() {
        let pos = start_offset + i as u64;
        *b = ((pos.wrapping_mul(31) ^ (pos >> 7) ^ u64::from(seed)) & 0xff) as u8;
    }
}

pub fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

struct UploadSession {
    name: String,
    total_size: u64,
    received: u64,
    sha256: Sha256,
    md5: Md5,
    expired: bool,
    chunks_seen: u64,
}

struct SimState {
    profile: NetworkProfile,
    shaper: Arc<BandwidthShaper>,
    files: Mutex<HashMap<String, SyntheticFile>>,
    uploads: Mutex<HashMap<String, UploadSession>>,
    next_upload_id: AtomicU64,
    req_counter: AtomicU64,
    fault_429_left: AtomicU64,
    fault_503_left: AtomicU64,
    dropped_once: AtomicBool,
    partial_ack_done: AtomicBool,
    expired_once: AtomicBool,
    mutated_once: AtomicBool,
    total_requests: AtomicU64,
    total_bytes_served: AtomicU64,
    total_bytes_uploaded: AtomicU64,
}

pub struct SimServer {
    addr: SocketAddr,
    state: Arc<SimState>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl SimServer {
    pub async fn start(profile: NetworkProfile, initial_files: Vec<SyntheticFile>) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("Falha ao abrir servidor de simulação: {e}"))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("Falha ao ler porta local: {e}"))?;

        let mut map = HashMap::new();
        for f in initial_files {
            map.insert(f.id.clone(), f);
        }

        let state = Arc::new(SimState {
            shaper: Arc::new(BandwidthShaper::new(profile.aggregate_bps)),
            fault_429_left: AtomicU64::new(profile.faults.inject_429_count),
            fault_503_left: AtomicU64::new(profile.faults.inject_503_count),
            profile,
            files: Mutex::new(map),
            uploads: Mutex::new(HashMap::new()),
            next_upload_id: AtomicU64::new(1),
            req_counter: AtomicU64::new(0),
            dropped_once: AtomicBool::new(false),
            partial_ack_done: AtomicBool::new(false),
            expired_once: AtomicBool::new(false),
            mutated_once: AtomicBool::new(false),
            total_requests: AtomicU64::new(0),
            total_bytes_served: AtomicU64::new(0),
            total_bytes_uploaded: AtomicU64::new(0),
        });

        let (tx, mut rx) = oneshot::channel::<()>();
        let accept_state = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break; };
                        let _ = stream.set_nodelay(true);
                        let conn_state = accept_state.clone();
                        let local_addr = addr;
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let svc = hyper::service::service_fn(move |req| {
                                handle_request(req, conn_state.clone(), local_addr)
                            });
                            let _ = AutoBuilder::new(TokioExecutor::new())
                                .serve_connection(io, svc)
                                .await;
                        });
                    }
                }
            }
        });

        Ok(Self {
            addr,
            state,
            shutdown: Some(tx),
        })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn total_requests(&self) -> u64 {
        self.state.total_requests.load(Ordering::Relaxed)
    }

    pub fn total_bytes_served(&self) -> u64 {
        self.state.total_bytes_served.load(Ordering::Relaxed)
    }

    pub fn total_bytes_uploaded(&self) -> u64 {
        self.state.total_bytes_uploaded.load(Ordering::Relaxed)
    }

    pub fn add_file(&self, file: SyntheticFile) {
        self.state
            .files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(file.id.clone(), file);
    }
}

impl Drop for SimServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

fn full_body(bytes: impl Into<Bytes>) -> BoxBody {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed()
}

fn json_response(status: StatusCode, body: serde_json::Value) -> Response<BoxBody> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(full_body(body.to_string()))
        .unwrap()
}

fn parse_range_header(raw: &str, total: u64) -> Option<(u64, u64)> {
    let spec = raw.strip_prefix("bytes=")?;
    let (s, e) = spec.split_once('-')?;
    let start: u64 = s.parse().ok()?;
    let end: u64 = if e.is_empty() {
        total.checked_sub(1)?
    } else {
        e.parse().ok()?
    };
    if start > end || end >= total {
        return None;
    }
    Some((start, end))
}

fn parse_content_range(raw: &str) -> Option<(Option<(u64, u64)>, u64)> {
    let spec = raw.strip_prefix("bytes ")?;
    let (range_part, total_part) = spec.split_once('/')?;
    let total: u64 = total_part.parse().ok()?;
    if range_part == "*" {
        return Some((None, total));
    }
    let (s, e) = range_part.split_once('-')?;
    let start: u64 = s.parse().ok()?;
    let end: u64 = e.parse().ok()?;
    if start > end || end >= total {
        return None;
    }
    Some((Some((start, end)), total))
}

async fn handle_request(
    req: Request<Incoming>,
    state: Arc<SimState>,
    addr: SocketAddr,
) -> Result<Response<BoxBody>, hyper::Error> {
    state.total_requests.fetch_add(1, Ordering::Relaxed);
    let seq = state.req_counter.fetch_add(1, Ordering::Relaxed);

    if state.profile.rtt_ms > 0 {
        tokio::time::sleep(Duration::from_millis(state.profile.rtt_ms)).await;
    }

    // Injeção controlada de falhas 429 / 503 (exceto metadata /about)
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or("").to_owned();
    let is_data_op = path.starts_with("/upload/drive/v3/files")
        || (path.starts_with("/drive/v3/files/") && query.contains("alt=media"));

    if is_data_op {
        if state
            .fault_429_left
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_sub(1))
            .is_ok()
        {
            return Ok(Response::builder()
                .status(StatusCode::TOO_MANY_REQUESTS)
                .header("retry-after", "1")
                .body(full_body(r#"{"error":{"code":429,"message":"Rate Limit Exceeded"}}"#))
                .unwrap());
        }
        if state
            .fault_503_left
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_sub(1))
            .is_ok()
        {
            return Ok(json_response(
                StatusCode::SERVICE_UNAVAILABLE,
                serde_json::json!({"error":{"code":503,"message":"Backend Error"}}),
            ));
        }
    }

    // 1. Metadata /about
    if req.method() == Method::GET && path == "/drive/v3/about" {
        return Ok(json_response(
            StatusCode::OK,
            serde_json::json!({"user":{"permissionId":"sim-account-001"}}),
        ));
    }

    // 2. Download / metadata: GET /drive/v3/files/{id}
    if req.method() == Method::GET && path.starts_with("/drive/v3/files/") {
        let id = path.trim_start_matches("/drive/v3/files/");
        let maybe_file = {
            let mut guard = state.files.lock().unwrap_or_else(|e| e.into_inner());
            let f = guard.get_mut(id).cloned();
            if f.is_some()
                && query.contains("alt=media")
                && state.profile.faults.mutate_remote_after_first_get
                && seq > 0
                && !state.mutated_once.swap(true, Ordering::Relaxed)
                && let Some(entry) = guard.get_mut(id)
            {
                entry.seed = entry.seed.wrapping_add(1);
                entry.revision = format!("rev-{}-mutated", entry.seed);
                let refreshed =
                    SyntheticFile::new(entry.id.clone(), entry.name.clone(), entry.size, entry.seed);
                *entry = refreshed;
            }
            guard.get(id).cloned()
        };

        let Some(file) = maybe_file else {
            return Ok(json_response(
                StatusCode::NOT_FOUND,
                serde_json::json!({"error":{"code":404,"message":"File not found"}}),
            ));
        };

        if !query.contains("alt=media") {
            return Ok(json_response(
                StatusCode::OK,
                serde_json::json!({
                    "id": file.id,
                    "name": file.name,
                    "size": file.size.to_string(),
                    "md5Checksum": file.md5_hex,
                    "sha256Checksum": file.sha256_hex,
                    "headRevisionId": file.revision,
                    "version": "1",
                }),
            ));
        }

        // Media download (com ou sem Range)
        let range_hdr = req
            .headers()
            .get(RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);

        let (status, start, end) = if let Some(raw) = range_hdr {
            if state.profile.faults.ignore_range_with_200 {
                (StatusCode::OK, 0, file.size.saturating_sub(1))
            } else if file.size == 0 {
                return Ok(Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(CONTENT_RANGE, "bytes */0")
                    .body(full_body(Bytes::new()))
                    .unwrap());
            } else if let Some((s, e)) = parse_range_header(&raw, file.size) {
                (StatusCode::PARTIAL_CONTENT, s, e)
            } else {
                return Ok(Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(CONTENT_RANGE, format!("bytes */{}", file.size))
                    .body(full_body(Bytes::new()))
                    .unwrap());
            }
        } else {
            (StatusCode::OK, 0, file.size.saturating_sub(1))
        };

        let len = if file.size == 0 {
            0
        } else {
            end - start + 1
        };

        let drop_now = state.profile.faults.drop_connection_once
            && len > 64 * 1024
            && !state.dropped_once.swap(true, Ordering::Relaxed);

        let chunk_step: usize = 256 * 1024;
        let shaper = state.shaper.clone();
        let per_stream_bps = state.profile.per_stream_bps;
        let served_counter = state.clone();
        let file_size = file.size;
        let file_revision = file.revision.clone();

        let body_stream = stream::unfold(
            (start, len, false),
            move |(cursor, remaining, failed)| {
                let file = file.clone();
                let shaper = shaper.clone();
                let served_counter = served_counter.clone();
                async move {
                    if remaining == 0 || failed {
                        return None;
                    }
                    let take = (remaining as usize).min(chunk_step);
                    if drop_now && remaining <= len / 2 {
                        return Some((
                            Err(std::io::Error::new(
                                std::io::ErrorKind::ConnectionReset,
                                "simulated mid-body drop",
                            )),
                            (cursor, 0, true),
                        ));
                    }
                    // Shaping por conexão + shaping agregado
                    if per_stream_bps > 0 {
                        let stream_delay =
                            Duration::from_secs_f64(take as f64 / per_stream_bps as f64);
                        tokio::time::sleep(stream_delay).await;
                    }
                    shaper.pace(take).await;
                    served_counter
                        .total_bytes_served
                        .fetch_add(take as u64, Ordering::Relaxed);
                    let data = file.slice_bytes(cursor, take);
                    Some((
                        Ok(Frame::data(data)),
                        (cursor + take as u64, remaining - take as u64, false),
                    ))
                }
            },
        );

        let mut builder = Response::builder()
            .status(status)
            .header(CONTENT_LENGTH, len.to_string())
            .header(ETAG, format!("\"{file_revision}\""));

        if status == StatusCode::PARTIAL_CONTENT {
            let cr = if state.profile.faults.invalid_content_range {
                format!("bytes {}-{}/{file_size}", start + 1, end)
            } else {
                format!("bytes {start}-{end}/{file_size}")
            };
            builder = builder.header(CONTENT_RANGE, cr);
        }

        return Ok(builder.body(StreamBody::new(body_stream).boxed()).unwrap());
    }

    // 3. Upload resumível — Início: POST /upload/drive/v3/files?uploadType=resumable
    if req.method() == Method::POST && path == "/upload/drive/v3/files" {
        let total_size = req
            .headers()
            .get("x-upload-content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let body_bytes = req
            .into_body()
            .collect()
            .await
            .map(|c| c.to_bytes())
            .unwrap_or_default();
        let meta: serde_json::Value =
            serde_json::from_slice(&body_bytes).unwrap_or_else(|_| serde_json::json!({}));
        let name = meta["name"].as_str().unwrap_or("upload.bin").to_owned();
        let uid = state.next_upload_id.fetch_add(1, Ordering::Relaxed);
        let session_id = format!("sim-session-{uid}");
        state
            .uploads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                session_id.clone(),
                UploadSession {
                    name,
                    total_size,
                    received: 0,
                    sha256: Sha256::new(),
                    md5: Md5::new(),
                    expired: false,
                    chunks_seen: 0,
                },
            );
        let location = format!("http://{addr}/upload/drive/v3/files?upload_id={session_id}");
        return Ok(Response::builder()
            .status(StatusCode::OK)
            .header(LOCATION, location)
            .body(full_body(Bytes::new()))
            .unwrap());
    }

    // 4. Upload resumível — Chunk / Sondagem: PUT /upload/drive/v3/files?upload_id=...
    if req.method() == Method::PUT && path == "/upload/drive/v3/files" {
        let upload_id = query
            .split('&')
            .find_map(|p| p.strip_prefix("upload_id="))
            .unwrap_or("")
            .to_owned();
        let content_range = req
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);

        // Consome corpo com shaping de banda
        let mut body = req.into_body();
        let mut payload = Vec::new();
        while let Some(frame_res) = body.frame().await {
            let frame = frame_res?;
            if let Ok(data) = frame.into_data() {
                if !data.is_empty() {
                    if state.profile.per_stream_bps > 0 {
                        let d = Duration::from_secs_f64(
                            data.len() as f64 / state.profile.per_stream_bps as f64,
                        );
                        tokio::time::sleep(d).await;
                    }
                    state.shaper.pace(data.len()).await;
                    state
                        .total_bytes_uploaded
                        .fetch_add(data.len() as u64, Ordering::Relaxed);
                    payload.extend_from_slice(&data);
                }
            }
        }

        let mut uploads = state.uploads.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = uploads.get_mut(&upload_id) else {
            return Ok(Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(full_body(Bytes::new()))
                .unwrap());
        };

        if sess.expired {
            return Ok(Response::builder()
                .status(StatusCode::GONE)
                .body(full_body(Bytes::new()))
                .unwrap());
        }

        if state.profile.faults.expire_upload_session_once
            && sess.chunks_seen >= 1
            && !state.expired_once.swap(true, Ordering::Relaxed)
        {
            sess.expired = true;
            return Ok(Response::builder()
                .status(StatusCode::GONE)
                .body(full_body(Bytes::new()))
                .unwrap());
        }

        let Some(raw_cr) = content_range else {
            // Single-request upload sem Content-Range
            if payload.len() as u64 != sess.total_size {
                return Ok(Response::builder()
                    .status(StatusCode::BAD_REQUEST)
                    .body(full_body(Bytes::new()))
                    .unwrap());
            }
            sess.sha256.update(&payload);
            sess.md5.update(&payload);
            sess.received = sess.total_size;
            let sha_hex = hex_lower(&sess.sha256.clone().finalize());
            let md5_hex = hex_lower(&sess.md5.clone().finalize());
            return Ok(json_response(
                StatusCode::OK,
                serde_json::json!({
                    "id": upload_id,
                    "name": sess.name,
                    "size": sess.total_size.to_string(),
                    "sha256Checksum": sha_hex,
                    "md5Checksum": md5_hex,
                }),
            ));
        };

        // Arquivo tamanho zero: `Content-Range: bytes */0` com corpo vazio completa
        if raw_cr == "bytes */0" && sess.total_size == 0 && payload.is_empty() {
            let sha_hex = hex_lower(&sess.sha256.clone().finalize());
            let md5_hex = hex_lower(&sess.md5.clone().finalize());
            return Ok(json_response(
                StatusCode::OK,
                serde_json::json!({
                    "id": upload_id,
                    "name": sess.name,
                    "size": "0",
                    "sha256Checksum": sha_hex,
                    "md5Checksum": md5_hex,
                }),
            ));
        }

        let Some((maybe_range, total)) = parse_content_range(&raw_cr) else {
            return Ok(Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .body(full_body(Bytes::new()))
                .unwrap());
        };
        if total != sess.total_size {
            return Ok(Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .body(full_body(Bytes::new()))
                .unwrap());
        }

        // Sondagem de offset (`bytes */TOTAL`)
        let Some((start, end)) = maybe_range else {
            if sess.received >= sess.total_size && sess.total_size > 0 {
                let sha_hex = hex_lower(&sess.sha256.clone().finalize());
                let md5_hex = hex_lower(&sess.md5.clone().finalize());
                return Ok(json_response(
                    StatusCode::OK,
                    serde_json::json!({
                        "id": upload_id,
                        "name": sess.name,
                        "size": sess.total_size.to_string(),
                        "sha256Checksum": sha_hex,
                        "md5Checksum": md5_hex,
                    }),
                ));
            }
            let mut b = Response::builder().status(StatusCode::PERMANENT_REDIRECT);
            if sess.received > 0 {
                b = b.header(RANGE, format!("bytes=0-{}", sess.received - 1));
            }
            return Ok(b.body(full_body(Bytes::new())).unwrap());
        };

        let expected_len = end - start + 1;
        if payload.len() as u64 != expected_len {
            return Ok(Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .body(full_body(Bytes::new()))
                .unwrap());
        }

        // Exige continuidade (permite reenvio sobreposto que comece <= received)
        if start > sess.received {
            let mut b = Response::builder().status(StatusCode::PERMANENT_REDIRECT);
            if sess.received > 0 {
                b = b.header(RANGE, format!("bytes=0-{}", sess.received - 1));
            }
            return Ok(b.body(full_body(Bytes::new())).unwrap());
        }

        let skip = (sess.received - start) as usize;
        let fresh = &payload[skip..];
        let accept_len = if state.profile.faults.partial_upload_ack_once
            && fresh.len() >= 512 * 1024
            && !state.partial_ack_done.swap(true, Ordering::Relaxed)
        {
            // Confirma apenas um prefixo não-trivial (ex: 300 KiB, não múltiplo de 256 KiB!)
            300 * 1024
        } else {
            fresh.len()
        };

        sess.sha256.update(&fresh[..accept_len]);
        sess.md5.update(&fresh[..accept_len]);
        sess.received += accept_len as u64;
        sess.chunks_seen += 1;

        if sess.received >= sess.total_size {
            let sha_hex = hex_lower(&sess.sha256.clone().finalize());
            let md5_hex = hex_lower(&sess.md5.clone().finalize());
            return Ok(json_response(
                StatusCode::OK,
                serde_json::json!({
                    "id": upload_id,
                    "name": sess.name,
                    "size": sess.total_size.to_string(),
                    "sha256Checksum": sha_hex,
                    "md5Checksum": md5_hex,
                }),
            ));
        }

        return Ok(Response::builder()
            .status(StatusCode::PERMANENT_REDIRECT)
            .header(RANGE, format!("bytes=0-{}", sess.received - 1))
            .body(full_body(Bytes::new()))
            .unwrap());
    }

    Ok(Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(full_body(Bytes::new()))
        .unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sim_server_serves_ranges_and_resumable_upload() {
        let f = SyntheticFile::new("file-1", "clip.bin", 1024 * 1024, 7);
        let server = SimServer::start(NetworkProfile::unlimited(), vec![f.clone()])
            .await
            .unwrap();
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // Range GET
        let resp = client
            .get(format!("{}/drive/v3/files/file-1?alt=media", server.base_url()))
            .header(RANGE, "bytes=0-4095")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            resp.headers().get(CONTENT_RANGE).unwrap().to_str().unwrap(),
            "bytes 0-4095/1048576"
        );
        assert_eq!(resp.bytes().await.unwrap().len(), 4096);

        // Resumable upload
        let init = client
            .post(format!(
                "{}/upload/drive/v3/files?uploadType=resumable",
                server.base_url()
            ))
            .header("X-Upload-Content-Length", "524288")
            .json(&serde_json::json!({"name":"test.bin"}))
            .send()
            .await
            .unwrap();
        assert_eq!(init.status(), StatusCode::OK);
        let loc = init.headers().get(LOCATION).unwrap().to_str().unwrap().to_owned();

        let part1 = vec![42u8; 262_144];
        let r1 = client
            .put(&loc)
            .header(CONTENT_RANGE, "bytes 0-262143/524288")
            .body(part1)
            .send()
            .await
            .unwrap();
        assert_eq!(r1.status().as_u16(), 308);
        assert_eq!(
            r1.headers().get(RANGE).unwrap().to_str().unwrap(),
            "bytes=0-262143"
        );

        let part2 = vec![42u8; 262_144];
        let r2 = client
            .put(&loc)
            .header(CONTENT_RANGE, "bytes 262144-524287/524288")
            .body(part2)
            .send()
            .await
            .unwrap();
        assert_eq!(r2.status(), StatusCode::OK);
        let meta: serde_json::Value = r2.json().await.unwrap();
        let expected_sha = hex_lower(&Sha256::digest(vec![42u8; 524_288]));
        assert_eq!(meta["sha256Checksum"], expected_sha);
    }
}
