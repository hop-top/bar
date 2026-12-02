//! OpenCode v2 harness adapter: parsing, placeholder isolation,
//! per-harness config resolution (`opencode.conf` / `bar.conf`), `terminal_width`
//! fallback, and `bar install --opencode` (TUI plugin + `cli.json`).
#![cfg(unix)]

mod common;

use assert_cmd::Command;
use hop_bar::conf;
use hop_bar::harness::{self, HarnessId};
use hop_bar::session;
use hop_bar::style::strip_colors;
use serde_json::{json, Value};

const OPENCODE_PAYLOAD: &str = r#"{
    "product": "opencode",
    "cwd": "/work/proj/sub",
    "session_id": "ses-999",
    "title": "Build OpenCode adapter",
    "model": {
        "id": "qwen3.6-colibri",
        "display_name": "Qwen3.6 35B-A3B",
        "variant": "high"
    },
    "workspace": {
        "current_dir": "/work/proj/sub",
        "project_dir": "/work/proj"
    },
    "version": "2.4.3",
    "agent": { "name": "build" },
    "context_window": {
        "total_input_tokens": 52000,
        "total_output_tokens": 8400,
        "context_window_size": 200000,
        "used_percentage": 26.0,
        "current_usage": {
            "input_tokens": 40000,
            "cache_creation_input_tokens": 2000,
            "cache_read_input_tokens": 10000
        }
    },
    "cost": {
        "total_usd": 0.37,
        "total_duration_ms": 185000,
        "total_lines_added": 42,
        "total_lines_removed": 7
    },
    "sandbox": { "enabled": true },
    "subagents": [
        { "name": "explore", "role": "researcher", "status": "running" },
        { "name": "old", "role": "done", "status": "completed" }
    ],
    "quota": {
        "opencode-5h": {
            "remaining_fraction": 0.80,
            "reset_in_seconds": 7200
        }
    },
    "email": "me@jadb.io",
    "terminal_width": 120
}"#;

#[test]
fn parses_opencode_identity_and_model_fields() {
    let s = session::parse(OPENCODE_PAYLOAD);
    assert_eq!(s.harness, HarnessId::OpenCode);
    assert_eq!(s.adapter().name(), "opencode");
    assert_eq!(s.cwd, "/work/proj/sub");
    assert_eq!(s.project_dir, "/work/proj");
    assert_eq!(s.session_id, "ses-999");
    assert_eq!(s.name, "Build OpenCode adapter");
    assert_eq!(s.model, "Qwen3.6 35B-A3B");
    assert_eq!(s.model_id, "qwen3.6-colibri");
    assert_eq!(s.effort, "high");
    assert_eq!(s.agent, "build");
    assert_eq!(s.version, "2.4.3");
    assert_eq!(s.email, "me@jadb.io");
}

#[test]
fn parses_opencode_usage_cost_and_runtime_fields() {
    let s = session::parse(OPENCODE_PAYLOAD);
    assert_eq!(s.cost_usd, Some(0.37));
    assert_eq!(s.duration_ms, Some(185_000.0));
    assert_eq!(s.lines_added, 42);
    assert_eq!(s.lines_removed, 7);
    assert_eq!(s.total_input_tokens, Some(52_000));
    assert_eq!(s.total_output_tokens, Some(8_400));
    assert_eq!(s.context_used, Some(26.0));
    assert_eq!(s.context_size, Some(200_000));
    assert_eq!(s.terminal_width, Some(120));
    assert_eq!(s.sandbox_enabled, Some(true));
    assert_eq!(s.running_agents, ["researcher"]);
    assert_eq!(s.usage_windows.len(), 1);
    assert_eq!(s.usage_windows[0].key, "5h");
    assert!((s.usage_windows[0].used_percentage - 20.0).abs() < 1e-6);
}

fn render_opencode_with_planted_claude_files(dir_name: &str) -> String {
    let root = common::tmp::Dir::new(dir_name);
    let (iso, cwd) = common::isolation(&root);
    std::fs::create_dir_all(root.join("claude")).unwrap();
    std::fs::write(
        root.join("claude/settings.json"),
        r#"{"effortLevel":"xhigh","voice":{"enabled":true}}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("claude/.claude.json"),
        r#"{"oauthAccount":{"emailAddress":"claude@example.com"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(root.join("xdg/bar")).unwrap();
    std::fs::write(root.join("xdg/bar/bar.conf"), "set left \"CLAUDE-ONLY\"\n").unwrap();
    std::fs::write(
        root.join("xdg/bar/opencode.conf"),
        concat!(
            "set left \"#{model}#{effort} │ #{ctx} │ #{modes} │ #{agents[names=1]} │ #{cost} │ #{duration} │ #{lines}\"\n",
            "set center \"#{usage[type=5h]}\"\n",
            "set right \"#{account}\"\n",
            "account \"*@jadb.io\" personal 114\n",
        ),
    )
    .unwrap();

    let out = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .env_remove("COLUMNS")
        .current_dir(&cwd)
        .arg("render")
        .write_stdin(OPENCODE_PAYLOAD)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    strip_colors(&String::from_utf8_lossy(&out.stdout))
}

#[test]
fn opencode_renders_placeholders_and_uses_terminal_width() {
    let text = render_opencode_with_planted_claude_files("bar-opencode-render-placeholders");
    for want in [
        "Qwen3.6 35B-A3B[high]",
        "ctx 26%",
        "sandbox",
        "agents 1 researcher",
        "$0.37",
        "3m",
        "+42 -7",
        "2h0m",
        "personal",
    ] {
        assert!(text.contains(want), "missing {want:?} in {text:?}");
    }
    let first_line = text.lines().next().unwrap_or("");
    assert_eq!(
        hop_bar::style::visible_width(first_line),
        116,
        "expected right-alignment using terminal_width=120 (minus 4 margin): {first_line:?}"
    );
}

#[test]
fn opencode_ignores_claude_settings_and_bar_conf() {
    let text = render_opencode_with_planted_claude_files("bar-opencode-render-isolation");
    for forbidden in ["CLAUDE-ONLY", "[xhigh]", "voice", "claude@example.com"] {
        assert!(
            !text.contains(forbidden),
            "unexpected {forbidden:?} in {text:?}"
        );
    }
}

#[test]
fn opencode_account_falls_back_to_opencode_api_key_not_anthropic() {
    let root = common::tmp::Dir::new("bar-opencode-apikey");
    let (iso, cwd) = common::isolation(&root);
    std::fs::create_dir_all(root.join("xdg/bar")).unwrap();
    std::fs::write(
        root.join("xdg/bar/opencode.conf"),
        "set left \"#{account}\"\n",
    )
    .unwrap();
    let payload = r#"{"product":"opencode","model":{"display_name":"Qwen"}}"#;

    let out = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso.clone())
        .env("ANTHROPIC_API_KEY", "fake-anthropic")
        .current_dir(&cwd)
        .arg("render")
        .write_stdin(payload)
        .output()
        .unwrap();
    assert_eq!(
        strip_colors(&String::from_utf8_lossy(&out.stdout)).trim(),
        ""
    );

    let out = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .env("OPENCODE_API_KEY", "fake-opencode")
        .current_dir(&cwd)
        .arg("render")
        .write_stdin(payload)
        .output()
        .unwrap();
    assert!(
        strip_colors(&String::from_utf8_lossy(&out.stdout)).contains("api-key"),
        "{out:?}"
    );
}

#[test]
fn opencode_falls_back_to_bar_conf_when_opencode_conf_absent() {
    let root = common::tmp::Dir::new("bar-opencode-fallback");
    let bar_conf = root.join(".config/bar/bar.conf");
    std::fs::create_dir_all(bar_conf.parent().unwrap()).unwrap();
    std::fs::write(&bar_conf, "set left \"SHARED\"\n").unwrap();
    let loaded = conf::load_layered_for(
        &|_| None,
        root.path(),
        &root.join("kit"),
        harness::get(HarnessId::OpenCode).config_files(),
        None,
    );
    let conf::LoadResult::Ok(cfg) = loaded else {
        panic!("expected Ok, got {loaded:?}");
    };
    assert_eq!(cfg.left, "SHARED");
}

#[test]
fn install_opencode_writes_plugin_registers_cli_json_and_uninstalls() {
    let root = common::tmp::Dir::new("bar-install-opencode");
    let (iso, cwd) = common::isolation(&root);
    let cli_json = root.join("opencode/cli.json");
    let plugin = root.join("opencode/plugins/bar.tsx");
    std::fs::create_dir_all(cli_json.parent().unwrap()).unwrap();
    std::fs::write(&cli_json, "{\n  \"theme\": { \"name\": \"github\" }\n}\n").unwrap();

    Command::cargo_bin("bar")
        .unwrap()
        .envs(iso.clone())
        .current_dir(&cwd)
        .args(["install", "--opencode", "--yes"])
        .assert()
        .success();

    assert!(plugin.is_file(), "plugin file missing");
    let src = std::fs::read_to_string(&plugin).unwrap();
    assert!(!src.contains("__BAR_BIN__"), "placeholder not replaced");
    assert!(src.contains("Plugin.define"), "{src}");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&cli_json).unwrap()).unwrap();
    assert_eq!(v["theme"]["name"], json!("github"));
    assert_eq!(v["plugins"], json!([plugin.display().to_string()]));

    // Second run is a no-op
    let second = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso.clone())
        .current_dir(&cwd)
        .args(["install", "--opencode", "--yes"])
        .output()
        .unwrap();
    assert!(second.status.success());
    assert!(
        String::from_utf8_lossy(&second.stdout).contains("already up to date"),
        "{second:?}"
    );

    // Uninstall removes plugin file and cleans cli.json
    Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .current_dir(&cwd)
        .args(["install", "--opencode", "--uninstall", "--yes"])
        .assert()
        .success();

    assert!(!plugin.exists(), "plugin file should be removed");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&cli_json).unwrap()).unwrap();
    assert_eq!(v["theme"]["name"], json!("github"));
    assert!(v.get("plugins").is_none(), "{v}");
}

#[test]
fn install_opencode_preserves_other_plugins_and_supports_dry_run() {
    let root = common::tmp::Dir::new("bar-install-opencode-preserve");
    let (iso, cwd) = common::isolation(&root);
    let cli_json = root.join("opencode/cli.json");
    let plugin = root.join("opencode/plugins/bar.tsx");
    std::fs::create_dir_all(cli_json.parent().unwrap()).unwrap();
    std::fs::write(&cli_json, "{\"plugins\": [\"other-plugin\"]}\n").unwrap();

    // Dry run writes nothing
    let dry = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso.clone())
        .current_dir(&cwd)
        .args(["install", "--opencode", "--dry-run"])
        .output()
        .unwrap();
    assert!(dry.status.success(), "{dry:?}");
    assert!(!plugin.exists(), "dry-run must not write plugin");
    let before: Value = serde_json::from_str(&std::fs::read_to_string(&cli_json).unwrap()).unwrap();
    assert_eq!(before["plugins"], json!(["other-plugin"]));

    // Real install keeps other-plugin and appends bar.tsx
    Command::cargo_bin("bar")
        .unwrap()
        .envs(iso.clone())
        .current_dir(&cwd)
        .args(["install", "--opencode", "--yes"])
        .assert()
        .success();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&cli_json).unwrap()).unwrap();
    assert_eq!(
        v["plugins"],
        json!(["other-plugin", plugin.display().to_string()])
    );

    // Uninstall keeps other-plugin
    Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .current_dir(&cwd)
        .args(["install", "--opencode", "--uninstall", "--yes"])
        .assert()
        .success();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&cli_json).unwrap()).unwrap();
    assert_eq!(v["plugins"], json!(["other-plugin"]));
}
