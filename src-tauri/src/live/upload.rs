// Google Drive v3. Persist the capability URL only in a private local directory.
use super::*;
use reqwest::{
    Url,
    blocking::Client,
    header::{CONTENT_RANGE, LOCATION, RANGE},
};
use sha2::{Digest, Sha256};
use std::io::{Seek, SeekFrom};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
const ERR: &str =
    "Upload interrompido. Reprocesse o lote para consultar o ponto confirmado pelo Drive.";
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn session_url(s: &str) -> Result<Url> {
    let u = Url::parse(s).map_err(|_| ERR)?;
    if u.scheme() != "https"
        || u.host_str() != Some("www.googleapis.com")
        || u.port().is_some()
        || u.path() != "/upload/drive/v3/files"
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err(ERR.into());
    }
    Ok(u)
}
fn offset(headers: &reqwest::header::HeaderMap, total: u64) -> Result<u64> {
    let Some(h) = headers.get(RANGE) else {
        return Ok(0);
    };
    h.to_str()
        .ok()
        .and_then(|s| s.strip_prefix("bytes=0-"))
        .and_then(|s| s.parse::<u64>().ok())
        .and_then(|n| n.checked_add(1))
        .filter(|n| *n <= total)
        .ok_or_else(|| ERR.into())
}
impl Tool {
    pub(super) fn resume_upload(
        &self,
        r: &Request,
        path: &Path,
        dst: &str,
        modified: &str,
        e: &Engine,
    ) -> Result<bool> {
        #[cfg(test)]
        if self.config.is_none() {
            return Ok(false);
        }
        let name = &r.names[0];
        // Use ordinary rclone for conflicts, encoded filenames and special backend options.
        if !name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-()".contains(c))
            || self.list(dst, Some(e))?.iter().any(|i| i.name == *name)
        {
            return Ok(false);
        }
        let raw = self.query("config", &["show", "--", &r.drive], Some(e))?;
        let ini = std::str::from_utf8(&raw).map_err(|_| ERR)?;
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
            return Ok(false);
        }
        let token: Value = serde_json::from_str(val("token")).map_err(|_| ERR)?;
        let bearer = token["access_token"].as_str().ok_or(ERR)?;
        let parent = if let Some((last, parts)) = r.remote.split_last() {
            let dir = self.remote(&r.drive, parts)?;
            let list: Vec<Value> = serde_json::from_slice(&self.query(
                "lsjson",
                &["--dirs-only", "--drive-skip-shortcuts", "--", &dir],
                Some(e),
            )?)
            .map_err(|_| ERR)?;
            let mut matches = list.iter().filter(|v| v["Name"] == last.as_str());
            let Some(id) = matches.next().and_then(|v| v["ID"].as_str()) else {
                return Ok(false);
            };
            if matches.next().is_some() {
                return Err(BAD.into());
            }
            id.to_owned()
        } else {
            [val("root_folder_id"), val("team_drive"), "root"]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap()
                .to_owned()
        };
        let mut file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .map_err(|_| BAD)?;
        let size = file.metadata().map_err(|_| BAD)?.len();
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            e.check()?;
            let n = file.read(&mut buf).map_err(|_| BAD)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let digest = hex(&hash.finalize());
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(|_| ERR)?;
        let account: Value = client
            .get("https://www.googleapis.com/drive/v3/about?fields=user(permissionId)")
            .bearer_auth(bearer)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(|_| ERR)?;
        let account_id = account["user"]["permissionId"].as_str().ok_or(ERR)?;
        let key =
            serde_json::to_vec(&(dst, name, &digest, &parent, account_id)).map_err(|_| ERR)?;
        let dir = PathBuf::from(std::env::var_os("HOME").ok_or(ERR)?)
            .join("Library/Application Support/com.rive.transfer/upload-sessions");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .map_err(|_| ERR)?;
        let checkpoint = dir.join(hex(&Sha256::digest(key)));
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(checkpoint.with_extension("lock"))
            .map_err(|_| ERR)?;
        lock.try_lock().map_err(|_| BUSY)?;
        let mut pos = 0;
        let mut url = None;
        if checkpoint.exists() {
            let u = session_url(&fs::read_to_string(&checkpoint).map_err(|_| ERR)?)?;
            let res = client
                .put(u.clone())
                .header(CONTENT_RANGE, format!("bytes */{size}"))
                .body(Vec::new())
                .send()
                .map_err(|_| ERR)?;
            match res.status().as_u16() {
                308 => {
                    pos = offset(res.headers(), size)?;
                    url = Some(u)
                }
                404 | 410 => {}
                _ => return Err(ERR.into()),
            }
        }
        let u = if let Some(u) = url {
            u
        } else {
            e.check()?;
            let res = client
                .post("https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&supportsAllDrives=true&fields=id,size,sha256Checksum")
                .bearer_auth(bearer)
                .header("X-Upload-Content-Length", size)
                .json(&serde_json::json!({"name":name,"parents":[parent],"modifiedTime":modified}))
                .send()
                .and_then(|r| r.error_for_status())
                .map_err(|_| ERR)?;
            let u = session_url(
                res.headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or(ERR)?,
            )?;
            let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(|_| ERR)?;
            tmp.write_all(u.as_str().as_bytes())
                .and_then(|_| tmp.as_file().sync_all())
                .map_err(|_| ERR)?;
            tmp.persist(&checkpoint).map_err(|_| ERR)?;
            u
        };
        let start = Instant::now();
        let saved = pos;
        let chunk = usize::from(if r.tuning.is_none() {
            16
        } else {
            tuning::settings(r, 1).0.drive_chunk_size_mib
        }) * 1024
            * 1024;
        {
            let mut d = e.lock();
            d.job.resumed_bytes = saved;
            d.job.bytes = pos;
            d.job.total = size;
            d.job.group = 1;
            d.job.groups = 1;
            d.job.label = name.clone();
            d.job.detail = "Enviando blocos retomáveis".into();
        }
        while pos < size {
            e.check()?;
            file.seek(SeekFrom::Start(pos)).map_err(|_| BAD)?;
            let n = (size - pos).min(chunk as u64);
            let mut block = vec![0; n as usize];
            file.read_exact(&mut block).map_err(|_| BAD)?;
            let res = client
                .put(u.clone())
                .header(CONTENT_RANGE, format!("bytes {pos}-{}/{size}", pos + n - 1))
                .body(block)
                .send()
                .map_err(|_| ERR)?;
            let done = res.status().is_success();
            if done {
                let meta: Value = res.json().map_err(|_| ERR)?;
                if meta["sha256Checksum"] != digest {
                    return Err(
                        "O SHA-256 do Drive não corresponde à origem. Confira o destino.".into(),
                    );
                }
                pos = size;
            } else if res.status().as_u16() == 308 {
                let next = offset(res.headers(), size)?;
                if next <= pos || next > pos + n {
                    return Err(ERR.into());
                }
                pos = next;
            } else {
                return Err(ERR.into());
            }
            let mut d = e.lock();
            d.job.bytes = pos;
            d.job.speed = (pos - saved) as f64 / start.elapsed().as_secs_f64().max(0.01);
            d.job.peak_speed = d.job.peak_speed.max(d.job.speed);
            if done {
                d.job.files = 1;
                let _ = fs::remove_file(checkpoint);
                return Ok(true);
            }
        }
        Err(ERR.into())
    }
}

#[cfg(test)]
#[test]
#[ignore = "usa exclusivamente os arquivos sintéticos do benchmark autorizado"]
fn real_upload_resume() {
    let root = PathBuf::from(std::env::var("RSEND_BENCH_ROOT").unwrap()).join("Envio");
    let dst = std::env::var("RSEND_UPLOAD_TEST_DIR").unwrap();
    assert!(dst.starts_with("RSend-Upload-Test-") && valid(&dst));
    let engine = Engine::default();
    engine.lock().root = Some(root.clone());
    let tool = Tool {
        config: Some(PathBuf::from(std::env::var("RSEND_BENCH_CONFIG").unwrap())),
    };
    let large = std::env::var_os("RSEND_BENCH_500").is_some();
    let size = if large { 500000000 } else { 100000000 };
    let r = Request {
        root,
        local: vec![],
        drive: "RSend Testes 2".into(),
        upload: true,
        remote: vec![dst],
        names: vec![if large { "500MB.bin" } else { "100MB.bin" }.into()],
        parallel: 8,
        mbps: 0,
        tuning: None,
    };
    for cancel in [true, false] {
        engine.start(r.clone(), tool.clone()).unwrap();
        while engine.active() {
            if cancel && engine.lock().job.bytes > 0 {
                engine.lock().cancel = true
            }
            thread::sleep(Duration::from_millis(20));
        }
        let j = engine.lock().job.clone();
        println!(
            "status={} bytes={} retomados={} tempo={:.2} detalhe={}",
            j.status, j.bytes, j.resumed_bytes, j.elapsed_seconds, j.detail
        );
        if cancel {
            assert_eq!(j.status, "canceled")
        } else {
            assert_eq!(j.status, "done");
            assert!(j.resumed_bytes > 0 && j.resumed_bytes < size);
        }
    }
}

#[cfg(test)]
#[test]
fn validates_drive_session_and_acknowledged_bytes() {
    assert!(
        session_url("https://www.googleapis.com/upload/drive/v3/files?upload_id=example").is_ok()
    );
    assert!(session_url("https://example.com/upload/drive/v3/files").is_err());
    let mut headers = reqwest::header::HeaderMap::new();
    assert_eq!(offset(&headers, 100).unwrap(), 0);
    headers.insert(RANGE, "bytes=0-49".parse().unwrap());
    assert_eq!(offset(&headers, 100).unwrap(), 50);
    for invalid in ["bytes=1-49", "bytes=0-100", "bytes=0-18446744073709551615"] {
        headers.insert(RANGE, invalid.parse().unwrap());
        assert!(offset(&headers, 100).is_err());
    }
}
