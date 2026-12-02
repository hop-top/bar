//! Claude Code adapter.

use super::{bool_at, count_at, num_at, str_at, Harness, HarnessId};
use crate::placeholders::{account, agents, modes};
use crate::session::{PromptCache, Session, SpendLimit, Window};
use crate::{click, settings};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct ClaudeHarness;

pub static CLAUDE: ClaudeHarness = ClaudeHarness;

const CONFIG_FILES: &[&str] = &["bar.conf"];

fn window(v: &Value, key: &str) -> Option<Window> {
    let w = v.get("rate_limits")?.get(key)?;
    Some(Window {
        used_percentage: w.get("used_percentage")?.as_f64()?,
        resets_at: w.get("resets_at")?.as_i64()?,
    })
}

fn spend_limit(v: &Value) -> Option<SpendLimit> {
    let l = v.get("rate_limits")?.get("spend_limit")?;
    Some(SpendLimit {
        period: l.get("period").and_then(Value::as_str).map(str::to_owned),
        resets_at: l.get("resets_at")?.as_i64()?,
        used_percentage: num_at(l, &["used_percentage"]),
        used_usd: num_at(l, &["used_usd"]),
        limit_usd: num_at(l, &["limit_usd"]),
    })
}

/// A cause name as shown: `a-z 0-9 _`, at most 40 bytes.
fn cause_name(s: &str) -> Option<String> {
    let ok = !s.is_empty()
        && s.len() <= 40
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    ok.then(|| s.to_string())
}

/// `"5m"`, `"1h"`, `"30s"` to seconds.
fn ttl_secs(s: &str) -> Option<i64> {
    let (n, unit) = s.split_at(s.len().checked_sub(1)?);
    let n: i64 = n.parse().ok().filter(|n| *n > 0)?;
    n.checked_mul(match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return None,
    })
}

fn prompt_cache(v: &Value) -> Option<PromptCache> {
    let p = v.get("prompt_cache").filter(|p| p.is_object())?;
    let n = |k: &str| num_at(p, &[k]).map(|n| n as u64);
    Some(PromptCache {
        warm: p.get("warm").and_then(Value::as_bool),
        ttl: p.get("ttl").and_then(Value::as_str).and_then(ttl_secs),
        expires_at: p.get("expires_at").and_then(Value::as_i64),
        misses: n("misses"),
        miss_causes: p.get("miss_causes").and_then(Value::as_object).map(|m| {
            m.iter()
                .filter_map(|(k, c)| Some((cause_name(k)?, c.as_u64()?)))
                .collect()
        }),
        last_miss: p
            .get("last_miss_cause")
            .and_then(|c| c.get("causes"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|c| cause_name(c.as_str()?)).collect())
            .unwrap_or_default(),
        recache_if_cold: n("recache_tokens_if_cold"),
    })
}

/// `modelSettings[<model id>].effortLevel`, then global `effortLevel`.
fn settings_effort(model_id: &str) -> Option<String> {
    let v = settings::user()?;
    let level = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    level(
        v.get("modelSettings")
            .and_then(|m| m.get(model_id))
            .and_then(|m| m.get("effortLevel")),
    )
    .or_else(|| level(v.get("effortLevel")))
}

impl Harness for ClaudeHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Claude
    }

    fn name(&self) -> &'static str {
        "claude"
    }

    fn config_files(&self) -> &'static [&'static str] {
        CONFIG_FILES
    }

    fn api_key_env(&self) -> &'static str {
        "ANTHROPIC_API_KEY"
    }

    fn matches(&self, _v: &Value) -> bool {
        true
    }

    fn enrich(&self, v: &Value, s: &mut Session) {
        s.effort = str_at(v, &["effort", "level"]).unwrap_or_default();
        s.name = str_at(v, &["session_name"]).unwrap_or_default();
        s.five_hour = window(v, "five_hour");
        s.seven_day = window(v, "seven_day");
        s.spend_limit = spend_limit(v);
        s.cost_usd = num_at(v, &["cost", "total_cost_usd"]);
        s.duration_ms = num_at(v, &["cost", "total_duration_ms"]);
        s.api_duration_ms = num_at(v, &["cost", "total_api_duration_ms"]);
        s.lines_added = count_at(v, &["cost", "total_lines_added"]);
        s.lines_removed = count_at(v, &["cost", "total_lines_removed"]);
        s.output_style = str_at(v, &["output_style", "name"]).unwrap_or_default();
        s.thinking = bool_at(v, &["thinking", "enabled"]);
        s.fast_mode = bool_at(v, &["fast_mode"]);
        s.prompt_cache = prompt_cache(v);
    }

    fn fallback_effort(&self, session: &Session) -> Option<String> {
        // a subagent row shows only the effort Claude Code sent for it
        session.task.is_none().then_some(())?;
        settings_effort(&session.model_id)
    }

    fn fallback_email(&self) -> Option<String> {
        account::email()
    }

    fn compact_settings(&self) -> Option<Value> {
        settings::user().cloned()
    }

    fn modes(&self, _session: &Session, project: &Path) -> [bool; 3] {
        modes::claude_states(settings::user(), project)
    }

    fn running_agents(&self, session: &Session, state: &Path, now: i64) -> Option<Vec<String>> {
        agents::hook_kinds(state, &session.session_id, now)
    }

    fn user_settings_path(&self) -> Option<PathBuf> {
        click::claude_dir().map(|d| d.join("settings.json"))
    }
}
