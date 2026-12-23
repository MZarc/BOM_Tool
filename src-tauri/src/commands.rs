//! Tauri commands — the Rust replacement for the Electron IPC handlers plus
//! the ported BOM/PnP engine entry points.

use crate::compare::{self, ComparisonOutput};
use crate::engine::{self, BomRow, ColumnMapping, ParseResult};
use crate::excel;
use crate::pnp::{self, PnpRow, ValidationResult};
use base64::Engine as _;
use serde::Serialize;
use serde_json::Value;

fn decode_payload(payload: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|e| format!("Invalid file payload: {e}"))
}

// ─── Workbook parsing ────────────────────────────────────────────────────────

#[tauri::command]
pub async fn wb_list_sheets(payload: String, filename: String) -> Result<Vec<String>, String> {
    let bytes = decode_payload(&payload)?;
    excel::list_sheets(&bytes, &filename)
}

#[tauri::command]
pub async fn wb_parse_bom(
    payload: String,
    filename: String,
    sheet_name: String,
) -> Result<ParseResult, String> {
    let bytes = decode_payload(&payload)?;
    excel::parse_workbook_sheet(&bytes, &filename, &sheet_name)
}

#[tauri::command]
pub async fn bom_apply_mapping(
    raw_data: Vec<Value>,
    mapping: ColumnMapping,
    header_row_idx: Option<i64>,
) -> Result<Vec<BomRow>, String> {
    Ok(engine::parse_bom_with_mapping(
        &raw_data,
        &mapping,
        header_row_idx.unwrap_or(0),
    ))
}

// ─── Analysis ────────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn bom_compare(
    ref_rows: Vec<BomRow>,
    target_rows: Vec<BomRow>,
) -> Result<ComparisonOutput, String> {
    Ok(compare::compare(&ref_rows, &target_rows))
}

#[tauri::command]
pub async fn pnp_parse_text(text: String) -> Result<Vec<PnpRow>, String> {
    Ok(pnp::parse_altium(&text))
}

#[tauri::command]
pub async fn pnp_audit(
    pnp_rows: Vec<PnpRow>,
    bom_rows: Vec<BomRow>,
) -> Result<Vec<ValidationResult>, String> {
    Ok(pnp::audit(&pnp_rows, &bom_rows))
}

// ─── Shell / window ──────────────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveResponse {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canceled: Option<bool>,
}

/// Mirrors the Electron `save-excel` handler: native save dialog + file write.
#[tauri::command]
pub async fn save_excel(
    _window: tauri::WebviewWindow,
    payload: String,
    filename: String,
) -> SaveResponse {
    let picked = rfd::AsyncFileDialog::new()
        .set_title("Save BOM File")
        .set_file_name(&filename)
        .add_filter("Excel Files", &["xlsx", "xls"])
        .add_filter("All Files", &["*"])
        .save_file()
        .await;

    match picked {
        Some(handle) => {
            let path = handle.path().to_path_buf();
            match decode_payload(&payload) {
                Ok(bytes) => match std::fs::write(&path, bytes) {
                    Ok(()) => SaveResponse {
                        success: true,
                        path: Some(path.to_string_lossy().into_owned()),
                        error: None,
                        canceled: None,
                    },
                    Err(e) => SaveResponse {
                        success: false,
                        path: None,
                        error: Some(e.to_string()),
                        canceled: None,
                    },
                },
                Err(e) => SaveResponse {
                    success: false,
                    path: None,
                    error: Some(e),
                    canceled: None,
                },
            }
        }
        // User canceled the dialog — same response shape as the Electron handler
        None => SaveResponse {
            success: false,
            path: None,
            error: None,
            canceled: Some(true),
        },
    }
}

/// Mirrors the Electron `open-url` handler, hardened with a scheme allowlist.
#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:"))
    {
        return Err(format!("Blocked URL scheme for: {url}"));
    }
    open::that(&url).map_err(|e| e.to_string())
}

/// Shows the window maximized once the frontend has painted (config starts
/// hidden to avoid a white flash — the Tauri equivalent of Electron's
/// ready-to-show). Explicitly maximizing here keeps startup maximized even when
/// the builder-level `maximized` flag is ignored by the window manager.
pub fn reveal_maximized(window: &tauri::WebviewWindow) {
    let _ = window.show();
    let _ = window.maximize();
    let _ = window.set_focus();
}

#[tauri::command]
pub fn show_main_window(window: tauri::WebviewWindow) {
    reveal_maximized(&window);
}

/// Browser-level page zoom. Used instead of CSS `zoom` so text is rasterized at
/// the scaled size and stays sharp on fractional/DIP displays.
#[tauri::command]
pub fn set_ui_scale(webview: tauri::Webview, scale: f64) -> Result<(), String> {
    webview
        .set_zoom(scale.clamp(0.25, 1.0))
        .map_err(|e| e.to_string())
}
