// Somente o rclone realiza o OAuth. O WebView recebe apenas nomes e mensagens fixas.
use super::*;

const CANCELED: &str = "Conexão cancelada. Você pode fechar a aba do Google.";
const FAILED: &str = "Não foi possível concluir a autorização. Confira o navegador e atualize a lista antes de tentar de novo.";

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
            return Err("Esse nome já existe no rclone. Escolha outro nome.".into());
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
        .stderr(Stdio::null())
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
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(FAILED.into()),
            Ok(None) => {}
            Err(_) => {
                stop_copy(child);
                return Err(FAILED.into());
            }
        }
        let abort = engine.lock().abort_login;
        if abort || start.elapsed() > Duration::from_secs(300) {
            let _ = child.kill();
            let _ = child.wait();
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
        return Err("Conexão não encontrada no rclone. Atualize a lista.".into());
    }
    if engine.lock().abort_login {
        return Err(CANCELED.into());
    }
    let mut child = tool
        .command("config")?
        .args(["reconnect", &format!("{name}:"), "--no-output"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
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
}
