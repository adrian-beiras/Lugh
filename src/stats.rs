//! Vista de estadísticas de estudio, en una sola página con scroll:
//! 1. Alta de sesiones (asignatura, duración, fecha y tipo).
//! 2. Gráfico circular de un día (por defecto hoy) con sus sesiones.
//! 3. Resumen: hoy, esta semana, media semanal, media mensual y sesiones de la semana.
//! 4. Barras apiladas por asignatura de esta semana, las dos últimas o este mes.
//! 5. Tablas por asignatura de esta semana y este mes, con el tipo de estudio.
//!
//! "Semana" es la de calendario (de lunes a domingo) y "mes", el natural. Las
//! medias son horas por día, contando los días transcurridos hasta hoy.

use crate::dates::{self, date_picker};
use crate::model::{Data, Session, SessionKind};
use crate::theme::{self, SubjectColors};
use crate::todos::{canonical_subject, capitalize, card, icon_button, pill, subject_input};
use chrono::{Datelike, Duration, NaiveDate};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Layout, Pos2, Rect, Response, RichText, Sense, Stroke, pos2,
    vec2,
};
use std::f32::consts::{PI, TAU};

#[derive(PartialEq, Clone, Copy, Default)]
enum Range {
    #[default]
    Week,
    TwoWeeks,
    Month,
}

impl Range {
    const ALL: [Range; 3] = [Range::Week, Range::TwoWeeks, Range::Month];

    /// Primer y último día (incluidos). Pueden quedar días futuros.
    fn bounds(self, today: NaiveDate) -> (NaiveDate, NaiveDate) {
        let monday = dates::week_start(today);
        match self {
            Range::Week => (monday, monday + Duration::days(6)),
            Range::TwoWeeks => (monday - Duration::days(7), monday + Duration::days(6)),
            Range::Month => (dates::first_of_month(today), dates::month_end(today)),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Range::Week => "Esta semana",
            Range::TwoWeeks => "2 semanas",
            Range::Month => "Este mes",
        }
    }
}

pub struct StatsUi {
    subject: String,
    hours: u32,
    minutes: u32,
    kind: SessionKind,
    date: Option<NaiveDate>,
    /// Día del gráfico circular; `None` = hoy.
    day: Option<NaiveDate>,
    range: Range,
}

impl Default for StatsUi {
    fn default() -> Self {
        StatsUi {
            subject: String::new(),
            hours: 1,
            minutes: 0,
            kind: SessionKind::default(),
            date: Some(dates::today()),
            day: None,
            range: Range::default(),
        }
    }
}

/// "45 min", "2 h", "1 h 30 min".
pub fn fmt_min(m: u32) -> String {
    match (m / 60, m % 60) {
        (0, mm) => format!("{mm} min"),
        (h, 0) => format!("{h} h"),
        (h, mm) => format!("{h} h {mm} min"),
    }
}

fn sessions_word(n: usize) -> String {
    if n == 1 { "1 sesión".into() } else { format!("{n} sesiones") }
}

/// Minutos por asignatura (sin distinguir mayúsculas), en orden de aparición.
fn sum_by_subject<'a>(it: impl Iterator<Item = &'a Session>) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = Vec::new();
    for s in it {
        let k = s.subject.trim();
        match out.iter_mut().find(|(n, _)| n.to_lowercase() == k.to_lowercase()) {
            Some(e) => e.1 += s.minutes,
            None => out.push((k.to_string(), s.minutes)),
        }
    }
    out
}

fn in_range(s: &Session, from: NaiveDate, to: NaiveDate) -> bool {
    s.date >= from && s.date <= to
}

/// Encabezado de sección, fuera de las tarjetas.
fn section_title(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).font(theme::font_bold(19.0)));
}

/// Etiqueta pequeña en mayúsculas (como las cabeceras de grupo de las tareas).
fn caps(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).font(theme::font_bold(12.0)).color(theme::MUTED));
}

/// Dibuja la vista. Devuelve `true` si cambió algún dato que haya que guardar.
pub fn show(ui: &mut egui::Ui, data: &mut Data, st: &mut StatsUi) -> bool {
    let today = dates::today();
    let subjects = data.subjects();
    let by_age = data.subjects_by_age();
    let colors = SubjectColors::new(&by_age);
    let mut changed = false;
    let mut delete: Option<u64> = None;

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // Columna centrada; hueco a la derecha para la barra de scroll.
        let avail = ui.available_width() - 16.0;
        let width = avail.min(940.0);
        ui.horizontal_top(|ui| {
            ui.add_space(((avail - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(6.0);
                ui.label(RichText::new("Estadísticas").font(theme::font_bold(30.0)));
                ui.label(RichText::new("Apunta lo que estudias y mira cómo repartes el tiempo.").color(theme::MUTED));
                ui.add_space(14.0);

                changed |= add_form(ui, data, st, &subjects, today);
                ui.add_space(26.0);

                if let Some(id) = day_section(ui, data, st, &colors, today) {
                    delete = Some(id);
                }
                ui.add_space(26.0);

                section_title(ui, "Resumen");
                ui.add_space(4.0);
                summary_tiles(ui, data, today);
                ui.add_space(26.0);

                bar_chart(ui, data, st, &colors, &by_age, today);
                ui.add_space(26.0);

                let monday = dates::week_start(today);
                let sunday = monday + Duration::days(6);
                subject_table(ui, data, &colors, monday, sunday, "Esta semana", &dates::range_label(monday, sunday));
                ui.add_space(26.0);
                let month_title = format!("{} {}", capitalize(dates::month_name(today)), today.year());
                let (m_from, m_to) = Range::Month.bounds(today);
                subject_table(ui, data, &colors, m_from, m_to, "Este mes", &month_title);
                ui.add_space(30.0);
            });
        });
    });

    if let Some(id) = delete {
        data.sessions.retain(|s| s.id != id);
        changed = true;
    }
    changed
}

// ---------------------------------------------------------------------------
// Alta de sesiones

fn add_form(ui: &mut egui::Ui, data: &mut Data, st: &mut StatsUi, subjects: &[String], today: NaiveDate) -> bool {
    let mut add = false;
    let minutes = st.hours * 60 + st.minutes;
    let ok = !st.subject.trim().is_empty() && minutes > 0;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Nueva sesión de estudio").font(theme::font_bold(16.0)));
        ui.add_space(2.0);
        // En ventanas muy estrechas la asignatura va en su propia fila.
        let narrow = ui.available_width() < 560.0;
        if narrow {
            subject_input(ui, "sesion", &mut st.subject, subjects);
        }
        ui.horizontal(|ui| {
            if !narrow {
                subject_input(ui, "sesion", &mut st.subject, subjects);
                ui.add_space(10.0);
            }
            ui.label(RichText::new("Duración").color(theme::MUTED));
            ui.add(egui::DragValue::new(&mut st.hours).range(0..=16).suffix(" h"));
            ui.add(egui::DragValue::new(&mut st.minutes).range(0..=59).speed(0.5).suffix(" min"));
            ui.add_space(10.0);
            date_picker(ui, "sesion-fecha", &mut st.date);
            if st.date.is_none() {
                st.date = Some(today); // "Quitar fecha" no tiene sentido aquí
            }
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            for k in SessionKind::ALL {
                if theme::chip(ui, st.kind == k, k.label(), None).clicked() {
                    st.kind = k;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = ui
                    .add_enabled(ok, theme::primary_button("Añadir sesión"))
                    .on_disabled_hover_text("Pon la asignatura y la duración");
                if b.clicked() {
                    add = true;
                }
            });
        });
    });
    if !(add && ok) {
        return false;
    }
    let id = data.new_id();
    let date = st.date.unwrap_or(today);
    data.sessions.push(Session {
        id,
        date,
        subject: canonical_subject(subjects, &st.subject),
        minutes,
        kind: st.kind,
    });
    // El gráfico del día pasa al día de la sesión que se acaba de apuntar.
    st.day = (date != today).then_some(date);
    true
}

// ---------------------------------------------------------------------------
// Gráfico circular del día

/// Devuelve el id de una sesión a borrar, si se pulsó su ✕.
fn day_section(ui: &mut egui::Ui, data: &Data, st: &mut StatsUi, colors: &SubjectColors, today: NaiveDate) -> Option<u64> {
    let day = st.day.unwrap_or(today);
    let mut delete = None;

    ui.horizontal(|ui| {
        let title = if day == today { "Hoy".to_string() } else { capitalize(&dates::long_date(day)) };
        section_title(ui, &title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("›").on_hover_text("Día siguiente").clicked() {
                let next = day + Duration::days(1);
                st.day = (next != today).then_some(next);
            }
            if day != today && ui.small_button("Hoy").clicked() {
                st.day = None;
            }
            if ui.small_button("‹").on_hover_text("Día anterior").clicked() {
                let prev = day - Duration::days(1);
                st.day = (prev != today).then_some(prev);
            }
        });
    });
    ui.add_space(4.0);

    let sessions: Vec<&Session> = data.sessions.iter().filter(|s| s.date == day).collect();
    let mut parts = sum_by_subject(sessions.iter().copied());
    parts.sort_by(|a, b| b.1.cmp(&a.1));
    let total: u32 = parts.iter().map(|p| p.1).sum();

    card().inner_margin(egui::Margin::same(18)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let side = if ui.available_width() < 720.0 { 180.0 } else { 230.0 };
            let (r, resp) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            donut(ui, r, &resp, &parts, colors, total, if day == today { "hoy" } else { "este día" });
            ui.add_space(if side < 200.0 { 16.0 } else { 28.0 });
            ui.vertical(|ui| {
                if parts.is_empty() {
                    ui.add_space(side / 2.0 - 35.0);
                    ui.label(RichText::new("No hay sesiones este día.").size(16.0));
                    ui.label(
                        RichText::new("Apunta una arriba y aquí verás cómo repartes el tiempo entre asignaturas.")
                            .color(theme::MUTED),
                    );
                    return;
                }
                ui.add_space(6.0);
                caps(ui, "Por asignatura");
                for (name, m) in &parts {
                    ui.horizontal(|ui| {
                        dot(ui, colors.get(name), 5.0);
                        ui.label(RichText::new(name).size(15.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let pct = *m as f32 / total as f32 * 100.0;
                            ui.label(RichText::new(format!("{pct:.0}%")).color(theme::MUTED));
                            ui.label(RichText::new(fmt_min(*m)).font(theme::font_bold(15.0)).color(theme::TEXT));
                        });
                    });
                }
                ui.add_space(12.0);
                caps(ui, "Sesiones");
                for s in &sessions {
                    ui.horizontal(|ui| {
                        dot(ui, colors.get(&s.subject), 3.5);
                        ui.label(&s.subject);
                        pill(ui, s.kind.short(), theme::MUTED, theme::SUBTLE, None);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(ui, "✕", "Borrar sesión", theme::RED).clicked() {
                                delete = Some(s.id);
                            }
                            ui.label(fmt_min(s.minutes));
                        });
                    });
                }
            });
        });
    });
    delete
}

fn dot(ui: &mut egui::Ui, color: Color32, radius: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(radius * 2.0 + 4.0, 20.0), Sense::hover());
    ui.painter().circle_filled(r.center(), radius, color);
}

fn donut(
    ui: &egui::Ui,
    rect: Rect,
    resp: &Response,
    parts: &[(String, u32)],
    colors: &SubjectColors,
    total: u32,
    caption: &str,
) {
    let p = ui.painter();
    let c = rect.center();
    let ro = rect.width() / 2.0 - 8.0;
    let ri = ro * 0.64;
    if total == 0 {
        ring_segment(p, c, ri, ro, 0.0, TAU, theme::SUBTLE);
        p.text(c, Align2::CENTER_CENTER, "0 min", theme::font_bold(20.0), theme::MUTED);
        return;
    }

    // Segmento bajo el ratón (por ángulo, empezando arriba y en sentido horario).
    let hovered = resp.hover_pos().and_then(|pos| {
        let d = pos - c;
        if d.length() < ri || d.length() > ro + 8.0 {
            return None;
        }
        let a = (d.y.atan2(d.x) + PI / 2.0).rem_euclid(TAU);
        let mut acc = 0.0;
        parts.iter().position(|(_, m)| {
            acc += *m as f32 / total as f32 * TAU;
            a <= acc
        })
    });

    let mut a0 = -PI / 2.0;
    for (i, (name, m)) in parts.iter().enumerate() {
        let a1 = a0 + *m as f32 / total as f32 * TAU;
        let grow = if hovered == Some(i) { 6.0 } else { 0.0 };
        ring_segment(p, c, ri, ro + grow, a0, a1, colors.get(name));
        a0 = a1;
    }
    // Separadores blancos entre segmentos.
    if parts.len() > 1 {
        let mut a = -PI / 2.0;
        for (_, m) in parts {
            let dir = vec2(a.cos(), a.sin());
            p.line_segment([c + dir * (ri - 1.0), c + dir * (ro + 8.0)], Stroke::new(2.5, theme::PAPER));
            a += *m as f32 / total as f32 * TAU;
        }
    }

    // La letra del centro escala con el hueco, para que no toque el anillo.
    let big = (ri * 0.32).min(22.0);
    match hovered {
        Some(i) => {
            let (name, m) = &parts[i];
            let pct = *m as f32 / total as f32 * 100.0;
            p.text(c - vec2(0.0, 10.0), Align2::CENTER_CENTER, fmt_min(*m), theme::font_bold(big - 2.0), theme::TEXT);
            let label = theme::truncate(p, name, theme::font(13.0), ri * 1.7);
            p.text(c + vec2(0.0, 14.0), Align2::CENTER_CENTER, format!("{label} · {pct:.0}%"), theme::font(13.0), theme::MUTED);
        }
        None => {
            p.text(c - vec2(0.0, 10.0), Align2::CENTER_CENTER, fmt_min(total), theme::font_bold(big), theme::TEXT);
            p.text(c + vec2(0.0, 15.0), Align2::CENTER_CENTER, caption, theme::font(13.0), theme::MUTED);
        }
    }
}

/// Trozo de anillo entre los ángulos `a0` y `a1`. La malla no tiene antialiasing,
/// así que se repasan los bordes curvos con una línea fina (que sí lo tiene).
pub(crate) fn ring_segment(p: &egui::Painter, c: Pos2, ri: f32, ro: f32, a0: f32, a1: f32, color: Color32) {
    let n = ((a1 - a0) / TAU * 160.0).ceil().max(2.0) as u32;
    let point = |a: f32, r: f32| c + vec2(a.cos(), a.sin()) * r;
    let mut mesh = egui::Mesh::default();
    for k in 0..=n {
        let a = a0 + (a1 - a0) * k as f32 / n as f32;
        mesh.colored_vertex(point(a, ro), color);
        mesh.colored_vertex(point(a, ri), color);
    }
    for k in 0..n {
        let i = 2 * k;
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 3, i + 2);
    }
    p.add(egui::Shape::mesh(mesh));
    for r in [ro - 0.5, ri + 0.5] {
        let pts = (0..=n).map(|k| point(a0 + (a1 - a0) * k as f32 / n as f32, r)).collect();
        p.add(egui::epaint::PathShape::line(pts, Stroke::new(1.0, color)));
    }
}

// ---------------------------------------------------------------------------
// Resumen

fn summary_tiles(ui: &mut egui::Ui, data: &Data, today: NaiveDate) {
    // Semana de lunes a hoy y mes desde el día 1 hasta hoy: las medias cuentan
    // solo los días que ya han pasado (si no, el lunes la media saldría por los suelos).
    let monday = dates::week_start(today);
    let first = dates::first_of_month(today);
    let week_days_so_far = (today - monday).num_days() as u32 + 1;
    let month_days_so_far = today.day();

    let today_s: Vec<&Session> = data.sessions.iter().filter(|s| s.date == today).collect();
    let week_s: Vec<&Session> = data.sessions.iter().filter(|s| in_range(s, monday, today)).collect();
    let today_m: u32 = today_s.iter().map(|s| s.minutes).sum();
    let week_m: u32 = week_s.iter().map(|s| s.minutes).sum();
    let month_m: u32 = data.sessions.iter().filter(|s| in_range(s, first, today)).map(|s| s.minutes).sum();
    let mut week_days: Vec<NaiveDate> = week_s.iter().map(|s| s.date).collect();
    week_days.sort();
    week_days.dedup();
    let avg_session = if week_s.is_empty() { None } else { Some(week_m / week_s.len() as u32) };

    let tiles = [
        ("Hoy", fmt_min(today_m), sessions_word(today_s.len())),
        (
            "Esta semana",
            fmt_min(week_m),
            format!("{} de {} días con estudio", week_days.len(), week_days_so_far),
        ),
        ("Media semanal", fmt_min(week_m / week_days_so_far), "al día, de lunes a hoy".to_string()),
        (
            "Media mensual",
            fmt_min(month_m / month_days_so_far),
            format!("al día en {}", dates::month_name(today)),
        ),
        (
            "Sesiones (semana)",
            week_s.len().to_string(),
            avg_session.map_or("ninguna todavía".to_string(), |m| format!("{} de media", fmt_min(m))),
        ),
    ];

    // Cinco en fila si caben; si no, en filas de tres.
    let gap = 12.0;
    let avail = ui.available_width();
    let cols = if avail >= 760.0 { 5 } else { 3 };
    let tile_w = (avail - gap * (cols - 1) as f32) / cols as f32;
    let value_font = theme::font_bold(if tile_w < 175.0 { 21.0 } else { 24.0 });
    ui.spacing_mut().item_spacing.y = gap;
    for row in tiles.chunks(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (title, value, caption) in row {
                card().show(ui, |ui| {
                    // Ancho total = contenido + márgenes (14 × 2) + borde (1 × 2).
                    ui.set_width(tile_w - 30.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        caps(ui, title);
                        ui.label(RichText::new(value).font(value_font.clone()).color(theme::TEXT));
                        ui.label(RichText::new(caption).size(12.5).color(theme::MUTED));
                    });
                });
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Barras por día, apiladas por asignatura

fn bar_chart(ui: &mut egui::Ui, data: &Data, st: &mut StatsUi, colors: &SubjectColors, order: &[String], today: NaiveDate) {
    let (from, to) = st.range.bounds(today);
    let days = (to - from).num_days() + 1;

    ui.horizontal(|ui| {
        section_title(ui, "Horas por día");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for r in Range::ALL.iter().rev() {
                if theme::chip(ui, st.range == *r, r.label(), None).clicked() {
                    st.range = *r;
                }
            }
        });
    });
    ui.add_space(4.0);

    // Asignaturas de cada día, siempre en el mismo orden para que los colores apilen igual.
    let rank = |name: &str| order.iter().position(|o| o.to_lowercase() == name.to_lowercase()).unwrap_or(usize::MAX);
    let per_day: Vec<(NaiveDate, Vec<(String, u32)>)> = (0..days)
        .map(|i| {
            let d = from + Duration::days(i);
            let mut parts = sum_by_subject(data.sessions.iter().filter(|s| s.date == d));
            parts.sort_by_key(|(n, _)| rank(n));
            (d, parts)
        })
        .collect();
    let max_m = per_day.iter().map(|(_, p)| p.iter().map(|x| x.1).sum::<u32>()).max().unwrap_or(0);
    // Escala: la división más pequeña que deje como mucho 5 líneas.
    let step = [30u32, 60, 120, 180, 240, 360].into_iter().find(|s| max_m.div_ceil(*s) <= 5).unwrap_or(480);
    let top = (max_m.div_ceil(step).max(2)) * step;

    card().inner_margin(egui::Margin::symmetric(16, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 250.0), Sense::hover());
        let p = ui.painter_at(rect.expand(4.0));
        let plot = Rect::from_min_max(rect.min + vec2(52.0, 8.0), rect.max - vec2(4.0, 36.0));
        let y_of = |m: u32| plot.bottom() - m as f32 / top as f32 * plot.height();

        // Rejilla y eje Y
        for k in 0..=(top / step) {
            let m = k * step;
            let y = y_of(m);
            let col = if k == 0 { theme::BORDER_STRONG } else { theme::BORDER };
            p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0, col));
            let label = if m % 60 == 0 { format!("{} h", m / 60) } else { fmt_min(m) };
            p.text(pos2(plot.left() - 10.0, y), Align2::RIGHT_CENTER, label, theme::font(12.0), theme::MUTED);
        }

        let slot = plot.width() / days as f32;
        let bar_w = (slot * 0.62).min(40.0);
        let label_every = if slot < 16.0 { 2 } else { 1 };
        for (i, (d, parts)) in per_day.iter().enumerate() {
            let cx = plot.left() + slot * (i as f32 + 0.5);
            let column = Rect::from_x_y_ranges(cx - slot / 2.0..=cx + slot / 2.0, plot.top()..=rect.bottom());
            let resp = ui.interact(column, ui.scope_id().with(("barra", i)), Sense::hover());
            if resp.hovered() {
                p.rect_filled(column.shrink2(vec2(1.0, 0.0)), CornerRadius::same(6), theme::HOVER.gamma_multiply(0.7));
            }
            let mut y = plot.bottom();
            for (j, (name, m)) in parts.iter().enumerate() {
                let h = *m as f32 / top as f32 * plot.height();
                let r = Rect::from_min_max(pos2(cx - bar_w / 2.0, y - h), pos2(cx + bar_w / 2.0, y));
                let cr = if j + 1 == parts.len() {
                    CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }
                } else {
                    CornerRadius::ZERO
                };
                p.rect_filled(r, cr, colors.get(name));
                if j > 0 {
                    p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.5, theme::PAPER));
                }
                y -= h;
            }

            // Eje X: letra del día (en 7 y 14 días) y número; hoy en rojo.
            let is_today = *d == today;
            let color = if is_today {
                theme::RED
            } else if *d > today {
                theme::BORDER_STRONG // días que aún no han llegado
            } else {
                theme::MUTED
            };
            let font = if is_today { theme::font_bold(12.0) } else { theme::font(12.0) };
            if days <= 14 {
                let wd = ["L", "M", "X", "J", "V", "S", "D"][d.weekday().num_days_from_monday() as usize];
                p.text(pos2(cx, plot.bottom() + 6.0), Align2::CENTER_TOP, wd, font.clone(), color);
                p.text(pos2(cx, plot.bottom() + 21.0), Align2::CENTER_TOP, d.day().to_string(), font, color);
            } else if i % label_every == 0 || is_today {
                p.text(pos2(cx, plot.bottom() + 8.0), Align2::CENTER_TOP, d.day().to_string(), font, color);
            }

            resp.on_hover_ui_at_pointer(|ui| {
                ui.label(RichText::new(capitalize(&dates::long_date(*d))).font(theme::font_bold(14.0)).color(theme::TEXT));
                if parts.is_empty() {
                    ui.label(RichText::new("Sin estudio").color(theme::MUTED));
                    return;
                }
                for (name, m) in parts {
                    ui.horizontal(|ui| {
                        dot(ui, colors.get(name), 4.0);
                        ui.label(format!("{name}: {}", fmt_min(*m)));
                    });
                }
                let total: u32 = parts.iter().map(|x| x.1).sum();
                ui.label(RichText::new(format!("Total: {}", fmt_min(total))).font(theme::font_bold(14.0)).color(theme::TEXT));
            });
        }

        // Leyenda con las asignaturas que salen en el gráfico.
        let mut present: Vec<&String> = per_day.iter().flat_map(|(_, p)| p.iter().map(|x| &x.0)).collect();
        present.sort_by_key(|n| rank(n));
        present.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
        ui.add_space(4.0);
        if present.is_empty() {
            ui.label(RichText::new("Todavía no hay sesiones en este periodo.").color(theme::MUTED));
        } else {
            ui.horizontal_wrapped(|ui| {
                for name in present {
                    dot(ui, colors.get(name), 4.5);
                    ui.label(RichText::new(name.as_str()).size(13.5));
                    ui.add_space(8.0);
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Tablas por asignatura

#[derive(Default)]
struct Row {
    name: String,
    minutes: u32,
    sessions: usize,
    /// Minutos y sesiones por tipo, en el orden de `SessionKind::ALL`.
    kind_min: [u32; 3],
    kind_n: [usize; 3],
}

fn subject_table(
    ui: &mut egui::Ui,
    data: &Data,
    colors: &SubjectColors,
    from: NaiveDate,
    to: NaiveDate,
    title: &str,
    subtitle: &str,
) {
    let mut rows: Vec<Row> = Vec::new();
    for s in data.sessions.iter().filter(|s| in_range(s, from, to)) {
        let k = s.subject.trim();
        let i = match rows.iter().position(|r| r.name.to_lowercase() == k.to_lowercase()) {
            Some(i) => i,
            None => {
                rows.push(Row { name: k.to_string(), ..Default::default() });
                rows.len() - 1
            }
        };
        let r = &mut rows[i];
        let ki = SessionKind::ALL.iter().position(|x| *x == s.kind).unwrap_or(0);
        r.minutes += s.minutes;
        r.sessions += 1;
        r.kind_min[ki] += s.minutes;
        r.kind_n[ki] += 1;
    }
    rows.sort_by(|a, b| b.minutes.cmp(&a.minutes));

    ui.horizontal(|ui| {
        section_title(ui, title);
        ui.label(RichText::new(subtitle).color(theme::MUTED));
    });
    ui.add_space(4.0);

    card().inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if rows.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Sin sesiones en este periodo.").color(theme::MUTED));
            ui.add_space(6.0);
            return;
        }
        let w = ui.available_width();
        let wide = w > 680.0; // con sitio, se añade la barra de horas
        // Columnas numéricas alineadas a la derecha; x = borde derecho de cada una.
        let kind_w = if wide { 96.0 } else { 82.0 };
        let x_kind = |i: usize| w - kind_w * (2 - i) as f32;
        let x_sessions = w - kind_w * 3.0 - 6.0;
        let hours_w = if wide { 200.0 } else { 92.0 };
        let x_hours_l = x_sessions - if wide { 80.0 } else { 64.0 } - hours_w;
        let with_bar = wide;

        let max_m = rows.iter().map(|r| r.minutes).max().unwrap_or(1).max(1);
        let header = |ui: &mut egui::Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
            let p = ui.painter();
            let f = theme::font_bold(11.5);
            let at = |x: f32| pos2(r.left() + x, r.center().y);
            p.text(at(0.0), Align2::LEFT_CENTER, "ASIGNATURA", f.clone(), theme::MUTED);
            p.text(at(x_hours_l), Align2::LEFT_CENTER, "HORAS", f.clone(), theme::MUTED);
            p.text(at(x_sessions), Align2::RIGHT_CENTER, "SESIONES", f.clone(), theme::MUTED);
            for (i, k) in SessionKind::ALL.iter().enumerate() {
                p.text(at(x_kind(i)), Align2::RIGHT_CENTER, k.short().to_uppercase(), f.clone(), theme::MUTED);
            }
            p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, theme::BORDER));
        };
        header(ui);

        let total = Row {
            name: "Total".into(),
            minutes: rows.iter().map(|r| r.minutes).sum(),
            sessions: rows.iter().map(|r| r.sessions).sum(),
            kind_min: [0, 1, 2].map(|i| rows.iter().map(|r| r.kind_min[i]).sum()),
            kind_n: [0, 1, 2].map(|i| rows.iter().map(|r| r.kind_n[i]).sum()),
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        for (idx, row) in rows.iter().chain(std::iter::once(&total)).enumerate() {
            let is_total = idx == rows.len();
            let (r, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
            let p = ui.painter();
            if is_total {
                p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, theme::BORDER_STRONG));
            } else if resp.hovered() {
                p.rect_filled(r, CornerRadius::same(6), theme::HOVER.gamma_multiply(0.6));
            }
            let at = |x: f32| pos2(r.left() + x, r.center().y);
            let f = if is_total { theme::font_bold(14.5) } else { theme::font(14.5) };
            let fb = theme::font_bold(14.5);

            // Asignatura
            let mut x = 4.0;
            if !is_total {
                p.circle_filled(at(x + 5.0), 5.0, colors.get(&row.name));
                x += 18.0;
            }
            let name = theme::truncate(p, &row.name, f.clone(), x_hours_l - x - 12.0);
            p.text(at(x), Align2::LEFT_CENTER, name, f.clone(), theme::TEXT);

            // Horas (+ barra proporcional)
            p.text(at(x_hours_l), Align2::LEFT_CENTER, fmt_min(row.minutes), fb.clone(), theme::TEXT);
            if with_bar && !is_total {
                let bx = r.left() + x_hours_l + 100.0;
                let bw = 84.0 * row.minutes as f32 / max_m as f32;
                let bar = Rect::from_min_size(pos2(bx, r.center().y - 3.0), vec2(bw.max(3.0), 6.0));
                p.rect_filled(Rect::from_min_size(bar.min, vec2(84.0, 6.0)), CornerRadius::same(3), theme::SUBTLE);
                p.rect_filled(bar, CornerRadius::same(3), colors.get(&row.name));
            }

            // Sesiones y tipos
            p.text(at(x_sessions), Align2::RIGHT_CENTER, row.sessions.to_string(), f.clone(), theme::TEXT);
            for i in 0..3 {
                let (text, color) = if row.kind_n[i] == 0 {
                    ("—".to_string(), theme::BORDER_STRONG)
                } else {
                    (fmt_min(row.kind_min[i]), theme::TEXT)
                };
                p.text(at(x_kind(i)), Align2::RIGHT_CENTER, text, f.clone(), color);
            }

            let tip: Vec<String> = SessionKind::ALL
                .iter()
                .enumerate()
                .filter(|(i, _)| row.kind_n[*i] > 0)
                .map(|(i, k)| format!("{}: {} en {}", k.label(), fmt_min(row.kind_min[i]), sessions_word(row.kind_n[i])))
                .collect();
            resp.on_hover_text(tip.join("\n"));
        }
    });
}
