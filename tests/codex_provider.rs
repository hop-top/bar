mod common;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn discover_and_render_two_threads_on_one_connection() {
    let dir = common::tmp::Dir::new("codex-provider-thread-switch");
    let (env, cwd) = common::isolation(&dir.0);
    let config = dir.0.join("codex.conf");
    std::fs::write(&config, "set left \"#{model}\"\nset right \"\"\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_bar"))
        .arg("codex")
        .envs(env)
        .env("BAR_CONFIG", config)
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","method":"tools/list","id":1})
    )
    .unwrap();
    let uri = "ui://bar/footer";
    for name in ["Alpha", "Beta"] {
        let state =
            json!({"thread":{"id":name,"workspace":{"cwd":cwd},"model":{"display_name":name}}});
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","method":"resources/read","id":name,
            "params":{"uri":uri,"_meta":{hop_bar::harness::codex::STATE:state}}})
        )
        .unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies: Vec<Value> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(
        replies[0]["result"]["tools"][0]["_meta"]["openai/ui"]["entrypoints"][0]["resourceUri"],
        uri
    );
    for (reply, name) in replies[1..].iter().zip(["Alpha", "Beta"]) {
        let resource = &reply["result"]["contents"][0];
        assert_eq!(resource["uri"], uri);
        assert_eq!(resource["mimeType"], "application/json");
        let tree: Value = serde_json::from_str(resource["text"].as_str().unwrap()).unwrap();
        assert!(tree.to_string().contains(name), "{tree}");
    }
}
