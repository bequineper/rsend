// Somente o rclone realiza o OAuth. O WebView recebe apenas nomes e mensagens fixas.
use super::*;

const CANCELED: &str = "Conexão cancelada. Você pode fechar a aba do Google.";
const FAILED: &str = "Não foi possível concluir a autorização. Confira o navegador e atualize a lista antes de tentar de novo.";
const OFFLINE: &str = "Sem conexão com a internet. Verifique sua rede e tente novamente.";
const PORT_BUSY: &str = "Outra janela de autorização do Google já está aberta neste computador. Feche a tentativa anterior e tente novamente.";
const DENIED: &str = "Autorização não concluída no Google. Tente novamente e aceite as permissões solicitadas.";

/// Classifica erros do fluxo OAuth em mensagens fixas, sem nunca expor tokens ou logs brutos.
fn classify_login_error(raw: &str) -> &'static str {
    let m = raw.to_ascii_lowercase();
    if m.contains("address already in use") || m.contains("bind:") {
        PORT_BUSY
    } else if m.contains("no such host")
        || m.contains("network is unreachable")
        || m.contains("i/o timeout")
        || m.contains("tls handshake")
        || m.contains("temporary failure in name resolution")
        || (m.contains("dial tcp") && !m.contains("127.0.0.1"))
    {
        OFFLINE
    } else if m.contains("access_denied")
        || m.contains("state did not match")
        || m.contains("failed to get token")
        || m.contains("authorization failed")
    {
        DENIED
    } else {
        FAILED
    }
}

fn validate_name(name: &str) -> Result<()> {
    if !(2..=48).contains(&name.chars().count())
        || !name.starts_with(char::is_alphanumeric)
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
        || name.trim() != name
    {
        return Err("Use de 2 a 48 caracteres. Comece com letra ou número e use apenas letras, números, espaços, hífen ou sublinhado.".into());
    }
    Ok(())
}

fn preflight(tool: &Tool, name: &str) -> Result<()> {
    validate_name(name)?;
    // config create substitui se o nome existir, inclusive em outros provedores.
    let existing: Vec<Value> =
        serde_json::from_slice(&tool.query("listremotes", &["--json"], None)?)
            .map_err(|_| FAILED)?;
    for remote in existing {
        if remote["name"].as_str().ok_or(FAILED)?.to_lowercase() == name.to_lowercase() {
            return Err("Esse nome já existe. Escolha outro nome.".into());
        }
    }
    Ok(())
}

fn authorize(engine: &Engine, name: &str) -> Result<()> {
    let tool = Tool::default();
    preflight(&tool, name)?;
    if engine.lock().abort_login {
        return Err(CANCELED.into());
    }
    let mut child = tool
        .command("config")?
        .args([
            "create",
            name,
            "drive",
            "scope",
            "drive",
            "config_is_local",
            "true",
            "--no-output",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| MISSING)?;
    await_login(&mut child, engine)?;
    if !tool.drives()?.iter().any(|item| item == name) {
        return Err(FAILED.into());
    }
    Ok(())
}

/// Aguarda o navegador concluir o login, respeitando cancelamento e limite de 5 minutos.
fn await_login(child: &mut std::process::Child, engine: &Engine) -> Result<()> {
    let err_reader = child.stderr.take().map(|mut err| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.by_ref().take(65536).read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                if let Some(handle) = err_reader {
                    let _ = handle.join();
                }
                return Ok(());
            }
            Ok(Some(_)) => {
                let raw = err_reader
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                return Err(classify_login_error(&raw).into());
            }
            Ok(None) => {}
            Err(_) => {
                stop_copy(child);
                if let Some(handle) = err_reader {
                    let _ = handle.join();
                }
                return Err(FAILED.into());
            }
        }
        let abort = engine.lock().abort_login;
        if abort || start.elapsed() > Duration::from_secs(300) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(handle) = err_reader {
                let _ = handle.join();
            }
            return Err(if abort {
                CANCELED
            } else {
                "Tempo esgotado. Feche a aba do Google e tente novamente."
            }
            .into());
        }
        thread::sleep(Duration::from_millis(200));
    }
}

/// Renova a autorização de uma conexão existente sem recriar a configuração do rclone.
fn reconnect(engine: &Engine, name: &str) -> Result<()> {
    let tool = Tool::default();
    if !tool.drives()?.iter().any(|item| item == name) {
        return Err("Conta não encontrada. Atualize a lista e tente novamente.".into());
    }
    if engine.lock().abort_login {
        return Err(CANCELED.into());
    }
    let mut child = tool
        .command("config")?
        .args(["reconnect", &format!("{name}:"), "--auto-confirm"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| MISSING)?;
    await_login(&mut child, engine)
}

#[tauri::command]
pub async fn reconnect_drive(engine: State<'_, Engine>, name: String) -> Result<()> {
    validate_name(&name)?;
    let worker = engine.inner().clone();
    {
        let mut data = worker.lock();
        if data.connecting || data.job.active {
            return Err("Aguarde a operação atual terminar.".into());
        }
        data.connecting = true;
        data.abort_login = false;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let result = std::panic::catch_unwind(|| reconnect(&worker, &name));
        worker.lock().connecting = false;
        result.unwrap_or_else(|_| Err(FAILED.into()))
    })
    .await
    .map_err(|_| FAILED.to_owned())?
}

#[tauri::command]
pub async fn connect_drive(engine: State<'_, Engine>, name: String) -> Result<()> {
    validate_name(&name)?;
    let worker = engine.inner().clone();
    {
        let mut data = worker.lock();
        if data.connecting || data.job.active {
            return Err("Aguarde a operação atual terminar.".into());
        }
        data.connecting = true;
        data.abort_login = false;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let result = std::panic::catch_unwind(|| authorize(&worker, &name));
        worker.lock().connecting = false;
        result.unwrap_or_else(|_| Err(FAILED.into()))
    })
    .await
    .map_err(|_| FAILED.to_owned())?
}

#[tauri::command]
pub fn cancel_login(engine: State<'_, Engine>) {
    let mut data = engine.lock();
    if data.connecting {
        data.abort_login = true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_names() {
        for name in [
            "",
            "x",
            "--config",
            "Drive:",
            "a/b",
            "a\nb",
            "Uma conta ",
            &"a".repeat(49),
        ] {
            assert!(validate_name(name).is_err());
        }
        assert!(validate_name("RIVE Estúdio_2-2026").is_ok());
    }
    #[test]
    fn preserve_non_drive_remotes() {
        let path = std::env::temp_dir().join(format!("rsend-login-{}.conf", std::process::id()));
        let data = "[Arquivo]\ntype = local\n";
        let mut file = fs::File::create_new(&path).unwrap();
        file.write_all(data.as_bytes()).unwrap();
        let tool = Tool {
            config: Some(path.clone()),
        };
        assert!(
            preflight(&tool, "arquivo")
                .unwrap_err()
                .contains("já existe")
        );
        assert!(preflight(&tool, "Produção").is_ok());
        assert_eq!(fs::read_to_string(&path).unwrap(), data);
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn login_blocks_transfer() {
        let engine = Engine::default();
        engine.lock().connecting = true;
        assert!(engine.active());
        assert!(
            engine
                .launch(None, "a".into(), "b".into(), 1, |_| Ok(()))
                .is_err()
        );
    }
    #[test]
    fn classifies_login_errors_without_leaking_tokens() {
        let sensitive = r#"2026/12/31 ERROR: dial tcp: lookup oauth2.googleapis.com: no such host token={"access_token":"ya29.SECRET"}"#;
        let msg = classify_login_error(sensitive);
        assert_eq!(msg, OFFLINE);
        assert!(!msg.contains("ya29.SECRET"));
        assert_eq!(
            classify_login_error("listen tcp 127.0.0.1:53682: bind: address already in use"),
            PORT_BUSY
        );
        assert_eq!(
            classify_login_error("oauth2: access_denied by user"),
            DENIED
        );
        assert_eq!(classify_login_error("erro qualquer sem pista"), FAILED);
    }
    #[test]
    fn preflight_works_with_missing_or_empty_config() {
        let missing = std::env::temp_dir().join(format!("rsend-missing-{}.conf", std::process::id()));
        let _ = fs::remove_file(&missing);
        let tool = Tool {
            config: Some(missing.clone()),
        };
        assert!(preflight(&tool, "Minha Conta").is_ok());
        let empty = std::env::temp_dir().join(format!("rsend-empty-{}.conf", std::process::id()));
        fs::write(&empty, b"").unwrap();
        let tool_empty = Tool {
            config: Some(empty.clone()),
        };
        assert!(preflight(&tool_empty, "Minha Conta").is_ok());
        let _ = fs::remove_file(empty);
    }
}
