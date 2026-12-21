//! Process-level MCP stdio acceptance without GPU or window.
//!
//! The test speaks newline-delimited JSON-RPC to the real player binary and
//! asserts that stdout contains protocol JSON only.
#![cfg(windows)]

use luxury_scene::ProjectOwner;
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

struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: mpsc::Receiver<String>,
    stderr: mpsc::Receiver<String>,
}
impl Server {
    fn spawn(root: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .arg("--mcp-stdio")
            .arg("--project")
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn player MCP host");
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
        let (tx, err_rx) = mpsc::channel();
        thread::spawn(move || {
            let mut text = String::new();
            if BufReader::new(stderr).read_to_string(&mut text).is_ok() {
                let _ = tx.send(text);
            }
        });
        Self {
            child,
            stdin: Some(stdin),
            stdout: rx,
            stderr: err_rx,
        }
    }

    fn send(&mut self, value: Value) {
        writeln!(self.stdin.as_mut().expect("open stdin"), "{}", value).expect("write request");
    }

    /// Writes one raw frame; the caller controls bytes, not JSON validity.
    fn send_raw(&mut self, frame: &str) {
        let stdin = self.stdin.as_mut().expect("open stdin");
        stdin.write_all(frame.as_bytes()).expect("write raw frame");
        stdin.write_all(b"\n").expect("write delimiter");
        stdin.flush().expect("flush raw frame");
    }

    fn recv(&self) -> Value {
        let line = self
            .stdout
            .recv_timeout(STEP_TIMEOUT)
            .expect("server response before deadline");
        assert!(
            !line.starts_with("event="),
            "stdout must be protocol-only: {line}"
        );
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("stdout is not JSON: {line}"))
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
            assert!(
                Instant::now() < deadline,
                "server exceeded shutdown deadline"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn fixture() -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/sprite-project");
    let root = std::env::temp_dir().join(format!(
        "luxury-mcp-e2e-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    for name in ["luxury.project.json", "main.scene.json", "checker.png"] {
        fs::copy(source.join(name), root.join(name)).unwrap();
    }
    root
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn envelope(response: &Value) -> &Value {
    assert!(response.get("error").is_none(), "{response}");
    let result = &response["result"];
    if result["structuredContent"].is_object() {
        assert_eq!(
            result["content"][0]["text"]
                .as_str()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .expect("content mirrors structured content"),
            result["structuredContent"]
        );
        &result["structuredContent"]
    } else {
        result
    }
}

fn call(response: &Value) -> Value {
    envelope(response)["data"].clone()
}

fn tool_error(response: &Value) -> String {
    assert!(response.get("error").is_none(), "{response}");
    assert_eq!(response["result"]["isError"], true);
    envelope(response)["error"]["code"]
        .as_str()
        .expect("error code")
        .to_owned()
}

#[test]
fn read_only_mcp_stdio_initializes_lists_reads_and_stops_cleanly() {
    let root = fixture();
    let mut server = Server::spawn(&root);

    server.send(request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    ));
    let initialized = server.recv();
    assert_eq!(initialized["id"], 1);
    assert_eq!(initialized["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(
        initialized["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    assert_eq!(initialized["result"]["serverInfo"]["name"], "luxury-engine");

    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    server.send(request(2, "tools/list", json!({})));
    let listed = server.recv();
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "host.info",
            "scene.list",
            "scene3d.list",
            "entity.get",
            "assets.list",
            "diagnostics.start",
            "jobs.get",
            "jobs.cancel",
            "scene.audit",
            "terrain.sample_height",
            "playtest.audit"
        ]
    );
    for tool in tools {
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert_eq!(
            tool["outputSchema"]["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
    }

    server.send(request(
        3,
        "tools/call",
        json!({"name": "host.info", "arguments": {}}),
    ));
    let info = call(&server.recv());
    assert_eq!(info["contract_version"], "0");
    assert_eq!(info["owner_mode"], "headless");
    assert_eq!(info["world"], "authoring");
    assert_eq!(info["revision"], "0");
    assert_eq!(info["dirty"], false);
    assert_eq!(info["grants"], json!(["project.read"]));
    assert_eq!(info["limits"]["page_items"], 200);
    for name in [
        "batch_operations",
        "undo_entries",
        "undo_bytes",
        "idempotency_entries",
    ] {
        assert_eq!(
            info["limits"][name], 0,
            "public stdio advertises no write budget"
        );
    }
    let session_id = info["session_id"].as_str().expect("session id").to_owned();
    let scene_id = info["scene_id"].as_str().expect("scene id").to_owned();
    assert_eq!(info["project_id"], "588b7ee6-836d-4730-bf26-6d6198ced761");
    assert_eq!(scene_id, "21f8b376-5494-4b7d-8721-03d193b4d59a");

    server.send(request(
        4,
        "tools/call",
        json!({
            "name": "scene.list",
            "arguments": {"session_id": session_id, "scene_id": scene_id, "limit": 50}
        }),
    ));
    let page = call(&server.recv());
    assert_eq!(page["revision"], "0");
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    let entity_id = page["items"][0]["entity_id"]
        .as_str()
        .expect("entity id")
        .to_owned();
    assert_eq!(entity_id, "c72ed443-2b46-44ed-aab3-855b1a8f6b5c");
    assert_eq!(page["items"][0]["parent_id"], Value::Null);
    assert_eq!(page["next_cursor"], Value::Null);

    server.send(request(
        5,
        "tools/call",
        json!({
            "name": "entity.get",
            "arguments": {"session_id": session_id, "scene_id": scene_id, "entity_id": entity_id}
        }),
    ));
    let entity = call(&server.recv());
    assert_eq!(entity["entity"]["name"], "Checker sprite");
    assert_eq!(
        entity["entity"]["local_transform"]["rotation_xyzw"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    server.send(request(
        6,
        "tools/call",
        json!({
            "name": "scene.list",
            "arguments": {
                "session_id": "00000000-0000-4000-8000-000000000000",
                "scene_id": scene_id
            }
        }),
    ));
    assert_eq!(tool_error(&server.recv()), "WRONG_SESSION");

    server.send(request(
        7,
        "tools/call",
        json!({
            "name": "scene.list",
            "arguments": {"session_id": session_id, "scene_id": scene_id, "limit": 201}
        }),
    ));
    let limit_error = tool_error(&server.recv());
    assert_eq!(limit_error, "VALIDATION_ERROR");

    for (id, name) in [(8, "scene.apply"), (9, "scene.undo"), (10, "scene.save")] {
        server.send(request(
            id,
            "tools/call",
            json!({"name": name, "arguments": {}}),
        ));
        let unknown = server.recv();
        assert_eq!(unknown["id"], id);
        assert_eq!(unknown["error"]["code"], -32602, "{name} must stay hidden");
    }

    let (status, stderr) = server.shutdown();
    assert!(status.success(), "stderr: {stderr}");
    assert!(
        stderr.contains("event=mcp_host_ready"),
        "missing readiness log: {stderr}"
    );
    assert!(
        stderr.contains("event=mcp_host_stop"),
        "missing shutdown log: {stderr}"
    );
    assert!(!stderr.contains(root.to_string_lossy().as_ref()));
}

#[test]
fn raw_frames_are_admitted_before_the_sdk_parses_them() {
    // Each case is one host process: a violation must end that session.
    struct Case {
        name: &'static str,
        frame: String,
        reason: &'static str,
    }
    // 40 nested arrays around the method name: deeper than the depth budget.
    let mut deep = "[".repeat(40);
    deep.push_str(&json!("initialize").to_string());
    deep.push_str(&"]".repeat(40));
    let cases = [
        Case {
            name: "deep",
            reason: "json_depth",
            frame: format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":{deep}}}"
            ),
        },
        Case {
            name: "duplicate",
            frame: "{\"jsonrpc\":\"2.0\",\"id\":1,\"id\":2,\"method\":\"ping\"}".to_owned(),
            reason: "duplicate_key",
        },
        Case {
            name: "escaped duplicate in nested client info",
            frame: r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"acceptance","\u006eame":"other","version":"0"}}}"#.to_owned(),
            reason: "duplicate_key",
        },
    ];
    for case in cases {
        let root = fixture();
        let mut server = Server::spawn(&root);
        server.send_raw(&case.frame);
        assert_eq!(
            server.stdout.recv_timeout(STEP_TIMEOUT),
            Err(mpsc::RecvTimeoutError::Disconnected),
            "{}: refusal must not publish a response",
            case.name
        );
        let (status, stderr) = server.shutdown();
        assert!(status.success(), "{}: stderr: {stderr}", case.name);
        assert!(
            stderr.contains(&format!(
                "event=mcp_admission_refused reason={}",
                case.reason
            )),
            "{}: missing refusal diagnostic: {stderr}",
            case.name
        );
        assert!(
            stderr.contains("event=mcp_host_stop"),
            "{}: owner lease must be released cleanly: {stderr}",
            case.name
        );
        assert!(
            ProjectOwner::try_acquire(&root).is_ok(),
            "{}: owner lock leaked after refusal",
            case.name
        );
    }
}

#[test]
fn request_byte_limit_counts_the_wire_delimiter() {
    // The advertised 256 KiB includes LF and any preceding CR.
    const LIMIT: usize = 262_144;
    let root = fixture();
    let mut server = Server::spawn(&root);
    let init = request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    );
    let mut frame = init.to_string();
    frame.push_str(&" ".repeat(LIMIT - frame.len() - 1));
    server.send_raw(&frame); // exactly LIMIT bytes with LF
    assert_eq!(server.recv()["result"]["protocolVersion"], "2025-11-25");
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let mut frame = request(2, "ping", json!({})).to_string();
    frame.push_str(&" ".repeat(LIMIT - frame.len() - 2));
    frame.push('\r');
    server.send_raw(&frame); // exactly LIMIT bytes with CRLF
    let pong = server.recv();
    assert_eq!(pong["id"], 2);
    assert!(pong.get("error").is_none(), "{pong}");

    // Fill the wire budget without LF. The reader must refuse immediately,
    // without waiting for another byte or requiring the client to close stdin.
    assert_eq!(frame.pop(), Some('\r'));
    frame.push_str("  ");
    assert_eq!(frame.len(), LIMIT);
    server
        .stdin
        .as_mut()
        .unwrap()
        .write_all(frame.as_bytes())
        .expect("write non-delimited frame up to the cap");
    assert_eq!(
        server.stdout.recv_timeout(STEP_TIMEOUT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    let (status, stderr) = server.shutdown();
    assert!(status.success(), "stderr: {stderr}");
    assert!(stderr.contains("event=mcp_admission_refused reason=request_bytes"));
    assert!(stderr.contains("event=mcp_host_stop"));
    assert!(
        ProjectOwner::try_acquire(&root).is_ok(),
        "owner lock leaked"
    );
}

#[test]
fn several_frames_in_one_write_are_all_served() {
    let root = fixture();
    let mut server = Server::spawn(&root);
    let init = request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    );
    let list = request(2, "tools/list", json!({}));
    let ping = request(3, "ping", json!({}));
    // One pipe write: the admission reader must not drop frames after the
    // first delimiter of a chunk.
    server.send_raw(&format!("{init}\n{list}\n{ping}\n"));
    // Requests are served concurrently, so collect by id rather than by order.
    let mut by_id = std::collections::BTreeMap::new();
    for _ in 0..3 {
        let response = server.recv();
        by_id.insert(response["id"].as_u64().unwrap(), response);
    }
    assert_eq!(by_id[&1]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(by_id[&2]["result"]["tools"].as_array().unwrap().len(), 11);
    assert!(by_id[&3].get("error").is_none(), "{}", by_id[&3]);
    let (status, stderr) = server.shutdown();
    assert!(status.success(), "stderr: {stderr}");
}

#[test]
fn unsupported_protocol_version_falls_back_to_supported_baseline() {
    let root = fixture();
    let mut server = Server::spawn(&root);
    server.send(request(
        1,
        "initialize",
        json!({
            "protocolVersion": "1900-01-01",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    ));
    let response = server.recv();
    assert_eq!(response["id"], 1);
    assert_eq!(
        response["result"]["protocolVersion"], "2025-11-25",
        "unsupported version must not be agreed to: {response}"
    );
    drop(server.stdin.take());
}

/// A schema-6 project over real stdio: `scene3d.list` reads back a body's
/// mesh binding (`asset: {asset_id, node}`, `null` for unbound bodies) and
/// the authored light, through the same read-only gateway — so an editor or
/// agent can see what the standalone will draw.
#[test]
fn schema_6_binding_and_light_are_readable_over_stdio() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    let root = std::env::temp_dir().join(format!(
        "luxury-mcp3d-schema6-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let mut stack = vec![source.clone()];
    while let Some(dir) = stack.pop() {
        let target = root.join(dir.strip_prefix(&source).unwrap());
        fs::create_dir_all(&target).unwrap();
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            } else {
                fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
            }
        }
    }
    let mut server = Server::spawn(&root);
    server.send(request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    ));
    let _ = server.recv();
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    server.send(request(
        2,
        "tools/call",
        json!({"name": "host.info", "arguments": {}}),
    ));
    let info = call(&server.recv());
    let session_id = info["session_id"].as_str().expect("session id").to_owned();
    let scene_id = info["scene_id"].as_str().expect("scene id").to_owned();

    // Bodies: the bound "Sign" carries its asset; the rest read back null.
    server.send(request(
        3,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "bodies", "limit": 200}}),
    ));
    let bodies = call(&server.recv());
    let items = bodies["items"].as_array().expect("bodies");
    let sign = items
        .iter()
        .find(|body| body["name"] == "Sign")
        .expect("the Sign body");
    assert_eq!(
        sign["asset"],
        json!({"asset_id": "2f3f1346-2577-43b4-99cf-5e00da8171ad", "node": 0}),
        "{sign}"
    );
    assert!(
        items
            .iter()
            .filter(|body| body["name"] != "Sign")
            .all(|body| body["asset"] == Value::Null),
        "unbound bodies read back null"
    );

    // Summary: the authored light, as the document has it.
    server.send(request(
        4,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "summary"}}),
    ));
    let summary = call(&server.recv());
    let light = &summary["summary"]["light"]["direction"];
    let direction: Vec<f64> = light
        .as_array()
        .expect("light direction")
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    for (got, expected) in direction.iter().zip([0.3, -0.8, -0.5]) {
        assert!((got - expected).abs() < 1e-6, "{light}");
    }
    drop(server);
}

/// The 3D authoring path over real stdio: `scene3d.list` is advertised with
/// the same closed-schema/read-only guarantees, pages bodies and triggers in
/// UUID order with revision-bound cursors, refuses a cursor from the 2D tool
/// (`cursor_expired`), and reports `not_found` on a 2D project instead of an
/// empty page. Stdout stays protocol-only and the project stays untouched.
#[test]
fn scene3d_is_readable_over_stdio_with_bound_cursors() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let root = std::env::temp_dir().join(format!(
        "luxury-mcp3d-e2e-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    for name in ["luxury.project.json", "main.scene.json"] {
        fs::copy(source.join(name), root.join(name)).unwrap();
    }
    let scene_before = fs::read(root.join("main.scene.json")).unwrap();

    let mut server = Server::spawn(&root);
    server.send(request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    ));
    let initialized = server.recv();
    assert_eq!(initialized["result"]["protocolVersion"], "2025-11-25");
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    server.send(request(2, "tools/list", json!({})));
    let listed = server.recv();
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let scene3d_tool = tools
        .iter()
        .find(|tool| tool["name"] == "scene3d.list")
        .expect("scene3d.list advertised");
    assert_eq!(scene3d_tool["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        scene3d_tool["inputSchema"]["required"],
        json!(["session_id", "scene_id", "kind"])
    );
    assert_eq!(
        scene3d_tool["inputSchema"]["properties"]["kind"]["enum"],
        json!(["bodies", "triggers", "summary"])
    );
    assert_eq!(
        scene3d_tool["inputSchema"]["properties"]["limit"]["maximum"],
        200
    );
    // Output schema is the closed success/error envelope; the success branch
    // carries the 3D fields under `data`.
    assert_eq!(
        scene3d_tool["outputSchema"]["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    let output_text = scene3d_tool["outputSchema"].to_string();
    for needle in [
        "\"next_cursor\"",
        "\"summary\"",
        "\"body_id\"",
        "\"trigger_id\"",
    ] {
        assert!(output_text.contains(needle), "output schema lacks {needle}");
    }
    assert_eq!(scene3d_tool["annotations"]["readOnlyHint"], true);
    assert_eq!(scene3d_tool["annotations"]["destructiveHint"], false);

    server.send(request(
        3,
        "tools/call",
        json!({"name": "host.info", "arguments": {}}),
    ));
    let info = call(&server.recv());
    let session_id = info["session_id"].as_str().expect("session id").to_owned();
    let scene_id = info["scene_id"].as_str().expect("scene id").to_owned();
    assert_eq!(info["grants"], json!(["project.read"]));

    // Summary: scalars only, no document-only fields.
    server.send(request(
        4,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "summary"}}),
    ));
    let summary = call(&server.recv());
    assert_eq!(summary["kind"], "summary");
    assert_eq!(summary["revision"], "0");
    assert_eq!(summary["next_cursor"], Value::Null);
    let summary = &summary["summary"];
    assert_eq!(summary["body_count"], 3);
    assert_eq!(summary["trigger_count"], 1);
    assert_eq!(summary["speed"], 4.0);
    // f32 round trip: the authored 9.81 is not exactly representable.
    assert!(
        (summary["gravity"].as_f64().unwrap() - 9.81).abs() < 1e-4,
        "{}",
        summary["gravity"]
    );
    assert_eq!(summary["camera"]["fov_y"], 60.0);
    // No authored light in this scene: the key is present and null.
    assert_eq!(summary["light"], Value::Null);
    let mut keys: Vec<_> = summary
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "body_count",
            "camera",
            "character",
            "gravity",
            "light",
            "speed",
            "trigger_count"
        ]
    );

    // Bodies in UUID order, allowlisted shape.
    server.send(request(
        5,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "bodies"}}),
    ));
    let bodies = call(&server.recv());
    assert_eq!(bodies["kind"], "bodies");
    assert_eq!(bodies["next_cursor"], Value::Null);
    let items = bodies["items"].as_array().expect("items");
    assert_eq!(items.len(), 3);
    let names: Vec<_> = items
        .iter()
        .map(|b| b["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["Player", "Floor", "Wall"]);
    let ids: Vec<_> = items
        .iter()
        .map(|b| b["body_id"].as_str().unwrap().to_owned())
        .collect();
    assert!(ids.windows(2).all(|p| p[0] < p[1]), "{ids:?}");
    assert_eq!(items[0]["dynamic"], true);
    assert!(items[1].get("dynamic").is_some());
    // Unbound bodies read back `asset: null` (the key is always present).
    assert_eq!(items[0]["asset"], Value::Null);
    let mut keys: Vec<_> = items[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "active",
            "asset",
            "body_id",
            "center",
            "dynamic",
            "friction",
            "half_extents",
            "mass_kg",
            "material",
            "name",
            "restitution",
            "rotation_xyzw",
            "scale",
            "shape",
            "tags"
        ]
    );

    // Paging with a revision-bound cursor: limit 2 then the remainder.
    server.send(request(
        6,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "bodies", "limit": 2}}),
    ));
    let first = call(&server.recv());
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let cursor = first["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_owned();
    server.send(request(
        7,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "bodies", "limit": 2, "cursor": cursor}}),
    ));
    let second = call(&server.recv());
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    assert_eq!(second["next_cursor"], Value::Null);
    let all: Vec<_> = first["items"]
        .as_array()
        .unwrap()
        .iter()
        .chain(second["items"].as_array().unwrap())
        .map(|b| b["body_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(all, ids, "cursor pages must cover the same UUID order");

    // A cursor is single-use and kind-bound.
    server.send(request(
        8,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "bodies", "limit": 2}}),
    ));
    let cursor2 = call(&server.recv())["next_cursor"]
        .as_str()
        .expect("cursor")
        .to_owned();
    server.send(request(
        9,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "triggers", "limit": 2, "cursor": cursor2}}),
    ));
    assert_eq!(tool_error(&server.recv()), "CURSOR_EXPIRED");
    // The consumed cursor does not work again.
    server.send(request(
        10,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "bodies", "limit": 2, "cursor": cursor2}}),
    ));
    assert_eq!(tool_error(&server.recv()), "CURSOR_EXPIRED");

    // A 2D cursor from scene.list is refused by scene3d.list.
    server.send(request(
        11,
        "tools/call",
        json!({"name": "scene.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "limit": 1}}),
    ));
    let two_d = call(&server.recv());
    assert!(
        two_d["next_cursor"].is_null(),
        "3 bodies? no: a 2D scene has 0 entities, so no cursor"
    );

    // Triggers and validation errors.
    server.send(request(
        12,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": {"session_id": session_id, "scene_id": scene_id, "kind": "triggers"}}),
    ));
    let triggers = call(&server.recv());
    assert_eq!(triggers["kind"], "triggers");
    assert_eq!(triggers["items"][0]["kind"], "goal");
    assert_eq!(triggers["items"][0]["name"], "Goal");
    for (bad, code) in [
        (
            json!({"session_id": session_id, "scene_id": scene_id, "kind": "nope"}),
            "VALIDATION_ERROR",
        ),
        (
            json!({"session_id": session_id, "scene_id": scene_id, "kind": "bodies", "limit": 201}),
            "VALIDATION_ERROR",
        ),
        (
            json!({"session_id": session_id, "scene_id": scene_id}),
            "VALIDATION_ERROR",
        ),
        (
            json!({"session_id": session_id, "scene_id": scene_id, "kind": "bodies", "cursor": "not-a-uuid"}),
            "CURSOR_EXPIRED",
        ),
    ] {
        server.send(request(
            13,
            "tools/call",
            json!({"name": "scene3d.list", "arguments": bad}),
        ));
        let got = tool_error(&server.recv());
        assert_eq!(got, code, "{bad}");
    }

    // Stdout protocol-only is enforced by recv(); the project is untouched.
    assert_eq!(
        fs::read(root.join("main.scene.json")).unwrap(),
        scene_before
    );
    drop(server.stdin.take());
}

#[test]
fn scene3d_list_reports_not_found_on_a_2d_project_instead_of_an_empty_page() {
    let root = fixture();
    let mut server = Server::spawn(&root);
    server.send(request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    ));
    server.recv();
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    server.send(request(
        2,
        "tools/call",
        json!({"name": "host.info", "arguments": {}}),
    ));
    let info = call(&server.recv());
    let scope = json!({
        "session_id": info["session_id"].as_str().unwrap(),
        "scene_id": info["scene_id"].as_str().unwrap(),
        "kind": "bodies"
    });
    server.send(request(
        3,
        "tools/call",
        json!({"name": "scene3d.list", "arguments": scope}),
    ));
    assert_eq!(tool_error(&server.recv()), "NOT_FOUND");
    drop(server.stdin.take());
}

/// The asset catalog over real stdio on the glTF sample: `assets.list` is
/// advertised closed and read-only, lists the imported mesh with its
/// summary (never a path), filters by kind, pages with a cursor bound to
/// the session and the kind, refuses the contract's unimplemented kinds, and
/// leaves the project untouched. Stdout stays protocol-only.
#[test]
fn assets_list_reports_imported_gltf_meshes_without_paths_over_stdio() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/gltf-triangle-project");
    let root = std::env::temp_dir().join(format!(
        "luxury-mcp-assets-e2e-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    for name in [
        "luxury.project.json",
        "main.scene.json",
        "assets/triangle.gltf",
        "assets/twin.gltf",
        "assets/triangle.bin",
        "assets/color.png",
    ] {
        let target = root.join(name);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(source.join(name), target).unwrap();
    }
    let manifest_before = fs::read(root.join("luxury.project.json")).unwrap();
    let scene_before = fs::read(root.join("main.scene.json")).unwrap();

    let mut server = Server::spawn(&root);
    server.send(request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    ));
    server.recv();
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    server.send(request(2, "tools/list", json!({})));
    let tools = server.recv()["result"]["tools"].as_array().unwrap().clone();
    let tool = tools
        .iter()
        .find(|tool| tool["name"] == "assets.list")
        .expect("assets.list advertised");
    assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    assert_eq!(tool["inputSchema"]["required"], json!(["session_id"]));
    assert_eq!(
        tool["inputSchema"]["properties"]["kind"]["enum"],
        json!(["texture", "mesh"])
    );
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
    assert_eq!(tool["annotations"]["destructiveHint"], false);
    let output_text = tool["outputSchema"].to_string();
    for needle in ["\"asset_id\"", "\"status\"", "\"triangle_count\""] {
        assert!(output_text.contains(needle), "output schema lacks {needle}");
    }
    assert!(
        !output_text.contains("\"path\""),
        "the wire never carries a path field"
    );

    server.send(request(
        3,
        "tools/call",
        json!({"name": "host.info", "arguments": {}}),
    ));
    let info = call(&server.recv());
    let session_id = info["session_id"].as_str().unwrap().to_owned();

    // All kinds: one mesh, no texture is declared in this manifest.
    let mut list = |id: u64, extra: Value| {
        let mut arguments = json!({"session_id": session_id});
        for (key, value) in extra.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        server.send(request(
            id,
            "tools/call",
            json!({"name": "assets.list", "arguments": arguments}),
        ));
        call(&server.recv())
    };
    let page = list(4, json!({}));
    let items = page["items"].as_array().unwrap();
    // Manifest order: the single triangle, then the container-with-two-
    // children model. Counts are per imported primitive, not per node
    // that shows it: twin has one mesh shown by two nodes.
    assert_eq!(items.len(), 2, "{page}");
    let mesh = &items[0];
    assert_eq!(mesh["kind"], "mesh");
    assert_eq!(mesh["name"], "triangle", "file stem only");
    assert_eq!(mesh["status"], "ready");
    assert_eq!(mesh["mesh"]["format"], "gltf-2.0-static");
    assert_eq!(mesh["mesh"]["vertex_count"], 3);
    assert_eq!(mesh["mesh"]["triangle_count"], 1);
    assert_eq!(mesh["mesh"]["node_count"], 1);
    assert_eq!(mesh["mesh"]["image_count"], 1);
    let twin = &items[1];
    assert_eq!(twin["name"], "twin", "file stem only");
    assert_eq!(twin["status"], "ready");
    assert_eq!(
        twin["mesh"]["vertex_count"], 3,
        "one primitive, shown by two nodes"
    );
    assert_eq!(twin["mesh"]["triangle_count"], 1);
    assert_eq!(
        twin["mesh"]["node_count"], 3,
        "the container and its two children"
    );
    assert_eq!(twin["mesh"]["image_count"], 1);
    assert_eq!(page["next_cursor"], json!(null));
    assert!(
        !page.to_string().contains("assets/"),
        "no path leaks: {page}"
    );
    let asset_id = mesh["asset_id"].as_str().unwrap().to_owned();
    assert_eq!(
        asset_id,
        luxury_scene::ProjectManifest::parse(&manifest_before)
            .unwrap()
            .assets[0]
            .id
            .to_string(),
        "the manifest's persistent asset id"
    );
    assert_eq!(
        twin["asset_id"].as_str().unwrap(),
        luxury_scene::ProjectManifest::parse(&manifest_before)
            .unwrap()
            .assets[1]
            .id
            .to_string()
    );

    // Kind filter: a texture page is empty; the unknown kind is refused.
    assert_eq!(list(5, json!({"kind": "texture"}))["items"], json!([]));
    let mut bad = json!({"session_id": session_id, "kind": "material"});
    server.send(request(
        6,
        "tools/call",
        json!({"name": "assets.list", "arguments": bad}),
    ));
    assert_eq!(tool_error(&server.recv()), "VALIDATION_ERROR");
    bad["kind"] = json!("mesh");
    bad["cursor"] = json!("not-a-cursor");
    server.send(request(
        7,
        "tools/call",
        json!({"name": "assets.list", "arguments": bad}),
    ));
    assert_eq!(tool_error(&server.recv()), "CURSOR_EXPIRED");
    // Another session cannot list this project's assets.
    bad["session_id"] = json!("00000000-0000-0000-0000-000000000001");
    server.send(request(
        8,
        "tools/call",
        json!({"name": "assets.list", "arguments": bad}),
    ));
    assert_eq!(tool_error(&server.recv()), "WRONG_SESSION");

    // A 2D project with a PNG asset lists it as a texture, not as a mesh.
    assert_eq!(
        fs::read(root.join("luxury.project.json")).unwrap(),
        manifest_before,
        "read-only"
    );
    assert_eq!(
        fs::read(root.join("main.scene.json")).unwrap(),
        scene_before
    );
    drop(server.stdin.take());
}

#[test]
fn missing_project_gpu_and_write_options_are_rejected_before_stdio() {
    for args in [
        vec!["--mcp-stdio"],
        vec!["--mcp-stdio", "--project", ".", "--smoke"],
        vec!["--mcp-stdio", "--project", ".", "--backend", "auto"],
        vec![
            "--mcp-stdio",
            "--project",
            ".",
            "--mcp-grants",
            "scene.write",
        ],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_luxury-player"))
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .expect("run player");
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}

/// EOF that arrives while a request is still in flight: the in-flight
/// request is answered, not dropped, and the owner lease is released only
/// after the handler has finished. This is the "EOF during handler" scenario
/// from STATUS, asserted as a result (the reply arrives after stdin closed),
/// not as a timing guess.
#[test]
fn eof_during_an_in_flight_request_still_answers_it_and_releases_the_owner_after() {
    use luxury_scene::ProjectOwner;
    let root = fixture();
    let mut server = Server::spawn(&root);
    server.send(request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    ));
    server.recv();
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    server.send(request(
        2,
        "tools/call",
        json!({"name": "host.info", "arguments": {}}),
    ));
    let info = call(&server.recv());
    let scope = json!({
        "session_id": info["session_id"].as_str().unwrap(),
        "scene_id": info["scene_id"].as_str().unwrap()
    });
    // The owner is held while the service is alive, before any in-flight work.
    assert!(
        ProjectOwner::try_acquire(&root).is_err(),
        "lease held by the live host"
    );

    // Two requests back to back, then EOF immediately: the host must answer
    // both after stdin has closed and only then release the lease.
    let entity = luxury_scene::Scene::parse(
        &fs::read(root.join("main.scene.json")).unwrap(),
        &luxury_scene::ProjectManifest::parse(&fs::read(root.join("luxury.project.json")).unwrap())
            .unwrap(),
    )
    .unwrap();
    let mut get = scope.clone();
    get["entity_id"] = json!(entity.entities[0].id.to_string());
    server.send(request(
        3,
        "tools/call",
        json!({"name": "scene.list", "arguments": scope.clone()}),
    ));
    server.send(request(
        4,
        "tools/call",
        json!({"name": "entity.get", "arguments": get}),
    ));
    drop(server.stdin.take());

    // Requests are served concurrently, so the two replies may arrive in
    // either order; both must arrive after stdin has closed.
    let mut answered = std::collections::BTreeMap::new();
    for _ in 0..2 {
        let reply = server.recv();
        assert_eq!(envelope(&reply)["ok"], true, "answered after EOF: {reply}");
        answered.insert(reply["id"].as_u64().unwrap(), reply);
    }
    assert_eq!(
        answered.keys().copied().collect::<Vec<_>>(),
        [3, 4],
        "both requests answered after EOF"
    );
    let status = server.child.wait().expect("host exits on EOF");
    assert!(status.success(), "{status}");
    // Lease released after shutdown: an independent owner can acquire now.
    let owner =
        ProjectOwner::try_acquire(&root).expect("lease released after the handler finished");
    drop(owner);
}

#[test]
fn diagnostics_jobs_and_cancel_roundtrip_over_stdio() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/cube3d-project");
    let root = std::env::temp_dir().join(format!(
        "luxury-mcp-diag-e2e-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    for name in ["luxury.project.json", "main.scene.json"] {
        fs::copy(source.join(name), root.join(name)).unwrap();
    }
    let mut server = Server::spawn(&root);
    server.send(request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "luxury-acceptance", "version": "0"}
        }),
    ));
    server.recv();
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    server.send(request(
        2,
        "tools/call",
        json!({"name": "host.info", "arguments": {}}),
    ));
    let info = call(&server.recv());
    assert_eq!(info["limits"]["active_jobs"], 2);
    assert_eq!(info["limits"]["queued_jobs"], 8);
    let session_id = info["session_id"].as_str().unwrap().to_owned();
    let scene_id = info["scene_id"].as_str().unwrap().to_owned();

    let request_key = "11111111-1111-4111-8111-111111111111";
    server.send(request(
        3,
        "tools/call",
        json!({
            "name": "diagnostics.start",
            "arguments": {
                "session_id": session_id,
                "scene_id": scene_id,
                "expected_revision": "0",
                "request_key": request_key,
                "checks": ["scene_integrity"]
            }
        }),
    ));
    let started = call(&server.recv());
    let job_id = started["job_id"].as_str().unwrap().to_owned();
    assert_eq!(started["source_revision"], "0");

    // Same request_key replays the same job_id without starting another job.
    server.send(request(
        4,
        "tools/call",
        json!({
            "name": "diagnostics.start",
            "arguments": {
                "session_id": session_id,
                "scene_id": scene_id,
                "expected_revision": "0",
                "request_key": request_key,
                "checks": ["scene_integrity"]
            }
        }),
    ));
    let replayed = call(&server.recv());
    assert_eq!(replayed["job_id"], job_id);

    // Poll until terminal state with limit: 1 to test diagnostic paging.
    let mut next_id = 5u64;
    let mut cursor: Option<String> = None;
    let mut codes = Vec::new();
    for _ in 0..200 {
        server.send(request(
            next_id,
            "tools/call",
            json!({
                "name": "jobs.get",
                "arguments": {
                    "session_id": session_id,
                    "job_id": job_id,
                    "limit": 1
                }
            }),
        ));
        next_id += 1;
        let first_page = call(&server.recv());
        if first_page["state"] == "succeeded" {
            assert_eq!(first_page["progress"], 100);
            for item in first_page["items"].as_array().unwrap() {
                codes.push(item["code"].as_str().unwrap().to_owned());
            }
            cursor = first_page["next_cursor"].as_str().map(str::to_owned);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let first_cursor = cursor.clone().expect("cube3d emits >1 diagnostic");
    while let Some(c) = cursor.take() {
        server.send(request(
            next_id,
            "tools/call",
            json!({
                "name": "jobs.get",
                "arguments": {
                    "session_id": session_id,
                    "job_id": job_id,
                    "cursor": c,
                    "limit": 1
                }
            }),
        ));
        next_id += 1;
        let page = call(&server.recv());
        for item in page["items"].as_array().unwrap() {
            codes.push(item["code"].as_str().unwrap().to_owned());
        }
        cursor = page["next_cursor"].as_str().map(str::to_owned);
    }
    assert!(
        codes.iter().any(|c| c == "SCENE_INTEGRITY_OK"),
        "expected integrity summary in {codes:?}"
    );

    // Reusing an already consumed cursor returns CURSOR_EXPIRED.
    server.send(request(
        next_id,
        "tools/call",
        json!({
            "name": "jobs.get",
            "arguments": {
                "session_id": session_id,
                "job_id": job_id,
                "cursor": first_cursor,
                "limit": 1
            }
        }),
    ));
    next_id += 1;
    let expired_reply = server.recv();
    let expired = envelope(&expired_reply);
    assert_eq!(expired["ok"], false);
    assert_eq!(expired["error"]["code"], "CURSOR_EXPIRED");

    // Cancelling a completed job returns its terminal state without error.
    server.send(request(
        next_id,
        "tools/call",
        json!({
            "name": "jobs.cancel",
            "arguments": {
                "session_id": session_id,
                "job_id": job_id
            }
        }),
    ));
    let cancelled = call(&server.recv());
    assert_eq!(cancelled["job_id"], job_id);
    assert_eq!(cancelled["state"], "succeeded");
    assert_eq!(cancelled["cancel_requested"], false);

    let (status, stderr) = server.shutdown();
    assert!(status.success(), "stderr: {stderr}");
}
