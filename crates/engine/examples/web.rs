//! Prueba de las páginas web contra el navegador de OBS real, con un servidor
//! local propio y sin salir a internet: `web [--out CARPETA]`.
//! Termina con error si algo no es como se espera.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tramoya_engine::obs::ObsEngine;
use tramoya_engine::{Engine, Frame};
use tramoya_model::{Canvas, Color, PageSize, Placement, Project, Scene, Source, SourceKind, Transform};

/// Lo que las páginas cuentan al servidor y cuántas veces se pide cada ruta.
#[derive(Default)]
struct Seen {
    reports: HashMap<String, String>,
    requests: HashMap<String, u32>,
}

type Shared = Arc<Mutex<Seen>>;

static LOG: Mutex<String> = Mutex::new(String::new());

struct Log;
impl log::Log for Log {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        let line = format!("[{} {}] {}\n", r.level(), r.target(), r.args());
        if r.level() <= log::Level::Warn || std::env::var_os("VERBOSE").is_some() {
            eprint!("{line}");
        }
        LOG.lock().unwrap().push_str(&line);
    }
    fn flush(&self) {}
}

const REPORT: &str = "const say=(k,v)=>fetch('/report?'+k+'='+encodeURIComponent(String(v)));";

fn page(path: &str, disk: &str) -> Option<String> {
    let body = match path {
        // Mitad izquierda roja opaca, mitad derecha azul al 50 %, abajo nada.
        "/overlay" => format!(
            "<style>html,body{{margin:0}}div{{position:absolute;top:0;height:50vh;width:50vw}}</style>\
             <div style='left:0;background:#f00'></div><div style='left:50vw;background:rgba(0,0,255,.5)'></div>\
             <script>{REPORT}
               say('size',innerWidth+'x'+innerHeight);
               addEventListener('resize',()=>say('resized',innerWidth+'x'+innerHeight));
               let n=0,t=performance.now();
               const tick=()=>{{n++;const s=performance.now()-t;
                 if(s>2000){{say('fps',(n*1000/s).toFixed(1));n=0;t=performance.now()}}requestAnimationFrame(tick)}};
               tick();
             </script>"
        ),
        "/probe" => format!(
            "<body><input id=i title='una pista' autofocus><iframe id=f></iframe><script>{REPORT}
               (async()=>{{
                 say('obs',typeof window.obsstudio);
                 try{{const l=await Promise.race([new Promise(r=>window.obsstudio.getControlLevel(r)),
                   new Promise(r=>setTimeout(()=>r('sin respuesta'),1500))]);say('level',l)}}catch(e){{say('level','error')}}
                 try{{const l=await Promise.race([new Promise(r=>window.obsstudio.getCurrentScene(r)),
                   new Promise(r=>setTimeout(()=>r('sin respuesta'),1500))]);say('scene',JSON.stringify(l))}}
                   catch(e){{say('scene','error')}}
                 try{{const r=await fetch('http://absolute/{disk}');say('disk_fetch',(await r.text()).length)}}
                   catch(e){{say('disk_fetch','bloqueado')}}
                 const img=new Image();img.onload=()=>say('disk_img','abierto');img.onerror=()=>say('disk_img','bloqueado');
                 img.src='http://absolute/{disk}.png';
                 try{{const r=await fetch('file:///{disk}');say('file_fetch',(await r.text()).length)}}
                   catch(e){{say('file_fetch','bloqueado')}}
                 document.getElementById('i').focus();
                 say('popup',window.open('/popup')===null?'bloqueada':'abierta');
                 console.error('fallo con '+location.href);
                 alert('hola');say('after_alert','sigue');
               }})();
             </script>"
        ),
        "/popup" => "ventana".into(),
        "/jump" => format!("<script>setTimeout(()=>location='http://absolute/{disk}?jump',300)</script>"),
        _ => return None,
    };
    Some(format!("<!doctype html><meta charset=utf-8>{body}"))
}

fn serve(stream: TcpStream, seen: &Shared, disk: &str) {
    let mut lines = BufReader::new(&stream).lines();
    let Some(Ok(first)) = lines.next() else { return };
    for line in lines.by_ref() {
        if line.is_ok_and(|l| l.is_empty()) {
            break;
        }
    }
    let target = first.split(' ').nth(1).unwrap_or("/").to_owned();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let answer = |head: &str, body: &str| {
        let _ = write!(&stream, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    };
    *seen.lock().unwrap().requests.entry(path.to_owned()).or_default() += 1;
    match path {
        "/report" => {
            if let Some((k, v)) = query.split_once('=') {
                seen.lock().unwrap().reports.insert(k.to_owned(), v.replace("%20", " ").replace("%22", "\""));
            }
            answer("204 No Content\r\nAccess-Control-Allow-Origin: *", "");
        }
        "/redirect" => answer(&format!("302 Found\r\nLocation: http://absolute/{disk}"), ""),
        path => match page(path, disk) {
            Some(html) => answer("200 OK\r\nContent-Type: text/html\r\nCache-Control: max-age=600", &html),
            None => answer("404 Not Found", ""),
        },
    }
}

fn start_server(disk: String) -> (u16, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Shared::default();
    let state = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (state, disk) = (state.clone(), disk.clone());
            std::thread::spawn(move || serve(stream, &state, &disk));
        }
    });
    (port, seen)
}

struct Checks(u32);
impl Checks {
    fn check(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        println!("{} {name}: {detail}", if ok { "bien " } else { "MAL  " });
        self.0 += u32::from(!ok);
    }
}

fn wait(seen: &Shared, key: &str, seconds: u64) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(value) = seen.lock().unwrap().reports.get(key) {
            return Some(value.clone());
        }
        if Instant::now() > deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Color en un punto dado en proporción al lienzo.
fn pixel(frame: &Frame, x: f32, y: f32) -> [u8; 3] {
    let at = |v: f32, side: u32| (v * side as f32) as usize;
    let i = (at(y, frame.height) * frame.width as usize + at(x, frame.width)) * 4;
    [frame.rgba[i], frame.rgba[i + 1], frame.rgba[i + 2]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
}

/// Procesos del navegador que cuelgan de este.
#[cfg(windows)]
fn helpers() -> String {
    let script = format!(
        "@(Get-CimInstance Win32_Process -Filter \"Name='obs-browser-page.exe'\" | ? ParentProcessId -eq {} | \
         measure WorkingSetSize -Sum | % {{ \"$($_.Count) $([math]::Round($_.Sum/1MB))\" }})",
        std::process::id()
    );
    let output = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}
#[cfg(not(windows))]
fn helpers() -> String {
    let output = std::process::Command::new("pgrep").args(["-c", "obs-browser-page"]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn main() {
    log::set_logger(&Log).unwrap();
    log::set_max_level(log::LevelFilter::Debug);
    let args: Vec<String> = std::env::args().collect();
    let out = args.iter().position(|a| a == "--out").and_then(|i| args.get(i + 1)).map_or(".".into(), PathBuf::from);
    std::fs::create_dir_all(&out).unwrap();
    let out = std::path::absolute(out).unwrap();
    // Una página del disco, toda roja: así se ve si alguien consigue abrirla.
    let local = out.join("disco.html");
    let (port, seen) = start_server({
        std::fs::write(&local, "<body style='background:#f00'>").unwrap();
        local.to_string_lossy().replace('\\', "/")
    });
    let url = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let mut t = Checks(0);

    let started = Instant::now();
    let mut engine = ObsEngine::new(&out.join("config")).expect("motor");
    println!("arranque del motor: {:?}", started.elapsed());
    let supported = engine.capabilities().supports("web_overlays");
    t.check("el motor incluye el navegador", supported, supported);
    if !supported {
        std::process::exit(1);
    }

    // Verde de fondo, la página encima, en dos escenas de distinto tamaño.
    let mut project = Project::new("prueba");
    let canvas = project.scenes[0].canvas;
    let web = |path: &str| SourceKind::Web { url: url(path), page_size: PageSize { width: 1920, height: 1080 } };
    let full = |name: &str, kind, canvas| Source::new(name, kind, Transform::placed(Placement::Full, canvas));
    let green = SourceKind::Color { color: Color(0, 255, 0) };
    let overlay = full("Overlay", web("/overlay?clave=SECRETA"), canvas);
    let id = overlay.id.clone();
    project.scenes[0].sources = vec![full("Fondo", green, canvas), overlay];
    let mut tall = Scene::new("Vertical", Canvas::VERTICAL);
    tall.sources.push(full("La misma", web("/overlay?clave=SECRETA"), Canvas::VERTICAL));
    project.vertical_scene = Some(tall.id.clone());
    project.scenes.push(tall);

    let before = Instant::now();
    let problems = engine.sync(&project).expect("sync");
    println!("primera página, con el arranque del navegador: {:?}", before.elapsed());
    t.check("sin problemas", problems.is_empty(), format!("{problems:?}"));
    let size = wait(&seen, "size", 20);
    println!("la página responde a los {:?}", before.elapsed());
    t.check("tamaño de la página", size.as_deref() == Some("1920x1080"), format!("{size:?}"));
    // La primera medida incluye el arranque.
    wait(&seen, "fps", 10);
    seen.lock().unwrap().reports.remove("fps");
    let fps = wait(&seen, "fps", 10).and_then(|f| f.parse::<f32>().ok()).unwrap_or_default();
    t.check("se anima a los fotogramas del proyecto", (27.0..=33.0).contains(&fps), format!("{fps} fps de 30"));

    let frame = engine.render_scene(&project.scenes[0].id, canvas, 960).expect("render");
    std::fs::write(out.join("overlay.png"), frame.to_png()).unwrap();
    let [red, mix, green] = [pixel(&frame, 0.25, 0.25), pixel(&frame, 0.75, 0.25), pixel(&frame, 0.5, 0.75)];
    t.check("zona opaca", near(red, [255, 0, 0]), format!("{red:?}"));
    // OBS mezcla en luz lineal: la mitad de 255 es 188, no 128.
    t.check("zona translúcida sobre el verde", near(mix, [0, 188, 128]), format!("{mix:?}"));
    t.check("zona transparente", near(green, [0, 255, 0]), format!("{green:?}"));
    let loads = |seen: &Shared| seen.lock().unwrap().requests.get("/overlay").copied().unwrap_or_default();
    t.check("dos escenas comparten la página", loads(&seen) == 1, format!("{} carga(s)", loads(&seen)));

    engine.reload_page(&id).expect("recargar");
    std::thread::sleep(Duration::from_millis(1200));
    t.check("recargar no usa la copia guardada", loads(&seen) == 2, format!("{} cargas", loads(&seen)));

    for scene in &mut project.scenes {
        for source in &mut scene.sources {
            if let SourceKind::Web { page_size, .. } = &mut source.kind {
                *page_size = PageSize { width: 800, height: 600 };
            }
        }
    }
    engine.sync(&project).expect("sync");
    let resized = wait(&seen, "resized", 5).or_else(|| seen.lock().unwrap().reports.get("size").cloned());
    t.check(
        "cambiar el tamaño",
        resized.as_deref() == Some("800x600"),
        format!("{resized:?}, {} cargas", loads(&seen)),
    );

    println!("procesos y MB del navegador: {}", helpers());

    // Página que intenta salirse de lo suyo.
    let probe = |engine: &mut ObsEngine, project: &mut Project, address: String| {
        project.scenes[0].sources[1].kind =
            SourceKind::Web { url: address, page_size: PageSize { width: 640, height: 360 } };
        project.scenes[1].sources[0].visible = false;
        engine.sync(project).expect("sync")
    };
    probe(&mut engine, &mut project, url("/probe?clave=SECRETA"));
    let after = wait(&seen, "after_alert", 12);
    wait(&seen, "disk_img", 5);
    let got = |k: &str| seen.lock().unwrap().reports.get(k).cloned().unwrap_or_else(|| "nada".into());
    t.check("un aviso de la página no la bloquea", after.is_some(), got("after_alert"));
    t.check("no controla OBS", got("scene") != "nada" && !got("scene").contains("name"), got("scene"));
    println!("      window.obsstudio: {}, nivel: {}", got("obs"), got("level"));
    t.check("no lee el disco con fetch", got("disk_fetch") == "bloqueado", got("disk_fetch"));
    t.check("no lee el disco con una imagen", got("disk_img") == "bloqueado", got("disk_img"));
    t.check("no lee file://", got("file_fetch") == "bloqueado", got("file_fetch"));
    let popups = seen.lock().unwrap().requests.get("/popup").copied().unwrap_or_default();
    t.check("no abre ventanas", popups == 0, format!("{}, {popups} cargas", got("popup")));

    // `http://absolute/` es como `obs-browser` abre HTML del disco. La primera va
    // directa, saltándose la validación del modelo: es lo que tiene que fallar para
    // que las otras dos digan algo.
    let local = local.to_string_lossy().replace('\\', "/");
    let ways = [
        ("pedirla directamente", format!("http://absolute/{local}")),
        ("una redirección", url("/redirect")),
        ("un salto de la propia página", url("/jump")),
    ];
    for (name, address) in ways {
        probe(&mut engine, &mut project, address);
        std::thread::sleep(Duration::from_millis(2500));
        let frame = engine.render_scene(&project.scenes[0].id, canvas, 320).expect("render");
        let shown = pixel(&frame, 0.5, 0.5);
        t.check(&format!("{name} no abre un archivo del disco"), near(shown, [0, 255, 0]), format!("{shown:?}"));
    }

    // Un servidor que no responde no debe tumbar nada ni dejar restos.
    probe(&mut engine, &mut project, "http://127.0.0.1:9/".into());
    std::thread::sleep(Duration::from_millis(1500));
    let frame = engine.render_scene(&project.scenes[0].id, canvas, 320).expect("render");
    let empty = pixel(&frame, 0.25, 0.25);
    t.check("un servidor caído deja la página vacía", near(empty, [0, 255, 0]), format!("{empty:?}"));

    let leaked = LOG.lock().unwrap().contains("SECRETA");
    let reported = LOG.lock().unwrap().contains("fallo con");
    t.check(
        "la clave no llega al registro",
        reported && !leaked,
        format!("error registrado: {reported}, clave: {leaked}"),
    );

    let closing = Instant::now();
    drop(engine);
    println!("cierre: {:?}", closing.elapsed());
    std::thread::sleep(Duration::from_millis(500));
    let left = helpers();
    t.check("no quedan procesos del navegador", left.is_empty() || left.starts_with('0'), format!("«{left}»"));
    println!("{}", if t.0 == 0 { "todo bien".into() } else { format!("{} comprobaciones mal", t.0) });
    std::process::exit(i32::from(t.0 > 0));
}
