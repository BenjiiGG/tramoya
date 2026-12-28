//! Comprueba que cada escena conserva sus posiciones aunque cambie el lienzo.
use tramoya_engine::Engine;
use tramoya_engine::obs::ObsEngine;
use tramoya_model::{Canvas, Color, Fit, Project, Scene, Source, SourceKind, Transform};

/// Una franja roja de 200×200 en (100, `y`) sobre fondo vacío.
fn scene(name: &str, canvas: Canvas, y: f32) -> Scene {
    let mut scene = Scene::new(name, canvas);
    let transform = Transform { x: 100.0, y, width: 200.0, height: 200.0, crop: Default::default(), fit: Fit::Stretch };
    scene.sources.push(Source::new("Caja", SourceKind::Color { color: Color(255, 0, 0) }, transform));
    scene
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("carpeta"));
    let mut engine = ObsEngine::new(&out.join("config")).expect("motor");
    let mut project = Project::new("lienzos");
    project.scenes = vec![scene("H", Canvas::HORIZONTAL, 700.0), scene("V", Canvas::VERTICAL, 1500.0)];
    let (h, v) = (project.scenes[0].id.clone(), project.scenes[1].id.clone());
    let mut wrong = 0;
    for active in [&h, &v, &h] {
        project.active_scene = active.clone();
        engine.sync(&project).expect("sync");
        for s in &project.scenes {
            let frame = engine.render_scene(&s.id, s.canvas, 1920).expect("render");
            let red = |x: u32, y: u32| frame.rgba[((y * frame.width + x) * 4) as usize] > 200;
            let points =
                (0..frame.height).flat_map(|y| (0..frame.width).map(move |x| (x, y))).filter(|&(x, y)| red(x, y));
            let (mut min, mut max) = ((u32::MAX, u32::MAX), (0, 0));
            for (x, y) in points {
                min = (min.0.min(x), min.1.min(y));
                max = (max.0.max(x + 1), max.1.max(y + 1));
            }
            let t = &s.sources[0].transform;
            let expected = ((t.x as u32, t.y as u32), ((t.x + t.width) as u32, (t.y + t.height) as u32));
            let ok = (min, max) == expected;
            wrong += usize::from(!ok);
            println!(
                "activa {} · escena {}: {min:?}–{max:?} {}",
                project.active().name,
                s.name,
                if ok { "bien" } else { "MAL" }
            );
        }
    }
    println!("{wrong} mal");
    std::process::exit(i32::from(wrong > 0));
}
