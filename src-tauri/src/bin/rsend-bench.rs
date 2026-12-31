//! CLI reproduzível de benchmark do RSend (`rsend-bench`).
//! Executa testes isolados usando apenas dados sintéticos e o simulador HTTP local / rclone local.
//!
//! Uso:
//!   cargo run --release --bin rsend-bench -- --suite quick [--json out.json] [--csv out.csv]
//!   cargo run --release --bin rsend-bench -- --suite full  [--json out.json] [--csv out.csv]

use rsend_lib::live::perf_lab::{LabRequest, LabSuite, export_report_csv, run_suite};
use std::env;
use std::fs;
use std::sync::{Arc, atomic::AtomicBool};

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut suite = LabSuite::Quick;
    let mut json_out: Option<String> = None;
    let mut csv_out: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--suite" if i + 1 < args.len() => {
                suite = match args[i + 1].as_str() {
                    "full" => LabSuite::Full,
                    "quick" => LabSuite::Quick,
                    other => {
                        eprintln!("Suíte desconhecida: {other}. Use 'quick' ou 'full'.");
                        std::process::exit(2);
                    }
                };
                i += 2;
            }
            "--json" if i + 1 < args.len() => {
                json_out = Some(args[i + 1].clone());
                i += 2;
            }
            "--csv" if i + 1 < args.len() => {
                csv_out = Some(args[i + 1].clone());
                i += 2;
            }
            "--help" | "-h" => {
                println!("rsend-bench — Benchmark reproduzível local do Project RSend");
                println!("Uso: rsend-bench [--suite quick|full] [--json arquivo.json] [--csv arquivo.csv]");
                return;
            }
            other => {
                eprintln!("Argumento não reconhecido: {other}");
                std::process::exit(2);
            }
        }
    }

    let req = LabRequest {
        suite,
        consent: true,
        custom_bandwidth_mbps: None,
        custom_per_stream_mbps: None,
        custom_rtt_ms: None,
        custom_size_mib: None,
        custom_streams: None,
        custom_chunk_mib: None,
        custom_protocol: None,
        custom_direction: None,
    };

    println!("=== RSend Performance Lab CLI (suite={suite:?}) ===");
    let report = match run_suite(req, Arc::new(AtomicBool::new(false)), |step, total, label, res| {
        if let Some(r) = res {
            println!(
                "[{step}/{total}] {} -> goodput={:.2} Mbps | percebido={:.2} Mbps | mediana={:.2} Mbps | util={} | mem={:.1} MiB | retries={} | ok={}",
                r.id,
                r.goodput_mbps,
                r.perceived_mbps,
                r.median_mbps,
                r.utilization_pct
                    .map(|u| format!("{u:.1}%"))
                    .unwrap_or_else(|| "-".into()),
                r.peak_memory_mib,
                r.retries,
                r.integrity_ok
            );
        } else {
            println!("[{step}/{total}] Executando: {label}…");
        }
    })
    .await
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Erro no benchmark: {e}");
            std::process::exit(1);
        }
    };

    println!("\nResumo: {}", report.summary);

    if let Some(path) = json_out {
        let content = serde_json::to_string_pretty(&report).unwrap();
        fs::write(&path, content).expect("falha ao salvar JSON");
        println!("Relatório JSON sanitizado salvo em: {path}");
    }
    if let Some(path) = csv_out {
        let content = export_report_csv(&report);
        fs::write(&path, content).expect("falha ao salvar CSV");
        println!("Relatório CSV sanitizado salvo em: {path}");
    }
}
