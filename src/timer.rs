//! Pestaña Temporizador, con tres modos independientes (pueden ir a la vez):
//! - **Temporizador**: cuenta atrás que suena al acabar hasta que se para.
//! - **Cronómetro**: con vueltas.
//! - **Pomodoro**: bloques de estudio y descanso alternos (25/10 por defecto).
//!
//! Los tiempos de cuenta atrás y pomodoro se pueden personalizar y guardar
//! (`model::TimerPrefs`). Los relojes en marcha viven en `TimerUi`, no en disco,
//! y siguen corriendo aunque se cambie de pestaña.
//!
//! Los avisos sonoros los da un hilo aparte (`Alarm`) que duerme hasta el momento
//! exacto: así suenan aunque la ventana esté minimizada y egui no repinte.

use crate::model::{Data, TimerPrefs};
use crate::stats::{fmt_min, ring_segment};
use crate::theme;
use crate::todos::card;
use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, pos2, vec2};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Cuentas atrás que siempre aparecen (minutos).
const COUNTDOWN_PRESETS: [u32; 7] = [5, 10, 15, 20, 30, 45, 60];
/// Pomodoro que siempre aparece: [estudio, descanso] en minutos.
const POMODORO_PRESET: [u32; 2] = [25, 10];
/// Color del descanso en el pomodoro (verde azulado de la paleta).
const BREAK_COLOR: Color32 = theme::NODE_COLORS[3];

#[derive(PartialEq, Clone, Copy, Default)]
enum Mode {
    #[default]
    Countdown,
    Stopwatch,
    Pomodoro,
}

/// Reloj que se puede pausar: tiempo acumulado más el tramo en marcha.
#[derive(Default)]
struct Clock {
    acc: Duration,
    since: Option<Instant>,
}

impl Clock {
    fn elapsed(&self) -> Duration {
        self.acc + self.since.map_or(Duration::ZERO, |t| t.elapsed())
    }
    fn running(&self) -> bool {
        self.since.is_some()
    }
    /// Parado y a cero.
    fn idle(&self) -> bool {
        !self.running() && self.acc.is_zero()
    }
    fn start(&mut self) {
        self.since.get_or_insert_with(Instant::now);
    }
    fn pause(&mut self) {
        if let Some(t) = self.since.take() {
            self.acc += t.elapsed();
        }
    }
    fn reset(&mut self) {
        *self = Clock::default();
    }
    /// Pone el reloj en `e` sin cambiar si está en marcha o no.
    fn set(&mut self, e: Duration) {
        self.acc = e;
        if self.since.is_some() {
            self.since = Some(Instant::now());
        }
    }
    /// Instante en que el reloj marcaba cero (para programar los avisos).
    fn anchor(&self) -> Instant {
        let now = Instant::now();
        now.checked_sub(self.elapsed()).unwrap_or(now)
    }
}

pub struct TimerUi {
    mode: Mode,
    countdown: Clock,
    /// Duración de la cuenta atrás en curso (se fija al empezar).
    countdown_total: Duration,
    /// La cuenta atrás terminó y suena hasta que se pare.
    countdown_done: bool,
    countdown_alarm: Alarm,
    stopwatch: Clock,
    /// Tiempo total en cada vuelta.
    laps: Vec<Duration>,
    pomo: Clock,
    /// Minutos [estudio, descanso] del pomodoro en curso (se fijan al empezar).
    pomo_cfg: [u32; 2],
    pomo_alarm: Alarm,
}

impl Default for TimerUi {
    fn default() -> Self {
        TimerUi {
            mode: Mode::default(),
            countdown: Clock::default(),
            countdown_total: Duration::ZERO,
            countdown_done: false,
            countdown_alarm: Alarm::default(),
            stopwatch: Clock::default(),
            laps: Vec::new(),
            pomo: Clock::default(),
            pomo_cfg: POMODORO_PRESET,
            pomo_alarm: Alarm::default(),
        }
    }
}

/// Fase del pomodoro en un momento dado.
struct Phase {
    study: bool,
    /// Número de pomodoro (empieza en 1).
    round: u32,
    elapsed: Duration,
    len: Duration,
    /// Bloques de estudio terminados y minutos de estudio acumulados.
    done: u32,
    study_time: Duration,
}

fn phase_at(e: Duration, [work, brk]: [u32; 2]) -> Phase {
    let (w, b) = (mins(work), mins(brk));
    let cycle = w + b;
    let k = (e.as_millis() / cycle.as_millis()) as u32;
    let pos = e - cycle * k;
    let study = pos < w;
    Phase {
        study,
        round: k + 1,
        elapsed: if study { pos } else { pos - w },
        len: if study { w } else { b },
        done: k + u32::from(!study),
        study_time: w * k + pos.min(w),
    }
}

fn mins(m: u32) -> Duration {
    Duration::from_secs(m as u64 * 60)
}

impl TimerUi {
    /// Se llama en cada frame, esté a la vista o no: detecta el final de la cuenta atrás.
    pub fn tick(&mut self) {
        if self.countdown.running() && self.countdown.elapsed() >= self.countdown_total {
            self.countdown.pause();
            self.countdown.set(self.countdown_total);
            self.countdown_done = true;
        }
    }

    /// Cada cuánto repintar: rápido con el cronómetro a la vista, lento si solo
    /// hay que refrescar el contador de la barra lateral.
    pub fn repaint_after(&self, visible: bool) -> Option<Duration> {
        let any = self.countdown.running() || self.pomo.running() || self.stopwatch.running();
        match (any, visible) {
            (false, _) => None,
            (true, true) if self.mode == Mode::Stopwatch && self.stopwatch.running() => Some(Duration::from_millis(40)),
            (true, true) => Some(Duration::from_millis(200)),
            (true, false) => Some(Duration::from_millis(500)),
        }
    }

    /// Contador para la barra lateral: (texto, urgente).
    pub fn badge(&self) -> Option<(String, bool)> {
        if self.countdown_done {
            return Some(("¡Ya!".into(), true));
        }
        if self.countdown.running() {
            return Some((fmt_clock(self.countdown_total.saturating_sub(self.countdown.elapsed())), false));
        }
        if self.pomo.running() {
            let ph = phase_at(self.pomo.elapsed(), self.pomo_cfg);
            return Some((fmt_clock(ph.len - ph.elapsed), false));
        }
        if self.stopwatch.running() {
            return Some((fmt_clock_down(self.stopwatch.elapsed()), false));
        }
        None
    }
}

// ---------------------------------------------------------------------------
// Formato

/// Cuenta atrás: redondea hacia arriba ("10:00" al empezar, "00:00" al acabar).
fn fmt_clock(d: Duration) -> String {
    let s = d.as_millis().div_ceil(1000) as u64;
    hms(s)
}

/// Tiempo transcurrido: redondea hacia abajo.
fn fmt_clock_down(d: Duration) -> String {
    hms(d.as_secs())
}

fn hms(s: u64) -> String {
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

/// Cronómetro, con décimas: "05:12,3".
fn fmt_stopwatch(d: Duration) -> String {
    format!("{},{}", fmt_clock_down(d), d.subsec_millis() / 100)
}

/// "45 min", "1 h 30 min", "1 min 30 s", "45 s".
fn fmt_secs(s: u32) -> String {
    match (s / 60, s % 60) {
        (m, 0) => fmt_min(m),
        (0, ss) => format!("{ss} s"),
        (m, ss) => format!("{} {ss} s", fmt_min(m)),
    }
}

// ---------------------------------------------------------------------------
// Vista

/// Dibuja la vista. Devuelve `true` si cambió algún dato que haya que guardar.
pub fn show(ui: &mut egui::Ui, data: &mut Data, st: &mut TimerUi) -> bool {
    let mut changed = false;
    let ctx = ui.ctx().clone();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // Columna centrada, como en Estadísticas.
        let avail = ui.available_width() - 16.0;
        let width = avail.min(720.0);
        ui.horizontal_top(|ui| {
            ui.add_space(((avail - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(6.0);
                ui.label(RichText::new("Temporizador").font(theme::font_bold(30.0)));
                ui.label(RichText::new("Cuenta atrás, cronómetro y pomodoros para estudiar.").color(theme::MUTED));
                ui.add_space(14.0);

                ui.horizontal(|ui| {
                    let tabs = [
                        (Mode::Countdown, "Temporizador", st.countdown.running() || st.countdown_done),
                        (Mode::Stopwatch, "Cronómetro", st.stopwatch.running()),
                        (Mode::Pomodoro, "Pomodoro", st.pomo.running()),
                    ];
                    for (mode, label, running) in tabs {
                        // El punto rojo indica que ese reloj está en marcha.
                        if theme::chip(ui, st.mode == mode, label, running.then_some(theme::RED)).clicked() {
                            st.mode = mode;
                        }
                    }
                });
                ui.add_space(10.0);

                match st.mode {
                    Mode::Countdown => changed |= countdown(ui, &ctx, &mut data.timer, st),
                    Mode::Stopwatch => stopwatch(ui, st),
                    Mode::Pomodoro => changed |= pomodoro(ui, &ctx, &mut data.timer, st),
                }
                ui.add_space(30.0);
            });
        });
    });
    changed
}

fn countdown(ui: &mut egui::Ui, ctx: &egui::Context, prefs: &mut TimerPrefs, st: &mut TimerUi) -> bool {
    let idle = st.countdown.idle() && !st.countdown_done;
    let total = if idle { Duration::from_secs(prefs.countdown_secs as u64) } else { st.countdown_total };
    let left = total.saturating_sub(st.countdown.elapsed());

    let mut act = None;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (top, color) = if st.countdown_done {
            ("¡Tiempo!", theme::RED)
        } else if st.countdown.running() {
            ("En marcha", theme::MUTED)
        } else if idle {
            ("Listo", theme::MUTED)
        } else {
            ("En pausa", theme::MUTED)
        };
        let progress = if total.is_zero() { 0.0 } else { left.as_secs_f32() / total.as_secs_f32() };
        let bottom = if idle { String::new() } else { format!("de {}", fmt_secs(total.as_secs() as u32)) };
        dial(ui, progress, theme::RED, (top, color), &fmt_clock(left), &bottom);
        ui.add_space(8.0);
        act = if st.countdown_done {
            buttons(ui, &[("Parar alarma", Act::Dismiss, true), ("Repetir", Act::Restart, false)])
        } else if st.countdown.running() {
            buttons(ui, &[("Pausar", Act::Pause, true), ("Reiniciar", Act::Reset, false)])
        } else if idle {
            buttons(ui, &[("Iniciar", Act::Start, true)])
        } else {
            buttons(ui, &[("Reanudar", Act::Start, true), ("Reiniciar", Act::Reset, false)])
        };
        ui.add_space(4.0);
    });

    match act {
        Some(Act::Start) if !total.is_zero() => {
            st.countdown_total = total;
            st.countdown.start();
            st.countdown_alarm.arm(ctx, Plan::Countdown { end: Instant::now() + total - st.countdown.elapsed() });
        }
        Some(Act::Pause) => {
            st.countdown.pause();
            st.countdown_alarm.cancel();
        }
        Some(Act::Reset | Act::Dismiss) => {
            st.countdown.reset();
            st.countdown_done = false;
            st.countdown_alarm.cancel();
        }
        Some(Act::Restart) => {
            st.countdown.reset();
            st.countdown_done = false;
            st.countdown.start();
            st.countdown_alarm.arm(ctx, Plan::Countdown { end: Instant::now() + total });
        }
        _ => {}
    }

    // Ajustes: solo con el reloj parado y a cero.
    let idle = st.countdown.idle() && !st.countdown_done;
    let mut changed = false;
    ui.add_space(16.0);
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add_enabled_ui(idle, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Duración").font(theme::font_bold(16.0)));
                if !idle {
                    ui.label(RichText::new("· reinicia para cambiarla").color(theme::MUTED).size(13.0));
                }
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let s = prefs.countdown_secs;
                let (mut h, mut m, mut sec) = (s / 3600, s / 60 % 60, s % 60);
                ui.add(egui::DragValue::new(&mut h).range(0..=23).speed(0.1).suffix(" h"));
                ui.add(egui::DragValue::new(&mut m).range(0..=59).speed(0.3).suffix(" min"));
                ui.add(egui::DragValue::new(&mut sec).range(0..=59).speed(0.3).suffix(" s"));
                let ns = h * 3600 + m * 60 + sec;
                if ns != s {
                    prefs.countdown_secs = ns;
                    changed = true;
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for m in COUNTDOWN_PRESETS {
                    if theme::chip(ui, prefs.countdown_secs == m * 60, &fmt_min(m), None).clicked() {
                        prefs.countdown_secs = m * 60;
                        changed = true;
                    }
                }
            });
            let current = prefs.countdown_secs;
            let mut pick = None;
            changed |= saved_presets(
                ui,
                &mut prefs.presets,
                current,
                |s| *s == current,
                |s| fmt_secs(*s),
                |s| COUNTDOWN_PRESETS.iter().any(|m| m * 60 == *s) || *s == 0,
                &mut |s| pick = Some(*s),
            );
            if let Some(s) = pick {
                prefs.countdown_secs = s;
            }
        });
    });
    changed
}

fn stopwatch(ui: &mut egui::Ui, st: &mut TimerUi) {
    let e = st.stopwatch.elapsed();
    let mut act = None;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let top = if st.stopwatch.running() {
            "En marcha"
        } else if st.stopwatch.idle() {
            "Listo"
        } else {
            "En pausa"
        };
        // El anillo da una vuelta por minuto, como la aguja de segundos.
        let progress = (e.as_secs_f32() % 60.0) / 60.0;
        let bottom = if st.laps.is_empty() { String::new() } else { format!("Vuelta {}", st.laps.len() + 1) };
        dial(ui, progress, theme::RED, (top, theme::MUTED), &fmt_stopwatch(e), &bottom);
        ui.add_space(8.0);
        act = if st.stopwatch.running() {
            buttons(ui, &[("Pausar", Act::Pause, true), ("Vuelta", Act::Lap, false)])
        } else if st.stopwatch.idle() {
            buttons(ui, &[("Iniciar", Act::Start, true)])
        } else {
            buttons(ui, &[("Reanudar", Act::Start, true), ("Reiniciar", Act::Reset, false)])
        };
        ui.add_space(4.0);
    });
    match act {
        Some(Act::Start) => st.stopwatch.start(),
        Some(Act::Pause) => st.stopwatch.pause(),
        Some(Act::Reset) => {
            st.stopwatch.reset();
            st.laps.clear();
        }
        Some(Act::Lap) => st.laps.push(e),
        _ => {}
    }

    if st.laps.is_empty() {
        return;
    }
    ui.add_space(16.0);
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Vueltas").font(theme::font_bold(16.0)));
        let w = ui.available_width();
        let row = |ui: &mut egui::Ui, a: &str, b: &str, c: &str, color: Color32, font: FontId| {
            let (r, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
            let p = ui.painter();
            p.text(pos2(r.left() + 4.0, r.center().y), Align2::LEFT_CENTER, a, font.clone(), color);
            p.text(pos2(r.left() + w * 0.62, r.center().y), Align2::RIGHT_CENTER, b, font.clone(), color);
            p.text(pos2(r.right() - 4.0, r.center().y), Align2::RIGHT_CENTER, c, font, color);
        };
        row(ui, "VUELTA", "PARCIAL", "TOTAL", theme::MUTED, theme::font_bold(12.0));
        for (i, t) in st.laps.iter().enumerate().rev() {
            let prev = if i == 0 { Duration::ZERO } else { st.laps[i - 1] };
            row(ui, &format!("{}", i + 1), &fmt_stopwatch(*t - prev), &fmt_stopwatch(*t), theme::TEXT, theme::font(14.5));
        }
    });
}

fn pomodoro(ui: &mut egui::Ui, ctx: &egui::Context, prefs: &mut TimerPrefs, st: &mut TimerUi) -> bool {
    let idle = st.pomo.idle();
    let cfg = if idle { [prefs.work_min.max(1), prefs.break_min.max(1)] } else { st.pomo_cfg };
    let ph = phase_at(st.pomo.elapsed(), cfg);

    let mut act = None;
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let color = if ph.study { theme::RED } else { BREAK_COLOR };
        let phase = if ph.study { "Estudio" } else { "Descanso" };
        let top = match (idle, st.pomo.running()) {
            (true, _) => "Estudio · listo".to_string(),
            (false, true) => format!("{phase} · pomodoro {}", ph.round),
            (false, false) => format!("{phase} · en pausa"),
        };
        let left = ph.len - ph.elapsed;
        let progress = left.as_secs_f32() / ph.len.as_secs_f32();
        let bottom = if idle {
            format!("{} de estudio, {} de descanso", fmt_min(cfg[0]), fmt_min(cfg[1]))
        } else {
            let done = if ph.done == 1 { "1 pomodoro".to_string() } else { format!("{} pomodoros", ph.done) };
            format!("{done} · {} estudiando", fmt_min(ph.study_time.as_secs() as u32 / 60))
        };
        dial(ui, progress, color, (&top, if idle { theme::MUTED } else { color }), &fmt_clock(left), &bottom);
        ui.add_space(8.0);
        act = if st.pomo.running() {
            buttons(ui, &[("Pausar", Act::Pause, true), ("Saltar fase", Act::Skip, false), ("Reiniciar", Act::Reset, false)])
        } else if idle {
            buttons(ui, &[("Iniciar", Act::Start, true)])
        } else {
            buttons(ui, &[("Reanudar", Act::Start, true), ("Saltar fase", Act::Skip, false), ("Reiniciar", Act::Reset, false)])
        };
        ui.add_space(4.0);
    });

    let arm = |st: &mut TimerUi| {
        let [w, b] = st.pomo_cfg;
        st.pomo_alarm.arm(ctx, Plan::Pomodoro { anchor: st.pomo.anchor(), work: mins(w), brk: mins(b) });
    };
    match act {
        Some(Act::Start) => {
            st.pomo_cfg = cfg;
            st.pomo.start();
            arm(st);
        }
        Some(Act::Pause) => {
            st.pomo.pause();
            st.pomo_alarm.cancel();
        }
        Some(Act::Skip) => {
            // Salta al principio de la fase siguiente.
            st.pomo.set(st.pomo.elapsed() - ph.elapsed + ph.len);
            if st.pomo.running() {
                arm(st);
            }
        }
        Some(Act::Reset) => {
            st.pomo.reset();
            st.pomo_alarm.cancel();
        }
        _ => {}
    }

    let idle = st.pomo.idle();
    let mut changed = false;
    ui.add_space(16.0);
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add_enabled_ui(idle, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Tiempos").font(theme::font_bold(16.0)));
                if !idle {
                    ui.label(RichText::new("· reinicia para cambiarlos").color(theme::MUTED).size(13.0));
                }
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Estudio").color(theme::MUTED));
                changed |= ui.add(egui::DragValue::new(&mut prefs.work_min).range(1..=240).speed(0.3).suffix(" min")).changed();
                ui.add_space(10.0);
                ui.label(RichText::new("Descanso").color(theme::MUTED));
                changed |= ui.add(egui::DragValue::new(&mut prefs.break_min).range(1..=120).speed(0.3).suffix(" min")).changed();
            });
            ui.add_space(4.0);
            let current = [prefs.work_min, prefs.break_min];
            ui.horizontal_wrapped(|ui| {
                if theme::chip(ui, current == POMODORO_PRESET, &pomo_label(&POMODORO_PRESET), None).clicked() {
                    [prefs.work_min, prefs.break_min] = POMODORO_PRESET;
                    changed = true;
                }
            });
            let mut pick = None;
            changed |= saved_presets(
                ui,
                &mut prefs.pomodoro_presets,
                current,
                |p| *p == current,
                pomo_label,
                |p| *p == POMODORO_PRESET,
                &mut |p| pick = Some(*p),
            );
            if let Some([w, b]) = pick {
                prefs.work_min = w;
                prefs.break_min = b;
            }
        });
    });
    changed
}

fn pomo_label(p: &[u32; 2]) -> String {
    format!("{} / {} min", p[0], p[1])
}

/// Tiempos guardados por el usuario: una pastilla por tiempo (clic = usarlo,
/// clic derecho = quitarlo) y "+ Guardar" para guardar el tiempo actual.
fn saved_presets<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    saved: &mut Vec<T>,
    current: T,
    selected: impl Fn(&T) -> bool,
    label: impl Fn(&T) -> String,
    builtin: impl Fn(&T) -> bool,
    pick: &mut dyn FnMut(&T),
) -> bool {
    let mut changed = false;
    let mut remove = None;
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Mis tiempos").color(theme::MUTED).size(13.5));
        for (i, p) in saved.iter().enumerate() {
            let r = theme::chip(ui, selected(p), &label(p), Some(theme::RED)).on_hover_text("Clic derecho para quitarlo");
            if r.clicked() {
                pick(p);
                changed = true;
            }
            r.context_menu(|ui| {
                if ui.button("Quitar").clicked() {
                    remove = Some(i);
                }
            });
        }
        let can_save = !builtin(&current) && !saved.contains(&current);
        let save = egui::Button::new(RichText::new("+ Guardar este tiempo").color(theme::MUTED).size(13.5)).frame(false);
        if can_save && ui.add(save).clicked() {
            saved.push(current);
            changed = true;
        } else if saved.is_empty() && !can_save {
            ui.label(RichText::new("pon un tiempo distinto y guárdalo aquí").color(theme::MUTED).size(13.5).italics());
        }
    });
    if let Some(i) = remove {
        saved.remove(i);
        changed = true;
    }
    changed
}

// ---------------------------------------------------------------------------
// Piezas de dibujo

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Start,
    Pause,
    Reset,
    Restart,
    Dismiss,
    Skip,
    Lap,
}

/// Fila de botones centrada; el primero es el principal (rojo). Devuelve el pulsado.
fn buttons(ui: &mut egui::Ui, list: &[(&str, Act, bool)]) -> Option<Act> {
    let size = vec2(132.0, 36.0);
    let gap = ui.spacing().item_spacing.x;
    let total = list.len() as f32 * size.x + (list.len() as f32 - 1.0) * gap;
    let mut out = None;
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
        for &(text, act, primary) in list {
            let b = if primary {
                theme::primary_button(text).min_size(size)
            } else {
                egui::Button::new(RichText::new(text).size(14.5)).min_size(size)
            };
            if ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                out = Some(act);
            }
        }
    });
    out
}

/// Esfera con anillo de progreso (0..1, desde arriba en sentido horario) y el tiempo en grande.
fn dial(ui: &mut egui::Ui, progress: f32, color: Color32, (top, top_color): (&str, Color32), main: &str, bottom: &str) {
    let size = 280.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size), Sense::hover());
    let c = rect.center();
    let ro = size / 2.0 - 6.0;
    let ri = ro - 12.0;
    let p = ui.painter();
    ring_segment(p, c, ri, ro, 0.0, TAU, theme::SUBTLE);
    let progress = progress.clamp(0.0, 1.0);
    if progress > 0.002 {
        let a0 = -PI / 2.0;
        let a1 = a0 + TAU * progress;
        ring_segment(p, c, ri, ro, a0, a1, color);
        // Extremos redondeados.
        let rm = (ri + ro) / 2.0;
        for a in [a0, a1] {
            p.circle_filled(c + vec2(a.cos(), a.sin()) * rm, (ro - ri) / 2.0, color);
        }
    }
    p.text(c - vec2(0.0, 52.0), Align2::CENTER_CENTER, top, theme::font_bold(14.0), top_color);
    clock_text(p, c + vec2(0.0, 2.0), main, theme::font_bold(54.0), theme::TEXT);
    p.text(c + vec2(0.0, 50.0), Align2::CENTER_CENTER, bottom, theme::font(13.5), theme::MUTED);
}

/// Texto de reloj con las cifras en celdas del mismo ancho, para que no baile al cambiar.
fn clock_text(p: &egui::Painter, center: egui::Pos2, text: &str, font: FontId, color: Color32) {
    let width = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), color).size().x;
    let digit = width("0");
    let cells: Vec<(String, f32)> = text
        .chars()
        .map(|ch| {
            let s = ch.to_string();
            let w = if ch.is_ascii_digit() { digit } else { width(&s) };
            (s, w)
        })
        .collect();
    let mut x = center.x - cells.iter().map(|c| c.1).sum::<f32>() / 2.0;
    for (s, w) in cells {
        p.text(pos2(x + w / 2.0, center.y), Align2::CENTER_CENTER, s, font.clone(), color);
        x += w;
    }
}

// ---------------------------------------------------------------------------
// Avisos sonoros en segundo plano

/// Cada vez que se programa o se cancela, sube la generación: un hilo antiguo ve
/// que ya no es la suya y termina sin sonar.
#[derive(Default)]
struct Alarm(Arc<AtomicU64>);

enum Plan {
    /// Suena al llegar a `end` y repite hasta que se pare (o un minuto como mucho).
    Countdown { end: Instant },
    /// Suena en cada cambio entre estudio y descanso.
    Pomodoro { anchor: Instant, work: Duration, brk: Duration },
}

impl Alarm {
    fn cancel(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn arm(&self, ctx: &egui::Context, plan: Plan) {
        let generation = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        let flag = self.0.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let alive = || flag.load(Ordering::SeqCst) == generation;
            // En Linux, además, notificación de escritorio: en Hyprland no hay barra de
            // tareas que parpadee y la ventana puede estar en otro espacio de trabajo.
            let notify = |title: &str, body: &str, sticky: bool| {
                #[cfg(target_os = "linux")]
                crate::linux::notify(title, body, sticky);
                #[cfg(not(target_os = "linux"))]
                let _ = (title, body, sticky);
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
                ctx.request_repaint();
            };
            match plan {
                Plan::Countdown { end } => {
                    if !sleep_until(end, &alive) {
                        return;
                    }
                    notify("¡Tiempo!", "Ha terminado la cuenta atrás.", true);
                    let ring_until = Instant::now() + Duration::from_secs(60);
                    while alive() && Instant::now() < ring_until {
                        sound::play(sound::Tune::Alarm);
                        if !sleep_until(Instant::now() + Duration::from_millis(900), &alive) {
                            break;
                        }
                    }
                }
                Plan::Pomodoro { anchor, work, brk } => loop {
                    let e = Instant::now() - anchor;
                    let cycle = work + brk;
                    let k = (e.as_millis() / cycle.as_millis()) as u32;
                    let pos = e - cycle * k;
                    let (next, to_break) =
                        if pos < work { (anchor + cycle * k + work, true) } else { (anchor + cycle * (k + 1), false) };
                    if !sleep_until(next, &alive) {
                        return;
                    }
                    if to_break {
                        notify("Descanso", &format!("Tienes {} para descansar.", fmt_min(brk.as_secs() as u32 / 60)), false);
                        sound::play(sound::Tune::Break);
                    } else {
                        notify("A estudiar", &format!("Empieza otro bloque de {}.", fmt_min(work.as_secs() as u32 / 60)), false);
                        sound::play(sound::Tune::Study);
                    }
                },
            }
        });
    }
}

/// Duerme hasta `t` en tramos cortos. Devuelve `false` si se canceló antes.
fn sleep_until(t: Instant, alive: &dyn Fn() -> bool) -> bool {
    loop {
        if !alive() {
            return false;
        }
        let now = Instant::now();
        if now >= t {
            return true;
        }
        std::thread::sleep((t - now).min(Duration::from_millis(150)));
    }
}

mod sound {
    //! Sonidos generados al vuelo (WAV en memoria). En Windows los reproduce
    //! `PlaySoundW`; en Linux, el reproductor del sistema (PipeWire, PulseAudio o ALSA).

    #[derive(Clone, Copy)]
    pub enum Tune {
        /// Fin de la cuenta atrás: tres pitidos.
        Alarm,
        /// Empieza el descanso: dos notas que bajan.
        Break,
        /// Vuelve el estudio: tres notas que suben.
        Study,
    }

    const RATE: u32 = 22050;

    /// WAV mono de 16 bits con notas tipo campana (frecuencia, segundos; 0 Hz = silencio).
    fn wav(notes: &[(f32, f32)]) -> Vec<u8> {
        let mut pcm: Vec<i16> = Vec::new();
        for &(f, secs) in notes {
            let n = (secs * RATE as f32) as usize;
            for i in 0..n {
                let t = i as f32 / RATE as f32;
                let v = if f > 0.0 {
                    let attack = (t / 0.008).min(1.0);
                    let release = ((secs - t) / 0.03).clamp(0.0, 1.0);
                    let env = attack * release * (-t * 5.0).exp();
                    let w = std::f32::consts::TAU * f * t;
                    (w.sin() + 0.3 * (2.0 * w).sin()) * env * 0.4
                } else {
                    0.0
                };
                pcm.push((v * i16::MAX as f32) as i16);
            }
        }
        let data_len = (pcm.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&RATE.to_le_bytes());
        out.extend_from_slice(&(RATE * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in pcm {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    fn notes(t: Tune) -> Vec<(f32, f32)> {
        match t {
            Tune::Alarm => vec![(1046.5, 0.16), (0.0, 0.07), (1046.5, 0.16), (0.0, 0.07), (1046.5, 0.3)],
            Tune::Break => vec![(784.0, 0.3), (587.3, 0.55)],
            Tune::Study => vec![(587.3, 0.2), (784.0, 0.2), (987.8, 0.5)],
        }
    }

    /// Reproduce el sonido y espera a que acabe (se llama desde un hilo aparte).
    #[cfg(windows)]
    pub fn play(t: Tune) {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn PlaySoundW(sound: *const u16, module: *mut core::ffi::c_void, flags: u32) -> i32;
        }
        const SND_SYNC: u32 = 0x0000;
        const SND_MEMORY: u32 = 0x0004;
        const SND_NODEFAULT: u32 = 0x0002;
        let bytes = wav(&notes(t));
        // Con SND_MEMORY el primer argumento apunta al WAV entero, no a un nombre.
        unsafe {
            PlaySoundW(bytes.as_ptr().cast(), std::ptr::null_mut(), SND_SYNC | SND_MEMORY | SND_NODEFAULT);
        }
    }

    /// En Linux no hay una API de sonido común, así que se le pasa el WAV a un
    /// programa: el de PipeWire (lo normal en Arch), PulseAudio o ALSA.
    #[cfg(not(windows))]
    pub fn play(t: Tune) {
        use std::process::{Command, Stdio};
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::time::{Duration, Instant};

        // Un archivo por reproducción: la cuenta atrás y el pomodoro pueden sonar a la vez.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, Into::into);
        let file = dir.join(format!("lugh-{}-{}.wav", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));

        let start = Instant::now();
        let played = std::fs::write(&file, wav(&notes(t))).is_ok()
            && [("pw-play", None), ("paplay", None), ("aplay", Some("-q"))].iter().any(|(cmd, arg)| {
                Command::new(cmd)
                    .args(*arg)
                    .arg(&file)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            });
        let _ = std::fs::remove_file(&file);
        if !played {
            // Sin sonido se espera lo que habría durado, para no cambiar el ritmo de los avisos.
            let secs: f32 = notes(t).iter().map(|n| n.1).sum();
            std::thread::sleep(Duration::from_secs_f32(secs).saturating_sub(start.elapsed()));
        }
    }
}
