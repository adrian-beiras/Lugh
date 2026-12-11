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
    next_id: u64,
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

impl Data {
    pub fn new_id(&mut self) -> u64 {
        // Por si el archivo se editó a mano: nunca reutilizar un id existente.
        if self.next_id == 0 {
            let max_todo = self.todos.iter().map(|t| t.id).max().unwrap_or(0);
            let max_node = self
                .maps
                .iter()
                .flat_map(|m| std::iter::once(m.id).chain(m.nodes.iter().map(|n| n.id)))
                .max()
                .unwrap_or(0);
            self.next_id = max_todo.max(max_node);
        }
        self.next_id += 1;
        self.next_id
    }

    /// Asignaturas usadas, sin repetir y ordenadas alfabéticamente.
    pub fn subjects(&self) -> Vec<String> {
        let mut s: Vec<String> = self
            .todos
            .iter()
            .map(|t| t.subject.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        s.sort_by_key(|a| a.to_lowercase());
        s.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
        s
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

pub fn data_path() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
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
