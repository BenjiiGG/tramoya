//! La ventana completa con un motor simulado, manejada por accesibilidad, ratón y
//! teclado.

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui::{Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use parking_lot::Mutex;
use tramoya_app::Workspace;
use tramoya_core::*;
use tramoya_engine::{FakeEngine, FakeState};
use tramoya_model::{Program, Source};

const KEY: &str = "live_clave_secreta_123";

struct Window {
    ui: Harness<'static, Option<Workspace>>,
    studio: StudioHandle,
    engine: Arc<Mutex<FakeState>>,
    thread: Option<JoinHandle<()>>,
    _dir: tempfile::TempDir,
}

impl Drop for Window {
    fn drop(&mut self) {
        self.studio.quit();
        let _ = self.thread.take().unwrap().join();
    }
}

fn window() -> Window {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths { data: dir.path().to_owned() };
    let (engine, state) = FakeEngine::new();
    let (studio, thread) =
        spawn(move || Studio::open(Box::new(engine), None, Box::new(MemorySecrets::default()), paths));
    studio.admin(Admin::SetRecordingDir(dir.path().join("videos"))).unwrap();
    let handle = studio.clone();
    let ui = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .with_context_setup(tramoya_app::theme::install)
        .build_ui_state(
            move |ui, state: &mut Option<Workspace>| {
                state.get_or_insert_with(|| Workspace::without_global_shortcuts(handle.clone(), ui.ctx())).ui(ui);
            },
            None,
        );
    Window { ui, studio, engine: state, thread: Some(thread), _dir: dir }
}

impl Window {
    /// El estudio trabaja en otro hilo: se pinta hasta que llega el resultado.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(8);
        while !done(self) {
            assert!(Instant::now() < limit, "no llegó: {what}");
            std::thread::sleep(Duration::from_millis(5));
            self.ui.step();
        }
        self.ui.run_steps(3);
    }

    fn has(&self, label: &str) -> bool {
        self.ui.query_all_by_label(label).next().is_some()
    }

    fn click(&mut self, label: &str) {
        self.until(label, |w| w.ui.query_all_by_role_and_label(Role::Button, label).next().is_some());
        self.ui.get_by_role_and_label(Role::Button, label).click_accesskit();
        self.ui.run_steps(3);
    }

    fn sources(&self) -> Vec<Source> {
        self.studio.snapshot().project.active().sources.clone()
    }

    fn add_display(&mut self) -> Source {
        for label in ["+ Fuente", "Pantalla", "Monitor A"] {
            self.click(label);
        }
        self.until("fuente", |w| w.sources().len() == 1 && w.has("Quitar de la escena"));
        self.sources().remove(0)
    }

    /// Convierte un punto del lienzo de 1920×1080 en un punto de la ventana.
    fn at(&self, x: f32, y: f32) -> Pos2 {
        let area = self.ui.get_by_label("Vista previa de la escena").rect();
        let room = area.shrink(9.0);
        let scale = (room.width() / 1920.0).min(room.height() / 1080.0);
        area.center() + Vec2::new(x - 960.0, y - 540.0) * scale
    }

    fn drag(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
        use eframe::egui::Event;
        self.ui.event(Event::ModifiersChanged(modifiers));
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers };
        self.ui.event(Event::PointerMoved(from));
        self.ui.step();
        self.ui.event(button(from, true));
        self.ui.step();
        for t in [0.3, 0.7, 1.0] {
            self.ui.event(Event::PointerMoved(from + (to - from) * t));
            self.ui.step();
        }
        self.ui.event(button(to, false));
        self.ui.step();
        self.ui.event(Event::ModifiersChanged(Modifiers::NONE));
        // Da tiempo a que el estudio aplique la última orden.
        std::thread::sleep(Duration::from_millis(80));
        self.ui.run_steps(3);
    }
}

#[test]
fn a_display_is_added_from_the_menu_and_recorded() {
    let mut w = window();
    assert!(w.has("Esta escena está vacía"));
    w.add_display();
    assert!(!w.has("Imagen…"), "el menú debe cerrarse al elegir");

    w.click("Grabar");
    w.until("grabando", |w| !w.studio.snapshot().recording.is_idle());
    w.ui.key_press_modifiers(Modifiers::COMMAND, Key::R);
    w.ui.step();
    w.until("detenida", |w| w.studio.snapshot().recording.is_idle());
    // Con duración pedida, la ventana dice hasta cuándo; y avisa si el equipo no da abasto.
    w.engine.lock().skipped = 42;
    w.studio.call(Command::StartRecording { name: None, seconds: Some(90) }).unwrap();
    w.until("duración a la vista", |w| w.ui.query_by_label_contains(" de 01:30").is_some());
    w.until("aviso de sobrecarga", |w| w.ui.query_by_label("4.2 % de fotogramas saltados").is_some());
    w.studio.call(Command::StopRecording).unwrap();
    w.until("cerrada", |w| w.studio.snapshot().recording.is_idle());
    w.engine.lock().lagged = 91;
    w.studio.call(Command::StartRecording { name: None, seconds: None }).unwrap();
    w.until("aviso por la composición", |w| w.ui.query_by_label("9.1 % de fotogramas saltados").is_some());
    w.studio.call(Command::StopRecording).unwrap();
    w.until("sin aviso al parar", |w| w.ui.query_by_label_contains("fotogramas saltados").is_none());
}

#[test]
fn sources_are_moved_scaled_and_cropped_on_the_canvas() {
    let mut w = window();
    let id = w.add_display().id;
    let change = TransformChange {
        x: Some(400.0),
        y: Some(200.0),
        width: Some(960.0),
        height: Some(540.0),
        ..Default::default()
    };
    w.studio.call(Command::UpdateSourceTransform { source: id.clone(), change }).unwrap();
    w.ui.run_steps(3);

    // Mover, sin acercarse a ningún borde.
    w.drag(w.at(800.0, 400.0), w.at(1020.0, 520.0), Modifiers::NONE);
    let t = w.sources()[0].transform;
    assert!((t.x - 620.0).abs() < 4.0 && (t.y - 320.0).abs() < 4.0, "{t:?}");
    assert_eq!((t.width, t.height), (960.0, 540.0));

    // Escalar por la esquina inferior derecha mantiene la proporción.
    w.drag(w.at(t.x + 960.0, t.y + 540.0), w.at(t.x + 480.0, t.y + 270.0), Modifiers::NONE);
    let t = w.sources()[0].transform;
    assert!((t.width - 480.0).abs() < 6.0 && (t.width / t.height - 16.0 / 9.0).abs() < 0.02, "{t:?}");

    // Los cambios seguidos de una misma fuente se deshacen juntos; tras una pausa, no.
    std::thread::sleep(Duration::from_millis(1000));
    // Alt recorta en vez de deformar.
    w.until("tamaño", |w| w.studio.snapshot().sizes.contains_key(&id));
    w.drag(w.at(t.x, t.y + t.height / 2.0), w.at(t.x + 120.0, t.y + t.height / 2.0), Modifiers::ALT);
    let c = w.sources()[0].transform;
    assert!(c.crop.left > 0 && (c.width - (t.width - 120.0)).abs() < 8.0, "{c:?}");
    assert_eq!(c.height, t.height);

    // Un arrastre entero se deshace de una vez.
    w.click("Deshacer");
    w.until("deshecho", |w| w.sources()[0].transform.crop.left == 0);
    let back = w.sources()[0].transform;
    assert!((back.width - t.width).abs() < 1.0, "{back:?} {t:?}");
}

#[test]
fn delete_and_arrows_belong_to_the_text_while_typing() {
    let mut w = window();
    w.add_display();
    w.ui.get_by_label("Nombre de la fuente").focus();
    w.ui.run_steps(2);
    w.ui.key_press(Key::Delete);
    w.ui.key_press(Key::ArrowLeft);
    w.ui.run_steps(4);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(w.sources().len(), 1);
    assert_eq!(w.sources()[0].transform.x, 0.0);

    // Al pulsar en el lienzo se deja de escribir y vuelven los atajos.
    let p = w.at(960.0, 540.0);
    w.drag(p, p, Modifiers::NONE);
    w.ui.key_press(Key::ArrowRight);
    w.ui.step();
    w.until("mover", |w| w.sources()[0].transform.x == 1.0);
    w.ui.key_press(Key::Delete);
    w.ui.step();
    w.until("quitar", |w| w.sources().is_empty());
}

#[test]
fn going_live_needs_a_click_inside_the_window() {
    let mut w = window();
    w.add_display();
    w.studio
        .admin(Admin::SaveDestination {
            id: None,
            name: "Prueba".into(),
            server: "rtmps://ejemplo.test/live".into(),
            key: Some(Secret::new(KEY)),
            canvas: Program::Main,
        })
        .unwrap();
    w.studio.admin(Admin::SetAssistantsEnabled(true)).unwrap();
    let permissions = Permissions { read: true, edit: true, record: true, stream: true, share_preview: false };
    let Ok(AdminReply::Token { token, .. }) = w.studio.admin(Admin::AddClient { name: "Claude".into(), permissions })
    else {
        panic!()
    };
    let studio = w.studio.clone();
    let ask = Command::StartStreaming { destinations: None };
    let assistant = std::thread::spawn(move || studio.assistant(token, ask, Duration::from_secs(10)));

    w.until("pregunta", |w| w.has("Emitir ahora"));
    // Ni Intro ni la barra espaciadora pueden aceptar sin querer.
    w.ui.key_press(Key::Enter);
    w.ui.key_press(Key::Space);
    w.ui.run_steps(4);
    assert!(w.has("Emitir ahora"));
    assert!(w.studio.snapshot().streaming.is_idle());
    w.click("No permitir");
    let error = assistant.join().unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::Declined);
    assert!(w.studio.snapshot().streaming.is_idle());
    assert!(w.engine.lock().streams.is_empty());

    // La persona sí puede, con su propia comprobación previa.
    w.click("Emitir…");
    w.until("comprobado", |w| w.has("Destino «Prueba» (ejemplo.test)"));
    w.click("Emitir ahora");
    w.until("en directo", |w| !w.studio.snapshot().streaming.is_idle());
}

#[test]
fn several_destinations_are_ticked_and_stopped_one_by_one() {
    let mut w = window();
    w.add_display();
    for name in ["Uno", "Dos", "Tres"] {
        let server = format!("rtmps://{}.test/live", name.to_lowercase());
        let key = Some(Secret::new(KEY));
        let save = Admin::SaveDestination { id: None, name: name.into(), server, key, canvas: Program::Main };
        w.studio.admin(save).unwrap();
    }
    w.click("Emitir…");
    // Solo el primero viene marcado.
    w.until("aviso", |w| w.has("La escena «Escena 1» se verá públicamente en «Uno»."));
    w.ui.get_by_role_and_label(Role::CheckBox, "Dos").click_accesskit();
    w.until("los dos", |w| w.has("La escena «Escena 1» se verá públicamente en «Uno» y «Dos»."));
    // La comprobación previa se rehace con cada cambio.
    w.until("comprobado", |w| w.has("Destino «Dos» (dos.test)"));
    w.click("Emitir ahora");
    w.until("en directo", |w| w.engine.lock().streams.len() == 2);

    w.click("Detener en «Uno»");
    // Hasta que «Uno» desaparece de la fila, el botón siguiente aún se mueve.
    w.until("queda uno", |w| w.studio.snapshot().streams.len() == 1);
    assert_eq!(w.engine.lock().streams.len(), 1);
    assert!(!w.studio.snapshot().streaming.is_idle());
    w.click("Emitir en más destinos…");
    w.until("diálogo", |w| w.has("ya en directo"));
}

#[test]
fn both_canvases_are_edited_and_go_live() {
    let mut w = window();
    w.add_display();
    for (name, canvas) in [("Uno", Program::Main), ("Dos", Program::Vertical)] {
        let server = format!("rtmps://{}.test/live", name.to_lowercase());
        let save = Admin::SaveDestination { id: None, name: name.into(), server, key: Some(Secret::new(KEY)), canvas };
        w.studio.admin(save).unwrap();
    }
    let ids: Vec<String> = w.studio.snapshot().destinations.iter().map(|d| d.id.clone()).collect();
    w.studio.admin(Admin::SelectDestination { id: ids[1].clone(), selected: true }).unwrap();

    // Con el lienzo apagado no se puede emitir, y se enciende desde el propio aviso.
    w.click("Emitir…");
    w.until("aviso", |w| w.has("Recibe el lienzo vertical, que está apagado. Enciéndelo en la lista de escenas."));
    assert!(w.ui.get_by_role_and_label(Role::Button, "Emitir ahora").accesskit_node().is_disabled());
    w.ui.query_all_by_label("Lienzo vertical a la vez").last().unwrap().click_accesskit();
    w.until("las dos escenas", |w| {
        w.has("La escena «Escena 1» se verá públicamente en «Uno».")
            && w.has("La escena «Escena 1 (vertical)» se verá públicamente en «Dos».")
    });
    w.until("listo", |w| !w.ui.get_by_role_and_label(Role::Button, "Emitir ahora").accesskit_node().is_disabled());
    w.click("Emitir ahora");
    w.until("en directo", |w| w.engine.lock().streams.len() == 2);
    let canvases: Vec<Program> = w.engine.lock().streams.iter().map(|s| s.2).collect();
    assert_eq!(canvases, [Program::Main, Program::Vertical]);
    // Los avisos no tapan los botones para detener cada emisión.
    w.until("avisos", |w| w.has("Cerrar") && w.has("Detener en «Dos»"));
    let stop = w.ui.get_by_role_and_label(Role::Button, "Detener en «Dos»").rect();
    assert!(w.ui.query_all_by_label("Cerrar").all(|n| n.rect().bottom() < stop.top()));

    // Pulsar en el lienzo vertical pasa a editarlo: lo que se añade va a su escena.
    let count = |w: &Window, program| w.studio.snapshot().project.on(program).unwrap().sources.len();
    let area = w.ui.get_by_label("Vista previa del lienzo vertical").rect();
    let corner = Pos2::new(area.center().x, area.top() + 12.0);
    w.drag(corner, corner, Modifiers::NONE);
    for label in ["+ Fuente", "Texto"] {
        w.click(label);
    }
    w.until("texto", |w| count(w, Program::Vertical) == 2);
    assert_eq!(count(&w, Program::Main), 1);
    // Y elegir la horizontal en la lista, al revés.
    w.ui.query_all_by_role(Role::Button)
        .find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Escena 1") && !l.contains('(')))
        .unwrap()
        .click_accesskit();
    w.ui.run_steps(3);
    for label in ["+ Fuente", "Texto"] {
        w.click(label);
    }
    w.until("texto", |w| count(w, Program::Main) == 2);
    assert_eq!(count(&w, Program::Vertical), 2);
}

#[test]
fn many_destinations_leave_the_buttons_in_view() {
    let mut w = window();
    w.add_display();
    for i in 0..8 {
        let save = Admin::SaveDestination {
            id: None,
            name: format!("Canal {i}"),
            server: "rtmp://ejemplo.test/live".into(),
            key: Some(Secret::new(KEY)),
            canvas: Program::Main,
        };
        w.studio.admin(save).unwrap();
    }
    for d in w.studio.snapshot().destinations.iter() {
        w.studio.admin(Admin::SelectDestination { id: d.id.clone(), selected: true }).unwrap();
    }
    w.click("Emitir…");
    w.until("comprobado", |w| w.has("Destino «Canal 7» (ejemplo.test)"));
    let button = w.ui.get_by_role_and_label(Role::Button, "Emitir ahora").rect();
    assert!(button.bottom() < 800.0 && button.top() > 0.0, "{button:?}");
}

#[test]
fn the_stream_key_never_reaches_the_screen() {
    let mut w = window();
    w.click("Ajustes");
    w.ui.get_by_label("Emisión").click_accesskit();
    w.ui.run_steps(3);
    w.studio
        .admin(Admin::SaveDestination {
            id: None,
            name: "Mi canal".into(),
            server: "rtmps://ejemplo.test/live".into(),
            key: Some(Secret::new(KEY)),
            canvas: Program::Main,
        })
        .unwrap();
    w.until("destino", |w| w.has("Mi canal"));
    w.click("Cambiar");
    let tree = format!("{:?}", w.ui.root());
    assert!(!tree.contains(KEY));
    assert!(!format!("{:?}", w.studio.snapshot().settings).contains(KEY));
}

#[test]
fn a_web_page_is_added_changed_and_never_shown_whole() {
    const PAGE: &str = "https://alertas.test/v3/CLAVE-DE-ALERTAS";
    let mut w = window();
    let write = |w: &mut Window, text: &str| {
        w.until("dirección", |w| w.has("Dirección de la página"));
        w.ui.get_by_label("Dirección de la página").focus();
        w.ui.run_steps(2);
        w.ui.key_press_modifiers(Modifiers::COMMAND, Key::A);
        w.ui.run_steps(2);
        w.ui.event(eframe::egui::Event::Paste(text.into()));
        w.ui.run_steps(2);
    };
    w.click("+ Fuente");
    w.click("Página web…");
    // Lo que no vale se dice ahí mismo, sin cerrar la ventana.
    write(&mut w, "file:///C:/Windows/win.ini");
    w.click("Añadir");
    assert!(w.has("Dirección web no válida: debe empezar por https:// o http://."));
    write(&mut w, PAGE);
    w.ui.key_press(Key::Enter);
    w.until("página", |w| w.sources().len() == 1 && w.has("Volver a cargar"));
    let page = w.sources().remove(0);
    assert_eq!(page.kind.page(), Some(PAGE));
    assert_eq!((page.transform.width, page.transform.height), (1920.0, 1080.0));
    assert!(w.studio.snapshot().problems.is_empty(), "lo que añade la persona ya tiene permiso");

    // Tramoya puede salir en el directo: la dirección entera no se deja a la vista.
    assert!(w.has("https://alertas.test/…"));
    assert!(!format!("{:?}", w.ui.root()).contains("CLAVE-DE-ALERTAS"));

    w.click("Volver a cargar");
    w.until("recarga", |w| w.engine.lock().reloaded == [page.id.clone()]);
    w.click("Cambiar…");
    write(&mut w, "http://localhost:8080/");
    w.click("Cambiar");
    w.until("cambiada", |w| w.sources()[0].kind.page() == Some("http://localhost:8080/"));
}

#[test]
fn an_imported_page_waits_for_the_person() {
    let mut w = window();
    let json = r#"{"format":"tramoya-scenes","version":1,"scenes":[{"name":"Ajena","sources":[
        {"type":"web","name":"Chat","url":"https://chat.test/sala?c=1","page_size":{"width":400,"height":600}}]}]}"#;
    w.studio.admin(Admin::ApplyImport { json: json.into(), mode: ImportMode::Replace }).unwrap();
    let opened = |w: &Window| w.engine.lock().project.as_ref().unwrap().active().sources.len();
    w.until("importada", |w| w.has("Chat"));
    assert_eq!(opened(&w), 0);
    w.click("Chat");
    w.until("aviso", |w| w.has("https://chat.test/sala?c=1"));
    w.click("Permitir esta página");
    w.until("abierta", |w| opened(w) == 1 && w.has("Volver a cargar"));
    w.click("Como su hueco");
    let size = |w: &Window| match w.sources()[0].kind {
        tramoya_model::SourceKind::Web { page_size, .. } => (page_size.width, page_size.height),
        _ => unreachable!(),
    };
    w.until("tamaño", |w| size(w) == (1920, 1080));
}

#[test]
fn scenes_are_pasted_checked_and_applied() {
    let mut w = window();
    w.click("Proyecto");
    w.click("Importar o exportar escenas (JSON)…");
    let editor = |w: &Window| w.ui.query_by_label("JSON de escenas").is_some();
    w.until("ventana", editor);
    w.ui.get_by_label("JSON de escenas").focus();
    w.ui.run_steps(2);
    let bad = r#"{"format":"tramoya-scenes","version":1,"scenes":[{"name":"Rota","canvas":{"width":1920,"height":1080},"sources":[{"type":"image","path":"C:/no/existe.png"}]}]}"#;
    let good = r##"{"format":"tramoya-scenes","version":1,"scenes":[{"name":"Pegada","canvas":{"width":1080,"height":1920},"sources":[{"type":"color","color":"#203040"},{"type":"text","text":"Hola","placement":"lower_third"}]}]}"##;
    w.ui.event(eframe::egui::Event::Paste(bad.into()));
    w.ui.run_steps(2);
    w.click("Validar y previsualizar");
    w.until("resultado", |w| w.has("Añadir a mi proyecto"));
    assert!(w.ui.get_by_label("Añadir a mi proyecto").accesskit_node().is_disabled());

    w.ui.get_by_label("JSON de escenas").focus();
    w.ui.key_press_modifiers(Modifiers::COMMAND, Key::A);
    w.ui.run_steps(2);
    w.ui.event(eframe::egui::Event::Paste(good.into()));
    w.ui.run_steps(2);
    assert_eq!(w.studio.snapshot().project.scenes.len(), 1, "previsualizar no cambia nada");
    w.click("Validar y previsualizar");
    w.until("válido", |w| {
        w.ui.query_by_label("Añadir a mi proyecto").is_some_and(|n| !n.accesskit_node().is_disabled())
    });
    w.click("Añadir a mi proyecto");
    w.until("aplicado", |w| w.studio.snapshot().project.scenes.len() == 2);
    assert!(w.studio.snapshot().project.scenes[1].canvas.is_vertical());
}
