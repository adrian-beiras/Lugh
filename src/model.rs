//! Estado persistente de la app y su guardado en disco.
//!
//! Todo el estado vive en un único `Data`, que se serializa a JSON en
//! `%APPDATA%\Lugh\lugh.json` (Windows) o `~/.local/share/lugh/lugh.json`.

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Data {
    pub todos: Vec<Todo>,
    pub maps: Vec<MindMap>,
    /// Mapa abierto en la vista de mapas.
    pub active_map: Option<u64>,
    /// Sesiones de estudio registradas (para las estadísticas).
    pub sessions: Vec<Session>,
    /// Ajustes de la pestaña Temporizador (los relojes en marcha no se guardan).
    pub timer: TimerPrefs,
    /// Último id repartido.
    next_id: u64,
    /// Une este archivo con la base de la última sincronización (ver `sync::Base`).
    pub sync_stamp: u64,
}

/// Los ids por debajo de este son de versiones antiguas, que contaban 1, 2, 3…
pub const FIRST_UNIQUE_ID: u64 = 1 << 40;

/// Id que no se repite entre equipos: milisegundos actuales (para que los ids sigan
/// el orden de creación) y, en los 20 bits bajos, un número al azar.
pub fn unique_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let ms = chrono::Utc::now().timestamp_millis().max(1 << 20) as u64;
    // Cada `RandomState` lleva claves aleatorias distintas.
    let random = std::collections::hash_map::RandomState::new().build_hasher().finish();
    (ms << 20) | (random & 0xF_FFFF)
}

/// Últimos tiempos usados y tiempos personalizados guardados del temporizador.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct TimerPrefs {
    /// Duración de la cuenta atrás, en segundos.
    pub countdown_secs: u32,
    /// Pomodoro: minutos de estudio y de descanso.
    pub work_min: u32,
    pub break_min: u32,
    /// Cuentas atrás guardadas por el usuario (segundos).
    pub presets: Vec<u32>,
    /// Pomodoros guardados por el usuario: [estudio, descanso] en minutos.
    pub pomodoro_presets: Vec<[u32; 2]>,
}

impl Default for TimerPrefs {
    fn default() -> Self {
        TimerPrefs { countdown_secs: 10 * 60, work_min: 25, break_min: 10, presets: Vec::new(), pomodoro_presets: Vec::new() }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Todo {
    pub id: u64,
    pub text: String,
    /// Asignatura; cadena vacía = sin asignatura.
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub due: Option<NaiveDate>,
    #[serde(default)]
    pub done: bool,
    /// Momento en que se completó (para ordenar las completadas).
    #[serde(default)]
    pub done_at: Option<NaiveDateTime>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct MindMap {
    pub id: u64,
    /// Nodos; el raíz es el que tiene `parent == None` (siempre el primero).
    pub nodes: Vec<Node>,
    /// Desplazamiento de la vista (en puntos de pantalla) y zoom.
    #[serde(default)]
    pub pan: [f32; 2],
    #[serde(default = "one")]
    pub zoom: f32,
    /// Notas sueltas (texto largo, sin conectar al árbol).
    #[serde(default)]
    pub notes: Vec<Note>,
}

fn one() -> f32 {
    1.0
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Node {
    pub id: u64,
    pub parent: Option<u64>,
    pub text: String,
    /// Posición del **centro** del nodo en coordenadas del mundo.
    pub x: f32,
    pub y: f32,
    /// Índice en `theme::NODE_COLORS`; `None` = color por defecto según nivel.
    #[serde(default)]
    pub color: Option<usize>,
}

/// Una sesión de estudio: cuánto tiempo, de qué asignatura y de qué tipo.
#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    pub id: u64,
    pub date: NaiveDate,
    pub subject: String,
    pub minutes: u32,
    #[serde(default)]
    pub kind: SessionKind,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    #[default]
    Teoria,
    Ejercicios,
    Simulacro,
}

impl SessionKind {
    pub const ALL: [SessionKind; 3] = [SessionKind::Teoria, SessionKind::Ejercicios, SessionKind::Simulacro];

    pub fn label(self) -> &'static str {
        match self {
            SessionKind::Teoria => "Teoría",
            SessionKind::Ejercicios => "Ejercicios",
            SessionKind::Simulacro => "Simulacro de examen",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            SessionKind::Teoria => "Teoría",
            SessionKind::Ejercicios => "Ejercicios",
            SessionKind::Simulacro => "Simulacro",
        }
    }
}

/// Nota suelta de un mapa: una tarjeta de texto largo que no cuelga de ningún nodo.
#[derive(Serialize, Deserialize, Clone)]
pub struct Note {
    pub id: u64,
    pub text: String,
    /// Posición de la esquina **superior izquierda** en coordenadas del mundo
    /// (la nota crece hacia abajo al escribir).
    pub x: f32,
    pub y: f32,
    /// Ancho en coordenadas del mundo; el alto depende del texto.
    #[serde(default = "note_width")]
    pub w: f32,
}

pub const NOTE_WIDTH: f32 = 280.0;

fn note_width() -> f32 {
    NOTE_WIDTH
}

impl Data {
    /// Id nuevo: mayor que los anteriores de este equipo y distinto de los de otros.
    pub fn new_id(&mut self) -> u64 {
        self.next_id = unique_id().max(self.next_id + 1);
        self.next_id
    }

    /// Asignaturas usadas (en tareas y sesiones), sin repetir y ordenadas alfabéticamente.
    pub fn subjects(&self) -> Vec<String> {
        let mut s = self.subjects_by_age();
        s.sort_by_key(|a| a.to_lowercase());
        s
    }

    /// Asignaturas sin repetir, en el orden en que aparecieron por primera vez.
    /// Sirve para dar colores estables: una asignatura nueva no cambia los de las demás.
    pub fn subjects_by_age(&self) -> Vec<String> {
        let mut items: Vec<(u64, &str)> = self
            .todos
            .iter()
            .map(|t| (t.id, t.subject.as_str()))
            .chain(self.sessions.iter().map(|s| (s.id, s.subject.as_str())))
            .collect();
        items.sort_by_key(|(id, _)| *id);
        let mut out: Vec<String> = Vec::new();
        for (_, s) in items {
            let s = s.trim();
            if !s.is_empty() && !out.iter().any(|o| o.to_lowercase() == s.to_lowercase()) {
                out.push(s.to_string());
            }
        }
        out
    }

    pub fn map(&self, id: u64) -> Option<&MindMap> {
        self.maps.iter().find(|m| m.id == id)
    }

    pub fn map_mut(&mut self, id: u64) -> Option<&mut MindMap> {
        self.maps.iter_mut().find(|m| m.id == id)
    }

    /// Crea un mapa con su nodo raíz y lo devuelve (id del mapa, id del raíz).
    pub fn create_map(&mut self, title: &str) -> (u64, u64) {
        let map_id = self.new_id();
        let root_id = self.new_id();
        self.maps.push(MindMap {
            id: map_id,
            nodes: vec![Node {
                id: root_id,
                parent: None,
                text: title.to_string(),
                x: 0.0,
                y: 0.0,
                color: None,
            }],
            pan: [0.0, 0.0],
            zoom: 1.0,
            notes: Vec::new(),
        });
        (map_id, root_id)
    }
}

impl MindMap {
    pub fn root(&self) -> &Node {
        self.nodes.iter().find(|n| n.parent.is_none()).expect("mapa sin raíz")
    }

    pub fn title(&self) -> &str {
        let t = self.root().text.trim();
        if t.is_empty() { "Sin título" } else { t }
    }

    pub fn node(&self, id: u64) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: u64) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn note(&self, id: u64) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    pub fn note_mut(&mut self, id: u64) -> Option<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id)
    }

    pub fn children(&self, id: u64) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(move |n| n.parent == Some(id))
    }

    /// Ids del nodo y de toda su descendencia.
    pub fn subtree(&self, id: u64) -> Vec<u64> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            let cur = out[i];
            out.extend(self.children(cur).map(|n| n.id));
            i += 1;
        }
        out
    }

    pub fn remove_subtree(&mut self, id: u64) {
        let ids = self.subtree(id);
        self.nodes.retain(|n| !ids.contains(&n.id));
    }
}

// ---------------------------------------------------------------------------
// Disco

/// `XDG_DATA_HOME`, si está definida. Vacía o relativa no vale (así lo dice la norma XDG).
pub fn xdg_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
}

pub fn data_path() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        xdg_data_home()
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    };
    let dir = if cfg!(windows) { "Lugh" } else { "lugh" };
    base.unwrap_or_else(|| PathBuf::from(".")).join(dir).join("lugh.json")
}

/// Carga los datos. Si el archivo existe pero está corrupto, se aparta como
/// `lugh.json.corrupto-<fecha>` para no sobrescribirlo y se empieza de cero.
pub fn load() -> Data {
    let path = data_path();
    match std::fs::read_to_string(&path) {
        Ok(s) => match serde_json::from_str::<Data>(&s) {
            Ok(mut d) => {
                // Un mapa sin raíz no se puede mostrar: se descarta.
                d.maps.retain(|m| m.nodes.iter().any(|n| n.parent.is_none()));
                d
            }
            Err(e) => {
                eprintln!("lugh: no se pudo leer {}: {e}", path.display());
                let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
                let _ = std::fs::rename(&path, path.with_extension(format!("json.corrupto-{stamp}")));
                Data::default()
            }
        },
        Err(_) => Data::default(),
    }
}

/// Escritura atómica: se escribe a un temporal y se renombra encima.
pub fn save(data: &Data) -> std::io::Result<()> {
    let path = data_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(data).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, &path)
}
