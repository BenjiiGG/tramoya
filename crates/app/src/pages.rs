//! Páginas web: añadirlas, cambiarlas y darles permiso.

use eframe::egui::{self, DragValue, Key, TextEdit, Ui};
use tramoya_core::{Admin, Command, SourceChange, TransformChange};
use tramoya_model::exchange::SourceType;
use tramoya_model::{
    Canvas, PageSize, Placement, Source, SourceId, SourceKind, Transform, limits, page_address, page_label,
    validate_page_url,
};

use crate::app::Workspace;
use crate::scenes::spec;
use crate::theme;
use crate::widgets::row;

/// Ventana para escribir la dirección. No se enseña fuera de aquí: puede llevar
/// una clave, y esta ventana puede estar saliendo en el directo.
#[derive(Default)]
pub struct Panel {
    open: bool,
    /// La página que se cambia; ninguna, si se añade otra.
    source: Option<SourceId>,
    url: String,
    size: Option<PageSize>,
    error: Option<String>,
}

impl Panel {
    pub fn add(&mut self) {
        *self = Self { open: true, ..Self::default() };
    }

    fn edit(&mut self, source: &Source) {
        let url = source.kind.page().unwrap_or_default().to_owned();
        *self = Self { open: true, source: Some(source.id.clone()), url, ..Self::default() };
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

fn whole(canvas: Canvas) -> PageSize {
    PageSize { width: canvas.width, height: canvas.height }
}

/// A su tamaño y en el centro; más pequeña solo si no cabe.
fn centered(size: PageSize, canvas: Canvas) -> Transform {
    let (w, h) = (size.width as f32, size.height as f32);
    let (cw, ch) = (canvas.width as f32, canvas.height as f32);
    let scale = (cw / w).min(ch / h).min(1.0);
    let (width, height) = (w * scale, h * scale);
    let place = Transform::placed(Placement::Full, canvas);
    Transform { x: (cw - width) / 2.0, y: (ch - height) / 2.0, width, height, ..place }
}

fn size_fields(ui: &mut Ui, size: &mut PageSize) -> bool {
    let mut changed = false;
    for (value, name) in [(&mut size.width, "Ancho de la página"), (&mut size.height, "Alto de la página")] {
        let drag = DragValue::new(value).range(limits::PAGE_SIDE).suffix(" px");
        changed |= ui.add(drag).accessible_name(name).changed();
    }
    changed
}

pub fn show(app: &mut Workspace, ctx: &egui::Context) {
    if !app.pages.open {
        return;
    }
    let canvas = app.scene().canvas;
    let editing = app.pages.source.is_some();
    let mut open = true;
    let mut accepted = false;
    let window = egui::Window::new(if editing { "Cambiar la página web" } else { "Añadir una página web" })
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center());
    window.show(ctx, |ui| {
        ui.set_width(520.0);
        let panel = &mut app.pages;
        let edit = TextEdit::singleline(&mut panel.url).desired_width(f32::INFINITY).char_limit(limits::URL_CHARS);
        let field = ui.add(edit.hint_text("https://…")).accessible_name("Dirección de la página");
        if field.changed() {
            panel.error = None;
        }
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if let Some(error) = &panel.error {
            ui.colored_label(theme::LIVE, error);
        }
        if !editing {
            row(ui, "Tamaño", |ui| {
                let mut size = panel.size.unwrap_or(whole(canvas));
                if size_fields(ui, &mut size) {
                    panel.size = Some(size);
                }
                if ui.button("Todo el lienzo").clicked() {
                    panel.size = None;
                }
            });
        }
        ui.label(theme::small(
            "La página se ejecuta en este equipo: añade solo las que conozcas. Su sonido sale por los altavoces y se \
             graba con «Audio del sistema».",
        ));
        ui.add_space(4.0);
        let label = if editing { "Cambiar" } else { "Añadir" };
        let ready = !panel.url.trim().is_empty();
        let clicked = ui.add_enabled(ready, theme::primary(label)).clicked();
        if ready && (clicked || entered) {
            match validate_page_url(panel.url.trim()) {
                Ok(()) => accepted = true,
                Err(e) => panel.error = Some(e.to_string()),
            }
        }
    });
    if !accepted {
        app.pages.open = open;
        return;
    }
    let panel = std::mem::take(&mut app.pages);
    let url = Some(panel.url.trim().to_owned());
    if let Some(source) = panel.source {
        app.change_source(source, SourceChange { url, ..Default::default() });
    } else {
        let size = panel.size.unwrap_or(whole(canvas));
        app.add_source(spec(SourceType::Web, |s| {
            s.url = url;
            s.page_size = Some(size);
            s.transform = Some(centered(size, canvas));
        }));
    }
}

/// Lo propio de una página en la columna de propiedades.
pub fn properties(app: &mut Workspace, ui: &mut Ui, source: &Source) {
    let SourceKind::Web { url, page_size } = &source.kind else { return };
    let allowed = app.state.settings.allows_page(url);
    if !allowed {
        ui.label(theme::small("Vino de un archivo o de otro equipo. Esta es su dirección:"));
        ui.add(egui::Label::new(page_address(url)).wrap());
        if ui.add(theme::primary("Permitir esta página")).clicked() {
            app.studio.fire_admin(Admin::AllowPage(source.id.clone()));
        }
        return;
    }
    row(ui, "Página", |ui| {
        ui.add(egui::Label::new(page_label(url)).truncate());
    });
    row(ui, "", |ui| {
        if ui.button("Cambiar…").clicked() {
            app.pages.edit(source);
        }
        if ui.button("Volver a cargar").clicked() {
            app.studio.fire(Command::ReloadPage { source: source.id.clone() });
        }
    });
    let resize = |app: &Workspace, size: PageSize| {
        let change = SourceChange { page_size: Some(size), ..Default::default() };
        app.studio.fire(Command::UpdateSource { source: source.id.clone(), change });
    };
    row(ui, "Resolución", |ui| {
        let mut size = *page_size;
        if size_fields(ui, &mut size) {
            resize(app, size);
        }
    });
    let natural = PageSize::filling(&source.transform);
    if natural != *page_size {
        row(ui, "", |ui| {
            if ui.button("Como su hueco").on_hover_text("La página se dibuja sin ampliar ni reducir.").clicked() {
                // El recorte se cuenta en píxeles de la página: ya no sería el mismo.
                let crop = Some(Default::default());
                let change = TransformChange { crop, ..Default::default() };
                app.studio.fire(Command::UpdateSourceTransform { source: source.id.clone(), change });
                resize(app, natural);
            }
        });
    }
}
