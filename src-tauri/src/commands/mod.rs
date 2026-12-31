use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub app_name: String,
    pub version: String,
    pub os: String,
    pub arch: String,
    pub demo_mode: bool,
    pub is_dev: bool,
    pub backend_status: String,
    pub timestamp_ms: u128,
}

#[tauri::command]
pub fn get_system_info() -> SystemInfo {
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    SystemInfo {
        app_name: "RSend".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        demo_mode: false,
        is_dev: cfg!(debug_assertions),
        backend_status: "online".to_string(),
        timestamp_ms,
    }
}

#[tauri::command]
pub fn ping_backend() -> String {
    "rsend-backend-ok".to_string()
}
