// En release no se abre la consola de Windows detrás de la ventana.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod dates;
#[cfg(target_os = "linux")]
mod linux;
mod logo;
mod mindmap;
mod model;
mod stats;
mod sync;
mod theme;
mod timer;
mod todos;

use eframe::egui::{
    self, Align2, CentralPanel, Color32, CornerRadius, Event, Frame, Key, Margin, Panel, RichText,
    Sense, Stroke, pos2, vec2,
};
use model::Data;
use std::time::{Duration, Instant};

#[derive(PartialEq, Clone, Copy)]
enum View {
    Todos,
    Stats,
    Maps,
    Timer,
}

struct App {
    data: Data,
    view: View,
    todo_ui: todos::TodoUi,
    map_ui: mindmap::MapUi,
    stats_ui: stats::StatsUi,
    timer_ui: timer::TimerUi,
    account_ui: account::AccountUi,
    sync: sync::Sync,
    /// Desde cuándo hay cambios sin guardar.
    dirty_since: Option<Instant>,
    save_error: Option<String>,
    logo: egui::TextureHandle,
    ctx: egui::Context,
    #[cfg(debug_assertions)]
    debug: DebugShot,
}

const SAVE_DELAY: Duration = Duration::from_millis(400);
/// Ancho mínimo de la ventana. En Windows se respeta siempre; en Hyprland y otros
/// gestores de mosaico no, y por debajo la barra lateral se queda en iconos.
const MIN_WIDTH: f32 = 860.0;

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let data = model::load();
        let view = if data.active_map.is_some() && data.todos.is_empty() { View::Maps } else { View::Todos };
        App {
            sync: sync::Sync::load(&data),
            data,
            view,
            todo_ui: Default::default(),
            map_ui: Default::default(),
            stats_ui: Default::default(),
            timer_ui: Default::default(),
            account_ui: Default::default(),
            dirty_since: None,
            save_error: None,
            ctx: cc.egui_ctx.clone(),
            logo: cc.egui_ctx.load_texture(
                "logo",
                egui::ColorImage::from_rgba_unmultiplied([128, 128], &logo::rgba(128)),
                egui::TextureOptions::LINEAR,
            ),
            #[cfg(debug_assertions)]
            debug: DebugShot::from_env(),
        }
    }

    fn save_now(&mut self) {
        match model::save(&self.data) {
            Ok(()) => {
                self.dirty_since = None;
                self.save_error = None;
                self.sync.data_saved();
            }
            Err(e) => {
                // Se reintenta en el siguiente ciclo; los datos siguen en memoria.
                self.save_error = Some(e.to_string());
                self.dirty_since = Some(Instant::now());
            }
        }
    }

    /// Con `compact` (ventana estrecha) solo se ven los iconos, con el nombre al pasar el ratón.
    fn sidebar(&mut self, ui: &mut egui::Ui, compact: bool) -> bool {
        let mut changed = false;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(if compact { 2.0 } else { 10.0 });
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            ui.painter().image(self.logo.id(), r, egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            if compact {
                return;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("lugh").font(theme::font_bold(26.0)).color(theme::RED));
                ui.label(RichText::new("apoyo al estudio").size(12.5).color(theme::MUTED));
            });
        });
        ui.add_space(22.0);

        let (pending, overdue) = todos::counts(&self.data);
        let badge = (pending > 0).then(|| (pending.to_string(), overdue > 0));
        if nav_item(ui, NavIcon::Tasks, "Tareas", badge, self.view == View::Todos).clicked() {
            self.view = View::Todos;
        }
        if nav_item(ui, NavIcon::Maps, "Mapas mentales", None, self.view == View::Maps).clicked() {
            self.view = View::Maps;
            // Sin mapa abierto, se abre el primero en vez de la pantalla vacía.
            if self.data.active_map.is_none_or(|id| self.data.map(id).is_none()) {
                self.data.active_map = self.data.maps.first().map(|m| m.id);
            }
        }

        // Lista de mapas, justo debajo de "Mapas mentales": solo se ve dentro de esa pestaña.
        if self.view == View::Maps {
            ui.add_space(4.0);
            // Deja sitio para las dos pestañas de debajo, la cuenta y el estado del guardado.
            let below_h = 2.0 * 48.0 + 84.0;
            let list_h = (ui.available_height() - below_h).max(60.0);
            egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
                let mut open = None;
                for m in &self.data.maps {
                    let active = self.data.active_map == Some(m.id);
                    if sub_item(ui, m.title(), active).clicked() {
                        open = Some(m.id);
                    }
                }
                if let Some(id) = open {
                    self.data.active_map = Some(id);
                    self.view = View::Maps;
                    changed = true;
                }
                let label = if compact { "+" } else { "+  Nuevo mapa" };
                let add = egui::Button::new(RichText::new(label).color(theme::MUTED).size(13.5)).frame(false);
                ui.horizontal(|ui| {
                    ui.add_space(if compact { 6.0 } else { 34.0 });
                    if ui.add(add).on_hover_text("Nuevo mapa").clicked() {
                        mindmap::new_map(&mut self.data, &mut self.map_ui);
                        self.view = View::Maps;
                        changed = true;
                    }
                });
            });
            ui.add_space(4.0);
        }

        if nav_item(ui, NavIcon::Stats, "Estadísticas", None, self.view == View::Stats).clicked() {
            self.view = View::Stats;
        }
        // Con un reloj en marcha, el contador se ve desde cualquier pestaña.
        if nav_item(ui, NavIcon::Timer, "Temporizador", self.timer_ui.badge(), self.view == View::Timer).clicked() {
            self.view = View::Timer;
        }

        // Estado del guardado, abajo del todo
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(if compact { 14.0 } else { 10.0 });
                let (text, color) = match (&self.save_error, self.dirty_since) {
                    (Some(_), _) => ("⚠ No se pudo guardar", theme::RED),
                    (None, Some(_)) => ("Guardando…", theme::MUTED),
                    (None, None) => ("✓ Guardado", theme::MUTED),
                };
                let tip = match &self.save_error {
                    Some(e) => format!("{e}\n{}", model::data_path().display()),
                    None => format!("Datos en {}", model::data_path().display()),
                };
                let text = if compact { text.split(' ').next().unwrap_or(text).trim_start_matches("Guardando") } else { text };
                ui.label(RichText::new(text).size(12.0).color(color)).on_hover_text(tip);
            });
            if account::sidebar_item(ui, &self.sync, compact).clicked() {
                self.account_ui.open = true;
            }
        });
        changed
    }
}

impl eframe::App for App {
    /// Tab en los mapas crea un hijo; aquí se le quita a egui antes de que lo
    /// use para mover el foco entre widgets.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        #[cfg(debug_assertions)]
        self.debug.inject(raw);
        if self.view != View::Maps {
            return;
        }
        let map_ui = &mut self.map_ui;
        raw.events.retain(|e| match e {
            Event::Key { key: Key::Tab, pressed, modifiers, .. } => {
                if *pressed && modifiers.is_none() {
                    map_ui.tab_pressed = true;
                }
                false
            }
            _ => true,
        });
    }

    /// Se llama antes de cada `ui` y también con la ventana oculta (minimizada o en
    /// otro espacio de trabajo), así que ahí se sigue guardando y contando el tiempo.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.timer_ui.tick();
        // No se mezcla nada mientras se escribe en un mapa o se arrastra algo.
        let hold = (self.view == View::Maps && self.map_ui.is_editing()) || ctx.input(|i| i.pointer.any_down());
        let before = self.data.active_map.and_then(|id| self.data.map(id)).filter(|_| self.sync.busy()).cloned();
        if self.sync.tick(ctx, &mut self.data, hold) {
            self.map_ui.synced(before.as_ref(), self.data.active_map.and_then(|id| self.data.map(id)));
            self.save_now();
        }
        // Guardado con debounce: se escribe cuando pasa un rato sin cambios nuevos.
        if let Some(t) = self.dirty_since {
            if t.elapsed() >= SAVE_DELAY {
                self.save_now();
            }
            ctx.request_repaint_after(SAVE_DELAY);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let mut changed = false;
        let compact = ui.available_width() < MIN_WIDTH - 1.0;

        Panel::left("navegacion")
            .exact_size(if compact { 64.0 } else { 236.0 })
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::SIDEBAR)
                    .inner_margin(Margin::symmetric(10, 14))
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| changed |= self.sidebar(ui, compact));

        let side = if compact { 16 } else { 32 };
        let margin = match self.view {
            View::Todos => Margin { left: side, right: side, top: 24, bottom: 0 },
            // La página entera hace scroll: la barra va pegada al borde.
            View::Stats | View::Timer => Margin { left: side, right: 8, top: 24, bottom: 0 },
            View::Maps => Margin::ZERO,
        };
        CentralPanel::default()
            .frame(Frame::new().fill(theme::BG).inner_margin(margin))
            .show(ui, |ui| match self.view {
                View::Todos => changed |= todos::show(ui, &mut self.data, &mut self.todo_ui),
                View::Stats => changed |= stats::show(ui, &mut self.data, &mut self.stats_ui),
                View::Maps => changed |= mindmap::show(ui, &mut self.data, &mut self.map_ui),
                View::Timer => changed |= timer::show(ui, &mut self.data, &mut self.timer_ui),
            });

        if self.view != View::Maps {
            self.map_ui.tab_pressed = false;
        }
        if let Some(d) = self.timer_ui.repaint_after(self.view == View::Timer) {
            ui.ctx().request_repaint_after(d);
        }
        account::show(ui.ctx(), &mut self.account_ui, &mut self.sync);
        #[cfg(debug_assertions)]
        self.debug.tick(ui.ctx(), &mut self.view);

        // Lo guarda `logic` cuando pase `SAVE_DELAY`.
        if changed {
            self.sync.local_change();
        }
        if changed && self.dirty_since.is_none() {
            self.dirty_since = Some(Instant::now());
            ui.ctx().request_repaint_after(SAVE_DELAY);
        }
    }

    // Con OpenGL activado en eframe, `on_exit` recibe además su contexto (no lo usamos).
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.dirty_since.is_some() || self.save_error.is_some() {
            self.save_now();
        }
        if self.sync.finish_on_exit(&self.ctx, &mut self.data) {
            self.save_now();
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG.to_normalized_gamma_f32()
    }
}

// ---------------------------------------------------------------------------
// Barra lateral

enum NavIcon {
    Tasks,
    Stats,
    Maps,
    Timer,
}

fn nav_item(ui: &mut egui::Ui, icon: NavIcon, label: &str, badge: Option<(String, bool)>, selected: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(r, CornerRadius::same(8), theme::PAPER);
        let bar = egui::Rect::from_min_size(r.left_top() + vec2(0.0, 9.0), vec2(3.0, 22.0));
        p.rect_filled(bar, CornerRadius::same(2), theme::RED);
    } else if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(8), theme::HOVER);
    }
    let color = if selected { theme::RED } else { theme::TEXT };
    let compact = r.width() < 100.0;
    let ic = pos2(r.left() + 22.0, r.center().y);
    let s = Stroke::new(1.6, color);
    match icon {
        NavIcon::Tasks => {
            let b = egui::Rect::from_center_size(ic, vec2(14.0, 14.0));
            p.rect_stroke(b, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            p.line_segment([ic + vec2(-3.5, 0.0), ic + vec2(-0.8, 3.0)], s);
            p.line_segment([ic + vec2(-0.8, 3.0), ic + vec2(4.0, -3.5)], s);
        }
        NavIcon::Stats => {
            // Tres barras sobre una base.
            for (dx, h) in [(-5.0, 7.0), (0.0, 13.0), (5.0, 10.0)] {
                let bar = egui::Rect::from_min_max(pos2(ic.x + dx - 1.7, ic.y + 6.5 - h), pos2(ic.x + dx + 1.7, ic.y + 6.5));
                p.rect_filled(bar, CornerRadius::same(1), color);
            }
        }
        NavIcon::Maps => {
            p.line_segment([ic + vec2(-4.0, 0.0), ic + vec2(5.0, -5.0)], s);
            p.line_segment([ic + vec2(-4.0, 0.0), ic + vec2(5.0, 5.0)], s);
            p.circle_filled(ic + vec2(-4.5, 0.0), 3.5, color);
            p.circle_filled(ic + vec2(5.5, -5.5), 2.5, color);
            p.circle_filled(ic + vec2(5.5, 5.5), 2.5, color);
        }
        NavIcon::Timer => {
            // Cronómetro: esfera, botón de arriba y aguja.
            let c = ic + vec2(0.0, 1.0);
            p.circle_stroke(c, 6.5, s);
            p.line_segment([c + vec2(0.0, -6.5), c + vec2(0.0, -8.5)], s);
            p.line_segment([c + vec2(-2.2, -8.8), c + vec2(2.2, -8.8)], s);
            p.line_segment([c, c + vec2(0.0, -3.8)], s);
            p.line_segment([c, c + vec2(2.8, 1.6)], s);
        }
    }
    if compact {
        // Sin sitio para el nombre ni el contador: un punto avisa y el resto va en el tooltip.
        let tip = match &badge {
            Some((text, _)) => format!("{label} · {text}"),
            None => label.to_string(),
        };
        if let Some((_, urgent)) = badge {
            let c = if urgent { theme::RED } else { theme::BORDER_STRONG };
            p.circle_filled(pos2(r.right() - 7.0, r.top() + 9.0), 4.0, c);
        }
        return resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    }
    let font = if selected { theme::font_bold(15.0) } else { theme::font(15.0) };
    p.text(pos2(r.left() + 40.0, r.center().y), Align2::LEFT_CENTER, label, font, color);
    if let Some((text, urgent)) = badge {
        let galley = p.layout_no_wrap(text, theme::font_bold(12.0), if urgent { Color32::WHITE } else { theme::MUTED });
        let w = galley.size().x + 14.0;
        let br = egui::Rect::from_center_size(pos2(r.right() - 10.0 - w / 2.0, r.center().y), vec2(w, 20.0));
        p.rect_filled(br, CornerRadius::same(10), if urgent { theme::RED } else { theme::SUBTLE });
        p.galley(br.center() - galley.size() / 2.0, galley, theme::MUTED);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn sub_item(ui: &mut egui::Ui, title: &str, active: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(r, CornerRadius::same(7), theme::PAPER);
    } else if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(7), theme::HOVER);
    }
    let color = if active { theme::RED } else { theme::TEXT };
    if r.width() < 100.0 {
        // Barra compacta: las dos primeras letras y el título en el tooltip.
        let short: String = title.chars().take(2).collect();
        p.text(r.center(), Align2::CENTER_CENTER, short, theme::font_bold(13.0), color);
        return resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(title);
    }
    p.circle_filled(pos2(r.left() + 40.0, r.center().y), 2.5, if active { theme::RED } else { theme::BORDER_STRONG });
    // Recorta títulos largos con "…"
    let font = theme::font(14.0);
    let shown = theme::truncate(p, title, font.clone(), r.width() - 60.0);
    p.text(pos2(r.left() + 50.0, r.center().y), Align2::LEFT_CENTER, shown, font, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ---------------------------------------------------------------------------

/// Icono de la ventana: el mismo casco celta del logo.
fn window_icon() -> egui::IconData {
    egui::IconData { rgba: logo::rgba(64), width: 64, height: 64 }
}

/// Solo en debug: `LUGH_SCREENSHOT=ruta.ppm [LUGH_VIEW=maps|stats]` guarda una
/// captura de la ventana y cierra la app (para revisar el aspecto sin clicar).
/// `LUGH_EVENTS` simula entrada antes de la captura, separada por `;`:
/// `click:x,y`, `dclick:x,y`, `drag:x1,y1,x2,y2`, `key:Tab`, `text:Hola`.
#[cfg(debug_assertions)]
#[derive(Default)]
struct DebugShot {
    path: Option<String>,
    frames: u32,
    /// Eventos a inyectar, un grupo por frame.
    queue: std::collections::VecDeque<Vec<Event>>,
    shot_at: u32,
}

#[cfg(debug_assertions)]
impl DebugShot {
    fn from_env() -> Self {
        // `LUGH_LOGO=ruta.ppm` vuelca el logo a 256 px sobre blanco.
        if let Ok(path) = std::env::var("LUGH_LOGO") {
            let px = logo::rgba(256);
            let mut out = b"P6\n256 256\n255\n".to_vec();
            for c in px.chunks(4) {
                let a = c[3] as f32 / 255.0;
                out.extend(c[..3].iter().map(|&v| (v as f32 * a + 255.0 * (1.0 - a)) as u8));
            }
            let _ = std::fs::write(path, out);
        }
        let mut queue = std::collections::VecDeque::new();
        let wait = |q: &mut std::collections::VecDeque<Vec<Event>>, n| (0..n).for_each(|_| q.push_back(vec![]));
        wait(&mut queue, 20);
        let btn = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let key = |key, pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        for action in std::env::var("LUGH_EVENTS").unwrap_or_default().split(';').filter(|a| !a.is_empty()) {
            let (kind, arg) = action.split_once(':').unwrap_or((action, ""));
            let nums: Vec<f32> = arg.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            match kind {
                "click" | "dclick" => {
                    let p = pos2(nums[0], nums[1]);
                    queue.push_back(vec![Event::PointerMoved(p)]);
                    for _ in 0..if kind == "dclick" { 2 } else { 1 } {
                        queue.push_back(vec![btn(p, true)]);
                        queue.push_back(vec![btn(p, false)]);
                    }
                }
                "drag" => {
                    let (a, b) = (pos2(nums[0], nums[1]), pos2(nums[2], nums[3]));
                    queue.push_back(vec![Event::PointerMoved(a)]);
                    queue.push_back(vec![btn(a, true)]);
                    for i in 1..=10 {
                        queue.push_back(vec![Event::PointerMoved(a + (b - a) * (i as f32 / 10.0))]);
                    }
                    queue.push_back(vec![btn(b, false)]);
                }
                "key" => {
                    let k = Key::from_name(arg).expect("tecla desconocida");
                    queue.push_back(vec![key(k, true)]);
                    queue.push_back(vec![key(k, false)]);
                }
                "text" => queue.push_back(vec![Event::Text(arg.to_string())]),
                other => panic!("evento desconocido: {other}"),
            }
            wait(&mut queue, 4);
        }
        let shot_at = queue.len() as u32 + 15;
        DebugShot { path: std::env::var("LUGH_SCREENSHOT").ok(), frames: 0, queue, shot_at }
    }

    fn inject(&mut self, raw: &mut egui::RawInput) {
        if self.path.is_some() {
            if let Some(evs) = self.queue.pop_front() {
                raw.events.extend(evs);
            }
        }
    }

    fn tick(&mut self, ctx: &egui::Context, view: &mut View) {
        let Some(path) = self.path.clone() else { return };
        self.frames += 1;
        if self.frames == 1 {
            match std::env::var("LUGH_VIEW").as_deref() {
                Ok("maps") => *view = View::Maps,
                Ok("stats") => *view = View::Stats,
                Ok("timer") => *view = View::Timer,
                _ => {}
            }
        }
        if self.frames == self.shot_at {
            let c = ctx.clone();
            let cb = egui::ScreenshotCallback::new(move |img| {
                let mut out = format!("P6\n{} {}\n255\n", img.resolution()[0], img.resolution()[1]).into_bytes();
                for px in img.pixels() {
                    out.extend_from_slice(&[px.r(), px.g(), px.b()]);
                }
                let _ = std::fs::write(&path, out);
                c.send_viewport_cmd(egui::ViewportCommand::Close);
                c.request_repaint();
            });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
        }
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    #[cfg(target_os = "linux")]
    if let Some(code) = linux::command_line() {
        std::process::exit(code);
    }
    // `mut` para poder cambiar abajo qué tarjeta gráfica se pide.
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Lugh")
            .with_app_id("lugh")
            .with_inner_size([1200.0, 780.0])
            .with_min_inner_size([MIN_WIDTH, 560.0])
            .with_icon(window_icon()),
        ..Default::default()
    };
    // Solo en debug: `LUGH_SIZE=1200x2000` abre una ventana más grande, para capturar páginas largas.
    #[cfg(debug_assertions)]
    if let Some((w, h)) = std::env::var("LUGH_SIZE").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
    }) {
        options.viewport = options.viewport.with_inner_size([w, h]);
    }
    // Por defecto se pide la gráfica más potente. En un portátil con gráfica
    // integrada y dedicada eso despierta la dedicada, y tarda varios segundos.
    // Lugh es una app sencilla, así que pedimos la de bajo consumo (la integrada).
    // (Solo cuenta si se usa wgpu, que ahora es el plan B: ver abajo.)
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.power_preference = eframe::wgpu::PowerPreference::LowPower;
    }

    // Primero probamos OpenGL ("glow"). Arranca bastante más rápido que wgpu y,
    // en portátiles con dos gráficas, usa la integrada sin despertar la dedicada
    // (wgpu la despierta igualmente para preguntarle qué sabe hacer).
    let app_abierta = std::cell::Cell::new(false);
    options.renderer = eframe::Renderer::Glow;
    // `catch_unwind` porque, si no encuentra un modo OpenGL válido, eframe a veces
    // no devuelve un error sino que "revienta" (panic). Así lo atrapamos igual.
    let resultado = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native(
            "Lugh",
            options.clone(),
            Box::new(|cc| {
                app_abierta.set(true);
                Ok(Box::new(App::new(cc)))
            }),
        )
    }));
    // Si OpenGL falla antes de abrir la app (driver raro, máquina virtual...),
    // lo intentamos con wgpu, que es como funcionaba antes. Si la app ya se
    // había abierto, no se reintenta: se devuelve lo que pasó tal cual.
    let fallo_antes_de_abrir = !app_abierta.get() && !matches!(resultado, Ok(Ok(())));
    if !fallo_antes_de_abrir {
        return resultado.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    }
    // El primer error se muestra: si no hay pantalla, el del segundo intento no lo aclara.
    if let Ok(Err(e)) = &resultado {
        eprintln!("lugh: no se pudo abrir con OpenGL: {e}");
    }
    options.renderer = eframe::Renderer::Wgpu;
    eframe::run_native("Lugh", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
