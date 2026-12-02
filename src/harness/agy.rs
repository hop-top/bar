//! Antigravity CLI (`agy`) adapter.

use super::{bool_at, num_at, opt_bool_at, str_at, Harness, HarnessId};
use crate::session::{Session, UsageWindow};
use crate::style::sanitize;
use serde_json::Value;
use std::path::PathBuf;

pub struct AgyHarness;

pub static AGY: AgyHarness = AgyHarness;

const CONFIG_FILES: &[&str] = &["agy.conf", "bar.conf"];
const DAY: i64 = 86_400;

/// True when `model` already ends with `(<level>)` (case-insensitive), as
/// Antigravity display names do (e.g. `Gemini 4 Neon (High)`).
fn model_has_effort(model: &str, level: &str) -> bool {
    let suffix = format!("({level})");
    let m = model.trim_end();
    m.len() >= suffix.len()
        && m.is_char_boundary(m.len() - suffix.len())
        && m[m.len() - suffix.len()..].eq_ignore_ascii_case(&suffix)
}

fn pos_usize_at(v: &Value, path: &[&str]) -> Option<usize> {
    let n = path.iter().try_fold(v, |v, k| v.get(k))?.as_u64()?;
    usize::try_from(n).ok().filter(|&n| n > 0)
}

fn running_subagents(v: &Value) -> Vec<String> {
    let Some(arr) = v.get("subagents").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter(|e| e.get("status").and_then(Value::as_str) == Some("running"))
        .take(64)
        .map(|e| {
            let raw = str_at(e, &["role"])
                .or_else(|| str_at(e, &["name"]))
                .unwrap_or_default();
            sanitize(&raw).trim().to_owned()
        })
        .collect()
}

/// Period length (seconds) inferred from a quota bucket id and remaining time.
fn quota_period(id: &str, secs: Option<i64>) -> i64 {
    let low = id.to_ascii_lowercase();
    if low.contains("weekly") || low.contains("7d") {
        return 7 * DAY;
    }
    if low.contains("daily") || low.contains("24h") || low.contains("1d") {
        return DAY;
    }
    if low.contains("5h") {
        return 5 * 3600;
    }
    match secs {
        Some(s) if s <= 5 * 3600 => 5 * 3600,
        Some(s) if s <= DAY => DAY,
        _ => 7 * DAY,
    }
}

fn quota_windows(v: &Value) -> Vec<UsageWindow> {
    let Some(map) = v.get("quota").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut entries: Vec<(&String, &Value)> = map.iter().collect();
    entries.sort_by_key(|(k, _)| *k);
    entries
        .into_iter()
        .filter_map(|(id, b)| {
            if !b.is_object() || bool_at(b, &["disabled"]) {
                return None;
            }
            let frac = num_at(b, &["remaining_fraction"]).filter(|f| *f <= 1.0)?;
            let resets_at = b
                .get("reset_time")
                .and_then(Value::as_str)
                .and_then(crate::tz::rfc3339);
            let reset_in_seconds = b
                .get("reset_in_seconds")
                .and_then(Value::as_i64)
                .filter(|s| *s > 0);
            if resets_at.is_none() && reset_in_seconds.is_none() {
                return None;
            }
            let period = quota_period(id, reset_in_seconds);
            let key = if period > DAY { "7d" } else { "5h" };
            Some(UsageWindow {
                key,
                used_percentage: ((1.0 - frac) * 100.0).clamp(0.0, 100.0),
                resets_at,
                reset_in_seconds,
                period,
            })
        })
        .collect()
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
