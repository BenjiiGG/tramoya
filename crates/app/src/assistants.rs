//! Conectar asistentes, repartir permisos, responder a lo que piden y ver lo que
//! han hecho.

use std::path::Path;
use std::time::Instant;

use eframe::egui::{self, RichText, TextEdit, Ui};
use tramoya_core::{Admin, AdminReply, Client, Decision, Outcome, Permissions, Question};

use crate::app::Workspace;
use crate::theme;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Connected,
    Connect,
    Log,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum App {
    #[default]
    ClaudeDesktop,
    ClaudeCode,
    Codex,
    Other,
}

impl App {
    const ALL: [Self; 4] = [Self::ClaudeDesktop, Self::ClaudeCode, Self::Codex, Self::Other];

    fn name(self) -> &'static str {
        match self {
            Self::ClaudeDesktop => "Claude Desktop",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex (cuenta de ChatGPT)",
            Self::Other => "Otro cliente MCP",
        }
    }

    fn steps(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeDesktop => &[
                "En Claude Desktop abre Settings › Developer y pulsa «Edit Config».",
                "Pega este bloque en claude_desktop_config.json. Si ya hay un «mcpServers», añade dentro solo la parte «tramoya».",
                "Cierra Claude Desktop del todo (también desde el icono de la bandeja) y ábrelo de nuevo.",
            ],
            Self::ClaudeCode => &["Ejecuta esta orden en una terminal.", "Comprueba la conexión con: claude mcp list"],
            Self::Codex => &[
                "Abre el archivo config.toml de la carpeta .codex, dentro de tu carpeta de usuario.",
                "Añade este bloque al final y reinicia Codex.",
            ],
            Self::Other => {
                &["Configura un servidor MCP local de tipo «stdio» con esta orden y esta variable de entorno."]
            }
        }
    }

    fn snippet(self, exe: &Path, token: &str) -> String {
        let exe = exe.display().to_string();
        match self {
            Self::ClaudeDesktop | Self::Other => {
                let server = serde_json::json!({ "command": exe, "args": [], "env": { "TRAMOYA_TOKEN": token } });
                let json = serde_json::json!({ "mcpServers": { "tramoya": server } });
                serde_json::to_string_pretty(&json).expect("siempre serializable")
            }
            Self::ClaudeCode => format!(
                "claude mcp add --env TRAMOYA_TOKEN={token} --transport stdio --scope user tramoya -- \"{exe}\""
            ),
            // Comillas simples: en TOML no interpretan las barras de Windows.
            Self::Codex => format!(
                "[mcp_servers.tramoya]\ncommand = '{exe}'\ntool_timeout_sec = 120\n\n[mcp_servers.tramoya.env]\nTRAMOYA_TOKEN = \"{token}\"\n"
            ),
        }
    }
}

pub struct Panel {
    pub open: bool,
    tab: Tab,
    app: App,
    name: String,
    permissions: Permissions,
    /// Configuración con el código recién creado. Solo se enseña esta vez.
    snippet: Option<String>,
    copied: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            tab: Tab::default(),
            app: App::default(),
            name: App::default().name().into(),
            permissions: Permissions::default(),
            snippet: None,
            copied: false,
        }
    }
}

pub fn show(app: &mut Workspace, ctx: &egui::Context) {
    let mut open = app.assistants.open;
    let window = egui::Window::new("Asistentes")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center());
    window.show(ctx, |ui| {
        ui.set_width(600.0);
        ui.set_min_height(380.0);
        ui.horizontal(|ui| {
            for (tab, label) in
                [(Tab::Connected, "Conectados"), (Tab::Connect, "Conectar un asistente"), (Tab::Log, "Registro")]
            {
                ui.selectable_value(&mut app.assistants.tab, tab, label);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().max_height(500.0).show(ui, |ui| match app.assistants.tab {
            Tab::Connected => connected(app, ui),
            Tab::Connect => connect(app, ui),
            Tab::Log => log(app, ui),
        });
    });
    if !open {
        app.assistants.snippet = None;
    }
    app.assistants.open = open;
}

fn permission_boxes(ui: &mut Ui, p: &mut Permissions) -> bool {
    let mut changed = false;
    let mut check = |ui: &mut Ui, value: &mut bool, label: &str, hint: &str| {
        changed |= ui.checkbox(value, label).on_hover_text(hint).changed();
    };
    ui.horizontal_wrapped(|ui| {
        check(ui, &mut p.read, "Consultar", "Ver escenas, estado y nombres de dispositivos y ventanas abiertas.");
        check(ui, &mut p.edit, "Editar", "Cambiar escenas, fuentes y audio. Eliminar algo siempre te preguntará.");
        check(ui, &mut p.record, "Grabar", "Empezar y detener grabaciones.");
        check(ui, &mut p.stream, "Emitir", "Pedir una emisión. Siempre tendrás que confirmarla aquí.");
        check(
            ui,
            &mut p.share_preview,
            "Recibir vista previa sin preguntar",
            "La imagen de la escena sale de este equipo hacia el servicio del asistente.",
        );
    });
    changed
}

fn connected(app: &mut Workspace, ui: &mut Ui) {
    let state = app.state.clone();
    let mut enabled = state.settings.assistants_enabled;
    if ui.checkbox(&mut enabled, "Permitir que los asistentes controlen Tramoya").changed() {
        app.studio.fire_admin(Admin::SetAssistantsEnabled(enabled));
    }
    ui.label(theme::small(
        "La conexión es local, dentro de este equipo y de tu usuario. Tramoya no abre puertos ni necesita claves de API.",
    ));
    if let Some(e) = &state.bridge_error {
        ui.colored_label(theme::LIVE, e);
    }
    ui.add_space(6.0);
    if state.settings.clients.is_empty() {
        ui.label("Todavía no hay ninguno conectado.");
        if ui.add(theme::primary("Conectar un asistente")).clicked() {
            app.assistants.tab = Tab::Connect;
        }
    }
    for client in &state.settings.clients {
        ui.group(|ui| client_row(app, ui, client));
    }
}

fn client_row(app: &Workspace, ui: &mut Ui, client: &Client) {
    ui.set_width(ui.available_width());
    ui.horizontal(|ui| {
        ui.label(RichText::new(&client.name).strong());
        let used = client.last_used.map_or("sin usar todavía".into(), |t| format!("último uso: {}", local(t)));
        ui.label(theme::small(used));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Revocar acceso").clicked() {
                app.studio.fire_admin(Admin::RevokeClient(client.id.clone()));
            }
        });
    });
    let mut permissions = client.permissions;
    if permission_boxes(ui, &mut permissions) {
        app.studio.fire_admin(Admin::SetClientPermissions { id: client.id.clone(), permissions });
    }
}

fn mcp_executable() -> std::path::PathBuf {
    let name = if cfg!(windows) { "tramoya-mcp.exe" } else { "tramoya-mcp" };
    std::env::current_exe().map(|p| p.with_file_name(name)).unwrap_or_else(|_| name.into())
}

fn connect(app: &mut Workspace, ui: &mut Ui) {
    let panel = &mut app.assistants;
    if let Some(snippet) = &panel.snippet {
        for (i, step) in panel.app.steps().iter().enumerate() {
            ui.label(format!("{}. {step}", i + 1));
        }
        let mut shown = snippet.as_str();
        ui.add(TextEdit::multiline(&mut shown).code_editor().desired_width(f32::INFINITY))
            .accessible_name("Configuración");
        ui.horizontal(|ui| {
            let label = if panel.copied { "Copiado" } else { "Copiar" };
            if ui.add(theme::primary(label)).clicked() {
                ui.ctx().copy_text(snippet.clone());
                panel.copied = true;
            }
            if ui.button("Hecho").clicked() {
                panel.tab = Tab::Connected;
            }
        });
        ui.colored_label(
            theme::WARN,
            "Este código da acceso a Tramoya y no se volverá a mostrar. Si se pierde o se filtra, revócalo y crea otro.",
        );
        if panel.tab == Tab::Connected {
            panel.snippet = None;
        }
        return;
    }
    ui.label("¿Con qué aplicación lo vas a usar?");
    ui.horizontal_wrapped(|ui| {
        for choice in App::ALL {
            if ui.selectable_label(panel.app == choice, choice.name()).clicked() {
                panel.app = choice;
                panel.name = choice.name().into();
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Nombre");
        ui.add(TextEdit::singleline(&mut panel.name).char_limit(80));
    });
    ui.label("Qué podrá hacer:");
    permission_boxes(ui, &mut panel.permissions);
    ui.add_space(6.0);
    if ui.add(theme::primary("Crear acceso")).clicked() {
        let add = Admin::AddClient { name: panel.name.clone(), permissions: panel.permissions };
        match app.studio.admin(add) {
            Ok(AdminReply::Token { token, .. }) => {
                app.assistants.snippet = Some(app.assistants.app.snippet(&mcp_executable(), &token));
                app.assistants.copied = false;
            }
            Ok(AdminReply::Done) => {}
            Err(e) => app.fail(e),
        }
    }
    ui.add_space(10.0);
    ui.separator();
    ui.label(RichText::new("¿Y ChatGPT en el navegador o el móvil?").strong());
    ui.label(theme::small(
        "Solo se conecta a servidores MCP remotos publicados por HTTPS y no puede llegar a este equipo. Tramoya no \
         publica nada en internet, así que esa vía no está disponible. Con tu cuenta de ChatGPT puedes usar Codex, \
         que sí ejecuta servidores locales, si tu plan lo incluye. Sin conector, puedes pedir a cualquier chat un \
         JSON de escenas y pegarlo en Proyecto › Importar o exportar escenas.",
    ));
}

fn log(app: &mut Workspace, ui: &mut Ui) {
    let audit = app.state.audit.clone();
    ui.horizontal(|ui| {
        ui.label(theme::small("Qué ha hecho cada asistente. No guarda claves ni el contenido de tus textos."));
        if !audit.is_empty() && ui.button("Vaciar").clicked() {
            app.studio.fire_admin(Admin::ClearAudit);
        }
    });
    if audit.is_empty() {
        ui.label("Nada por ahora.");
    }
    for entry in audit.iter() {
        let (text, color) = match entry.outcome {
            Outcome::Done => ("hecho", theme::GOOD),
            Outcome::Failed => ("falló", theme::LIVE),
            Outcome::Denied => ("denegado", theme::WARN),
            Outcome::Asked => ("te preguntó", theme::MUTED),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::small(local(entry.time)));
            ui.label(RichText::new(&entry.actor).strong());
            ui.label(&entry.action);
            ui.colored_label(color, text);
            if let Some(detail) = &entry.detail {
                ui.label(theme::small(detail));
            }
        });
    }
}

fn local(time: jiff::Timestamp) -> String {
    time.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%d/%m %H:%M").to_string()
}

/// La pregunta de un asistente. Ningún botón tiene el foco: una tecla suelta no
/// puede aceptar nada.
pub fn show_question(app: &mut Workspace, ctx: &egui::Context) {
    let state = app.state.clone();
    let Some(question) = state.confirmations.first() else { return };
    ctx.request_repaint_after(std::time::Duration::from_secs(1));
    let mut answer = None;
    egui::Modal::new(egui::Id::unique(("pregunta", &question.id))).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.label(theme::small(format!("«{}» pide permiso para:", question.assistant)));
        ui.heading(&question.title);
        ui.label(&question.detail);
        if question.question == Question::Preview {
            ui.label(theme::small("La imagen saldrá de este equipo hacia el servicio del asistente. Comprueba que no se vea nada privado."));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("No permitir").clicked() {
                answer = Some(Decision::Deny);
            }
            let allow = match question.question {
                Question::Stream => theme::danger("Emitir ahora"),
                Question::Destructive => theme::danger("Permitir"),
                Question::Preview | Question::File => egui::Button::new("Permitir esta vez"),
                Question::Page => egui::Button::new("Abrir la página"),
            };
            if ui.add(allow).clicked() {
                answer = Some(Decision::Allow);
            }
            if question.question == Question::Preview && ui.button("Permitir siempre").clicked() {
                answer = Some(Decision::AllowAlways);
            }
        });
        let left = question.expires.saturating_duration_since(Instant::now()).as_secs();
        ui.label(theme::small(format!("Si no respondes, se cancelará en {left} s.")));
    });
    if let Some(decision) = answer {
        app.studio.fire_admin(Admin::Resolve { confirmation: question.id.clone(), decision });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_survive_windows_paths() {
        let exe = Path::new(r"C:\Program Files\Tramoya\bin\64bit\tramoya-mcp.exe");
        let json: serde_json::Value = serde_json::from_str(&App::ClaudeDesktop.snippet(exe, "trm_1")).unwrap();
        let server = &json["mcpServers"]["tramoya"];
        assert_eq!(server["command"], exe.to_str().unwrap());
        assert_eq!(server["env"]["TRAMOYA_TOKEN"], "trm_1");
        assert!(App::Codex.snippet(exe, "trm_1").contains(&format!("command = '{}'", exe.display())));
        assert!(App::ClaudeCode.snippet(exe, "trm_1").ends_with(&format!("-- \"{}\"", exe.display())));
    }
}
