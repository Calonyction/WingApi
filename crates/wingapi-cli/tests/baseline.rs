use serde_json::{Value, json};
use std::process::Command;

#[test]
fn verify_and_probe_match_app() {
    let cli = env!("CARGO_BIN_EXE_wingapi");
    let result = Command::new(cli).arg("verify").output().unwrap();
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["operations"], json!(wingapi_app::verify().unwrap()));

    let result = Command::new(cli)
        .args(["probe", "/lab/echo"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    let reference = wingapi_app::run("/lab/echo").unwrap();
    assert_eq!(report["status"], reference.status);
    assert_eq!(report["bytes"], reference.bytes);

    let result = Command::new(cli)
        .args(["probe", "https://example.invalid"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
}
