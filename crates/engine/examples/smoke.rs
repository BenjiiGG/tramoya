//! Prueba del motor contra el equipo real, sin interfaz:
//! `smoke [--secs N] [--display TEXTO] [--window TEXTO] [--camera] [--out CARPETA] [--stream URL]... [--vertical URL]...`

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tramoya_engine::obs::ObsEngine;
use tramoya_engine::{EncodingSettings, Engine, EngineEvent, StreamTarget};
use tramoya_model::{
    Canvas, Color, DeviceKind, Placement, Program, Project, Scene, SceneId, Source, SourceId, SourceKind, Transform,
    adapt_to_canvas,
};

struct Log;
impl log::Log for Log {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        if r.level() <= log::Level::Warn || std::env::var_os("VERBOSE").is_some() {
            eprintln!("[{} {}] {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() {
    log::set_logger(&Log).unwrap();
    log::set_max_level(log::LevelFilter::Debug);
    let args: Vec<String> = std::env::args().collect();
    let value = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let out = PathBuf::from(value("--out").unwrap_or_else(|| ".".into()));
    let secs: u64 = value("--secs").and_then(|s| s.parse().ok()).unwrap_or(5);

    let start = Instant::now();
    let mut engine = ObsEngine::new(&out.join("config")).expect("motor");
    println!("arranque: {:?}", start.elapsed());
    println!("{}", serde_json::to_string_pretty(engine.capabilities()).unwrap());
    for kind in
        [DeviceKind::Display, DeviceKind::Window, DeviceKind::Camera, DeviceKind::Microphone, DeviceKind::SystemAudio]
    {
        let t = Instant::now();
        let devices = engine.devices(kind);
        println!("{kind:?}: {} en {:?}", devices.len(), t.elapsed());
        for d in &devices {
            println!("    {} [{}]", d.name, d.id);
        }
    }

    let mut project = Project::new("prueba");
    let canvas = project.scenes[0].canvas;
    let pick = |devices: Vec<tramoya_model::exchange::Device>, text: &str| {
        devices.into_iter().find(|d| d.name.to_lowercase().contains(&text.to_lowercase())).expect("dispositivo").id
    };
    let kind = match value("--window") {
        Some(text) => SourceKind::Window { device: pick(engine.devices(DeviceKind::Window), &text) },
        None => {
            let text = value("--display").unwrap_or_default();
            SourceKind::Display { device: pick(engine.devices(DeviceKind::Display), &text) }
        }
    };
    let sources = &mut project.scenes[0].sources;
    sources.push(Source::new("Captura", kind, Transform::placed(Placement::Full, canvas)));
    if args.iter().any(|a| a == "--camera") {
        let device = pick(engine.devices(DeviceKind::Camera), "");
        sources.push(Source::new(
            "Cámara",
            SourceKind::Camera { device },
            Transform::placed(Placement::BottomRight, canvas),
        ));
    }
    sources.push(Source::new(
        "Texto",
        SourceKind::Text { text: "Tramoya · prueba ñÁ".into(), size: 72, color: Color(255, 200, 0) },
        Transform::placed(Placement::LowerThird, canvas),
    ));
    // El micrófono se silencia: es una prueba, no hay por qué grabar la habitación.
    project.audio[0].muted = true;
    let urls: Vec<(Program, &String)> = args
        .windows(2)
        .filter_map(|w| match w[0].as_str() {
            "--stream" => Some((Program::Main, &w[1])),
            "--vertical" => Some((Program::Vertical, &w[1])),
            _ => None,
        })
        .collect();
    if urls.iter().any(|(p, _)| *p == Program::Vertical) {
        let mut scene = Scene { id: SceneId::new(), name: "Vertical".into(), ..project.scenes[0].clone() };
        scene.sources.iter_mut().for_each(|s| s.id = SourceId::new());
        adapt_to_canvas(&mut scene, Canvas::VERTICAL);
        project.vertical_scene = Some(scene.id.clone());
        project.scenes.push(scene);
    }
    println!("problemas: {:?}", engine.sync(&project).expect("sync"));
    std::thread::sleep(Duration::from_millis(1500));
    println!("tamaños: {:?}", engine.source_sizes());

    let file = out.join("prueba.mp4");
    let _ = std::fs::remove_file(&file);
    let settings = EncodingSettings { encoder: value("--encoder"), ..EncodingSettings::default() };
    let encoder = engine.start_recording(&file, &settings).expect("grabar");
    println!("codificador: {}", encoder.name);
    for (i, (program, url)) in urls.iter().enumerate() {
        let (server, key) = url.rsplit_once('/').expect("rtmp://servidor/app/clave");
        let target = StreamTarget { id: format!("d{i}"), server: server.into(), key: key.into(), program: *program };
        println!("emisión {i} ({program:?}): {}", engine.start_streaming(&target, &settings).expect("emitir").name);
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(250));
        for e in engine.poll() {
            println!("{:?} {e:?}", start.elapsed());
        }
    }
    println!("niveles: {:?}", engine.levels());
    println!("{:?}", engine.stats());
    for program in [Program::Main, Program::Vertical] {
        let feed = engine.preview(program);
        let Some(frame) = feed.latest() else { continue };
        println!("vista previa {program:?} {}×{}, {} fotogramas", frame.width, frame.height, feed.generation());
        std::fs::write(out.join(format!("vista-{program:?}.png")), frame.to_png()).unwrap();
    }
    let still = engine.render_scene(&project.scenes[0].id, canvas, 960).expect("render");
    std::fs::write(out.join("escena.png"), still.to_png()).unwrap();
    engine.stop_recording().unwrap();
    for i in 0..urls.len() {
        let _ = engine.stop_streaming(&format!("d{i}"));
    }
    let start = Instant::now();
    let mut stopped = 0;
    while stopped < 1 + urls.len() && start.elapsed() < Duration::from_secs(10) {
        for e in engine.poll() {
            println!("{e:?}");
            stopped += usize::from(matches!(e, EngineEvent::Stopped { .. }));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(engine);
    println!("cierre limpio");
}
