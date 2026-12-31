//! Gerenciador Global de Recursos (memória, conexões, arquivos abertos e backpressure).
//! Projetado para operar com segurança em máquinas de referência de 8 GB RAM (MacBook Air M2),
//! evitando que combinações agressivas de buffers, fluxos e uploads simultâneos causem OOM ou swap.

use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Granularidade de contabilidade do semáforo global (256 KiB).
pub const PERMIT_QUANTUM_BYTES: u64 = 256 * 1024;
const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceMode {
    #[default]
    Automatic,
    MaxPerformance,
    Economic,
    Custom,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SystemMemoryInfo {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub pressure_ratio: f64,
    pub detected: bool,
}

impl Default for SystemMemoryInfo {
    fn default() -> Self {
        Self {
            total_bytes: 8 * GIB,
            available_bytes: 4 * GIB,
            pressure_ratio: 0.5,
            detected: false,
        }
    }
}

/// Consulta a memória física total e disponível do sistema sem dependências externas pesadas.
pub fn system_memory() -> SystemMemoryInfo {
    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = std::fs::read_to_string("/proc/meminfo") {
            let mut total_kib = None;
            let mut avail_kib = None;
            let mut free_kib = None;
            for line in content.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    total_kib = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<u64>().ok());
                } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                    avail_kib = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<u64>().ok());
                } else if let Some(rest) = line.strip_prefix("MemFree:") {
                    free_kib = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<u64>().ok());
                }
            }
            if let Some(total) = total_kib {
                let total_bytes = total.saturating_mul(1024);
                let avail_bytes = avail_kib
                    .or(free_kib)
                    .unwrap_or(total / 2)
                    .saturating_mul(1024)
                    .min(total_bytes);
                let used = total_bytes.saturating_sub(avail_bytes);
                let pressure = if total_bytes > 0 {
                    used as f64 / total_bytes as f64
                } else {
                    0.5
                };
                return SystemMemoryInfo {
                    total_bytes,
                    available_bytes: avail_bytes,
                    pressure_ratio: pressure.clamp(0.0, 1.0),
                    detected: true,
                };
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(info) = macos_memory() {
            return info;
        }
    }

    SystemMemoryInfo::default()
}

#[cfg(target_os = "macos")]
fn macos_memory() -> Option<SystemMemoryInfo> {
    let mut total: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let mut mib = [libc::CTL_HW, libc::HW_MEMSIZE];
    // SAFETY: `mib` tem 2 elementos válidos, `total` é u64 alinhado e `size` informa seu tamanho exato.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&mut total as *mut u64).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || total == 0 {
        return None;
    }
    // Estimativa conservadora quando não consultamos vm_statistics64: assume 45% livre em 8GB,
    // ajustado pelo teto seguro por modo.
    let available = (total as f64 * 0.45) as u64;
    Some(SystemMemoryInfo {
        total_bytes: total,
        available_bytes: available,
        pressure_ratio: 0.55,
        detected: true,
    })
}

/// Calcula o orçamento seguro de payload em bytes para um dado modo e estado de RAM.
pub fn safe_payload_budget_bytes(
    mem: SystemMemoryInfo,
    mode: PerformanceMode,
    custom_mib: Option<u16>,
) -> u64 {
    let hard_cap_by_ram = if mem.total_bytes <= 9 * GIB {
        // Máquina de referência 8 GB: nunca deixar buffers de payload passarem de 512 MiB
        512 * MIB
    } else if mem.total_bytes <= 18 * GIB {
        1024 * MIB
    } else {
        2048 * MIB
    };

    let avail_fraction = match mode {
        PerformanceMode::Economic => 0.08,
        PerformanceMode::Automatic => 0.16,
        PerformanceMode::MaxPerformance => 0.25,
        PerformanceMode::Custom => 0.28,
    };
    let avail_bound = ((mem.available_bytes as f64) * avail_fraction) as u64;

    let target = match mode {
        PerformanceMode::Economic => 128 * MIB,
        PerformanceMode::Automatic => {
            if mem.total_bytes <= 9 * GIB {
                256 * MIB
            } else {
                384 * MIB
            }
        }
        PerformanceMode::MaxPerformance => {
            if mem.total_bytes <= 9 * GIB {
                384 * MIB
            } else {
                768 * MIB
            }
        }
        PerformanceMode::Custom => u64::from(custom_mib.unwrap_or(512)) * MIB,
    };

    let clamped = target.min(hard_cap_by_ram).min(avail_bound.max(64 * MIB));
    clamped.clamp(64 * MIB, hard_cap_by_ram)
}

/// Governador global de memória para motores nativos (download segmentado + upload em pipeline).
#[derive(Clone)]
pub struct MemoryBudget {
    capacity_bytes: u64,
    semaphore: Arc<Semaphore>,
    reserved_bytes: Arc<AtomicU64>,
    peak_bytes: Arc<AtomicU64>,
}

pub struct MemoryPermit {
    bytes: u64,
    reserved_bytes: Arc<AtomicU64>,
    _permit: OwnedSemaphorePermit,
}

impl Drop for MemoryPermit {
    fn drop(&mut self) {
        self.reserved_bytes.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

impl MemoryPermit {
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl MemoryBudget {
    pub fn new(capacity_bytes: u64) -> Self {
        let cap = capacity_bytes.max(4 * MIB);
        let permits = (cap / PERMIT_QUANTUM_BYTES).max(1) as usize;
        Self {
            capacity_bytes: permits as u64 * PERMIT_QUANTUM_BYTES,
            semaphore: Arc::new(Semaphore::new(permits)),
            reserved_bytes: Arc::new(AtomicU64::new(0)),
            peak_bytes: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn for_mode(mode: PerformanceMode, custom_mib: Option<u16>) -> Self {
        let mem = system_memory();
        Self::new(safe_payload_budget_bytes(mem, mode, custom_mib))
    }

    pub fn capacity_bytes(&self) -> u64 {
        self.capacity_bytes
    }

    pub fn reserved_bytes(&self) -> u64 {
        self.reserved_bytes.load(Ordering::Relaxed)
    }

    pub fn peak_bytes(&self) -> u64 {
        self.peak_bytes.load(Ordering::Relaxed)
    }

    pub fn utilization_ratio(&self) -> f64 {
        if self.capacity_bytes == 0 {
            return 0.0;
        }
        self.reserved_bytes() as f64 / self.capacity_bytes as f64
    }

    fn units_for(&self, bytes: u64) -> u32 {
        let units = bytes.div_ceil(PERMIT_QUANTUM_BYTES).max(1);
        let max_units = (self.capacity_bytes / PERMIT_QUANTUM_BYTES).max(1);
        units.min(max_units) as u32
    }

    /// Adquire reserva global de memória com backpressure assíncrono (espera até haver espaço).
    pub async fn acquire(&self, bytes: u64) -> Result<MemoryPermit, String> {
        let units = self.units_for(bytes);
        let charged = u64::from(units) * PERMIT_QUANTUM_BYTES;
        let permit = self
            .semaphore
            .clone()
            .acquire_many_owned(units)
            .await
            .map_err(|_| "Orçamento global de memória encerrado.".to_string())?;
        let current = self.reserved_bytes.fetch_add(charged, Ordering::Relaxed) + charged;
        self.peak_bytes.fetch_max(current, Ordering::Relaxed);
        Ok(MemoryPermit {
            bytes: charged,
            reserved_bytes: self.reserved_bytes.clone(),
            _permit: permit,
        })
    }

    /// Tenta adquirir reserva de memória imediatamente sem bloquear.
    pub fn try_acquire(&self, bytes: u64) -> Option<MemoryPermit> {
        let units = self.units_for(bytes);
        let charged = u64::from(units) * PERMIT_QUANTUM_BYTES;
        let permit = self.semaphore.clone().try_acquire_many_owned(units).ok()?;
        let current = self.reserved_bytes.fetch_add(charged, Ordering::Relaxed) + charged;
        self.peak_bytes.fetch_max(current, Ordering::Relaxed);
        Some(MemoryPermit {
            bytes: charged,
            reserved_bytes: self.reserved_bytes.clone(),
            _permit: permit,
        })
    }
}

/// Versão parseada do rclone para contabilidade de memória sensível à versão (v1.75.2 vs v1.76.0+).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RcloneVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl RcloneVersion {
    pub fn parse(raw: &str) -> Option<Self> {
        let first = raw.lines().next()?.trim();
        let token = first
            .split_whitespace()
            .find(|s| s.starts_with('v') && s.len() > 1)?;
        let mut parts = token.trim_start_matches('v').split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts
            .next()
            .and_then(|p| p.split('-').next())
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        Some(Self {
            major,
            minor,
            patch,
        })
    }

    /// A partir da v1.76.0, os chunks de upload do Google Drive usam o pool global de memória.
    /// Um `--max-buffer-memory` menor que o working set ativo pode travar alocações!
    pub fn drive_chunks_use_global_pool(self) -> bool {
        (self.major, self.minor) >= (1, 76)
    }

    /// Versões revisadas com suporte verificado a `server-side-across-configs` no Drive.
    pub fn is_reviewed_for_clone(self) -> bool {
        matches!((self.major, self.minor, self.patch), (1, 75, 2) | (1, 76, 0))
    }
}

/// Calcula o valor seguro de `--max-buffer-memory` em MiB para o rclone, evitando starvation na v1.76.0+.
pub fn safe_rclone_max_buffer_memory_mib(
    requested_mib: u16,
    upload: bool,
    transfers: u8,
    buffer_mib: u16,
    drive_chunk_mib: u16,
    streams: u8,
    version: Option<RcloneVersion>,
) -> u16 {
    let t = u32::from(transfers.max(1));
    let min_needed = if upload {
        if version.is_some_and(|v| v.drive_chunks_use_global_pool()) {
            // Na v1.76.0+, pool cobre chunks + read-ahead; reservar margem para evitar starvation.
            t * (u32::from(drive_chunk_mib) + u32::from(buffer_mib)) + 32
        } else {
            // Na v1.75.2, chunks vão para a heap Go e o pool cobre read-ahead.
            t * u32::from(buffer_mib) + 16
        }
    } else {
        // Downloads locais com OpenWriterAt usam write-buffer de 128 KiB, mas mantemos margem
        // para read-ahead e streams concorrentes.
        (t * u32::from(streams.max(1)) * u32::from(buffer_mib.min(8))).min(u32::from(requested_mib))
    };
    let effective = u32::from(requested_mib).max(min_needed).min(4096);
    effective as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_respects_8gb_reference_machine() {
        let m2_8gb = SystemMemoryInfo {
            total_bytes: 8 * GIB,
            available_bytes: 3 * GIB,
            pressure_ratio: 0.625,
            detected: true,
        };
        assert!(safe_payload_budget_bytes(m2_8gb, PerformanceMode::Economic, None) <= 128 * MIB);
        assert!(safe_payload_budget_bytes(m2_8gb, PerformanceMode::Automatic, None) <= 256 * MIB);
        assert!(
            safe_payload_budget_bytes(m2_8gb, PerformanceMode::MaxPerformance, None) <= 512 * MIB
        );
        // Mesmo em modo Custom com 8192 MiB pedidos, 8GB machine fica limitada a 512 MiB de payload
        assert!(
            safe_payload_budget_bytes(m2_8gb, PerformanceMode::Custom, Some(8192)) <= 512 * MIB
        );
    }

    #[tokio::test]
    async fn memory_budget_tracks_peak_and_releases_on_drop() {
        let budget = MemoryBudget::new(8 * MIB);
        let p1 = budget.acquire(4 * MIB).await.unwrap();
        assert_eq!(budget.reserved_bytes(), 4 * MIB);
        assert!(budget.try_acquire(6 * MIB).is_none());
        let p2 = budget.try_acquire(4 * MIB).unwrap();
        assert_eq!(budget.reserved_bytes(), 8 * MIB);
        assert_eq!(budget.peak_bytes(), 8 * MIB);
        drop(p1);
        assert_eq!(budget.reserved_bytes(), 4 * MIB);
        drop(p2);
        assert_eq!(budget.reserved_bytes(), 0);
        assert_eq!(budget.peak_bytes(), 8 * MIB);
    }

    #[test]
    fn parses_rclone_version_and_guards_v176_pool() {
        let v75 = RcloneVersion::parse("rclone v1.75.2\n- os/version: darwin").unwrap();
        let v76 = RcloneVersion::parse("rclone v1.76.0").unwrap();
        assert!(!v75.drive_chunks_use_global_pool());
        assert!(v76.drive_chunks_use_global_pool());
        assert!(v75.is_reviewed_for_clone());
        assert!(v76.is_reviewed_for_clone());
        assert!(
            !RcloneVersion::parse("rclone v1.74.0")
                .unwrap()
                .is_reviewed_for_clone()
        );
        // Na v1.76.0, 4 uploads × (32M chunk + 8M buf) + 32M = 192M > 128M solicitado
        let safe = safe_rclone_max_buffer_memory_mib(128, true, 4, 8, 32, 1, Some(v76));
        assert!(safe >= 192);
    }
}
