//! End-to-end: start the server on a free port, fake the app on the other end
//! of the bridge, and talk to it with rmcp's streamable-HTTP client.

use std::sync::mpsc;
use std::thread;

use mcp::{Bridge, Call, Request};
use rmcp::{
    model::{CallToolRequestParams, ClientConfig, ReadResourceRequestParams, ResourceContents},
    transport::{
        streamable_http_client::StreamableHttpClientTransportConfig, StreamableHttpClientTransport,
    },
    ServiceExt,
};

const TOOL_NAMES: [&str; 40] = [
    "assist_drums", "assist_fill", "assist_accompany", "assist_timing", "assist_harmony", "assist_snap_strong_beats",
    "arrange_vary", "arrange_counter_line", "arrange_duplicate_bars", "arrange_insert_bars", "arrange_delete_bars",
    "song_info",
    "song_get",
    "song_replace",
    "song_check",
    "play_set",
    "track_replace",
    "notes_add",
    "notes_remove",
    "track_add",
    "track_set_instrument",
    "instrument_list",
    "instrument_add",
    "instrument_set",
    "sections_set",
    "set_tempo",
    "set_key",
    "mix_set",
    "transport_play",
    "transport_stop",
    "transport_locate",
    "transport_loop",
    "render_preview",
    "export_midi",
    "export_audio",
    "file_save",
    "file_open",
    "ui_selection",
    "undo",
    "redo",
];

/// A stand-in for the app's UI thread: answers every call by echoing the
/// request as JSON, except `Undo` which fails, and `SongInfo` which returns a
/// fixed object.
fn fake_app() -> Bridge {
    let (tx, rx) = mpsc::channel::<Call>();
    thread::spawn(move || {
        while let Ok(call) = rx.recv() {
            let answer = match &call.req {
                Request::Undo => Err("nothing to undo".to_string()),
                Request::SongInfo => {
                    Ok(serde_json::json!({ "title": "Cave Theme", "tempo": 150.0 }))
                }
                req => Ok(serde_json::to_value(req).unwrap()),
            };
            let _ = call.reply.send(answer);
        }
    });
    tx
}

fn text_of(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect::<Vec<_>>()
        .join("")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tools_and_resources_over_streamable_http() -> anyhow::Result<()> {
    let info = mcp::server::start_with(fake_app(), 0, None)?;
    assert!(info.url.starts_with("http://127.0.0.1:"));
    assert!(info.url.ends_with("/mcp"));

    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(info.url.clone()),
    );
    let client = ClientConfig::default().serve(transport).await?;

    // initialize: instructions and server name.
    let peer_info = client.peer_info().expect("server info after initialize");
    assert_eq!(
        peer_info.server_info.as_ref().map(|s| s.name.as_str()),
        Some("retromusiclab")
    );
    let instructions = peer_info.instructions.clone().unwrap_or_default();
    assert!(
        instructions.contains("song_get"),
        "instructions: {instructions}"
    );

    // tools/list: all 38 names, each with a description and an object schema.
    let tools = client.list_all_tools().await?;
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    for expected in TOOL_NAMES {
        assert!(
            names.contains(&expected),
            "missing tool {expected}; got {names:?}"
        );
    }
    assert_eq!(
        tools.len(),
        TOOL_NAMES.len(),
        "unexpected extra tools: {names:?}"
    );
    for t in &tools {
        assert!(
            t.description
                .as_deref()
                .map(|d| d.len() > 20)
                .unwrap_or(false),
            "tool {} needs a description",
            t.name
        );
        assert_eq!(
            t.input_schema.get("type"),
            Some(&serde_json::json!("object"))
        );
    }
    let song_get = tools.iter().find(|t| t.name == "song_get").unwrap();
    let props = song_get
        .input_schema
        .get("properties")
        .expect("song_get properties");
    assert!(props.get("track").is_some() && props.get("bars").is_some());
    eprintln!(
        "song_get schema: {}",
        serde_json::to_string_pretty(&song_get.input_schema)?
    );

    // tools/call song_get: the fake app echoes the Request, so the mapping is visible.
    let args = serde_json::from_value(serde_json::json!({ "track": 1, "bars": [3, 4] }))?;
    let result = client
        .call_tool(CallToolRequestParams::new("song_get").with_arguments(args))
        .await?;
    assert_ne!(result.is_error, Some(true));
    let echoed: serde_json::Value = serde_json::from_str(&text_of(&result))?;
    assert_eq!(
        echoed,
        serde_json::to_value(Request::SongGet {
            track: Some(1),
            bars: Some((3, 4))
        })?
    );

    // notes_add with the NoteSpec mapping (vel/effects optional).
    let args = serde_json::from_value(serde_json::json!({
        "track": 0,
        "notes": [{ "pos": "005:01.00", "note": "E5", "dur": 0.25 },
                  { "pos": "005:01.50", "note": "Kick", "dur": 0.5, "vel": 110, "effects": [["arp", "0,4,7"]] }]
    }))?;
    let result = client
        .call_tool(CallToolRequestParams::new("notes_add").with_arguments(args))
        .await?;
    let echoed: serde_json::Value = serde_json::from_str(&text_of(&result))?;
    assert_eq!(
        echoed["NotesAdd"]["notes"][0]["vel"],
        serde_json::Value::Null
    );
    assert_eq!(echoed["NotesAdd"]["notes"][1]["effects"][0][1], "0,4,7");

    // An app-side Err becomes a tool error result, not a protocol error.
    let result = client.call_tool(CallToolRequestParams::new("undo")).await?;
    assert_eq!(result.is_error, Some(true));
    assert_eq!(text_of(&result), "nothing to undo");

    // JSON answers are pretty-printed.
    let result = client
        .call_tool(CallToolRequestParams::new("song_info"))
        .await?;
    assert!(text_of(&result).contains("\n  \"title\": \"Cave Theme\""));

    // resources/list + resources/read.
    let resources = client.list_all_resources().await?;
    let uris: Vec<&str> = resources.iter().map(|r| r.uri.as_str()).collect();
    assert!(
        uris.contains(&"retromusiclab://song") && uris.contains(&"retromusiclab://info"),
        "{uris:?}"
    );

    let read = client
        .read_resource(ReadResourceRequestParams::new("retromusiclab://song"))
        .await?;
    match &read.contents[0] {
        ResourceContents::TextResourceContents {
            uri,
            mime_type,
            text,
            ..
        } => {
            assert_eq!(uri, "retromusiclab://song");
            assert_eq!(mime_type.as_deref(), Some("text/plain"));
            let echoed: serde_json::Value = serde_json::from_str(text)?;
            assert_eq!(
                echoed,
                serde_json::to_value(Request::SongGet {
                    track: None,
                    bars: None
                })?
            );
        }
        other => panic!("expected text contents, got {other:?}"),
    }

    client.cancel().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bearer_token_is_enforced() -> anyhow::Result<()> {
    let info = mcp::server::start_with(fake_app(), 0, Some("s3cret".into()))?;

    // No token: 401 before any JSON-RPC handling.
    let http = reqwest::Client::new();
    let init = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "capabilities": {},
                    "clientInfo": { "name": "t", "version": "0" } }
    });
    let resp = http
        .post(&info.url)
        .header("Accept", "application/json, text/event-stream")
        .json(&init)
        .send()
        .await?;
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    assert!(resp.headers().get("www-authenticate").is_some());

    // Wrong token: also 401.
    let resp = http
        .post(&info.url)
        .header("Accept", "application/json, text/event-stream")
        .header("Authorization", "Bearer nope")
        .json(&init)
        .send()
        .await?;
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Right token through the rmcp client: full handshake works.
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(info.url.clone()).auth_header("s3cret"),
    );
    let client = ClientConfig::default().serve(transport).await?;
    let tools = client.list_all_tools().await?;
    assert_eq!(tools.len(), TOOL_NAMES.len());
    client.cancel().await?;
    Ok(())
}
