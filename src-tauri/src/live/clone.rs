// A clonagem tem um contrato separado: nunca recebe caminhos do Mac.
use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloneRequest {
    source_drive: String,
    source_parts: Vec<String>,
    destination_drive: String,
    destination_parts: Vec<String>,
    names: Vec<String>,
    parallel: u8,
}

impl CloneRequest {
    fn validate(&self) -> Result<()> {
        for drive in [&self.source_drive, &self.destination_drive] {
            if !valid(drive) || drive.contains([':', ',']) || drive.starts_with('-') {
                return Err(BAD.into());
            }
        }
        if self
            .source_drive
            .eq_ignore_ascii_case(&self.destination_drive)
        {
            return Err("Escolha duas conexões Google Drive diferentes.".into());
        }
        validate(&self.source_parts)?;
        validate(&self.destination_parts)?;
        validate(&self.names)?;
        if !(1..=5000).contains(&self.names.len())
            || !(1..=16).contains(&self.parallel)
            || self.names.iter().collect::<HashSet<_>>().len() != self.names.len()
        {
            return Err("Seleção ou limites inválidos.".into());
        }
        Ok(())
    }
}

#[tauri::command]
pub fn start_clone(engine: State<'_, Engine>, request: CloneRequest) -> Result<Job> {
    request.validate()?;
    let src = format!(
        "{}:{}",
        request.source_drive,
        request.source_parts.join("/")
    );
    let dst = format!(
        "{}:{}",
        request.destination_drive,
        request.destination_parts.join("/")
    );
    engine.launch(None, src, dst, request.names.len(), move |engine| {
        Tool::default().clone_drive(request, engine)
    })
}

fn check_capability(version: &str, features: &Value) -> Result<()> {
    // Versões revisadas (v1.75.2 e v1.76.0): para objetos Drive comuns com Copy e
    // AcrossConfigs, o backend chama Files.Copy. Outras versões precisam de revisão.
    let parsed = resource::RcloneVersion::parse(version);
    if !parsed.is_some_and(resource::RcloneVersion::is_reviewed_for_clone)
        || features["Features"]["Copy"] != true
    {
        return Err(
            "Clonagem indisponível. Use rclone v1.75.2 ou v1.76.0 com suporte à cópia no servidor."
                .into(),
        );
    }
    Ok(())
}

#[derive(Default)]
struct Plan {
    files: Vec<String>,
    empty: Vec<String>,
}

impl Plan {
    fn add_tree(&mut self, name: &str, entries: &[Value]) -> Result<()> {
        let mut seen = HashSet::new();
        let mut parents = HashSet::new();
        let mut dirs = vec![String::new()];
        for entry in entries {
            let path = entry["Path"].as_str().ok_or(BAD)?;
            if !path.split('/').all(valid) || !seen.insert(path) {
                return Err("Nome inválido ou duplicado na árvore de origem.".into());
            }
            parents.insert(path.rsplit_once('/').map_or("", |p| p.0));
            if entry["IsDir"].as_bool().ok_or(BAD)? {
                dirs.push(path.to_owned())
            } else {
                self.files.push(format!("{name}/{path}"));
            }
        }
        for dir in dirs {
            if !parents.contains(dir.as_str()) {
                self.empty.push(if dir.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name}/{dir}")
                });
            }
        }
        Ok(())
    }
}

fn clone_args(parallel: u8) -> Vec<String> {
    let mut args: Vec<_> = [
        "--server-side-across-configs",
        "--immutable",
        "--checksum",
        "--drive-skip-gdocs",
        "--drive-skip-shortcuts",
        "--no-update-modtime",
        "--no-update-dir-modtime",
        "--files-from-raw",
        "-",
        "--no-traverse",
        "--retries=1",
        "--stats=1s",
        "--use-json-log",
        "--stats-log-level=NOTICE",
        "--log-level=NOTICE",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.push(format!("--transfers={parallel}"));
    args
}

impl Tool {
    pub(super) fn clone_drive(&self, r: CloneRequest, engine: &Engine) -> Result<()> {
        engine.check()?;
        let src = self.remote(&r.source_drive, &r.source_parts)?;
        let dst = self.remote(&r.destination_drive, &r.destination_parts)?;
        let version = self.query("version", &[], Some(engine))?;
        let features = self.query("backend", &["features", "--", &dst], Some(engine))?;
        check_capability(
            &String::from_utf8_lossy(&version),
            &serde_json::from_slice(&features).map_err(|_| BAD)?,
        )?;
        let source = self.list(&src, Some(engine))?;
        let destination = self.query("lsjson", &["--no-mimetype", "--", &dst], Some(engine))?;
        let existing: Vec<Value> = serde_json::from_slice(&destination).map_err(|_| BAD)?;
        let mut plan = Plan::default();
        // Fixar a seleção antes da primeira escrita evita recursão entre
        // conexões que expõem partes da mesma árvore compartilhada.
        for name in &r.names {
            engine.check()?;
            if existing.iter().any(|v| v["Name"] == name.as_str()) {
                return Err(
                    "Conflito de nome no destino. Escolha outra pasta ou remova o item da seleção."
                        .into(),
                );
            }
            let item = source
                .iter()
                .find(|v| v.name == *name)
                .ok_or("A seleção mudou. Atualize a origem.")?;
            if item.is_dir {
                let raw = self.query(
                    "lsjson",
                    &[
                        "-R",
                        "--no-mimetype",
                        "--drive-skip-shortcuts",
                        "--drive-skip-gdocs",
                        "--",
                        &child_path(&src, name),
                    ],
                    Some(engine),
                )?;
                let tree: Vec<Value> = serde_json::from_slice(&raw).map_err(|_| BAD)?;
                plan.add_tree(name, &tree)?;
            } else {
                plan.files.push(name.clone())
            }
        }
        {
            let mut data = engine.lock();
            data.job.group = 1;
            data.job.groups = 1;
            data.job.detail = "Clonando no Google Drive".into();
        }
        if !plan.files.is_empty() {
            let mut cmd = self.command("copy")?;
            cmd.args(clone_args(r.parallel));
            let group = Group {
                src,
                dst: dst.clone(),
                files: plan.files,
                label: "Google Drive".into(),
            };
            self.run_copy(cmd, group, engine)?;
        }
        for dir in plan.empty {
            engine.check()?;
            self.query("mkdir", &["--", &child_path(&dst, &dir)], Some(engine))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reject_local_injection_same_drive_and_invalid_selection() {
        let req = json!({"sourceDrive":"Origem","destinationDrive":"Final","sourceParts":[],"destinationParts":[],"names":["a.mov"],"parallel":4});
        let parse = |v| {
            serde_json::from_value::<CloneRequest>(v)
                .unwrap()
                .validate()
        };
        assert!(parse(req.clone()).is_ok());
        for (field, value) in [
            ("destinationDrive", json!("Origem")),
            ("sourceDrive", json!(":local:")),
            ("sourceParts", json!([".."])),
            ("names", json!(["a", "a"])),
            ("names", json!(["a\nb"])),
            ("parallel", json!(17)),
        ] {
            let mut bad = req.clone();
            bad[field] = value;
            assert!(parse(bad).is_err());
        }
        let mut bad = req;
        bad["root"] = json!("/tmp");
        assert!(serde_json::from_value::<CloneRequest>(bad).is_err());
    }
    #[test]
    fn require_reviewed_version_and_server_copy() {
        let features = json!({"Features":{"Copy":true}});
        assert!(check_capability("rclone v1.75.2", &features).is_ok());
        assert!(check_capability("rclone v1.76.0", &features).is_ok());
        assert!(check_capability("rclone v1.75.3", &features).is_err());
        assert!(check_capability("rclone v1.75.2", &json!({"Features":{"Copy":false}})).is_err());
        let args = clone_args(4);
        for flag in [
            "--server-side-across-configs",
            "--immutable",
            "--drive-skip-gdocs",
            "--drive-skip-shortcuts",
            "--files-from-raw",
            "--transfers=4",
        ] {
            assert!(args.iter().any(|s| s == flag))
        }
    }
    #[test]
    fn reject_duplicate_or_unsafe_tree_entries() {
        let file = json!({"Path":"a.mov","IsDir":false});
        assert!(
            Plan::default()
                .add_tree("clips", &[file.clone(), file])
                .is_err()
        );
        assert!(
            Plan::default()
                .add_tree("clips", &[json!({"Path":"../a","IsDir":false})])
                .is_err()
        );
    }
}
