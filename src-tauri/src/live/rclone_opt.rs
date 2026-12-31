//! Otimizações específicas do rclone e cliente opcional para `rclone rcd` local.
//!
//! Principais melhorias baseadas na pesquisa internacional (Seção 12):
//! - Flags Drive ajustadas (`--drive-pacer-min-sleep`, `--drive-pacer-burst`, `--use-mmap`);
//! - `--low-level-retries 10` (em vez de 3) para suportar 429/5xx transitórios sem abortar o lote;
//! - `--max-buffer-memory` consciente da versão (`v1.75.2` vs `v1.76.0+` onde chunks do Drive usam o pool global);
//! - Daemon local `rclone rcd` escutando exclusivamente em `127.0.0.1:<porta-aleatória>` com credenciais
//!   aleatórias por sessão em memória, reaproveitando conexões TLS/HTTP entre operações e com fallback
//!   automático para invocação CLI tradicional em caso de indisponibilidade.

use super::resource::{PerformanceMode, RcloneVersion, safe_rclone_max_buffer_memory_mib};
use serde::{Deserialize, Serialize};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RcloneOptimizedFlags {
    pub transfers: u8,
    pub checkers: u8,
    pub buffer_mib: u16,
    pub drive_chunk_mib: u16,
    pub multi_thread_streams: u8,
    pub multi_thread_cutoff_mib: u16,
    pub max_buffer_memory_mib: u16,
    pub pacer_min_sleep_ms: u16,
    pub pacer_burst: u16,
    pub low_level_retries: u8,
    pub retries: u8,
    pub use_mmap: bool,
    pub disable_http2: bool,
    pub fast_list: bool,
}

impl RcloneOptimizedFlags {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        upload: bool,
        mode: PerformanceMode,
        transfers: u8,
        checkers: u8,
        buffer_mib: u16,
        drive_chunk_mib: u16,
        multi_thread_streams: u8,
        multi_thread_cutoff_mib: u16,
        requested_max_buf_mib: u16,
        version: Option<RcloneVersion>,
    ) -> Self {
        let safe_max_buf = safe_rclone_max_buffer_memory_mib(
            requested_max_buf_mib,
            upload,
            transfers,
            buffer_mib,
            drive_chunk_mib,
            multi_thread_streams,
            version,
        );
        let (pacer_min_sleep_ms, pacer_burst) = match mode {
            PerformanceMode::Economic => (100, 100),
            PerformanceMode::Automatic => (25, 200),
            PerformanceMode::MaxPerformance => (10, 300),
            PerformanceMode::Custom => (25, 200),
        };
        Self {
            transfers: transfers.max(1),
            checkers: checkers.max(1),
            buffer_mib,
            drive_chunk_mib,
            multi_thread_streams,
            multi_thread_cutoff_mib,
            max_buffer_memory_mib: safe_max_buf,
            pacer_min_sleep_ms,
            pacer_burst,
            low_level_retries: 10,
            retries: 4,
            use_mmap: true,
            // rclone já desativa HTTP/2 no Drive por padrão devido ao bug de 2x lentidão (#3631);
            // mantemos explícito para previsibilidade e comparação A/B controlada.
            disable_http2: true,
            fast_list: false,
        }
    }

    pub fn to_args(&self, upload: bool, is_drive: bool) -> Vec<String> {
        let mut args = vec![
            format!("--transfers={}", self.transfers),
            format!("--checkers={}", self.checkers),
            format!("--buffer-size={}M", self.buffer_mib),
            format!("--max-buffer-memory={}M", self.max_buffer_memory_mib),
            format!("--retries={}", self.retries),
            format!("--low-level-retries={}", self.low_level_retries),
            "--retries-sleep=2s".to_string(),
        ];
        if self.use_mmap {
            args.push("--use-mmap".to_string());
        }
        if self.fast_list {
            args.push("--fast-list".to_string());
        }
        if !upload && self.multi_thread_streams > 1 {
            args.push(format!("--multi-thread-streams={}", self.multi_thread_streams));
            args.push(format!(
                "--multi-thread-cutoff={}M",
                self.multi_thread_cutoff_mib
            ));
        }
        if is_drive {
            args.push(format!("--drive-chunk-size={}M", self.drive_chunk_mib));
            args.push(format!(
                "--drive-pacer-min-sleep={}ms",
                self.pacer_min_sleep_ms
            ));
            args.push(format!("--drive-pacer-burst={}", self.pacer_burst));
            if self.disable_http2 {
                args.push("--drive-disable-http2".to_string());
            } else {
                args.push("--drive-disable-http2=false".to_string());
            }
        }
        args
    }
}

/// Detecta a versão do binário `rclone` informado.
pub fn detect_rclone_version(rclone_bin: &Path) -> Option<RcloneVersion> {
    let out = Command::new(rclone_bin).arg("version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    RcloneVersion::parse(&text)
}

/// Daemon local `rclone rcd` seguro (somente loopback `127.0.0.1`, Basic Auth efêmero por sessão).
/// Mantém pool de conexões HTTP/TLS quente entre chamadas de listagem e transferência.
pub struct LocalRcloneDaemon {
    child: Mutex<Option<Child>>,
    base_url: String,
    user: String,
    pass: String,
    client: reqwest::blocking::Client,
}

impl LocalRcloneDaemon {
    /// Inicia um daemon `rclone rcd` vinculado exclusivamente a `127.0.0.1` com porta livre e senha efêmera.
    pub fn start(rclone_bin: &Path, config_path: Option<&PathBuf>) -> Result<Self, String> {
        let probe = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Falha ao reservar porta local para rcd: {e}"))?;
        let port = probe
            .local_addr()
            .map_err(|e| format!("Falha ao ler porta local para rcd: {e}"))?
            .port();
        drop(probe);

        let user = format!("rsend-{}", std::process::id());
        let pass = ephemeral_token();
        let addr = format!("127.0.0.1:{port}");

        let mut cmd = Command::new(rclone_bin);
        if let Some(cfg) = config_path {
            cmd.arg("--config").arg(cfg);
        }
        cmd.args([
            "rcd",
            "--rc-addr",
            &addr,
            "--rc-user",
            &user,
            "--rc-pass",
            &pass,
            "--use-mmap",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

        let child = cmd
            .spawn()
            .map_err(|e| format!("Falha ao iniciar daemon rclone rcd: {e}"))?;

        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("Falha ao criar cliente HTTP do rcd: {e}"))?;

        let daemon = Self {
            child: Mutex::new(Some(child)),
            base_url: format!("http://{addr}"),
            user,
            pass,
            client,
        };

        // Aguarda readiness em `rc/noop` (até 3s)
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if daemon.ping() {
                return Ok(daemon);
            }
            std::thread::sleep(Duration::from_millis(60));
        }

        Err("Daemon rclone rcd não respondeu dentro do tempo limite.".to_string())
    }

    pub fn ping(&self) -> bool {
        self.call("rc/noop", serde_json::json!({})).is_ok()
    }

    pub fn call(
        &self,
        endpoint: &str,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let url = format!("{}/{}", self.base_url, endpoint.trim_start_matches('/'));
        let resp = self
            .client
            .post(&url)
            .basic_auth(&self.user, Some(&self.pass))
            .json(&payload)
            .send()
            .map_err(|e| format!("Erro ao chamar rcd/{endpoint}: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("rcd/{endpoint} retornou HTTP {}", resp.status()));
        }
        resp.json::<serde_json::Value>()
            .map_err(|e| format!("Resposta inválida de rcd/{endpoint}: {e}"))
    }

    pub fn stop(&self) {
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut child) = guard.take()
        {
            let _ = self.call("core/quit", serde_json::json!({}));
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LocalRcloneDaemon {
    fn drop(&mut self) {
        self.stop();
    }
}

fn ephemeral_token() -> String {
    use sha2::{Digest, Sha256};
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut h = Sha256::new();
    h.update(now.to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    let ptr_val = (&now as *const u128) as usize;
    h.update(ptr_val.to_le_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optimized_flags_include_pacer_mmap_and_safe_v176_memory() {
        let v76 = RcloneVersion::parse("rclone v1.76.0");
        let flags = RcloneOptimizedFlags::build(
            true,
            PerformanceMode::Automatic,
            4,
            8,
            16,
            64,
            1,
            64,
            128,
            v76,
        );
        // 4 * (64 + 16) + 32 = 352 MiB > 128 MiB solicitado
        assert!(flags.max_buffer_memory_mib >= 352);
        let args = flags.to_args(true, true);
        assert!(args.iter().any(|a| a == "--use-mmap"));
        assert!(args.iter().any(|a| a == "--low-level-retries=10"));
        assert!(args.iter().any(|a| a == "--drive-pacer-min-sleep=25ms"));
        assert!(args.iter().any(|a| a == "--drive-pacer-burst=200"));
        assert!(args.iter().any(|a| a == "--drive-disable-http2"));
    }

    #[test]
    fn local_daemon_starts_pings_and_stops_when_rclone_available() {
        let rclone = PathBuf::from("rclone");
        if detect_rclone_version(&rclone).is_none() {
            return;
        }
        let daemon = LocalRcloneDaemon::start(&rclone, None).unwrap();
        assert!(daemon.ping());
        let ver = daemon
            .call("core/version", serde_json::json!({}))
            .unwrap();
        assert!(ver["version"].as_str().unwrap_or("").starts_with('v'));
        daemon.stop();
    }
}
