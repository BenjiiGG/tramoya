//! «¿Está todo listo?»: comprobaciones reales antes de grabar o emitir.

use std::collections::HashMap;
use std::path::Path;

use tramoya_engine::SILENCE_DB;
use tramoya_model::exchange::device_label;
use tramoya_model::{AudioKind, DeviceKind, Program, Source, SourceId, SourceKind};

use crate::command::Purpose;
use crate::studio::Studio;
use crate::view::{Check, CheckLevel, Report};

const LOW_SPACE: u64 = 2 * 1024 * 1024 * 1024;

struct Checks(Vec<Check>);

impl Checks {
    fn add(&mut self, level: CheckLevel, label: impl Into<String>, detail: impl Into<Option<String>>) {
        self.0.push(Check { level, label: label.into(), detail: detail.into() });
    }
    fn ok(&mut self, label: impl Into<String>) {
        self.add(CheckLevel::Ok, label, None);
    }
    fn warn(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        self.add(CheckLevel::Warning, label, Some(detail.into()));
    }
    fn error(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        self.add(CheckLevel::Error, label, Some(detail.into()));
    }
}

impl Studio {
    pub(crate) fn validate_setup(&mut self, purpose: Purpose) -> Report {
        let mut checks = Checks(Vec::new());
        match &self.engine_error {
            Some(e) => checks.error("Motor de vídeo", e.clone()),
            None => checks.ok(format!("Motor de vídeo: {}", self.engine.capabilities().engine)),
        }
        // Solo lo que se va a ver: lo que se graba o lo que recibe cada destino.
        let programs = match purpose {
            Purpose::Recording => vec![Program::Main],
            Purpose::Streaming => {
                let new = self.settings.destinations.iter().filter(|d| self.settings.is_selected(&d.id));
                let wanted: Vec<_> = new.filter(|d| !self.is_live(&d.id)).map(|d| d.canvas).collect();
                let used = |p| wanted.iter().any(|w| self.project.provides(*w) == Some(p));
                let used: Vec<_> = [Program::Main, Program::Vertical].into_iter().filter(|p| used(*p)).collect();
                if wanted.is_empty() { vec![Program::Main] } else { used }
            }
        };
        for program in &programs {
            self.check_scene(*program, &mut checks);
        }
        self.check_audio(&mut checks);
        self.check_encoder(programs.len(), &mut checks);
        match purpose {
            Purpose::Recording => self.check_recording(&mut checks),
            Purpose::Streaming => self.check_streaming(&mut checks),
        }
        let checks = checks.0;
        let count = |level| checks.iter().filter(|c| c.level == level).count();
        let (errors, warnings) = (count(CheckLevel::Error), count(CheckLevel::Warning));
        let doing = if purpose == Purpose::Recording { "grabar" } else { "emitir" };
        let summary = match (errors, warnings) {
            (0, 0) => format!("Todo listo para {doing}."),
            (0, n) => format!("Se puede {doing}, con {n} aviso(s) que conviene revisar."),
            (n, _) => format!("Todavía no se puede {doing}: hay {n} problema(s)."),
        };
        Report { ready: errors == 0, summary, checks }
    }

    fn check_scene(&mut self, program: Program, checks: &mut Checks) {
        let Some(scene) = self.project.on(program).cloned() else { return };
        let visible: Vec<&Source> = scene.sources.iter().filter(|s| s.visible).collect();
        if visible.is_empty() {
            checks.error(format!("Escena «{}»", scene.name), "No muestra ninguna fuente: se vería en negro.");
            return;
        }
        checks.ok(format!("Escena «{}» ({}×{})", scene.name, scene.canvas.width, scene.canvas.height));
        let sizes = self.engine.source_sizes();
        for source in visible {
            self.check_source(source, &sizes, checks);
        }
    }

    fn check_source(&mut self, source: &Source, sizes: &HashMap<SourceId, (u32, u32)>, checks: &mut Checks) {
        let label = format!("Fuente «{}»", source.name);
        if let Some(problem) = self.problems.get(&source.id) {
            return checks.error(label, problem.clone());
        }
        if let SourceKind::Image { path } = &source.kind
            && !Path::new(path).is_file()
        {
            return checks.error(label, "El archivo de imagen ya no existe.");
        }
        if sizes.get(&source.id).is_some_and(|s| *s != (0, 0)) {
            return checks.ok(label);
        }
        // Sin imagen: puede ser que el dispositivo no esté o que tarde en llegar.
        if let (Some(kind), Some(device)) = (source.kind.device_kind(), source.kind.device()) {
            let connected = self.engine.devices(kind).iter().any(|d| d.id == device);
            if !connected {
                let hint = if kind == DeviceKind::Window { "¿Está abierta?" } else { "¿Está conectada?" };
                return checks.error(label, format!("No se encuentra esta {}. {hint}", device_label(kind)));
            }
            return checks
                .warn(label, "Todavía no envía imagen. Comprueba que no esté minimizada o en uso por otro programa.");
        }
        checks.warn(label, "Todavía no tiene imagen.");
    }

    fn check_audio(&mut self, checks: &mut Checks) {
        let inputs = self.project.audio.clone();
        if inputs.iter().all(|a| a.muted) {
            return checks.warn("Audio", "Todo está silenciado: no habrá sonido.");
        }
        for input in inputs.iter().filter(|a| !a.muted) {
            let label = format!("Audio «{}»", input.name);
            let available = self.engine.devices(input.kind.device_kind());
            let missing = match &input.device {
                Some(id) => !available.iter().any(|d| &d.id == id),
                None => available.is_empty(),
            };
            let silent = self.peaks.get(&input.id).copied().unwrap_or(SILENCE_DB) <= SILENCE_DB + 1.0;
            if missing {
                checks.error(label, format!("No se encuentra esta {}.", device_label(input.kind.device_kind())));
            } else if silent && input.kind == AudioKind::Microphone {
                checks.warn(label, "No llega ningún sonido. Habla para comprobarlo o elige otro micrófono.");
            } else {
                checks.ok(label);
            }
        }
    }

    fn check_encoder(&mut self, canvases: usize, checks: &mut Checks) {
        let encoders = &self.engine.capabilities().video_encoders;
        let wanted = self.settings.encoding.encoder.as_ref();
        match encoders.iter().find(|e| wanted.is_none_or(|id| *id == e.id)) {
            Some(e) if canvases > 1 => checks.ok(format!("Codificador: {}, uno por lienzo", e.name)),
            Some(e) => checks.ok(format!("Codificador: {}", e.name)),
            None if encoders.is_empty() => checks.error("Codificador", "No hay ningún codificador de vídeo."),
            None => checks.error("Codificador", "El elegido no está en este equipo. Usa «Automático» en Ajustes."),
        }
    }

    fn check_recording(&mut self, checks: &mut Checks) {
        let dir = self.settings.recording_dir.clone();
        let label = format!("Carpeta {}", dir.display());
        if !self.recording.is_idle() {
            return checks.error("Grabación", "Ya se está grabando.");
        }
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| tempfile_probe(&dir)) {
            return checks.error(label, format!("No se puede escribir en ella: {e}"));
        }
        match fs4::available_space(&dir) {
            Ok(free) if free < LOW_SPACE => {
                checks.warn(label, format!("Quedan solo {} MB libres.", free / (1024 * 1024)));
            }
            Ok(free) => checks.ok(format!("{label} ({} GB libres)", free / (1024 * 1024 * 1024))),
            Err(_) => checks.ok(label),
        }
    }

    fn check_streaming(&mut self, checks: &mut Checks) {
        let destinations = self.destinations();
        if !destinations.iter().any(|d| d.selected) {
            let detail = if destinations.is_empty() {
                "No hay ninguno. Añádelo en Ajustes › Emisión."
            } else {
                "No hay ninguno marcado. Márcalo al pulsar «Emitir…» o en Ajustes › Emisión."
            };
            return checks.error("Destino", detail);
        }
        let live = self.streams.iter().filter(|s| !s.state.is_idle()).count();
        let new: Vec<_> = destinations.iter().filter(|d| d.selected && !self.is_live(&d.id)).collect();
        if new.is_empty() {
            return checks.error("Emisión", "Ya se está emitiendo en todos los destinos marcados.");
        }
        for d in &new {
            let label = format!("Destino «{}» ({})", d.name, d.host);
            if self.project.provides(d.canvas).is_none() {
                checks.error(label, "Recibe el lienzo vertical, que está apagado. Enciéndelo en la lista de escenas.");
            } else if !d.has_key {
                checks.error(label, "Falta la clave de emisión. Escríbela en Ajustes › Emisión.");
            } else if !d.encrypted {
                checks.warn(label, "La conexión no va cifrada (rtmp). Usa rtmps:// si el servicio lo admite.");
            } else {
                checks.ok(label);
            }
        }
        let total = live + new.len();
        if total > 1 {
            checks.ok(format!(
                "{total} destinos a la vez: hacen falta {} de subida",
                self.settings.encoding.upload(total)
            ));
        }
    }
}

/// Escribir de verdad es la única comprobación fiable de permisos en Windows.
fn tempfile_probe(dir: &Path) -> std::io::Result<()> {
    let path = dir.join(format!(".tramoya-{}", crate::access::random_hex::<6>()));
    std::fs::write(&path, b"")?;
    std::fs::remove_file(path)
}
