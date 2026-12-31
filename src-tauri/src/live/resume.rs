// Download avulso no macOS. O parcial fica no volume de destino para permitir
// publicação atômica sem sobrescrever um arquivo criado durante a transferência.
use super::*;
use std::ffi::CString;
use std::os::unix::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
};

const IO: &str = "Não foi possível gravar o parcial. Confira o espaço e as permissões do destino.";
const INVALID: &str = "O arquivo não passou na verificação. Confira o parcial .rsend-*.part no destino e a origem antes de repetir.";

fn publish(part: &Path, target: &Path) -> Result<()> {
    let from = CString::new(part.as_os_str().as_bytes()).map_err(|_| BAD)?;
    let to = CString::new(target.as_os_str().as_bytes()).map_err(|_| BAD)?;
    // SAFETY: ambas as strings permanecem válidas até o retorno da chamada.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(
            "Não foi possível finalizar sem sobrescrever o destino. O parcial foi mantido.".into(),
        );
    }
    Ok(())
}

// Um indexador ou serviço de backup pode vincular o parcial durante a cópia.
// Nunca anexar dados a um inode compartilhado. Guardar o prefixo em outro
// arquivo do mesmo volume, mantendo o bloqueio durante a troca.
fn private_prefix(mut file: fs::File, part: &Path, engine: &Engine) -> Result<fs::File> {
    let old = file.metadata().map_err(|_| IO)?;
    if old.nlink() == 1 {
        return Ok(file);
    }
    let mut temp = tempfile::Builder::new()
        .prefix(".rsend-")
        .rand_bytes(32)
        .suffix(".part")
        .tempfile_in(part.parent().ok_or(BAD)?)
        .map_err(|_| IO)?;
    temp.as_file().try_lock().map_err(|_| IO)?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut remaining = old.len();
    while remaining > 0 {
        engine.check()?;
        let len = remaining.min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..len]).map_err(|_| IO)?;
        temp.write_all(&buf[..len]).map_err(|_| IO)?;
        remaining -= len as u64;
    }
    temp.as_file().sync_all().map_err(|_| IO)?;
    let current = fs::symlink_metadata(part).map_err(|_| IO)?;
    if current.dev() != old.dev() || current.ino() != old.ino() || current.len() != old.len() {
        return Err(INVALID.into());
    }
    engine.check()?;
    temp.persist(part).map_err(|_| IO.into())
}

impl Tool {
    pub(super) fn resume_download(
        &self,
        source: &str,
        target: &Path,
        size: u64,
        mbps: u32,
        buffer: u16,
        engine: &Engine,
    ) -> Result<bool> {
        if target.try_exists().map_err(|_| BAD)? {
            return Ok(false);
        }
        let raw = self.query(
            "lsjson",
            &[
                "--stat",
                "--hash-type",
                "md5",
                "--drive-skip-shortcuts",
                "--drive-skip-gdocs",
                "--",
                source,
            ],
            Some(engine),
        )?;
        let info: Value = serde_json::from_slice(&raw).map_err(|_| BAD)?;
        if info["Size"].as_u64() != Some(size) {
            return Err("A origem mudou. Atualize a seleção.".into());
        }
        let Some(hash) = info["Hashes"]["md5"]
            .as_str()
            .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            return Ok(false);
        };
        let part = target.with_file_name(format!(".rsend-{hash}.part"));
        if part == target {
            return Ok(false);
        }
        let file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&part)
            .map_err(|_| IO)?;
        file.try_lock()
            .map_err(|_| "Este parcial já está em uso ou o volume não permite bloqueio.")?;
        let meta = file.metadata().map_err(|_| IO)?;
        if !meta.is_file() || meta.len() > size {
            return Err(INVALID.into());
        }
        let file = private_prefix(file, &part, engine)?;
        let meta = file.metadata().map_err(|_| IO)?;
        let offset = meta.len();
        engine.lock().job.resumed_bytes = offset;
        engine.check()?;
        if offset < size {
            space::require(target.parent().ok_or(BAD)?, size - offset)?;
            let mut cmd = self.command("cat")?;
            cmd.args([
                "--drive-skip-shortcuts",
                "--drive-skip-gdocs",
                "--retries=1",
                "--low-level-retries=1",
                "--offset",
                &offset.to_string(),
                "--count",
                &(size - offset).to_string(),
            ]);
            cmd.arg(format!("--buffer-size={buffer}M"));
            if mbps > 0 {
                cmd.arg(format!("--bwlimit={}B", u64::from(mbps) * 125000));
            }
            let mut child = cmd
                .args(["--", source])
                .stdout(file.try_clone().map_err(|_| IO)?)
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| MISSING)?;
            let start = Instant::now();
            loop {
                if let Err(e) = engine.check() {
                    stop_copy(&mut child);
                    return Err(e);
                }
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => break,
                    Ok(Some(_)) => {
                        return Err(
                            "Download interrompido. Reprocesse o lote para aproveitar o parcial."
                                .into(),
                        );
                    }
                    Err(_) => {
                        stop_copy(&mut child);
                        return Err(IO.into());
                    }
                    Ok(None) => {}
                }
                let bytes = file.metadata().map(|m| m.len()).unwrap_or(offset);
                {
                    let mut data = engine.lock();
                    let j = &mut data.job;
                    j.total = size;
                    j.bytes = bytes;
                    j.speed = bytes.saturating_sub(offset) as f64
                        / start.elapsed().as_secs_f64().max(0.01);
                    j.peak_speed = j.peak_speed.max(j.speed);
                    j.eta = (j.speed > 0.).then(|| size.saturating_sub(bytes) as f64 / j.speed);
                    j.detail = if offset > 0 {
                        "Retomando download"
                    } else {
                        "Baixando arquivo"
                    }
                    .into();
                }
                thread::sleep(Duration::from_millis(200));
            }
        }
        file.sync_all().map_err(|_| IO)?;
        {
            let mut data = engine.lock();
            let j = &mut data.job;
            j.detail = "Verificando integridade do download".into();
            j.speed = 0.;
            j.eta = None;
        }
        let mut verify = Command::new("/sbin/md5")
            .arg("-q")
            .arg(&part)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| IO)?;
        while verify.try_wait().map_err(|_| IO)?.is_none() {
            if let Err(e) = engine.check() {
                stop_copy(&mut verify);
                return Err(e);
            }
            thread::sleep(Duration::from_millis(100));
        }
        let result = verify.wait_with_output().map_err(|_| IO)?;
        let end = fs::symlink_metadata(&part).map_err(|_| IO)?;
        if !result.status.success()
            || !String::from_utf8_lossy(&result.stdout)
                .trim()
                .eq_ignore_ascii_case(hash)
            || end.len() != size
            || end.ino() != meta.ino()
            || end.dev() != meta.dev()
        {
            return Err(INVALID.into());
        }
        engine.check()?;
        // A publicação não escreve no inode. O nome e o conteúdo já foram validados.
        publish(&part, target)?;
        let mut data = engine.lock();
        data.job.files = 1;
        data.job.total = size;
        data.job.bytes = size;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_prefix_does_not_mutate_other_link() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("prefix");
        let other = dir.path().join("other");
        fs::write(&part, b"abc").unwrap();
        fs::hard_link(&part, &other).unwrap();
        let file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .open(&part)
            .unwrap();
        file.try_lock().unwrap();
        let mut private = private_prefix(file, &part, &Engine::default()).unwrap();
        private.write_all(b"def").unwrap();
        assert_eq!(fs::read(&part).unwrap(), b"abcdef");
        assert_eq!(fs::read(&other).unwrap(), b"abc");
    }
    #[test]
    fn never_replace_destination() {
        let root = std::env::temp_dir().join(format!("rsend-publish-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let part = root.join("tmp");
        let dst = root.join("dst");
        fs::write(&part, b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        assert!(publish(&part, &dst).is_err());
        assert_eq!(fs::read(&dst).unwrap(), b"old");
        assert!(part.exists());
        fs::remove_dir_all(root).unwrap();
    }
}

// Executado somente sob solicitação, com conexão e pasta de benchmark explícitas.
// Não cria, edita ou remove objetos no Drive. O destino local deve ser novo.
#[cfg(test)]
#[test]
#[ignore = "requer pasta remota com os dois arquivos sintéticos do benchmark"]
fn benchmark_resume() {
    let root = PathBuf::from(std::env::var("RSEND_BENCH_ROOT").unwrap())
        .canonicalize()
        .unwrap();
    let folder = root.file_name().unwrap().to_str().unwrap().to_owned();
    assert!(folder.starts_with("RSend-Bench-") && valid(&folder));
    let drive = std::env::var("RSEND_BENCH_DRIVE").unwrap();
    let tool = Tool {
        config: Some(PathBuf::from(std::env::var("RSEND_BENCH_CONFIG").unwrap())),
    };
    let dst = root.join("Retomada");
    fs::create_dir(&dst).unwrap();
    let engine = Engine::default();
    engine.lock().root = Some(dst.clone());
    for n in [100u64, 500] {
        let name = format!("{n}MB.bin");
        let mut req = Request {
            root: dst.clone(),
            local: vec![],
            remote: vec![folder.clone()],
            names: vec![name.clone()],
            drive: drive.clone(),
            upload: false,
            parallel: 8,
            mbps: 32,
            tuning: None,
        };
        let until = Instant::now() + Duration::from_secs(900);
        engine.start(req.clone(), tool.clone()).unwrap();
        while engine.active() {
            if engine.lock().job.bytes > 8_000_000 || Instant::now() > until {
                engine.lock().cancel = true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let stopped = engine.lock().job.clone();
        assert_eq!(stopped.status, "canceled", "{}", stopped.detail);
        assert!(!dst.join(&name).exists());
        let partial = fs::read_dir(&dst)
            .unwrap()
            .flatten()
            .find(|e| is_partial(&e.file_name().to_string_lossy()))
            .unwrap();
        let saved = partial.metadata().unwrap().len();
        assert!(saved > 0 && saved < n * 1_000_000);
        req.mbps = 0;
        let start = Instant::now();
        engine.start(req, tool.clone()).unwrap();
        let mut resumed = false;
        while engine.active() {
            let j = engine.lock().job.clone();
            if j.detail == "Retomando download" && j.bytes >= saved {
                resumed = true
            }
            if Instant::now() > until {
                engine.lock().cancel = true
            }
            thread::sleep(Duration::from_millis(50));
        }
        let j = engine.lock().job.clone();
        assert_eq!(j.status, "done", "{}", j.detail);
        assert!(resumed && !partial.path().exists());
        assert_eq!(j.resumed_bytes, saved);
        assert_eq!(dst.join(&name).metadata().unwrap().len(), n * 1_000_000);
        println!(
            "{name} cancelado e retomado em {saved} bytes. Restante e verificação em {:.2}s",
            start.elapsed().as_secs_f64()
        );
    }
}
