//! Cuenta para sincronizar: la fila de la barra lateral y su diálogo.

use crate::sync::{REPO, Sync};
use crate::theme;
use eframe::egui::{
    self, Align2, Button, CornerRadius, Frame, Key, Margin, Modal, OpenUrl, RichText, Sense, Stroke, TextEdit, pos2, vec2,
};

#[derive(Default)]
pub struct AccountUi {
    pub open: bool,
    token: String,
}

/// Fila de la barra lateral con el estado de la cuenta.
pub fn sidebar_item(ui: &mut egui::Ui, sync: &Sync, compact: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(8), theme::HOVER);
    }
    let connected = sync.user().is_some();
    let failed = connected && sync.error.is_some();
    // Persona: cabeza y hombros. Roja si algo falla.
    let c = pos2(r.left() + 22.0, r.center().y);
    let s = Stroke::new(1.6, if failed { theme::RED } else { theme::TEXT });
    p.circle_stroke(c + vec2(0.0, -3.5), 3.2, s);
    let shoulders: Vec<_> = (0..=12)
        .map(|i| {
            let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
            c + vec2(a.cos() * 6.5, 7.5 + a.sin() * 5.5)
        })
        .collect();
    p.add(egui::Shape::line(shoulders, s));

    let label = match sync.user() {
        None => "Conectar cuenta",
        Some(_) if failed => "Sin sincronizar",
        Some(user) => user,
    };
    let tip = match (sync.user(), &sync.error) {
        (None, _) => "Usa Lugh con los mismos datos en varios dispositivos".to_string(),
        (_, Some(e)) => e.clone(),
        (Some(user), None) => format!("{user} · {}", status(sync)),
    };
    if !compact {
        let color = if failed { theme::RED } else { theme::TEXT };
        let shown = theme::truncate(p, label, theme::font(14.0), r.width() - 50.0);
        p.text(pos2(r.left() + 40.0, r.center().y), Align2::LEFT_CENTER, shown, theme::font(14.0), color);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

fn status(sync: &Sync) -> String {
    match sync.last_ok {
        _ if sync.busy() => "Sincronizando…".into(),
        Some(t) => format!("Sincronizado a las {}", t.format("%H:%M")),
        None => "Aún sin sincronizar".into(),
    }
}

pub fn show(ctx: &egui::Context, st: &mut AccountUi, sync: &mut Sync) {
    if !st.open {
        return;
    }
    let frame = Frame::new()
        .fill(theme::PAPER)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(24));
    let modal = Modal::new(egui::Id::unique("cuenta")).frame(frame).show(ctx, |ui| {
        ui.set_width(460.0_f32.min(ctx.content_rect().width() - 80.0));
        match sync.user().map(str::to_string) {
            Some(user) => connected(ui, &user, st, sync),
            None => disconnected(ui, st, sync),
        }
    });
    if modal.should_close() {
        st.open = false;
    }
    if !st.open {
        st.token.clear();
    }
}

fn muted(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(13.5).color(theme::MUTED));
}

fn error(ui: &mut egui::Ui, sync: &Sync) {
    if let Some(e) = &sync.error {
        ui.label(RichText::new(e).size(13.5).color(theme::RED));
    }
}

fn connected(ui: &mut egui::Ui, user: &str, st: &mut AccountUi, sync: &mut Sync) {
    ui.label(RichText::new(user).font(theme::font_bold(22.0)));
    muted(ui, &status(sync));
    error(ui, sync);
    ui.add_space(6.0);
    ui.label("Tareas, mapas, sesiones de estudio y tiempos guardados se comparten entre tus dispositivos.");
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(!sync.busy(), theme::primary_button("Sincronizar ahora")).clicked() {
            sync.sync_now();
        }
        let tip = "Tus datos se quedan en este equipo y en tu cuenta";
        if ui.button("Desconectar").on_hover_text(tip).clicked() {
            sync.disconnect();
        }
        if ui.button("Cerrar").clicked() {
            st.open = false;
        }
    });
}

fn step(ui: &mut egui::Ui, title: &str, detail: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).font(theme::font_bold(15.0)));
    muted(ui, detail);
}

fn disconnected(ui: &mut egui::Ui, st: &mut AccountUi, sync: &mut Sync) {
    ui.label(RichText::new("Conectar cuenta").font(theme::font_bold(22.0)));
    ui.label("Lugh guarda tus datos en un repositorio privado de tu cuenta de GitHub y los comparte entre tus dispositivos.");

    step(ui, "1. Crea el repositorio", &format!("Se llama {REPO} y tiene que ser privado. Solo la primera vez."));
    if ui.button("Crear en GitHub").clicked() {
        let url = format!("https://github.com/new?name={REPO}&visibility=private&description=Datos+de+Lugh");
        ui.ctx().open_url(OpenUrl::new_tab(url));
    }
    step(
        ui,
        "2. Crea un token",
        &format!("En \"Repository access\" elige \"Only select repositories\" y {REPO}. En \"Permissions\", Contents: Read and write."),
    );
    if ui.button("Crear token").clicked() {
        let url = "https://github.com/settings/personal-access-tokens/new?name=Lugh&description=Sincronizar+Lugh&contents=write";
        ui.ctx().open_url(OpenUrl::new_tab(url));
    }
    step(ui, "3. Pega el token", "Se guarda solo en este equipo. Trátalo como una contraseña.");
    let te = ui.add(TextEdit::singleline(&mut st.token).password(true).hint_text("github_pat_…").desired_width(f32::INFINITY));
    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    error(ui, sync);
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let ready = !st.token.trim().is_empty() && !sync.busy();
        let label = if sync.busy() { "Conectando…" } else { "Conectar" };
        let clicked = ui.add_enabled(ready, theme::primary_button(label)).clicked();
        if ready && (clicked || enter) {
            sync.connect(ui.ctx(), &st.token);
        }
        if ui.add(Button::new("Cancelar")).clicked() {
            st.open = false;
        }
    });
}
