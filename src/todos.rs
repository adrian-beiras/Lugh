//! Vista de tareas: alta rápida, filtros por estado y asignatura, y lista
//! agrupada por fecha de entrega.

use crate::dates::{self, date_picker};
use crate::model::{Data, Todo};
use crate::theme;
use chrono::{Duration, Local, NaiveDate};
use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Key, Layout, Margin, RichText, Sense, Stroke, TextEdit,
};

#[derive(PartialEq, Clone, Copy, Default)]
pub enum Filter {
    #[default]
    Pending,
    Done,
    All,
}

#[derive(Default)]
pub struct TodoUi {
    new_text: String,
    new_subject: String,
    new_due: Option<NaiveDate>,
    filter: Filter,
    subject_filter: Option<String>,
    editing: Option<Editing>,
}

struct Editing {
    id: u64,
    text: String,
    subject: String,
    due: Option<NaiveDate>,
    focus: bool,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Bucket {
    Overdue,
    Today,
    Tomorrow,
    Week,
    Later,
    NoDate,
    Done,
}

impl Bucket {
    fn of(t: &Todo, today: NaiveDate) -> Bucket {
        if t.done {
            return Bucket::Done;
        }
        match t.due {
            None => Bucket::NoDate,
            Some(d) if d < today => Bucket::Overdue,
            Some(d) if d == today => Bucket::Today,
            Some(d) if d == today + Duration::days(1) => Bucket::Tomorrow,
            Some(d) if d <= today + Duration::days(7) => Bucket::Week,
            Some(_) => Bucket::Later,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Bucket::Overdue => "Atrasadas",
            Bucket::Today => "Hoy",
            Bucket::Tomorrow => "Mañana",
            Bucket::Week => "Próximos 7 días",
            Bucket::Later => "Más adelante",
            Bucket::NoDate => "Sin fecha",
            Bucket::Done => "Completadas",
        }
    }
}

/// Cuenta de tareas pendientes y atrasadas (para la barra lateral).
pub fn counts(data: &Data) -> (usize, usize) {
    let today = dates::today();
    let pending = data.todos.iter().filter(|t| !t.done).count();
    let overdue = data
        .todos
        .iter()
        .filter(|t| !t.done && t.due.is_some_and(|d| d < today))
        .count();
    (pending, overdue)
}

/// Dibuja la vista. Devuelve `true` si cambió algún dato que haya que guardar.
pub fn show(ui: &mut egui::Ui, data: &mut Data, st: &mut TodoUi) -> bool {
    let mut changed = false;
    let today = dates::today();
    let subjects = data.subjects();
    let colors = theme::SubjectColors::new(&data.subjects_by_age());
    // Los filtros solo enseñan asignaturas que tienen tareas (el desplegable, todas).
    let todo_subjects: Vec<String> = subjects
        .iter()
        .filter(|s| data.todos.iter().any(|t| t.subject.trim().eq_ignore_ascii_case(s)))
        .cloned()
        .collect();
    if let Some(f) = &st.subject_filter {
        if !todo_subjects.iter().any(|s| s.eq_ignore_ascii_case(f)) {
            st.subject_filter = None;
        }
    }

    // Columna centrada de ancho máximo cómodo de leer.
    let full = ui.available_rect_before_wrap();
    let width = full.width().min(820.0);
    let col = egui::Rect::from_min_size(
        egui::pos2(full.center().x - width / 2.0, full.top()),
        egui::vec2(width, full.height()),
    );
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(col).layout(Layout::top_down(Align::Min)));
    let ui = &mut ui;

    // Cabecera
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Tareas").font(theme::font_bold(30.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (pending, overdue) = counts(data);
            let today_n = data.todos.iter().filter(|t| !t.done && t.due == Some(today)).count();
            if overdue > 0 {
                ui.label(RichText::new(plural(overdue, "atrasada")).color(theme::RED).strong());
                ui.label(RichText::new("·").color(theme::MUTED));
            }
            ui.label(RichText::new(format!("{today_n} para hoy")).color(theme::MUTED));
            ui.label(RichText::new("·").color(theme::MUTED));
            ui.label(RichText::new(plural(pending, "pendiente")).color(theme::MUTED));
        });
    });
    ui.label(RichText::new(capitalize(&dates::long_date(today))).color(theme::MUTED));
    ui.add_space(14.0);

    changed |= add_form(ui, data, st, &subjects);
    ui.add_space(16.0);

    // Filtros
    ui.horizontal_wrapped(|ui| {
        let n_pending = data.todos.iter().filter(|t| !t.done).count();
        let n_done = data.todos.len() - n_pending;
        for (f, name) in [
            (Filter::Pending, format!("Pendientes  {n_pending}")),
            (Filter::Done, format!("Completadas  {n_done}")),
            (Filter::All, "Todas".to_string()),
        ] {
            if theme::chip(ui, st.filter == f, &name, None).clicked() {
                st.filter = f;
            }
        }
        if !todo_subjects.is_empty() {
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(1.0, 20.0), Sense::hover());
            ui.painter().rect_filled(r, 0, theme::BORDER_STRONG);
            ui.add_space(6.0);
            if theme::chip(ui, st.subject_filter.is_none(), "Todas las asignaturas", None).clicked() {
                st.subject_filter = None;
            }
            for s in &todo_subjects {
                let sel = st.subject_filter.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(s));
                if theme::chip(ui, sel, s, Some(colors.get(s))).clicked() {
                    st.subject_filter = if sel { None } else { Some(s.clone()) };
                }
            }
        }
    });
    ui.add_space(10.0);

    // Lista
    let mut visible: Vec<(Bucket, usize)> = data
        .todos
        .iter()
        .enumerate()
        .filter(|(_, t)| match st.filter {
            Filter::Pending => !t.done,
            Filter::Done => t.done,
            Filter::All => true,
        })
        .filter(|(_, t)| {
            st.subject_filter
                .as_deref()
                .is_none_or(|f| t.subject.trim().eq_ignore_ascii_case(f))
        })
        .map(|(i, t)| (Bucket::of(t, today), i))
        .collect();
    visible.sort_by(|(ba, ia), (bb, ib)| {
        let (a, b) = (&data.todos[*ia], &data.todos[*ib]);
        ba.cmp(bb).then_with(|| {
            if *ba == Bucket::Done {
                b.done_at.cmp(&a.done_at)
            } else {
                a.due.cmp(&b.due).then(a.id.cmp(&b.id))
            }
        })
    });

    let mut action: Option<Action> = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // Hueco a la derecha para que la barra de scroll no pise las tarjetas.
        ui.set_max_width(ui.available_width() - 14.0);
        if visible.is_empty() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                let msg = match st.filter {
                    Filter::Pending if data.todos.is_empty() => "Aún no hay tareas. Añade la primera arriba.",
                    Filter::Pending => "Nada pendiente por aquí. ¡Buen trabajo!",
                    Filter::Done => "Todavía no has completado ninguna tarea.",
                    Filter::All => "No hay tareas.",
                };
                ui.label(RichText::new(msg).color(theme::MUTED).size(16.0));
            });
            return;
        }
        let mut last: Option<Bucket> = None;
        for (bucket, idx) in &visible {
            if last != Some(*bucket) {
                if last.is_some() {
                    ui.add_space(10.0);
                }
                group_header(ui, *bucket, visible.iter().filter(|(b, _)| b == bucket).count(), &mut action);
                last = Some(*bucket);
            }
            let t = &data.todos[*idx];
            if let Some(a) = todo_row(ui, t, today, &mut st.editing, &subjects, &colors) {
                action = Some(a);
            }
        }
        ui.add_space(20.0);
    });

    if let Some(a) = action {
        changed = true;
        match a {
            Action::Toggle(id) => {
                if let Some(t) = data.todos.iter_mut().find(|t| t.id == id) {
                    t.done = !t.done;
                    t.done_at = t.done.then(|| Local::now().naive_local());
                }
            }
            Action::Delete(id) => data.todos.retain(|t| t.id != id),
            Action::Save => {
                if let Some(e) = st.editing.take() {
                    if let Some(t) = data.todos.iter_mut().find(|t| t.id == e.id) {
                        if !e.text.trim().is_empty() {
                            t.text = e.text.trim().to_string();
                        }
                        t.subject = canonical_subject(&subjects, &e.subject);
                        t.due = e.due;
                    }
                }
            }
            Action::ClearDone => data.todos.retain(|t| !t.done),
        }
    }
    changed
}

enum Action {
    Toggle(u64),
    Delete(u64),
    Save,
    ClearDone,
}

pub(crate) fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

pub(crate) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Si la asignatura escrita ya existe con otras mayúsculas, se usa la existente.
pub(crate) fn canonical_subject(subjects: &[String], s: &str) -> String {
    let s = s.trim();
    subjects
        .iter()
        .find(|x| x.eq_ignore_ascii_case(s) || x.to_lowercase() == s.to_lowercase())
        .cloned()
        .unwrap_or_else(|| s.to_string())
}

pub(crate) fn card() -> Frame {
    Frame::new()
        .fill(theme::PAPER)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 12))
}

fn add_form(ui: &mut egui::Ui, data: &mut Data, st: &mut TodoUi, subjects: &[String]) -> bool {
    let mut add = false;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let te = ui.add(
            TextEdit::singleline(&mut st.new_text)
                .hint_text("¿Qué tienes que hacer?")
                .font(theme::font(16.0))
                .frame(Frame::NONE)
                .desired_width(f32::INFINITY),
        );
        if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            add = true;
            te.request_focus();
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            subject_input(ui, "nueva", &mut st.new_subject, subjects);
            date_picker(ui, "nueva-fecha", &mut st.new_due);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let enabled = !st.new_text.trim().is_empty();
                if ui.add_enabled(enabled, theme::primary_button("Añadir")).clicked() {
                    add = true;
                }
            });
        });
    });
    if add && !st.new_text.trim().is_empty() {
        let id = data.new_id();
        data.todos.push(Todo {
            id,
            text: st.new_text.trim().to_string(),
            subject: canonical_subject(subjects, &st.new_subject),
            due: st.new_due,
            done: false,
            done_at: None,
        });
        // Se conservan asignatura y fecha: lo normal es añadir varias seguidas.
        st.new_text.clear();
        return true;
    }
    false
}

/// Campo de asignatura con un desplegable de las ya usadas.
pub(crate) fn subject_input(ui: &mut egui::Ui, id_salt: &str, value: &mut String, subjects: &[String]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add(
            TextEdit::singleline(value)
                .hint_text("Asignatura")
                .desired_width(170.0)
                .margin(Margin::symmetric(8, 6))
                .id_salt(("asig", id_salt)),
        );
        if !subjects.is_empty() {
            let btn = ui.add(egui::Button::new("▾").min_size(egui::vec2(28.0, 30.0)));
            egui::Popup::menu(&btn).id(ui.scope_id().with(("asig-menu", id_salt))).show(|ui| {
                ui.set_min_width(180.0);
                for s in subjects {
                    let text = RichText::new(format!("●  {s}"));
                    if ui.button(text).clicked() {
                        *value = s.clone();
                    }
                }
                ui.separator();
                if ui.button(RichText::new("Sin asignatura").color(theme::MUTED)).clicked() {
                    value.clear();
                }
            });
        }
    });
}

fn group_header(ui: &mut egui::Ui, b: Bucket, n: usize, action: &mut Option<Action>) {
    ui.horizontal(|ui| {
        let color = if b == Bucket::Overdue { theme::RED } else { theme::MUTED };
        ui.label(RichText::new(b.title().to_uppercase()).font(theme::font_bold(12.5)).color(color));
        ui.label(RichText::new(n.to_string()).font(theme::font(12.5)).color(theme::MUTED));
        if b == Bucket::Done {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = egui::Button::new(RichText::new("Vaciar completadas").color(theme::MUTED).size(12.5))
                    .frame(false);
                if ui.add(b).clicked() {
                    *action = Some(Action::ClearDone);
                }
            });
        }
    });
    ui.add_space(2.0);
}

pub(crate) fn pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32, dot: Option<Color32>) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::font(12.5), fg);
    let dot_w = if dot.is_some() { 12.0 } else { 0.0 };
    let (r, _) = ui.allocate_exact_size(egui::vec2(galley.size().x + 16.0 + dot_w, 22.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(11), bg);
    let mut x = r.left() + 8.0;
    if let Some(c) = dot {
        p.circle_filled(egui::pos2(x + 3.5, r.center().y), 3.5, c);
        x += dot_w;
    }
    p.galley(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley, fg);
}

fn checkbox(ui: &mut egui::Ui, done: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
    let p = ui.painter();
    let c = r.center();
    if done {
        p.circle_filled(c, 10.0, theme::RED);
        let s = Stroke::new(2.0, Color32::WHITE);
        p.line_segment([c + egui::vec2(-4.5, 0.5), c + egui::vec2(-1.2, 3.8)], s);
        p.line_segment([c + egui::vec2(-1.2, 3.8), c + egui::vec2(5.0, -3.5)], s);
    } else {
        let col = if resp.hovered() { theme::RED } else { theme::BORDER_STRONG };
        p.circle_stroke(c, 9.5, Stroke::new(1.6, col));
        if resp.hovered() {
            p.circle_filled(c, 9.5, theme::RED_SOFT);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(crate) fn icon_button(ui: &mut egui::Ui, icon: &str, tip: &str, hover_color: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(6), theme::HOVER);
    }
    let col = if resp.hovered() { hover_color } else { theme::MUTED };
    p.text(r.center(), egui::Align2::CENTER_CENTER, icon, theme::font(14.0), col);
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn todo_row(
    ui: &mut egui::Ui,
    t: &Todo,
    today: NaiveDate,
    editing: &mut Option<Editing>,
    subjects: &[String],
    colors: &theme::SubjectColors,
) -> Option<Action> {
    let mut action = None;
    let is_editing = editing.as_ref().is_some_and(|e| e.id == t.id);

    let frame = card().inner_margin(Margin::symmetric(12, 8)).corner_radius(CornerRadius::same(10));
    let frame = if is_editing { frame.stroke(Stroke::new(1.0, theme::RED)) } else { frame };
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if is_editing {
            let e = editing.as_mut().unwrap();
            let te = ui.add(
                TextEdit::singleline(&mut e.text)
                    .font(theme::font(15.5))
                    .desired_width(f32::INFINITY)
                    .id_salt(("editar", t.id)),
            );
            if e.focus {
                te.request_focus();
                e.focus = false;
            }
            let enter = te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let mut cancel = false;
            ui.horizontal(|ui| {
                subject_input(ui, &format!("e{}", t.id), &mut e.subject, subjects);
                date_picker(ui, ("editar-fecha", t.id), &mut e.due);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(theme::primary_button("Guardar")).clicked() || enter {
                        action = Some(Action::Save);
                    }
                    if ui.button("Cancelar").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        cancel = true;
                    }
                });
            });
            if cancel {
                *editing = None;
            }
            return;
        }

        ui.horizontal(|ui| {
            if checkbox(ui, t.done).clicked() {
                action = Some(Action::Toggle(t.id));
            }
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon_button(ui, "✕", "Borrar", theme::RED).clicked() {
                    action = Some(Action::Delete(t.id));
                }
                let mut start_edit = icon_button(ui, "✎", "Editar", theme::TEXT).clicked();
                ui.add_space(6.0);
                if let Some(d) = t.due {
                    let overdue = !t.done && d < today;
                    let (fg, bg) = if overdue {
                        (theme::RED, theme::RED_SOFT)
                    } else if !t.done && d == today {
                        (theme::RED_DARK, theme::RED_SOFT)
                    } else {
                        (theme::MUTED, theme::SUBTLE)
                    };
                    pill(ui, &dates::short_label(d), fg, bg, None);
                }
                if !t.subject.trim().is_empty() {
                    pill(ui, t.subject.trim(), theme::TEXT, theme::SUBTLE, Some(colors.get(&t.subject)));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let mut text = RichText::new(&t.text).size(15.5);
                    if t.done {
                        text = text.strikethrough().color(theme::MUTED);
                    }
                    let r = ui.add(egui::Label::new(text).wrap().sense(Sense::click()));
                    if r.double_clicked() {
                        start_edit = true;
                    }
                    r.on_hover_text("Doble clic para editar");
                });
                if start_edit {
                    *editing = Some(Editing {
                        id: t.id,
                        text: t.text.clone(),
                        subject: t.subject.clone(),
                        due: t.due,
                        focus: true,
                    });
                }
            });
        });
    });
    ui.add_space(2.0);
    action
}
