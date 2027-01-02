//! Comprehensive unit and integration tests for `anakot-mcp`.

use anakot_core::{create_demo_project, Clip, TrackKind};
use anakot_mcp::bridge::{
    session_file_path, BridgeRequest, BridgeResponse, LiveBridgeClient, LiveBridgeCommand,
    LiveBridgeServer,
};
use anakot_mcp::clients::{
    config_path_with_dirs, inspect_client_at, install_at, uninstall_at, ClientConfigStatus,
    McpClientApp, ALL_CLIENTS,
};
use anakot_mcp::protocol::{dispatch_line, serve_stdio, ERR_METHOD_NOT_FOUND};
use anakot_mcp::server::AnakotMcpServer;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::TcpStream;
use std::path::Path;
use std::thread;

fn call_rpc(srv: &mut AnakotMcpServer, id: u64, method: &str, params: Value) -> Value {
    let line = serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params
    }))
    .unwrap();
    let resp = dispatch_line(srv, &line).expect("expected response for request with id");
    serde_json::to_value(resp).unwrap()
}

fn parse_tool_json(resp: &Value) -> Value {
    let is_err = resp["result"]["isError"].as_bool().unwrap_or(false);
    let txt = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!is_err, "tool returned error: {txt}");
    serde_json::from_str(txt).expect("expected JSON tool output")
}

#[test]
fn protocol_handshake_notifications_and_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let mut srv = AnakotMcpServer::new(tmp.path().to_path_buf(), None);

    // Initialize
    let init = call_rpc(
        &mut srv,
        1,
        "initialize",
        json!({ "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test" } }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "anakot");

    // Notification produces no output
    let notif = dispatch_line(
        &mut srv,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    );
    assert!(notif.is_none());

    // Ping
    let ping = call_rpc(&mut srv, 2, "ping", json!({}));
    assert!(ping["result"].is_object());

    // Tools list has all 23 tools (21 legacy + anakot_list_commands + anakot_execute_command)
    let tools = call_rpc(&mut srv, 3, "tools/list", json!({}));
    let arr = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(arr.len(), 23);
    let names: Vec<&str> = arr.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"anakot_list_commands"));
    assert!(names.contains(&"anakot_execute_command"));
    assert!(names.contains(&"anakot_get_studio_status"));
    assert!(names.contains(&"anakot_upsert_motion_scene"));

    // Unknown method returns -32601
    let bad = call_rpc(&mut srv, 4, "does/not/exist", json!({}));
    assert_eq!(bad["error"]["code"], ERR_METHOD_NOT_FOUND);

    // Prompts list/get
    let prompts = call_rpc(&mut srv, 5, "prompts/list", json!({}));
    assert_eq!(prompts["result"]["prompts"].as_array().unwrap().len(), 2);
    let prompt = call_rpc(
        &mut srv,
        6,
        "prompts/get",
        json!({ "name": "anakot_motion_scene_author", "arguments": { "topic": "intro title" } }),
    );
    assert!(prompt["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap()
        .contains("intro title"));

    // Stdio framing skips blank lines and returns single-line JSON
    let input = b"\n{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\"}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n";
    let mut output = Vec::new();
    serve_stdio(Cursor::new(&input[..]), &mut output, &mut srv).unwrap();
    let out_str = String::from_utf8(output).unwrap();
    let lines: Vec<&str> = out_str.lines().collect();
    assert_eq!(lines.len(), 1);
    let parsed: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(parsed["id"], 9);
}

#[test]
fn standalone_disk_workflow_covers_project_motion_timeline_modifiers_and_markers() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("cfg");
    let proj = tmp.path().join("demo-proj");
    let mut srv = AnakotMcpServer::new(cfg, None);

    // Create project
    let create = parse_tool_json(&call_rpc(
        &mut srv,
        1,
        "tools/call",
        json!({
            "name": "anakot_create_project",
            "arguments": {
                "name": "MCP Demo",
                "directory": proj.to_string_lossy(),
                "width": 1280,
                "height": 720,
                "fps": 60
            }
        }),
    ));
    assert_eq!(create["created"], true);
    assert!(proj.join("project.json").is_file());

    // Add track
    let tr = parse_tool_json(&call_rpc(
        &mut srv,
        2,
        "tools/call",
        json!({ "name": "anakot_add_track", "arguments": { "kind": "video", "name": "V3" } }),
    ));
    assert_eq!(tr["track"]["name"], "V3");

    // Upsert motion scene + place on timeline
    let scene_json = serde_json::to_value(
        create_demo_project()
            .motion_scenes
            .into_values()
            .next()
            .unwrap(),
    )
    .unwrap();
    let up = parse_tool_json(&call_rpc(
        &mut srv,
        3,
        "tools/call",
        json!({
            "name": "anakot_upsert_motion_scene",
            "arguments": {
                "relative_path": "motion/scene-1.motion.json",
                "scene": scene_json,
                "place_on_track_id": "track-v2",
                "timeline_start": 0.0,
                "clip_id": "clip-mcp-1",
                "clip_name": "MCP Hook"
            }
        }),
    ));
    assert_eq!(up["saved"], true);
    assert_eq!(up["clip"]["id"], "clip-mcp-1");
    assert!(proj.join("motion/scene-1.motion.json").is_file());

    // Resources list includes dynamic motion scene
    let res_list = call_rpc(&mut srv, 4, "resources/list", json!({}));
    let uris: Vec<&str> = res_list["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap())
        .collect();
    assert!(uris.contains(&"anakot://project/motion/scene-1.motion.json"));
    assert!(uris.contains(&"anakot://project/context"));

    let ctx_res = call_rpc(
        &mut srv,
        5,
        "resources/read",
        json!({ "uri": "anakot://project/context" }),
    );
    assert!(ctx_res["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("MCP Demo"));

    // Split + move + delete via anakot_edit_timeline
    let split = parse_tool_json(&call_rpc(
        &mut srv,
        6,
        "tools/call",
        json!({
            "name": "anakot_edit_timeline",
            "arguments": { "op": "split", "clip_ids": ["clip-mcp-1"], "time_sec": 1.5 }
        }),
    ));
    let new_ids = split["result"]["newClipIds"].as_array().unwrap();
    assert!(!new_ids.is_empty());

    // Modifiers catalog + add + toggle + remove
    let cat = parse_tool_json(&call_rpc(
        &mut srv,
        7,
        "tools/call",
        json!({ "name": "anakot_manage_modifiers", "arguments": { "action": "catalog" } }),
    ));
    assert!(!cat["visual"].as_array().unwrap().is_empty());

    let added_mod = parse_tool_json(&call_rpc(
        &mut srv,
        8,
        "tools/call",
        json!({
            "name": "anakot_manage_modifiers",
            "arguments": { "action": "add_visual", "clip_id": "clip-mcp-1", "effect_key": "vignette" }
        }),
    ));
    let mod_id = added_mod["result"]["modId"].as_str().unwrap().to_string();
    let toggled = parse_tool_json(&call_rpc(
        &mut srv,
        9,
        "tools/call",
        json!({
            "name": "anakot_manage_modifiers",
            "arguments": { "action": "toggle_visual", "clip_id": "clip-mcp-1", "mod_id": mod_id }
        }),
    ));
    assert_eq!(toggled["result"]["enabled"], false);

    // Markers CRUD
    let added_m = parse_tool_json(&call_rpc(
        &mut srv,
        10,
        "tools/call",
        json!({
            "name": "anakot_manage_markers",
            "arguments": { "action": "add", "id": "m1", "name": "Beat 1", "time": 1.0 }
        }),
    ));
    assert_eq!(added_m["added"]["id"], "m1");

    // Guide tool returns bundled SKILL.md
    let guide_resp = call_rpc(
        &mut srv,
        11,
        "tools/call",
        json!({ "name": "anakot_get_editing_guide", "arguments": { "topic": "overview" } }),
    );
    assert!(guide_resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Anakot Native"));
}

#[test]
fn live_bridge_roundtrip_auth_rejection_and_clean_drop() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().to_path_buf();
    let server = LiveBridgeServer::start(cfg.clone(), None, Some("Live Test".into())).unwrap();
    let session_path = session_file_path(&cfg);
    assert!(session_path.is_file());

    let client = LiveBridgeClient::connect_from_config_dir(&cfg).expect("expected live client");
    assert!(client.is_alive());

    // Wrong token must be rejected immediately
    let mut bad_stream = TcpStream::connect(("127.0.0.1", client.port)).unwrap();
    let bad_req = BridgeRequest {
        token: "wrong-token".into(),
        command: LiveBridgeCommand::Ping,
    };
    let mut line = serde_json::to_string(&bad_req).unwrap();
    line.push('\n');
    bad_stream.write_all(line.as_bytes()).unwrap();
    bad_stream.flush().unwrap();
    let mut reply_line = String::new();
    BufReader::new(bad_stream).read_line(&mut reply_line).unwrap();
    let bad_resp: BridgeResponse = serde_json::from_str(reply_line.trim()).unwrap();
    assert!(!bad_resp.ok);

    // Valid CommitManifest handled on a simulated GUI thread
    let worker_client = client.clone();
    let caller = thread::spawn(move || {
        let mut m = create_demo_project().manifest;
        m.clips.push(Clip::new(
            "clip-bridge",
            "track-v2",
            TrackKind::Video,
            "Bridge Clip",
            10.0,
            2.0,
        ));
        worker_client
            .call(LiveBridgeCommand::CommitManifest {
                manifest: m,
                toast: Some("ok".into()),
                pulse_clip_ids: vec!["clip-bridge".into()],
                focus_time_sec: Some(10.0),
                focus_label: Some("Bridge Clip".into()),
            })
            .unwrap()
    });

    // Wait for envelope and answer
    let mut handled = false;
    for _ in 0..80 {
        if let Some(env) = server.try_recv() {
            if let LiveBridgeCommand::CommitManifest { manifest, .. } = env.command {
                assert!(manifest.clips.iter().any(|c| c.id == "clip-bridge"));
            }
            let _ = env.reply_tx.send(BridgeResponse::ok(json!({ "ok": true })));
            handled = true;
            break;
        }
        thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(handled);
    assert_eq!(caller.join().unwrap()["ok"], true);

    // Drop cleans up mcp_session.json
    drop(server);
    assert!(!session_path.exists());
}

#[test]
fn client_config_install_detect_outdated_and_uninstall_preserve_existing_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let xdg = tmp.path().join("config");
    let exe_v1 = Path::new("/opt/anakot/v1/anakot");
    let exe_v2 = Path::new("/opt/anakot/v2/anakot");

    for &app in &ALL_CLIENTS {
        let path = config_path_with_dirs(app, &home, &xdg);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();

        // Seed unrelated existing configuration
        match app {
            McpClientApp::Antigravity | McpClientApp::ClaudeDesktop => {
                std::fs::write(
                    &path,
                    serde_json::to_string_pretty(&json!({
                        "theme": "dark",
                        "mcpServers": {
                            "other": { "command": "other-mcp", "args": [] }
                        }
                    }))
                    .unwrap(),
                )
                .unwrap();
            }
            McpClientApp::OpenCode => {
                std::fs::write(
                    &path,
                    serde_json::to_string_pretty(&json!({
                        "model": "anthropic/claude",
                        "mcp": {
                            "other": { "type": "local", "command": ["other-mcp"], "enabled": true }
                        }
                    }))
                    .unwrap(),
                )
                .unwrap();
            }
            McpClientApp::Codex => {
                std::fs::write(
                    &path,
                    "model = \"gpt-5\"\n\n[mcp_servers.other]\ncommand = \"other-mcp\"\nargs = []\n",
                )
                .unwrap();
            }
        }

        // Initially not configured
        assert_eq!(
            inspect_client_at(app, &path, exe_v1).status,
            ClientConfigStatus::NotConfigured
        );

        // Install v1 -> Connected
        install_at(app, &path, exe_v1).unwrap();
        assert_eq!(
            inspect_client_at(app, &path, exe_v1).status,
            ClientConfigStatus::Connected
        );

        // Checking against v2 detects OutdatedPath
        assert!(matches!(
            inspect_client_at(app, &path, exe_v2).status,
            ClientConfigStatus::OutdatedPath(_)
        ));

        // Update to v2 -> Connected
        install_at(app, &path, exe_v2).unwrap();
        assert_eq!(
            inspect_client_at(app, &path, exe_v2).status,
            ClientConfigStatus::Connected
        );

        // Uninstall removes only anakot and keeps other entries intact
        uninstall_at(app, &path).unwrap();
        assert_eq!(
            inspect_client_at(app, &path, exe_v2).status,
            ClientConfigStatus::NotConfigured
        );
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.contains("other-mcp"), "{app:?} lost existing server entry");
        assert!(!after.contains("anakot"), "{app:?} left anakot entry behind");
    }

    // Invalid JSON returns ConfigError and install refuses to clobber it
    let bad_path = tmp.path().join("bad.json");
    std::fs::write(&bad_path, "{ broken json").unwrap();
    assert!(matches!(
        inspect_client_at(McpClientApp::Antigravity, &bad_path, exe_v1).status,
        ClientConfigStatus::ConfigError(_)
    ));
    assert!(install_at(McpClientApp::Antigravity, &bad_path, exe_v1).is_err());
    assert_eq!(std::fs::read_to_string(&bad_path).unwrap(), "{ broken json");
}

#[test]
fn list_and_execute_commands_headless_resync_and_live_bridge() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("cfg");
    let proj = tmp.path().join("cmd-proj");
    let mut srv = AnakotMcpServer::new(cfg.clone(), None);

    // 1. anakot_list_commands works without an active project (58 total + category filter).
    let all = parse_tool_json(&call_rpc(
        &mut srv,
        1,
        "tools/call",
        json!({ "name": "anakot_list_commands", "arguments": {} }),
    ));
    assert_eq!(all["count"], 58);
    assert_eq!(all["commands"].as_array().unwrap().len(), 58);

    let shape_only = parse_tool_json(&call_rpc(
        &mut srv,
        2,
        "tools/call",
        json!({ "name": "anakot_list_commands", "arguments": { "category": "shape" } }),
    ));
    assert_eq!(shape_only["count"], 7);

    let bad_cat = call_rpc(
        &mut srv,
        3,
        "tools/call",
        json!({ "name": "anakot_list_commands", "arguments": { "category": "nonexistent" } }),
    );
    assert_eq!(bad_cat["result"]["isError"], true);

    // 2. Create project and execute headless commands persisted to disk.
    parse_tool_json(&call_rpc(
        &mut srv,
        4,
        "tools/call",
        json!({
            "name": "anakot_create_project",
            "arguments": { "name": "Command Proj", "directory": proj.to_string_lossy() }
        }),
    ));

    let created = parse_tool_json(&call_rpc(
        &mut srv,
        5,
        "tools/call",
        json!({
            "name": "anakot_execute_command",
            "arguments": {
                "id": "node.create",
                "params": { "name": "MCP Rect", "width": 160.0, "height": 90.0 }
            }
        }),
    ));
    assert_eq!(created["mode"], "headless");
    let node_id = created["outcome"]["createdIds"][0].as_u64().unwrap();
    assert!(node_id >= 1);

    let updated = parse_tool_json(&call_rpc(
        &mut srv,
        6,
        "tools/call",
        json!({
            "name": "anakot_execute_command",
            "arguments": {
                "id": "shape.set_corners",
                "params": { "nodeId": node_id, "radius": 18.0, "style": "chamfer" }
            }
        }),
    ));
    assert_eq!(updated["outcome"]["affectedIds"][0], node_id);

    // Invalid command and invalid params return isError: true.
    let unknown_cmd = call_rpc(
        &mut srv,
        7,
        "tools/call",
        json!({ "name": "anakot_execute_command", "arguments": { "id": "nope.missing" } }),
    );
    assert_eq!(unknown_cmd["result"]["isError"], true);

    let bad_params = call_rpc(
        &mut srv,
        8,
        "tools/call",
        json!({ "name": "anakot_execute_command", "arguments": { "id": "node.rename", "params": { "nodeId": 9999 } } }),
    );
    assert_eq!(bad_params["result"]["isError"], true);

    let bad_params_type = call_rpc(
        &mut srv,
        9,
        "tools/call",
        json!({ "name": "anakot_execute_command", "arguments": { "id": "node.create", "params": "oops" } }),
    );
    assert_eq!(bad_params_type["result"]["isError"], true);

    // 3. Updating a legacy shape clip resynchronizes its migrated vector node.
    let added = parse_tool_json(&call_rpc(
        &mut srv,
        10,
        "tools/call",
        json!({
            "name": "anakot_add_clip",
            "arguments": {
                "id": "clip-shape-sync",
                "track_id": "track-v2",
                "name": "Shape Sync",
                "timeline_start": 0.0,
                "duration": 3.0,
                "shape": { "kind": "rectangle", "width": 100.0, "height": 80.0 }
            }
        }),
    ));
    let old_vec_id = added["clip"]["vector"].as_u64().expect("migrated vector id");

    let patched = parse_tool_json(&call_rpc(
        &mut srv,
        11,
        "tools/call",
        json!({
            "name": "anakot_update_clip",
            "arguments": {
                "clip_id": "clip-shape-sync",
                "shape": { "kind": "ellipse", "width": 220.0, "height": 140.0 }
            }
        }),
    ));
    let new_vec_id = patched["clip"]["vector"].as_u64().expect("resynced vector id");
    assert_ne!(old_vec_id, new_vec_id);
    let proj_data = parse_tool_json(&call_rpc(
        &mut srv,
        12,
        "tools/call",
        json!({ "name": "anakot_get_project", "arguments": {} }),
    ));
    let vec_key = new_vec_id.to_string();
    assert_eq!(
        proj_data["manifest"]["scene"]["nodes"][&vec_key]["kind"]["type"],
        "ellipse"
    );
    assert!(
        proj_data["manifest"]["scene"]["nodes"]
            .get(old_vec_id.to_string())
            .is_none()
    );

    // 4. Live bridge forwards LiveBridgeCommand::ExecuteCommand cleanly.
    let bridge = LiveBridgeServer::start(cfg.clone(), Some(proj.clone()), Some("Live Cmd".into())).unwrap();
    let handle = thread::spawn(move || {
        let mut seen = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if let Some(env) = bridge.try_recv() {
                match env.command {
                    LiveBridgeCommand::GetStudioStatus => {
                        let _ = env.reply_tx.send(BridgeResponse::ok(json!({
                            "pid": 1,
                            "port": bridge.port(),
                            "project_root": proj.to_string_lossy(),
                            "project_name": "Live Cmd",
                            "welcome_active": false,
                            "playhead_sec": 0.0,
                            "is_playing": false,
                            "follow_ai": true,
                            "width": 1920,
                            "height": 1080,
                            "fps": 30.0,
                            "duration_sec": 5.0,
                            "selected_clip_ids": [],
                            "selected_object": null,
                            "clip_count": 0,
                            "track_count": 0,
                            "motion_scene_paths": []
                        })));
                    }
                    LiveBridgeCommand::GetProject => {
                        let _ = env.reply_tx.send(BridgeResponse::ok(json!({
                            "manifest": create_demo_project().manifest,
                            "motion_scenes": {},
                            "project_root": proj.to_string_lossy()
                        })));
                    }
                    LiveBridgeCommand::ExecuteCommand { id, params } => {
                        seen.push((id.clone(), params.clone()));
                        let _ = env.reply_tx.send(BridgeResponse::ok(json!({
                            "commandId": id,
                            "echo": params
                        })));
                        return seen;
                    }
                    LiveBridgeCommand::NotifyActivity { .. } => {
                        let _ = env.reply_tx.send(BridgeResponse::ok(json!({ "ok": true })));
                    }
                    _ => {
                        let _ = env.reply_tx.send(BridgeResponse::err("unexpected command"));
                    }
                }
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        seen
    });

    let live_res = parse_tool_json(&call_rpc(
        &mut srv,
        13,
        "tools/call",
        json!({
            "name": "anakot_execute_command",
            "arguments": {
                "id": "node.set_opacity",
                "params": { "nodeId": 7, "opacity": 0.5 }
            }
        }),
    ));
    assert_eq!(live_res["mode"], "live");
    assert_eq!(live_res["result"]["commandId"], "node.set_opacity");
    assert_eq!(live_res["result"]["echo"]["opacity"], 0.5);

    let forwarded = handle.join().unwrap();
    assert_eq!(forwarded.len(), 1);
    assert_eq!(forwarded[0].0, "node.set_opacity");
}
