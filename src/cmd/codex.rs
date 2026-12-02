//! Newline-delimited JSON-RPC on stdin/stdout. Each resource read is independent.
use hop_bar::harness::codex::{state_dir, STATE};
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

const URI: &str = "ui://bar/footer";
const TOOL: &str = "statusline";
const MAX_REQUEST: u64 = 1024 * 1024;

// A slow project filesystem or config must not consume the host's one-second
// deadline. A separate render process also gives commands the thread's cwd.
fn render(state: &Value) -> Option<Value> {
    let thread = &state["thread"];
    let id = thread["id"].as_str().filter(|s| !s.is_empty())?;
    let mut cmd = Command::new(std::env::current_exe().ok()?);
    if let Some(cwd) = thread["workspace"]["cwd"]
        .as_str()
        .map(Path::new)
        .filter(|p| p.is_absolute())
    {
        cmd.current_dir(cwd);
    }
    let mut child = cmd
        .arg("render")
        .env("BAR_STATE_DIR", state_dir(id))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let data = json!({STATE: state});
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let result = (|| {
            serde_json::to_writer(&mut stdin, &data).ok()?;
            drop(stdin);
            let mut ansi = String::new();
            stdout.take(MAX_REQUEST).read_to_string(&mut ansi).ok()?;
            Some(hop_bar::codex_ui::from_ansi(
                ansi.trim_end_matches(['\n', '\r']),
            ))
        })();
        let _ = tx.send(result);
    });
    let result = rx.recv_timeout(Duration::from_millis(750)).ok().flatten();
    if result.is_none() {
        let _ = child.kill();
    }
    child.wait().ok()?.success().then_some(result).flatten()
}

fn dispatch(method: &str, p: &Value) -> Result<Value, (i32, &'static str)> {
    Ok(match method {
        "initialize" => {
            json!({"protocolVersion":"2025-06-18","serverInfo":{"name":"bar","version":env!("CARGO_PKG_VERSION")},"capabilities":{"resources":{},"tools":{}}})
        }
        "ping" => json!({}),
        "tools/list" => {
            json!({"tools":[{"name":TOOL,"title":"Bar","description":"Render the active thread's bar status line.","inputSchema":{"type":"object","properties":{}},"_meta":{"openai/ui":{"entrypoints":[{"type":"statusline","resourceUri":URI}]}}}]})
        }
        "resources/list" => {
            json!({"resources":[{"name":"footer","uri":URI,"mimeType":"application/json"}]})
        }
        "resources/templates/list" => json!({"resourceTemplates":[]}),
        "tools/call" if p["name"] == TOOL => json!({"content":[{"type":"text","text":URI}]}),
        "resources/read" if p["uri"] == URI => {
            let tree = render(&p["_meta"][STATE]).unwrap_or(Value::Null);
            json!({"contents":[{"uri":URI,"mimeType":"application/json","text":tree.to_string()}]})
        }
        "tools/call" | "resources/read" => return Err((-32602, "Invalid parameters")),
        _ => return Err((-32601, "Method not found")),
    })
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn reply(line: &[u8]) -> Option<Value> {
    let Ok(req) = serde_json::from_slice::<Value>(line) else {
        return Some(error(&Value::Null, -32700, "Parse error"));
    };
    let Some(method) = req["method"].as_str().filter(|_| req["jsonrpc"] == "2.0") else {
        return Some(error(&Value::Null, -32600, "Invalid request"));
    };
    let id = req.get("id")?;
    Some(match dispatch(method, &req["params"]) {
        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
        Err((code, msg)) => error(id, code, msg),
    })
}

fn run(mut input: impl BufRead, mut out: impl Write) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if input
            .by_ref()
            .take(MAX_REQUEST + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        let response = if line.len() as u64 > MAX_REQUEST {
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            Some(error(&Value::Null, -32600, "Request too large"))
        } else {
            reply(&line)
        };
        if let Some(r) = response {
            serde_json::to_writer(&mut out, &r)?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
    }
}

pub fn serve() {
    if let Err(err) = run(io::stdin().lock(), io::stdout().lock()) {
        if err.kind() != io::ErrorKind::BrokenPipe {
            eprintln!("bar codex: {err}");
        }
    }
}
