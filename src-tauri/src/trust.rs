//! Trust Injection Bootstrapper (ported from electron/main.ts).
//!
//! Checks asynchronously whether the developer certificate is present in the
//! machine root store; if not — and a .pfx is shipped alongside the app —
//! requests elevation once to install it. Unlike the Electron original this
//! never blocks the main process (no execSync) and hides the PowerShell
//! console window.
//!
//! NOTE: the .pfx is not part of the repository (*.pfx is gitignored), so on
//! a stock build this module is a no-op until a cert is placed in the
//! resource dir. Auto-installing a root certificate is a security-sensitive
//! pattern — see BUGS.md.

use tauri::Manager;

const CERT_FILE: &str = "Meet_Mistry_cert.pfx";
const CERT_CN: &str = "Meet Mistry";

pub fn spawn_trust_check(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        #[cfg(windows)]
        {
            if let Err(e) = check_and_inject(&app) {
                eprintln!("Trust injection check failed: {e}");
            }
        }
        #[cfg(not(windows))]
        {
            let _ = app;
        }
    });
}

#[cfg(windows)]
fn check_and_inject(app: &tauri::AppHandle) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    // CREATE_NO_WINDOW — don't flash a console on every launch
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let check_cmd = format!(
        "if(Get-ChildItem -Path Cert:\\LocalMachine\\Root | Where-Object {{ $_.Subject -like '*CN={CERT_CN}*' }}) {{ exit 0 }} else {{ exit 1 }}"
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-Command", &check_cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        return Ok(()); // cert already trusted
    }

    // Locate the .pfx: resource dir first, then the executable's directory
    let mut candidates: Vec<std::path::PathBuf> = vec![];
    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join(CERT_FILE));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(CERT_FILE));
        }
    }
    let Some(cert) = candidates.iter().find(|p| p.exists()) else {
        return Ok(()); // no cert shipped — nothing to do
    };

    let p = cert.to_string_lossy();
    // Elevate once and install into Root + TrustedPublisher (same as before,
    // but awaited on this background thread instead of blocking main).
    let elevate = format!(
        "Start-Process powershell -ArgumentList '-ExecutionPolicy Bypass -Command \"certutil -addstore -f Root ''{p}''; certutil -addstore -f TrustedPublisher ''{p}''\"' -Verb RunAs -Wait"
    );
    Command::new("powershell")
        .args(["-NoProfile", "-Command", &elevate])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(windows))]
fn _unused(_: &tauri::AppHandle) {}
