//! `bar install --opencode`: installs the OpenCode v2 TUI plugin bridge
//! (`<opencode dir>/plugins/bar.tsx`) and registers it in `cli.json`'s
//! `plugins` array; `--uninstall` removes both.

use super::{Env, Error, Outcome, Preview};
use crate::click::settings::{self, load, write_settings};
use crate::harness::opencode::plugin_path;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const TEMPLATE: &str = include_str!("../../opencode-plugin/bar.tsx");

/// Renders the OpenCode TUI plugin source with `bar` baked in as default.
pub fn plugin_source(bar: &Path) -> String {
    let quoted =
        serde_json::to_string(&bar.display().to_string()).unwrap_or_else(|_| "\"bar\"".to_string());
    TEMPLATE.replace("__BAR_BIN__", &quoted)
}

enum PluginAction {
    Keep,
    Write(String),
    Remove,
}

struct Plan {
    path: PathBuf,
    text: Option<String>,
    after: Value,
    plugin_path: PathBuf,
    plugin_action: PluginAction,
}

impl Plan {
    fn cli_changed(&self) -> bool {
        let before: Value = self
            .text
            .as_deref()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_else(|| json!({}));
        before != self.after
    }

    fn changed(&self) -> bool {
        self.cli_changed() || !matches!(self.plugin_action, PluginAction::Keep)
    }

    fn reformats(&self) -> bool {
        self.text
            .as_deref()
            .is_some_and(|t| !settings::same_layout(t))
    }

    fn diff(&self) -> String {
        if !self.cli_changed() {
            return String::new();
        }
        let shown = self.path.display().to_string();
        let old_name = if self.text.is_some() {
            &shown
        } else {
            "/dev/null"
        };
        let orig = self.text.as_deref();
        let before = match orig {
            Some(t) if self.reformats() => serde_json::from_str::<Value>(t)
                .map(|v| settings::render_like(&v, orig))
                .unwrap_or_else(|_| t.to_string()),
            Some(t) => t.to_string(),
            None => String::new(),
        };
        crate::diff::unified(
            &before,
            &settings::render_like(&self.after, orig),
            old_name,
            &shown,
        )
    }

    fn plugin_note(&self) -> Option<String> {
        let p = self.plugin_path.display();
        match &self.plugin_action {
            PluginAction::Keep => None,
            PluginAction::Write(_) if self.plugin_path.exists() => {
                Some(format!("updates OpenCode plugin {p}"))
            }
            PluginAction::Write(_) => Some(format!("writes OpenCode plugin {p}")),
            PluginAction::Remove => Some(format!("removes OpenCode plugin {p}")),
        }
    }
}

fn entry_matches(v: &Value, target: &str) -> bool {
    match v {
        Value::String(s) => s == target,
        Value::Object(m) => m.get("package").and_then(Value::as_str) == Some(target),
        _ => false,
    }
}

fn plan_install(env: &Env) -> Result<Plan, String> {
    let l = load(&env.settings)?;
    let plugin = plugin_path(&l.path);
    let plugin_str = plugin.display().to_string();
    let mut root = l.root.clone();
    let obj = root.as_object_mut().ok_or("not a JSON object")?;
    match obj.get_mut("plugins") {
        None | Some(Value::Null) => {
            obj.insert("plugins".into(), json!([plugin_str]));
        }
        Some(Value::Array(arr)) => {
            if !arr.iter().any(|v| entry_matches(v, &plugin_str)) {
                arr.push(json!(plugin_str));
            }
        }
        Some(_) => return Err("`plugins` in cli.json must be an array".into()),
    }
    let source = plugin_source(&env.bar);
    let current = std::fs::read_to_string(&plugin).ok();
    let plugin_action = if current.as_deref() == Some(source.as_str()) {
        PluginAction::Keep
    } else {
        PluginAction::Write(source)
    };
    Ok(Plan {
        path: l.path,
        text: l.text,
        after: root,
        plugin_path: plugin,
        plugin_action,
    })
}

fn plan_uninstall(env: &Env) -> Result<Plan, String> {
    let l = load(&env.settings)?;
    let plugin = plugin_path(&l.path);
    let plugin_str = plugin.display().to_string();
    let mut root = l.root.clone();
    let obj = root.as_object_mut().ok_or("not a JSON object")?;
    if let Some(Value::Array(arr)) = obj.get_mut("plugins") {
        let before = arr.len();
        arr.retain(|v| !entry_matches(v, &plugin_str));
        if arr.is_empty() && before > 0 {
            obj.shift_remove("plugins");
        }
    }
    let plugin_action = if plugin.exists() {
        PluginAction::Remove
    } else {
        PluginAction::Keep
    };
    Ok(Plan {
        path: l.path,
        text: l.text,
        after: root,
        plugin_path: plugin,
        plugin_action,
    })
}

/// Plans the OpenCode install or uninstall for `--dry-run`.
pub fn preview(env: &Env, uninstall: bool) -> Result<Preview, String> {
    let plan = if uninstall {
        plan_uninstall(env)?
    } else {
        plan_install(env)?
    };
    let mut notes = Vec::new();
    if !plan.changed() {
        return Ok(Preview {
            path: plan.path,
            changes: Vec::new(),
            diff: String::new(),
            notes,
        });
    }
    if let Some(n) = plan.plugin_note() {
        notes.push(n);
    }
    let mut changes = Vec::new();
    if plan.cli_changed() {
        let exists = plan.text.is_some();
        changes.push((
            if exists { "update" } else { "create" },
            plan.path.clone(),
            exists,
        ));
    }
    match &plan.plugin_action {
        PluginAction::Write(_) => {
            let act = if plan.plugin_path.exists() {
                "update"
            } else {
                "create"
            };
            changes.push((act, plan.plugin_path.clone(), false));
        }
        PluginAction::Remove => changes.push(("remove", plan.plugin_path.clone(), false)),
        PluginAction::Keep => {}
    }
    Ok(Preview {
        diff: plan.diff(),
        path: plan.path,
        changes,
        notes,
    })
}

fn confirm(
    path: &Path,
    yes: bool,
    tty: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> Result<(), Error> {
    if yes {
        return Ok(());
    }
    if !tty {
        return Err(Error::NeedsConfirm);
    }
    let io = |e: std::io::Error| Error::Failed(e.to_string());
    write!(out, "write {}? [y/N] ", path.display()).map_err(io)?;
    out.flush().map_err(io)?;
    let mut answer = String::new();
    input.read_line(&mut answer).map_err(io)?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(Error::Declined)
    }
}

fn apply_plugin(plan: &Plan, out: &mut dyn Write) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Failed(e.to_string());
    match &plan.plugin_action {
        PluginAction::Keep => Ok(()),
        PluginAction::Write(src) => {
            crate::click::write_atomic(&plan.plugin_path, src).map_err(io)?;
            writeln!(out, "wrote {}", plan.plugin_path.display()).map_err(io)
        }
        PluginAction::Remove => {
            if let Err(e) = std::fs::remove_file(&plan.plugin_path) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(Error::Failed(e.to_string()));
                }
            }
            writeln!(out, "removed {}", plan.plugin_path.display()).map_err(io)
        }
    }
}

/// Plans, previews, confirms and applies the OpenCode install or uninstall.
pub fn run_outcome(
    env: &Env,
    uninstall: bool,
    yes: bool,
    tty: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> Result<Outcome, Error> {
    let io = |e: std::io::Error| Error::Failed(e.to_string());
    let plan = if uninstall {
        plan_uninstall(env)?
    } else {
        plan_install(env)?
    };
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
    if let Some(note) = plan.plugin_note() {
        writeln!(out, "{note}").map_err(io)?;
    }
    write!(out, "{}", plan.diff()).map_err(io)?;
    confirm(&plan.path, yes, tty, input, out)?;
    let backup = if plan.cli_changed() {
        crate::rewrite::unchanged(&plan.path, plan.text.as_deref())
            .map_err(|e| Error::Failed(format!("{e}; run bar install --opencode again")))?;
        let b = write_settings(
            &plan.path,
            plan.text.as_deref(),
            &plan.after,
            &env.state_dir,
        )
        .map_err(io)?;
        if let Some(bp) = &b {
            writeln!(out, "backup {}", bp.display()).map_err(io)?;
        }
        writeln!(out, "wrote {}", plan.path.display()).map_err(io)?;
        b
    } else {
        None
    };
    apply_plugin(&plan, out)?;
    Ok(Outcome {
        path: plan.path,
        written: true,
        backup,
    })
}
