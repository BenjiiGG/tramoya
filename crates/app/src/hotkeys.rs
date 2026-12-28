//! Atajos globales: funcionan aunque Tramoya no esté en primer plano, que es lo
//! normal cuando se graba otra aplicación.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tramoya_core::{Command, StudioHandle};
use tramoya_model::AudioKind;

pub const RECORD: &str = "Ctrl+Alt+R";
pub const MUTE: &str = "Ctrl+Alt+M";

pub struct Hotkeys {
    manager: Option<GlobalHotKeyManager>,
    registered: bool,
    pub problem: Option<String>,
}

const fn mods() -> Modifiers {
    Modifiers::CONTROL.union(Modifiers::ALT)
}

fn keys() -> [HotKey; 2] {
    [HotKey::new(Some(mods()), Code::KeyR), HotKey::new(Some(mods()), Code::KeyM)]
}

impl Hotkeys {
    /// Debe llamarse en el hilo de la ventana.
    pub fn new() -> Self {
        // Wayland no deja que una aplicación escuche teclas ajenas.
        if cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let problem = Some("Wayland no permite atajos globales; los de la ventana sí funcionan.".into());
            return Self { manager: None, registered: false, problem };
        }
        match GlobalHotKeyManager::new() {
            Ok(manager) => Self { manager: Some(manager), registered: false, problem: None },
            Err(e) => Self { manager: None, registered: false, problem: Some(e.to_string()) },
        }
    }

    pub fn disabled() -> Self {
        Self { manager: None, registered: false, problem: None }
    }

    pub fn connect(&self, studio: StudioHandle) {
        let [record, mute] = keys().map(|k| k.id());
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() != HotKeyState::Pressed {
                return;
            }
            if event.id() == record {
                toggle_recording(&studio);
            } else if event.id() == mute {
                toggle_microphones(&studio);
            }
        }));
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        let Some(manager) = &self.manager else { return };
        if enabled == self.registered {
            return;
        }
        self.registered = enabled;
        if !enabled {
            let _ = manager.unregister_all(&keys());
            self.problem = None;
            return;
        }
        let taken: Vec<&str> = keys()
            .into_iter()
            .zip([RECORD, MUTE])
            .filter_map(|(key, name)| manager.register(key).is_err().then_some(name))
            .collect();
        self.problem = (!taken.is_empty()).then(|| format!("Otra aplicación ya usa {}.", taken.join(" y ")));
    }
}

pub fn toggle_recording(studio: &StudioHandle) {
    let idle = studio.snapshot().recording.is_idle();
    studio.fire(if idle { Command::StartRecording { name: None, seconds: None } } else { Command::StopRecording });
}

/// Silencia todos los micrófonos si alguno suena; si no, los abre.
pub fn toggle_microphones(studio: &StudioHandle) {
    let snapshot = studio.snapshot();
    let microphones = || snapshot.project.audio.iter().filter(|a| a.kind == AudioKind::Microphone);
    let muted = microphones().any(|a| !a.muted);
    for input in microphones() {
        studio.fire(Command::SetAudioMute { input: input.id.clone(), muted });
    }
}
