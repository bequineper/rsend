use super::*;
use std::path::PathBuf;
use std::time::Duration;

/// Isolated benchmark entry point; never accepts arbitrary files or remotes.
pub fn benchmark_transfer(
    root: PathBuf,
    sandbox: &str,
    variant: &str,
    upload: bool,
) -> Result<String> {
    let suffix = sandbox
        .strip_prefix("rsend-bench-")
        .ok_or("invalid sandbox")?;
    if suffix.len() != 32
        || !suffix
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("invalid sandbox".into());
    }
    let (engine_name, adaptive) = match variant {
        "pure" => ("rclone_pure", false),
        "optimized" => ("rclone_optimized", false),
        "native" => ("native_rust", false),
        "adaptive" => ("native_rust", true),
        _ => return Err("invalid variant".into()),
    };
    let home = std::env::var_os("HOME").ok_or("missing HOME")?;
    let run = PathBuf::from(home)
        .join("Documents/Skydive/rsend-benchmark")
        .join(sandbox);
    let expected = if upload {
        run.join("input")
    } else {
        run.join("out").join(variant)
    };
    for p in [
        run.clone(),
        if upload {
            run.join("input")
        } else {
            run.join("out")
        },
        expected.clone(),
    ] {
        if std::fs::symlink_metadata(p)
            .map_err(|_| "invalid local sandbox")?
            .file_type()
            .is_symlink()
        {
            return Err("symlink sandbox".into());
        }
    }
    let root = root.canonicalize().map_err(|_| "invalid root")?;
    if root
        != expected
            .canonicalize()
            .map_err(|_| "invalid expected root")?
    {
        return Err("root outside sandbox".into());
    }
    let file = root.join("synthetic.bin");
    if upload {
        let meta = std::fs::symlink_metadata(&file).map_err(|_| "missing synthetic file")?;
        if !meta.file_type().is_file() || meta.len() != 500_000_000 {
            return Err("invalid synthetic file".into());
        }
    } else if std::fs::symlink_metadata(&file).is_ok() {
        return Err("destination exists".into());
    }
    let tuning: tuning::Tuning = serde_json::from_value(serde_json::json!({
        "streams": 4, "checkers": 8, "buffer": 16, "uploadChunk": 8,
        "downloadChunk": 8, "cutoff": 32, "memory": 256, "retries": 3,
        "fastList": false, "resume": false, "engine": engine_name, "adaptive": adaptive
    }))
    .map_err(|_| "invalid tuning")?;
    let request = Request {
        root: root.clone(),
        local: vec![],
        drive: "RSend Testes".into(),
        remote: vec![sandbox.into(), variant.into()],
        upload,
        names: vec!["synthetic.bin".into()],
        parallel: 1,
        mbps: 0,
        tuning: Some(tuning),
    };
    let engine = Engine::default();
    engine.lock().root = Some(root);
    engine.start(request, Tool::default())?;
    loop {
        let job = engine.lock().job.clone();
        if !job.active {
            if job.status != "done" {
                return Err("transfer failed".into());
            }
            return Ok(serde_json::json!({
                "status": job.status, "engine": job.engine, "protocol": job.protocol,
                "elapsedSeconds": job.elapsed_seconds, "completedBytes": job.completed_bytes.saturating_add(job.bytes),
                "retries": job.retries, "verifyMs": job.verify_ms
            })
            .to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
