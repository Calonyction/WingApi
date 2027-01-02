mod ai;
mod capture;
mod commands;
mod docs;
mod load;
mod mcp;
mod mock;
mod report;
mod protocol;
use serde_json::json;
use std::process::ExitCode;

fn main() -> ExitCode {
    wingapi_app::scripts::worker_entry();
    let mut format = String::new();
    match start(&mut format) {
        Ok(serde_json::Value::Null) => ExitCode::SUCCESS,
        Ok(mut value) => {
            if report::render(&mut std::io::stdout().lock(), &mut value, &format).is_err() {
                return ExitCode::FAILURE;
            }
            if value["valid"] == false {
                return ExitCode::from(2);
            }
            if let Some(code) = value["error"]["code"].as_str() {
                return ExitCode::from(match code {
                    "PERMISSION_DENIED" => 3,
                    "PROJECT_CHANGED" => 6,
                    _ => 2,
                });
            }
            if value.get("total").is_none()
                && value["assertions"]["failed"]
                    .as_u64()
                    .is_some_and(|n| n > 0)
            {
                return ExitCode::from(5);
            }
            if value["state"] == "failed" {
                return ExitCode::from(4);
            }
            if value["failures"].as_array().is_some_and(|a| !a.is_empty()) {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn start(format: &mut String) -> Result<serde_json::Value, String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("verify") => {
            Ok(json!({"sources":["Apifox","Postman","OpenAPI"],"operations":wingapi_app::verify()?}))
        }
        Some("probe") => {
            let r = wingapi_app::run(args.get(1).ok_or("缺少本机测试路径")?)?;
            Ok(
                json!({"status":r.status,"bytes":r.bytes,"preview_bytes":r.preview.len(),"first_us":r.first.as_micros(),"elapsed_us":r.elapsed.as_micros()}),
            )
        }
        _ => commands::run(args, format),
    }
}
