//! `bar tray`: the desktop tray's subcommands. `state` writes the menu
//! snapshot the tray shows; `run` runs one of its items; `install`,
//! `uninstall`, `start`, `stop` and `status` manage the app.

use clap::{ArgMatches, Subcommand};
use hop_bar::tray::install::{InstallCfg, InstallError, InstallOpts};
use hop_bar::tray::process::{self, Layout};
use hop_bar::{click, conf, tray};
use hop_top_kit::output::CliError;
use serde_json::json;

use crate::{cli_out, dry_run};

#[derive(Subcommand)]
pub enum TrayCmd {
    /// Write the menu snapshot the tray shows to the state dir (tray-menu.json):
    /// view toggles, last action, session counts and the granted plugins' menus.
    State {
        /// Print the snapshot as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Run one item of the menu snapshot: its plugin, action and tokens come
    /// from tray-menu.json, never from the command line.
    Run {
        /// The item: <plugin>.<group>.<item>, as the snapshot names it.
        id: String,
        /// The item asks for confirmation and the user gave it.
        #[arg(long)]
        confirmed: bool,
        /// The snapshot generation the menu was built from; a different
        /// one on disk means the menu changed and the run is refused.
        #[arg(long, value_name = "ID")]
        generation: Option<String>,
    },
    /// Set the tray up: record its dirs, register the Claude Code hooks,
    /// start it at login (a LaunchAgent on macOS, the Run value on Windows,
    /// an autostart entry or a systemd user unit on Linux) and now.
    Install {
        /// Print what would be written and run, change nothing.
        #[arg(long)]
        dry_run: bool,
        /// No autostart: start it with `bar tray start`.
        #[arg(long)]
        no_autostart: bool,
        /// Leave the Claude Code hooks alone (the session rows need them).
        #[arg(long)]
        no_hooks: bool,
        /// Linux: start it with a systemd user unit (graphical-session.target)
        /// instead of an autostart entry.
        #[arg(long, conflicts_with = "no_autostart")]
        systemd: bool,
        /// Take over the autostart another install (another state dir) set
        /// up: the LaunchAgent, Run value, autostart entry and unit are per user.
        #[arg(long, conflicts_with = "no_autostart")]
        force: bool,
    },
    /// Stop the tray and remove what install wrote; the hooks stay while
    /// `bar click install` is installed.
    Uninstall {
        /// Keep the Claude Code hooks.
        #[arg(long)]
        keep_hooks: bool,
    },
    /// Start the tray unless it runs.
    Start,
    /// Stop the tray (until `bar tray start` or the next login).
    Stop,
    /// Whether the tray is installed and running, and the menu's age.
    Status {
        /// Print the status as JSON.
        #[arg(long)]
        json: bool,
    },
}

pub fn run(m: &ArgMatches) {
    match m.subcommand() {
        Some(("state", s)) => state(s),
        Some(("run", r)) => run_item(
            r,
            &tray::run::Pick {
                id: r.get_one::<String>("id").map_or("", String::as_str),
                generation: r.get_one::<String>("generation").map(String::as_str),
                confirmed: r.get_flag("confirmed"),
            },
        ),
        Some(("install", i)) => install(
            i,
            &InstallOpts {
                dry_run: i.get_flag("dry_run"),
                autostart: !i.get_flag("no_autostart"),
                hooks: !i.get_flag("no_hooks"),
                systemd: i.get_flag("systemd"),
                force: i.get_flag("force"),
            },
        ),
        Some(("uninstall", u)) => uninstall(u, u.get_flag("keep_hooks")),
        Some(("start", s)) => start(s),
        Some(("stop", s)) => {
            cli_out::check_format(s, "tray stop");
            let mut buf = Vec::new();
            let r = process::stop(&Layout::from_env(), &mut process::System, &mut buf);
            finish(s, "stop", &buf, r.map(drop));
        }
        Some(("status", s)) => status(s),
        _ => {}
    }
}

/// Reports a write verb that wrote its progress to `buf`: the result,
/// or the error with exit 1.
fn finish(m: &ArgMatches, cmd: &str, buf: &[u8], r: Result<(), String>) {
    let name = format!("tray {cmd}");
    match r {
        Ok(()) => cli_out::report(m, &name, buf, json!({})),
        Err(e) => {
            cli_out::show(m, buf);
            cli_out::fail(m, &name, CliError::generic(e));
        }
    }
}

fn install(m: &ArgMatches, o: &InstallOpts) {
    cli_out::check_format(m, "tray install");
    let cfg = InstallCfg::from_env()
        .unwrap_or_else(|e| cli_out::fail(m, "tray install", CliError::usage(e)));
    let config = config(m, "install");
    let macos = cfg!(target_os = "macos");
    let mut buf = Vec::new();
    let r = tray::install::install(&cfg, o, macos, &config, &mut process::System, &mut buf);
    match r {
        Ok(()) if o.dry_run => dry_run::script(m, "tray install", &buf),
        Ok(()) => cli_out::report(m, "tray install", &buf, json!({"dry_run": false})),
        Err(e) => {
            cli_out::show(m, &buf);
            let err = if e == InstallError::Unsupported {
                CliError::usage(e.to_string())
            } else {
                CliError::generic(e.to_string())
            };
            cli_out::fail(m, "tray install", err);
        }
    }
}

fn uninstall(m: &ArgMatches, keep_hooks: bool) {
    cli_out::check_format(m, "tray uninstall");
    let Some(claude) = click::claude_dir() else {
        let msg =
            "HOME must be an absolute path (or CLAUDE_CONFIG_DIR, when set, must be absolute)";
        cli_out::fail(m, "tray uninstall", CliError::usage(msg));
    };
    let mut buf = Vec::new();
    let r = tray::install::uninstall(
        &Layout::from_env(),
        &claude.join("settings.json"),
        keep_hooks,
        &mut process::System,
        &mut buf,
    );
    finish(m, "uninstall", &buf, r);
}

/// The command line install recorded, else this `bar` and the
/// `bar-tray` beside it.
fn start(m: &ArgMatches) {
    cli_out::check_format(m, "tray start");
    let l = Layout::from_env();
    let argv = tray::install::recorded_argv(&l.state_dir).or_else(|| {
        InstallCfg::from_env()
            .ok()
            .filter(|c| std::path::Path::new(&c.tray).is_file())
            .map(|c| c.argv())
    });
    let Some(argv) = argv else {
        let err = CliError::generic("no bar-tray beside bar; run bar tray install");
        cli_out::fail(m, "tray start", err);
    };
    let mut buf = Vec::new();
    let r = process::start(&l, &argv, &mut process::System, &mut buf);
    finish(m, "start", &buf, r);
}

/// `--json` is the data format of the command before `--format`; both
/// give the same document.
fn status(m: &ArgMatches) {
    cli_out::check_format(m, "tray status");
    let st = process::status(&Layout::from_env(), std::time::SystemTime::now());
    let text = if m.get_flag("json") {
        format!("{}\n", st.to_json())
    } else {
        st.lines().iter().map(|l| format!("{l}\n")).collect()
    };
    cli_out::emit(m, "tray status", &text, &st.to_json());
}

/// The user's config only (a project file never grants a plugin); a
/// broken one is a usage error.
fn config(m: &ArgMatches, cmd: &str) -> conf::Config {
    match conf::load(None) {
        conf::LoadResult::Ok(c) => c,
        conf::LoadResult::Missing => conf::Config::default(),
        conf::LoadResult::Invalid(_) => {
            let err = CliError::usage("config error, run bar check");
            cli_out::fail(m, &format!("tray {cmd}"), err)
        }
    }
}

/// Plugins from `PATH`, the dir of `bar` and the usual install dirs;
/// the state dir the click handler uses.
fn state(m: &ArgMatches) {
    cli_out::check_format(m, "tray state");
    let config = config(m, "state");
    let dirs = tray::handler_plugin_dirs(std::env::var_os("PATH").as_deref());
    let state = click::handler_state_dir();
    match tray::state::run(&state, &config, &dirs) {
        Ok(v) => {
            let text = if m.get_flag("json") {
                v.to_string()
            } else {
                tray::state::summary(&v, &state)
            };
            cli_out::emit(m, "tray state", &format!("{text}\n"), &v);
        }
        Err(e) => cli_out::fail(m, "tray state", CliError::generic(e)),
    }
}

/// Exit 1 with one short line on stderr when nothing ran or the plugin
/// failed (the tray shows it); the action's first line on stdout when it
/// ran.
fn run_item(m: &ArgMatches, pick: &tray::run::Pick) {
    let config = config(m, "run");
    let dirs = tray::handler_plugin_dirs(std::env::var_os("PATH").as_deref());
    let state = click::handler_state_dir();
    match tray::run::run(&state, &config, &dirs, pick) {
        Ok(note) => {
            if !note.is_empty() {
                println!("{note}");
            }
        }
        Err(e) => {
            eprintln!("bar tray run: refused: {e}");
            std::process::exit(1);
        }
    }
}
