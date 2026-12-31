//! Instrumentação segura e coleta de métricas reais do pipeline de transferência.
//! Separa throughput de rede (wire), goodput útil (excluindo retomados e retentativas)
//! e throughput percebido pelo usuário (incluindo preparação e verificação).

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::Instant;

/// Limite fixo de amostras no ring buffer (evita crescimento de memória em transferências de horas).
pub const MAX_SPEED_SAMPLES: usize = 120;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhaseTimings {
    pub prep_ms: u64,
    pub auth_and_list_ms: u64,
    pub hash_ms: u64,
    pub transfer_ms: u64,
    pub verify_ms: u64,
    pub idle_ms: u64,
    pub total_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpeedSample {
    pub elapsed_ms: u64,
    pub instant_bps: f64,
    pub ewma_bps: f64,
    pub active_connections: u16,
    pub active_files: u16,
    pub buffer_memory_bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TransferTelemetry {
    pub engine: String,
    pub protocol: String,
    pub wire_bytes: u64,
    pub goodput_bytes: u64,
    pub resumed_bytes: u64,
    pub retry_bytes: u64,
    pub retries: u32,
    pub rate_limit_hits: u32,
    pub error_count: u32,
    pub ttfb_ms: Option<u64>,
    pub instant_bps: f64,
    pub ewma_bps: f64,
    pub mean_goodput_bps: f64,
    pub perceived_bps: f64,
    pub median_bps: f64,
    pub peak_bps: f64,
    pub active_connections: u16,
    pub max_connections_used: u16,
    pub active_files: u16,
    pub buffer_memory_bytes: u64,
    pub peak_memory_bytes: u64,
    pub estimated_utilization_pct: Option<f64>,
    pub saturated: bool,
    pub phases: PhaseTimings,
    pub samples: Vec<SpeedSample>,
}

/// Coletor incremental de métricas durante uma transferência ativa.
pub struct MetricsCollector {
    started: Instant,
    transfer_started: Option<Instant>,
    last_sample_at: Instant,
    last_goodput_bytes: u64,
    ewma_bps: f64,
    samples: VecDeque<SpeedSample>,
    pub telemetry: TransferTelemetry,
}

impl MetricsCollector {
    pub fn new(engine: impl Into<String>, protocol: impl Into<String>) -> Self {
        let now = Instant::now();
        Self {
            started: now,
            transfer_started: None,
            last_sample_at: now,
            last_goodput_bytes: 0,
            ewma_bps: 0.0,
            samples: VecDeque::with_capacity(MAX_SPEED_SAMPLES),
            telemetry: TransferTelemetry {
                engine: engine.into(),
                protocol: protocol.into(),
                ..TransferTelemetry::default()
            },
        }
    }

    pub fn set_protocol(&mut self, protocol: impl Into<String>) {
        self.telemetry.protocol = protocol.into();
    }

    pub fn set_resumed_bytes(&mut self, resumed: u64) {
        self.telemetry.resumed_bytes = resumed;
    }

    pub fn mark_transfer_start(&mut self) {
        if self.transfer_started.is_none() {
            let now = Instant::now();
            self.telemetry.phases.prep_ms = now.duration_since(self.started).as_millis() as u64;
            self.transfer_started = Some(now);
            self.last_sample_at = now;
        }
    }

    pub fn record_ttfb(&mut self, ms: u64) {
        if self.telemetry.ttfb_ms.is_none() {
            self.telemetry.ttfb_ms = Some(ms);
        }
    }

    pub fn add_auth_and_list_ms(&mut self, ms: u64) {
        self.telemetry.phases.auth_and_list_ms =
            self.telemetry.phases.auth_and_list_ms.saturating_add(ms);
    }

    pub fn add_hash_ms(&mut self, ms: u64) {
        self.telemetry.phases.hash_ms = self.telemetry.phases.hash_ms.saturating_add(ms);
    }

    pub fn add_verify_ms(&mut self, ms: u64) {
        self.telemetry.phases.verify_ms = self.telemetry.phases.verify_ms.saturating_add(ms);
    }

    pub fn add_idle_ms(&mut self, ms: u64) {
        self.telemetry.phases.idle_ms = self.telemetry.phases.idle_ms.saturating_add(ms);
    }

    pub fn record_retry(&mut self, wasted_bytes: u64, is_rate_limit: bool) {
        self.telemetry.retries = self.telemetry.retries.saturating_add(1);
        self.telemetry.retry_bytes = self.telemetry.retry_bytes.saturating_add(wasted_bytes);
        self.telemetry.wire_bytes = self.telemetry.wire_bytes.saturating_add(wasted_bytes);
        if is_rate_limit {
            self.telemetry.rate_limit_hits = self.telemetry.rate_limit_hits.saturating_add(1);
        }
    }

    pub fn record_error(&mut self) {
        self.telemetry.error_count = self.telemetry.error_count.saturating_add(1);
    }

    /// Registra avanço de bytes únicos confirmados (excluindo retomados e retries).
    pub fn record_progress(
        &mut self,
        goodput_bytes_total: u64,
        active_connections: u16,
        active_files: u16,
        buffer_memory_bytes: u64,
        reference_capacity_bps: Option<f64>,
    ) {
        let now = Instant::now();
        let transfer_start = *self.transfer_started.get_or_insert(now);
        let delta_bytes = goodput_bytes_total.saturating_sub(self.last_goodput_bytes);
        let dt = now.duration_since(self.last_sample_at).as_secs_f64();

        self.telemetry.goodput_bytes = goodput_bytes_total;
        self.telemetry.wire_bytes = goodput_bytes_total.saturating_add(self.telemetry.retry_bytes);
        self.telemetry.active_connections = active_connections;
        self.telemetry.max_connections_used =
            self.telemetry.max_connections_used.max(active_connections);
        self.telemetry.active_files = active_files;
        self.telemetry.buffer_memory_bytes = buffer_memory_bytes;
        self.telemetry.peak_memory_bytes =
            self.telemetry.peak_memory_bytes.max(buffer_memory_bytes);

        if dt >= 0.2 {
            let instant_bps = delta_bytes as f64 / dt;
            // EWMA sensível ao tempo com constante tau = 4.0s
            let alpha = 1.0 - (-dt / 4.0).exp();
            self.ewma_bps = if self.ewma_bps == 0.0 {
                instant_bps
            } else {
                alpha * instant_bps + (1.0 - alpha) * self.ewma_bps
            };
            self.telemetry.instant_bps = instant_bps;
            self.telemetry.ewma_bps = self.ewma_bps;
            self.telemetry.peak_bps = self.telemetry.peak_bps.max(instant_bps);
            self.last_goodput_bytes = goodput_bytes_total;
            self.last_sample_at = now;

            if self.samples.len() >= MAX_SPEED_SAMPLES {
                self.samples.pop_front();
            }
            self.samples.push_back(SpeedSample {
                elapsed_ms: now.duration_since(self.started).as_millis() as u64,
                instant_bps,
                ewma_bps: self.ewma_bps,
                active_connections,
                active_files,
                buffer_memory_bytes,
            });
            self.telemetry.samples = self.samples.iter().cloned().collect();
        }

        let transfer_secs = now.duration_since(transfer_start).as_secs_f64();
        let total_secs = now.duration_since(self.started).as_secs_f64();
        if transfer_secs > 0.01 {
            self.telemetry.mean_goodput_bps = goodput_bytes_total as f64 / transfer_secs;
            self.telemetry.phases.transfer_ms = (transfer_secs * 1000.0) as u64;
        }
        if total_secs > 0.01 {
            self.telemetry.perceived_bps = goodput_bytes_total as f64 / total_secs;
            self.telemetry.phases.total_ms = (total_secs * 1000.0) as u64;
        }
        if let Some(cap) = reference_capacity_bps.filter(|c| *c > 0.0) {
            let rate = if self.telemetry.mean_goodput_bps > 0.0 {
                self.telemetry.mean_goodput_bps
            } else {
                self.telemetry.ewma_bps
            };
            self.telemetry.estimated_utilization_pct = Some((rate / cap * 100.0).clamp(0.0, 100.0));
        }
        self.telemetry.median_bps = median_bps(&self.samples);
    }

    pub fn finalize(&mut self, saturated: bool) -> TransferTelemetry {
        let now = Instant::now();
        let total_secs = now.duration_since(self.started).as_secs_f64();
        self.telemetry.phases.total_ms = (total_secs * 1000.0) as u64;
        if let Some(ts) = self.transfer_started {
            let transfer_secs = now
                .duration_since(ts)
                .as_secs_f64()
                .saturating_sub_f64(self.telemetry.phases.verify_ms as f64 / 1000.0);
            if transfer_secs > 0.001 {
                self.telemetry.phases.transfer_ms = (transfer_secs * 1000.0) as u64;
                self.telemetry.mean_goodput_bps =
                    self.telemetry.goodput_bytes as f64 / transfer_secs;
            }
        }
        if total_secs > 0.001 {
            self.telemetry.perceived_bps = self.telemetry.goodput_bytes as f64 / total_secs;
        }
        self.telemetry.median_bps = median_bps(&self.samples);
        self.telemetry.saturated = saturated;
        self.telemetry.active_connections = 0;
        self.telemetry.active_files = 0;
        self.telemetry.buffer_memory_bytes = 0;
        self.telemetry.samples = self.samples.iter().cloned().collect();
        self.telemetry.clone()
    }
}

trait SaturatingSubF64 {
    fn saturating_sub_f64(self, rhs: f64) -> f64;
}

impl SaturatingSubF64 for f64 {
    fn saturating_sub_f64(self, rhs: f64) -> f64 {
        (self - rhs).max(0.0)
    }
}

pub fn median_bps(samples: &VecDeque<SpeedSample>) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut vals: Vec<f64> = samples
        .iter()
        .map(|s| s.instant_bps)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .collect();
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let mid = vals.len() / 2;
    if vals.len().is_multiple_of(2) {
        (vals[mid - 1] + vals[mid]) / 2.0
    } else {
        vals[mid]
    }
}

pub fn bytes_per_sec_to_mbps(bps: f64) -> f64 {
    (bps * 8.0) / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn collector_separates_goodput_resumed_and_retries() {
        let mut c = MetricsCollector::new("native-rust-download", "HTTP/1.1");
        c.set_resumed_bytes(50_000_000);
        c.mark_transfer_start();
        c.record_retry(2_000_000, true);
        thread::sleep(Duration::from_millis(220));
        c.record_progress(10_000_000, 4, 1, 16 * 1024 * 1024, Some(12_500_000.0));
        let t = c.finalize(true);
        assert_eq!(t.goodput_bytes, 10_000_000);
        assert_eq!(t.resumed_bytes, 50_000_000);
        assert_eq!(t.retry_bytes, 2_000_000);
        assert_eq!(t.wire_bytes, 12_000_000);
        assert_eq!(t.retries, 1);
        assert_eq!(t.rate_limit_hits, 1);
        assert_eq!(t.max_connections_used, 4);
        assert!(t.mean_goodput_bps > 0.0);
        assert!(t.median_bps > 0.0);
        assert!(t.estimated_utilization_pct.is_some());
        assert!(t.saturated);
    }

    #[test]
    fn median_handles_even_and_odd_counts() {
        let mut q = VecDeque::new();
        for v in [10.0, 50.0, 30.0] {
            q.push_back(SpeedSample {
                instant_bps: v,
                ..SpeedSample::default()
            });
        }
        assert_eq!(median_bps(&q), 30.0);
        q.push_back(SpeedSample {
            instant_bps: 40.0,
            ..SpeedSample::default()
        });
        assert_eq!(median_bps(&q), 35.0);
    }
}
