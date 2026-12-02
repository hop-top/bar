//! Antigravity CLI (`agy`) adapter.

use super::{
    num_at, opt_bool_at, pos_usize_at, quota_windows, running_subagents, str_at, Harness, HarnessId,
};
use crate::session::Session;
use serde_json::Value;
use std::path::PathBuf;

pub struct AgyHarness;

pub static AGY: AgyHarness = AgyHarness;

const CONFIG_FILES: &[&str] = &["agy.conf", "bar.conf"];

/// True when `model` already ends with `(<level>)` (case-insensitive), as
/// Antigravity display names do (e.g. `Gemini 4 Neon (High)`).
fn model_has_effort(model: &str, level: &str) -> bool {
    let suffix = format!("({level})");
    let m = model.trim_end();
    m.len() >= suffix.len()
        && m.is_char_boundary(m.len() - suffix.len())
        && m[m.len() - suffix.len()..].eq_ignore_ascii_case(&suffix)
}

/// Antigravity CLI config dir: `AGY_CONFIG_DIR`, else `~/.gemini/antigravity-cli`.
pub fn config_dir() -> Option<PathBuf> {
    let abs = |p: PathBuf| p.is_absolute().then_some(p);
    match std::env::var_os("AGY_CONFIG_DIR").filter(|v| !v.is_empty()) {
        Some(d) => abs(PathBuf::from(d)),
        None => Some(
            abs(crate::platform::home()?)?
                .join(".gemini")
                .join("antigravity-cli"),
        ),
    }
}

impl Harness for AgyHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Antigravity
    }

    fn name(&self) -> &'static str {
        "agy"
    }

    fn config_files(&self) -> &'static [&'static str] {
        CONFIG_FILES
    }

    fn api_key_env(&self) -> &'static str {
        "GEMINI_API_KEY"
    }

    fn matches(&self, v: &Value) -> bool {
        v.get("product").and_then(Value::as_str) == Some("antigravity")
    }

    fn enrich(&self, v: &Value, s: &mut Session) {
        if s.session_id.is_empty() {
            s.session_id = str_at(v, &["conversation_id"]).unwrap_or_default();
        }
        if let Some(level) = str_at(v, &["model", "effort"]) {
            if !model_has_effort(&s.model, &level) {
                s.effort = level;
            }
        }
        s.name = str_at(v, &["conversation_title"]).unwrap_or_default();
        s.email = str_at(v, &["email"]).unwrap_or_default();
        s.cost_usd = num_at(v, &["cost", "total_usd"]);
        s.terminal_width = pos_usize_at(v, &["terminal_width"]);
        s.sandbox_enabled = opt_bool_at(v, &["sandbox", "enabled"]);
        s.running_agents = running_subagents(v);
        s.usage_windows = quota_windows(v);
    }

    fn user_settings_path(&self) -> Option<PathBuf> {
        config_dir().map(|d| d.join("settings.json"))
    }
}
