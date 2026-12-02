//! Parse statusLine JSON into the canonical [`Session`]. Fields common to
//! all host CLIs are parsed here; host-specific fields are enriched by the
//! detected [`crate::harness::Harness`] adapter.

use crate::harness::{self, num_at, str_at, Harness, HarnessId};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Window {
    pub used_percentage: f64,
    pub resets_at: i64,
}

/// Canonical rate-limit / quota window produced by a harness adapter.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UsageWindow {
    /// `"5h"` (short window, <= 24h) or `"7d"` (long/weekly window, > 24h).
    pub key: &'static str,
    pub used_percentage: f64,
    pub resets_at: Option<i64>,
    pub reset_in_seconds: Option<i64>,
    pub period: i64,
}

impl UsageWindow {
    /// Resolves `resets_at` against `now` when only `reset_in_seconds` was sent.
    pub fn resolve(&self, now: i64) -> Option<Window> {
        let resets_at = self
            .resets_at
            .or_else(|| self.reset_in_seconds.map(|s| now + s))?;
        Some(Window {
            used_percentage: self.used_percentage,
            resets_at,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpendLimit {
    /// `daily`, `weekly` or `monthly`; absent until Claude Code has read
    /// the dollar fields.
    pub period: Option<String>,
    pub resets_at: i64,
    /// `used_percentage`, when present.
    pub used_percentage: Option<f64>,
    /// `used_usd`, when present (Claude Code v2.1.284 and later).
    pub used_usd: Option<f64>,
    /// `limit_usd`, when present.
    pub limit_usd: Option<f64>,
}

/// `context_window.current_usage`: token counts of the last API call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CtxUsage {
    pub input: u64,
    pub cache_creation: u64,
    pub cache_read: u64,
}

/// `prompt_cache`: Claude Code's own prompt-cache statistics for the
/// main conversation (v2.1.251 and later; causes from v2.1.260).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PromptCache {
    /// `warm`: the cached prefix is within its lifetime.
    pub warm: Option<bool>,
    /// `ttl` (`"5m"`, `"1h"`), seconds.
    pub ttl: Option<i64>,
    /// `expires_at`, unix seconds; `None` while `null`.
    pub expires_at: Option<i64>,
    /// `misses`.
    pub misses: Option<u64>,
    /// `miss_causes`: diagnosed misses per cause; `None` when absent.
    pub miss_causes: Option<Vec<(String, u64)>>,
    /// `last_miss_cause.causes`; empty when `null` or absent.
    pub last_miss: Vec<String>,
    /// `recache_tokens_if_cold`; `None` while `null`.
    pub recache_if_cold: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Session {
    /// Which host CLI adapter produced this session.
    pub harness: HarnessId,
    pub cwd: String,
    /// `workspace.project_dir`: where the CLI was launched.
    pub project_dir: String,
    pub model: String,
    pub model_id: String,
    pub effort: String,
    pub session_id: String,
    /// Custom session name or generated title.
    pub name: String,
    pub transcript_path: String,
    /// Signed-in account email when supplied in the payload.
    pub email: String,
    /// Live terminal width when supplied in the payload.
    pub terminal_width: Option<usize>,
    /// Sandbox state when supplied in the payload.
    pub sandbox_enabled: Option<bool>,
    /// Running subagent roles/names when supplied in the payload.
    pub running_agents: Vec<String>,
    /// Normalized quota windows when supplied by an adapter.
    pub usage_windows: Vec<UsageWindow>,
    pub context_used: Option<f64>,
    /// `context_window.context_window_size`; positive or `None`.
    pub context_size: Option<u64>,
    /// `context_window.total_input_tokens`.
    pub context_tokens: Option<u64>,
    /// `context_window.current_usage`; `None` while it is `null`.
    pub context_usage: Option<CtxUsage>,
    /// Cumulative thread usage, when reported by the host.
    pub total_input_tokens: Option<u64>,
    pub total_output_tokens: Option<u64>,
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    pub spend_limit: Option<SpendLimit>,
    /// Session cost in USD; finite and non-negative or `None`.
    pub cost_usd: Option<f64>,
    /// `cost.total_duration_ms`; finite and non-negative or `None`.
    pub duration_ms: Option<f64>,
    /// `cost.total_api_duration_ms`; finite and non-negative or `None`.
    pub api_duration_ms: Option<f64>,
    pub lines_added: u64,
    pub lines_removed: u64,
    pub version: String,
    pub output_style: String,
    pub vim_mode: String,
    pub agent: String,
    pub thinking: bool,
    pub fast_mode: bool,
    /// `prompt_cache`, when it is an object.
    pub prompt_cache: Option<PromptCache>,
    /// The subagent a `bar subagent` row describes; `None` for the
    /// status line.
    pub task: Option<crate::subagent::Task>,
}

impl Session {
    pub fn adapter(&self) -> &'static dyn Harness {
        harness::get(self.harness)
    }
}

fn current_usage(v: &Value) -> Option<CtxUsage> {
    let u = v.get("context_window")?.get("current_usage")?;
    u.is_object().then_some(())?;
    let n = |k: &str| num_at(u, &[k]).map_or(0, |n| n as u64);
    Some(CtxUsage {
        input: n("input_tokens"),
        cache_creation: n("cache_creation_input_tokens"),
        cache_read: n("cache_read_input_tokens"),
    })
}

/// Parses fields shared across all host CLIs.
fn parse_common(v: &Value) -> Session {
    Session {
        project_dir: str_at(v, &["workspace", "project_dir"]).unwrap_or_default(),
        cwd: str_at(v, &["workspace", "current_dir"])
            .or_else(|| str_at(v, &["cwd"]))
            .unwrap_or_default(),
        model: str_at(v, &["model", "display_name"])
            .or_else(|| str_at(v, &["model", "id"]))
            .unwrap_or_default(),
        model_id: str_at(v, &["model", "id"]).unwrap_or_default(),
        session_id: str_at(v, &["session_id"]).unwrap_or_default(),
        transcript_path: str_at(v, &["transcript_path"]).unwrap_or_default(),
        context_used: v
            .get("context_window")
            .and_then(|c| c.get("used_percentage"))
            .and_then(Value::as_f64),
        context_size: num_at(v, &["context_window", "context_window_size"])
            .filter(|n| *n >= 1.0)
            .map(|n| n as u64),
        context_tokens: num_at(v, &["context_window", "total_input_tokens"]).map(|n| n as u64),
        context_usage: current_usage(v),
        version: str_at(v, &["version"]).unwrap_or_default(),
        vim_mode: str_at(v, &["vim", "mode"]).unwrap_or_default(),
        agent: str_at(v, &["agent", "name"]).unwrap_or_default(),
        ..Session::default()
    }
}

/// Lenient: any malformed input yields defaults; unknown fields ignored.
pub fn parse(input: &str) -> Session {
    let Ok(v) = serde_json::from_str::<Value>(input) else {
        return Session::default();
    };
    let h = harness::detect(&v);
    let mut s = parse_common(&v);
    s.harness = h.id();
    h.enrich(&v, &mut s);
    s
}
