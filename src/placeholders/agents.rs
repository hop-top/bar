use super::{truncate, Ctx, Placeholder};
use crate::click::{self, hook};
use crate::options::Options;
use crate::style::{dim, sanitize};
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

/// Entries older than this are ignored: a subagent that died without a
/// stop event must not stay counted forever.
pub const STALE_SECS: i64 = 6 * 3600;
/// Live agents counted per render, and directory entries scanned.
const MAX_ENTRIES: usize = 64;
const MAX_SCAN: usize = 256;
/// Bytes read per entry (the hook writes at most 64 chars) and chars of
/// joined names kept before `max=` applies.
const MAX_KIND_BYTES: u64 = 256;
const MAX_NAMES_CHARS: usize = 512;

/// `agents 2`: subagents running in this session, from the registry
/// `bar click hook` keeps. Hidden at 0. Option `names=1` appends the types.
pub struct Agents;

impl Placeholder for Agents {
    fn render(&self, ctx: &Ctx, opts: &Options) -> Option<String> {
        self.render_labeled(ctx, opts, true)
    }

    fn render_labeled(&self, ctx: &Ctx, opts: &Options, label: bool) -> Option<String> {
        render_labeled_with(ctx, opts, &click::state_dir(), label)
    }
}

pub fn render_with(ctx: &Ctx, opts: &Options, state: &Path) -> Option<String> {
    render_labeled_with(ctx, opts, state, true)
}

/// Running subagents from `bar click hook` files in `state`.
pub(crate) fn hook_kinds(state: &Path, session_id: &str, now: i64) -> Option<Vec<String>> {
    let dir = hook::agents_dir(state, session_id).filter(|d| hook::is_real_dir(d))?;
    let mut kinds: Vec<String> = Vec::new();
    // Invalid, stale and temp entries are skipped before the cap, so junk
    // cannot hide live agents; the scan itself is bounded.
    for e in std::fs::read_dir(dir).ok()?.flatten().take(MAX_SCAN) {
        if kinds.len() >= MAX_ENTRIES {
            break;
        }
        let name = e.file_name();
        if !name.to_str().is_some_and(hook::valid_agent_id) {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let mtime = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64);
        if !meta.is_file() || now - mtime >= STALE_SECS {
            continue;
        }
        kinds.push(read_kind(&e.path()));
    }
    Some(kinds)
}

/// `label` false leaves out the `agents` label (an icon takes its place).
pub fn render_labeled_with(ctx: &Ctx, opts: &Options, state: &Path, label: bool) -> Option<String> {
    let mut kinds = ctx
        .session
        .adapter()
        .running_agents(ctx.session, state, ctx.now)?;
    if kinds.is_empty() {
        return None;
    }
    let head = if label {
        format!("{} {}", dim("agents"), kinds.len())
    } else {
        kinds.len().to_string()
    };
    if opts.get("names") != Some("1") {
        return Some(head);
    }
    kinds.sort();
    let list: Vec<String> = kinds.into_iter().filter(|k| !k.is_empty()).collect();
    if list.is_empty() {
        return Some(head);
    }
    let names: String = list.join(" ").chars().take(MAX_NAMES_CHARS).collect();
    Some(format!("{head} {}", truncate(names, opts)))
}

/// The agent type in an entry: bounded read, sanitized, since anything
/// that can write the state dir could have planted it.
fn read_kind(path: &Path) -> String {
    let mut buf = Vec::new();
    let _ = std::fs::File::open(path).and_then(|f| f.take(MAX_KIND_BYTES).read_to_end(&mut buf));
    sanitize(&String::from_utf8_lossy(&buf)).trim().to_owned()
}
