//! Adaptive Performance Engine — Controlador automático de concorrência e tamanho de bloco.
//!
//! Combina:
//! - EWMA sensível ao tempo (rápida tau=4s, lenta tau=20s) sobre goodput útil confirmado;
//! - Hill Climbing com detecção de saturação (exige ganho marginal >= 4% e prefere menor N em empate);
//! - Backoff multiplicativo AIMD em 429 / 5xx / inflação severa de latência / pressão de RAM;
//! - Dimensionamento dinâmico de chunk baseado na taxa por worker e estabilidade da rede;
//! - Persistência local de aprendizado (sem credenciais, tokens ou caminhos sensíveis).

use super::resource::PerformanceMode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const KIB_256: u64 = 256 * 1024;
const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum TransferDirection {
    Download,
    Upload,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadKind {
    SingleLarge,
    SmallBatch,
    MixedBatch,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ControllerPhase {
    Warmup,
    Probing,
    Holding,
    Recovering,
}

#[derive(Clone, Debug)]
pub struct AdaptiveConfig {
    pub direction: TransferDirection,
    pub workload: WorkloadKind,
    pub mode: PerformanceMode,
    pub min_concurrency: usize,
    pub max_concurrency: usize,
    pub initial_concurrency: usize,
    pub min_chunk_bytes: u64,
    pub max_chunk_bytes: u64,
    pub initial_chunk_bytes: u64,
    pub probe_window: Duration,
    pub hold_cooldown: Duration,
    pub recovery_cooldown: Duration,
    pub min_gain_ratio: f64,
}

impl AdaptiveConfig {
    pub fn default_for(
        direction: TransferDirection,
        workload: WorkloadKind,
        mode: PerformanceMode,
        memory_budget_bytes: u64,
    ) -> Self {
        let max_by_mode = match (direction, workload, mode) {
            (TransferDirection::Download, WorkloadKind::SingleLarge, PerformanceMode::Economic) => 4,
            (TransferDirection::Download, WorkloadKind::SingleLarge, PerformanceMode::Automatic) => 16,
            (TransferDirection::Download, WorkloadKind::SingleLarge, PerformanceMode::MaxPerformance) => 24,
            (TransferDirection::Download, _, PerformanceMode::Economic) => 8,
            (TransferDirection::Download, _, PerformanceMode::Automatic) => 24,
            (TransferDirection::Download, _, PerformanceMode::MaxPerformance) => 48,
            (TransferDirection::Upload, WorkloadKind::SingleLarge, _) => 1, // Drive resumable single-file é sequencial
            (TransferDirection::Upload, _, PerformanceMode::Economic) => 4,
            (TransferDirection::Upload, _, PerformanceMode::Automatic) => 16,
            (TransferDirection::Upload, _, PerformanceMode::MaxPerformance) => 32,
            (_, _, PerformanceMode::Custom) => 32,
        };

        let initial = match (direction, workload, mode) {
            (TransferDirection::Download, WorkloadKind::SingleLarge, PerformanceMode::Economic) => 2,
            (TransferDirection::Download, WorkloadKind::SingleLarge, PerformanceMode::Automatic) => 4,
            (TransferDirection::Download, WorkloadKind::SingleLarge, PerformanceMode::MaxPerformance) => 6,
            (TransferDirection::Upload, WorkloadKind::SingleLarge, _) => 1,
            (_, _, PerformanceMode::Economic) => 4,
            (_, _, _) => 8,
        }
        .min(max_by_mode)
        .max(1);

        let (min_chunk, max_chunk, init_chunk) = match direction {
            TransferDirection::Download => (
                2 * MIB,
                32 * MIB,
                if mode == PerformanceMode::Economic {
                    4 * MIB
                } else {
                    8 * MIB
                },
            ),
            TransferDirection::Upload => {
                // Para upload double-buffered (2 slots), limitar cada slot a <= 1/3 do orçamento global
                let mem_cap = (memory_budget_bytes / 3).clamp(4 * MIB, 128 * MIB);
                let init = match mode {
                    PerformanceMode::Economic => 16 * MIB,
                    PerformanceMode::Automatic => 32 * MIB,
                    PerformanceMode::MaxPerformance => 64 * MIB,
                    PerformanceMode::Custom => 32 * MIB,
                }
                .min(mem_cap);
                (4 * MIB, mem_cap, init.max(4 * MIB))
            }
        };

        Self {
            direction,
            workload,
            mode,
            min_concurrency: 1,
            max_concurrency: max_by_mode.max(1),
            initial_concurrency: initial,
            min_chunk_bytes: min_chunk,
            max_chunk_bytes: max_chunk.max(min_chunk),
            initial_chunk_bytes: init_chunk.clamp(min_chunk, max_chunk.max(min_chunk)),
            probe_window: Duration::from_millis(1200),
            hold_cooldown: Duration::from_secs(6),
            recovery_cooldown: Duration::from_secs(12),
            min_gain_ratio: 0.04,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Observation {
    pub dt: Duration,
    pub goodput_bps: f64,
    pub active_workers: usize,
    pub sample_ttfb_ms: Option<f64>,
    pub rate_limit_hits: u32,
    pub transient_errors: u32,
    pub memory_utilization: f64,
    pub has_pending_work: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlDecision {
    pub target_concurrency: usize,
    pub recommended_chunk_bytes: u64,
    pub phase: ControllerPhase,
    pub saturated: bool,
    pub ewma_fast_bps: f64,
    pub ewma_slow_bps: f64,
}

pub struct AdaptiveController {
    cfg: AdaptiveConfig,
    phase: ControllerPhase,
    current_concurrency: usize,
    previous_concurrency: usize,
    best_concurrency: usize,
    best_goodput_bps: f64,
    reference_goodput_bps: f64,
    ewma_fast_bps: f64,
    ewma_slow_bps: f64,
    baseline_ttfb_ms: Option<f64>,
    current_chunk_bytes: u64,
    saturated: bool,
    rejected_probes: u32,
    recent_instability: u32,
    probe_goodput_sum: f64,
    probe_goodput_samples: u32,
    phase_started_at: Instant,
    cooldown_until: Instant,
    last_eval_at: Instant,
}

impl AdaptiveController {
    pub fn new(cfg: AdaptiveConfig) -> Self {
        let now = Instant::now();
        let init = cfg
            .initial_concurrency
            .clamp(cfg.min_concurrency, cfg.max_concurrency);
        let init_chunk = align_chunk_bytes(
            cfg.initial_chunk_bytes,
            cfg.min_chunk_bytes,
            cfg.max_chunk_bytes,
        );
        Self {
            phase: ControllerPhase::Warmup,
            current_concurrency: init,
            previous_concurrency: init,
            best_concurrency: init,
            best_goodput_bps: 0.0,
            reference_goodput_bps: 0.0,
            ewma_fast_bps: 0.0,
            ewma_slow_bps: 0.0,
            baseline_ttfb_ms: None,
            current_chunk_bytes: init_chunk,
            saturated: false,
            rejected_probes: 0,
            recent_instability: 0,
            probe_goodput_sum: 0.0,
            probe_goodput_samples: 0,
            phase_started_at: now,
            cooldown_until: now,
            last_eval_at: now,
            cfg,
        }
    }

    pub fn target_concurrency(&self) -> usize {
        self.current_concurrency
    }

    pub fn recommended_chunk_bytes(&self) -> u64 {
        self.current_chunk_bytes
    }

    pub fn is_saturated(&self) -> bool {
        self.saturated
    }

    pub fn best_concurrency(&self) -> usize {
        self.best_concurrency
    }

    pub fn best_goodput_bps(&self) -> f64 {
        self.best_goodput_bps
    }

    /// Avalia uma nova amostra de observação e retorna a decisão atualizada (sem causar oscilações).
    pub fn observe(&mut self, obs: Observation) -> ControlDecision {
        self.observe_at(obs, Instant::now())
    }

    /// Versão determinística com relógio explícito para testes unitários reproduzíveis.
    pub fn observe_at(&mut self, obs: Observation, now: Instant) -> ControlDecision {
        let dt_secs = obs.dt.as_secs_f64().max(0.05);
        // EWMA sensível ao tempo (tau_fast = 4s, tau_slow = 20s)
        let alpha_fast = 1.0 - (-dt_secs / 4.0).exp();
        let alpha_slow = 1.0 - (-dt_secs / 20.0).exp();

        if obs.goodput_bps.is_finite() && obs.goodput_bps >= 0.0 {
            if self.ewma_fast_bps == 0.0 {
                self.ewma_fast_bps = obs.goodput_bps;
                self.ewma_slow_bps = obs.goodput_bps;
            } else {
                self.ewma_fast_bps =
                    alpha_fast * obs.goodput_bps + (1.0 - alpha_fast) * self.ewma_fast_bps;
                self.ewma_slow_bps =
                    alpha_slow * obs.goodput_bps + (1.0 - alpha_slow) * self.ewma_slow_bps;
            }
        }

        if let Some(ttfb) = obs.sample_ttfb_ms.filter(|v| v.is_finite() && *v > 0.0) {
            self.baseline_ttfb_ms = Some(match self.baseline_ttfb_ms {
                None => ttfb,
                Some(base) => {
                    // Baseline acompanha rapidamente quedas e lentamente subidas (evita aprender fila permanente)
                    if ttfb < base {
                        0.3 * ttfb + 0.7 * base
                    } else {
                        0.05 * ttfb + 0.95 * base
                    }
                }
            });
        }

        // 1. Guarda de pressão de memória global (prioridade máxima em 8 GB RAM)
        if obs.memory_utilization > 0.88 {
            self.recent_instability = self.recent_instability.saturating_add(1);
            let next = ((self.current_concurrency as f64 * 0.75).floor() as usize)
                .max(self.cfg.min_concurrency);
            self.current_concurrency = next;
            self.phase = ControllerPhase::Recovering;
            self.phase_started_at = now;
            self.cooldown_until = now + self.cfg.recovery_cooldown;
            self.update_chunk_size(obs.active_workers.max(1));
            self.last_eval_at = now;
            return self.snapshot();
        }

        // 2. Backoff multiplicativo AIMD em 429 (rate limit) ou erros transitórios
        if obs.rate_limit_hits > 0 {
            self.recent_instability = self.recent_instability.saturating_add(2);
            let next = ((self.current_concurrency as f64 * 0.6).floor() as usize)
                .max(self.cfg.min_concurrency);
            self.current_concurrency = next;
            self.best_concurrency = self.best_concurrency.min(next);
            self.saturated = true;
            self.phase = ControllerPhase::Recovering;
            self.phase_started_at = now;
            self.cooldown_until = now + self.cfg.recovery_cooldown;
            self.update_chunk_size(obs.active_workers.max(1));
            self.last_eval_at = now;
            return self.snapshot();
        }

        if obs.transient_errors >= 2 {
            self.recent_instability = self.recent_instability.saturating_add(1);
            let next = ((self.current_concurrency as f64 * 0.75).floor() as usize)
                .max(self.cfg.min_concurrency);
            self.current_concurrency = next;
            self.phase = ControllerPhase::Recovering;
            self.phase_started_at = now;
            self.cooldown_until = now + self.cfg.recovery_cooldown;
            self.update_chunk_size(obs.active_workers.max(1));
            self.last_eval_at = now;
            return self.snapshot();
        }

        // Decaimento suave do contador de instabilidade em intervalos saudáveis
        if obs.goodput_bps > 0.0 && obs.transient_errors == 0 && obs.rate_limit_hits == 0 {
            self.recent_instability = self.recent_instability.saturating_sub(1);
        }

        let latency_inflated = match (obs.sample_ttfb_ms, self.baseline_ttfb_ms) {
            (Some(sample), Some(base)) if base > 5.0 => sample > base * 1.85,
            _ => false,
        };

        // 3. Se não há trabalho suficiente (application-limited), não inferir saturação da rede
        if !obs.has_pending_work || obs.active_workers == 0 {
            self.last_eval_at = now;
            return self.snapshot();
        }

        // Atualiza o melhor goodput observado na concorrência atual quando estável
        if self.ewma_fast_bps > self.best_goodput_bps {
            self.best_goodput_bps = self.ewma_fast_bps;
            self.best_concurrency = self.current_concurrency;
        }

        // 4. Máquina de estados do controlador
        match self.phase {
            ControllerPhase::Recovering => {
                if now >= self.cooldown_until {
                    self.phase = ControllerPhase::Holding;
                    self.phase_started_at = now;
                    self.reference_goodput_bps = self.ewma_fast_bps;
                }
            }
            ControllerPhase::Warmup => {
                if now.duration_since(self.phase_started_at) >= self.cfg.probe_window {
                    self.reference_goodput_bps = self.ewma_fast_bps;
                    self.best_goodput_bps = self.ewma_fast_bps;
                    self.best_concurrency = self.current_concurrency;
                    if self.current_concurrency < self.cfg.max_concurrency && !latency_inflated {
                        self.start_probe(now);
                    } else {
                        self.phase = ControllerPhase::Holding;
                        self.phase_started_at = now;
                        self.cooldown_until = now + self.cfg.hold_cooldown;
                    }
                }
            }
            ControllerPhase::Probing => {
                let reached_target = obs.active_workers + 1 >= self.current_concurrency;
                if reached_target && obs.goodput_bps.is_finite() && obs.goodput_bps >= 0.0 {
                    self.probe_goodput_sum += obs.goodput_bps;
                    self.probe_goodput_samples = self.probe_goodput_samples.saturating_add(1);
                }
                if reached_target
                    && now.duration_since(self.phase_started_at) >= self.cfg.probe_window
                {
                    let probe_rate = if self.probe_goodput_samples > 0 {
                        self.probe_goodput_sum / f64::from(self.probe_goodput_samples)
                    } else {
                        self.ewma_fast_bps
                    };
                    let ref_rate = self.reference_goodput_bps.max(1.0);
                    let gain = (probe_rate - self.reference_goodput_bps) / ref_rate;
                    if gain >= self.cfg.min_gain_ratio && !latency_inflated {
                        // Ganho comprovado acima do ruído! Mantém e atualiza referência.
                        self.rejected_probes = 0;
                        self.saturated = false;
                        self.reference_goodput_bps = probe_rate;
                        if probe_rate > self.best_goodput_bps {
                            self.best_goodput_bps = probe_rate;
                            self.best_concurrency = self.current_concurrency;
                        }
                        if self.current_concurrency < self.cfg.max_concurrency {
                            self.start_probe(now);
                        } else {
                            self.saturated = true;
                            self.phase = ControllerPhase::Holding;
                            self.phase_started_at = now;
                            self.cooldown_until = now + self.cfg.hold_cooldown;
                        }
                    } else {
                        // Sem ganho suficiente ou regressão: volta ao menor N eficiente!
                        self.current_concurrency = self.previous_concurrency;
                        self.saturated = true;
                        self.rejected_probes = self.rejected_probes.saturating_add(1);
                        self.phase = ControllerPhase::Holding;
                        self.phase_started_at = now;
                        let backoff_mult = self.rejected_probes.min(4);
                        self.cooldown_until = now + self.cfg.hold_cooldown * backoff_mult;
                    }
                }
            }
            ControllerPhase::Holding => {
                // Reavalia se passou o cooldown ou se a rede mudou significativamente (>20% de queda/alta)
                let significant_shift = self.reference_goodput_bps > 0.0
                    && ((self.ewma_fast_bps - self.reference_goodput_bps).abs()
                        / self.reference_goodput_bps)
                        > 0.20;
                if now >= self.cooldown_until || significant_shift {
                    self.reference_goodput_bps = self.ewma_fast_bps;
                    if latency_inflated && self.current_concurrency > self.cfg.min_concurrency {
                        self.current_concurrency =
                            (self.current_concurrency - 1).max(self.cfg.min_concurrency);
                        self.cooldown_until = now + self.cfg.hold_cooldown;
                    } else if self.current_concurrency < self.cfg.max_concurrency
                        && !latency_inflated
                    {
                        self.start_probe(now);
                    } else {
                        self.cooldown_until = now + self.cfg.hold_cooldown;
                    }
                }
            }
        }

        // Atualiza chunk alvo fora de uma sonda de concorrência (evita confundir duas variáveis)
        if self.phase != ControllerPhase::Probing {
            self.update_chunk_size(obs.active_workers.max(1));
        }

        self.last_eval_at = now;
        self.snapshot()
    }

    fn start_probe(&mut self, now: Instant) {
        self.previous_concurrency = self.current_concurrency;
        self.probe_goodput_sum = 0.0;
        self.probe_goodput_samples = 0;
        let step = if self.rejected_probes == 0 && self.current_concurrency >= 4 {
            // Rampa inicial ágil (estilo slow-start) antes da primeira saturação
            4
        } else if self.current_concurrency < 12 {
            2
        } else {
            4
        };
        self.current_concurrency =
            (self.current_concurrency + step).min(self.cfg.max_concurrency);
        self.phase = ControllerPhase::Probing;
        self.phase_started_at = now;
    }

    fn update_chunk_size(&mut self, active_workers: usize) {
        if self.ewma_fast_bps <= 0.0 {
            return;
        }
        let per_worker_bps = self.ewma_fast_bps / active_workers.max(1) as f64;
        // Duração alvo de 3s em rede estável; 1.5s sob instabilidade para limitar retransmissão
        let target_secs = if self.recent_instability > 0 {
            1.5
        } else {
            3.0
        };
        let ideal = (per_worker_bps * target_secs) as u64;
        self.current_chunk_bytes =
            align_chunk_bytes(ideal, self.cfg.min_chunk_bytes, self.cfg.max_chunk_bytes);
    }

    fn snapshot(&self) -> ControlDecision {
        ControlDecision {
            target_concurrency: self.current_concurrency,
            recommended_chunk_bytes: self.current_chunk_bytes,
            phase: self.phase,
            saturated: self.saturated,
            ewma_fast_bps: self.ewma_fast_bps,
            ewma_slow_bps: self.ewma_slow_bps,
        }
    }
}

/// Alinha o tamanho de bloco para potência de 2 (sempre múltiplo de 256 KiB do Google Drive).
pub fn align_chunk_bytes(target: u64, min_bytes: u64, max_bytes: u64) -> u64 {
    let clamped = target.clamp(min_bytes.max(KIB_256), max_bytes.max(min_bytes.max(KIB_256)));
    let mut pow = min_bytes.max(KIB_256);
    // Garantir alinhamento inicial a potência de 2 >= 256 KiB
    pow = pow.next_power_of_two();
    while pow.saturating_mul(2) <= clamped {
        pow = pow.saturating_mul(2);
    }
    pow.clamp(min_bytes.max(KIB_256), max_bytes.max(KIB_256))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedProfile {
    pub best_concurrency: usize,
    pub best_chunk_bytes: u64,
    pub best_goodput_bps: f64,
    pub updated_unix_secs: u64,
    pub sample_count: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedProfileStore {
    pub version: u32,
    pub profiles: HashMap<String, LearnedProfile>,
}

const PROFILE_TTL_SECS: u64 = 7 * 24 * 3600;

impl LearnedProfileStore {
    pub fn key(direction: TransferDirection, workload: WorkloadKind, mode: PerformanceMode) -> String {
        format!("{direction:?}:{workload:?}:{mode:?}")
    }

    pub fn default_path() -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            std::env::var_os("HOME").map(|h| {
                PathBuf::from(h)
                    .join("Library/Application Support/com.rive.transfer/adaptive-profiles.json")
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
                .map(|base| base.join("com.rive.transfer/adaptive-profiles.json"))
        }
    }

    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self {
                version: 1,
                profiles: HashMap::new(),
            };
        };
        let Ok(mut store) = serde_json::from_str::<Self>(&raw) else {
            return Self {
                version: 1,
                profiles: HashMap::new(),
            };
        };
        let now = now_unix_secs();
        store
            .profiles
            .retain(|_, p| now.saturating_sub(p.updated_unix_secs) <= PROFILE_TTL_SECS);
        store
    }

    pub fn lookup(
        &self,
        direction: TransferDirection,
        workload: WorkloadKind,
        mode: PerformanceMode,
    ) -> Option<&LearnedProfile> {
        let k = Self::key(direction, workload, mode);
        let p = self.profiles.get(&k)?;
        if now_unix_secs().saturating_sub(p.updated_unix_secs) <= PROFILE_TTL_SECS {
            Some(p)
        } else {
            None
        }
    }

    pub fn record(
        &mut self,
        direction: TransferDirection,
        workload: WorkloadKind,
        mode: PerformanceMode,
        concurrency: usize,
        chunk_bytes: u64,
        goodput_bps: f64,
    ) {
        if !goodput_bps.is_finite() || goodput_bps <= 0.0 || concurrency == 0 {
            return;
        }
        let k = Self::key(direction, workload, mode);
        let now = now_unix_secs();
        self.version = 1;
        match self.profiles.get_mut(&k) {
            Some(existing) => {
                // Média ponderada conservadora para não fixar um único pico anômalo
                existing.best_goodput_bps = 0.65 * existing.best_goodput_bps + 0.35 * goodput_bps;
                if goodput_bps >= existing.best_goodput_bps * 0.95 {
                    existing.best_concurrency = concurrency;
                    existing.best_chunk_bytes = chunk_bytes;
                }
                existing.updated_unix_secs = now;
                existing.sample_count = existing.sample_count.saturating_add(1);
            }
            None => {
                self.profiles.insert(
                    k,
                    LearnedProfile {
                        best_concurrency: concurrency,
                        best_chunk_bytes: chunk_bytes,
                        best_goodput_bps: goodput_bps,
                        updated_unix_secs: now,
                        sample_count: 1,
                    },
                );
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Falha ao criar diretório: {e}"))?;
        }
        let data = serde_json::to_vec_pretty(self)
            .map_err(|e| format!("Falha ao serializar perfis adaptativos: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, data).map_err(|e| format!("Falha ao salvar perfil adaptativo: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| format!("Falha ao persistir perfil adaptativo: {e}"))
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hill_climbing_scales_up_on_gain_and_reverts_on_saturation() {
        let mut cfg = AdaptiveConfig::default_for(
            TransferDirection::Download,
            WorkloadKind::SingleLarge,
            PerformanceMode::Automatic,
            256 * MIB,
        );
        cfg.initial_concurrency = 4;
        cfg.probe_window = Duration::from_secs(2);
        let mut ctrl = AdaptiveController::new(cfg);
        let t0 = Instant::now();

        // Warmup com 4 workers a 20 MB/s
        ctrl.observe_at(
            Observation {
                dt: Duration::from_secs(1),
                goodput_bps: 20_000_000.0,
                active_workers: 4,
                sample_ttfb_ms: Some(40.0),
                rate_limit_hits: 0,
                transient_errors: 0,
                memory_utilization: 0.2,
                has_pending_work: true,
            },
            t0 + Duration::from_secs(1),
        );
        // Fim do warmup -> dispara sonda slow-start para 8 workers
        let d1 = ctrl.observe_at(
            Observation {
                dt: Duration::from_secs(2),
                goodput_bps: 20_000_000.0,
                active_workers: 4,
                sample_ttfb_ms: Some(40.0),
                rate_limit_hits: 0,
                transient_errors: 0,
                memory_utilization: 0.2,
                has_pending_work: true,
            },
            t0 + Duration::from_secs(3),
        );
        assert_eq!(d1.target_concurrency, 8);
        assert_eq!(d1.phase, ControllerPhase::Probing);

        // Sonda de 8 workers entrega 30 MB/s (+50% de ganho!) -> aceita e sonda 12
        ctrl.observe_at(
            Observation {
                dt: Duration::from_secs(1),
                goodput_bps: 30_000_000.0,
                active_workers: 8,
                sample_ttfb_ms: Some(42.0),
                rate_limit_hits: 0,
                transient_errors: 0,
                memory_utilization: 0.3,
                has_pending_work: true,
            },
            t0 + Duration::from_secs(4),
        );
        let d2 = ctrl.observe_at(
            Observation {
                dt: Duration::from_secs(2),
                goodput_bps: 30_000_000.0,
                active_workers: 8,
                sample_ttfb_ms: Some(42.0),
                rate_limit_hits: 0,
                transient_errors: 0,
                memory_utilization: 0.3,
                has_pending_work: true,
            },
            t0 + Duration::from_secs(6),
        );
        assert_eq!(d2.target_concurrency, 12);

        // Sonda de 12 workers não melhora (continua ~29.5 MB/s) -> reverte para 8 e marca saturado!
        let d3 = ctrl.observe_at(
            Observation {
                dt: Duration::from_secs(3),
                goodput_bps: 29_500_000.0,
                active_workers: 12,
                sample_ttfb_ms: Some(48.0),
                rate_limit_hits: 0,
                transient_errors: 0,
                memory_utilization: 0.35,
                has_pending_work: true,
            },
            t0 + Duration::from_secs(9),
        );
        assert_eq!(d3.target_concurrency, 8);
        assert!(d3.saturated);
        assert_eq!(d3.phase, ControllerPhase::Holding);
    }

    #[test]
    fn aimd_backs_off_immediately_on_rate_limit_and_memory_pressure() {
        let mut cfg = AdaptiveConfig::default_for(
            TransferDirection::Download,
            WorkloadKind::SingleLarge,
            PerformanceMode::MaxPerformance,
            256 * MIB,
        );
        cfg.initial_concurrency = 10;
        let mut ctrl = AdaptiveController::new(cfg);
        let t0 = Instant::now();

        let d1 = ctrl.observe_at(
            Observation {
                dt: Duration::from_secs(1),
                goodput_bps: 15_000_000.0,
                active_workers: 10,
                sample_ttfb_ms: Some(50.0),
                rate_limit_hits: 1,
                transient_errors: 0,
                memory_utilization: 0.3,
                has_pending_work: true,
            },
            t0 + Duration::from_secs(1),
        );
        assert_eq!(d1.target_concurrency, 6);
        assert_eq!(d1.phase, ControllerPhase::Recovering);

        let d2 = ctrl.observe_at(
            Observation {
                dt: Duration::from_secs(1),
                goodput_bps: 12_000_000.0,
                active_workers: 6,
                sample_ttfb_ms: Some(50.0),
                rate_limit_hits: 0,
                transient_errors: 0,
                memory_utilization: 0.92,
                has_pending_work: true,
            },
            t0 + Duration::from_secs(2),
        );
        assert_eq!(d2.target_concurrency, 4);
    }

    #[test]
    fn chunk_alignment_is_power_of_two_and_multiple_of_256k() {
        for target in [100_000, 3 * MIB, 15 * MIB, 45 * MIB, 200 * MIB] {
            let aligned = align_chunk_bytes(target, 4 * MIB, 128 * MIB);
            assert!(aligned.is_power_of_two());
            assert_eq!(aligned % KIB_256, 0);
            assert!((4 * MIB..=128 * MIB).contains(&aligned));
        }
    }

    #[test]
    fn learned_profile_store_persists_without_sensitive_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profiles.json");
        let mut store = LearnedProfileStore::default();
        store.record(
            TransferDirection::Download,
            WorkloadKind::SingleLarge,
            PerformanceMode::Automatic,
            12,
            16 * MIB,
            45_000_000.0,
        );
        store.save(&path).unwrap();
        let loaded = LearnedProfileStore::load(&path);
        let p = loaded
            .lookup(
                TransferDirection::Download,
                WorkloadKind::SingleLarge,
                PerformanceMode::Automatic,
            )
            .unwrap();
        assert_eq!(p.best_concurrency, 12);
        assert_eq!(p.best_chunk_bytes, 16 * MIB);
    }
}
