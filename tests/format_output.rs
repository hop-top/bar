//! `--format` on the commands that print status lines, install and run the
//! tray: under `json` and `yaml` stdout is one document and the text for a
//! person goes to stderr.

// Unix fixtures (POSIX paths, shell scripts)
#![cfg(unix)]

mod common;
#[path = "common/render_fx.rs"]
mod render_fx;

use assert_cmd::Command;
use render_fx::Tmp;
use serde_json::Value;

struct Run {
    code: i32,
    out: String,
    err: String,
}

impl Run {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out)
            .unwrap_or_else(|e| panic!("{e}: {} / {}", self.out, self.err))
    }
}

/// `bar <args>` with every dir under `t`; `setup` may add fakes to the
/// isolated `PATH` dir first.
fn bar_with(t: &Tmp, args: &[&str], setup: impl FnOnce(&std::path::Path)) -> Run {
    let (iso, cwd) = common::isolation(t.path());
    setup(&t.path().join("fake-bin"));
    let o = Command::cargo_bin("bar")
        .unwrap()
        .envs(iso)
        .env("COLUMNS", "200")
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap();
    Run {
        code: o.status.code().unwrap_or(-1),
        out: String::from_utf8_lossy(&o.stdout).into_owned(),
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn bar(t: &Tmp, args: &[&str]) -> Run {
    bar_with(t, args, |_| {})
}

#[test]
fn preview_is_one_document() {
    let t = Tmp::new();
    let r = bar(&t, &["preview", "--format", "json"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let v = r.json();
    assert_eq!(v["state"], "early", "{v}");
    let p = &v["previews"][0];
    assert!(p["preset"].is_null(), "{v}");
    assert!(
        p["line"].as_str().is_some_and(|l| l.contains("#128")),
        "{v}"
    );
    // the default format is still the line itself
    let r = bar(&t, &["preview"]);
    assert!(r.out.contains("#128") && serde_json::from_str::<Value>(&r.out).is_err());
}

#[test]
fn preview_every_preset_lists_each() {
    let t = Tmp::new();
    let r = bar(&t, &["preview", "--preset", "--format", "json"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let v = r.json();
    let names: Vec<&str> = v["previews"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["preset"].as_str().unwrap())
        .collect();
    assert_eq!(names, hop_bar::presets::NAMES);
}

#[test]
fn preview_rejects_an_unknown_format() {
    let t = Tmp::new();
    let r = bar(&t, &["preview", "--format", "nope"]);
    assert_eq!(r.code, 2);
    assert!(r.out.is_empty(), "{}", r.out);
}

#[test]
fn prices_update_reports_the_result_as_data() {
    let t = Tmp::new();
    let out = t.path().join("neutral-cwd/prices.json");
    let o = out.display().to_string();
    let body = r#"{"p":{"models":{"m":{"cost":{"input":1,"output":2}}}}}"#;
    let r = bar_with(
        &t,
        &["prices", "update", "--out", &o, "--format", "json"],
        |bin| common::exe::write(&bin.join("curl"), format!("#!/bin/sh\necho '{body}'\n")),
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let v = r.json();
    assert_eq!(v["models"], 1, "{v}");
    assert_eq!(v["path"], o, "{v}");
    assert_eq!(v["written"], true, "{v}");
    assert!(out.is_file());
}

#[test]
fn prices_update_failure_is_the_error_envelope() {
    let t = Tmp::new();
    let r = bar(&t, &["prices", "update", "--format", "json"]);
    assert_ne!(r.code, 0);
    let v = r.json();
    assert!(v["message"].as_str().is_some_and(|m| !m.is_empty()), "{v}");
    assert_eq!(v["exit_code"], r.code, "{v}");
}

#[test]
fn click_install_hooks_only_dry_run_is_a_plan() {
    let t = Tmp::new();
    let r = bar(
        &t,
        &[
            "click",
            "install",
            "--hooks-only",
            "--dry-run",
            "--format",
            "json",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let v = r.json();
    assert_eq!(v["dry_run"], true, "{v}");
    assert_eq!(v["command"], "click install", "{v}");
    assert!(v["changes"].is_array(), "{v}");
    assert!(!r.err.trim().is_empty(), "text for a person goes to stderr");
    assert!(!t.path().join("claude").join("settings.json").exists());
}

#[test]
fn click_install_hooks_only_reports_the_result() {
    let t = Tmp::new();
    let r = bar(
        &t,
        &["click", "install", "--hooks-only", "--format", "json"],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let v = r.json();
    assert_eq!(v["command"], "click install", "{v}");
    assert_eq!(v["dry_run"], false, "{v}");
    assert!(t.path().join("claude").join("settings.json").is_file());
}

#[test]
fn tray_install_dry_run_is_a_plan() {
    let t = Tmp::new();
    let r = bar(&t, &["tray", "install", "--dry-run", "--format", "json"]);
    if r.code != 0 {
        // a platform without autostart: a usage error, still one envelope
        assert_eq!(r.json()["exit_code"], 2, "{}", r.out);
        return;
    }
    let v = r.json();
    assert_eq!(v["dry_run"], true, "{v}");
    assert_eq!(v["command"], "tray install", "{v}");
    assert!(!v["changes"].as_array().unwrap().is_empty(), "{v}");
    assert!(!t.path().join("state").exists());
}

#[test]
fn tray_stop_and_uninstall_report_as_data() {
    let t = Tmp::new();
    for cmd in ["stop", "uninstall"] {
        let r = bar(&t, &["tray", cmd, "--format", "json"]);
        assert_eq!(r.code, 0, "{cmd}: {}", r.err);
        let v = r.json();
        assert_eq!(v["command"], format!("tray {cmd}"), "{v}");
        assert!(v["messages"].is_array(), "{v}");
    }
    let r = bar(&t, &["tray", "stop"]);
    assert_eq!(r.out, "not running\n");
}

/// Not run for real: with a `bar-tray` beside `bar` a start would launch it.
#[test]
fn tray_start_checks_the_format_before_acting() {
    let t = Tmp::new();
    let r = bar(&t, &["tray", "start", "--format", "nope"]);
    assert_eq!(r.code, 2, "{}", r.err);
    assert!(r.out.is_empty(), "{}", r.out);
}

#[test]
fn tray_status_honours_format_as_json_does() {
    let t = Tmp::new();
    let old = bar(&t, &["tray", "status", "--json"]).json();
    let r = bar(&t, &["tray", "status", "--format", "json"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(r.json(), old);
    let y = bar(&t, &["tray", "status", "--format", "yaml"]);
    assert!(y.out.contains("installed: false"), "{}", y.out);
    let text = bar(&t, &["tray", "status"]);
    assert!(serde_json::from_str::<Value>(&text.out).is_err());
}

#[test]
fn tray_state_honours_format_as_json_does() {
    let t = Tmp::new();
    let old = bar(&t, &["tray", "state", "--json"]).json();
    let r = bar(&t, &["tray", "state", "--format", "json"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let v = r.json();
    assert_eq!(
        v.as_object().map(|o| o.keys().collect::<Vec<_>>()),
        old.as_object().map(|o| o.keys().collect::<Vec<_>>())
    );
    let text = bar(&t, &["tray", "state"]);
    assert!(serde_json::from_str::<Value>(&text.out).is_err());
}
