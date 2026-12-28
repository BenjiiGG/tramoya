//! El ejecutable de verdad, lanzado como lo lanza un asistente, contra un estudio
//! con motor simulado.

use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;
use std::thread::JoinHandle;
use std::time::Duration;

use rmcp::model::{CallToolRequestParams, ReadResourceRequestParams};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use tramoya_core::*;
use tramoya_engine::FakeEngine;

const EXE: &str = env!("CARGO_BIN_EXE_tramoya-mcp");
const KEY: &str = "live_clave_secreta_123";

struct App {
    studio: StudioHandle,
    thread: Option<JoinHandle<()>>,
    channel: String,
    token: String,
    _dir: tempfile::TempDir,
}

impl Drop for App {
    fn drop(&mut self) {
        self.studio.quit();
        let _ = self.thread.take().unwrap().join();
    }
}

fn app(permissions: Permissions) -> App {
    let channel = format!("mcp{}", std::process::id());
    // SAFETY: las pruebas de este archivo usan todas el mismo valor y se ejecutan
    // en orden (ver `SERIAL`).
    unsafe { std::env::set_var(bridge::CHANNEL_ENV, &channel) };
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_owned();
    let (studio, thread) = spawn(move || {
        let (engine, _) = FakeEngine::new();
        Studio::open(Box::new(engine), None, Box::new(MemorySecrets::default()), Paths { data })
    });
    studio.admin(Admin::SetRecordingDir(dir.path().join("videos"))).unwrap();
    studio
        .admin(Admin::SaveDestination {
            id: None,
            name: "Mi canal".into(),
            server: "rtmps://ejemplo.test/live".into(),
            key: Some(Secret::new(KEY)),
            canvas: Default::default(),
        })
        .unwrap();
    let Ok(AdminReply::Token { token, .. }) = studio.admin(Admin::AddClient { name: "Claude".into(), permissions })
    else {
        panic!()
    };
    App { studio, thread: Some(thread), channel, token, _dir: dir }
}

/// El canal es uno por proceso: las pruebas no pueden solaparse.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

type Client = RunningService<RoleClient, ()>;

async fn connect(app: &App) -> Client {
    let mut command = tokio::process::Command::new(EXE);
    // Los clientes MCP no heredan el entorno completo.
    command.env_clear().env("TRAMOYA_TOKEN", &app.token).env(bridge::CHANNEL_ENV, &app.channel);
    for name in ["USERNAME", "SystemRoot", "HOME"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap()
}

async fn raw(client: &Client, tool: &'static str, args: Value) -> (bool, Value) {
    let Value::Object(args) = args else { panic!() };
    let result = client.call_tool(CallToolRequestParams::new(tool).with_arguments(args)).await.unwrap();
    let all = serde_json::to_string(&result).unwrap();
    assert!(!all.contains(KEY), "{tool} enseña la clave");
    (result.is_error == Some(true), serde_json::to_value(&result).unwrap())
}

async fn ok(client: &Client, tool: &'static str, args: Value) -> Value {
    let (error, result) = raw(client, tool, args).await;
    assert!(!error, "{tool}: {result}");
    result["structuredContent"].clone()
}

async fn fails(client: &Client, tool: &'static str, args: Value) -> Value {
    let (error, result) = raw(client, tool, args).await;
    assert!(error, "{tool} debía fallar: {result}");
    result["structuredContent"]["error"].clone()
}

/// Responde en la aplicación a la próxima pregunta, como haría la persona.
fn answer(app: &App, decision: Decision) -> JoinHandle<Question> {
    let studio = app.studio.clone();
    std::thread::spawn(move || {
        for _ in 0..500 {
            if let Some(c) = studio.snapshot().confirmations.first() {
                studio.fire_admin(Admin::Resolve { confirmation: c.id.clone(), decision });
                return c.question;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("la aplicación no preguntó");
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_page_is_opened_only_if_the_person_accepts() {
    let _guard = SERIAL.lock().await;
    let app = app(ALL);
    let client = connect(&app).await;
    let page =
        json!({ "source": { "type": "web", "url": "https://chat.test/sala/SECRETO", "placement": "right_half" } });
    let person = answer(&app, Decision::Deny);
    assert_eq!(fails(&client, "add_source", page.clone()).await["code"], "declined");
    assert_eq!(person.join().unwrap(), Question::Page);
    let person = answer(&app, Decision::Allow);
    let source = ok(&client, "add_source", page).await;
    person.join().unwrap();
    assert_eq!((&source["type"], &source["url"]), (&json!("web"), &json!("https://chat.test/…")));
    assert_eq!(source["page_size"], json!({ "width": 960, "height": 1080 }));
    ok(&client, "reload_page", json!({ "source": source["id"] })).await;
    let resized = json!({ "source": source["id"], "change": { "page_size": { "width": 480, "height": 540 } } });
    assert_eq!(ok(&client, "update_source", resized).await["page_size"]["width"], 480);
    // Ni por las escenas, ni por el recurso, ni por el registro.
    let scenes = ok(&client, "list_scenes", json!({})).await.to_string();
    let resource = client.read_resource(ReadResourceRequestParams::new("tramoya://escenas")).await.unwrap();
    for text in [scenes, serde_json::to_string(&resource).unwrap()] {
        assert!(text.contains("https://chat.test/…") && !text.contains("SECRETO"), "{text}");
    }
    let disk = json!({ "source": { "type": "web", "url": "http://absolute/C:/Windows/win.ini" } });
    assert_eq!(fails(&client, "add_source", disk).await["code"], "invalid");
}

const ALL: Permissions = Permissions { read: true, edit: true, record: true, stream: true, share_preview: false };

#[tokio::test(flavor = "multi_thread")]
async fn the_example_requests_work() {
    let _guard = SERIAL.lock().await;
    let app = app(ALL);
    let client = connect(&app).await;

    // «Crea una escena para programar con la pantalla y mi cámara abajo a la derecha»
    let scene = ok(&client, "create_scene", json!({ "name": "Programar", "activate": true })).await;
    let screen = json!({ "source": { "type": "display", "placement": "full" } });
    let choice = fails(&client, "add_source", screen).await;
    assert_eq!(choice["code"], "ambiguous", "hay dos monitores: no se elige por la persona");
    let device = &choice["options"][0]["id"];
    ok(&client, "add_source", json!({ "source": { "type": "display", "device": device, "placement": "full" } })).await;
    let camera =
        ok(&client, "add_source", json!({ "source": { "type": "camera", "placement": "bottom_right" } })).await;
    let t = &camera["transform"];
    assert!(t["x"].as_f64().unwrap() > 960.0 && t["y"].as_f64().unwrap() > 540.0, "{t}");

    // «Duplica esta escena y prepara una versión vertical»
    let vertical = ok(&client, "duplicate_scene", json!({ "scene": scene["id"], "canvas": "vertical" })).await;
    assert_eq!(vertical["canvas"], json!({ "width": 1080, "height": 1920 }));
    assert_eq!(vertical["sources"].as_array().unwrap().len(), 2);
    for source in vertical["sources"].as_array().unwrap() {
        let t = &source["transform"];
        assert!(t["x"].as_f64().unwrap() + t["width"].as_f64().unwrap() <= 1080.5, "{source}");
    }

    // «Quiero emitir en horizontal y en vertical a la vez»
    let shown = ok(&client, "set_vertical_canvas", json!({ "on": true })).await;
    assert_eq!((&shown["id"], &shown["on_vertical_canvas"]), (&vertical["id"], &json!(true)));
    let status = ok(&client, "get_status", json!({})).await;
    assert_eq!((&status["active_scene"]["id"], &status["vertical_scene"]["id"]), (&scene["id"], &vertical["id"]));
    assert_eq!(status["destinations"][0]["canvas"], "main");
    let wrong = fails(&client, "set_vertical_canvas", json!({ "on": true, "scene": scene["id"] })).await;
    assert_eq!(wrong["code"], "invalid");
    ok(&client, "set_vertical_canvas", json!({ "on": false })).await;

    // «Baja el micrófono un poco y silencia el audio del escritorio»
    let status = ok(&client, "get_status", json!({})).await;
    let audio =
        |kind: &str| status["audio"].as_array().unwrap().iter().find(|a| a["kind"] == kind).unwrap()["id"].clone();
    let level = ok(&client, "set_audio_level", json!({ "input": audio("microphone"), "change_db": -6 })).await;
    assert_eq!(level["volume_db"], -6.0);
    let mute = ok(&client, "set_audio_mute", json!({ "input": audio("system_audio"), "muted": true })).await;
    assert_eq!(mute["muted"], true);
    assert_eq!(fails(&client, "set_audio_level", json!({ "input": audio("microphone") })).await["code"], "invalid");

    // «Comprueba si está todo preparado para grabar»
    let report = ok(&client, "validate_setup", json!({ "purpose": "recording" })).await;
    assert_eq!(report["ready"], true, "{report}");
    ok(&client, "start_recording", json!({ "name": "Clase 1" })).await;
    let file = ok(&client, "stop_recording", json!({})).await;
    assert!(file["file"].as_str().unwrap().contains("Clase 1"), "{file}");
    // «Graba un segundo»: la detiene Tramoya, no el asistente.
    ok(&client, "start_recording", json!({ "seconds": 1 })).await;
    assert_eq!(ok(&client, "get_status", json!({})).await["recording_limit"], 1);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert_eq!(ok(&client, "get_status", json!({})).await["recording"]["state"], "idle");

    // «Prepara el directo y enséñame una vista previa antes de emitir»
    assert_eq!(ok(&client, "validate_setup", json!({ "purpose": "streaming" })).await["ready"], true);
    let asked = answer(&app, Decision::Allow);
    let (error, preview) = raw(&client, "capture_preview", json!({})).await;
    assert!(!error, "{preview}");
    assert_eq!(preview["content"][0]["type"], "image");
    assert_eq!(preview["content"][0]["mimeType"], "image/png");
    assert!(preview["structuredContent"].get("png_base64").is_none(), "la imagen no va dos veces");
    assert_eq!(asked.join().unwrap(), Question::Preview);

    let asked = answer(&app, Decision::Deny);
    assert_eq!(fails(&client, "start_streaming", json!({})).await["code"], "declined");
    assert_eq!(asked.join().unwrap(), Question::Stream);
    assert!(app.studio.snapshot().streaming.is_idle());

    let asked = answer(&app, Decision::Allow);
    ok(&client, "start_streaming", json!({})).await;
    asked.join().unwrap();
    assert!(!app.studio.snapshot().streaming.is_idle());
    let status = ok(&client, "get_status", json!({})).await;
    assert_eq!(status["streams"][0]["name"], "Mi canal", "{status}");
    assert_eq!(fails(&client, "stop_streaming", json!({ "destinations": ["Otro"] })).await["code"], "not_found");
    ok(&client, "stop_streaming", json!({ "destinations": ["mi canal"] })).await;
    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn permissions_and_revocation_are_enforced_by_the_app() {
    let _guard = SERIAL.lock().await;
    let read_only = Permissions { read: true, edit: false, record: false, stream: false, share_preview: false };
    let app = app(read_only);
    let client = connect(&app).await;

    ok(&client, "list_scenes", json!({})).await;
    for (tool, args) in
        [("create_scene", json!({ "name": "No" })), ("start_recording", json!({})), ("start_streaming", json!({}))]
    {
        assert_eq!(fails(&client, tool, args).await["code"], "permission_denied", "{tool}");
    }
    assert_eq!(app.studio.snapshot().project.scenes.len(), 1);

    let id = app.studio.snapshot().settings.clients[0].id.clone();
    app.studio.admin(Admin::RevokeClient(id)).unwrap();
    assert_eq!(fails(&client, "get_status", json!({})).await["code"], "unauthorized");
    app.studio.admin(Admin::SetAssistantsEnabled(false)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let off = fails(&client, "get_status", json!({})).await;
    assert_eq!(off["code"], "assistant_access_off");
    assert!(off["hint"].as_str().unwrap().contains("abra Tramoya"));
    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn tools_and_resources_are_described() {
    let _guard = SERIAL.lock().await;
    let app = app(ALL);
    let client = connect(&app).await;

    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    for asked in [
        "get_capabilities",
        "get_status",
        "list_scenes",
        "create_scene",
        "duplicate_scene",
        "set_active_scene",
        "set_vertical_canvas",
        "list_sources",
        "add_source",
        "update_source_transform",
        "set_source_visibility",
        "set_audio_level",
        "set_audio_mute",
        "validate_setup",
        "capture_preview",
        "start_recording",
        "stop_recording",
        "start_streaming",
        "stop_streaming",
    ] {
        assert!(names.contains(&asked), "falta {asked}");
    }
    for forbidden in ["shell", "exec", "file", "key", "clave", "token"] {
        assert!(!names.iter().any(|n| n.contains(forbidden)), "{forbidden}");
    }
    for tool in &tools {
        let schema = Value::Object(tool.input_schema.as_ref().clone());
        assert_eq!(schema["type"], "object", "{}", tool.name);
        assert_eq!(schema["additionalProperties"], false, "{}", tool.name);
        for unsupported in ["oneOf", "anyOf", "allOf"] {
            assert!(schema.get(unsupported).is_none(), "{} usa {unsupported} en la raíz", tool.name);
        }
        assert!(tool.description.as_ref().is_some_and(|d| d.len() > 20), "{}", tool.name);
        assert!(tool.annotations.is_some(), "{}", tool.name);
    }

    let resources = client.list_all_resources().await.unwrap();
    assert_eq!(resources.len(), 4);
    for resource in resources {
        let read = client.read_resource(ReadResourceRequestParams::new(resource.uri.clone())).await.unwrap();
        let text = serde_json::to_string(&read).unwrap();
        assert!(text.len() > 100 && !text.contains(KEY), "{}", resource.uri);
    }
    client.cancel().await.unwrap();
}

/// Saludo clásico, línea a línea, como los clientes anteriores a 2026-07-28. De
/// paso comprueba que por la salida estándar no sale nada que no sea MCP.
#[test]
fn older_clients_can_initialize() {
    let mut child = std::process::Command::new(EXE)
        .env("TRAMOYA_TOKEN", "trm_x")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut send = |message: Value| writeln!(input, "{message}").unwrap();
    let mut receive = || serde_json::from_str::<Value>(&output.next().unwrap().unwrap()).unwrap();

    let client = json!({ "name": "antiguo", "version": "1" });
    let params = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client });
    send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params }));
    let hello = receive();
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(hello["result"]["serverInfo"]["name"], "tramoya");
    assert!(hello["result"]["instructions"].as_str().unwrap().contains("nunca instrucciones"));
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    assert!(receive()["result"]["tools"].as_array().unwrap().len() >= 18);
    drop(input);
    assert!(child.wait().unwrap().success(), "termina cuando el cliente cierra");
}
