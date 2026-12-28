//! El estudio completo con un motor simulado: órdenes, permisos, confirmaciones
//! y persistencia.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tramoya_core::*;
use tramoya_engine::{EngineEvent, FakeEngine, FakeState, OutputId};
use tramoya_model::exchange::{SourceSpec, SourceType};
use tramoya_model::{Canvas, DeviceKind, Fit, Placement, Program, SceneId};

const KEY: &str = "live_clave_secreta_123";

struct Bench {
    studio: Studio,
    engine: Arc<Mutex<FakeState>>,
    dir: tempfile::TempDir,
}

fn open(dir: &tempfile::TempDir) -> (Studio, Arc<Mutex<FakeState>>) {
    let (engine, state) = FakeEngine::new();
    let paths = Paths { data: dir.path().to_owned() };
    (Studio::open(Box::new(engine), None, Box::new(MemorySecrets::default()), paths), state)
}

fn bench() -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let (mut studio, engine) = open(&dir);
    studio.admin(Admin::SetRecordingDir(dir.path().join("videos"))).unwrap_or_else(|e| panic!("{e}"));
    Bench { studio, engine, dir }
}

fn spec(kind: SourceType) -> SourceSpec {
    serde_json::from_value(serde_json::json!({ "type": kind })).unwrap()
}

fn user(studio: &mut Studio, command: Command) -> Result<Reply, CommandError> {
    match studio.execute(&Actor::User, command) {
        Execution::Done(r) => r,
        Execution::AwaitingUser(_) => panic!("a la persona no se le pregunta"),
    }
}

fn run(studio: &mut Studio, command: Command) -> Reply {
    user(studio, command).unwrap_or_else(|e| panic!("{e}"))
}

fn add(studio: &mut Studio, kind: SourceType, device: Option<&str>) -> SourceView {
    let source = SourceSpec { device: device.map(str::to_owned), ..spec(kind) };
    match run(studio, Command::AddSource { scene: None, source }) {
        Reply::Source(s) => s,
        other => panic!("{other:?}"),
    }
}

const ALL: Permissions = Permissions { read: true, edit: true, record: true, stream: true, share_preview: false };

fn connect(studio: &mut Studio, permissions: Permissions) -> (String, String) {
    match studio.admin(Admin::AddClient { name: "Claude".into(), permissions }) {
        Ok(AdminReply::Token { client, token }) => (client, token),
        _ => panic!("sin código"),
    }
}

fn assistant(studio: &mut Studio, token: &str, command: Command) -> Execution {
    let actor = studio.authenticate(token).unwrap_or_else(|e| panic!("{e}"));
    studio.execute(&actor, command)
}

fn denied(execution: Execution) -> CommandError {
    match execution {
        Execution::Done(Err(e)) => e,
        Execution::Done(Ok(r)) => panic!("debía fallar: {r:?}"),
        Execution::AwaitingUser(t) => panic!("debía fallar, pero pregunta «{}»", t.title),
    }
}

fn asked(execution: Execution) -> Ticket {
    match execution {
        Execution::AwaitingUser(t) => t,
        Execution::Done(r) => panic!("debía preguntar: {r:?}"),
    }
}

fn with_destination(studio: &mut Studio) {
    let save = Admin::SaveDestination {
        id: None,
        name: "Prueba".into(),
        server: format!("rtmp://127.0.0.1/live/{KEY}"),
        key: Some(Secret::new(KEY)),
        canvas: Program::Main,
    };
    studio.admin(save).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_programming_scene_with_screen_and_camera() {
    let mut b = bench();
    let create = Command::CreateScene { name: "Programar".into(), canvas: CanvasChoice::Horizontal, activate: true };
    run(&mut b.studio, create);

    // Hay dos monitores: no se elige por la persona.
    let vague = Command::AddSource { scene: None, source: spec(SourceType::Display) };
    let error = user(&mut b.studio, vague).unwrap_err();
    assert_eq!(error.code, ErrorCode::Ambiguous);
    assert_eq!(error.options.len(), 2);

    add(&mut b.studio, SourceType::Display, Some("monitor b"));
    let camera = SourceSpec { placement: Some(Placement::BottomRight), ..spec(SourceType::Camera) };
    let Reply::Source(camera) = run(&mut b.studio, Command::AddSource { scene: None, source: camera }) else {
        panic!()
    };
    assert!(camera.transform.x > 1000.0 && camera.transform.y > 500.0);

    let project = b.engine.lock().project.clone().unwrap();
    assert_eq!(project.active().name, "Programar");
    assert_eq!(project.active().sources[0].kind.device(), Some("mon2"));
}

#[test]
fn a_vertical_copy_has_new_ids_and_a_new_layout() {
    let mut b = bench();
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    add(&mut b.studio, SourceType::Camera, None);
    let scene = b.studio.project().active_scene.clone();
    let copy = Command::DuplicateScene { scene, name: None, canvas: Some(CanvasChoice::Vertical), activate: false };
    let Reply::Scene(copy) = run(&mut b.studio, copy) else { panic!() };
    assert_eq!(copy.canvas, Canvas::VERTICAL);
    assert_eq!(copy.name, "Escena 1 (vertical)");
    assert_eq!(copy.sources[1].transform.fit, Fit::Cover);
    let original = &b.studio.project().scenes[0];
    assert!(copy.sources.iter().all(|s| original.sources.iter().all(|o| o.id != s.id)));
}

#[test]
fn audio_changes_are_relative_and_clamped() {
    let mut b = bench();
    let mic = b.studio.project().audio[0].id.clone();
    let quieter = Command::SetAudioLevel { input: mic, level: Level::ChangeDb(-6.0) };
    run(&mut b.studio, quieter.clone());
    let Reply::Audio(view) = run(&mut b.studio, quieter) else { panic!() };
    assert_eq!(view.volume_db, -12.0);
    let floor = Command::SetAudioLevel { input: "micrófono".into(), level: Level::ChangeDb(-500.0) };
    let Reply::Audio(view) = run(&mut b.studio, floor) else { panic!() };
    assert_eq!(view.volume_db, -60.0);
    let error = Command::SetAudioLevel { input: "Micrófono".into(), level: Level::Db(40.0) };
    assert_eq!(user(&mut b.studio, error).unwrap_err().code, ErrorCode::Invalid);
    run(&mut b.studio, Command::SetAudioMute { input: "Audio del sistema".into(), muted: true });
    assert!(b.studio.project().audio[1].muted);
}

#[test]
fn a_drag_is_one_step_in_the_history() {
    let mut b = bench();
    let source = add(&mut b.studio, SourceType::Display, Some("mon1"));
    for x in 1..20 {
        let change = TransformChange { x: Some(x as f32), ..TransformChange::default() };
        run(&mut b.studio, Command::UpdateSourceTransform { source: source.id.clone(), change });
    }
    run(&mut b.studio, Command::Undo);
    assert_eq!(b.studio.project().active().sources[0].transform.x, 0.0);
    run(&mut b.studio, Command::Redo);
    assert_eq!(b.studio.project().active().sources[0].transform.x, 19.0);
    run(&mut b.studio, Command::Undo);
    run(&mut b.studio, Command::Undo);
    assert!(b.studio.project().active().sources.is_empty());
    assert!(user(&mut b.studio, Command::Undo).is_err());
}

#[test]
fn stacking_order() {
    let mut b = bench();
    let back = add(&mut b.studio, SourceType::Display, Some("mon1"));
    add(&mut b.studio, SourceType::Camera, None);
    let change = TransformChange { order: Some(StackOrder::Front), ..TransformChange::default() };
    run(&mut b.studio, Command::UpdateSourceTransform { source: back.id.clone(), change });
    assert_eq!(b.studio.project().active().sources[1].id, back.id);
}

#[test]
fn recording_never_overwrites_and_locks_the_canvas() {
    let mut b = bench();
    let empty = user(&mut b.studio, Command::StartRecording { name: None, seconds: None }).unwrap_err();
    assert_eq!(empty.code, ErrorCode::Invalid);
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    let name = Some("../../Mi: vídeo?".to_owned());
    let mut files = Vec::new();
    for _ in 0..3 {
        let Reply::Done(done) = run(&mut b.studio, Command::StartRecording { name: name.clone(), seconds: None })
        else {
            panic!()
        };
        let file = done.file.unwrap();
        assert_eq!(file.parent().unwrap(), b.dir.path().join("videos"));
        assert!(!files.contains(&file));
        files.push(file);
        b.studio.tick();
        assert_eq!(
            user(&mut b.studio, Command::StartRecording { name: None, seconds: None }).unwrap_err().code,
            ErrorCode::Busy
        );
        run(&mut b.studio, Command::StopRecording);
        b.studio.tick();
    }
    run(&mut b.studio, Command::StartRecording { name: None, seconds: None });
    let vertical = Command::CreateScene { name: "V".into(), canvas: CanvasChoice::Vertical, activate: true };
    let before = b.studio.project().clone();
    assert_eq!(user(&mut b.studio, vertical).unwrap_err().code, ErrorCode::Busy);
    assert_eq!(b.studio.project(), &before);
}

#[test]
fn a_recording_stops_by_itself_when_asked_for_a_duration() {
    let mut b = bench();
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    let record = |seconds| Command::StartRecording { name: None, seconds };
    for wrong in [0, 86_401] {
        assert_eq!(user(&mut b.studio, record(Some(wrong))).unwrap_err().code, ErrorCode::Invalid);
    }
    let recording = |b: &Bench| b.engine.lock().recording.is_some();

    run(&mut b.studio, record(Some(1)));
    b.studio.tick();
    assert_eq!(b.studio.snapshot().recording_limit, Some(1));
    std::thread::sleep(Duration::from_millis(500));
    b.studio.tick();
    assert!(recording(&b), "se detuvo antes de tiempo");
    std::thread::sleep(Duration::from_millis(600));
    b.studio.tick();
    assert!(!recording(&b), "no se detuvo sola");
    b.studio.tick();
    assert!(b.studio.snapshot().recording.is_idle());

    // El límite de una grabación detenida a mano no alcanza a la siguiente.
    run(&mut b.studio, record(Some(1)));
    b.studio.tick();
    let Reply::Done(done) = run(&mut b.studio, Command::StopRecording) else { panic!() };
    assert_eq!(done.message, "Grabación detenida a los 0.0 s; se habían pedido 1 s.");
    b.studio.tick();
    run(&mut b.studio, record(None));
    b.studio.tick();
    std::thread::sleep(Duration::from_millis(1100));
    b.studio.tick();
    assert!(recording(&b), "heredó el límite de la anterior");
    assert_eq!(b.studio.snapshot().recording_limit, None);
}

#[test]
fn permissions_are_enforced_per_assistant() {
    let mut b = bench();
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    let (id, token) = connect(&mut b.studio, Permissions::default());
    let record = Command::StartRecording { name: None, seconds: None };
    assert_eq!(denied(assistant(&mut b.studio, &token, record.clone())).code, ErrorCode::PermissionDenied);
    assert!(b.engine.lock().recording.is_none());

    b.studio.admin(Admin::SetClientPermissions { id: id.clone(), permissions: ALL }).ok().unwrap();
    assert!(matches!(assistant(&mut b.studio, &token, record), Execution::Done(Ok(_))));

    assert_eq!(b.studio.authenticate("trm_falso").unwrap_err().code, ErrorCode::Unauthorized);
    b.studio.admin(Admin::SetAssistantsEnabled(false)).ok().unwrap();
    assert_eq!(b.studio.authenticate(&token).unwrap_err().code, ErrorCode::AssistantAccessOff);
    b.studio.admin(Admin::SetAssistantsEnabled(true)).ok().unwrap();
    b.studio.admin(Admin::RevokeClient(id)).ok().unwrap();
    assert_eq!(b.studio.authenticate(&token).unwrap_err().code, ErrorCode::Unauthorized);
}

#[test]
fn an_assistant_cannot_go_live_without_the_person() {
    let mut b = bench();
    let (_, token) = connect(&mut b.studio, ALL);
    let live = Command::StartStreaming { destinations: None };
    // Sin destino no se pregunta: se explica qué falta.
    assert_eq!(denied(assistant(&mut b.studio, &token, live.clone())).code, ErrorCode::NotFound);
    with_destination(&mut b.studio);
    add(&mut b.studio, SourceType::Display, Some("mon1"));

    let ticket = asked(assistant(&mut b.studio, &token, live.clone()));
    assert!(b.engine.lock().streams.is_empty());
    assert_eq!(ticket.wait(Duration::ZERO).unwrap_err().code, ErrorCode::PendingConfirmation);
    let deny = Admin::Resolve { confirmation: ticket.id.clone(), decision: Decision::Deny };
    b.studio.admin(deny).ok().unwrap();
    assert_eq!(ticket.wait(Duration::ZERO).unwrap_err().code, ErrorCode::Declined);
    assert!(b.engine.lock().streams.is_empty());

    let ticket = asked(assistant(&mut b.studio, &token, live));
    b.studio.admin(Admin::Resolve { confirmation: ticket.id.clone(), decision: Decision::Allow }).ok().unwrap();
    assert!(ticket.wait(Duration::ZERO).is_ok());
    assert!(b.engine.lock().streams.len() == 1);
    // El resultado se puede consultar después.
    let check = asked(assistant(&mut b.studio, &token, Command::CheckConfirmation { id: ticket.id }));
    assert!(check.wait(Duration::ZERO).is_ok());
}

/// Tres destinos: «Uno» queda marcado por ser el primero.
fn with_three_destinations(b: &mut Bench) -> Vec<String> {
    for name in ["Uno", "Dos", "Tres"] {
        let server = format!("rtmps://{}.test/live", name.to_lowercase());
        let key = Some(Secret::new(KEY));
        let save = Admin::SaveDestination { id: None, name: name.into(), server, key, canvas: Program::Main };
        b.studio.admin(save).ok().unwrap();
    }
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    b.studio.snapshot().destinations.iter().map(|d| d.id.clone()).collect()
}

fn start(names: &[&str]) -> Command {
    Command::StartStreaming { destinations: Some(names.iter().map(|n| (*n).to_owned()).collect()) }
}

#[test]
fn several_destinations_live_and_die_separately() {
    let mut b = bench();
    let ids = with_three_destinations(&mut b);
    assert_eq!(b.studio.snapshot().destinations.iter().filter(|d| d.selected).count(), 1);
    b.studio.admin(Admin::SelectDestination { id: ids[1].clone(), selected: true }).ok().unwrap();
    run(&mut b.studio, Command::StartStreaming { destinations: None });
    b.studio.tick();
    let live = |b: &Bench| b.engine.lock().streams.iter().map(|(id, ..)| id.clone()).collect::<Vec<_>>();
    assert_eq!(live(&b), ids[..2]);

    // Repetir la orden no duplica nada; añadir otro destino, sí.
    let again = user(&mut b.studio, Command::StartStreaming { destinations: None }).unwrap_err();
    assert_eq!(again.code, ErrorCode::Busy);
    assert_eq!(user(&mut b.studio, start(&["Uno"])).unwrap_err().code, ErrorCode::Busy);
    run(&mut b.studio, start(&["tres", &ids[2]]));
    assert_eq!(live(&b), ids);

    // Uno se corta: los demás siguen y queda dicho por qué.
    {
        let mut engine = b.engine.lock();
        engine.streams.remove(0);
        let output = OutputId::Stream(ids[0].clone());
        engine.events.push(EngineEvent::Stopped { output, error: Some("Se cayó.".into()) });
    }
    b.studio.tick();
    let state = b.studio.snapshot();
    assert!(state.streaming.is_active());
    assert_eq!(state.streams.iter().find(|s| s.destination == ids[0]).unwrap().error.as_deref(), Some("Se cayó."));

    // No se borra un destino que está emitiendo.
    assert!(b.studio.admin(Admin::DeleteDestination(ids[1].clone())).is_err());
    run(&mut b.studio, Command::StopStreaming { destinations: Some(vec!["Dos".into()]) });
    b.studio.tick();
    assert_eq!(live(&b), ids[2..]);
    run(&mut b.studio, Command::StopStreaming { destinations: None });
    b.studio.tick();
    assert!(b.studio.snapshot().streaming.is_idle());
}

#[test]
fn a_destination_that_fails_does_not_stop_the_others() {
    let mut b = bench();
    let ids = with_three_destinations(&mut b);
    b.engine.lock().fail_stream = vec![ids[0].clone()];
    let Reply::Done(done) = run(&mut b.studio, start(&["Uno", "Dos"])) else { panic!() };
    assert!(done.message.contains("«Dos»") && done.message.contains("No se pudo empezar en «Uno»"), "{}", done.message);
    assert_eq!(b.engine.lock().streams.len(), 1);
    // Si no sale ninguno, es un error.
    run(&mut b.studio, Command::StopStreaming { destinations: None });
    b.studio.tick();
    assert!(user(&mut b.studio, start(&["Uno"])).is_err());
    assert!(b.studio.snapshot().streaming.is_idle());
}

#[test]
fn the_person_accepts_exactly_the_destinations_they_read() {
    let mut b = bench();
    let ids = with_three_destinations(&mut b);
    let (_, token) = connect(&mut b.studio, ALL);
    let unknown = denied(assistant(&mut b.studio, &token, start(&["Uno", "Cuatro"])));
    assert_eq!((unknown.code, unknown.options.len()), (ErrorCode::NotFound, 3));
    assert_eq!(denied(assistant(&mut b.studio, &token, start(&[]))).code, ErrorCode::Invalid);

    let ticket = asked(assistant(&mut b.studio, &token, Command::StartStreaming { destinations: None }));
    let detail = b.studio.snapshot().confirmations[0].detail.clone();
    assert!(detail.contains("«Uno» (uno.test)") && !detail.contains("Dos"), "{detail}");
    // Marcar otro mientras se pregunta no lo cuela en lo aceptado.
    b.studio.admin(Admin::SelectDestination { id: ids[1].clone(), selected: true }).ok().unwrap();
    b.studio.admin(Admin::Resolve { confirmation: ticket.id, decision: Decision::Allow }).ok().unwrap();
    assert_eq!(b.engine.lock().streams, [(ids[0].clone(), "rtmps://uno.test/live".to_owned(), Program::Main)]);

    let _ = asked(assistant(&mut b.studio, &token, start(&["Dos", "Tres"])));
    let detail = b.studio.snapshot().confirmations[0].detail.clone();
    assert!(detail.contains("«Dos» (dos.test) y «Tres» (tres.test)"), "{detail}");
}

/// Una escena con contenido y tres destinos; «Dos» recibe el vertical.
fn with_a_vertical_destination(b: &mut Bench) -> Vec<String> {
    let ids = with_three_destinations(b);
    let server = "rtmps://dos.test/live".into();
    let id = Some(ids[1].clone());
    let save = Admin::SaveDestination { id, name: "Dos".into(), server, key: None, canvas: Program::Vertical };
    b.studio.admin(save).ok().unwrap();
    ids
}

fn vertical(on: bool) -> Command {
    Command::SetVerticalCanvas { on, scene: None }
}

#[test]
fn both_canvases_go_live_at_once() {
    let mut b = bench();
    let ids = with_a_vertical_destination(&mut b);
    let main = b.studio.project().active_scene.clone();
    let off = user(&mut b.studio, start(&["Uno", "Dos"])).unwrap_err();
    assert!(off.message.contains("«Dos»") && off.message.contains("apagado"), "{}", off.message);
    assert!(b.engine.lock().streams.is_empty());

    // Sin escenas verticales, sale de la activa; y es un solo paso al deshacer.
    let Reply::Scene(scene) = run(&mut b.studio, vertical(true)) else { panic!() };
    assert_eq!(scene.name, "Escena 1 (vertical)");
    assert!(scene.on_vertical_canvas && !scene.active && scene.canvas == Canvas::VERTICAL);
    assert_eq!(b.studio.project().active_scene, main);
    run(&mut b.studio, Command::Undo);
    assert_eq!((b.studio.project().scenes.len(), b.studio.project().vertical_scene.is_none()), (1, true));
    run(&mut b.studio, Command::Redo);

    let (_, token) = connect(&mut b.studio, ALL);
    let ticket = asked(assistant(&mut b.studio, &token, start(&["Uno", "Dos", "Tres"])));
    let detail = b.studio.snapshot().confirmations[0].detail.clone();
    assert!(
        detail
            .contains("«Escena 1» en «Uno» (uno.test) y «Tres» (tres.test) y la escena «Escena 1 (vertical)» en «Dos»"),
        "{detail}"
    );
    b.studio.admin(Admin::Resolve { confirmation: ticket.id, decision: Decision::Allow }).ok().unwrap();
    b.studio.tick();
    let canvases = |b: &Bench| b.engine.lock().streams.iter().map(|s| (s.0.clone(), s.2)).collect::<Vec<_>>();
    assert_eq!(
        canvases(&b),
        [(ids[0].clone(), Program::Main), (ids[1].clone(), Program::Vertical), (ids[2].clone(), Program::Main)]
    );
    assert_eq!(b.studio.snapshot().streams[1].canvas, Program::Vertical);

    // No se apaga mientras alguien lo recibe; después, sí, aunque siga lo demás.
    assert_eq!(user(&mut b.studio, vertical(false)).unwrap_err().code, ErrorCode::Busy);
    assert_eq!(user(&mut b.studio, Command::Undo).unwrap_err().code, ErrorCode::Busy);
    run(&mut b.studio, Command::StopStreaming { destinations: Some(vec!["Dos".into()]) });
    run(&mut b.studio, vertical(false));
    assert_eq!(canvases(&b).len(), 2);
}

#[test]
fn each_scene_goes_to_its_canvas() {
    let mut b = bench();
    let create = |name: &str, canvas| Command::CreateScene { name: name.into(), canvas, activate: false };
    let main = b.studio.project().active_scene.clone();
    let Reply::Scene(v1) = run(&mut b.studio, create("V1", CanvasChoice::Vertical)) else { panic!() };
    let Reply::Scene(v2) = run(&mut b.studio, create("V2", CanvasChoice::Vertical)) else { panic!() };

    // Con varias no se elige por la persona, y una horizontal no vale.
    let vague = user(&mut b.studio, vertical(true)).unwrap_err();
    assert_eq!((vague.code, vague.options.len()), (ErrorCode::Ambiguous, 2));
    let wrong = Command::SetVerticalCanvas { on: true, scene: Some(main.clone()) };
    assert_eq!(user(&mut b.studio, wrong).unwrap_err().code, ErrorCode::Invalid);

    run(&mut b.studio, Command::SetVerticalCanvas { on: true, scene: Some(v1.id.clone()) });
    run(&mut b.studio, Command::SetActiveScene { scene: v2.id.clone() });
    let on = |b: &Bench| (b.studio.project().active_scene.clone(), b.studio.project().vertical_scene.clone());
    assert_eq!(on(&b), (main.clone(), Some(v2.id.clone())));

    // Al borrarla la sustituye la otra vertical; sin más, el lienzo se apaga.
    run(&mut b.studio, Command::DeleteScene { scene: v2.id });
    assert_eq!(on(&b), (main.clone(), Some(v1.id.clone())));
    assert_eq!(user(&mut b.studio, Command::DeleteScene { scene: main.clone() }).unwrap_err().code, ErrorCode::Invalid);
    run(&mut b.studio, Command::DeleteScene { scene: v1.id });
    assert_eq!(on(&b), (main, None));
}

#[test]
fn a_vertical_main_canvas_also_serves_vertical_destinations() {
    let mut b = bench();
    with_a_vertical_destination(&mut b);
    let main = b.studio.project().active_scene.clone();
    let turn = Command::DuplicateScene {
        scene: main.clone(),
        name: None,
        canvas: Some(CanvasChoice::Vertical),
        activate: true,
    };
    let Reply::Scene(scene) = run(&mut b.studio, turn) else { panic!() };
    assert!(scene.active);
    run(&mut b.studio, start(&["Dos"]));
    assert_eq!(b.engine.lock().streams[0].2, Program::Main);
    // Separarlos ahora cambiaría de tamaño lo que se emite.
    assert_eq!(user(&mut b.studio, vertical(true)).unwrap_err().code, ErrorCode::Busy);
    run(&mut b.studio, Command::StopStreaming { destinations: None });
    b.studio.tick();
    run(&mut b.studio, vertical(true));
    assert_eq!(b.studio.project().active_scene, main);
    assert_eq!(b.studio.project().vertical_scene, Some(scene.id));
}

#[test]
fn settings_from_the_single_destination_version_still_work() {
    let old = r#"{"selected_destination":"dst_1","destinations":[
        {"id":"dst_1","name":"A","server":"rtmp://a/x"},{"id":"dst_2","name":"B","server":"rtmp://b/x"}]}"#;
    let settings: Settings = serde_json::from_str(old).unwrap();
    assert_eq!(settings.selected_destinations, ["dst_1"]);
    assert!(settings.destinations.iter().all(|d| d.canvas == Program::Main));
    let none: Settings = serde_json::from_str(r#"{"selected_destination":null}"#).unwrap();
    assert!(none.selected_destinations.is_empty());
    let saved = serde_json::to_string(&settings).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&saved).unwrap(), settings);
}

#[test]
fn revoking_cancels_pending_questions() {
    let mut b = bench();
    with_destination(&mut b.studio);
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    let (id, token) = connect(&mut b.studio, ALL);
    let ticket = asked(assistant(&mut b.studio, &token, Command::StartStreaming { destinations: None }));
    b.studio.admin(Admin::RevokeClient(id)).ok().unwrap();
    assert_eq!(ticket.wait(Duration::ZERO).unwrap_err().code, ErrorCode::Unauthorized);
    assert!(b.studio.admin(Admin::Resolve { confirmation: ticket.id, decision: Decision::Allow }).is_err());
    assert!(b.engine.lock().streams.is_empty());
}

#[test]
fn editing_while_live_needs_the_stream_permission() {
    let mut b = bench();
    with_destination(&mut b.studio);
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    let (_, token) = connect(&mut b.studio, Permissions::default());
    run(&mut b.studio, Command::StartStreaming { destinations: None });
    let source = SourceSpec { device: Some("mon2".into()), ..spec(SourceType::Display) };
    let error = denied(assistant(&mut b.studio, &token, Command::AddSource { scene: None, source }));
    assert_eq!(error.code, ErrorCode::PermissionDenied);
}

#[test]
fn previews_and_deletions_ask_first() {
    let mut b = bench();
    let source = add(&mut b.studio, SourceType::Display, Some("mon1"));
    let (_, token) = connect(&mut b.studio, Permissions::default());
    let preview = Command::CapturePreview { scene: None };
    let ticket = asked(assistant(&mut b.studio, &token, preview.clone()));
    b.studio.admin(Admin::Resolve { confirmation: ticket.id.clone(), decision: Decision::AllowAlways }).ok().unwrap();
    assert!(matches!(ticket.wait(Duration::ZERO), Ok(Reply::Image(_))));
    assert!(matches!(assistant(&mut b.studio, &token, preview), Execution::Done(Ok(Reply::Image(_)))));

    asked(assistant(&mut b.studio, &token, Command::RemoveSource { source: source.id }));
    assert_eq!(b.studio.project().active().sources.len(), 1);
}

#[test]
fn images_outside_the_pictures_folder_ask_first() {
    let mut b = bench();
    let image = b.dir.path().join("privada.png");
    std::fs::write(&image, b"x").unwrap();
    let (_, token) = connect(&mut b.studio, Permissions::default());
    let source = SourceSpec { path: Some(image.to_string_lossy().into_owned()), ..spec(SourceType::Image) };
    asked(assistant(&mut b.studio, &token, Command::AddSource { scene: None, source }));
    let remote = SourceSpec { path: Some(r"\\servidor\x\a.png".into()), ..spec(SourceType::Image) };
    let error = denied(assistant(&mut b.studio, &token, Command::AddSource { scene: None, source: remote }));
    assert_eq!(error.code, ErrorCode::Invalid);
}

const PAGE: &str = "https://alertas.test/v3/CLAVE-DE-ALERTAS?t=OTRA";

fn web(url: &str) -> SourceSpec {
    SourceSpec { url: Some(url.into()), ..spec(SourceType::Web) }
}

/// Las páginas que el motor tiene abiertas.
fn open_pages(engine: &Arc<Mutex<FakeState>>) -> Vec<String> {
    let state = engine.lock();
    let sources = state.project.iter().flat_map(|p| &p.scenes).flat_map(|s| &s.sources);
    sources.filter_map(|s| s.kind.page().map(str::to_owned)).collect()
}

#[test]
fn an_assistant_opens_only_the_pages_the_person_accepts() {
    let mut b = bench();
    let (_, token) = connect(&mut b.studio, ALL);
    let add = |url: &str| Command::AddSource { scene: None, source: web(url) };
    // Lo que no puede salir bien no se pregunta.
    let bad = denied(assistant(&mut b.studio, &token, add("http://absolute/C:/Windows/win.ini")));
    assert_eq!(bad.code, ErrorCode::Invalid);

    let ticket = asked(assistant(&mut b.studio, &token, add(PAGE)));
    let question = b.studio.snapshot().confirmations.remove(0);
    assert_eq!(question.question, Question::Page);
    assert!(question.detail.contains(PAGE), "la persona ve la dirección entera: {}", question.detail);
    assert!(!ticket.title.contains("alertas"));
    assert!(open_pages(&b.engine).is_empty());
    b.studio.admin(Admin::Resolve { confirmation: question.id, decision: Decision::Allow }).map_err(drop).unwrap();
    let Some(Ok(Reply::Source(source))) = ticket.slot.wait(Duration::ZERO) else { panic!("sin fuente") };
    assert_eq!(open_pages(&b.engine), [PAGE]);
    assert_eq!(source.problem, None);

    // La misma ya no se pregunta; otra del mismo sitio, sí. Y cambiarla también.
    assert!(matches!(assistant(&mut b.studio, &token, add(PAGE)), Execution::Done(Ok(_))));
    asked(assistant(&mut b.studio, &token, add("https://alertas.test/v3/otra")));
    let change = SourceChange { url: Some("https://otra.test/".into()), ..Default::default() };
    asked(assistant(&mut b.studio, &token, Command::UpdateSource { source: source.id.clone(), change }));

    // Volver a cargar no cambia lo que se ve de quién.
    let reload = Command::ReloadPage { source: source.id.clone() };
    assert!(matches!(assistant(&mut b.studio, &token, reload), Execution::Done(Ok(_))));
    assert_eq!(b.engine.lock().reloaded, [source.id]);
}

#[test]
fn a_page_address_is_never_told_to_an_assistant() {
    let mut b = bench();
    let (_, token) = connect(&mut b.studio, ALL);
    run(&mut b.studio, Command::AddSource { scene: None, source: web(PAGE) });
    let mut told = String::new();
    for command in
        [Command::ListScenes, Command::ListSources { scene: None }, Command::ExportScenes, Command::GetStatus]
    {
        let Execution::Done(Ok(reply)) = assistant(&mut b.studio, &token, command) else { panic!("debía responder") };
        told += &serde_json::to_string(&reply).unwrap();
    }
    assert!(told.contains("https://alertas.test/…"), "{told}");
    // Lo recortado no sirve de dirección: hay que decirlo en vez de abrir otra cosa.
    let copied = Command::AddSource { scene: None, source: web("https://alertas.test/…") };
    assert!(denied(assistant(&mut b.studio, &token, copied)).message.contains("recortada"));
    asked(assistant(&mut b.studio, &token, Command::AddSource { scene: None, source: web(&format!("{PAGE}2")) }));

    b.studio.save_now();
    let audit = serde_json::to_string(&*b.studio.snapshot().audit).unwrap();
    assert!(audit.contains("https://alertas.test/…"), "{audit}");
    let settings = std::fs::read_to_string(b.dir.path().join("ajustes.json")).unwrap();
    for text in [told, audit, settings] {
        assert!(!text.contains("CLAVE-DE-ALERTAS"), "{text}");
    }
    // La persona sí exporta la dirección entera.
    let Reply::Exported { json } = run(&mut b.studio, Command::ExportScenes) else { panic!() };
    assert!(json.contains(PAGE));
}

#[test]
fn pages_from_elsewhere_stay_closed_until_allowed() {
    let mut b = bench();
    let json = format!(
        r#"{{"format":"tramoya-scenes","version":1,"scenes":[{{"name":"Ajena","sources":[
            {{"type":"color"}},{{"type":"web","url":"{PAGE}"}}]}}]}}"#
    );
    b.studio.admin(Admin::ApplyImport { json, mode: ImportMode::Replace }).map_err(|e| e.message).map(drop).unwrap();
    let id = b.studio.project().scenes[0].sources[1].id.clone();
    assert!(open_pages(&b.engine).is_empty());
    assert!(b.studio.snapshot().problems[&id].contains("permiso"));
    // Ni recolocarla, ni deshacer, ni duplicar la escena la abren.
    let place = TransformChange { x: Some(5.0), ..Default::default() };
    run(&mut b.studio, Command::UpdateSourceTransform { source: id.clone(), change: place });
    run(&mut b.studio, Command::Undo);
    let scene = b.studio.project().scenes[0].id.clone();
    run(&mut b.studio, Command::DuplicateScene { scene, name: None, canvas: None, activate: false });
    assert!(open_pages(&b.engine).is_empty());

    b.studio.admin(Admin::AllowPage(id.clone())).map_err(drop).map(drop).unwrap();
    assert_eq!(open_pages(&b.engine), [PAGE, PAGE]);
    assert!(b.studio.snapshot().problems.is_empty());

    // El permiso dura, pero es de este equipo: no viaja con el proyecto.
    b.studio.save_now();
    let project = b.studio.snapshot().project_path;
    drop(b.studio);
    let (_, engine) = open(&b.dir);
    assert_eq!(open_pages(&engine).len(), 2);
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copia.json");
    std::fs::copy(project, &copy).unwrap();
    let (mut studio, engine) = open(&elsewhere);
    studio.admin(Admin::OpenProject(copy)).map_err(|e| e.message).map(drop).unwrap();
    assert!(open_pages(&engine).is_empty());
}

#[test]
fn the_stream_key_never_leaves_the_vault() {
    let mut b = bench();
    with_destination(&mut b.studio);
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    let (_, token) = connect(&mut b.studio, ALL);
    run(&mut b.studio, Command::StartStreaming { destinations: None });
    let mut seen = String::new();
    for command in [
        Command::GetStatus,
        Command::GetCapabilities,
        Command::ListScenes,
        Command::ExportScenes,
        Command::ValidateSetup { purpose: Purpose::Streaming },
    ] {
        let Execution::Done(Ok(reply)) = assistant(&mut b.studio, &token, command) else { panic!() };
        seen += &serde_json::to_string(&reply).unwrap();
    }
    assert!(!seen.contains(KEY) && !seen.contains(&token));
    assert!(seen.contains("127.0.0.1"));
    drop(b.studio);
    let log = std::fs::read_to_string(b.dir.path().join("acciones.log")).unwrap();
    assert!(!log.contains(KEY) && !log.contains(&token));
}

#[test]
fn the_project_survives_closing_and_damage() {
    let mut b = bench();
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    b.studio.save_now();
    add(&mut b.studio, SourceType::Camera, None);
    b.studio.save_now();
    let expected = b.studio.project().clone();
    let Bench { studio, dir, .. } = b;
    drop(studio);
    let (studio, _) = open(&dir);
    assert_eq!(studio.project(), &expected);
    drop(studio);

    let file = dir.path().join("proyectos").join("Mi proyecto.json");
    std::fs::write(&file, b"{ roto").unwrap();
    let (mut studio, _) = open(&dir);
    assert_eq!(studio.project().active().sources.len(), 1, "la copia anterior");
    assert_eq!(studio.take_notices().len(), 1);
}

#[test]
fn importing_is_all_or_nothing() {
    let mut b = bench();
    let before = b.studio.project().clone();
    let bad = r#"{"format":"tramoya-scenes","version":1,"scenes":[{"name":"A","sources":[{"type":"camera"}]},
        {"name":"B","sources":[{"type":"image","path":"/etc/passwd"}]}]}"#;
    let result = b.studio.admin(Admin::ApplyImport { json: bad.into(), mode: ImportMode::Append });
    assert!(result.is_err());
    assert_eq!(b.studio.project(), &before);

    let sneaky = r#"{"format":"tramoya-scenes","version":1,"scenes":[{"name":"A"}],"start_streaming":true}"#;
    assert!(user(&mut b.studio, Command::PlanImport { json: sneaky.into() }).is_err());

    let good =
        r#"{"format":"tramoya-scenes","version":1,"scenes":[{"name":"Escena 1","sources":[{"type":"camera"}]}]}"#;
    b.studio.admin(Admin::ApplyImport { json: good.into(), mode: ImportMode::Append }).ok().unwrap();
    assert_eq!(b.studio.project().scenes[1].name, "Escena 1 2");
    let state = b.engine.lock();
    assert!(state.recording.is_none() && state.streams.is_empty());
}

#[test]
fn setup_report_finds_real_problems() {
    let mut b = bench();
    let check = Command::ValidateSetup { purpose: Purpose::Recording };
    let Reply::Report(report) = run(&mut b.studio, check.clone()) else { panic!() };
    assert!(!report.ready);
    add(&mut b.studio, SourceType::Display, Some("mon1"));
    let Reply::Report(report) = run(&mut b.studio, check) else { panic!() };
    assert!(report.ready, "{report:?}");
    // El simulador no da sonido: es un aviso, no un impedimento.
    assert!(report.checks.iter().any(|c| c.level == CheckLevel::Warning));
    let Reply::Report(report) = run(&mut b.studio, Command::ValidateSetup { purpose: Purpose::Streaming }) else {
        panic!()
    };
    assert!(!report.ready);
}

#[test]
fn unknown_ids_offer_the_real_ones() {
    let mut b = bench();
    let error = user(&mut b.studio, Command::SetActiveScene { scene: SceneId::from("scn_nada") }).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(error.options[0].name, "Escena 1");
}

#[test]
fn commands_travel_as_json() {
    let command: Command =
        serde_json::from_str(r#"{"command":"set_audio_level","input":"aud_1","level":{"change_db":-6}}"#).unwrap();
    assert!(matches!(command, Command::SetAudioLevel { level: Level::ChangeDb(v), .. } if v == -6.0));
    let list = Command::ListDevices { kind: DeviceKind::Display };
    assert_eq!(serde_json::to_string(&list).unwrap(), r#"{"command":"list_devices","kind":"display"}"#);
}

#[test]
fn the_window_is_only_woken_when_a_meter_moves() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths { data: dir.path().to_owned() };
    let (engine, state) = FakeEngine::new();
    let (handle, thread) =
        spawn(move || Studio::open(Box::new(engine), None, Box::new(MemorySecrets::default()), paths));
    let input = handle.snapshot().project.audio[0].id.clone();
    let woken = Arc::new(AtomicU32::new(0));
    let count = woken.clone();
    handle.set_waker(move || _ = count.fetch_add(1, Ordering::Relaxed));
    let after = |ms| {
        std::thread::sleep(Duration::from_millis(ms));
        woken.swap(0, Ordering::Relaxed)
    };

    after(300);
    state.lock().levels.insert(input.clone(), -75.0);
    assert_eq!(after(400), 0, "por debajo de −60 dB el medidor está vacío");
    state.lock().levels.insert(input.clone(), -20.0);
    let moved = after(400);
    assert!((1..=2).contains(&moved), "un salto y se queda quieto: {moved}");
    assert_eq!(after(400), 0, "un nivel fijo no redibuja nada");

    // Quien los pinta por su cuenta recibe también la vuelta al silencio.
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (sink, id) = (seen.clone(), input.clone());
    handle.set_meters(move |levels| {
        sink.lock().unwrap().push(levels[&id]);
        true
    });
    state.lock().levels.insert(input.clone(), -10.0);
    assert_eq!(after(400), 0, "ya lo ha enseñado otro");
    state.lock().levels.insert(input, -90.0);
    // Baja poco a poco, así que tarda en quedarse vacío.
    let limit = Instant::now() + Duration::from_secs(8);
    while seen.lock().unwrap().last().is_none_or(|db| meter_step(*db) > 0) {
        assert!(Instant::now() < limit, "nadie avisa de que se ha quedado en silencio");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(after(0), 0);

    handle.quit();
    thread.join().unwrap();
}
