//! Vista de mapas mentales: lienzo con pan/zoom, nodos posicionados por su
//! centro y aristas como curvas Bézier de centro a centro, dibujadas debajo.
//!
//! Atajos: Tab = hijo, Intro = hermano, F2/doble clic = editar, Supr = borrar
//! rama, flechas = moverse por el árbol, Ctrl+Z / Ctrl+Y = deshacer / rehacer.
//! Un nodo nuevo que se deja vacío se descarta.
//!
//! Notas sueltas: tarjetas de texto largo que no cuelgan de ningún nodo. Se crean
//! con "+ Nota", con doble clic en el fondo o con clic derecho en el fondo. En la
//! nota, Intro hace salto de línea; Esc, Ctrl+Intro o clic fuera terminan.

use crate::model::{Data, MindMap, NOTE_WIDTH, Node, Note};
use crate::theme;
use eframe::egui::{
    self, epaint::CubicBezierShape, Align, Align2, Color32, Frame, Id, Key, Layout,
    Margin, Modifiers, PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextEdit, Vec2, pos2, vec2,
};
use std::collections::HashMap;

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 3.0;
const WRAP: f32 = 240.0;
const UNDO_LIMIT: usize = 100;
const NOTE_MIN_W: f32 = 160.0;
const NOTE_MAX_W: f32 = 900.0;
const NOTE_FONT: f32 = 14.0;
const NOTE_PAD: Vec2 = vec2(16.0, 12.0);

#[derive(Default)]
pub struct MapUi {
    selected: Option<u64>,
    editing: Option<EditState>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// Mapa al que pertenecen la selección y el historial.
    current: Option<u64>,
    /// Tab llega aquí desde `App::raw_input_hook` (egui lo usaría para mover el foco).
    pub tab_pressed: bool,
    confirm_delete: bool,
    fit_request: bool,
    /// Nodo que hay que traer a la vista (recién creado o elegido con el teclado).
    reveal: Option<u64>,
    /// Botón "+ Nota": se crea en el centro de la vista cuando se conoce el lienzo.
    new_note: bool,
    /// Dónde se abrió el menú del fondo (coordenadas del mundo).
    menu_pos: Option<Pos2>,
}

/// Lo que se edita en línea: un nodo o una nota (los ids no se repiten entre ambos).
struct EditState {
    id: u64,
    original: String,
    is_new: bool,
    focus: bool,
    note: bool,
}

/// Instantánea para deshacer/rehacer.
#[derive(Clone)]
struct Snap {
    nodes: Vec<Node>,
    notes: Vec<Note>,
}

impl Snap {
    fn of(map: &MindMap) -> Self {
        Snap { nodes: map.nodes.clone(), notes: map.notes.clone() }
    }

    /// Pone la instantánea en el mapa y devuelve lo que había.
    fn swap_into(self, map: &mut MindMap) -> Snap {
        Snap {
            nodes: std::mem::replace(&mut map.nodes, self.nodes),
            notes: std::mem::replace(&mut map.notes, self.notes),
        }
    }
}

/// Lo que ocurre durante el frame; se aplica después de dibujar.
enum Ev {
    Select(u64),
    Deselect,
    Edit(u64),
    DragStart,
    Drag(u64, Vec2),
    AddChild(u64),
    AddSibling(u64),
    Delete(u64),
    Color(u64, Option<usize>),
    /// Nota nueva con su esquina superior izquierda aquí (coordenadas del mundo).
    AddNote(Pos2),
    /// Cambia el ancho de una nota.
    Resize(u64, f32),
}

impl MapUi {
    /// Abre un mapa recién creado con el raíz en edición.
    pub fn open_new(&mut self, map_id: u64, root_id: u64, original: &str) {
        self.reset(map_id);
        self.selected = Some(root_id);
        self.editing = Some(EditState { id: root_id, original: original.into(), is_new: false, focus: true, note: false });
    }

    /// Hay un texto a medio escribir en el mapa.
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// La sincronización ha cambiado los datos. El historial guarda mapas enteros, así
    /// que deshacer borraría lo recién llegado: se vacía si el mapa abierto ha cambiado.
    pub fn synced(&mut self, before: Option<&MindMap>, now: Option<&MindMap>) {
        let content = |m: Option<&MindMap>| m.and_then(|m| serde_json::to_value((&m.nodes, &m.notes)).ok());
        if content(before) == content(now) {
            return;
        }
        self.undo.clear();
        self.redo.clear();
        let exists = |id: u64| now.is_some_and(|m| m.node(id).is_some() || m.note(id).is_some());
        self.selected = self.selected.filter(|id| exists(*id));
        self.editing = self.editing.take().filter(|e| exists(e.id));
    }

    fn reset(&mut self, map_id: u64) {
        *self = MapUi { current: Some(map_id), ..Default::default() };
    }

    fn snapshot(&mut self, map: &MindMap) {
        self.undo.push(Snap::of(map));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
}

/// Estimación del ancho de un nodo (en coordenadas del mundo) para colocar hijos.
fn est_width(n: &Node) -> f32 {
    (n.text.chars().count() as f32 * 8.5 + 34.0).clamp(80.0, WRAP + 34.0)
}

fn new_child_pos(map: &MindMap, parent: &Node) -> (f32, f32) {
    let root = map.root();
    let kids: Vec<&Node> = map.children(parent.id).collect();
    let side = if parent.parent.is_none() {
        let right = kids.iter().filter(|k| k.x >= root.x).count();
        if right <= kids.len() - right { 1.0 } else { -1.0 }
    } else if parent.x >= root.x {
        1.0
    } else {
        -1.0
    };
    let x = parent.x + side * (est_width(parent) / 2.0 + 140.0);
    let same_side: Vec<&&Node> = kids.iter().filter(|k| (k.x - parent.x).signum() == side).collect();
    let y = match same_side.iter().map(|k| k.y).fold(None, |m: Option<f32>, y| Some(m.map_or(y, |m| m.max(y)))) {
        Some(max_y) => max_y + 56.0,
        None => parent.y,
    };
    (x, y)
}

fn add_child(data: &mut Data, map_id: u64, parent_id: u64) -> Option<u64> {
    let id = data.new_id();
    let map = data.map_mut(map_id)?;
    let parent = map.node(parent_id)?.clone();
    let (x, y) = new_child_pos(map, &parent);
    map.nodes.push(Node { id, parent: Some(parent_id), text: String::new(), x, y, color: None });
    Some(id)
}

fn add_sibling(data: &mut Data, map_id: u64, of: u64) -> Option<u64> {
    let map = data.map(map_id)?;
    let node = map.node(of)?;
    let Some(parent_id) = node.parent else {
        return add_child(data, map_id, of);
    };
    // Debajo del último hermano que esté en la misma columna.
    let (nx, ny) = (node.x, node.y);
    let max_y = map
        .children(parent_id)
        .filter(|s| (s.x - nx).abs() < 60.0)
        .map(|s| s.y)
        .fold(ny, f32::max);
    let id = data.new_id();
    let map = data.map_mut(map_id)?;
    map.nodes.push(Node { id, parent: Some(parent_id), text: String::new(), x: nx, y: max_y + 56.0, color: None });
    Some(id)
}

/// Termina la edición en curso. Un nodo nuevo vacío se descarta.
fn commit_edit(st: &mut MapUi, map: &mut MindMap) {
    let Some(ed) = st.editing.take() else { return };
    if ed.note {
        return commit_note(st, map, ed);
    }
    let is_root = map.node(ed.id).is_some_and(|n| n.parent.is_none());
    let Some(node) = map.node_mut(ed.id) else { return };
    let text = node.text.trim().to_string();
    if text.is_empty() {
        if ed.is_new && !is_root {
            map.remove_subtree(ed.id);
            st.undo.pop(); // la instantánea de su creación ya no sirve
            st.selected = map.node(ed.id).map(|n| n.id).or(st.selected.filter(|s| *s != ed.id));
        } else {
            node.text = ed.original;
        }
        return;
    }
    node.text = text;
    if !ed.is_new && node.text != ed.original {
        let mut before = map.nodes.clone();
        if let Some(n) = before.iter_mut().find(|n| n.id == ed.id) {
            n.text = ed.original.clone();
        }
        st.undo.push(Snap { nodes: before, notes: map.notes.clone() });
        st.redo.clear();
    }
}

/// Como `commit_edit`, para notas. Una nota nueva vacía se descarta; vaciar una
/// existente la deja como estaba (para borrarla está Supr).
fn commit_note(st: &mut MapUi, map: &mut MindMap, ed: EditState) {
    let Some(note) = map.note_mut(ed.id) else { return };
    let text = note.text.trim().to_string();
    if text.is_empty() {
        if ed.is_new {
            map.notes.retain(|n| n.id != ed.id);
            st.undo.pop(); // la instantánea de su creación ya no sirve
            st.selected = None;
        } else {
            note.text = ed.original;
        }
        return;
    }
    note.text = text;
    if !ed.is_new && note.text != ed.original {
        let mut before = map.notes.clone();
        if let Some(n) = before.iter_mut().find(|n| n.id == ed.id) {
            n.text = ed.original.clone();
        }
        st.undo.push(Snap { nodes: map.nodes.clone(), notes: before });
        st.redo.clear();
    }
}

fn cancel_edit(st: &mut MapUi, map: &mut MindMap) {
    let Some(ed) = st.editing.take() else { return };
    if ed.note {
        return commit_note(st, map, ed);
    }
    if ed.is_new && map.node(ed.id).is_some_and(|n| n.parent.is_some()) {
        let parent = map.node(ed.id).and_then(|n| n.parent);
        map.remove_subtree(ed.id);
        st.undo.pop();
        st.selected = parent;
    } else if let Some(n) = map.node_mut(ed.id) {
        n.text = ed.original;
    }
}

struct Laid {
    id: u64,
    rect: Rect,
    galley: std::sync::Arc<egui::Galley>,
    font: egui::FontId,
    fill: Color32,
    stroke: Stroke,
    text_color: Color32,
    radius: u8,
    pad: Vec2,
}

struct NoteLaid {
    id: u64,
    rect: Rect,
    galley: std::sync::Arc<egui::Galley>,
}

/// Dibuja la vista. Devuelve `true` si hay cambios que guardar.
pub fn show(ui: &mut egui::Ui, data: &mut Data, st: &mut MapUi) -> bool {
    let Some(map_id) = data.active_map.filter(|id| data.map(*id).is_some()) else {
        return empty_state(ui, data, st);
    };
    if st.current != Some(map_id) {
        st.reset(map_id);
    }
    let mut changed = false;

    // ---- Barra de herramientas
    let mut evs: Vec<Ev> = Vec::new();
    let mut zoom_to: Option<f32> = None;
    let mut history: Option<bool> = None; // Some(true) = deshacer, Some(false) = rehacer
    {
        let map = data.map(map_id).unwrap();
        let sel_node = st.selected.and_then(|id| map.node(id));
        let sel_note = st.selected.is_some_and(|id| map.note(id).is_some());
        Frame::new().inner_margin(Margin { left: 24, right: 20, top: 14, bottom: 10 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let title = egui::Label::new(RichText::new(map.title()).font(theme::font_bold(24.0))).truncate();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let del = egui::Button::new(RichText::new("Eliminar mapa").color(theme::RED).size(13.5)).frame(false);
                    if ui.add(del).clicked() {
                        st.confirm_delete = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(title));
                });
            });
            ui.add_space(2.0);
            // Zoom, deshacer y rehacer: a la derecha o, si no caben, en una segunda fila.
            let narrow = ui.available_width() < 740.0;
            let mut view_controls = |ui: &mut egui::Ui| {
                if ui.button("Centrar").on_hover_text("Ajustar el mapa a la ventana").clicked() {
                    st.fit_request = true;
                }
                if ui.small_button("+").on_hover_text("Acercar").clicked() {
                    zoom_to = Some(map.zoom * 1.2);
                }
                ui.label(RichText::new(format!("{:.0}%", map.zoom * 100.0)).color(theme::MUTED));
                if ui.small_button("−").on_hover_text("Alejar").clicked() {
                    zoom_to = Some(map.zoom / 1.2);
                }
                ui.add_space(10.0);
                ui.add_enabled_ui(!st.redo.is_empty(), |ui| {
                    if ui.small_button("↷").on_hover_text("Rehacer (Ctrl+Y)").clicked() {
                        history = Some(false);
                    }
                });
                ui.add_enabled_ui(!st.undo.is_empty(), |ui| {
                    if ui.small_button("↶").on_hover_text("Deshacer (Ctrl+Z)").clicked() {
                        history = Some(true);
                    }
                });
            };
            ui.horizontal(|ui| {
                let has_sel = sel_node.is_some();
                let sel = st.selected.unwrap_or(0);
                if ui.add_enabled(has_sel, egui::Button::new("+ Hijo")).on_hover_text("Tab").clicked() {
                    evs.push(Ev::AddChild(sel));
                }
                if ui.add_enabled(has_sel, egui::Button::new("+ Hermano")).on_hover_text("Intro").clicked() {
                    evs.push(Ev::AddSibling(sel));
                }
                let can_del = sel_node.is_some_and(|n| n.parent.is_some()) || sel_note;
                let del_label = if sel_note { "Borrar nota" } else { "Borrar rama" };
                if ui.add_enabled(can_del, egui::Button::new(del_label)).on_hover_text("Supr").clicked() {
                    evs.push(Ev::Delete(sel));
                }
                ui.add_enabled_ui(has_sel, |ui| {
                    let btn = ui.button("Color  ▾").on_hover_text("Color de la rama");
                    if let Some(n) = sel_node {
                        egui::Popup::menu(&btn).show(|ui| {
                            ui.horizontal(|ui| color_swatches(ui, n, &mut evs));
                        });
                    }
                });
                ui.add_space(10.0);
                let note_btn = ui.button("+ Nota").on_hover_text("Nota suelta para explicar algo (también con doble clic en el fondo)");
                if note_btn.clicked() {
                    st.new_note = true;
                }
                if !narrow {
                    ui.with_layout(Layout::right_to_left(Align::Center), &mut view_controls);
                }
            });
            if narrow {
                ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), &mut view_controls));
            }
        });
    }

    match history {
        Some(true) => undo(st, data, map_id),
        Some(false) => redo(st, data, map_id),
        None => {}
    }
    changed |= history.is_some();

    // ---- Lienzo
    let (canvas, bg) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let painter = ui.painter_at(canvas);
    painter.rect_filled(canvas, 0, theme::BG);
    painter.line_segment([canvas.left_top(), canvas.right_top()], Stroke::new(1.0, theme::BORDER));

    // Pan y zoom
    {
        let map = data.map_mut(map_id).unwrap();
        if bg.dragged_by(PointerButton::Primary) || bg.dragged_by(PointerButton::Middle) {
            map.pan[0] += bg.drag_delta().x;
            map.pan[1] += bg.drag_delta().y;
            changed = true;
        }
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| canvas.contains(*p));
        let mut factor = 1.0;
        if let Some(_) = hover {
            let (scroll, z) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            factor = z * (scroll * 0.0015).exp();
        }
        if let Some(z) = zoom_to {
            factor = z / map.zoom;
        }
        if (factor - 1.0).abs() > 1e-4 {
            let anchor = hover.filter(|_| zoom_to.is_none()).unwrap_or(canvas.center());
            let new_zoom = (map.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
            let origin = canvas.center() + Vec2::from(map.pan);
            let world = (anchor - origin) / map.zoom;
            let new_origin = anchor - world * new_zoom;
            map.pan = (new_origin - canvas.center()).into();
            map.zoom = new_zoom;
            changed = true;
        }
        if st.fit_request {
            st.fit_request = false;
            fit(map, canvas);
            changed = true;
        }
    }

    let map = data.map(map_id).unwrap();
    let zoom = map.zoom;
    let origin = canvas.center() + Vec2::from(map.pan);
    let to_screen = |x: f32, y: f32| origin + vec2(x, y) * zoom;
    let to_world = |p: Pos2| ((p - origin) / zoom).to_pos2();

    if bg.double_clicked() {
        if let Some(p) = bg.interact_pointer_pos() {
            let w = to_world(p);
            evs.push(Ev::AddNote(pos2(w.x - 20.0, w.y - 20.0)));
        }
    }
    if bg.secondary_clicked() {
        st.menu_pos = bg.interact_pointer_pos().map(to_world);
    }
    bg.context_menu(|ui| {
        if ui.button("Añadir nota aquí").clicked() {
            if let Some(p) = st.menu_pos {
                evs.push(Ev::AddNote(p));
            }
        }
        if ui.button("Centrar el mapa").clicked() {
            st.fit_request = true;
        }
    });

    // Rejilla de puntos
    let step = 28.0 * zoom;
    if step >= 9.0 {
        let dot = theme::BORDER_STRONG.gamma_multiply(0.6);
        let start_x = canvas.left() + (origin.x - canvas.left()).rem_euclid(step);
        let start_y = canvas.top() + (origin.y - canvas.top()).rem_euclid(step);
        let mut y = start_y;
        while y < canvas.bottom() {
            let mut x = start_x;
            while x < canvas.right() {
                painter.circle_filled(pos2(x, y), 1.0, dot);
                x += step;
            }
            y += step;
        }
    }

    // Profundidad y color de rama de cada nodo.
    let by_id: HashMap<u64, &Node> = map.nodes.iter().map(|n| (n.id, n)).collect();
    let info = |n: &Node| -> (usize, Color32) {
        let mut depth = 0;
        let mut color = n.color.map(|c| theme::NODE_COLORS[c % theme::NODE_COLORS.len()]);
        let mut cur = n.parent.and_then(|p| by_id.get(&p));
        while let Some(p) = cur {
            depth += 1;
            if color.is_none() {
                color = p.color.map(|c| theme::NODE_COLORS[c % theme::NODE_COLORS.len()]);
            }
            cur = p.parent.and_then(|pp| by_id.get(&pp));
        }
        (depth, color.unwrap_or(theme::RED))
    };

    // Medidas de cada nodo
    let laid: Vec<Laid> = map
        .nodes
        .iter()
        .map(|n| {
            let (depth, color) = info(n);
            let (size, bold, pad, radius) = match depth {
                0 => (20.0, true, vec2(22.0, 13.0), 14),
                1 => (16.0, true, vec2(16.0, 9.0), 10),
                _ => (14.5, false, vec2(13.0, 7.0), 8),
            };
            let font = if bold { theme::font_bold(size * zoom) } else { theme::font(size * zoom) };
            let (fill, stroke, text_color) = match depth {
                0 => (color, Stroke::NONE, Color32::WHITE),
                1 => (theme::PAPER, Stroke::new(2.0 * zoom, color), theme::TEXT),
                _ => (theme::PAPER, Stroke::new(1.2 * zoom, color.gamma_multiply(0.55)), theme::TEXT),
            };
            let shown = if n.text.is_empty() { " ".to_string() } else { n.text.clone() };
            let galley = painter.layout(shown, font.clone(), text_color, WRAP * zoom);
            let pad = pad * zoom;
            let size = vec2((galley.size().x + pad.x * 2.0).max(64.0 * zoom), galley.size().y + pad.y * 2.0);
            Laid {
                id: n.id,
                rect: Rect::from_center_size(to_screen(n.x, n.y), size),
                galley,
                font,
                fill,
                stroke,
                text_color,
                radius: (radius as f32 * zoom).round().clamp(2.0, 255.0) as u8,
                pad,
            }
        })
        .collect();
    let note_font = theme::font(NOTE_FONT * zoom);
    let note_pad = NOTE_PAD * zoom;
    let notes_laid: Vec<NoteLaid> = map
        .notes
        .iter()
        .map(|n| {
            let w = n.w * zoom;
            let shown = if n.text.is_empty() { " ".to_string() } else { n.text.clone() };
            let galley = painter.layout(shown, note_font.clone(), theme::TEXT, w - note_pad.x * 2.0);
            let h = (galley.size().y + note_pad.y * 2.0).max(52.0 * zoom);
            NoteLaid { id: n.id, rect: Rect::from_min_size(to_screen(n.x, n.y), vec2(w, h)), galley }
        })
        .collect();
    let mut rect_of: HashMap<u64, Rect> = laid.iter().map(|l| (l.id, l.rect)).collect();
    rect_of.extend(notes_laid.iter().map(|n| (n.id, n.rect)));

    // "+ Nota": en el hueco libre más cercano al centro de la vista.
    if std::mem::take(&mut st.new_note) {
        let size = vec2(NOTE_WIDTH, 90.0) * zoom;
        let free = |c: Pos2| {
            let r = Rect::from_center_size(c, size);
            canvas.shrink(16.0).contains_rect(r) && rect_of.values().all(|o| !o.expand(18.0).intersects(r))
        };
        let step = 30.0;
        let spot = (0..24)
            .flat_map(|ring| {
                let d = ring as f32 * step;
                (0..(ring * 8).max(1)).map(move |k| {
                    let a = k as f32 / (ring * 8).max(1) as f32 * std::f32::consts::TAU;
                    vec2(a.cos(), a.sin()) * d
                })
            })
            .map(|off| canvas.center() + off)
            .find(|c| free(*c))
            .unwrap_or(canvas.center());
        evs.push(Ev::AddNote(to_world(spot - size / 2.0)));
    }

    // Si el nodo a revelar queda fuera, se mueve la vista (se nota en el frame siguiente).
    let mut reveal_shift = Vec2::ZERO;
    if let Some(r) = st.reveal.take().and_then(|id| rect_of.get(&id)) {
        let safe = canvas.shrink(50.0);
        if r.left() < safe.left() {
            reveal_shift.x = safe.left() - r.left();
        } else if r.right() > safe.right() {
            reveal_shift.x = safe.right() - r.right();
        }
        if r.top() < safe.top() {
            reveal_shift.y = safe.top() - r.top();
        } else if r.bottom() > safe.bottom() {
            reveal_shift.y = safe.bottom() - r.bottom();
        }
    }

    // Aristas (debajo de los nodos)
    for n in &map.nodes {
        let Some(pid) = n.parent else { continue };
        let (Some(a), Some(b)) = (rect_of.get(&pid), rect_of.get(&n.id)) else { continue };
        let (depth, color) = info(n);
        let (a, b) = (a.center(), b.center());
        let dx = (b.x - a.x) * 0.5;
        let width = if depth == 1 { 2.6 } else { 1.6 } * zoom;
        let col = if depth == 1 { color } else { color.gamma_multiply(0.6) };
        painter.add(CubicBezierShape::from_points_stroke(
            [a, pos2(a.x + dx, a.y), pos2(b.x - dx, b.y), b],
            false,
            Color32::TRANSPARENT,
            Stroke::new(width, col),
        ));
    }

    let editing_id = st.editing.as_ref().map(|e| e.id);

    // Notas sueltas (debajo de los nodos)
    for nl in &notes_laid {
        let r = nl.rect;
        let radius = (8.0 * zoom).round().clamp(2.0, 255.0) as u8;
        let selected = st.selected == Some(nl.id);
        painter.rect_filled(r.translate(vec2(0.0, 2.0 * zoom)), radius, Color32::from_black_alpha(14));
        painter.rect(r, radius, theme::PAPER, Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
        // Franja roja a la izquierda: la misma forma recortada, para que siga las esquinas.
        let strip = Rect::from_min_max(r.left_top(), pos2(r.left() + 4.0 * zoom.max(0.75), r.bottom()));
        painter.with_clip_rect(strip).rect_filled(r, radius, theme::RED);
        if selected {
            painter.rect_stroke(
                r.expand(4.0 * zoom.max(0.6)),
                radius.saturating_add(4),
                Stroke::new(2.0, theme::RED.gamma_multiply(0.7)),
                StrokeKind::Outside,
            );
        }
        if editing_id == Some(nl.id) {
            continue;
        }
        painter.galley(r.min + note_pad, nl.galley.clone(), theme::TEXT);

        let resp = ui
            .interact(r.intersect(canvas), Id::unique(("nota", map_id, nl.id)), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Grab);
        if resp.clicked() || resp.drag_started() {
            evs.push(Ev::Select(nl.id));
        }
        if resp.double_clicked() {
            evs.push(Ev::Edit(nl.id));
        }
        if resp.drag_started_by(PointerButton::Primary) {
            evs.push(Ev::DragStart);
        }
        if resp.dragged_by(PointerButton::Primary) {
            evs.push(Ev::Drag(nl.id, resp.drag_delta() / zoom));
        }
        resp.context_menu(|ui| {
            evs.push(Ev::Select(nl.id));
            if ui.button("Editar nota          F2").clicked() {
                evs.push(Ev::Edit(nl.id));
            }
            ui.separator();
            if ui.button(RichText::new("Borrar nota        Supr").color(theme::RED)).clicked() {
                evs.push(Ev::Delete(nl.id));
            }
        });

        // Asa para cambiar el ancho, en la esquina inferior derecha.
        let grip = Rect::from_min_size(r.right_bottom() - vec2(16.0, 16.0), vec2(16.0, 16.0));
        let gr = ui
            .interact(grip.intersect(canvas), Id::unique(("nota-ancho", map_id, nl.id)), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if gr.drag_started() {
            evs.push(Ev::Select(nl.id));
            evs.push(Ev::DragStart);
        }
        if gr.dragged() {
            evs.push(Ev::Resize(nl.id, gr.drag_delta().x / zoom));
        }
        if selected || resp.hovered() || gr.hovered() || gr.dragged() {
            let c = if gr.hovered() || gr.dragged() { theme::RED } else { theme::BORDER_STRONG };
            let corner = r.right_bottom() - vec2(5.0, 5.0);
            for d in [5.0, 9.0] {
                painter.line_segment([corner - vec2(d, 0.0), corner - vec2(0.0, d)], Stroke::new(1.3, c));
            }
        }
    }

    // Nodos
    for l in &laid {
        let shadow = l.rect.translate(vec2(0.0, 2.0 * zoom));
        painter.rect_filled(shadow, l.radius, Color32::from_black_alpha(14));
        painter.rect(l.rect, l.radius, l.fill, l.stroke, StrokeKind::Inside);
        if st.selected == Some(l.id) {
            painter.rect_stroke(
                l.rect.expand(4.0 * zoom.max(0.6)),
                l.radius.saturating_add(4),
                Stroke::new(2.0, theme::RED.gamma_multiply(0.7)),
                StrokeKind::Outside,
            );
        }
        if editing_id != Some(l.id) {
            let pos = l.rect.center() - l.galley.size() / 2.0;
            painter.galley(pos, l.galley.clone(), l.text_color);
        }

        if editing_id == Some(l.id) {
            continue;
        }
        let resp = ui
            .interact(l.rect.intersect(canvas), Id::unique(("nodo", map_id, l.id)), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Grab);
        if resp.clicked() || resp.drag_started() {
            evs.push(Ev::Select(l.id));
        }
        if resp.double_clicked() {
            evs.push(Ev::Edit(l.id));
        }
        if resp.drag_started_by(PointerButton::Primary) {
            evs.push(Ev::DragStart);
        }
        if resp.dragged_by(PointerButton::Primary) {
            evs.push(Ev::Drag(l.id, resp.drag_delta() / zoom));
        }
        let is_root = by_id.get(&l.id).is_some_and(|n| n.parent.is_none());
        resp.context_menu(|ui| {
            evs.push(Ev::Select(l.id));
            if ui.button("Añadir hijo        Tab").clicked() {
                evs.push(Ev::AddChild(l.id));
            }
            if ui.button("Añadir hermano  Intro").clicked() {
                evs.push(Ev::AddSibling(l.id));
            }
            if ui.button("Editar texto        F2").clicked() {
                evs.push(Ev::Edit(l.id));
            }
            if !is_root {
                ui.separator();
                if ui.button(RichText::new("Borrar rama        Supr").color(theme::RED)).clicked() {
                    evs.push(Ev::Delete(l.id));
                }
            }
        });
    }

    if map.nodes.len() == 1 && st.editing.is_none() {
        let r = laid[0].rect;
        painter.text(
            r.center_bottom() + vec2(0.0, 18.0),
            Align2::CENTER_TOP,
            "Selecciona la idea central y pulsa Tab para añadir ramas",
            theme::font(13.5),
            theme::MUTED,
        );
    }
    let hint = "Tab hijo · Intro hermano · F2 editar · Supr borrar · Ctrl+Z deshacer · doble clic en el fondo: nota · rueda zoom · arrastra el fondo para moverte";
    painter.text(
        canvas.left_bottom() + vec2(16.0, -12.0),
        Align2::LEFT_BOTTOM,
        theme::truncate(&painter, hint, theme::font(12.0), canvas.width() - 32.0),
        theme::font(12.0),
        theme::MUTED,
    );

    // ---- Edición de texto en el propio nodo
    let tab = std::mem::take(&mut st.tab_pressed);
    let editing_note = st.editing.as_ref().is_some_and(|e| e.note);
    if let Some(ed_id) = editing_id.filter(|_| editing_note) {
        // Texto largo: Intro hace salto de línea; Esc o Ctrl+Intro terminan.
        let nl = notes_laid.iter().find(|n| n.id == ed_id);
        let map = data.map_mut(map_id).unwrap();
        match (nl, map.note(ed_id).is_some()) {
            (Some(nl), true) => {
                let done = ui.input_mut(|i| {
                    i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::COMMAND, Key::Enter)
                });
                let te_id = Id::unique(("editar-nota", map_id, ed_id));
                let inner = nl.rect.shrink2(note_pad);
                let note = map.note_mut(ed_id).unwrap();
                let resp = ui.put(
                    inner,
                    TextEdit::multiline(&mut note.text)
                        .id(te_id)
                        .font(note_font.clone())
                        .text_color(theme::TEXT)
                        .hint_text("Escribe tu nota…")
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_rows(1)
                        .desired_width(inner.width()),
                );
                let ed = st.editing.as_mut().unwrap();
                if ed.focus {
                    ed.focus = false;
                    resp.request_focus();
                    // Cursor al final (no se selecciona todo, para no borrar un texto largo sin querer).
                    if let Some(mut s) = TextEdit::load_state(ui.ctx(), te_id) {
                        let end = egui::text::CCursor::new(note.text.chars().count());
                        s.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                        s.store(ui.ctx(), te_id);
                    }
                }
                if done || resp.lost_focus() {
                    commit_edit(st, map);
                    changed = true;
                } else if resp.changed() {
                    changed = true;
                }
            }
            _ => st.editing = None,
        }
    } else if let Some(ed_id) = editing_id {
        let l = laid.iter().find(|l| l.id == ed_id);
        let map = data.map_mut(map_id).unwrap();
        match (l, map.node(ed_id).is_some()) {
            (Some(l), true) => {
                let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                let escape = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                let te_id = Id::unique(("editar-nodo", map_id, ed_id));
                let inner = l.rect.shrink2(l.pad);
                let node = map.node_mut(ed_id).unwrap();
                let resp = ui.put(
                    inner.expand2(vec2(2.0, 0.0)),
                    TextEdit::multiline(&mut node.text)
                        .id(te_id)
                        .font(l.font.clone())
                        .text_color(l.text_color)
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_rows(1)
                        .desired_width(inner.width() + 4.0)
                        .align(Align2::CENTER_TOP),
                );
                let ed = st.editing.as_mut().unwrap();
                if ed.focus {
                    ed.focus = false;
                    resp.request_focus();
                    if let Some(mut s) = TextEdit::load_state(ui.ctx(), te_id) {
                        s.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str(&node.text)));
                        s.store(ui.ctx(), te_id);
                    }
                }
                if escape {
                    cancel_edit(st, map);
                    changed = true;
                } else if enter || tab {
                    commit_edit(st, map);
                    if tab && map.node(ed_id).is_some() {
                        evs.push(Ev::AddChild(ed_id));
                    }
                    changed = true;
                } else if resp.lost_focus() {
                    commit_edit(st, map);
                    changed = true;
                } else if resp.changed() {
                    changed = true;
                }
            }
            _ => st.editing = None,
        }
    } else if !ui.ctx().egui_wants_keyboard_input() {
        // ---- Atajos de teclado
        let map = data.map(map_id).unwrap();
        let (undo_k, redo_k) = ui.input_mut(|i| {
            let u = i.consume_key(Modifiers::COMMAND, Key::Z);
            let r = i.consume_key(Modifiers::COMMAND, Key::Y)
                || i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            (u, r)
        });
        if undo_k {
            undo(st, data, map_id);
            changed = true;
        } else if redo_k {
            redo(st, data, map_id);
            changed = true;
        } else if let Some(sel) = st.selected.filter(|s| map.node(*s).is_some()) {
            let key = |k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
            if tab {
                evs.push(Ev::AddChild(sel));
            } else if key(Key::Enter) {
                evs.push(Ev::AddSibling(sel));
            } else if key(Key::F2) {
                evs.push(Ev::Edit(sel));
            } else if key(Key::Delete) || key(Key::Backspace) {
                evs.push(Ev::Delete(sel));
            } else if key(Key::Escape) {
                evs.push(Ev::Deselect);
            } else if let Some(next) = arrow_nav(ui, map, sel) {
                evs.push(Ev::Select(next));
                st.reveal = Some(next);
            }
        } else if let Some(sel) = st.selected.filter(|s| map.note(*s).is_some()) {
            let key = |k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
            if key(Key::F2) || key(Key::Enter) {
                evs.push(Ev::Edit(sel));
            } else if key(Key::Delete) || key(Key::Backspace) {
                evs.push(Ev::Delete(sel));
            } else if key(Key::Escape) {
                evs.push(Ev::Deselect);
            }
        } else if tab || ui.input(|i| i.key_pressed(Key::Enter)) {
            evs.push(Ev::Select(map.root().id));
        }
    }

    // El doble clic en el fondo crea una nota: no hay que deseleccionarla en el mismo frame.
    if bg.clicked() && !bg.double_clicked() {
        evs.push(Ev::Deselect);
    }

    // ---- Aplicar eventos
    for ev in evs {
        changed |= apply(ev, st, data, map_id);
    }
    if reveal_shift != Vec2::ZERO {
        if let Some(map) = data.map_mut(map_id) {
            map.pan[0] += reveal_shift.x;
            map.pan[1] += reveal_shift.y;
        }
        ui.ctx().request_repaint();
        changed = true;
    }

    // ---- Confirmación de borrado del mapa
    if st.confirm_delete {
        let title = data.map(map_id).map(|m| m.title().to_string()).unwrap_or_default();
        let modal = egui::Modal::new(Id::unique("borrar-mapa")).show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new("¿Eliminar este mapa?").font(theme::font_bold(18.0)));
            ui.add_space(4.0);
            ui.label(format!("Se borrará «{title}» con todos sus nodos. No se puede deshacer."));
            ui.add_space(12.0);
            let mut result = None;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(theme::primary_button("Eliminar")).clicked() {
                    result = Some(true);
                }
                if ui.button("Cancelar").clicked() {
                    result = Some(false);
                }
            });
            result
        });
        let confirmed = modal.inner;
        if modal.should_close() || confirmed.is_some() {
            st.confirm_delete = false;
        }
        if confirmed == Some(true) {
            data.maps.retain(|m| m.id != map_id);
            data.active_map = data.maps.first().map(|m| m.id);
            changed = true;
        }
    }

    changed
}

fn apply(ev: Ev, st: &mut MapUi, data: &mut Data, map_id: u64) -> bool {
    // Cualquier otra acción cierra la edición en curso.
    if !matches!(ev, Ev::DragStart | Ev::Drag(..)) && st.editing.is_some() {
        if let Some(map) = data.map_mut(map_id) {
            commit_edit(st, map);
        }
    }
    match ev {
        Ev::Select(id) => {
            st.selected = Some(id);
            false
        }
        Ev::Deselect => {
            st.selected = None;
            false
        }
        Ev::Edit(id) => {
            let Some(map) = data.map(map_id) else { return false };
            let (original, note) = match (map.node(id), map.note(id)) {
                (Some(n), _) => (n.text.clone(), false),
                (None, Some(n)) => (n.text.clone(), true),
                (None, None) => return false,
            };
            st.selected = Some(id);
            st.editing = Some(EditState { id, original, is_new: false, focus: true, note });
            false
        }
        Ev::DragStart => {
            if let Some(map) = data.map(map_id) {
                let m = map.clone();
                st.snapshot(&m);
            }
            false
        }
        Ev::Drag(id, d) => {
            let Some(map) = data.map_mut(map_id) else { return false };
            if let Some(note) = map.note_mut(id) {
                note.x += d.x;
                note.y += d.y;
                return true;
            }
            let ids = map.subtree(id);
            for n in map.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                n.x += d.x;
                n.y += d.y;
            }
            true
        }
        Ev::AddChild(of) | Ev::AddSibling(of) => {
            let Some(m) = data.map(map_id).cloned() else { return false };
            if m.node(of).is_none() {
                return false;
            }
            st.snapshot(&m);
            let new = if matches!(ev, Ev::AddChild(_)) {
                add_child(data, map_id, of)
            } else {
                add_sibling(data, map_id, of)
            };
            if let Some(id) = new {
                st.selected = Some(id);
                st.reveal = Some(id);
                st.editing = Some(EditState { id, original: String::new(), is_new: true, focus: true, note: false });
            }
            true
        }
        Ev::Delete(id) if data.map(map_id).is_some_and(|m| m.note(id).is_some()) => {
            let map = data.map_mut(map_id).unwrap();
            st.snapshot(map);
            map.notes.retain(|n| n.id != id);
            st.selected = None;
            true
        }
        Ev::Delete(id) => {
            let Some(map) = data.map(map_id).cloned() else { return false };
            let Some(parent) = map.node(id).and_then(|n| n.parent) else { return false };
            st.snapshot(&map);
            let map = data.map_mut(map_id).unwrap();
            map.remove_subtree(id);
            st.selected = Some(parent);
            true
        }
        Ev::Color(id, c) => {
            let Some(map) = data.map(map_id).cloned() else { return false };
            st.snapshot(&map);
            if let Some(n) = data.map_mut(map_id).and_then(|m| m.node_mut(id)) {
                n.color = c;
            }
            true
        }
        Ev::AddNote(mut p) => {
            let id = data.new_id();
            let Some(map) = data.map_mut(map_id) else { return false };
            // Que no quede exactamente encima de otra (p. ej. al pulsar "+ Nota" varias veces).
            while map.notes.iter().any(|n| (n.x - p.x).abs() < 12.0 && (n.y - p.y).abs() < 12.0) {
                p += vec2(24.0, 24.0);
            }
            st.snapshot(map);
            map.notes.push(Note { id, text: String::new(), x: p.x, y: p.y, w: NOTE_WIDTH });
            st.selected = Some(id);
            st.reveal = Some(id);
            st.editing = Some(EditState { id, original: String::new(), is_new: true, focus: true, note: true });
            true
        }
        Ev::Resize(id, dw) => {
            let Some(note) = data.map_mut(map_id).and_then(|m| m.note_mut(id)) else { return false };
            note.w = (note.w + dw).clamp(NOTE_MIN_W, NOTE_MAX_W);
            true
        }
    }
}

fn undo(st: &mut MapUi, data: &mut Data, map_id: u64) {
    if let (Some(prev), Some(map)) = (st.undo.pop(), data.map_mut(map_id)) {
        st.redo.push(prev.swap_into(map));
        st.editing = None;
        st.selected = st.selected.filter(|s| map.node(*s).is_some() || map.note(*s).is_some());
    }
}

fn redo(st: &mut MapUi, data: &mut Data, map_id: u64) {
    if let (Some(next), Some(map)) = (st.redo.pop(), data.map_mut(map_id)) {
        st.undo.push(next.swap_into(map));
        st.editing = None;
        st.selected = st.selected.filter(|s| map.node(*s).is_some() || map.note(*s).is_some());
    }
}

/// Flechas: izquierda/derecha según el lado del árbol, arriba/abajo entre hermanos.
fn arrow_nav(ui: &mut egui::Ui, map: &MindMap, sel: u64) -> Option<u64> {
    let node = map.node(sel)?;
    let root_x = map.root().x;
    let key = |k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
    let outward = |dir: f32| -> Option<u64> {
        // Hacia fuera: el hijo más cercano en ese lado. Hacia dentro: el padre.
        let is_out = node.parent.is_none() || (node.x - root_x).signum() == dir;
        if is_out {
            map.children(sel)
                .filter(|c| (c.x - node.x).signum() == dir)
                .min_by(|a, b| (a.y - node.y).abs().total_cmp(&(b.y - node.y).abs()))
                .map(|c| c.id)
        } else {
            node.parent
        }
    };
    if key(Key::ArrowRight) {
        return outward(1.0);
    }
    if key(Key::ArrowLeft) {
        return outward(-1.0);
    }
    let up = key(Key::ArrowUp);
    let down = key(Key::ArrowDown);
    if !(up || down) {
        return None;
    }
    let parent = node.parent?;
    map.children(parent)
        .filter(|s| s.id != sel && (s.x - root_x).signum() == (node.x - root_x).signum())
        .filter(|s| if up { s.y < node.y } else { s.y > node.y })
        .min_by(|a, b| (a.y - node.y).abs().total_cmp(&(b.y - node.y).abs()))
        .map(|s| s.id)
}

/// Encaja todo el mapa en el lienzo.
fn fit(map: &mut MindMap, canvas: Rect) {
    let mut bb = Rect::NOTHING;
    for n in &map.nodes {
        bb = bb.union(Rect::from_center_size(pos2(n.x, n.y), vec2(est_width(n), 44.0)));
    }
    for n in &map.notes {
        bb = bb.union(Rect::from_min_size(pos2(n.x, n.y), vec2(n.w, est_note_height(n))));
    }
    let margin = 80.0;
    let zoom = ((canvas.width() - margin * 2.0) / bb.width())
        .min((canvas.height() - margin * 2.0) / bb.height())
        .clamp(0.4, 1.0);
    map.zoom = zoom;
    map.pan = (-bb.center().to_vec2() * zoom).into();
}

/// Alto aproximado de una nota (en coordenadas del mundo), para encajar el mapa.
fn est_note_height(n: &Note) -> f32 {
    let per_line = ((n.w - NOTE_PAD.x * 2.0) / 7.5).max(1.0);
    let lines: f32 = n.text.lines().map(|l| (l.chars().count() as f32 / per_line).ceil().max(1.0)).sum();
    (lines.max(1.0) * 19.0 + NOTE_PAD.y * 2.0).max(52.0)
}

fn color_swatches(ui: &mut egui::Ui, n: &Node, evs: &mut Vec<Ev>) {
    ui.spacing_mut().item_spacing.x = 4.0;
    for (i, c) in theme::NODE_COLORS.iter().enumerate() {
        let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
        let p = ui.painter();
        p.circle_filled(r.center(), 7.0, *c);
        if n.color == Some(i) {
            p.circle_stroke(r.center(), 9.5, Stroke::new(1.5, theme::TEXT));
        } else if resp.hovered() {
            p.circle_stroke(r.center(), 9.5, Stroke::new(1.0, theme::BORDER_STRONG));
        }
        if resp.on_hover_text("Color de la rama").clicked() {
            evs.push(Ev::Color(n.id, Some(i)));
        }
    }
    if n.color.is_some() {
        let b = egui::Button::new(RichText::new("Quitar color").size(12.5).color(theme::MUTED)).frame(false);
        if ui.add(b).clicked() {
            evs.push(Ev::Color(n.id, None));
        }
    }
}

fn empty_state(ui: &mut egui::Ui, data: &mut Data, st: &mut MapUi) -> bool {
    let mut created = false;
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.3);
        ui.label(RichText::new("Mapas mentales").font(theme::font_bold(28.0)));
        ui.add_space(4.0);
        ui.label(RichText::new("Organiza un tema alrededor de una idea central.").color(theme::MUTED));
        ui.add_space(16.0);
        if ui.add(theme::primary_button("+  Crear mapa")).clicked() {
            created = true;
        }
    });
    if created {
        new_map(data, st);
    }
    created
}

/// Crea un mapa nuevo, lo abre y pone su idea central en edición.
pub fn new_map(data: &mut Data, st: &mut MapUi) {
    let (map_id, root_id) = data.create_map("Idea central");
    data.active_map = Some(map_id);
    st.open_new(map_id, root_id, "Idea central");
}
