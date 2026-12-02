//! Host CLI abstraction: common session data is parsed once in
//! [`crate::session`]; host-specific JSON fields, file fallbacks, config
//! discovery and install paths live behind [`Harness`].

pub mod agy;
pub mod claude;
pub mod codex;

use crate::session::Session;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Supported host CLIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HarnessId {
    #[default]
    Claude,
    Antigravity,
    Codex,
}

/// Host CLI adapter: parses host-specific JSON fields onto a shared
/// [`Session`] and supplies host-side fallbacks when stdin omits them.
pub trait Harness: Sync {
    fn id(&self) -> HarnessId;
    /// Short identifier used in CLI flags (`--agy`, ...) and messages.
    fn name(&self) -> &'static str;
    /// Config filenames tried in order in each config directory.
    fn config_files(&self) -> &'static [&'static str];
    /// Environment variable name checked when no account is signed in.
    fn api_key_env(&self) -> &'static str;
    /// Whether raw statusLine JSON `v` came from this host CLI.
    fn matches(&self, v: &Value) -> bool;

    /// Populate host-specific fields on top of the shared [`Session`] base.
    fn enrich(&self, v: &Value, session: &mut Session);

    /// Fallback effort level when stdin carried none.
    fn fallback_effort(&self, _session: &Session) -> Option<String> {
        None
    }

    /// Fallback signed-in account email when stdin carried none.
    fn fallback_email(&self) -> Option<String> {
        None
    }

    /// Host settings JSON consulted for auto-compaction thresholds.
    fn compact_settings(&self) -> Option<Value> {
        None
    }

    /// `[voice, sandbox, remote]` mode flags.
    fn modes(&self, session: &Session, _project: &Path) -> [bool; 3] {
        [false, session.sandbox_enabled.unwrap_or(false), false]
    }

    /// Names/kinds of running subagents in this session; `None` when none.
    fn running_agents(&self, session: &Session, _state: &Path, _now: i64) -> Option<Vec<String>> {
        (!session.running_agents.is_empty()).then(|| session.running_agents.clone())
    }

    /// User-scope settings file for `bar install`.
    fn user_settings_path(&self) -> Option<PathBuf>;
}

/// Registered non-default adapters checked in order by [`detect`].
const ADAPTERS: &[&dyn Harness] = &[&agy::AGY, &codex::CODEX];

/// Picks the adapter matching `v`, defaulting to Claude Code.
pub fn detect(v: &Value) -> &'static dyn Harness {
    ADAPTERS
        .iter()
        .copied()
        .find(|h| h.matches(v))
        .unwrap_or(&claude::CLAUDE)
}

/// Returns the adapter for `id`.
pub fn get(id: HarnessId) -> &'static dyn Harness {
    match id {
        HarnessId::Codex => &codex::CODEX,
        HarnessId::Claude => &claude::CLAUDE,
        HarnessId::Antigravity => &agy::AGY,
    }
}

/// Non-empty string at `path`.
pub(crate) fn str_at(v: &Value, path: &[&str]) -> Option<String> {
    path.iter()
        .try_fold(v, |v, k| v.get(k))?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Finite, non-negative number at `path`.
pub(crate) fn num_at(v: &Value, path: &[&str]) -> Option<f64> {
    path.iter()
        .try_fold(v, |v, k| v.get(k))?
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
}

/// Non-negative integer count at `path`, defaulting to 0.
pub(crate) fn count_at(v: &Value, path: &[&str]) -> u64 {
    num_at(v, path).map_or(0, |n| n as u64)
}

/// Optional boolean at `path`.
pub(crate) fn opt_bool_at(v: &Value, path: &[&str]) -> Option<bool> {
    path.iter().try_fold(v, |v, k| v.get(k))?.as_bool()
}

/// Boolean at `path`, defaulting to false.
pub(crate) fn bool_at(v: &Value, path: &[&str]) -> bool {
    opt_bool_at(v, path).unwrap_or(false)
}
