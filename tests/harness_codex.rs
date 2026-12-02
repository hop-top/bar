#[cfg(unix)]
mod common;

#[cfg(unix)]
use assert_cmd::Command;
use hop_bar::{
    harness::{codex::STATE, HarnessId},
    session::parse,
};
use serde_json::json;

#[test]
fn maps_resource_metadata_and_keeps_context_separate_from_totals() {
    let state = json!({"app":{"cli_version":"0.172.0"},"thread":{"id":"alpha","name":"demo",
        "workspace":{"cwd":"/tmp/demo"},"model":{"display_name":"Example","id":"example","reasoning_level":"high"},
        "permissions":{"type":"managed"},"usage":{"context":{"used_tokens":7,"used_percentage":12,"context_window_size":60},
        "total":{"total_input_tokens":99,"output_tokens":17}}},
        "account":{"rate_limits":[{"limit_id":"codex","primary_limit":{"used_percent":102,"window_minutes":300,"resets_at":1893456000}}]}});
    let s = parse(&json!({STATE:state}).to_string());
    assert_eq!(s.harness, HarnessId::Codex);
    assert_eq!(
        (s.model.as_str(), s.effort.as_str(), s.name.as_str()),
        ("Example", "high", "demo")
    );
    assert_eq!(
        (s.session_id.as_str(), s.cwd.as_str(), s.version.as_str()),
        ("alpha", "/tmp/demo", "0.172.0")
    );
    assert_eq!(
        (
            s.context_tokens,
            s.total_input_tokens,
            s.total_output_tokens
        ),
        (Some(7), Some(99), Some(17))
    );
    assert_eq!(s.sandbox_enabled, Some(true));
    assert_eq!(s.usage_windows[0].used_percentage, 102.);
}

#[test]
fn tolerates_partial_and_malformed_state_without_guessing_host() {
    let s = parse(
        &json!({STATE:{"thread":{"usage":{"context":{"used_tokens":-3,"used_percentage":999}}}}})
            .to_string(),
    );
    assert_eq!(s.harness, HarnessId::Codex);
    assert_eq!(
        (s.context_tokens, s.context_used, s.sandbox_enabled),
        (None, None, None)
    );
    assert!(s.usage_windows.is_empty());
    assert_eq!(parse(r#"{"thread":{}}"#).harness, HarnessId::Claude);
    assert_eq!(
        parse(r#"{"product":"antigravity"}"#).harness,
        HarnessId::Antigravity
    );
}

#[cfg(unix)]
#[test]
fn install_codex_updates_config_toml_preserves_comments_and_uninstalls() {
    let root = common::tmp::Dir::new("bar-install-codex");
    let (iso, cwd) = common::isolation(&root);
    let cfg = root.join("codex/config.toml");
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    let initial = concat!(
        "# user comment\n",
        "[features]\n",
        "js_repl = false\n",
        "\n",
        "[mcp_servers.paper]\n",
        "command = \"/bin/paper\"\n",
        "\n",
        "[tui]\n",
        "theme = \"solarized-light\"\n",
    );
    std::fs::write(&cfg, initial).unwrap();

    Command::cargo_bin("bar")
        .unwrap()
        .envs(iso.clone())
        .current_dir(&cwd)
        .args(["install", "--codex", "--yes"])
        .assert()
        .success();

    let after = std::fs::read_to_string(&cfg).unwrap();
    assert!(after.contains("# user comment"), "{after}");
    assert!(after.contains("js_repl = false"), "{after}");
    assert!(
        after.contains("tui_extensions_statusline = true"),
        "{after}"
    );
    assert!(after.contains("[mcp_servers.bar]"), "{after}");
    assert!(after.contains("args = [\"codex\"]"), "{after}");
    assert!(after.contains("theme = \"solarized-light\""), "{after}");
    assert!(
        after.contains(r#"status_line_provider = { server = "bar", tool = "statusline" }"#),
        "{after}"
    );

    // Second run is a no-op
    let second = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso.clone())
        .current_dir(&cwd)
        .args(["install", "--codex", "--yes"])
        .output()
        .unwrap();
    assert!(second.status.success());
    assert!(
        String::from_utf8_lossy(&second.stdout).contains("already up to date"),
        "{second:?}"
    );

    // Uninstall removes bar's section and provider, keeping other settings
    Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .current_dir(&cwd)
        .args(["install", "--codex", "--uninstall", "--yes"])
        .assert()
        .success();
    let cleaned = std::fs::read_to_string(&cfg).unwrap();
    assert!(cleaned.contains("# user comment"), "{cleaned}");
    assert!(cleaned.contains("[mcp_servers.paper]"), "{cleaned}");
    assert!(cleaned.contains("theme = \"solarized-light\""), "{cleaned}");
    assert!(!cleaned.contains("[mcp_servers.bar]"), "{cleaned}");
    assert!(!cleaned.contains("status_line_provider"), "{cleaned}");
}

#[cfg(unix)]
#[test]
fn install_codex_dry_run_writes_nothing_and_help_hides_codex_subcommand() {
    let root = common::tmp::Dir::new("bar-install-codex-dry");
    let (iso, cwd) = common::isolation(&root);
    let cfg = root.join("codex/config.toml");

    let dry = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .current_dir(&cwd)
        .args(["install", "--codex", "--dry-run"])
        .output()
        .unwrap();
    assert!(dry.status.success(), "{dry:?}");
    assert!(!cfg.exists(), "dry-run must not create config.toml");

    let help = Command::cargo_bin("bar")
        .unwrap()
        .arg("--help")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(
        !text.lines().any(|l| l.trim_start().starts_with("codex ")),
        "internal codex subcommand should be hidden from --help: {text}"
    );
}
