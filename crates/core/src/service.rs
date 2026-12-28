//! El hilo del estudio y la forma de hablar con él.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, unbounded};
use parking_lot::{Mutex, RwLock};
use tramoya_engine::{Capabilities, PreviewFeed, Stats};
use tramoya_model::{InputId, Program, Project, SourceId};

use crate::audit::AuditEntry;
use crate::confirm::ConfirmationView;
use crate::studio::{Admin, AdminReply, Execution, Studio};
use crate::view::{DestinationView, OutputState, Reply, StreamView};
use crate::{Actor, Command, CommandError, ErrorCode, Settings, bridge};

/// Ritmo de medidores y eventos.
const TICK: Duration = Duration::from_millis(33);
/// Los medidores no necesitan más, y cada cambio redibuja la ventana.
const METERS: Duration = Duration::from_millis(50);
/// Rendimiento y tamaños cambian solos; con esto basta para enseñarlos.
const REFRESH: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub level: NoticeLevel,
    pub text: String,
}

impl Notice {
    pub fn info(text: impl Into<String>) -> Self {
        Self { level: NoticeLevel::Info, text: text.into() }
    }
    pub fn success(text: impl Into<String>) -> Self {
        Self { level: NoticeLevel::Success, text: text.into() }
    }
    pub fn warning(text: impl Into<String>) -> Self {
        Self { level: NoticeLevel::Warning, text: text.into() }
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self { level: NoticeLevel::Error, text: text.into() }
    }
}

/// Foto del estudio para pintar la interfaz sin esperar a nadie.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub project: Project,
    pub project_path: PathBuf,
    pub unsaved: bool,
    pub capabilities: Capabilities,
    pub engine_error: Option<String>,
    pub recording: OutputState,
    pub recording_file: Option<PathBuf>,
    pub recording_limit: Option<u32>,
    pub streaming: OutputState,
    pub streams: Vec<StreamView>,
    pub problems: HashMap<SourceId, String>,
    pub sizes: HashMap<SourceId, (u32, u32)>,
    pub stats: Stats,
    pub confirmations: Vec<ConfirmationView>,
    pub settings: Settings,
    pub destinations: Vec<DestinationView>,
    pub audit: Arc<Vec<AuditEntry>>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Por qué los asistentes no pueden conectarse, si están activados.
    pub bridge_error: Option<String>,
}

enum Message {
    Run(Command, Sender<Result<Reply, CommandError>>),
    /// Sin nadie esperando: los errores se enseñan como aviso.
    Fire(Command),
    Admin(Admin, Sender<Result<AdminReply, CommandError>>),
    FireAdmin(Admin),
    Assistant {
        token: String,
        command: Command,
        reply: Sender<Execution>,
    },
    Quit,
}

type Waker = Box<dyn Fn() + Send + Sync>;
/// Recibe los niveles cuando cambian y dice si los ha enseñado él.
type MeterSink = Box<dyn Fn(&HashMap<InputId, f32>) -> bool + Send + Sync>;

struct Shared {
    snapshot: RwLock<Arc<Snapshot>>,
    levels: Mutex<HashMap<InputId, f32>>,
    notices: Mutex<Vec<Notice>>,
    previews: [PreviewFeed; 2],
    waker: Mutex<Option<Waker>>,
    meters: Mutex<Option<MeterSink>>,
}

impl Shared {
    fn wake(&self) {
        if let Some(waker) = &*self.waker.lock() {
            waker();
        }
    }
}

#[derive(Clone)]
pub struct StudioHandle {
    tx: Sender<Message>,
    shared: Arc<Shared>,
}

/// Arranca el estudio en su propio hilo. `open` se ejecuta en él, porque el motor
/// no se puede mover de hilo. Vuelve cuando el estudio está listo.
pub fn spawn(open: impl FnOnce() -> Studio + Send + 'static) -> (StudioHandle, JoinHandle<()>) {
    let (tx, rx) = unbounded();
    let (ready_tx, ready_rx) = bounded(1);
    let thread = std::thread::Builder::new()
        .name("estudio".into())
        .spawn(move || {
            let mut studio = open();
            studio.tick();
            let shared = Arc::new(Shared {
                snapshot: RwLock::new(Arc::new(studio.snapshot())),
                levels: Mutex::default(),
                notices: Mutex::default(),
                previews: [Program::Main, Program::Vertical].map(|p| studio.engine.preview(p)),
                waker: Mutex::default(),
                meters: Mutex::default(),
            });
            let handle = StudioHandle { tx, shared };
            let _ = ready_tx.send(handle.clone());
            run(studio, &rx, handle);
        })
        .expect("el sistema no permite crear hilos");
    let handle = ready_rx.recv().expect("el hilo del estudio no arrancó");
    (handle, thread)
}

fn run(mut studio: Studio, rx: &Receiver<Message>, handle: StudioHandle) {
    let shared = handle.shared.clone();
    let mut server: Option<bridge::Server> = None;
    let mut bridge_error: Option<String> = None;
    let mut published = None;
    let mut refreshed = Instant::now();
    let mut next_tick = Instant::now();
    let mut metered = (Instant::now(), Vec::new());
    loop {
        let mut answer = None;
        match rx.recv_deadline(next_tick) {
            Ok(Message::Quit) => break,
            Ok(message) => answer = handle_message(&mut studio, message, &shared),
            Err(RecvTimeoutError::Timeout) => {
                studio.tick();
                shared.levels.lock().clone_from(&studio.peaks);
                if metered.0.elapsed() >= METERS {
                    let seen = visible(&studio.peaks);
                    let drawn = || shared.meters.lock().as_ref().is_some_and(|sink| sink(&studio.peaks));
                    if metered.1 != seen && !drawn() {
                        shared.wake();
                    }
                    metered = (Instant::now(), seen);
                }
                next_tick = Instant::now() + TICK;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
        // El canal local existe solo mientras los asistentes están activados.
        let enabled = studio.settings.assistants_enabled;
        if enabled && server.is_none() && bridge_error.is_none() {
            match bridge::Server::start(handle.clone()) {
                Ok(started) => server = Some(started),
                Err(e) => bridge_error = Some(format!("No se pudo abrir el canal local de asistentes: {e}")),
            }
            published = None;
        } else if !enabled && (server.is_some() || bridge_error.is_some()) {
            server = None;
            bridge_error = None;
            published = None;
        }
        let notices = studio.take_notices();
        let notified = !notices.is_empty();
        shared.notices.lock().extend(notices);
        if published != Some(studio.revision()) || refreshed.elapsed() >= REFRESH {
            let next = Snapshot { bridge_error: bridge_error.clone(), ..studio.snapshot() };
            // El tamaño y los fallos de una fuente se descubren solos, sin que cambie el proyecto.
            let changed = published != Some(studio.revision()) || {
                let last = shared.snapshot.read();
                last.sizes != next.sizes || last.problems != next.problems
            };
            *shared.snapshot.write() = Arc::new(next);
            published = Some(studio.revision());
            refreshed = Instant::now();
            if changed {
                shared.wake();
            }
        }
        // Después de publicar: quien recibe la respuesta ya ve el estado al que da lugar.
        if let Some(send) = answer {
            send();
            shared.wake();
        } else if notified {
            shared.wake();
        }
    }
    drop(server);
    studio.save_now();
}

type Answer = Box<dyn FnOnce()>;

/// Altura de un medidor, de 0 a [`METER_STEPS`]: medios decibelios desde −60. Por debajo
/// no se oye nada útil.
pub fn meter_step(db: f32) -> u8 {
    ((db.clamp(-60.0, 0.0) + 60.0) * 2.0).round() as u8
}

pub const METER_STEPS: u8 = 120;

/// Lo que se distingue en los medidores. El silencio no cuenta.
fn visible(peaks: &HashMap<InputId, f32>) -> Vec<(InputId, u8)> {
    let mut steps: Vec<_> =
        peaks.iter().map(|(id, db)| (id.clone(), meter_step(*db))).filter(|(_, step)| *step > 0).collect();
    steps.sort();
    steps
}

fn handle_message(studio: &mut Studio, message: Message, shared: &Shared) -> Option<Answer> {
    let complain = |e: CommandError| {
        let text = e.hint.map_or(e.message.clone(), |h| format!("{} {h}", e.message));
        shared.notices.lock().push(Notice::error(text));
        shared.wake();
    };
    // Si quien preguntó ya no escucha, la respuesta se descarta sin más.
    match message {
        Message::Run(command, reply) => {
            if let Execution::Done(result) = studio.execute(&Actor::User, command) {
                return Some(Box::new(move || drop(reply.send(result))));
            }
        }
        Message::Fire(command) => {
            if let Execution::Done(Err(e)) = studio.execute(&Actor::User, command) {
                complain(e);
            }
        }
        Message::Admin(admin, reply) => {
            let result = studio.admin(admin);
            return Some(Box::new(move || drop(reply.send(result))));
        }
        Message::FireAdmin(admin) => {
            if let Err(e) = studio.admin(admin) {
                complain(e);
            }
        }
        Message::Assistant { token, command, reply } => {
            let execution = match studio.authenticate(&token) {
                Ok(actor) => studio.execute(&actor, command),
                Err(e) => Execution::Done(Err(e)),
            };
            return Some(Box::new(move || drop(reply.send(execution))));
        }
        Message::Quit => {}
    }
    None
}

fn closed() -> CommandError {
    CommandError::new(ErrorCode::Internal, "Tramoya se está cerrando.")
}

impl StudioHandle {
    /// Pide algo y espera la respuesta por el canal devuelto.
    pub fn send(&self, command: Command) -> Receiver<Result<Reply, CommandError>> {
        let (tx, rx) = bounded(1);
        let _ = self.tx.send(Message::Run(command, tx));
        rx
    }

    pub fn call(&self, command: Command) -> Result<Reply, CommandError> {
        self.send(command).recv().unwrap_or_else(|_| Err(closed()))
    }

    /// Pide algo sin esperar; si falla, aparece un aviso.
    pub fn fire(&self, command: Command) {
        let _ = self.tx.send(Message::Fire(command));
    }

    pub fn admin(&self, admin: Admin) -> Result<AdminReply, CommandError> {
        let (tx, rx) = bounded(1);
        let _ = self.tx.send(Message::Admin(admin, tx));
        rx.recv().unwrap_or_else(|_| Err(closed()))
    }

    pub fn fire_admin(&self, admin: Admin) {
        let _ = self.tx.send(Message::FireAdmin(admin));
    }

    /// Orden de un asistente. Si hace falta, espera a la persona hasta `patience`.
    pub fn assistant(&self, token: String, command: Command, patience: Duration) -> Result<Reply, CommandError> {
        let (tx, rx) = bounded(1);
        let _ = self.tx.send(Message::Assistant { token, command, reply: tx });
        match rx.recv() {
            Ok(Execution::Done(result)) => result,
            Ok(Execution::AwaitingUser(ticket)) => ticket.wait(patience),
            Err(_) => Err(closed()),
        }
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.shared.snapshot.read().clone()
    }

    pub fn levels(&self) -> HashMap<InputId, f32> {
        self.shared.levels.lock().clone()
    }

    /// Imagen en vivo de un lienzo. Sin lienzo vertical, el suyo está vacío.
    pub fn preview(&self, program: Program) -> PreviewFeed {
        self.shared.previews[program as usize].clone()
    }

    pub fn take_notices(&self) -> Vec<Notice> {
        std::mem::take(&mut self.shared.notices.lock())
    }

    /// Se llama cuando hay algo nuevo que pintar.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *self.shared.waker.lock() = Some(Box::new(waker));
    }

    /// Quien pinte los medidores por su cuenta evita que se redibuje la ventana entera.
    /// Se llama desde el hilo del estudio: debe ser inmediata.
    pub fn set_meters(&self, sink: impl Fn(&HashMap<InputId, f32>) -> bool + Send + Sync + 'static) {
        *self.shared.meters.lock() = Some(Box::new(sink));
    }

    pub fn quit(&self) {
        let _ = self.tx.send(Message::Quit);
    }
}
