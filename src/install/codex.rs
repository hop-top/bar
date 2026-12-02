//! `bar install --codex`: enables `tui_extensions_statusline`, registers
//! `[mcp_servers.bar]` (running `<bar> codex`), and selects `bar` as
//! `tui.status_line_provider` in `~/.codex/config.toml`; `--uninstall`
//! removes bar's entries while preserving comments and other settings.

use super::{Env, Error, Outcome, Preview};
use crate::click::settings::backup_dir;
use crate::rewrite::{self, Backups};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const PROVIDER_VALUE: &str = r#"{ server = "bar", tool = "statusline" }"#;

/// Table header name for `[foo.bar]` (not `[[array]]`), ignoring trailing `#` comments.
fn table_header(line: &str) -> Option<&str> {
    let t = line.trim();
    if !t.starts_with('[') || t.starts_with("[[") {
        return None;
    }
    let body = t.strip_prefix('[')?;
    let end = body.find(']')?;
    let rest = body[end + 1..].trim();
    if !rest.is_empty() && !rest.starts_with('#') {
        return None;
    }
    Some(body[..end].trim())
}

/// True when `line` starts any TOML table or array-of-tables header.
fn is_any_header(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('[') && t.contains(']')
}

/// Key name before `=` on an assignment line (ignoring comments and headers).
fn key_of(line: &str) -> Option<&str> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    Some(t.split_once('=')?.0.trim())
}

/// `[start..end)` line range of `[table]` (ending at the next header or EOF).
fn section_bounds(lines: &[String], table: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| table_header(l) == Some(table))?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| is_any_header(l))
        .map_or(lines.len(), |off| start + 1 + off);
    Some((start, end))
}

/// Sets `key = value` inside `[table]`, creating the table at EOF if absent.
fn set_key(lines: &mut Vec<String>, table: &str, key: &str, value: &str) {
    let entry = format!("{key} = {value}");
    if let Some((start, end)) = section_bounds(lines, table) {
        if let Some(off) = lines[start + 1..end]
            .iter()
            .position(|l| key_of(l) == Some(key))
        {
            lines[start + 1 + off] = entry;
            return;
        }
        let mut insert_at = end;
        while insert_at > start + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        lines.insert(insert_at, entry);
        return;
    }
    if lines.last().is_some_and(|l| !l.trim().is_empty()) {
        lines.push(String::new());
    }
    lines.push(format!("[{table}]"));
    lines.push(entry);
}

/// Removes `[table]` and its own keys (leaving subtables intact).
fn remove_section(lines: &mut Vec<String>, table: &str) {
    let Some((start, end)) = section_bounds(lines, table) else {
        return;
    };
    lines.drain(start..end);
    if start > 0
        && start < lines.len()
        && lines[start - 1].trim().is_empty()
        && lines[start].trim().is_empty()
    {
        lines.remove(start);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
}

/// Removes `key` inside `[table]` when `pred` matches its line; drops `[table]`
/// too if no keys or comments remain inside it.
fn remove_key_if(lines: &mut Vec<String>, table: &str, key: &str, pred: impl Fn(&str) -> bool) {
    let Some((start, end)) = section_bounds(lines, table) else {
        return;
    };
    let Some(off) = lines[start + 1..end]
        .iter()
        .position(|l| key_of(l) == Some(key) && pred(l))
    else {
        return;
    };
    lines.remove(start + 1 + off);
    let body_empty = lines[start + 1..end - 1]
        .iter()
        .all(|l| l.trim().is_empty());
    if body_empty {
        remove_section(lines, table);
    }
}

fn to_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.lines().map(str::to_owned).collect()
    }
}

fn join_lines(lines: &[String]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        let mut s = lines.join("\n");
        s.push('\n');
        s
    }
}

/// Applies bar's Codex configuration to `text`.
pub fn apply_install(text: &str, bar: &Path) -> String {
    let mut lines = to_lines(text);
    let cmd =
        serde_json::to_string(&bar.display().to_string()).unwrap_or_else(|_| "\"bar\"".to_string());
    set_key(&mut lines, "features", "tui_extensions_statusline", "true");
    set_key(&mut lines, "mcp_servers.bar", "command", &cmd);
    set_key(&mut lines, "mcp_servers.bar", "args", "[\"codex\"]");
    set_key(&mut lines, "tui", "status_line_provider", PROVIDER_VALUE);
    join_lines(&lines)
}

/// Removes bar's Codex configuration from `text`.
pub fn apply_uninstall(text: &str) -> String {
    let mut lines = to_lines(text);
    remove_section(&mut lines, "mcp_servers.bar");
    remove_key_if(&mut lines, "tui", "status_line_provider", |l| {
        l.contains(r#"server = "bar""#)
    });
    join_lines(&lines)
}

struct Plan {
    path: PathBuf,
    before: Option<String>,
    after: String,
}

impl Plan {
    fn changed(&self) -> bool {
        self.before.as_deref().unwrap_or("") != self.after
    }

    fn diff(&self) -> String {
        let shown = self.path.display().to_string();
        let old_name = if self.before.is_some() {
            &shown
        } else {
            "/dev/null"
        };
        crate::diff::unified(
            self.before.as_deref().unwrap_or(""),
            &self.after,
            old_name,
            &shown,
        )
    }
}

fn build_plan(env: &Env, uninstall: bool) -> Result<Plan, String> {
    let path = rewrite::target(&env.settings)?;
    let before = match std::fs::read_to_string(&path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let after = if uninstall {
        apply_uninstall(before.as_deref().unwrap_or(""))
    } else {
        apply_install(before.as_deref().unwrap_or(""), &env.bar)
    };
    Ok(Plan {
        path,
        before,
        after,
    })
}

/// Plans the Codex install or uninstall for `--dry-run`.
pub fn preview(env: &Env, uninstall: bool) -> Result<Preview, String> {
    let plan = build_plan(env, uninstall)?;
    if !plan.changed() {
        return Ok(Preview {
            path: plan.path,
            changes: Vec::new(),
            diff: String::new(),
            notes: Vec::new(),
        });
    }
    let exists = plan.before.is_some();
    let changes = vec![(
        if exists { "update" } else { "create" },
        plan.path.clone(),
        exists,
    )];
    Ok(Preview {
        diff: plan.diff(),
        path: plan.path,
        changes,
        notes: Vec::new(),
    })
}

/// Plans, previews, confirms and applies the Codex install or uninstall.
pub fn run_outcome(
    env: &Env,
    uninstall: bool,
    yes: bool,
    tty: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> Result<Outcome, Error> {
    let io = |e: std::io::Error| Error::Failed(e.to_string());
    let plan = build_plan(env, uninstall)?;
    if !plan.changed() {
        let what = if uninstall {
            "nothing to remove"
        } else {
            "already up to date"
        };
        writeln!(out, "{}: {what}", plan.path.display()).map_err(io)?;
        return Ok(Outcome {
            path: plan.path,
            written: false,
            backup: None,
        });
    }
    write!(out, "{}", plan.diff()).map_err(io)?;
    super::confirm(&plan.path, yes, tty, input, out)?;
    rewrite::unchanged(&plan.path, plan.before.as_deref())
        .map_err(|e| Error::Failed(format!("{e}; run bar install --codex again")))?;
    let bdir = backup_dir(&env.state_dir);
    let backup = if plan.before.is_some() {
        Some(rewrite::backup(&plan.path, Backups::In(&bdir)).map_err(io)?)
    } else {
        None
    };
    rewrite::write(&plan.path, &plan.after).map_err(io)?;
    if let Some(b) = &backup {
        writeln!(out, "backup {}", b.display()).map_err(io)?;
    }
    writeln!(out, "wrote {}", plan.path.display()).map_err(io)?;
    Ok(Outcome {
        path: plan.path,
        written: true,
        backup,
    })
}
