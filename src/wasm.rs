use super::{Mode, run};
use extism_pdk::*;
use serde_json::{Value, json};
use std::path::Path;

#[host_fn]
unsafe extern "ExtismHost" {
    fn print_msg(message: &str) -> ();
}
fn log(s: &str) {
    unsafe {
        let _ = print_msg(&format!("{s}\n"));
    }
}

const AUDIT: &str = "Audit only (no writes)";
const MISSING: &str = "Install missing images only";
const REPAIR: &str = "Install and repair (back up conflicting images)";
fn execute(mode: Mode) -> FnResult<String> {
    let stats = run(Path::new("pocket"), mode, log)?;
    if stats.errors > 0 {
        return Err(anyhow::anyhow!("{} image errors. See plugin log.", stats.errors).into());
    }
    Ok(json!("Exit").to_string())
}

#[plugin_fn]
pub fn start() -> FnResult<String> {
    // Explicit opt-in for unattended runs. Without a valid mode always ask.
    let setting = Path::new("pocket/Assets/arcade-import/auto.txt");
    if setting.is_file() && setting.metadata()?.len() < 64 {
        match std::fs::read_to_string(setting)?.trim() {
            "audit" => return execute(Mode::Audit),
            "missing" => return execute(Mode::Missing),
            "repair" => return execute(Mode::Repair),
            _ => log("Invalid auto.txt. Use audit, missing or repair."),
        }
    }
    Ok(json!({"Choice":{"name":"action","query":"Pocket Arcade Builder • Source folder: Assets/arcade-import","choices":[AUDIT,MISSING,REPAIR]}}).to_string())
}

#[plugin_fn]
pub fn handle_response(input: String) -> FnResult<String> {
    let m: Value = serde_json::from_str(&input)?;
    let answer = &m["Answer"];
    match (answer["name"].as_str(), answer["value"].as_str()) {
        (Some("action"), Some(AUDIT)) => execute(Mode::Audit),
        (Some("action"), Some(MISSING)) => execute(Mode::Missing),
        (Some("action"), Some(REPAIR)) => execute(Mode::Repair),
        _ => Ok(json!("Exit").to_string()),
    }
}
