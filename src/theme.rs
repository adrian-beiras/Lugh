//! Paleta (blancos con un toque cálido y acentos rojos), fuentes y estilo global de egui.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Visuals,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0xFD, 0xFD, 0xFC);
pub const SIDEBAR: Color32 = Color32::from_rgb(0xF7, 0xF6, 0xF4);
pub const PAPER: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// Fondo de pastillas y etiquetas: un gris cálido muy claro.
pub const SUBTLE: Color32 = Color32::from_rgb(0xF2, 0xF0, 0xED);
pub const BORDER: Color32 = Color32::from_rgb(0xEA, 0xE7, 0xE2);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xD6, 0xD1, 0xC9);
pub const TEXT: Color32 = Color32::from_rgb(0x26, 0x23, 0x21);
pub const MUTED: Color32 = Color32::from_rgb(0x88, 0x82, 0x7B);
pub const RED: Color32 = Color32::from_rgb(0xB8, 0x32, 0x2A);
pub const RED_DARK: Color32 = Color32::from_rgb(0x96, 0x26, 0x20);
pub const RED_SOFT: Color32 = Color32::from_rgb(0xFB, 0xE9, 0xE6);
pub const HOVER: Color32 = Color32::from_rgb(0xF0, 0xEE, 0xEA);

/// Colores para nodos y asignaturas: cálidos y apagados para no romper la paleta.
pub const NODE_COLORS: [Color32; 7] = [
    RED,
    Color32::from_rgb(0xC6, 0x86, 0x2C), // ocre
    Color32::from_rgb(0x76, 0x86, 0x3A), // oliva
    Color32::from_rgb(0x3A, 0x7A, 0x7E), // verde azulado
    Color32::from_rgb(0x4A, 0x6C, 0xA0), // azul
    Color32::from_rgb(0x8C, 0x4E, 0x7A), // ciruela
    Color32::from_rgb(0x7A, 0x69, 0x57), // marrón
];

/// Color estable para una asignatura (mismo nombre → mismo color).
pub fn subject_color(subject: &str) -> Color32 {
    let h = subject
        .to_lowercase()
        .bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    NODE_COLORS[h as usize % NODE_COLORS.len()]
}

/// Colores de las asignaturas sin repetir mientras haya colores libres. Cada una
/// intenta quedarse con su color "de hash"; si ya está cogido, toma el siguiente libre.
/// Se reparte en orden de aparición, así que las asignaturas antiguas no cambian de color.
pub struct SubjectColors(Vec<(String, Color32)>);

impl SubjectColors {
    pub fn new(subjects_by_age: &[String]) -> Self {
        let n = NODE_COLORS.len();
        let mut used = vec![false; n];
        let mut out = Vec::new();
        for s in subjects_by_age {
            let pref = NODE_COLORS.iter().position(|c| *c == subject_color(s)).unwrap_or(0);
            let idx = (0..n).map(|k| (pref + k) % n).find(|i| !used[*i]).unwrap_or(pref);
            used[idx] = true;
            if used.iter().all(|u| *u) {
                used = vec![false; n]; // más asignaturas que colores: se vuelve a empezar
            }
            out.push((s.to_lowercase(), NODE_COLORS[idx]));
        }
        SubjectColors(out)
    }

    pub fn get(&self, subject: &str) -> Color32 {
        let key = subject.trim().to_lowercase();
        self.0.iter().find(|(s, _)| *s == key).map(|(_, c)| *c).unwrap_or_else(|| subject_color(subject))
    }
}

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, bold())
}

/// Fuentes normal y negrita. En Windows, Segoe UI (la del sistema).
#[cfg(windows)]
fn ui_fonts() -> [Option<FontData>; 2] {
    let dir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let fonts = std::path::Path::new(&dir).join("Fonts");
    ["segoeui.ttf", "segoeuib.ttf"].map(|name| std::fs::read(fonts.join(name)).ok().map(FontData::from_owned))
}

/// Fuera de Windows, Open Sans (muy parecida a Segoe UI). Va dentro del ejecutable
/// para que la app se vea igual tenga el sistema las fuentes que tenga.
#[cfg(not(windows))]
fn ui_fonts() -> [Option<FontData>; 2] {
    [
        Some(FontData::from_static(include_bytes!("../assets/OpenSans-Regular.ttf"))),
        Some(FontData::from_static(include_bytes!("../assets/OpenSans-Bold.ttf"))),
    ]
}

/// Pone las fuentes de `ui_fonts` por delante de las de egui, que quedan de
/// reserva para los símbolos que les falten (o si no se pudieron cargar).
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut bold_chain = fonts.families[&FontFamily::Proportional].clone();
    let [regular, bold_font] = ui_fonts();
    if let Some(regular) = regular {
        fonts.font_data.insert("ui".into(), Arc::new(regular));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "ui".into());
        bold_chain.insert(0, "ui".into());
    }
    if let Some(b) = bold_font {
        fonts.font_data.insert("ui-bold".into(), Arc::new(b));
        bold_chain.insert(0, "ui-bold".into());
    }
    fonts.families.insert(bold(), bold_chain);
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context) {
    setup_fonts(ctx);

    let mut v = Visuals::light();
    v.panel_fill = BG;
    v.window_fill = PAPER;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = PAPER; // fondo de los campos de texto
    v.faint_bg_color = BG;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = RED;
    v.selection.bg_fill = RED_SOFT;
    v.selection.stroke = Stroke::new(1.0, RED);
    v.text_cursor.stroke = Stroke::new(2.0, RED);
    v.popup_shadow.color = Color32::from_black_alpha(25);
    v.window_shadow.color = Color32::from_black_alpha(30);

    let r = CornerRadius::same(7);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = r;
    w.inactive.bg_fill = PAPER;
    w.inactive.weak_bg_fill = PAPER;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = r;
    w.hovered.bg_fill = HOVER;
    w.hovered.weak_bg_fill = HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    w.hovered.fg_stroke = Stroke::new(1.5, TEXT);
    w.hovered.corner_radius = r;
    w.active.bg_fill = RED_SOFT;
    w.active.weak_bg_fill = RED_SOFT;
    w.active.bg_stroke = Stroke::new(1.0, RED);
    w.active.fg_stroke = Stroke::new(1.5, RED_DARK);
    w.active.corner_radius = r;
    w.open = w.active;

    ctx.set_visuals_of(egui::Theme::Light, v);
    ctx.set_theme(egui::ThemePreference::Light);

    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, font_bold(26.0)),
            (TextStyle::Body, font(15.0)),
            (TextStyle::Button, font(14.5)),
            (TextStyle::Small, font(12.5)),
            (TextStyle::Monospace, FontId::monospace(14.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.menu_margin = Margin::same(8);
        s.interaction.selectable_labels = false;
    });
}

/// Recorta `text` con "…" para que quepa en `max_w`. Va quitando caracteres del
/// texto original (no del ya recortado), así que siempre termina.
pub fn truncate(p: &egui::Painter, text: &str, font: FontId, max_w: f32) -> String {
    let fits = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), TEXT).size().x <= max_w;
    if fits(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    for n in (1..chars.len()).rev() {
        let s = format!("{}…", chars[..n].iter().collect::<String>().trim_end());
        if fits(&s) {
            return s;
        }
    }
    "…".to_string()
}

/// Botón principal (rojo con texto blanco).
pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).color(Color32::WHITE).font(font_bold(14.5)))
        .fill(RED)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(7))
}

/// Pastilla seleccionable (filtros).
pub fn chip(ui: &mut egui::Ui, selected: bool, text: &str, dot: Option<Color32>) -> egui::Response {
    let galley_font = font(13.5);
    let text_color = if selected { RED_DARK } else { TEXT };
    let galley = ui.painter().layout_no_wrap(text.to_string(), galley_font, text_color);
    let dot_w = if dot.is_some() { 14.0 } else { 0.0 };
    let size = egui::vec2(galley.size().x + 24.0 + dot_w, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let (fill, stroke) = if selected {
        (RED_SOFT, Stroke::new(1.0, RED))
    } else if resp.hovered() {
        (HOVER, Stroke::new(1.0, BORDER_STRONG))
    } else {
        (PAPER, Stroke::new(1.0, BORDER))
    };
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(14), fill, stroke, egui::StrokeKind::Inside);
    let mut x = rect.left() + 12.0;
    if let Some(c) = dot {
        p.circle_filled(egui::pos2(x + 4.0, rect.center().y), 4.0, c);
        x += dot_w;
    }
    p.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, text_color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
