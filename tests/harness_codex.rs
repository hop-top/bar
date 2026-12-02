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
