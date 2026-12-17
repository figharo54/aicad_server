#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn tauri_config_is_valid() {
        let config_str = include_str!("../tauri.conf.json");
        let config: serde_json::Value =
            serde_json::from_str(config_str).expect("tauri.conf.json must be valid JSON");
        assert!(config["productName"].is_string(), "productName must be set");
        assert!(
            config["app"]["windows"].is_array(),
            "app.windows must be an array"
        );
    }
}
