//! Interfaz de Tramoya. Solo pinta y pide: todo lo que cambia algo pasa por
//! [`tramoya_core::StudioHandle`], igual que las órdenes de un asistente.

mod app;
mod assistants;
mod canvas;
mod files;
mod hotkeys;
mod import;
mod inspector;
mod live;
pub mod logging;
mod mixer;
mod native;
mod pages;
mod scenes;
mod settings;
pub mod theme;
mod widgets;

use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, bounded};
use eframe::egui;
use eframe::egui_wgpu::{WgpuSetup, wgpu};
use tramoya_core::{Paths, Studio, StudioHandle, SystemSecrets};
use tramoya_engine::obs::ObsEngine;
use tramoya_engine::{Engine, UnavailableEngine};

pub use app::Workspace;

const ICON: &[u8] = include_bytes!("../../../packaging/icon/tramoya-256.png");

enum Phase {
    /// El motor tarda un par de segundos; la ventana aparece mientras tanto.
    Starting(Receiver<(StudioHandle, JoinHandle<()>)>),
    Ready(Box<Workspace>, Option<JoinHandle<()>>),
}

struct App {
    phase: Phase,
    hotkeys: Option<hotkeys::Hotkeys>,
    window: Option<native::Parent>,
}

pub fn run(paths: Paths) -> anyhow::Result<()> {
    let icon = Arc::new(eframe::icon_data::from_png_bytes(ICON)?);
    let viewport = egui::ViewportBuilder::default()
        .with_title("Tramoya")
        .with_app_id("tramoya")
        .with_icon(icon)
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([960.0, 620.0]);
    let mut options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    // Por defecto se cargan también Vulkan y OpenGL solo para compararlos. DirectX 12 está en todo Windows 10 y 11.
    // La vista previa la pinta el motor en ventanas hijas; la interfaz va por encima.
    #[cfg(windows)]
    {
        options.wgpu_options.present_above_child_windows = true;
    }
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        if cfg!(windows) {
            let instance = &mut setup.instance_descriptor;
            instance.backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12);
            // El que trae Windows. Si no, buscaría otro por las carpetas de `PATH`.
            instance.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
        }
        // Una ventana de botones no necesita las reservas de memoria pensadas para juegos.
        let base = setup.device_descriptor.clone();
        setup.device_descriptor = Arc::new(move |adapter| wgpu::DeviceDescriptor {
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..base(adapter)
        });
    }
    let result = eframe::run_native(
        "Tramoya",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(App {
                phase: start(paths, &cc.egui_ctx),
                hotkeys: Some(hotkeys::Hotkeys::new()),
                window: native::Parent::of(cc),
            }))
        }),
    );
    result.map_err(|e| anyhow::anyhow!("no se pudo abrir la ventana: {e}"))
}

fn start(paths: Paths, ctx: &egui::Context) -> Phase {
    let (tx, rx) = bounded(1);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let started = tramoya_core::spawn(move || {
            let (engine, error): (Box<dyn Engine>, _) = match ObsEngine::new(&paths.data) {
                Ok(engine) => (Box::new(engine), None),
                Err(e) => {
                    log::error!("el motor no arrancó: {e}");
                    (Box::new(UnavailableEngine::new(e.to_string())), Some(e.to_string()))
                }
            };
            Studio::open(engine, error, Box::new(SystemSecrets), paths)
        });
        let _ = tx.send(started);
        ctx.request_repaint();
    });
    Phase::Starting(rx)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if let Phase::Starting(rx) = &self.phase
            && let Ok((studio, thread)) = rx.try_recv()
        {
            let hotkeys = self.hotkeys.take().unwrap_or_else(hotkeys::Hotkeys::new);
            hotkeys.connect(studio.clone());
            let mut workspace = Workspace::new(studio, hotkeys, ui.ctx());
            workspace.window = self.window;
            self.phase = Phase::Ready(Box::new(workspace), Some(thread));
        }
        match &mut self.phase {
            Phase::Ready(workspace, _) => workspace.ui(ui),
            Phase::Starting(_) => {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Preparando el motor de vídeo…");
                        });
                    });
                });
            }
        }
    }

    fn on_exit(&mut self) {
        if let Phase::Ready(workspace, thread) = &mut self.phase {
            workspace.close_previews();
            workspace.studio.quit();
            // Cerrar bien una grabación en curso puede llevar un momento.
            if let Some(thread) = thread.take() {
                let _ = thread.join();
            }
        }
    }
}
