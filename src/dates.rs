//! Fechas en español y un selector de fecha propio (el de egui_extras está en inglés).

use crate::theme;
use chrono::{Datelike, Duration, Local, NaiveDate};
use eframe::egui::{self, Color32, CornerRadius, Popup, PopupCloseBehavior, RichText, Sense, Stroke};

const MONTHS: [&str; 12] = [
    "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre",
    "octubre", "noviembre", "diciembre",
];
const WEEKDAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
const WEEKDAYS_SHORT: [&str; 7] = ["L", "M", "X", "J", "V", "S", "D"];

pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

/// "diciembre"
pub fn month_name(d: NaiveDate) -> &'static str {
    MONTHS[d.month0() as usize]
}

/// Lunes de la semana de `d`.
pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

/// Último día del mes de `d`.
pub fn month_end(d: NaiveDate) -> NaiveDate {
    add_months(d, 1) - Duration::days(1)
}

/// "7 – 13 de diciembre", "30 de noviembre – 6 de diciembre" o, entre años,
/// "29 de diciembre de 2026 – 4 de enero de 2027".
pub fn range_label(from: NaiveDate, to: NaiveDate) -> String {
    let m = |d: NaiveDate| MONTHS[d.month0() as usize];
    if from.year() != to.year() {
        format!("{} de {} de {} – {} de {} de {}", from.day(), m(from), from.year(), to.day(), m(to), to.year())
    } else if from.month() != to.month() {
        format!("{} de {} – {} de {}", from.day(), m(from), to.day(), m(to))
    } else {
        format!("{} – {} de {}", from.day(), to.day(), m(to))
    }
}

fn month_short(d: NaiveDate) -> &'static str {
    &MONTHS[d.month0() as usize][..3]
}

/// "jueves, 11 de diciembre"
pub fn long_date(d: NaiveDate) -> String {
    format!(
        "{}, {} de {}",
        WEEKDAYS[d.weekday().num_days_from_monday() as usize],
        d.day(),
        MONTHS[d.month0() as usize]
    )
}

/// Etiqueta corta relativa a hoy: "Hoy", "Mañana", "Ayer", "vie 19 dic", "3 feb 2027".
pub fn short_label(d: NaiveDate) -> String {
    let t = today();
    let diff = (d - t).num_days();
    match diff {
        0 => "Hoy".into(),
        1 => "Mañana".into(),
        -1 => "Ayer".into(),
        2..=6 => format!(
            "{} {}",
            &WEEKDAYS[d.weekday().num_days_from_monday() as usize],
            d.day()
        ),
        _ if d.year() == t.year() => format!("{} {}", d.day(), month_short(d)),
        _ => format!("{} {} {}", d.day(), month_short(d), d.year()),
    }
}

pub fn first_of_month(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap()
}

fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + n;
    NaiveDate::from_ymd_opt(total.div_euclid(12), total.rem_euclid(12) as u32 + 1, 1).unwrap()
}

/// Botón que muestra la fecha y abre un calendario. Devuelve `true` si cambió.
pub fn date_picker(ui: &mut egui::Ui, id_salt: impl std::hash::Hash + std::fmt::Debug, value: &mut Option<NaiveDate>) -> bool {
    let label = match value {
        Some(d) => short_label(*d),
        None => "Sin fecha".to_string(),
    };
    let color = if value.is_some() { theme::TEXT } else { theme::MUTED };
    // Hueco a la izquierda para el icono de calendario, que se dibuja encima.
    let text = RichText::new(format!("       {label}")).color(color);
    let btn = ui.add(egui::Button::new(text).min_size(egui::vec2(120.0, 30.0)));
    calendar_icon(ui.painter(), egui::pos2(btn.rect.left() + 18.0, btn.rect.center().y), color);
    let month_id = ui.scope_id().with(&id_salt).with("mes");

    // Al abrir, el calendario arranca en el mes de la fecha elegida (o el actual).
    if btn.clicked() {
        let start = first_of_month(value.unwrap_or_else(today));
        ui.data_mut(|d| d.insert_temp(month_id, start));
    }

    let mut changed = false;
    Popup::from_toggle_button_response(&btn)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(7.0 * 34.0);
            let mut month: NaiveDate =
                ui.data(|d| d.get_temp(month_id)).unwrap_or_else(|| first_of_month(today()));

            ui.horizontal(|ui| {
                if ui.small_button("‹").clicked() {
                    month = add_months(month, -1);
                }
                let title = format!("{} {}", MONTHS[month.month0() as usize], month.year());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("›").clicked() {
                        month = add_months(month, 1);
                    }
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new(title).font(theme::font_bold(14.5)));
                    });
                });
            });
            ui.data_mut(|d| d.insert_temp(month_id, month));

            // Cabecera L M X J V S D
            let cell = egui::vec2(34.0, 28.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for w in WEEKDAYS_SHORT {
                    let (r, _) = ui.allocate_exact_size(cell, Sense::hover());
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, w, theme::font(12.0), theme::MUTED);
                }
            });

            let offset = month.weekday().num_days_from_monday() as i64;
            let start = month - Duration::days(offset);
            let t = today();
            ui.spacing_mut().item_spacing.y = 2.0;
            for week in 0..6 {
                let row_start = start + Duration::days(week * 7);
                if week > 3 && row_start.month() != month.month() {
                    break;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for i in 0..7 {
                        let day = row_start + Duration::days(i);
                        let (r, resp) = ui.allocate_exact_size(cell, Sense::click());
                        let in_month = day.month() == month.month();
                        let selected = *value == Some(day);
                        let p = ui.painter();
                        let circle = r.shrink2(egui::vec2(3.0, 1.0));
                        if selected {
                            p.rect_filled(circle, CornerRadius::same(6), theme::RED);
                        } else if resp.hovered() {
                            p.rect_filled(circle, CornerRadius::same(6), theme::HOVER);
                        }
                        if day == t && !selected {
                            p.rect_stroke(circle, CornerRadius::same(6), Stroke::new(1.0, theme::RED), egui::StrokeKind::Inside);
                        }
                        let color = if selected {
                            Color32::WHITE
                        } else if !in_month {
                            theme::BORDER_STRONG
                        } else {
                            theme::TEXT
                        };
                        p.text(r.center(), egui::Align2::CENTER_CENTER, day.day(), theme::font(13.5), color);
                        if resp.clicked() {
                            *value = Some(day);
                            changed = true;
                            ui.close();
                        }
                    }
                });
            }

            ui.add_space(4.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.small_button("Hoy").clicked() {
                    *value = Some(t);
                    changed = true;
                    ui.close();
                }
                if ui.small_button("Mañana").clicked() {
                    *value = Some(t + Duration::days(1));
                    changed = true;
                    ui.close();
                }
                if value.is_some() && ui.small_button("Quitar fecha").clicked() {
                    *value = None;
                    changed = true;
                    ui.close();
                }
            });
        });
    changed
}

fn calendar_icon(p: &egui::Painter, c: egui::Pos2, color: Color32) {
    let s = Stroke::new(1.3, color);
    let r = egui::Rect::from_center_size(c + egui::vec2(0.0, 0.5), egui::vec2(13.0, 12.0));
    p.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
    p.line_segment([egui::pos2(r.left(), r.top() + 3.5), egui::pos2(r.right(), r.top() + 3.5)], s);
    for dx in [-3.0, 3.0] {
        p.line_segment([egui::pos2(c.x + dx, r.top() - 2.0), egui::pos2(c.x + dx, r.top() + 1.0)], s);
    }
}
