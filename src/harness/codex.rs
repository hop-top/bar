//! Codex MCP resource-read snapshot adapter.
use super::{num_at, str_at, Harness, HarnessId};
use crate::session::{Session, UsageWindow};
use serde_json::Value;
use std::path::PathBuf;

pub const STATE: &str = "com.openai/codex-statusline-state";
/// Private cache for this thread. Never interpret a thread id as a path.
pub fn state_dir(thread_id: &str) -> PathBuf {
    crate::click::state_dir()
        .join("codex")
        .join(crate::cache::hash_hex(thread_id))
}

pub struct CodexHarness;
pub static CODEX: CodexHarness = CodexHarness;

/// Use the metadata key as discriminator even for sparse snapshots.
pub fn snapshot(state: &Value) -> Session {
    let t = &state["thread"];
    let usage = &t["usage"];
    let context = &usage["context"];
    let model = &t["model"];
    let mut s = Session {
        harness: HarnessId::Codex,
        model: str_at(model, &["display_name"])
            .or_else(|| str_at(model, &["id"]))
            .unwrap_or_default(),
        model_id: str_at(model, &["id"]).unwrap_or_default(),
        effort: str_at(model, &["reasoning_level"]).unwrap_or_default(),
        fast_mode: model["service_tier"] == "fast" || model["service_tier"] == "priority",
        session_id: str_at(t, &["id"]).unwrap_or_default(),
        name: str_at(t, &["name"]).unwrap_or_default(),
        cwd: str_at(t, &["workspace", "cwd"]).unwrap_or_default(),
        context_used: num_at(context, &["used_percentage"]).filter(|n| *n <= 100.0),
        context_size: context["context_window_size"].as_u64().filter(|n| *n > 0),
        context_tokens: context["used_tokens"].as_u64(),
        total_input_tokens: usage["total"]["total_input_tokens"].as_u64(),
        total_output_tokens: usage["total"]["output_tokens"].as_u64(),
        cost_usd: num_at(usage, &["cost", "total_cost_usd"]),
        sandbox_enabled: match t["permissions"]["type"].as_str() {
            Some("managed") => Some(true),
            Some("disabled") => Some(false),
            _ => None,
        },
        version: str_at(state, &["app", "cli_version"]).unwrap_or_default(),
        ..Default::default()
    };
    if let Some(limits) = state["account"]["rate_limits"].as_array() {
        // Only account-wide Codex limits belong in the shared quota placeholders.
        for limit in limits.iter().filter(|v| v["limit_id"] == "codex") {
            for window in [&limit["primary_limit"], &limit["secondary_limit"]] {
                if let Some(w) = quota(window) {
                    s.usage_windows.push(w);
                }
            }
        }
    }
    s
}

fn quota(v: &Value) -> Option<UsageWindow> {
    let period = v["window_minutes"].as_i64()?.checked_mul(60)?;
    let key = match period {
        18000 => "5h",
        604800 => "7d",
        _ => return None,
    };
    Some(UsageWindow {
        key,
        period,
        used_percentage: num_at(v, &["used_percent"])?,
        resets_at: Some(v["resets_at"].as_i64().filter(|v| *v > 0)?),
        reset_in_seconds: None,
    })
}

impl Harness for CodexHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Codex
    }
    fn name(&self) -> &'static str {
        "codex"
    }
    fn config_files(&self) -> &'static [&'static str] {
        &["codex.conf", "bar.conf"]
    }
    fn api_key_env(&self) -> &'static str {
        "OPENAI_API_KEY"
    }
    fn matches(&self, v: &Value) -> bool {
        v[STATE].is_object()
    }
    fn enrich(&self, v: &Value, s: &mut Session) {
        *s = snapshot(&v[STATE]);
    }
    fn user_settings_path(&self) -> Option<PathBuf> {
        let dir = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| crate::platform::home().map(|p| p.join(".codex")))?;
        dir.is_absolute().then(|| dir.join("config.toml"))
    }
}
