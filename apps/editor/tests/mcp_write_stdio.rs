//! Process-level write-MCP stdio acceptance test against the live `luxury-editor` host.
//!
//! Launches `luxury-editor --project <tmp> --mcp-stdio --mcp-allow-write --mcp-allow-save`
//! so GUI owner lock, live 3D scene gateway, and MCP write/undo/save share one `CommandGateway`,
//! while stdout stays strictly newline-delimited JSON-RPC.
#![cfg(windows)]

use luxury_scene::Uuid;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const STEP_TIMEOUT: Duration = Duration::from_secs(20);

struct EditorMcpProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: mpsc::Receiver<String>,
    stderr: mpsc::Receiver<String>,
}

impl EditorMcpProcess {
    fn spawn(root: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_luxury-editor"))
            .arg("--project")
            .arg(root)
            .arg("--backend")
            .arg("vulkan")
            .arg("--mcp-stdio")
            .arg("--mcp-allow-write")
            .arg("--mcp-allow-save")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn luxury-editor write-MCP host");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let stderr = child.stderr.take().expect("stderr");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
        });
        let (tx_err, rx_err) = mpsc::channel();
        thread::spawn(move || {
            let mut text = String::new();
            if BufReader::new(stderr).read_to_string(&mut text).is_ok() {
                let _ = tx_err.send(text);
            }
        });
        Self {
            child,
            stdin: Some(stdin),
            stdout: rx,
            stderr: rx_err,
        }
    }

    fn send(&mut self, value: Value) {
        let stdin = self.stdin.as_mut().expect("open stdin");
        writeln!(stdin, "{value}").expect("write json-rpc");
        stdin.flush().expect("flush json-rpc");
    }

    fn recv(&self) -> Value {
        let line = self
            .stdout
            .recv_timeout(STEP_TIMEOUT)
            .expect("editor MCP response before deadline");
        assert!(
            !line.starts_with("event=") && !line.starts_with("GPU:"),
            "stdout must carry protocol JSON only, got: {line}"
        );
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("invalid stdout JSON ({e}): {line}"))
    }

    fn shutdown(mut self) -> (std::process::ExitStatus, String) {
        self.stdin.take();
        let deadline = Instant::now() + STEP_TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                let stderr = self
                    .stderr
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap_or_default();
                return (status, stderr);
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                panic!("luxury-editor did not exit cleanly after MCP EOF");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn temp_cube3d_project() -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let root = std::env::temp_dir().join(format!("luxury-editor-mcp-write-{}", Uuid::new_v4()));
    fs::create_dir(&root).expect("create temp dir");
    for file in ["luxury.project.json", "main.scene.json"] {
        fs::copy(source.join(file), root.join(file)).expect("copy fixture");
    }
    root
}

fn envelope_data(response: &Value) -> Value {
    assert!(response.get("error").is_none(), "{response}");
    assert_eq!(response["result"]["isError"], false, "{response}");
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .expect("result text");
    let env: Value = serde_json::from_str(text).expect("envelope JSON");
    assert_eq!(env["ok"], true, "{env}");
    env["data"].clone()
}

#[test]
#[ignore = "requires GPU window host (run via --ignored --test-threads=1)"]
fn editor_write_mcp_stdio_shares_gateway_applies_saves_undoes_and_exits_cleanly() {
    let root = temp_cube3d_project();
    let mut editor = EditorMcpProcess::spawn(&root);

    editor.send(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-editor-mcp-test", "version": "0"}
        }
    }));
    let init = editor.recv();
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");

    editor.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    editor.send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}));
    let listed = editor.recv();
    let tool_names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(tool_names.contains(&"scene.apply"));
    assert!(tool_names.contains(&"scene.undo"));
    assert!(tool_names.contains(&"scene.save"));
    assert!(!tool_names.contains(&"entity.delete"));

    editor.send(json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {"name": "host.info", "arguments": {}}
    }));
    let info = envelope_data(&editor.recv());
    assert_eq!(info["owner_mode"], "editor");
    assert_eq!(info["dirty"], false);
    let session_id = info["session_id"].as_str().unwrap().to_owned();
    let scene_id = info["scene_id"].as_str().unwrap().to_owned();

    // Move Player body via scene.apply (`set_body3d`).
    let player_id = "7a8c9d0e-1f2a-4b73-c4d5-e6f7a8b90932";
    let key1 = Uuid::new_v4().to_string();
    editor.send(json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "scene.apply",
            "arguments": {
                "session_id": session_id,
                "scene_id": scene_id,
                "expected_revision": "0",
                "request_key": key1,
                "operations": [{
                    "op": "set_body3d",
                    "body_id": player_id,
                    "center": [2.25, 1.0, -0.5]
                }]
            }
        }
    }));
    let applied = envelope_data(&editor.recv());
    assert_eq!(applied["revision_after"], "1");
    let undo_id = applied["undo_id"].as_str().unwrap().to_owned();

    // Persist to disk via scene.save.
    let key2 = Uuid::new_v4().to_string();
    editor.send(json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {
            "name": "scene.save",
            "arguments": {
                "session_id": session_id,
                "scene_id": scene_id,
                "expected_revision": "1",
                "request_key": key2
            }
        }
    }));
    let saved = envelope_data(&editor.recv());
    assert_eq!(saved["persisted_revision"], "1");
    let saved_text = fs::read_to_string(root.join("main.scene.json")).expect("read saved scene");
    assert!(
        saved_text.contains("2.25"),
        "saved scene missing updated center"
    );

    // Undo and re-save back to clean baseline.
    let key3 = Uuid::new_v4().to_string();
    editor.send(json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": {
            "name": "scene.undo",
            "arguments": {
                "session_id": session_id,
                "scene_id": scene_id,
                "expected_revision": "1",
                "request_key": key3,
                "undo_id": undo_id
            }
        }
    }));
    let undone = envelope_data(&editor.recv());
    assert_eq!(undone["revision_after"], "2");

    let (status, stderr) = editor.shutdown();
    assert!(
        status.success(),
        "editor exited with {status}; stderr:\n{stderr}"
    );
    assert!(stderr.contains("mode=editor"));

    let _ = fs::remove_dir_all(&root);
}
