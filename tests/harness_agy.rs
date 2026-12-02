//! Antigravity CLI (`agy`) harness adapter: parsing, placeholder isolation,
//! per-harness config resolution (`agy.conf` / `BAR_CONFIG`), `terminal_width`
//! fallback, and `bar install --agy`.
#![cfg(unix)]

mod common;

use assert_cmd::Command;
use hop_bar::cache::Cache;
use hop_bar::conf;
use hop_bar::harness::{self, HarnessId};
use hop_bar::placeholders::usage;
use hop_bar::render::{render_with, ColdRunner};
use hop_bar::session;
use hop_bar::style::strip_colors;
use serde_json::{json, Value};
use std::path::Path;

const AGY_PAYLOAD: &str = r#"{
    "cwd": "/work/proj",
    "conversation_id": "conv-1234",
    "transcript_path": "/t/transcript.jsonl",
    "conversation_title": "Refactor harness",
    "model": {
        "id": "Gemini 4 Neon (High)",
        "display_name": "Gemini 4 Neon (High)",
        "effort": "high"
    },
    "workspace": {
        "current_dir": "/work/proj/sub",
        "project_dir": "/work/proj"
    },
    "version": "1.5.20",
    "context_window": {
        "total_input_tokens": 88244,
        "total_output_tokens": 61074,
        "context_window_size": 1048576,
        "used_percentage": 14.24,
        "remaining_percentage": 85.76,
        "current_usage": {
            "input_tokens": 63382,
            "output_tokens": 346,
            "cache_creation_input_tokens": 0,
            "cache_read_input_tokens": 20857
        }
    },
    "product": "antigravity",
    "quota": {
        "gemini-5h": {
            "remaining_fraction": 0.75,
            "reset_in_seconds": 7200
        },
        "gemini-weekly": {
            "remaining_fraction": 0.90,
            "reset_time": "2099-07-06T07:50:32Z",
            "reset_in_seconds": 560580
        },
        "disabled-bucket": {
            "remaining_fraction": 0.10,
            "reset_in_seconds": 3600,
            "disabled": true
        }
    },
    "sandbox": { "enabled": true },
    "subagents": [
        { "name": "research", "role": "Codebase Researcher", "status": "running" },
        { "name": "done", "role": "Finished", "status": "completed" }
    ],
    "email": "me@jadb.io",
    "terminal_width": 111,
    "cost": {
        "total_usd": 0.42,
        "subagent_usd": 0,
        "estimated": false
    }
}"#;

#[test]
fn parses_antigravity_common_and_identity_fields() {
    let s = session::parse(AGY_PAYLOAD);
    assert_eq!(s.harness, HarnessId::Antigravity);
    assert_eq!(s.adapter().name(), "agy");
    assert_eq!(s.cwd, "/work/proj/sub");
    assert_eq!(s.project_dir, "/work/proj");
    assert_eq!(s.session_id, "conv-1234");
    assert_eq!(s.name, "Refactor harness");
    assert_eq!(s.model, "Gemini 4 Neon (High)");
    // effort is already in the display name, so not duplicated
    assert_eq!(s.effort, "");
    assert_eq!(s.email, "me@jadb.io");
}

#[test]
fn parses_antigravity_runtime_and_quota_fields() {
    let s = session::parse(AGY_PAYLOAD);
    assert_eq!(s.cost_usd, Some(0.42));
    assert_eq!(s.terminal_width, Some(111));
    assert_eq!(s.sandbox_enabled, Some(true));
    assert_eq!(s.running_agents, ["Codebase Researcher"]);
    assert_eq!(s.context_used, Some(14.24));
    assert_eq!(s.context_size, Some(1_048_576));
    assert_eq!(s.usage_windows.len(), 2);
    assert_eq!(s.usage_windows[0].key, "5h");
    assert!((s.usage_windows[0].used_percentage - 25.0).abs() < 1e-6);
    assert_eq!(s.usage_windows[0].period, 5 * 3600);
    assert_eq!(s.usage_windows[1].key, "7d");
    assert!((s.usage_windows[1].used_percentage - 10.0).abs() < 1e-6);
    assert_eq!(s.usage_windows[1].period, 7 * 86_400);
}

#[test]
fn agy_keeps_effort_when_not_already_in_model_name() {
    let s = session::parse(
        r#"{"product":"antigravity","model":{"id":"custom","display_name":"Gemini Custom","effort":"xhigh"}}"#,
    );
    assert_eq!(s.effort, "xhigh");
}

#[test]
fn agy_quota_period_inference_covers_daily_and_fallback_buckets() {
    let s = session::parse(
        r#"{
            "product": "antigravity",
            "quota": {
                "daily-cap": {"remaining_fraction": 0.5, "reset_in_seconds": 40000},
                "short-cap": {"remaining_fraction": 0.8, "reset_in_seconds": 3600},
                "mid-cap": {"remaining_fraction": 0.6, "reset_in_seconds": 50000},
                "long-cap": {"remaining_fraction": 0.9, "reset_in_seconds": 200000},
                "no-reset": {"remaining_fraction": 0.5}
            }
        }"#,
    );
    let by_period: Vec<(&str, i64)> = s.usage_windows.iter().map(|w| (w.key, w.period)).collect();
    assert_eq!(
        by_period,
        [
            ("5h", 86_400),
            ("7d", 7 * 86_400),
            ("5h", 86_400),
            ("5h", 5 * 3600),
        ]
    );
}

fn render_agy_with_planted_claude_files(dir_name: &str) -> String {
    let root = common::tmp::Dir::new(dir_name);
    let (iso, cwd) = common::isolation(&root);
    // Plant Claude settings & account that must NOT leak into agy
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
    // Write separate bar.conf (Claude) and agy.conf (Antigravity)
    std::fs::create_dir_all(root.join("xdg/bar")).unwrap();
    std::fs::write(root.join("xdg/bar/bar.conf"), "set left \"CLAUDE-ONLY\"\n").unwrap();
    std::fs::write(
        root.join("xdg/bar/agy.conf"),
        concat!(
            "set left \"#{model}#{effort} │ #{ctx} │ #{modes} │ #{agents[names=1]} │ #{cost}\"\n",
            "set center \"#{usage[type=5h]} │ #{usage[type=7d]}\"\n",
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
        .write_stdin(AGY_PAYLOAD)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    strip_colors(&String::from_utf8_lossy(&out.stdout))
}

#[test]
fn agy_renders_placeholders_and_uses_terminal_width() {
    let text = render_agy_with_planted_claude_files("bar-agy-render-placeholders");
    for want in [
        "Gemini 4 Neon (High)",
        "ctx 14%",
        "sandbox",
        "agents 1 Codebase Researcher",
        "$0.42",
        "personal",
        "2h0m",
        "█",
    ] {
        assert!(text.contains(want), "missing {want:?} in {text:?}");
    }
    // terminal_width=111 right-aligns `personal` to 111 - 4 (bar's right margin)
    let first_line = text.lines().next().unwrap_or("");
    assert_eq!(
        hop_bar::style::visible_width(first_line),
        107,
        "expected right-alignment using terminal_width=111: {first_line:?}"
    );
}

#[test]
fn agy_ignores_claude_settings_and_bar_conf() {
    let text = render_agy_with_planted_claude_files("bar-agy-render-isolation");
    for forbidden in [
        "CLAUDE-ONLY",
        "[xhigh]",
        "[high]",
        "voice",
        "claude@example.com",
    ] {
        assert!(
            !text.contains(forbidden),
            "unexpected {forbidden:?} in {text:?}"
        );
    }
}

#[test]
fn agy_account_falls_back_to_gemini_api_key_not_anthropic() {
    let root = common::tmp::Dir::new("bar-agy-apikey");
    let (iso, cwd) = common::isolation(&root);
    std::fs::create_dir_all(root.join("xdg/bar")).unwrap();
    std::fs::write(root.join("xdg/bar/agy.conf"), "set left \"#{account}\"\n").unwrap();
    let payload = r#"{"product":"antigravity","model":{"display_name":"Gemini"}}"#;

    // ANTHROPIC_API_KEY alone must NOT show api-key for agy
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

    // GEMINI_API_KEY shows api-key for agy
    let out = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .env("GEMINI_API_KEY", "fake-gemini")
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
fn bar_config_env_overrides_harness_config_discovery() {
    let root = common::tmp::Dir::new("bar-config-env");
    let custom = root.join("custom.conf");
    std::fs::write(&custom, "set left \"CUSTOM\"\n").unwrap();
    let env = |k: &str| (k == "BAR_CONFIG").then(|| custom.display().to_string());
    let loaded = conf::load_layered_for(
        &env,
        root.path(),
        &root.join("kit"),
        harness::get(HarnessId::Antigravity).config_files(),
        None,
    );
    let conf::LoadResult::Ok(cfg) = loaded else {
        panic!("expected Ok, got {loaded:?}");
    };
    assert_eq!(cfg.left, "CUSTOM");
}

#[test]
fn agy_falls_back_to_bar_conf_when_agy_conf_absent() {
    let root = common::tmp::Dir::new("bar-agy-fallback");
    let bar_conf = root.join(".config/bar/bar.conf");
    std::fs::create_dir_all(bar_conf.parent().unwrap()).unwrap();
    std::fs::write(&bar_conf, "set left \"SHARED\"\n").unwrap();
    let loaded = conf::load_layered_for(
        &|_| None,
        root.path(),
        &root.join("kit"),
        harness::get(HarnessId::Antigravity).config_files(),
        None,
    );
    let conf::LoadResult::Ok(cfg) = loaded else {
        panic!("expected Ok, got {loaded:?}");
    };
    assert_eq!(cfg.left, "SHARED");
}

#[test]
fn render_usage_unit_resolves_agy_windows_directly() {
    let root = common::tmp::Dir::new("bar-agy-usage-unit");
    let cache = Cache::new(&root.join("state"));
    let s = session::parse(AGY_PAYLOAD);
    let cfg =
        conf::parse("set left \"#{usage[type=5h;view=pct]} #{usage[type=7d;view=pct]}\"").unwrap();
    let out = strip_colors(&render_with(&s, &cfg, Some(120), &ColdRunner, Some(&cache)));
    assert!(out.contains("75%"), "{out}");
    assert!(out.contains("90%"), "{out}");
    let _ = usage::pct_left(25.0);
}

#[test]
fn install_agy_writes_and_uninstalls_settings_json() {
    let root = common::tmp::Dir::new("bar-install-agy");
    let (iso, cwd) = common::isolation(&root);
    let settings = root.join("agy/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, "{\"colorScheme\": \"dark\"}\n").unwrap();

    Command::cargo_bin("bar")
        .unwrap()
        .envs(iso.clone())
        .current_dir(&cwd)
        .args(["install", "--agy", "--yes"])
        .assert()
        .success();

    let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(v["colorScheme"], json!("dark"));
    assert_eq!(v["statusLine"]["type"], json!("command"));
    assert!(
        v["statusLine"]["command"]
            .as_str()
            .is_some_and(|c| c.ends_with(" render")),
        "{v}"
    );

    // Uninstall removes statusLine and keeps other keys
    Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .current_dir(&cwd)
        .args(["install", "--agy", "--uninstall", "--yes"])
        .assert()
        .success();

    let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(v["colorScheme"], json!("dark"));
    assert!(v.get("statusLine").is_none(), "{v}");
    let _ = Path::new(&settings);
}
