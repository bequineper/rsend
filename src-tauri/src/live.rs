pub mod adaptive;
pub mod auth;
pub mod clone;
pub mod metrics;
pub mod native_download;
pub mod native_upload;
pub mod net_sim;
pub mod perf_lab;
pub mod rclone_opt;
pub mod resource;
pub mod selector;
mod space;
mod tuning;
mod upload;
// A interface escolhe nomes relativos. Só o seletor nativo concede uma raiz local.
#[cfg(target_os = "macos")]
mod resume;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

type Result<T> = std::result::Result<T, String>;
const BAD: &str = "Caminho inválido ou link simbólico. Escolha outra pasta.";
const CANCEL: &str = "Cópia interrompida. Arquivos já copiados permanecem no destino.";
const BUSY: &str = "Já existe uma cópia em andamento.";
const MISSING: &str = "Motor de transferência indisponível neste pacote. Reinstale o RSend e tente novamente.";

#[derive(Clone, Default)]
pub struct Engine(Arc<Mutex<Data>>);
#[derive(Default)]
struct Data {
    root: Option<PathBuf>,
    job: Job,
    cancel: bool,
    connecting: bool,
    abort_login: bool,
}
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    id: u64,
    active: bool,
    status: String,
    detail: String,
    source: String,
    destination: String,
    group: usize,
    groups: usize,
    label: String,
    bytes: u64,
    total: u64,
    files: u64,
    speed: f64,
    eta: Option<f64>,
    completed_bytes: u64,
    completed_files: u64,
    resumed_bytes: u64,
    elapsed_seconds: f64,
    peak_speed: f64,
    cloud_only: bool,
    engine: String,
    protocol: String,
    active_connections: u16,
    buffer_memory_bytes: u64,
    peak_memory_bytes: u64,
    retries: u32,
    rate_limit_hits: u32,
    verify_ms: Option<u64>,
    goodput_speed: f64,
    saturated: bool,
    speed_samples: Vec<metrics::SpeedSample>,
    #[serde(skip)]
    started: Option<Instant>,
}
impl Engine {
    fn lock(&self) -> MutexGuard<'_, Data> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn connecting(&self) -> bool {
        self.lock().connecting
    }
    pub fn active(&self) -> bool {
        let data = self.lock();
        data.job.active || data.connecting
    }
    fn check(&self) -> Result<()> {
        if self.lock().cancel {
            Err(CANCEL.into())
        } else {
            Ok(())
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    version: String,
    drives: Vec<String>,
    root: Option<PathBuf>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct Entry {
    name: String,
    is_dir: bool,
    size: i64,
    mod_time: String,
}
#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    root: PathBuf,
    local: Vec<String>,
    drive: String,
    remote: Vec<String>,
    upload: bool,
    names: Vec<String>,
    parallel: u8,
    mbps: u32,
    tuning: Option<tuning::Tuning>,
}
#[derive(Clone, Default)]
struct Tool {
    #[cfg(test)]
    config: Option<PathBuf>,
}
fn failure(raw: &str) -> String {
    let msg = raw.to_ascii_lowercase();
    let note = if msg.contains("immutable") {
        "Conflito de arquivos. O item existente foi preservado. Use uma pasta vazia."
    } else if msg.contains("invalid_grant")
        || msg.contains("refresh token")
        || msg.contains("oauth")
        || msg.contains("token expired")
    {
        "A autorização expirou. Abra Contas e clique em Reconectar."
    } else if msg.contains("storagequota")
        || (msg.contains("quotaexceeded")
            && !msg.contains("rate")
            && !msg.contains("download"))
    {
        "Armazenamento do Google Drive cheio. Libere espaço na conta e tente novamente."
    } else if msg.contains("no space left")
        || msg.contains("disk full")
        || msg.contains("enospc")
    {
        "Espaço insuficiente no disco de destino. Libere espaço e tente novamente."
    } else if msg.contains("no such device")
        || msg.contains("device not configured")
        || msg.contains("input/output error")
        || msg.contains("stale file handle")
        || msg.contains("read-only file system")
    {
        "Disco ou pasta indisponível. Se for um SSD externo, confira se ele continua conectado."
    } else if msg.contains("ratelimit")
        || msg.contains("429")
        || msg.contains("userratelimitexceeded")
        || msg.contains("downloadquotaexceeded")
    {
        "O Google limitou temporariamente as requisições. Aguarde alguns minutos e tente novamente."
    } else if msg.contains("permission")
        || msg.contains("403")
        || msg.contains("operation not permitted")
        || msg.contains("access denied")
    {
        "Acesso negado. Confira as permissões da conta Google e do sistema."
    } else if msg.contains("password") || msg.contains("encrypted") {
        "A configuração local está protegida por senha e não pôde ser aberta."
    } else if msg.contains("unknown flag") {
        "Versão incompatível do motor de transferência. Reinstale o RSend."
    } else if msg.contains("not found")
        || msg.contains("doesn't exist")
        || msg.contains("no such file")
    {
        "Pasta ou arquivo indisponível. Atualize a lista e confira se o item ainda existe."
    } else if msg.contains("timeout")
        || msg.contains("dial tcp")
        || msg.contains("no such host")
        || msg.contains("network is unreachable")
        || msg.contains("connection reset")
        || msg.contains("connection refused")
        || msg.contains("tls handshake")
        || msg.contains("broken pipe")
        || msg.contains("temporary failure in name resolution")
    {
        "Sem conexão com a internet ou falha de rede. Confira sua conexão e tente novamente."
    } else {
        "Não foi possível concluir a operação. Confira a conexão, a conta e as permissões."
    };
    note.into()
}
fn rclone_base_args(pure: bool) -> Vec<&'static str> {
    let mut args = vec!["--ask-password=false"];
    if !pure {
        args.extend([
            "--contimeout",
            "12s",
            "--timeout",
            "60s",
            "--low-level-retries",
            "3",
        ]);
    }
    args
}

#[cfg(test)]
mod pure_command_tests {
    use super::rclone_base_args;
    #[test]
    fn pure_leaves_retry_and_timeout_defaults() {
        assert_eq!(rclone_base_args(true), vec!["--ask-password=false"]);
        let tuned = rclone_base_args(false);
        assert!(tuned.contains(&"--contimeout"));
        assert!(tuned.contains(&"--timeout"));
        assert!(tuned.contains(&"--low-level-retries"));
    }
}

fn resolve_rclone_binary(exe: Option<&Path>, fallbacks: &[&str]) -> Option<PathBuf> {
    let sidecar_name = if cfg!(target_os = "windows") {
        "rclone.exe"
    } else {
        "rclone"
    };
    let bundled = exe.and_then(|path| {
        let parent = path.parent()?;
        // Em bundles macOS (.app/Contents/MacOS/<qualquer-nome>) ou Windows, prioriza o sidecar adjacente.
        let in_bundle = parent.ends_with("Contents/MacOS") || cfg!(target_os = "windows");
        if !in_bundle {
            return None;
        }
        let candidate = parent.join(sidecar_name);
        candidate.is_file().then_some(candidate)
    });
    bundled.or_else(|| {
        fallbacks
            .iter()
            .find(|p| Path::new(p).is_file())
            .map(PathBuf::from)
    })
}

impl Tool {
    fn binary(&self) -> Result<PathBuf> {
        let exe = std::env::current_exe().ok();
        resolve_rclone_binary(
            exe.as_deref(),
            &[
                "/opt/homebrew/bin/rclone",
                "/usr/local/bin/rclone",
                "/usr/bin/rclone",
            ],
        )
        .ok_or_else(|| MISSING.into())
    }
    fn command(&self, verb: &str) -> Result<Command> {
        self.command_with_defaults(verb, false)
    }
    fn command_with_defaults(&self, verb: &str, pure: bool) -> Result<Command> {
        let binary = self.binary()?;
        let mut c = Command::new(binary);
        // Evita que flags globais do terminal alterem a operação de cópia.
        for (k, _) in std::env::vars_os() {
            let key = k.to_string_lossy();
            if key.starts_with("RCLONE_")
                && !matches!(key.as_ref(), "RCLONE_CONFIG" | "RCLONE_CONFIG_PASS")
            {
                c.env_remove(k);
            }
        }
        #[cfg(test)]
        c.args([
            "--config",
            self.config
                .as_deref()
                .unwrap_or(Path::new("/dev/null"))
                .to_str()
                .unwrap(),
        ]);
        c.arg(verb).args(rclone_base_args(pure));
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(c)
    }
    fn query(&self, verb: &str, args: &[&str], engine: Option<&Engine>) -> Result<Vec<u8>> {
        let recursive = verb == "size" || (verb == "lsjson" && args.first() == Some(&"-R"));
        let (ok, out, errors) = if recursive {
            self.run_query_with_timeout(verb, args, engine, Duration::from_secs(900))?
        } else {
            self.run_query(verb, args, engine)?
        };
        if out.len() >= 64 * 1024 * 1024 {
            return Err("A pasta é grande demais para listar. Escolha uma subpasta.".into());
        }
        if !ok {
            return Err(failure(&errors));
        }
        Ok(out)
    }
    /// Executa o rclone e devolve (sucesso, stdout, stderr amigável).
    fn run_query(&self, verb: &str, args: &[&str], engine: Option<&Engine>) -> Result<(bool, Vec<u8>, String)> {
        self.run_query_with_timeout(verb, args, engine, Duration::from_secs(90))
    }
    fn run_query_with_timeout(
        &self,
        verb: &str,
        args: &[&str],
        engine: Option<&Engine>,
        timeout: Duration,
    ) -> Result<(bool, Vec<u8>, String)> {
        let mut child = self
            .command(verb)?
            .arg("--retries=1")
            .args(args)
            .spawn()
            .map_err(|_| MISSING)?;
        let mut out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        let output = thread::spawn(move || {
            let mut v = Vec::new();
            out.by_ref()
                .take(64 * 1024 * 1024)
                .read_to_end(&mut v)
                .map(|_| v)
        });
        let errors = thread::spawn(move || {
            let mut v = Vec::new();
            let _ = err.by_ref().take(65536).read_to_end(&mut v);
            v
        });
        let start = Instant::now();
        let status = loop {
            if let Ok(Some(status)) = child.try_wait() {
                break status;
            }
            if start.elapsed() > timeout
                || engine.is_some_and(|e| e.check().is_err())
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Consulta interrompida. Confira sua conexão e tente novamente.".into());
            }
            thread::sleep(Duration::from_millis(40));
        };
        let result = output
            .join()
            .ok()
            .and_then(|x| x.ok())
            .ok_or("Erro ao ler o rclone.")?;
        let errors = errors.join().unwrap_or_default();
        Ok((status.success(), result, String::from_utf8_lossy(&errors).into_owned()))
    }
    fn drives(&self) -> Result<Vec<String>> {
        let list: Vec<Value> =
            serde_json::from_slice(&self.query("listremotes", &["--json"], None)?)
                .map_err(|_| "Atualize o rclone para listar as conexões.")?;
        let mut names = Vec::new();
        for item in list {
            let Some(s) = item["name"].as_str() else {
                continue;
            };
            let drive = item["type"] == "drive";
            #[cfg(test)]
            let drive = drive || (self.config.is_some() && item["type"] == "alias");
            if drive && valid(s) && !s.contains(':') && !s.contains(',') && !s.starts_with('-') {
                names.push(s.to_owned())
            }
        }
        names.sort();
        Ok(names)
    }
    fn remote(&self, name: &str, parts: &[String]) -> Result<String> {
        if !self.drives()?.iter().any(|x| x == name) {
            return Err("Selecione uma conexão Google Drive configurada no rclone.".into());
        }
        validate(parts)?;
        Ok(format!("{}:{}", name, parts.join("/")))
    }
    fn list(&self, path: &str, engine: Option<&Engine>) -> Result<Vec<Entry>> {
        let raw = self.query(
            "lsjson",
            &[
                "--no-mimetype",
                "--drive-skip-shortcuts",
                "--drive-skip-gdocs",
                "--",
                path,
            ],
            engine,
        )?;
        let entries: Vec<Entry> =
            serde_json::from_slice(&raw).map_err(|_| "Resposta inválida do rclone.")?;
        let entries: Vec<_> = entries
            .into_iter()
            .filter(|e| !path.starts_with('/') || !is_partial(&e.name))
            .collect();
        let mut seen = HashSet::new();
        for e in &entries {
            if !seen.insert(&e.name) {
                return Err("Há nomes duplicados nesta pasta. Renomeie os itens no Drive antes de continuar.".into());
            }
        }
        Ok(entries)
    }
}
fn is_partial(name: &str) -> bool {
    name.strip_prefix(".rsend-")
        .and_then(|s| s.strip_suffix(".part"))
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}
fn valid(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}
fn validate(parts: &[String]) -> Result<()> {
    if parts.iter().all(|p| valid(p)) {
        Ok(())
    } else {
        Err(BAD.into())
    }
}
fn local(root: &Path, parts: &[String]) -> Result<PathBuf> {
    validate(parts)?;
    if !root.is_absolute() || root.canonicalize().map_err(|_| BAD)? != root {
        return Err(BAD.into());
    }
    let mut path = root.to_owned();
    for p in parts {
        path.push(p);
        if fs::symlink_metadata(&path)
            .map_err(|_| BAD)?
            .file_type()
            .is_symlink()
        {
            return Err(BAD.into());
        }
    }
    if !path.is_dir() || !path.canonicalize().map_err(|_| BAD)?.starts_with(root) {
        return Err(BAD.into());
    }
    Ok(path)
}
fn safe_target(path: &Path, engine: &Engine) -> Result<()> {
    engine.check()?;
    let md = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(BAD.into()),
    };
    if md.file_type().is_symlink() {
        return Err(BAD.into());
    }
    if md.is_dir() {
        for ent in fs::read_dir(path).map_err(|_| BAD)? {
            safe_target(&ent.map_err(|_| BAD)?.path(), engine)?
        }
    }
    Ok(())
}
#[tauri::command]
pub async fn setup_rclone(engine: State<'_, Engine>) -> Result<Setup> {
    let root = engine.lock().root.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let tool = Tool::default();
        let v = tool.query("version", &[], None)?;
        Ok(Setup {
            version: String::from_utf8_lossy(&v)
                .lines()
                .next()
                .unwrap_or("rclone")
                .into(),
            drives: tool.drives()?,
            root,
        })
    })
    .await
    .map_err(|_| "Falha ao inicializar o motor de transferência.".to_owned())?
}
#[tauri::command]
pub async fn select_folder(app: AppHandle, engine: State<'_, Engine>) -> Result<Option<PathBuf>> {
    let Some(selected) = app
        .dialog()
        .file()
        .set_title("Escolha a pasta de trabalho do Mac")
        .blocking_pick_folder()
    else {
        return Ok(None);
    };
    let path = selected
        .into_path()
        .map_err(|_| BAD)?
        .canonicalize()
        .map_err(|_| BAD)?;
    if !path.is_dir() || path.parent().is_none() || path.to_str().is_none() {
        return Err("Escolha uma pasta de trabalho dentro do volume.".into());
    }
    let mut state = engine.lock();
    if state.job.active || state.connecting {
        return Err(BUSY.into());
    }
    state.root = Some(path.clone());
    Ok(Some(path))
}
#[tauri::command]
pub async fn list_entries(
    engine: State<'_, Engine>,
    root: Option<PathBuf>,
    drive: Option<String>,
    parts: Vec<String>,
) -> Result<Vec<Entry>> {
    let authorized = if drive.is_none() {
        let auth = engine.lock().root.clone().ok_or(BAD)?;
        if Some(&auth) != root.as_ref() {
            return Err(BAD.into());
        }
        Some(auth)
    } else {
        None
    };
    tauri::async_runtime::spawn_blocking(move || {
        let tool = Tool::default();
        let path = if let Some(name) = drive {
            tool.remote(&name, &parts)?
        } else {
            let auth = authorized.as_ref().ok_or(BAD)?;
            local(auth, &parts)?.to_str().ok_or(BAD)?.into()
        };
        tool.list(&path, None)
    })
    .await
    .map_err(|_| "Falha ao listar a pasta.".to_owned())?
}

const EXISTS: &str = "Já existe um item com esse nome.";
const BAD_NAME: &str = "Nome de pasta inválido. Evite /, \\ e caracteres de controle.";

fn create_local_folder(authorized: &Path, parts: &[String], name: &str) -> Result<PathBuf> {
    if !valid(name) {
        return Err(BAD_NAME.into());
    }
    let parent = local(authorized, parts)?;
    let target = parent.join(name);
    match fs::symlink_metadata(&target) {
        Ok(_) => return Err(EXISTS.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("Não foi possível verificar a pasta. Confira as permissões.".into()),
    }
    fs::create_dir(&target).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            EXISTS.to_string()
        } else {
            "Não foi possível criar a pasta. Confira as permissões do volume.".to_string()
        }
    })?;
    Ok(target)
}

fn create_remote_folder(tool: &Tool, drive: &str, parts: &[String], name: &str) -> Result<String> {
    if !valid(name) {
        return Err(BAD_NAME.into());
    }
    let parent = tool.remote(drive, parts)?;
    let items = tool
        .list(&parent, None)
        .map_err(|_| "Não foi possível abrir a pasta no Drive. Atualize e tente novamente.")?;
    if items.iter().any(|e| e.name == name) {
        return Err(EXISTS.into());
    }
    let target = if parent.ends_with(':') {
        format!("{parent}{name}")
    } else {
        format!("{parent}/{name}")
    };
    let out = tool
        .command("mkdir")?
        .arg("--retries=1")
        .arg("--")
        .arg(&target)
        .output()
        .map_err(|_| MISSING)?;
    if !out.status.success() {
        let raw = String::from_utf8_lossy(&out.stderr);
        if raw.to_ascii_lowercase().contains("already exists") {
            return Err(EXISTS.into());
        }
        return Err(failure(&raw));
    }
    Ok(target)
}

#[tauri::command]
pub async fn create_folder(
    engine: State<'_, Engine>,
    root: Option<PathBuf>,
    drive: Option<String>,
    parts: Vec<String>,
    name: String,
) -> Result<String> {
    if let Some(drive) = drive {
        return tauri::async_runtime::spawn_blocking(move || {
            create_remote_folder(&Tool::default(), &drive, &parts, &name)
        })
        .await
        .map_err(|_| "Falha ao criar a pasta no Drive.".to_owned())?;
    }
    let authorized = engine.lock().root.clone().ok_or(BAD)?;
    if Some(&authorized) != root.as_ref() {
        return Err(BAD.into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        create_local_folder(&authorized, &parts, &name)?
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| BAD.into())
    })
    .await
    .map_err(|_| "Falha ao criar a pasta local.".to_owned())?
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    drive: String,
    email: Option<String>,
    display_name: Option<String>,
    total_bytes: Option<u64>,
    used_bytes: Option<u64>,
    free_bytes: Option<u64>,
    status: String,
    message: Option<String>,
}

fn account_status(success: bool, raw: &str) -> (&'static str, Option<String>) {
    if success {
        return ("connected", None);
    }
    let m = raw.to_ascii_lowercase();
    if m.contains("invalid_grant") || m.contains("oauth") || m.contains("expired") {
        (
            "reauth",
            Some("A autorização expirou. Clique em Reconectar para entrar de novo.".into()),
        )
    } else if m.contains("password") || m.contains("encrypted") {
        ("reauth", Some(failure(raw)))
    } else {
        ("unavailable", Some(failure(raw)))
    }
}

fn parse_about(raw: &[u8]) -> (Option<u64>, Option<u64>, Option<u64>) {
    match serde_json::from_slice::<Value>(raw) {
        Ok(v) => (v["total"].as_u64(), v["used"].as_u64(), v["free"].as_u64()),
        Err(_) => (None, None, None),
    }
}

fn parse_userinfo(raw: &str) -> (Option<String>, Option<String>) {
    let (mut email, mut name) = (None, None);
    for line in raw.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("Email:") {
            let v = v.trim();
            if !v.is_empty() {
                email = Some(v.to_owned());
            }
        } else if let Some(v) = line.strip_prefix("Name:") {
            let v = v.trim();
            if !v.is_empty() {
                name = Some(v.to_owned());
            }
        }
    }
    (email, name)
}

/// Consulta identificação e espaço da conexão. Nunca devolve tokens nem o conteúdo do config.
fn account_info(tool: &Tool, drive: &str) -> Result<AccountInfo> {
    if !valid(drive) || !tool.drives()?.iter().any(|d| d == drive) {
        return Err("Selecione uma conexão Google Drive configurada no rclone.".into());
    }
    let target = format!("{drive}:");
    let about = tool.run_query_with_timeout(
        "about",
        &["--json", "--contimeout=8s", "--timeout=12s", &target],
        None,
        Duration::from_secs(15),
    );
    let (ok, out, err) = match about {
        Ok(res) => res,
        Err(msg) => {
            return Ok(AccountInfo {
                drive: drive.to_owned(),
                email: None,
                display_name: None,
                total_bytes: None,
                used_bytes: None,
                free_bytes: None,
                status: "unavailable".into(),
                message: Some(msg),
            });
        }
    };
    let (total_bytes, used_bytes, free_bytes) = if ok { parse_about(&out) } else { (None, None, None) };
    let (status, message) = account_status(ok, &err);
    // Evita segunda chamada bloqueante quando a conta já falhou por expiração ou rede.
    let (email, display_name) = if ok {
        match tool.run_query_with_timeout(
            "config",
            &["userinfo", "--contimeout=6s", "--timeout=10s", &target],
            None,
            Duration::from_secs(10),
        ) {
            Ok((true, out, _)) => parse_userinfo(&String::from_utf8_lossy(&out)),
            _ => (None, None),
        }
    } else {
        (None, None)
    };
    Ok(AccountInfo {
        drive: drive.to_owned(),
        email,
        display_name,
        total_bytes,
        used_bytes,
        free_bytes,
        status: status.into(),
        message,
    })
}

#[tauri::command]
pub async fn drive_account_info(drive: String) -> Result<AccountInfo> {
    tauri::async_runtime::spawn_blocking(move || account_info(&Tool::default(), &drive))
        .await
        .map_err(|_| "Não foi possível verificar esta conta. Tente novamente.".to_owned())?
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    name: String,
    path: String,
    total_bytes: Option<u64>,
    free_bytes: Option<u64>,
    external: bool,
}

/// Linhas do `df -kP`: (ponto de montagem, total em bytes, livre em bytes).
fn parse_df(raw: &str) -> Vec<(String, u64, u64)> {
    let mut rows = Vec::new();
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 {
            continue;
        }
        let (Ok(total), Ok(free)) = (cols[1].parse::<u64>(), cols[3].parse::<u64>()) else {
            continue;
        };
        rows.push((cols[5..].join(" "), total.saturating_mul(1024), free.saturating_mul(1024)));
    }
    rows
}

/// Ignora volumes internos auxiliares, de recuperação ou de sistema (ex.: Recovery, Preboot, VM).
fn is_ignored_volume_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.starts_with('.') {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("com.apple.") {
        return true;
    }
    matches!(
        lower.as_str(),
        "recovery"
            | "preboot"
            | "vm"
            | "update"
            | "xart"
            | "iscpreboot"
            | "hardware"
            | "basesystem"
            | "os x base system"
            | "macos base system"
            | "macintosh hd"
            | "macintosh hd - data"
            | "data"
            | "system"
            | "installer"
            | "simulator"
    )
}

#[derive(Debug, Default, PartialEq, Eq)]
struct DiskutilClassification {
    ignore: bool,
    external: Option<bool>,
}

/// Interpreta a saída de `diskutil info <path>` no macOS para filtrar volumes auxiliares internos.
#[cfg(any(target_os = "macos", test))]
fn parse_diskutil_info(raw: &str) -> DiskutilClassification {
    let mut out = DiskutilClassification::default();
    for line in raw.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        let val_lower = value.to_ascii_lowercase();
        match key.as_str() {
            "mount point" => {
                if value == "/" || val_lower.starts_with("/system/volumes/") {
                    out.ignore = true;
                }
            }
            "apfs volume role" | "volume role" => {
                if matches!(
                    val_lower.as_str(),
                    "recovery"
                        | "preboot"
                        | "vm"
                        | "system"
                        | "update"
                        | "xart"
                        | "hardware"
                        | "installer"
                        | "data"
                ) {
                    out.ignore = true;
                }
            }
            "device location" => {
                if val_lower.contains("external") {
                    out.external = Some(true);
                } else if val_lower.contains("internal") {
                    out.external = Some(false);
                }
            }
            "internal" => {
                if val_lower == "no" {
                    out.external = Some(true);
                } else if val_lower == "yes" && out.external.is_none() {
                    out.external = Some(false);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn classify_macos_volume(path: &Path) -> DiskutilClassification {
    let Some(out) = Command::new("/usr/sbin/diskutil")
        .arg("info")
        .arg(path)
        .output()
        .ok()
        .filter(|o| o.status.success())
    else {
        return DiskutilClassification::default();
    };
    parse_diskutil_info(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(not(target_os = "macos"))]
fn classify_macos_volume(_path: &Path) -> DiskutilClassification {
    DiskutilClassification::default()
}

fn mount_points() -> Vec<PathBuf> {
    let mut out = vec![PathBuf::from("/")];
    #[cfg(target_os = "macos")]
    let bases = [PathBuf::from("/Volumes")];
    #[cfg(not(target_os = "macos"))]
    let mut bases: Vec<PathBuf> = Vec::new();
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(user) = std::env::var("USER").ok().filter(|u| valid(u)) {
            bases.push(PathBuf::from(format!("/media/{user}")));
            bases.push(PathBuf::from(format!("/run/media/{user}")));
        }
        bases.push(PathBuf::from("/media"));
        bases.push(PathBuf::from("/mnt"));
    }
    for base in bases {
        let Ok(rd) = fs::read_dir(&base) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && !p.is_symlink() && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn volume_name(path: &Path) -> Option<String> {
    if path == Path::new("/") {
        return Some(if cfg!(target_os = "macos") { "Macintosh HD" } else { "Sistema" }.into());
    }
    path.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty())
}

fn volumes_for(points: Vec<PathBuf>) -> Vec<Volume> {
    let mut out = Vec::new();
    for path in points {
        let Some(name) = volume_name(&path) else { continue };
        let is_root = path == Path::new("/");
        if !is_root && is_ignored_volume_name(&name) {
            continue;
        }
        let classification = if is_root {
            DiskutilClassification {
                ignore: false,
                external: Some(false),
            }
        } else {
            classify_macos_volume(&path)
        };
        if !is_root && classification.ignore {
            continue;
        }
        let df = Command::new("df")
            .arg("-kP")
            .arg(&path)
            .output()
            .ok()
            .filter(|o| o.status.success());
        let sizes = df.as_ref().and_then(|o| {
            parse_df(&String::from_utf8_lossy(&o.stdout))
                .last()
                .map(|r| (Some(r.1), Some(r.2)))
        });
        let (total_bytes, free_bytes) = sizes.unwrap_or((None, None));
        out.push(Volume {
            name,
            path: path.to_string_lossy().into_owned(),
            total_bytes,
            free_bytes,
            external: if is_root {
                false
            } else {
                classification.external.unwrap_or(true)
            },
        });
    }
    out
}

/// Volumes locais e externos (SSDs, HDs, cartões) com espaço livre quando disponível.
#[tauri::command]
pub async fn local_volumes() -> Result<Vec<Volume>> {
    tauri::async_runtime::spawn_blocking(|| Ok(volumes_for(mount_points())))
        .await
        .map_err(|_| "Não foi possível consultar os discos disponíveis.".to_owned())?
}

// O rclone recebe a oportunidade de limpar o arquivo parcial antes da finalização forçada.
fn stop_copy(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .arg("-INT")
            .arg(child.id().to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        for _ in 0..30 {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
struct Group {
    src: String,
    dst: String,
    files: Vec<String>,
    label: String,
}
fn child_path(base: &str, name: &str) -> String {
    if base.ends_with(':') && !base.starts_with('/') {
        format!("{base}{name}")
    } else {
        format!("{base}/{name}")
    }
}
fn stats(engine: &Engine, json: &Value) {
    let mut state = engine.lock();
    let j = &mut state.job;
    j.bytes = json["bytes"].as_u64().unwrap_or_default();
    j.total = json["totalBytes"].as_u64().unwrap_or_default();
    j.files = json["transfers"].as_u64().unwrap_or_default();
    j.speed = json["speed"].as_f64().unwrap_or_default();
    j.goodput_speed = j.speed;
    j.peak_speed = j.peak_speed.max(j.speed);
    j.eta = json["eta"].as_f64();
    if let Some(arr) = json["transferring"].as_array() {
        j.active_connections = arr.len() as u16;
    }
    if let Some(errs) = json["errors"].as_u64() {
        j.retries = j.retries.max(errs as u32);
    }
    let elapsed_ms = j.started.map_or(0, |s| s.elapsed().as_millis() as u64);
    if j.speed > 0.0 || !j.speed_samples.is_empty() {
        if j.speed_samples.len() >= metrics::MAX_SPEED_SAMPLES {
            j.speed_samples.remove(0);
        }
        let prev_ewma = j.speed_samples.last().map_or(j.speed, |s| s.ewma_bps);
        let ewma = 0.35 * j.speed + 0.65 * prev_ewma;
        j.speed_samples.push(metrics::SpeedSample {
            elapsed_ms,
            instant_bps: j.speed,
            ewma_bps: ewma,
            active_connections: j.active_connections,
            active_files: j.active_connections,
            buffer_memory_bytes: j.buffer_memory_bytes,
        });
    }
}
const MAX_MEMORY_MIB: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RcloneProfile {
    transfers: u8,
    checkers: u8,
    buffer_size_mib: u16,
    drive_chunk_size_mib: u16,
    multi_thread_streams: u8,
}

#[cfg(test)]
impl RcloneProfile {
    fn estimated_memory_mib(self, upload: bool) -> u32 {
        let transfers = u32::from(self.transfers);
        let buffer = u32::from(self.buffer_size_mib);
        if upload {
            transfers * (buffer + u32::from(self.drive_chunk_size_mib))
        } else {
            transfers * u32::from(self.multi_thread_streams) * buffer
        }
    }
}

fn floor_pow2_u16(n: u32) -> u16 {
    if n == 0 {
        return 1;
    }
    let shift = 31 - n.leading_zeros();
    (1u32 << shift).min(u32::from(u16::MAX)) as u16
}

/// Calcula orçamento de memória e concorrência do rclone por direção, limite Mbps e paralelismo.
fn rclone_profile(upload: bool, mbps: u32, parallel: u8) -> RcloneProfile {
    let transfers = parallel.clamp(1, 16);
    let t = u32::from(transfers);
    let per_transfer_mbps = if mbps == 0 {
        u32::MAX
    } else {
        (mbps / t).max(1)
    };
    let checkers = if mbps > 0 && mbps <= 20 {
        transfers.clamp(2, 4)
    } else {
        transfers.clamp(4, 8)
    };
    let bw_buffer_mib = match per_transfer_mbps {
        0..=10 => 4,
        11..=80 => 8,
        _ => 16,
    };
    if upload {
        let mem_buffer_mib = if t <= 4 {
            16
        } else if t <= 8 {
            8
        } else {
            4
        };
        let buffer_size_mib = bw_buffer_mib.min(mem_buffer_mib);
        let bw_chunk_mib = match per_transfer_mbps {
            0..=20 => 4,
            21..=80 => 8,
            81..=250 => 16,
            251..=600 => 32,
            _ => 64,
        };
        let remaining_per_transfer =
            (MAX_MEMORY_MIB / t).saturating_sub(u32::from(buffer_size_mib));
        let mem_chunk_mib = floor_pow2_u16(remaining_per_transfer.max(4)).clamp(4, 64);
        let drive_chunk_size_mib = bw_chunk_mib.min(mem_chunk_mib);
        RcloneProfile {
            transfers,
            checkers,
            buffer_size_mib,
            drive_chunk_size_mib,
            multi_thread_streams: 1,
        }
    } else {
        let mem_streams = if t <= 4 {
            4
        } else if t <= 8 {
            2
        } else {
            1
        };
        let bw_streams = if mbps > 0 && (mbps <= 25 || per_transfer_mbps <= 25) {
            1
        } else if per_transfer_mbps <= 100 {
            2
        } else {
            4
        };
        let multi_thread_streams = mem_streams.min(bw_streams);
        let slots = t * u32::from(multi_thread_streams);
        let mem_buffer_mib = if t > 12 {
            4
        } else if slots > 8 || t > 8 {
            8
        } else {
            16
        };
        let buffer_size_mib = bw_buffer_mib.min(mem_buffer_mib);
        RcloneProfile {
            transfers,
            checkers,
            buffer_size_mib,
            drive_chunk_size_mib: 8,
            multi_thread_streams,
        }
    }
}

fn pure_rclone(r: &Request) -> bool {
    let pure = matches!(
        r.tuning
            .as_ref()
            .map_or(selector::EngineKind::Auto, tuning::Tuning::engine),
        selector::EngineKind::Auto
            | selector::EngineKind::RclonePure
            | selector::EngineKind::NativeRust
    );
    pure
}

fn copy_args(r: &Request, files: usize) -> Vec<String> {
    let (profile, extra) = tuning::settings(r, files);
    let pure = pure_rclone(r);
    let has_files = files > 0;
    let mut args = vec![
        "--immutable".into(),
        "--checksum".into(),
        "--no-update-dir-modtime".into(),
        "--no-update-modtime".into(),
        "--drive-skip-shortcuts".into(),
        "--drive-skip-gdocs".into(),
        "--stats=1s".into(),
        "--use-json-log".into(),
        "--stats-log-level=NOTICE".into(),
        "--log-level=NOTICE".into(),
    ];
    if !pure {
        args.extend([
            format!("--buffer-size={}M", profile.buffer_size_mib),
            format!("--drive-chunk-size={}M", profile.drive_chunk_size_mib),
            format!("--multi-thread-streams={}", profile.multi_thread_streams),
            format!("--checkers={}", profile.checkers),
            format!("--transfers={}", profile.transfers),
            "--retries-sleep=1s".into(),
        ]);
        args.extend(extra);
    }
    if r.mbps > 0 {
        args.push(format!("--bwlimit={}B", u64::from(r.mbps) * 125_000));
    }
    if has_files {
        args.extend(["--files-from-raw".into(), "-".into()]);
        if !pure {
            args.push("--no-traverse".into());
        }
    } else {
        args.push("--create-empty-src-dirs".into());
        if r.upload {
            args.push(format!(
                "--exclude=.rsend-{}.part",
                "[a-zA-Z0-9]".repeat(32)
            ));
        }
    }
    args
}

impl Tool {
    fn copy(&self, group: Group, r: &Request, engine: &Engine) -> Result<()> {
        engine.check()?;
        let mut cmd = self.command_with_defaults("copy", pure_rclone(r))?;
        #[cfg(test)]
        cmd.arg("--disable=Copy"); // Força a leitura de bytes em vez do clone instantâneo do APFS.
        cmd.args(copy_args(r, group.files.len()));
        self.run_copy(cmd, group, engine)
    }
    fn run_copy(&self, mut cmd: Command, group: Group, engine: &Engine) -> Result<()> {
        engine.check()?;
        let has_files = !group.files.is_empty();
        cmd.stdout(Stdio::null()).stdin(if has_files {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        cmd.args(["--", &group.src, &group.dst]);
        let mut child = cmd.spawn().map_err(|_| MISSING)?;
        let stderr = child.stderr.take().unwrap();
        let reader_engine = engine.clone();
        let reader = thread::spawn(move || {
            let mut error = None;
            let mut duplicate = false;
            for line in BufReader::new(stderr)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if v["msg"].as_str().is_some_and(|msg| {
                        msg.to_ascii_lowercase().contains("duplicate")
                            && msg.to_ascii_lowercase().contains("ignoring")
                    }) {
                        duplicate = true;
                    }
                    if v["stats"].is_object() {
                        stats(&reader_engine, &v["stats"])
                    }
                    if v["level"] == "error" || v["level"] == "fatal" {
                        let reason = failure(&line);
                        if error.is_none() || reason.contains("Conflito") {
                            error = Some(reason)
                        }
                    }
                } else if error.is_none() {
                    error = Some(failure(&line))
                }
            }
            (error, duplicate)
        });
        if let Some(input) = child.stdin.take() {
            let mut writer = BufWriter::new(input);
            let write_ok = group
                .files
                .iter()
                .try_for_each(|file| writeln!(writer, "{file}"))
                .and_then(|()| writer.flush());
            if write_ok.is_err() {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err("Falha ao enviar a seleção ao rclone.".into());
            }
        }
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if engine.check().is_ok() => thread::sleep(Duration::from_millis(120)),
                _ => {
                    stop_copy(&mut child);
                    break None;
                }
            }
        };
        let (error, duplicate) = reader
            .join()
            .map_err(|_| "Não foi possível confirmar o resultado do rclone.")?;
        engine.check()?;
        if duplicate {
            return Err("O rclone ignorou nomes duplicados. Confira o destino e renomeie as duplicatas no Drive.".into());
        }
        if !status.is_some_and(|s| s.success()) {
            return Err(error.unwrap_or_else(|| failure("")));
        }
        Ok(())
    }
    fn transfer(&self, r: Request, engine: &Engine) -> Result<()> {
        let here = local(&r.root, &r.local)?;
        let mac = here.to_str().ok_or(BAD)?.to_owned();
        let drive = self.remote(&r.drive, &r.remote)?;
        let (src, dst) = if r.upload { (mac, drive) } else { (drive, mac) };
        let items = self.list(&src, Some(engine))?;
        if !r.upload {
            space::preflight(self, engine, &r, &src, &here, &items)?;
        }
        let mut files = Vec::new();
        let mut groups = Vec::new();
        for name in &r.names {
            engine.check()?;
            let item = items
                .iter()
                .find(|x| x.name == *name)
                .ok_or("A seleção mudou. Atualize os painéis antes de copiar.")?;
            let path = here.join(name);
            if r.upload && fs::symlink_metadata(&path)
                .map_err(|_| BAD)?
                .file_type()
                .is_symlink()
            {
                return Err(BAD.into());
            }
            if r.upload
                && r.names.len() == 1
                && !item.is_dir
                && item.size >= 16 * 1024 * 1024
                && r.mbps == 0
            {
                let mem = resource::system_memory();
                let mode = r
                    .tuning
                    .as_ref()
                    .map_or(resource::PerformanceMode::Automatic, tuning::Tuning::mode);
                let pref = r
                    .tuning
                    .as_ref()
                    .map_or(selector::EngineKind::Auto, tuning::Tuning::engine);
                let proto = r.tuning.as_ref().map_or(
                    native_download::HttpProtocol::Http1Only,
                    tuning::Tuning::protocol,
                );
                let plan = selector::select_engine(
                    &selector::SelectionContext {
                        direction: adaptive::TransferDirection::Upload,
                        is_google_drive: true,
                        is_single_file: true,
                        file_count: 1,
                        total_bytes: item.size as u64,
                        resume_enabled: r.tuning.as_ref().is_none_or(|t| t.resume()),
                        mode,
                        preferred_engine: pref,
                        protocol: proto,
                        custom_memory_mib: r.tuning.as_ref().map(tuning::Tuning::memory),
                    },
                    mem,
                );
                if plan.primary == selector::EngineKind::NativeRust
                    && self.try_native_drive_upload(&r, &path, &dst, &plan, engine)?
                {
                    return Ok(());
                }
                if item.size >= 64 * 1024 * 1024
                    && r.tuning.as_ref().is_none_or(|t| t.resume())
                    && pref == selector::EngineKind::RcloneLegacy
                    && self.resume_upload(&r, &path, &dst, &item.mod_time, engine)?
                {
                    return Ok(());
                }
            }
            if !r.upload
                && r.names.len() == 1
                && !item.is_dir
                && item.size >= 16 * 1024 * 1024
                && !is_partial(name)
            {
                let mem = resource::system_memory();
                let mode = r
                    .tuning
                    .as_ref()
                    .map_or(resource::PerformanceMode::Automatic, tuning::Tuning::mode);
                let pref = r
                    .tuning
                    .as_ref()
                    .map_or(selector::EngineKind::Auto, tuning::Tuning::engine);
                let proto = r.tuning.as_ref().map_or(
                    native_download::HttpProtocol::Http1Only,
                    tuning::Tuning::protocol,
                );
                let plan = selector::select_engine(
                    &selector::SelectionContext {
                        direction: adaptive::TransferDirection::Download,
                        is_google_drive: true,
                        is_single_file: true,
                        file_count: 1,
                        total_bytes: item.size as u64,
                        resume_enabled: r.tuning.as_ref().is_none_or(|t| t.resume()),
                        mode,
                        preferred_engine: pref,
                        protocol: proto,
                        custom_memory_mib: r.tuning.as_ref().map(tuning::Tuning::memory),
                    },
                    mem,
                );
                if plan.primary == selector::EngineKind::NativeRust
                    && r.mbps == 0
                    && self.try_native_drive_download(
                        &r,
                        &src,
                        name,
                        &path,
                        item.size as u64,
                        &plan,
                        engine,
                    )?
                {
                    return Ok(());
                }
                #[cfg(target_os = "macos")]
                if item.size >= 64 * 1024 * 1024
                    && r.tuning.as_ref().is_none_or(|t| t.resume())
                    && pref == selector::EngineKind::RcloneLegacy
                {
                    {
                        let mut state = engine.lock();
                        state.job.group = 1;
                        state.job.groups = 1;
                        state.job.label = name.clone();
                    }
                    if self.resume_download(
                        &child_path(&src, name),
                        &path,
                        item.size as u64,
                        r.mbps,
                        r.tuning.as_ref().map_or(8, |t| t.buffer()),
                        engine,
                    )? {
                        return Ok(());
                    }
                }
                // O rclone padrão não reutiliza os parciais de outros motores.
                if !path.try_exists().map_err(|_| BAD)? {
                    space::require(&here, item.size as u64)?;
                }
            }
            if item.is_dir {
                groups.push(Group {
                    src: child_path(&src, name),
                    dst: child_path(&dst, name),
                    files: vec![],
                    label: name.clone(),
                });
            } else {
                files.push(name.clone())
            }
        }
        if !files.is_empty() {
            let label = if files.len() == 1 {
                files[0].clone()
            } else {
                format!("{} arquivos", files.len())
            };
            groups.insert(
                0,
                Group {
                    src,
                    dst,
                    files,
                    label,
                },
            );
        }
        engine.lock().job.groups = groups.len();
        for (index, group) in groups.into_iter().enumerate() {
            let rclone_engine_label = match r
                .tuning
                .as_ref()
                .map_or(selector::EngineKind::Auto, tuning::Tuning::engine)
            {
                selector::EngineKind::Auto
                | selector::EngineKind::RclonePure
                | selector::EngineKind::NativeRust => "rclone-pure",
                selector::EngineKind::RcloneLegacy => "rclone-legacy",
                _ => "rclone-optimized",
            };
            {
                let mut data = engine.lock();
                let j = &mut data.job;
                j.completed_bytes += j.bytes;
                j.completed_files += j.files;
                j.bytes = 0;
                j.total = 0;
                j.files = 0;
                j.speed = 0.;
                j.eta = None;
                j.group = index + 1;
                j.label = group.label.clone();
                j.engine = rclone_engine_label.into();
                j.protocol = if rclone_engine_label == "rclone-pure" {
                    "rclone-default"
                } else {
                    "HTTP/1.1"
                }
                .into();
                j.detail = "Copiando e comparando arquivos".into();
            }
            self.copy(group, &r, engine)?;
        }
        Ok(())
    }

    /// Lê credenciais OAuth padrão de um remote `type = drive` sem expor segredos.
    fn drive_bearer_and_root(
        &self,
        drive_name: &str,
        engine: &Engine,
    ) -> Result<Option<(String, String)>> {
        #[cfg(test)]
        if self.config.is_none() {
            return Ok(None);
        }
        let raw = self.query("config", &["show", "--", drive_name], Some(engine))?;
        let Ok(ini) = std::str::from_utf8(&raw) else {
            return Ok(None);
        };
        let val = |key: &str| {
            ini.lines()
                .filter_map(|l| l.split_once('='))
                .find(|(k, _)| k.trim() == key)
                .map(|(_, v)| v.trim())
                .unwrap_or("")
        };
        if val("type") != "drive"
            || ini.lines().filter_map(|l| l.split_once('=')).any(|(k, _)| {
                ![
                    "type",
                    "scope",
                    "token",
                    "client_id",
                    "client_secret",
                    "root_folder_id",
                    "team_drive",
                ]
                .contains(&k.trim())
            })
        {
            return Ok(None);
        }
        let Ok(token) = serde_json::from_str::<Value>(val("token")) else {
            return Ok(None);
        };
        let Some(bearer) = token["access_token"].as_str() else {
            return Ok(None);
        };
        let root_id = [val("root_folder_id"), val("team_drive"), "root"]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("root")
            .to_owned();
        Ok(Some((bearer.to_owned(), root_id)))
    }

    /// Tenta executar download individual de arquivo grande no Drive usando o motor nativo Rust.
    /// Retorna `Ok(false)` para acionar fallback limpo para `rclone` otimizado quando não elegível.
    #[allow(clippy::too_many_arguments)]
    fn try_native_drive_download(
        &self,
        r: &Request,
        src_dir: &str,
        name: &str,
        dest_path: &Path,
        total_size: u64,
        plan: &selector::EnginePlan,
        engine: &Engine,
    ) -> Result<bool> {
        if dest_path.exists() {
            return Ok(false);
        }
        let Some((bearer, _)) = self.drive_bearer_and_root(&r.drive, engine)? else {
            return Ok(false);
        };
        // Busca ID único + hashes do arquivo remoto via lsjson --hash
        let raw = self.query(
            "lsjson",
            &["--hash", "--no-mimetype", "--files-only", "--", src_dir],
            Some(engine),
        )?;
        let Ok(entries) = serde_json::from_slice::<Vec<Value>>(&raw) else {
            return Ok(false);
        };
        let mut matches = entries.iter().filter(|v| v["Name"] == name);
        let Some(entry) = matches.next() else {
            return Ok(false);
        };
        if matches.next().is_some() {
            return Ok(false); // nome duplicado -> rclone trata de forma explícita
        }
        let Some(file_id) = entry["ID"].as_str() else {
            return Ok(false);
        };
        let expected_md5 = entry["Hashes"]["md5"].as_str().map(str::to_owned);
        let expected_sha256 = entry["Hashes"]["sha256"].as_str().map(str::to_owned);
        let remote_rev = entry["ModTime"].as_str().map(str::to_owned);

        let mode = r
            .tuning
            .as_ref()
            .map_or(resource::PerformanceMode::Automatic, tuning::Tuning::mode);
        let adaptive = r.tuning.as_ref().is_none_or(tuning::Tuning::adaptive);
        let max_streams = r
            .tuning
            .as_ref()
            .map_or(16usize, |t| usize::from(t.streams()).clamp(2, 32));
        let init_streams = if adaptive {
            4usize.min(max_streams)
        } else {
            max_streams
        };
        let chunk_bytes = u64::from(
            r.tuning
                .as_ref()
                .map_or(8u16, tuning::Tuning::download_chunk),
        ) * 1024
            * 1024;

        {
            let mut data = engine.lock();
            let j = &mut data.job;
            j.group = 1;
            j.groups = 1;
            j.label = name.to_owned();
            j.total = total_size;
            j.engine = "native-rust-download".into();
            j.protocol = match plan.protocol {
                native_download::HttpProtocol::Http2PriorKnowledge => "HTTP/2".into(),
                _ => "HTTP/1.1".into(),
            };
            j.detail = "Baixando em múltiplos fluxos (motor nativo Rust)".into();
        }

        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel_watcher_flag = cancel_flag.clone();
        let cancel_watcher_engine = engine.clone();
        let done_watcher = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_watcher_clone = done_watcher.clone();
        let watcher = thread::spawn(move || {
            while !done_watcher_clone.load(std::sync::atomic::Ordering::Relaxed) {
                if cancel_watcher_engine.check().is_err() {
                    cancel_watcher_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    break;
                }
                thread::sleep(Duration::from_millis(120));
            }
        });

        let progress_engine = engine.clone();
        let spec = native_download::DownloadSpec {
            url: format!(
                "https://www.googleapis.com/drive/v3/files/{file_id}?alt=media&supportsAllDrives=true&acknowledgeAbuse=false"
            ),
            bearer_token: Some(bearer),
            destination: dest_path.to_path_buf(),
            total_size,
            expected_md5,
            expected_sha256,
            remote_revision: remote_rev,
            initial_streams: init_streams,
            max_streams,
            chunk_bytes,
            adaptive,
            mode,
            protocol: plan.protocol,
            resume: r.tuning.as_ref().is_none_or(tuning::Tuning::resume),
            reference_capacity_bps: None,
        };

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("Falha ao iniciar runtime assíncrono: {e}"))?;
        let budget = resource::MemoryBudget::new(plan.payload_budget_bytes);
        let client = native_download::build_download_client(plan.protocol, max_streams)?;

        let outcome = rt.block_on(native_download::download_file(
            &client,
            spec,
            budget,
            cancel_flag,
            move |p| {
                let mut data = progress_engine.lock();
                let j = &mut data.job;
                j.bytes = p.completed_bytes;
                j.total = p.total_bytes;
                j.resumed_bytes = p.resumed_bytes;
                j.speed = p.speed_bps;
                j.goodput_speed = p.speed_bps;
                j.peak_speed = j.peak_speed.max(p.speed_bps);
                j.active_connections = p.active_connections;
                j.buffer_memory_bytes = p.buffer_memory_bytes;
                j.peak_memory_bytes = j.peak_memory_bytes.max(p.buffer_memory_bytes);
                j.eta = (p.speed_bps > 1.0).then_some(
                    p.total_bytes.saturating_sub(p.completed_bytes) as f64 / p.speed_bps,
                );
            },
        ));

        done_watcher.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = watcher.join();

        match outcome {
            Ok(out) => {
                let mut data = engine.lock();
                let j = &mut data.job;
                j.bytes = out.total_size;
                j.total = out.total_size;
                j.files = 1;
                j.resumed_bytes = out.resumed_bytes;
                j.retries = out.telemetry.retries;
                j.rate_limit_hits = out.telemetry.rate_limit_hits;
                j.verify_ms = Some(out.telemetry.phases.verify_ms);
                j.peak_memory_bytes = out.telemetry.peak_memory_bytes;
                j.saturated = out.telemetry.saturated;
                j.protocol = out.telemetry.protocol;
                j.speed_samples = out.telemetry.samples;
                Ok(true)
            }
            Err(err) => {
                engine.check()?;
                // Se houve erro de integridade ou cancelamento, propaga; erros de protocolo caem para fallback rclone.
                if err.contains("integridade")
                    || err.starts_with("Espaço insuficiente")
                    || err.contains("alterado")
                    || err.contains("já existe")
                {
                    Err(err)
                } else {
                    Ok(false)
                }
            }
        }
    }

    /// Tenta executar upload individual de arquivo grande no Drive com double-buffering e SHA-256 inline.
    fn try_native_drive_upload(
        &self,
        r: &Request,
        path: &Path,
        dst: &str,
        plan: &selector::EnginePlan,
        engine: &Engine,
    ) -> Result<bool> {
        let name = &r.names[0];
        if !name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-()".contains(c))
            || self
                .list(dst, Some(engine))?
                .iter()
                .any(|i| i.name == *name)
        {
            return Ok(false);
        }
        let Some((bearer, root_id)) = self.drive_bearer_and_root(&r.drive, engine)? else {
            return Ok(false);
        };
        let parent_id = if let Some((last, parts)) = r.remote.split_last() {
            let dir = self.remote(&r.drive, parts)?;
            let list: Vec<Value> = serde_json::from_slice(&self.query(
                "lsjson",
                &["--dirs-only", "--drive-skip-shortcuts", "--", &dir],
                Some(engine),
            )?)
            .map_err(|_| BAD)?;
            let mut matches = list.iter().filter(|v| v["Name"] == last.as_str());
            let Some(id) = matches.next().and_then(|v| v["ID"].as_str()) else {
                return Ok(false);
            };
            if matches.next().is_some() {
                return Err(BAD.into());
            }
            id.to_owned()
        } else {
            root_id
        };

        let mode = r
            .tuning
            .as_ref()
            .map_or(resource::PerformanceMode::Automatic, tuning::Tuning::mode);
        let adaptive = r.tuning.as_ref().is_none_or(tuning::Tuning::adaptive);
        let chunk_bytes = u64::from(
            r.tuning
                .as_ref()
                .map_or(32u16, tuning::Tuning::upload_chunk),
        ) * 1024
            * 1024;
        let total_size = fs::metadata(path).map_err(|_| BAD)?.len();

        {
            let mut data = engine.lock();
            let j = &mut data.job;
            j.group = 1;
            j.groups = 1;
            j.label = name.clone();
            j.total = total_size;
            j.engine = "native-rust-upload".into();
            j.protocol = match plan.protocol {
                native_download::HttpProtocol::Http2PriorKnowledge => "HTTP/2".into(),
                _ => "HTTP/1.1".into(),
            };
            j.detail =
                "Enviando com pipeline assíncrono e SHA-256 inline (motor nativo Rust)".into();
        }

        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel_watcher_flag = cancel_flag.clone();
        let cancel_watcher_engine = engine.clone();
        let done_watcher = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_watcher_clone = done_watcher.clone();
        let watcher = thread::spawn(move || {
            while !done_watcher_clone.load(std::sync::atomic::Ordering::Relaxed) {
                if cancel_watcher_engine.check().is_err() {
                    cancel_watcher_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    break;
                }
                thread::sleep(Duration::from_millis(120));
            }
        });

        let state_path = if r.tuning.as_ref().is_none_or(tuning::Tuning::resume) {
            adaptive::LearnedProfileStore::default_path().map(|p| {
                let key_hash = {
                    use sha2::{Digest, Sha256};
                    let mut h = Sha256::new();
                    h.update(dst.as_bytes());
                    h.update(b"/");
                    h.update(name.as_bytes());
                    h.finalize()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                };
                p.with_file_name(format!("upload-sessions/{key_hash}.json"))
            })
        } else {
            None
        };

        let progress_engine = engine.clone();
        let spec = native_upload::UploadSpec {
            initiate_url: "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&supportsAllDrives=true&fields=id,name,size,sha256Checksum,md5Checksum".into(),
            bearer_token: Some(bearer),
            source: path.to_path_buf(),
            remote_name: name.clone(),
            parent_id: Some(parent_id),
            chunk_bytes,
            adaptive,
            mode,
            protocol: plan.protocol,
            resume_state_path: state_path,
            reference_capacity_bps: None,
        };

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("Falha ao iniciar runtime assíncrono: {e}"))?;
        let budget = resource::MemoryBudget::new(plan.payload_budget_bytes);
        let client = native_upload::build_upload_client(plan.protocol, 8)?;

        let outcome = rt.block_on(native_upload::upload_file(
            &client,
            spec,
            budget,
            cancel_flag,
            move |p| {
                let mut data = progress_engine.lock();
                let j = &mut data.job;
                j.bytes = p.acked_bytes;
                j.total = p.total_bytes;
                j.resumed_bytes = p.resumed_bytes;
                j.speed = p.speed_bps;
                j.goodput_speed = p.speed_bps;
                j.peak_speed = j.peak_speed.max(p.speed_bps);
                j.active_connections = 1;
                j.buffer_memory_bytes = p.buffer_memory_bytes;
                j.peak_memory_bytes = j.peak_memory_bytes.max(p.buffer_memory_bytes);
                j.eta = (p.speed_bps > 1.0)
                    .then_some(p.total_bytes.saturating_sub(p.acked_bytes) as f64 / p.speed_bps);
            },
        ));

        done_watcher.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = watcher.join();

        match outcome {
            Ok(out) => {
                let mut data = engine.lock();
                let j = &mut data.job;
                j.bytes = out.total_size;
                j.total = out.total_size;
                j.files = 1;
                j.resumed_bytes = out.resumed_bytes;
                j.retries = out.telemetry.retries;
                j.rate_limit_hits = out.telemetry.rate_limit_hits;
                j.verify_ms = Some(out.telemetry.phases.verify_ms);
                j.peak_memory_bytes = out.telemetry.peak_memory_bytes;
                j.saturated = out.telemetry.saturated;
                j.protocol = out.telemetry.protocol;
                j.speed_samples = out.telemetry.samples;
                Ok(true)
            }
            Err(err) => {
                engine.check()?;
                if err.contains("integridade") {
                    Err(err)
                } else {
                    Ok(false)
                }
            }
        }
    }
}
impl Engine {
    fn start(&self, r: Request, tool: Tool) -> Result<Job> {
        validate(&r.names)?;
        validate(&r.remote)?;
        validate(&r.local)?;
        if r.names.is_empty()
            || r.names.len() > 5000
            || !(1..=128).contains(&r.parallel)
            || r.tuning.as_ref().is_some_and(|t| !t.valid())
            || r.mbps > 10000
            || r.names.iter().collect::<HashSet<_>>().len() != r.names.len()
        {
            return Err("Seleção ou limites inválidos.".into());
        }
        let mac = r.root.join(r.local.join("/")).display().to_string();
        let drive = format!("{}:{}", r.drive, r.remote.join("/"));
        let (source, destination) = if r.upload { (mac, drive) } else { (drive, mac) };
        self.launch(
            Some(r.root.clone()),
            source,
            destination,
            r.names.len(),
            move |engine| tool.transfer(r, engine),
        )
    }

    fn launch(
        &self,
        root: Option<PathBuf>,
        source: String,
        destination: String,
        count: usize,
        operation: impl FnOnce(&Engine) -> Result<()> + Send + std::panic::UnwindSafe + 'static,
    ) -> Result<Job> {
        let mut state = self.lock();
        if state.job.active || state.connecting {
            return Err(BUSY.into());
        }
        if root.is_some() && root != state.root {
            return Err(BAD.into());
        }
        let cloud_only = root.is_none();
        let j = Job {
            id: state.job.id + 1,
            cloud_only,
            started: Some(Instant::now()),
            active: true,
            status: "running".into(),
            detail: "Conferindo a seleção".into(),
            source,
            destination,
            label: format!("{count} item(ns)"),
            ..Job::default()
        };
        state.job = j.clone();
        state.cancel = false;
        drop(state);
        let handle = self.clone();
        thread::spawn(move || {
            let result = std::panic::catch_unwind(|| operation(&handle))
                .unwrap_or_else(|_| Err("Erro interno na cópia.".into()));
            let mut data = handle.lock();
            let canceled = data.cancel;
            let j = &mut data.job;
            j.elapsed_seconds = j.started.take().map_or(0., |t| t.elapsed().as_secs_f64());
            j.active = false;
            j.speed = 0.;
            j.eta = None;
            if canceled {
                j.status = "canceled".into();
                j.detail = CANCEL.into()
            } else if let Err(msg) = result {
                j.status = "failed".into();
                j.detail = msg
            } else {
                j.status = "done".into();
                j.detail = if cloud_only {
                    "Clonagem entre Drives concluída."
                } else {
                    "Lote concluído. Arquivos iguais são ignorados."
                }
                .into()
            }
        });
        Ok(j)
    }
}
#[tauri::command]
pub fn start_copy(engine: State<'_, Engine>, request: Request) -> Result<Job> {
    engine.start(request, Tool::default())
}
#[tauri::command]
pub fn copy_status(engine: State<'_, Engine>) -> Job {
    let mut j = engine.lock().job.clone();
    if let Some(start) = j.started {
        j.elapsed_seconds = start.elapsed().as_secs_f64();
    }
    j
}
#[tauri::command]
pub fn cancel_copy(engine: State<'_, Engine>, id: u64) -> Result<()> {
    let mut data = engine.lock();
    if data.job.id != id || !data.job.active {
        return Err("Esta cópia já terminou.".into());
    }
    data.cancel = true;
    data.job.detail = "Interrompendo…".into();
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineDiagnostics {
    pub memory: resource::SystemMemoryInfo,
    pub automatic_budget_mib: u64,
    pub max_performance_budget_mib: u64,
    pub economic_budget_mib: u64,
    pub rclone_version: Option<String>,
    pub learned_profiles: usize,
}

#[tauri::command]
pub fn get_engine_diagnostics() -> EngineDiagnostics {
    let memory = resource::system_memory();
    let to_mib = |b: u64| b / (1024 * 1024);
    let rclone_version = Tool::default()
        .binary()
        .ok()
        .and_then(|bin| rclone_opt::detect_rclone_version(&bin))
        .map(|v| format!("v{}.{}.{}", v.major, v.minor, v.patch));
    let learned_profiles = adaptive::LearnedProfileStore::default_path()
        .map(|p| adaptive::LearnedProfileStore::load(&p).profiles.len())
        .unwrap_or(0);
    EngineDiagnostics {
        memory,
        automatic_budget_mib: to_mib(resource::safe_payload_budget_bytes(
            memory,
            resource::PerformanceMode::Automatic,
            None,
        )),
        max_performance_budget_mib: to_mib(resource::safe_payload_budget_bytes(
            memory,
            resource::PerformanceMode::MaxPerformance,
            None,
        )),
        economic_budget_mib: to_mib(resource::safe_payload_budget_bytes(
            memory,
            resource::PerformanceMode::Economic,
            None,
        )),
        rclone_version,
        learned_profiles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    #[test]
    fn rejects_unsafe_components_and_limits() {
        for bad in ["", ".", "..", "../video", "/tmp", "a/b", "a\nb", "a\\b"] {
            assert!(!valid(bad))
        }
        assert!(valid("Vídeo 01 [V2].mov"));
        assert!(valid("--help.mp4"));
        assert_eq!(child_path("RIVE:", "pasta"), "RIVE:pasta");
        assert_eq!(child_path("RIVE:sub", "pasta"), "RIVE:sub/pasta");
    }
    #[test]
    fn hides_credentials() {
        assert!(!failure("invalid_grant secret-token").contains("secret-token"));
        assert!(failure("immutable file modified").contains("Conflito"));
    }
    #[test]
    fn parses_live_counters() {
        let e = Engine::default();
        stats(
            &e,
            &serde_json::json!({"bytes":21,"totalBytes":42,"transfers":1,"speed":10.5,"eta":2}),
        );
        let j = &e.lock().job;
        assert_eq!(
            (j.bytes, j.total, j.files, j.speed, j.eta),
            (21, 42, 1, 10.5, Some(2.))
        );
    }
    struct Fixture {
        root: PathBuf,
        mac: PathBuf,
        cloud: PathBuf,
        tool: Tool,
        engine: Engine,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
                "rsend-{}-{:?}-{}",
                std::process::id(),
                thread::current().id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&root).unwrap();
            let mac = root.join("Meu Mac");
            let cloud = root.join("Drive");
            let conf = root.join("rclone.conf");
            fs::create_dir(&mac).unwrap();
            fs::create_dir(&cloud).unwrap();
            fs::write(
                &conf,
                format!(
                    "[Mídia]\ntype = alias\nremote = {}\n[Ignorar]\ntype = local\n",
                    cloud.display()
                ),
            )
            .unwrap();
            let engine = Engine::default();
            engine.lock().root = Some(mac.clone());
            Self {
                root,
                mac,
                cloud,
                tool: Tool { config: Some(conf) },
                engine,
            }
        }
        fn request(&self, names: &[&str], upload: bool) -> Request {
            Request {
                root: self.mac.clone(),
                local: vec![],
                remote: vec![],
                names: names.iter().map(|x| x.to_string()).collect(),
                drive: "Mídia".into(),
                upload,
                parallel: 8,
                mbps: 0,
                tuning: None,
            }
        }
        fn run(&self, r: Request) -> Job {
            self.engine.start(r, self.tool.clone()).unwrap();
            self.wait()
        }
        fn wait(&self) -> Job {
            let t = Instant::now();
            while self.engine.active() {
                assert!(t.elapsed().as_secs() < 25);
                thread::sleep(Duration::from_millis(50))
            }
            self.engine.lock().job.clone()
        }
    }
    #[test]
    fn rejects_unapproved_paths_and_parallelism() {
        let f = Fixture::new();
        let mut r = f.request(&["movie"], true);
        r.parallel = 129;
        assert!(f.engine.start(r.clone(), f.tool.clone()).is_err());
        r.parallel = 8;
        r.root = f.cloud.clone();
        assert!(f.engine.start(r, f.tool.clone()).is_err());
        assert!(local(&f.mac, &["..".into()]).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn refuses_symlink_escape() {
        let f = Fixture::new();
        std::os::unix::fs::symlink(&f.cloud, f.mac.join("atalho")).unwrap();
        assert!(local(&f.mac, &["atalho".into()]).is_err());
        assert!(safe_target(&f.mac, &f.engine).is_err());
    }
    #[test]
    fn restart_partial_folder_preserves_existing_files_and_downloads_only_missing() {
        let f = Fixture::new();
        let source = f.cloud.join("Projeto/Câmera A");
        let dest = f.mac.join("Projeto/Câmera A");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(source.join("pronto.mov"), b"pronto").unwrap();
        fs::write(dest.join("pronto.mov"), b"pronto").unwrap();
        fs::write(dest.join("local.wav"), b"original").unwrap();
        fs::write(source.join("falta.mov"), b"novo").unwrap();
        let job = f.run(f.request(&["Projeto"], false));
        assert_eq!(job.status, "done", "{}", job.detail);
        assert_eq!(job.files + job.completed_files, 1);
        assert_eq!(fs::read(dest.join("falta.mov")).unwrap(), b"novo");
        assert_eq!(fs::read(dest.join("local.wav")).unwrap(), b"original");
        fs::write(source.join("pronto.mov"), b"mudado").unwrap();
        let conflict = f.run(f.request(&["Projeto"], false));
        assert_eq!(conflict.status, "failed");
        assert_eq!(fs::read(dest.join("pronto.mov")).unwrap(), b"pronto");
    }

    #[test]
    fn only_the_chosen_files_and_tree_roundtrip() {
        let f = Fixture::new();
        assert_eq!(f.tool.drives().unwrap(), ["Mídia"]);
        assert!(f.tool.remote(":local:", &[]).is_err());
        assert!(f.tool.remote("Ignorar", &[]).is_err());
        let project = "Job [02]";
        fs::create_dir_all(f.mac.join(project).join("CAM A/vazia")).unwrap();
        for i in 0..12 {
            fs::write(
                f.mac.join(project).join(format!("CAM A/{i}.mov")),
                vec![i as u8; 4096],
            )
            .unwrap()
        }
        for file in ["--flag.mov", "Vídeo #2.wav", "fora.mov"] {
            fs::write(f.mac.join(file), b"teste").unwrap()
        }
        let selection = ["--flag.mov", "Vídeo #2.wav", project];
        let j = f.run(f.request(&selection, true));
        assert_eq!(j.status, "done", "{}", j.detail);
        assert_eq!(j.files + j.completed_files, 14);
        assert!(!f.cloud.join("fora.mov").exists());
        assert!(f.cloud.join("--flag.mov").exists());
        fs::create_dir(f.mac.join("retorno")).unwrap();
        let mut r = f.request(&selection, false);
        r.local = vec!["retorno".into()];
        let j = f.run(r);
        assert_eq!(j.status, "done", "{}", j.detail);
        let dest = f.mac.join("retorno");
        assert!(dest.join(project).join("CAM A/vazia").is_dir());
        for i in 0..12 {
            assert_eq!(
                fs::read(dest.join(project).join(format!("CAM A/{i}.mov"))).unwrap(),
                vec![i as u8; 4096]
            )
        }
        assert!(fs::read_dir(dest).unwrap().count() == 3);
    }
    #[test]
    fn preserves_existing_different_content_and_unrelated_files() {
        let f = Fixture::new();
        fs::write(f.mac.join("edit.mov"), b"novo").unwrap();
        fs::write(f.cloud.join("edit.mov"), b"velh").unwrap();
        fs::write(f.cloud.join("keep"), b"abc").unwrap();
        let j = f.run(f.request(&["edit.mov"], true));
        assert_eq!(j.status, "failed");
        assert!(j.detail.contains("Conflito"), "{}", j.detail);
        assert_eq!(fs::read(f.cloud.join("edit.mov")).unwrap(), b"velh");
        assert!(f.cloud.join("keep").exists());
    }
    #[test]
    fn repeated_identical_copy_skips_and_missing_sources_fail() {
        let f = Fixture::new();
        fs::write(f.mac.join("foto.jpg"), b"abc").unwrap();
        let r = f.request(&["foto.jpg"], true);
        assert_eq!(f.run(r.clone()).files, 1);
        let j = f.run(r);
        assert_eq!(j.status, "done");
        assert_eq!(j.files, 0);
        assert_eq!(f.run(f.request(&["sumiu.jpg"], true)).status, "failed");
    }
    #[test]
    fn cancel_and_exclusive_batch() {
        let f = Fixture::new();
        let mut r = f.request(&["longo.mov"], true);
        r.mbps = 1;
        fs::write(f.mac.join("longo.mov"), vec![2u8; 3_000_000]).unwrap();
        f.engine.start(r.clone(), f.tool.clone()).unwrap();
        assert!(f.engine.start(r, f.tool.clone()).is_err());
        let limit = Instant::now();
        while f.engine.lock().job.bytes == 0 && limit.elapsed() < Duration::from_secs(8) {
            thread::sleep(Duration::from_millis(100));
        }
        assert!(f.engine.active());
        assert!(f.engine.lock().job.bytes > 0);
        f.engine.lock().cancel = true;
        assert_eq!(f.wait().status, "canceled");
        assert!(!f.cloud.join("longo.mov").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn resume_verified_prefix_and_reject_corrupt_partial() {
        let f = Fixture::new();
        let dst = f.mac.join("clip.mov");
        let part = f.mac.join(".rsend-e80b5017098950fc58aad83c8c14978e.part");
        fs::write(f.cloud.join("clip.mov"), b"abcdef").unwrap();
        let run = || {
            f.tool
                .resume_download("Mídia:clip.mov", &dst, 6, 0, 8, &f.engine)
        };
        fs::write(&part, b"abc").unwrap();
        assert!(run().unwrap());
        assert_eq!(fs::read(&dst).unwrap(), b"abcdef");
        assert!(!part.exists());
        assert!(!run().unwrap());
        fs::remove_file(&dst).unwrap();
        fs::write(&part, b"bad").unwrap();
        assert!(run().is_err());
        assert!(!dst.exists());
        assert_eq!(fs::read(&part).unwrap(), b"baddef");
    }
    #[test]
    fn exclude_partials_from_folder_upload() {
        let f = Fixture::new();
        fs::create_dir(f.mac.join("clips")).unwrap();
        let part = "clips/.rsend-e80b5017098950fc58aad83c8c14978e.part";
        fs::write(f.mac.join(part), b"abc").unwrap();
        fs::write(f.mac.join("clips/movie"), b"movie").unwrap();
        assert_eq!(f.run(f.request(&["clips"], true)).status, "done");
        assert!(!f.cloud.join(part).exists());
        assert!(f.cloud.join("clips/movie").exists());
    }
    #[test]
    fn rclone_profile_respects_memory_budget_and_limits() {
        for upload in [false, true] {
            for mbps in [0, 1, 10, 20, 50, 100, 300, 1000, 10_000] {
                for parallel in 0..=20 {
                    let profile = rclone_profile(upload, mbps, parallel);
                    assert_eq!(profile.transfers, parallel.clamp(1, 16));
                    assert!(
                        profile.estimated_memory_mib(upload) <= MAX_MEMORY_MIB,
                        "upload={upload} mbps={mbps} parallel={parallel} => {profile:?}"
                    );
                    assert!(profile.drive_chunk_size_mib.is_power_of_two());
                    assert!((4..=64).contains(&profile.drive_chunk_size_mib));
                    assert!((4..=16).contains(&profile.buffer_size_mib));
                    assert!((2..=8).contains(&profile.checkers));
                    assert!((1..=4).contains(&profile.multi_thread_streams));
                    if upload {
                        assert_eq!(profile.multi_thread_streams, 1);
                    } else {
                        assert!(
                            u32::from(profile.transfers) * u32::from(profile.multi_thread_streams)
                                <= 16
                        );
                    }
                    if mbps == 1 {
                        assert_eq!(profile.multi_thread_streams, 1);
                        assert_eq!(profile.buffer_size_mib, 4);
                    }
                }
            }
        }
    }
    #[test]
    fn rclone_profile_adapts_to_direction_mbps_and_parallel() {
        assert_eq!(
            rclone_profile(true, 0, 1),
            RcloneProfile {
                transfers: 1,
                checkers: 4,
                buffer_size_mib: 16,
                drive_chunk_size_mib: 64,
                multi_thread_streams: 1,
            }
        );
        assert_eq!(
            rclone_profile(false, 0, 1),
            RcloneProfile {
                transfers: 1,
                checkers: 4,
                buffer_size_mib: 16,
                drive_chunk_size_mib: 8,
                multi_thread_streams: 4,
            }
        );
        assert_eq!(
            rclone_profile(true, 0, 16),
            RcloneProfile {
                transfers: 16,
                checkers: 8,
                buffer_size_mib: 4,
                drive_chunk_size_mib: 8,
                multi_thread_streams: 1,
            }
        );
        assert_eq!(
            rclone_profile(false, 0, 16),
            RcloneProfile {
                transfers: 16,
                checkers: 8,
                buffer_size_mib: 4,
                drive_chunk_size_mib: 8,
                multi_thread_streams: 1,
            }
        );
        assert_eq!(
            rclone_profile(true, 16, 8),
            RcloneProfile {
                transfers: 8,
                checkers: 4,
                buffer_size_mib: 4,
                drive_chunk_size_mib: 4,
                multi_thread_streams: 1,
            }
        );
        assert_eq!(
            rclone_profile(false, 20, 4),
            RcloneProfile {
                transfers: 4,
                checkers: 4,
                buffer_size_mib: 4,
                drive_chunk_size_mib: 8,
                multi_thread_streams: 1,
            }
        );
    }
    #[test]
    fn copy_args_reflects_effective_configuration_and_preserves_safety() {
        let upload_req = Request {
            root: PathBuf::from("/tmp/root"),
            local: vec![],
            drive: "Drive".into(),
            remote: vec![],
            upload: true,
            names: vec!["a.mov".into()],
            parallel: 4,
            mbps: 0,
            tuning: None,
        };
        let upload_args = copy_args(&upload_req, 4);
        for prefix in [
            "--buffer-size=",
            "--drive-chunk-size=",
            "--multi-thread-streams=",
            "--checkers=",
            "--transfers=",
            "--no-traverse",
        ] {
            assert!(!upload_args.iter().any(|a| a.starts_with(prefix)));
        }
        for required in [
            "--immutable",
            "--checksum",
            "--no-update-dir-modtime",
            "--no-update-modtime",
            "--drive-skip-shortcuts",
            "--drive-skip-gdocs",
            "--files-from-raw",
        ] {
            assert!(
                upload_args.contains(&required.to_string()),
                "faltou {required}"
            );
        }
        assert!(!upload_args.iter().any(|a| a.starts_with("--bwlimit=")));
        assert!(!upload_args.contains(&"--create-empty-src-dirs".to_string()));

        // An experimental native transfer that cannot run must fall back to pure rclone.
        let mut fallback_req = upload_req.clone();
        fallback_req.tuning = Some(serde_json::from_value(serde_json::json!({"streams": 4, "checkers": 8, "buffer": 16, "uploadChunk": 8, "downloadChunk": 8, "cutoff": 32, "memory": 256, "retries": 3, "fastList": false, "resume": false, "engine": "native_rust"})).unwrap());
        assert_eq!(copy_args(&fallback_req, 4), upload_args);

        let download_req = Request {
            root: PathBuf::from("/tmp/root"),
            local: vec![],
            drive: "Drive".into(),
            remote: vec![],
            upload: false,
            names: vec!["pasta".into()],
            parallel: 8,
            mbps: 200,
            tuning: None,
        };
        let download_args = copy_args(&download_req, 0);
        for prefix in [
            "--buffer-size=",
            "--drive-chunk-size=",
            "--multi-thread-streams=",
            "--checkers=",
            "--transfers=",
            "--no-traverse",
        ] {
            assert!(!download_args.iter().any(|a| a.starts_with(prefix)));
        }
        for required in [
            "--immutable",
            "--checksum",
            "--bwlimit=25000000B",
            "--create-empty-src-dirs",
        ] {
            assert!(
                download_args.contains(&required.to_string()),
                "faltou {required}"
            );
        }
        assert!(!download_args.contains(&"--files-from-raw".to_string()));
    }

    #[test]
    fn clone_with_two_temporary_aliases_and_no_mac_selection() {
        let f = Fixture::new();
        f.engine.lock().root = None;
        let dst = f.root.join("Destino");
        fs::create_dir(&dst).unwrap();
        let mut config = fs::OpenOptions::new()
            .append(true)
            .open(f.tool.config.as_ref().unwrap())
            .unwrap();
        writeln!(
            config,
            "[Arquivo]\ntype = alias\nremote = {}",
            dst.display()
        )
        .unwrap();
        drop(config);
        fs::create_dir_all(f.cloud.join("clips/vazia")).unwrap();
        fs::write(f.cloud.join("clips/cena.mov"), b"cena").unwrap();
        fs::write(f.cloud.join("som.wav"), b"som").unwrap();
        fs::write(f.cloud.join("fora"), b"fora").unwrap();
        let run = || {
            let req=serde_json::from_value(serde_json::json!({"sourceDrive":"Mídia","destinationDrive":"Arquivo","sourceParts":[],"destinationParts":[],"names":["clips","som.wav"],"parallel":2})).unwrap();
            f.tool.clone_drive(req, &f.engine)
        };
        // Em macOS APFS o backend `local` expõe Features.Copy = true (clonefile);
        // em filesystems Linux sem reflink, `rclone backend features` retorna Copy = false.
        let features_raw = f
            .tool
            .query("backend", &["features", "--", "Arquivo:"], None)
            .unwrap();
        let features: Value = serde_json::from_slice(&features_raw).unwrap();
        if features["Features"]["Copy"] != true {
            assert!(run().unwrap_err().contains("Clonagem indisponível"));
            return;
        }
        run().unwrap();
        assert!(dst.join("clips/vazia").is_dir());
        assert_eq!(fs::read(dst.join("clips/cena.mov")).unwrap(), b"cena");
        assert_eq!(fs::read(dst.join("som.wav")).unwrap(), b"som");
        assert!(!dst.join("fora").exists());
        assert_eq!(fs::read_dir(&f.mac).unwrap().count(), 0);
        assert!(run().unwrap_err().contains("Conflito"));
        f.engine.lock().cancel = true;
        assert!(run().is_err());
    }

    #[test]
    fn parses_account_and_volume_outputs() {
        let (t, u, f) = parse_about(br#"{"total":100,"used":40,"free":60}"#);
        assert_eq!((t, u, f), (Some(100), Some(40), Some(60)));
        assert_eq!(parse_about(b"nao e json"), (None, None, None));
        let (email, name) = parse_userinfo("Email: rive@example.com\nName: RIVE Studio\n");
        assert_eq!(email.as_deref(), Some("rive@example.com"));
        assert_eq!(name.as_deref(), Some("RIVE Studio"));
        assert_eq!(parse_userinfo("sem dados"), (None, None));
        let rows = parse_df(
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk3s1 100 40 60 40% /Volumes/SSD A\n",
        );
        assert_eq!(rows, vec![("/Volumes/SSD A".to_string(), 102_400, 61_440)]);
        assert!(parse_df("cabecalho\nlinha invalida\n").is_empty());
        assert_eq!(account_status(true, ""), ("connected", None));
        assert_eq!(account_status(false, "oauth2: invalid_grant").0, "reauth");
        assert_eq!(account_status(false, "dial tcp: timeout").0, "unavailable");
        assert_eq!(volume_name(Path::new("/Volumes/RIVE_SSD")).as_deref(), Some("RIVE_SSD"));
        let v = volumes_for(vec![PathBuf::from("/")]);
        assert_eq!(v.len(), 1);
        assert!(v[0].total_bytes.is_some_and(|b| b > 0));
        assert!(!v[0].external);
    }

    #[test]
    fn creates_folders_without_overwriting() {
        let fx = Fixture::new();
        let dir = fx.mac.canonicalize().unwrap();
        let created = create_local_folder(&dir, &[], "Dia 01").unwrap();
        assert!(created.is_dir());
        assert_eq!(create_local_folder(&dir, &[], "Dia 01").unwrap_err(), EXISTS);
        fs::write(fx.mac.join("arquivo.txt"), b"x").unwrap();
        assert_eq!(create_local_folder(&dir, &[], "arquivo.txt").unwrap_err(), EXISTS);
        assert_eq!(fs::read(fx.mac.join("arquivo.txt")).unwrap(), b"x");
        assert_eq!(create_local_folder(&dir, &[], "a/b").unwrap_err(), BAD_NAME);
        assert_eq!(create_local_folder(&dir, &["..".into()], "x").unwrap_err(), BAD);
        let sub = create_local_folder(&dir, &[], "Sub").unwrap();
        assert!(create_local_folder(&dir, &["Sub".into()], "Dia 02").unwrap().starts_with(&sub));
        let target = create_remote_folder(&fx.tool, "Mídia", &[], "Projeto").unwrap();
        assert_eq!(target, "Mídia:Projeto");
        assert!(fx.cloud.join("Projeto").is_dir());
        assert_eq!(create_remote_folder(&fx.tool, "Mídia", &[], "Projeto").unwrap_err(), EXISTS);
        assert_eq!(create_remote_folder(&fx.tool, "Outro", &[], "X").unwrap_err(), "Selecione uma conexão Google Drive configurada no rclone.");
    }

    #[test]
    fn resolves_bundled_rclone_independent_of_app_name() {
        let dir = std::env::temp_dir().join(format!("rsend-bundle-{}", std::process::id()));
        let macos = dir.join("RSend.app/Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        let sidecar = macos.join("rclone");
        fs::write(&sidecar, b"#!/bin/sh\n").unwrap();
        let exe = macos.join("RSend");
        assert_eq!(
            resolve_rclone_binary(Some(&exe), &[]),
            Some(sidecar.clone())
        );
        let alt_exe = macos.join("rsend");
        assert_eq!(
            resolve_rclone_binary(Some(&alt_exe), &[]),
            Some(sidecar)
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn lists_zero_drives_when_config_is_missing_or_empty() {
        let missing = std::env::temp_dir().join(format!("rsend-no-conf-{}.conf", std::process::id()));
        let _ = fs::remove_file(&missing);
        let tool = Tool {
            config: Some(missing),
        };
        assert!(tool.drives().unwrap().is_empty());

        let empty = std::env::temp_dir().join(format!("rsend-zero-conf-{}.conf", std::process::id()));
        fs::write(&empty, b"").unwrap();
        let tool_empty = Tool {
            config: Some(empty.clone()),
        };
        assert!(tool_empty.drives().unwrap().is_empty());
        let _ = fs::remove_file(empty);
    }

    #[test]
    fn filters_recovery_and_auxiliary_volumes() {
        for ignored in [
            "Recovery",
            "recovery",
            "Preboot",
            "VM",
            "Update",
            "Macintosh HD",
            "Macintosh HD - Data",
            "com.apple.TimeMachine.localsnapshots",
            ".timemachine",
        ] {
            assert!(is_ignored_volume_name(ignored), "deveria ignorar {ignored}");
        }
        for allowed in ["RIVE_SSD", "Samsung T7", "Cartão A001", "Backup 2026"] {
            assert!(!is_ignored_volume_name(allowed), "não deveria ignorar {allowed}");
        }
        let vols = volumes_for(vec![
            PathBuf::from("/"),
            PathBuf::from("/Volumes/Recovery"),
            PathBuf::from("/Volumes/Preboot"),
            PathBuf::from("/Volumes/VM"),
        ]);
        assert_eq!(vols.len(), 1);
        assert_eq!(vols[0].path, "/");
        assert!(!vols[0].external);

        let rec = parse_diskutil_info(
            "   Volume Name:               Recovery\n   Mount Point:               /System/Volumes/Recovery\n   APFS Volume Role:          Recovery\n   Device Location:           Internal\n",
        );
        assert!(rec.ignore);
        assert_eq!(rec.external, Some(false));

        let ssd = parse_diskutil_info(
            "   Volume Name:               RIVE_SSD\n   Mount Point:               /Volumes/RIVE_SSD\n   Device Location:           External\n   Internal:                  No\n",
        );
        assert!(!ssd.ignore);
        assert_eq!(ssd.external, Some(true));
    }

    #[test]
    fn failure_classifies_all_reliability_scenarios() {
        assert!(failure("write failed: no space left on device").contains("disco de destino"));
        assert!(failure("googleapi: Error 403: storageQuotaExceeded").contains("Google Drive cheio"));
        assert!(failure("read /Volumes/SSD: device not configured").contains("SSD externo"));
        assert!(failure("read /Volumes/SSD: input/output error").contains("SSD externo"));
        assert!(failure("dial tcp: lookup www.googleapis.com: no such host").contains("internet"));
        assert!(failure("read tcp: connection reset by peer").contains("internet"));
        assert!(failure("googleapi: Error 403: userRateLimitExceeded").contains("limitou temporariamente"));
        assert!(failure("open file: permission denied").contains("Acesso negado"));
        assert!(failure("object not found").contains("indisponível"));
        assert!(failure("oauth2: invalid_grant").contains("autorização expirou"));
        assert!(failure("destination exists and --immutable is set").contains("Conflito"));
    }
}
#[cfg(feature = "benchmark-cli")]
mod bench_cli;

#[cfg(feature = "benchmark-cli")]
pub use bench_cli::benchmark_transfer;
