use super::*;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Tuning {
    streams: u8,
    checkers: u8,
    buffer: u16,
    upload_chunk: u16,
    download_chunk: u16,
    cutoff: u16,
    memory: u16,
    retries: u8,
    fast_list: bool,
    resume: bool,
    #[serde(default)]
    mode: Option<resource::PerformanceMode>,
    #[serde(default)]
    engine: Option<selector::EngineKind>,
    #[serde(default)]
    protocol: Option<native_download::HttpProtocol>,
    #[serde(default)]
    adaptive: Option<bool>,
}

impl Tuning {
    pub(super) fn valid(&self) -> bool {
        let pow = |n: u16, min, max| n.is_power_of_two() && (min..=max).contains(&n);
        (1..=32).contains(&self.streams)
            && (1..=64).contains(&self.checkers)
            && pow(self.buffer, 1, 64)
            && pow(self.upload_chunk, 1, 128)
            && pow(self.download_chunk, 4, 128)
            && pow(self.cutoff, 8, 1024)
            && pow(self.memory, 128, 8192)
            && (1..=10).contains(&self.retries)
    }
    pub(super) fn resume(&self) -> bool {
        self.resume
    }
    pub(super) fn mode(&self) -> resource::PerformanceMode {
        self.mode.unwrap_or(resource::PerformanceMode::Automatic)
    }
    pub(super) fn engine(&self) -> selector::EngineKind {
        self.engine.unwrap_or(selector::EngineKind::Auto)
    }
    pub(super) fn protocol(&self) -> native_download::HttpProtocol {
        self.protocol
            .unwrap_or(native_download::HttpProtocol::Http1Only)
    }
    pub(super) fn adaptive(&self) -> bool {
        self.adaptive.unwrap_or(true)
    }
    pub(super) fn buffer(&self) -> u16 {
        self.buffer
    }
    pub(super) fn streams(&self) -> u8 {
        self.streams
    }
    pub(super) fn upload_chunk(&self) -> u16 {
        self.upload_chunk
    }
    pub(super) fn download_chunk(&self) -> u16 {
        self.download_chunk
    }
    pub(super) fn memory(&self) -> u16 {
        self.memory
    }
}

// Não reservar a memória de um lote de 64 para um único arquivo.
// O orçamento é para buffers de dados, não para o RSS total do processo.
pub(super) fn settings(r: &Request, files: usize) -> (RcloneProfile, Vec<String>) {
    let count = if files == 0 {
        r.parallel
    } else {
        files.min(usize::from(r.parallel)) as u8
    };
    let mut p = rclone_profile(r.upload, r.mbps, count.min(16));
    p.transfers = count;
    let mut chunk = 8;
    let mut cutoff = 32;
    let mut retries = 2;
    let mut memory = 512;
    let mut extra = Vec::new();
    if let Some(t) = &r.tuning {
        p.checkers = t.checkers;
        p.multi_thread_streams = if r.upload { 1 } else { t.streams };
        p.buffer_size_mib = t.buffer;
        p.drive_chunk_size_mib = t.upload_chunk;
        memory = t.memory;
        chunk = t.download_chunk;
        cutoff = t.cutoff;
        retries = t.retries;
        if files == 0 && t.fast_list {
            extra.push("--fast-list".into())
        }
    } else if !r.upload && r.mbps == 0 && count <= 2 {
        p.multi_thread_streams = 8;
        p.buffer_size_mib = 8;
    }
    let per = memory / u16::from(count);
    if r.upload {
        p.buffer_size_mib = p.buffer_size_mib.min(per / 2);
        p.drive_chunk_size_mib = p
            .drive_chunk_size_mib
            .min(floor_pow2_u16((per - p.buffer_size_mib).into()));
    } else {
        p.multi_thread_streams = p
            .multi_thread_streams
            .min(128 / count)
            .min(per.min(32) as u8);
        p.buffer_size_mib = p
            .buffer_size_mib
            .min(per / u16::from(p.multi_thread_streams));
        extra.push(format!("--multi-thread-chunk-size={chunk}M"));
        extra.push(format!("--multi-thread-cutoff={cutoff}M"));
    }
    extra.push(format!("--retries={retries}"));
    extra.push(format!("--max-buffer-memory={memory}M"));
    let use_legacy = r
        .tuning
        .as_ref()
        .is_some_and(|t| t.engine() == selector::EngineKind::RcloneLegacy);
    if !use_legacy {
        let mode = r
            .tuning
            .as_ref()
            .map_or(resource::PerformanceMode::Automatic, Tuning::mode);
        let (pacer_sleep, pacer_burst) = match mode {
            resource::PerformanceMode::Economic => (100, 100),
            resource::PerformanceMode::MaxPerformance => (10, 300),
            _ => (25, 200),
        };
        extra.push("--use-mmap".into());
        extra.push("--low-level-retries=10".into());
        extra.push(format!("--drive-pacer-min-sleep={pacer_sleep}ms"));
        extra.push(format!("--drive-pacer-burst={pacer_burst}"));
        let proto = r
            .tuning
            .as_ref()
            .map_or(native_download::HttpProtocol::Http1Only, Tuning::protocol);
        if proto == native_download::HttpProtocol::Http2PriorKnowledge {
            extra.push("--drive-disable-http2=false".into());
        } else {
            extra.push("--drive-disable-http2".into());
        }
    }
    (p, extra)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_and_direction() {
        let mut r = Request {
            root: PathBuf::new(),
            local: vec![],
            drive: "Test".into(),
            remote: vec![],
            upload: false,
            names: vec!["movie".into()],
            parallel: 64,
            mbps: 0,
            tuning: Some(Tuning {
                streams: 16,
                checkers: 32,
                buffer: 64,
                upload_chunk: 128,
                download_chunk: 8,
                cutoff: 32,
                memory: 128,
                retries: 3,
                fast_list: true,
                resume: false,
                mode: None,
                engine: None,
                protocol: None,
                adaptive: None,
            }),
        };
        assert!(r.tuning.as_ref().unwrap().valid());
        for upload in [false, true] {
            r.upload = upload;
            for n in 1..=128 {
                r.parallel = n;
                let (p, args) = settings(&r, 0);
                assert_eq!(p.transfers, n);
                assert!(p.estimated_memory_mib(upload) <= 128);
                assert!(p.multi_thread_streams * n <= 128);
                assert!(args.contains(&"--fast-list".to_string()));
                assert!(args.contains(&"--retries=3".to_string()));
            }
        }
        let (p, args) = settings(&r, 1);
        assert_eq!(p.transfers, 1);
        assert_eq!(p.drive_chunk_size_mib, 64);
        assert!(!args.contains(&"--fast-list".to_string()));
        r.tuning.as_mut().unwrap().streams = 0;
        assert!(!r.tuning.unwrap().valid());
    }
}
