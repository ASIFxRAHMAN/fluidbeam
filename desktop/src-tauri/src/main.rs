#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[tauri::command]
fn get_status() -> String {
    format!(
        "Ready · core protocol v{} · port {}",
        fluidbeam_core::PROTOCOL_VERSION,
        fluidbeam_core::DEFAULT_PORT
    )
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![get_status])
        .run(tauri::generate_context!())
        .expect("error while running FluidBeam Desktop");
}
