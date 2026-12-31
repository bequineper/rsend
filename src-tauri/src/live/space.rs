//! Conferência local antes da primeira escrita. Nunca inclui dados de uma pasta
//! já copiada no total de bytes novos, nem segue links do destino.
use super::*;
use std::collections::HashMap;

const UNKNOWN_SIZE: &str =
    "Tamanho indisponível no Drive. Atualize a pasta ou selecione os arquivos separadamente.";
const UNKNOWN: &str =
    "Não foi possível conferir o espaço do destino. Verifique o disco ou SSD e tente novamente.";

fn check_capacity(required: u64, available: u64) -> Result<()> {
    if required <= available {
        return Ok(());
    }
    let mib = 1024 * 1024;
    Err(format!(
        "Espaço insuficiente no destino. São necessários {} MiB e há {} MiB livres. Libere espaço ou escolha outra pasta.",
        required.div_ceil(mib),
        available / mib
    ))
}

pub(super) fn require(path: &Path, required: u64) -> Result<()> {
    if required == 0 {
        return Ok(());
    }
    let out = Command::new("/bin/df")
        .arg("-kP")
        .arg(path)
        .env("LC_ALL", "C")
        .output()
        .map_err(|_| UNKNOWN)?;
    if !out.status.success() {
        return Err(UNKNOWN.into());
    }
    let rows = parse_df(&String::from_utf8_lossy(&out.stdout));
    check_capacity(required, rows.last().ok_or(UNKNOWN)?.2)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RemoteFile {
    path: String,
    size: i64,
}

fn folder_bytes(tool: &Tool, engine: &Engine, source: &str, target: &Path) -> Result<u64> {
    let flags = ["--drive-skip-shortcuts", "--drive-skip-gdocs", "--", source];
    if !target.try_exists().map_err(|_| BAD)? {
        let args = [&["--json"][..], &flags].concat();
        let raw = tool.query("size", &args, Some(engine))?;
        let stats: Value = serde_json::from_slice(&raw).map_err(|_| UNKNOWN)?;
        if stats["sizeless"].as_u64().unwrap_or_default() > 0 {
            return Err(UNKNOWN_SIZE.into());
        }
        return stats["bytes"].as_u64().ok_or_else(|| UNKNOWN_SIZE.into());
    }
    if !target.is_dir() {
        return Err("Já existe um arquivo com o nome da pasta de destino.".into());
    }
    let args = [
        &["-R", "--files-only", "--no-modtime", "--no-mimetype"][..],
        &flags,
    ]
    .concat();
    let raw = tool.query("lsjson", &args, Some(engine))?;
    let files: Vec<RemoteFile> = serde_json::from_slice(&raw).map_err(|_| UNKNOWN)?;
    let mut sum = 0u64;
    for file in files {
        engine.check()?;
        if !file.path.split('/').all(valid) {
            return Err(BAD.into());
        }
        if !target.join(file.path).try_exists().map_err(|_| BAD)? {
            sum = sum.saturating_add(u64::try_from(file.size).map_err(|_| UNKNOWN_SIZE)?);
        }
    }
    Ok(sum)
}

pub(super) fn preflight(
    tool: &Tool,
    engine: &Engine,
    r: &Request,
    src: &str,
    here: &Path,
    items: &[Entry],
) -> Result<()> {
    let by_name: HashMap<_, _> = items
        .iter()
        .map(|item| (item.name.as_str(), item))
        .collect();
    let mut total = 0u64;
    engine.lock().job.detail = "Conferindo espaço no destino…".into();
    for name in &r.names {
        let item = by_name
            .get(name.as_str())
            .ok_or("A seleção mudou. Atualize os painéis antes de copiar.")?;
        let target = here.join(name);
        safe_target(&target, engine)?;
        // Arquivos grandes individuais podem ter uma retomada válida.
        // O motor confirma o prefixo antes de calcular o que falta.
        if r.names.len() == 1 && !item.is_dir && item.size >= 16 * 1024 * 1024 && !is_partial(name)
        {
            continue;
        }
        let bytes = if item.is_dir {
            folder_bytes(tool, engine, &child_path(src, name), &target)?
        } else if target.try_exists().map_err(|_| BAD)? {
            // O motor preserva arquivos existentes e informa conflitos.
            0
        } else {
            u64::try_from(item.size).map_err(|_| UNKNOWN_SIZE)?
        };
        total = total.saturating_add(bytes);
    }
    engine.check()?;
    require(here, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_exact_limit_and_rounds_without_overflow() {
        assert!(check_capacity(0, 0).is_ok());
        assert!(check_capacity(1024, 1024).is_ok());
        assert!(
            check_capacity(1025, 1024)
                .unwrap_err()
                .contains("Espaço insuficiente")
        );
        assert!(check_capacity(u64::MAX, 0).is_err());
    }

    #[test]
    fn reads_destination_volume_and_rejects_missing_disk() {
        let tmp = tempfile::tempdir().unwrap();
        require(tmp.path(), 1).unwrap();
        assert!(
            require(tmp.path(), u64::MAX)
                .unwrap_err()
                .contains("insuficiente")
        );
        assert!(require(&tmp.path().join("ausente"), 1).is_err());
    }

    #[test]
    fn only_counts_missing_files_in_existing_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("origem");
        let dst = tmp.path().join("destino");
        fs::create_dir_all(src.join("Câmera 01")).unwrap();
        fs::write(src.join("Câmera 01/clip.mov"), b"1234567").unwrap();
        fs::write(src.join("som.wav"), b"abcd").unwrap();
        let tool = Tool::default();
        let engine = Engine::default();
        let estimate = || folder_bytes(&tool, &engine, src.to_str().unwrap(), &dst).unwrap();
        assert_eq!(estimate(), 11);
        fs::create_dir(&dst).unwrap();
        fs::write(dst.join("som.wav"), b"abcd").unwrap();
        fs::write(dst.join("extra"), b"nao descontar").unwrap();
        assert_eq!(estimate(), 7);
    }
}
