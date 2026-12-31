mod conf;
mod country;
mod error;
mod gpt;
mod hardware;
mod pipeline;
mod privilege;
mod redact;
mod repo;
mod usb;
mod wifi;

pub use privilege::run_write_helper;

use country::{detect_country, DetectedCountry};
use hardware::{HardwareProfile, PROFILES};
use pipeline::{make_stick, MakeRequest, ProgressEvent};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};
use usb::{list_usb_drives, UsbDrive};

pub struct AppState {
    cancel: Mutex<Option<Arc<AtomicBool>>>,
}

#[tauri::command]
fn hardware_profiles() -> Vec<HardwareProfile> {
    PROFILES.to_vec()
}

#[tauri::command]
fn detect_wifi_country() -> DetectedCountry {
    detect_country()
}

#[tauri::command]
fn list_drives(min_bytes: u64, dry_run: bool) -> Result<Vec<UsbDrive>, error::AppError> {
    list_usb_drives(min_bytes, dry_run)
}

#[tauri::command]
fn host_info() -> serde_json::Value {
    serde_json::json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "canBuild": repo::can_build_here(),
        "repoRoot": repo::find_repo_root().ok().map(|p| p.display().to_string()),
    })
}

#[tauri::command]
fn cancel_make(state: State<AppState>) {
    if let Some(flag) = state.cancel.lock().unwrap().as_ref() {
        flag.store(true, Ordering::SeqCst);
    }
}

#[tauri::command]
fn start_make(app: AppHandle, state: State<AppState>, request: MakeRequest) -> Result<(), error::AppError> {
    let flag = Arc::new(AtomicBool::new(false));
    *state.cancel.lock().unwrap() = Some(flag.clone());
    let handle = app.clone();
    std::thread::spawn(move || {
        let result = make_stick(request, flag, |event: ProgressEvent| {
            let _ = handle.emit("make-progress", event);
        });
        if let Err(err) = result {
            let message = crate::redact::redact_patterns(&err.to_string());
            let _ = handle.emit(
                "make-progress",
                ProgressEvent {
                    stage: "error".into(),
                    percent: 0,
                    message: message.clone(),
                    log: Some(message.clone()),
                    done: true,
                    error: Some(message),
                },
            );
        }
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            cancel: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            hardware_profiles,
            detect_wifi_country,
            list_drives,
            host_info,
            start_make,
            cancel_make
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

// Re-exports used by integration tests.
pub use country::{
    country_from_locale, country_from_timezone, detect_from_hints, parse_iw_reg, parse_zone_tab,
    CountryHints,
};
pub use hardware::{build_args, profile_by_id};
pub use redact::{redact_patterns, redact_secrets};
pub use usb::{
    assert_safe_target, parse_diskutil_info_plist, parse_lsblk_json, parse_windows_disks_json,
    simulate_drives,
};
pub use wifi::{wifi_conf_lines, wpa_supplicant_conf};
