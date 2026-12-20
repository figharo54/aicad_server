//! Архитектурный барьер: проверяет граф зависимостей между внутренними крейтами.
//!
//! Правила:
//! - aicad-protocol не зависит от других внутренних крейтов.
//! - aicad-graph не зависит от aicad-kernel и aicad-server.
//! - aicad-kernel не зависит от aicad-server.

use std::collections::HashMap;
use std::process::Command;

fn workspace_graph() -> HashMap<String, Vec<String>> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .expect("failed to run cargo metadata");

    assert!(output.status.success(), "cargo metadata failed");

    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("invalid cargo metadata JSON");

    let members: Vec<String> = metadata["workspace_members"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .map(String::from)
        .collect();

    let mut graph = HashMap::new();
    for pkg in metadata["packages"].as_array().unwrap() {
        let name = pkg["name"].as_str().unwrap().to_string();
        // Проверяем только внутренние крейты (crates/*), не Tauri-обёртку.
        if !name.starts_with("aicad-") {
            continue;
        }
        if !members.iter().any(|m| m == &name) {
            continue;
        }
        let deps = pkg["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|d| d["name"].as_str().map(String::from))
            .filter(|d| d.starts_with("aicad-"))
            .collect();
        graph.insert(name, deps);
    }
    graph
}

#[test]
fn architectural_dependency_graph() {
    let graph = workspace_graph();

    let forbidden = |crate_name: &str, forbidden_deps: &[&str]| {
        if let Some(deps) = graph.get(crate_name) {
            for dep in forbidden_deps {
                assert!(
                    !deps.iter().any(|d| d == dep),
                    "{crate_name} must not depend on {dep}"
                );
            }
        }
    };

    forbidden(
        "aicad-protocol",
        &["aicad-graph", "aicad-kernel", "aicad-server"],
    );
    forbidden("aicad-graph", &["aicad-kernel", "aicad-server"]);
    forbidden("aicad-kernel", &["aicad-server"]);
}
