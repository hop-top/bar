//! OpenCode v2 TUI adapter.

use super::{
    count_at, num_at, opt_bool_at, pos_usize_at, quota_windows, running_subagents, str_at, Harness,
    HarnessId,
};
use crate::session::Session;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct OpencodeHarness;

pub static OPENCODE: OpencodeHarness = OpencodeHarness;

const CONFIG_FILES: &[&str] = &["opencode.conf", "bar.conf"];

/// OpenCode config dir: `OPENCODE_CONFIG_DIR`, else `$XDG_CONFIG_HOME/opencode`,
/// else `~/.config/opencode`.
pub fn config_dir() -> Option<PathBuf> {
    let abs = |p: PathBuf| p.is_absolute().then_some(p);
    if let Some(d) = std::env::var_os("OPENCODE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return abs(PathBuf::from(d));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        if let Some(base) = abs(PathBuf::from(xdg)) {
            return Some(base.join("opencode"));
        }
    }
    Some(
        abs(crate::platform::home()?)?
            .join(".config")
            .join("opencode"),
    )
}

/// Plugin file written beside `cli.json`: `<dir>/plugins/bar.tsx`.
pub fn plugin_path(cli_json: &Path) -> PathBuf {
    cli_json
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("plugins")
        .join("bar.tsx")
}

impl Harness for OpencodeHarness {
    fn id(&self) -> HarnessId {
        HarnessId::OpenCode
    }

    fn name(&self) -> &'static str {
        "opencode"
    }

    fn config_files(&self) -> &'static [&'static str] {
        CONFIG_FILES
    }

    fn api_key_env(&self) -> &'static str {
        "OPENCODE_API_KEY"
    }

    fn matches(&self, v: &Value) -> bool {
        v.get("product").and_then(Value::as_str) == Some("opencode")
    }

    fn enrich(&self, v: &Value, s: &mut Session) {
        s.effort = str_at(v, &["model", "variant"]).unwrap_or_default();
        s.name = str_at(v, &["title"]).unwrap_or_default();
        s.email = str_at(v, &["email"]).unwrap_or_default();
        s.cost_usd = num_at(v, &["cost", "total_usd"]);
        s.duration_ms = num_at(v, &["cost", "total_duration_ms"]);
        s.lines_added = count_at(v, &["cost", "total_lines_added"]);
        s.lines_removed = count_at(v, &["cost", "total_lines_removed"]);
        s.total_input_tokens =
            num_at(v, &["context_window", "total_input_tokens"]).map(|n| n as u64);
        s.total_output_tokens =
            num_at(v, &["context_window", "total_output_tokens"]).map(|n| n as u64);
        s.terminal_width = pos_usize_at(v, &["terminal_width"]);
        s.sandbox_enabled = opt_bool_at(v, &["sandbox", "enabled"]);
        s.running_agents = running_subagents(v);
        s.usage_windows = quota_windows(v);
    }

    fn user_settings_path(&self) -> Option<PathBuf> {
        config_dir().map(|d| d.join("cli.json"))
    }
}
