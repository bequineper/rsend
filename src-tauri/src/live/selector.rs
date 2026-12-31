//! Arquitetura Híbrida e Engine Selector (Seção 15).
//!
//! Escolhe o motor mais rápido e seguro para cada operação:
//! - Download individual grande (>= 16 MiB) no Google Drive: Motor Nativo Rust (HTTP Range paralelo +
//!   dynamic tail splitting + retomada multi-stream), com fallback automático para `rclone` otimizado;
//! - Upload individual grande (>= 16 MiB) no Google Drive: Motor Nativo Rust (double-buffering +
//!   SHA-256 inline de passagem única + recuperação 308/410), com fallback automático para `rclone` otimizado;
//! - Pastas, lotes de muitos arquivos pequenos, clonagem Drive→Drive e remotes não-Drive:
//!   `rclone` otimizado (ou padrão quando explicitamente selecionado para comparação).

use super::adaptive::{TransferDirection, WorkloadKind};
use super::native_download::HttpProtocol;
use super::resource::{PerformanceMode, SystemMemoryInfo, safe_payload_budget_bytes};
use serde::{Deserialize, Serialize};

const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    #[default]
    Auto,
    NativeRust,
    RcloneOptimized,
    RcloneLegacy,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelectionContext {
    pub direction: TransferDirection,
    pub is_google_drive: bool,
    pub is_single_file: bool,
    pub file_count: usize,
    pub total_bytes: u64,
    pub resume_enabled: bool,
    pub mode: PerformanceMode,
    pub preferred_engine: EngineKind,
    pub protocol: HttpProtocol,
    pub custom_memory_mib: Option<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnginePlan {
    pub primary: EngineKind,
    pub fallback: Option<EngineKind>,
    pub workload: WorkloadKind,
    pub protocol: HttpProtocol,
    pub payload_budget_bytes: u64,
    pub reason: String,
}

pub fn select_engine(ctx: &SelectionContext, mem: SystemMemoryInfo) -> EnginePlan {
    let workload = if ctx.is_single_file && ctx.total_bytes >= 16 * MIB {
        WorkloadKind::SingleLarge
    } else if ctx.file_count >= 8 && ctx.total_bytes / ctx.file_count.max(1) as u64 <= 16 * MIB {
        WorkloadKind::SmallBatch
    } else {
        WorkloadKind::MixedBatch
    };

    let payload_budget_bytes =
        safe_payload_budget_bytes(mem, ctx.mode, ctx.custom_memory_mib);

    // Escolha explícita do usuário (ex.: Performance Lab ou modo Personalizado)
    if ctx.preferred_engine != EngineKind::Auto {
        let can_native = ctx.is_google_drive && ctx.is_single_file;
        let primary = if ctx.preferred_engine == EngineKind::NativeRust && !can_native {
            EngineKind::RcloneOptimized
        } else {
            ctx.preferred_engine
        };
        let fallback = if primary == EngineKind::NativeRust {
            Some(EngineKind::RcloneOptimized)
        } else {
            None
        };
        return EnginePlan {
            primary,
            fallback,
            workload,
            protocol: ctx.protocol,
            payload_budget_bytes,
            reason: format!("Motor selecionado explicitamente ({primary:?})."),
        };
    }

    // Seleção automática baseada em evidências empíricas e segurança operacional
    if !ctx.is_google_drive {
        return EnginePlan {
            primary: EngineKind::RcloneOptimized,
            fallback: None,
            workload,
            protocol: HttpProtocol::Http1Only,
            payload_budget_bytes,
            reason: "Destino/origem não é Google Drive: rclone otimizado cobre o backend com segurança."
                .into(),
        };
    }

    if ctx.is_single_file && ctx.total_bytes >= 16 * MIB {
        let reason = match ctx.direction {
            TransferDirection::Download => {
                "Arquivo grande no Drive: motor nativo Rust usa Range paralelo, dynamic tail splitting e retomada multi-stream (substituindo o cat single-stream)."
            }
            TransferDirection::Upload => {
                "Arquivo grande no Drive: motor nativo Rust usa double-buffering e SHA-256 inline de passagem única com recuperação 308."
            }
        };
        return EnginePlan {
            primary: EngineKind::NativeRust,
            fallback: Some(EngineKind::RcloneOptimized),
            workload,
            // HTTP/1.1 é o padrão comprovado mais rápido/estável no Google Drive
            protocol: HttpProtocol::Http1Only,
            payload_budget_bytes,
            reason: reason.into(),
        };
    }

    EnginePlan {
        primary: EngineKind::RcloneOptimized,
        fallback: Some(EngineKind::RcloneLegacy),
        workload,
        protocol: HttpProtocol::Http1Only,
        payload_budget_bytes,
        reason: "Lote de múltiplos arquivos/pastas ou arquivo pequeno: rclone otimizado com pacer ajustado e mmap maximiza concorrência entre arquivos."
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_native_for_large_single_drive_files_and_rclone_for_batches() {
        let mem = SystemMemoryInfo::default();
        let single_dl = SelectionContext {
            direction: TransferDirection::Download,
            is_google_drive: true,
            is_single_file: true,
            file_count: 1,
            total_bytes: 500 * MIB,
            resume_enabled: true,
            mode: PerformanceMode::Automatic,
            preferred_engine: EngineKind::Auto,
            protocol: HttpProtocol::Http1Only,
            custom_memory_mib: None,
        };
        let plan_dl = select_engine(&single_dl, mem);
        assert_eq!(plan_dl.primary, EngineKind::NativeRust);
        assert_eq!(plan_dl.fallback, Some(EngineKind::RcloneOptimized));
        assert_eq!(plan_dl.workload, WorkloadKind::SingleLarge);

        let batch = SelectionContext {
            is_single_file: false,
            file_count: 64,
            total_bytes: 256 * MIB,
            ..single_dl
        };
        let plan_batch = select_engine(&batch, mem);
        assert_eq!(plan_batch.primary, EngineKind::RcloneOptimized);
        assert_eq!(plan_batch.workload, WorkloadKind::SmallBatch);
    }
}
