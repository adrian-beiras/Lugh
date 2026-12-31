//! Sincronización entre dispositivos con la cuenta de GitHub del usuario.
//!
//! Los datos se guardan en un repositorio **privado** suyo (`lugh-datos`), en un
//! único archivo. No hay servidor propio ni ninguna clave en el código: cada usuario
//! pega su token, que se queda en su equipo (`cuenta.json`, junto a `lugh.json`).
//!
//! Cada sincronización lee lo remoto, lo mezcla con lo local comparando ambos con
//! la **base** (lo último que se sincronizó aquí) y sube el resultado. GitHub rechaza
//! la subida si otro dispositivo se adelantó, y entonces se repite desde el principio.

use crate::model::{self, Data};
use base64::{Engine, prelude::BASE64_STANDARD};
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

pub const REPO: &str = "lugh-datos";
const FILE: &str = "lugh.json";
/// Versión del archivo remoto. Hay que subirla si un Lugh antiguo perdería datos al leerlo.
const FORMAT: u64 = 1;
/// Cada cuánto se miran los cambios de los otros dispositivos.
const POLL: Duration = Duration::from_secs(60);
/// Margen para juntar varios cambios locales en una sola subida.
const PUSH_DELAY: Duration = Duration::from_secs(8);
/// Lo que se espera, como mucho, a subir los últimos cambios al cerrar.
const EXIT_WAIT: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------
// Archivos locales

#[derive(Serialize, Deserialize, Clone)]
struct Account {
    token: String,
    user: String,
    repo_id: u64,
}

/// Lo último sincronizado en este equipo. Solo vale para el repositorio y el
/// `lugh.json` con los que se guardó (`stamp` está en los dos archivos): si no
/// coinciden, lo que falta en local no se puede tomar por borrado.
#[derive(Serialize, Deserialize, Clone)]
struct Base {
    repo_id: u64,
    stamp: u64,
    rev: u64,
    data: Value,
}

fn account_path() -> PathBuf {
    model::data_path().with_file_name("cuenta.json")
}

fn base_path() -> PathBuf {
    model::data_path().with_file_name("sincronizado.json")
}

fn read_json<T: serde::de::DeserializeOwned>(path: PathBuf) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Escritura atómica. En Linux el archivo solo lo puede leer el usuario.
fn write_private(path: PathBuf, value: &impl Serialize) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp); // `mode` solo se aplica al crear el archivo
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(&tmp)?.write_all(&serde_json::to_vec(value)?)?;
    std::fs::rename(&tmp, path)
}

// ---------------------------------------------------------------------------
// Mezcla

/// Lo que se comparte: todo menos lo propio de cada equipo (mapa abierto, posición
/// de la vista, últimos tiempos usados y contadores internos).
fn shared(data: &Data) -> Value {
    let mut v = serde_json::to_value(data).expect("Data siempre se puede serializar");
    let o = v.as_object_mut().unwrap();
    for k in ["active_map", "next_id", "sync_stamp"] {
        o.remove(k);
    }
    if let Some(t) = o.get_mut("timer").and_then(Value::as_object_mut) {
        for k in ["countdown_secs", "work_min", "break_min"] {
            t.remove(k);
        }
    }
    for m in o.get_mut("maps").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(m) = m.as_object_mut() {
            m.remove("pan");
            m.remove("zoom");
        }
    }
    v
}

/// Convierte lo mezclado en datos válidos.
fn to_data(v: Value) -> Result<Data, String> {
    let mut d: Data = serde_json::from_value(v).map_err(|e| format!("Los datos de la cuenta no se entienden: {e}"))?;
    for m in &mut d.maps {
        // Si aquí se añadió un hijo y en otro equipo se borró su padre, el hijo pasa al raíz.
        let Some(root) = m.nodes.iter().find(|n| n.parent.is_none()).map(|n| n.id) else { continue };
        let ids: Vec<u64> = m.nodes.iter().map(|n| n.id).collect();
        for n in &mut m.nodes {
            if n.parent.is_some_and(|p| !ids.contains(&p)) {
                n.parent = Some(root);
            }
        }
    }
    d.maps.retain(|m| m.nodes.iter().any(|n| n.parent.is_none()));
    Ok(d)
}

fn id_of(v: &Value) -> Option<u64> {
    v.get("id")?.as_u64()
}

/// Mezcla a tres bandas. Los objetos se mezclan campo a campo y las listas, elemento
/// a elemento (por `id` si lo tienen). Si los dos lados cambiaron lo mismo, gana lo local;
/// entre editar y borrar, gana editar.
fn merge(base: Option<&Value>, local: &Value, remote: &Value) -> Value {
    if local == remote || base == Some(local) {
        return remote.clone();
    }
    if base == Some(remote) {
        return local.clone();
    }
    match (local, remote) {
        (Value::Object(l), Value::Object(r)) => {
            let b = base.and_then(Value::as_object);
            let mut out = Map::new();
            for k in r.keys().chain(l.keys().filter(|k| !r.contains_key(*k))) {
                if let Some(v) = merge_item(b.and_then(|b| b.get(k)), l.get(k), r.get(k)) {
                    out.insert(k.clone(), v);
                }
            }
            Value::Object(out)
        }
        (Value::Array(l), Value::Array(r)) => {
            let empty = Vec::new();
            let b = base.and_then(Value::as_array).unwrap_or(&empty);
            Value::Array(merge_lists(b, l, r))
        }
        _ => local.clone(),
    }
}

/// `None` = no está (en ese lado) o se borra (en el resultado).
fn merge_item(base: Option<&Value>, local: Option<&Value>, remote: Option<&Value>) -> Option<Value> {
    match (local, remote) {
        (Some(l), Some(r)) => Some(merge(base, l, r)),
        // Solo está en un lado: es nuevo o se editó (se queda), o el otro lo borró.
        (Some(x), None) | (None, Some(x)) => (base != Some(x)).then(|| x.clone()),
        (None, None) => None,
    }
}

/// El orden es el remoto y detrás va lo nuevo de aquí, para que todos acaben igual.
fn merge_lists(base: &[Value], local: &[Value], remote: &[Value]) -> Vec<Value> {
    // Los elementos sin `id` (los tiempos guardados) se identifican por su propio valor.
    fn find<'a>(list: &'a [Value], x: &Value) -> Option<&'a Value> {
        match id_of(x) {
            Some(id) => list.iter().find(|y| id_of(y) == Some(id)),
            None => list.iter().find(|y| *y == x),
        }
    }
    let new_here = local.iter().filter(|x| find(remote, x).is_none());
    remote
        .iter()
        .chain(new_here)
        .filter_map(|x| merge_item(find(base, x), find(local, x), find(remote, x)))
        .collect()
}

/// Antes los ids eran 1, 2, 3… en cada equipo, así que al unir dos equipos por primera
/// vez el mismo id puede ser de cosas distintas. En ese caso lo local cambia de id y
/// se conservan las dos. Los ids actuales no se repiten entre equipos.
fn split_old_ids(local: &mut Value, remote: &Value) {
    for list in ["todos", "maps", "sessions"] {
        let Some(theirs) = remote.get(list).and_then(Value::as_array) else { continue };
        for x in local.get_mut(list).and_then(Value::as_array_mut).into_iter().flatten() {
            let Some(id) = id_of(x).filter(|id| *id < model::FIRST_UNIQUE_ID) else { continue };
            let Some(other) = theirs.iter().find(|y| id_of(y) == Some(id)) else { continue };
            // La misma tarea, aunque aquí esté completada y allí no.
            let same_todo = list == "todos" && x["text"] == other["text"];
            if x != other && !same_todo {
                x["id"] = json!(model::unique_id());
            }
        }
    }
}

/// Lleva `merged` a los datos actuales. Entre medias el usuario pudo seguir haciendo
/// cambios sobre `sent` (lo que se envió a sincronizar), y no se pierden.
fn apply(data: &mut Data, sent: &Value, merged: &Value) -> Result<bool, String> {
    let current = shared(data);
    let result = merge(Some(sent), &current, merged);
    if result == current {
        return Ok(false);
    }
    let new = to_data(result)?;
    let old_maps = std::mem::replace(&mut data.maps, new.maps);
    for m in &mut data.maps {
        if let Some(old) = old_maps.iter().find(|o| o.id == m.id) {
            (m.pan, m.zoom) = (old.pan, old.zoom);
        }
    }
    data.todos = new.todos;
    data.sessions = new.sessions;
    data.timer.presets = new.timer.presets;
    data.timer.pomodoro_presets = new.timer.pomodoro_presets;
    Ok(true)
}

// ---------------------------------------------------------------------------
// GitHub

struct Reply {
    status: u16,
    body: String,
}

struct Remote {
    sha: String,
    rev: u64,
    data: Value,
}

struct Client {
    agent: ureq::Agent,
    api: String,
    token: String,
}

impl Client {
    fn new(token: &str) -> Self {
        let api = "https://api.github.com".to_string();
        // Solo en debug: servidor de pruebas.
        #[cfg(debug_assertions)]
        let api = std::env::var("LUGH_API").unwrap_or(api);
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(25)))
            .http_status_as_error(false)
            .build()
            .into();
        Client { agent, api, token: token.to_string() }
    }

    fn call(&self, path: &str, accept: &str, put: Option<&Value>) -> Result<Reply, String> {
        let url = format!("{}{path}", self.api);
        let auth = format!("Bearer {}", self.token);
        let resp = match put {
            None => self.agent.get(&url).header("Authorization", &auth).header("Accept", accept).header("User-Agent", "lugh").call(),
            Some(v) => self
                .agent
                .put(&url)
                .header("Authorization", &auth)
                .header("Accept", accept)
                .header("User-Agent", "lugh")
                .send(v.to_string()),
        };
        let offline = |e: ureq::Error| format!("Sin conexión con GitHub ({e})");
        let mut resp = resp.map_err(offline)?;
        let status = resp.status().as_u16();
        let body = resp.body_mut().with_config().limit(100 << 20).read_to_string().map_err(offline)?;
        match status {
            401 => Err("GitHub no acepta el token: puede estar mal copiado, caducado o revocado".into()),
            403 | 429 if body.contains("rate limit") => Err("GitHub pide esperar un poco; se reintentará".into()),
            403 => Err(format!("El token no tiene permiso de escritura (Contents) en {REPO}")),
            500.. => Err(format!("GitHub no responde bien ahora mismo (error {status})")),
            _ => Ok(Reply { status, body }),
        }
    }

    fn get(&self, path: &str) -> Result<Reply, String> {
        self.call(path, "application/vnd.github+json", None)
    }

    fn connect(&self) -> Result<Account, String> {
        let user = parse(&self.get("/user")?.body)?["login"].as_str().ok_or("GitHub no dice de quién es el token")?.to_string();
        let repo = self.get(&format!("/repos/{user}/{REPO}"))?;
        if repo.status != 200 {
            return Err(format!("No se encuentra {user}/{REPO}: crea el repositorio (paso 1) o dale acceso al token (paso 2)"));
        }
        let repo = parse(&repo.body)?;
        // En un repositorio público los datos quedarían a la vista de cualquiera.
        if repo["private"] != json!(true) {
            return Err(format!("El repositorio {REPO} es público. Hazlo privado en GitHub y vuelve a conectar"));
        }
        let repo_id = repo["id"].as_u64().ok_or("Respuesta inesperada de GitHub")?;
        Ok(Account { token: self.token.clone(), user, repo_id })
    }

    fn read(&self, user: &str) -> Result<Option<Remote>, String> {
        let r = self.get(&format!("/repos/{user}/{REPO}/contents/{FILE}"))?;
        match r.status {
            200 => {}
            404 => return Ok(None), // aún no hay nada subido
            s => return Err(format!("GitHub ha respondido con un error {s}")),
        }
        let sha = parse(&r.body)?["sha"].as_str().ok_or("Respuesta inesperada de GitHub")?.to_string();
        // El contenido se pide aparte, por su sha: arriba solo viene si ocupa menos de 1 MB.
        let blob = self.call(&format!("/repos/{user}/{REPO}/git/blobs/{sha}"), "application/vnd.github.raw+json", None)?;
        if blob.status != 200 {
            return Err(format!("GitHub ha respondido con un error {}", blob.status));
        }
        let v = parse(&blob.body)?;
        let format = v["formato"].as_u64().ok_or("El archivo de la cuenta no es de Lugh")?;
        if format > FORMAT {
            return Err("La cuenta la usa una versión más nueva de Lugh: actualízalo en este equipo".into());
        }
        // Pasar por `Data` valida el contenido y deja los decimales como los locales.
        let data = shared(&to_data(v["datos"].clone())?);
        Ok(Some(Remote { sha, rev: v["rev"].as_u64().unwrap_or(0), data }))
    }

    /// `false` si otro dispositivo se ha adelantado.
    fn write(&self, user: &str, sha: Option<&str>, rev: u64, data: &Value) -> Result<bool, String> {
        let file = serde_json::to_string_pretty(&json!({ "formato": FORMAT, "rev": rev, "datos": data })).unwrap();
        let mut body = json!({ "message": "Sincronización de Lugh", "content": BASE64_STANDARD.encode(file) });
        if let Some(sha) = sha {
            body["sha"] = json!(sha);
        }
        let r = self.call(&format!("/repos/{user}/{REPO}/contents/{FILE}"), "application/vnd.github+json", Some(&body))?;
        match r.status {
            200 | 201 => Ok(true),
            409 | 422 => Ok(false),
            404 => Err(format!("No se puede escribir en {REPO}: revisa que exista y que el token tenga acceso")),
            s => Err(format!("GitHub ha respondido con un error {s}")),
        }
    }
}

fn parse(s: &str) -> Result<Value, String> {
    serde_json::from_str(s).map_err(|_| "Respuesta inesperada de GitHub".to_string())
}

struct Synced {
    sent: Value,
    merged: Value,
    rev: u64,
}

fn sync_once(acc: &Account, base: Option<Base>, sent: Value) -> Result<Synced, String> {
    let client = Client::new(&acc.token);
    for attempt in 0..5 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(400 * attempt));
        }
        let remote = client.read(&acc.user)?;
        let (merged, rev) = match &remote {
            None => (sent.clone(), 0),
            Some(r) => {
                // Una revisión anterior a la base (repositorio restaurado o respuesta
                // atrasada) no sirve para saber qué se ha borrado: se unen los dos lados.
                let merged = match base.as_ref().filter(|b| b.rev <= r.rev) {
                    Some(b) => merge(Some(&b.data), &sent, &r.data),
                    None => {
                        let mut local = sent.clone();
                        split_old_ids(&mut local, &r.data);
                        merge(None, &local, &r.data)
                    }
                };
                (shared(&to_data(merged)?), r.rev)
            }
        };
        if remote.as_ref().is_some_and(|r| r.data == merged) {
            return Ok(Synced { sent, merged, rev });
        }
        // Tras empezar de cero en el repositorio, la revisión sigue creciendo.
        let rev = rev.max(base.as_ref().map_or(0, |b| b.rev)) + 1;
        if client.write(&acc.user, remote.as_ref().map(|r| r.sha.as_str()), rev, &merged)? {
            return Ok(Synced { sent, merged, rev });
        }
    }
    Err("Otro dispositivo está sincronizando a la vez; se reintentará".into())
}

// ---------------------------------------------------------------------------
// Estado en la app

enum Msg {
    Connected(Result<Account, String>),
    Synced(Result<Synced, String>),
}

pub struct Sync {
    account: Option<Account>,
    base: Option<Base>,
    /// `base` ha cambiado y falta escribirla (siempre después de `lugh.json`).
    base_dirty: bool,
    /// Respuesta del hilo en marcha, si lo hay.
    job: Option<Receiver<Msg>>,
    /// Respuesta recibida, a la espera de un buen momento para aplicarla.
    ready: Option<Msg>,
    /// Desde cuándo hay cambios locales sin subir.
    changed_at: Option<Instant>,
    last_try: Option<Instant>,
    pub last_ok: Option<chrono::DateTime<chrono::Local>>,
    pub error: Option<String>,
}

impl Sync {
    pub fn load(data: &Data) -> Self {
        let account: Option<Account> = read_json(account_path());
        let base = read_json::<Base>(base_path()).filter(|b| b.stamp == data.sync_stamp);
        Sync {
            account,
            base,
            base_dirty: false,
            job: None,
            ready: None,
            changed_at: None,
            last_try: None,
            last_ok: None,
            error: None,
        }
    }

    pub fn user(&self) -> Option<&str> {
        self.account.as_ref().map(|a| a.user.as_str())
    }

    pub fn busy(&self) -> bool {
        self.job.is_some() || self.ready.is_some()
    }

    pub fn connect(&mut self, ctx: &egui::Context, token: &str) {
        let token = token.trim().to_string();
        self.error = None;
        // Un token pegado con caracteres raros no puede ir en una cabecera HTTP.
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
            self.error = Some("Eso no parece un token de GitHub".into());
            return;
        }
        self.spawn(ctx, move || Msg::Connected(Client::new(&token).connect()));
    }

    /// Olvida el token. Los datos se quedan aquí y en la cuenta; la base también se
    /// queda, para no duplicar nada si se vuelve a conectar la misma cuenta.
    pub fn disconnect(&mut self) {
        self.job = None;
        self.ready = None;
        self.account = None;
        self.error = std::fs::remove_file(account_path())
            .err()
            .filter(|e| e.kind() != std::io::ErrorKind::NotFound)
            .map(|e| format!("No se pudo borrar {}: {e}", account_path().display()));
        self.last_ok = None;
    }

    pub fn local_change(&mut self) {
        self.changed_at.get_or_insert_with(Instant::now);
    }

    pub fn sync_now(&mut self) {
        self.last_try = None;
    }

    fn spawn(&mut self, ctx: &egui::Context, work: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
        self.job = Some(rx);
    }

    fn start(&mut self, ctx: &egui::Context, data: &Data) {
        let Some(acc) = self.account.clone() else { return };
        let base = self.base.clone().filter(|b| b.repo_id == acc.repo_id);
        let sent = shared(data);
        self.changed_at = None;
        self.last_try = Some(Instant::now());
        self.spawn(ctx, move || Msg::Synced(sync_once(&acc, base, sent)));
    }

    /// Se llama en cada `logic`. Con `hold` (el usuario está escribiendo en un mapa o
    /// arrastrando algo) ni se envía ni se aplica nada. Devuelve `true` si cambió `data`.
    pub fn tick(&mut self, ctx: &egui::Context, data: &mut Data, hold: bool) -> bool {
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(msg) => {
                    self.ready = Some(msg);
                    self.job = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.job = None;
                    self.error = Some("La sincronización falló; se reintentará".into());
                }
            }
        }
        if hold {
            return false;
        }
        let changed = match self.ready.take() {
            Some(msg) => self.finish(data, msg),
            None => false,
        };
        if self.account.is_some() && self.job.is_none() {
            // Tras un error no se insiste con cada cambio: se espera al siguiente turno.
            let push = self.changed_at.filter(|_| self.error.is_none()).map(|t| PUSH_DELAY.saturating_sub(t.elapsed()));
            let poll = self.last_try.map_or(Duration::ZERO, |t| POLL.saturating_sub(t.elapsed()));
            let wait = push.map_or(poll, |p| p.min(poll));
            if wait.is_zero() {
                self.start(ctx, data);
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        changed
    }

    fn finish(&mut self, data: &mut Data, msg: Msg) -> bool {
        match msg {
            Msg::Connected(Ok(acc)) => {
                // Sin guardar la cuenta también se sincroniza, pero solo hasta cerrar.
                self.error = write_private(account_path(), &acc).err().map(|e| format!("No se pudo guardar la cuenta: {e}"));
                self.account = Some(acc);
                self.last_try = None;
                false
            }
            Msg::Synced(Ok(s)) => {
                let Some(acc) = &self.account else { return false };
                let changed = match apply(data, &s.sent, &s.merged) {
                    Ok(c) => c,
                    Err(e) => {
                        self.error = Some(e);
                        return false;
                    }
                };
                self.error = None;
                self.last_ok = Some(chrono::Local::now());
                let same = self.base.as_ref().is_some_and(|b| b.repo_id == acc.repo_id && b.rev == s.rev && b.data == s.merged);
                if !same {
                    data.sync_stamp = model::unique_id();
                    self.base = Some(Base { repo_id: acc.repo_id, stamp: data.sync_stamp, rev: s.rev, data: s.merged });
                    self.base_dirty = true;
                }
                changed || !same
            }
            Msg::Connected(Err(e)) => {
                self.error = Some(e);
                false
            }
            Msg::Synced(Err(e)) => {
                self.error = Some(e);
                self.local_change(); // puede que lo enviado no haya llegado
                false
            }
        }
    }

    /// Hay que llamarla después de guardar `lugh.json`. Si se guardara antes y la app se
    /// cerrara justo entonces, lo recién recibido faltaría en `lugh.json` y parecería borrado.
    pub fn data_saved(&mut self) {
        if let Some(b) = self.base.as_ref().filter(|_| self.base_dirty) {
            // Si falla no pasa nada: el sello no coincidirá y se empezará sin base.
            let _ = write_private(base_path(), b);
            self.base_dirty = false;
        }
    }

    /// Al cerrar: sube lo que quede pendiente, sin esperar más de `EXIT_WAIT`.
    /// Devuelve `true` si hay que guardar.
    pub fn finish_on_exit(&mut self, ctx: &egui::Context, data: &mut Data) -> bool {
        let end = Instant::now() + EXIT_WAIT;
        let mut changed = false;
        loop {
            if let Some(rx) = self.job.take() {
                match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    Ok(msg) => self.ready = Some(msg),
                    Err(_) => return changed,
                }
            }
            if let Some(msg) = self.ready.take() {
                changed |= self.finish(data, msg);
            }
            if self.account.is_none() || self.changed_at.is_none() || self.error.is_some() {
                return changed;
            }
            self.start(ctx, data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: u64 = model::FIRST_UNIQUE_ID;

    fn todo(id: u64, text: &str) -> Value {
        json!({ "id": id, "text": text, "subject": "", "due": null, "done": false, "done_at": null })
    }

    fn todos(items: &[Value]) -> Value {
        shared(&to_data(json!({ "todos": items })).unwrap())
    }

    fn texts(v: &Value) -> Vec<&str> {
        v["todos"].as_array().unwrap().iter().map(|t| t["text"].as_str().unwrap()).collect()
    }

    #[test]
    fn additions_and_deletions_from_both_sides() {
        let base = todos(&[todo(1, "a"), todo(2, "b"), todo(3, "c")]);
        let local = todos(&[todo(2, "b"), todo(3, "c"), todo(NEW, "local")]); // borra a
        let remote = todos(&[todo(1, "a"), todo(3, "c"), todo(NEW + 1, "remota")]); // borra b
        assert_eq!(texts(&merge(Some(&base), &local, &remote)), ["c", "remota", "local"]);
    }

    #[test]
    fn different_fields_of_one_item_both_survive() {
        let base = todos(&[todo(1, "a")]);
        let (mut l, mut r) = (base.clone(), base.clone());
        l["todos"][0]["done"] = json!(true);
        r["todos"][0]["text"] = json!("a2");
        let m = merge(Some(&base), &l, &r);
        assert_eq!((&m["todos"][0]["done"], &m["todos"][0]["text"]), (&json!(true), &json!("a2")));
    }

    #[test]
    fn edit_beats_delete() {
        let base = todos(&[todo(1, "a")]);
        let edited = todos(&[todo(1, "a2")]);
        let none = todos(&[]);
        assert_eq!(texts(&merge(Some(&base), &edited, &none)), ["a2"]);
        assert_eq!(texts(&merge(Some(&base), &none, &edited)), ["a2"]);
    }

    #[test]
    fn first_link_keeps_both_when_old_ids_clash() {
        let mut local = todos(&[todo(1, "del portátil"), todo(2, "común")]);
        let remote = todos(&[todo(1, "del fijo"), todo(2, "común")]);
        split_old_ids(&mut local, &remote);
        assert_eq!(texts(&merge(None, &local, &remote)), ["del fijo", "común", "del portátil"]);
    }

    #[test]
    fn presets_are_merged_as_sets() {
        let p = |v: Value| json!({ "timer": { "presets": v } });
        let m = merge(Some(&p(json!([60, 120]))), &p(json!([60, 120, 300])), &p(json!([120, 600])));
        assert_eq!(m, p(json!([120, 600, 300])));
    }

    #[test]
    fn child_of_a_node_deleted_elsewhere_goes_to_the_root() {
        let node = |id: u64, parent: Option<u64>| json!({ "id": id, "parent": parent, "text": "n", "x": 0.1, "y": 0.0, "color": null });
        let map = |nodes: &[Value]| json!({ "maps": [{ "id": 1, "nodes": nodes, "notes": [] }] });
        let base = map(&[node(2, None), node(3, Some(2))]);
        let local = map(&[node(2, None), node(3, Some(2)), node(4, Some(3))]);
        let remote = map(&[node(2, None)]);
        let d = to_data(merge(Some(&base), &local, &remote)).unwrap();
        let parents: Vec<_> = d.maps[0].nodes.iter().map(|n| (n.id, n.parent)).collect();
        assert_eq!(parents, [(2, None), (4, Some(2))]);
    }

    #[test]
    fn changes_made_while_syncing_and_local_view_are_kept() {
        let mut data = Data::default();
        let (map, _) = data.create_map("Mapa");
        let sent = shared(&data);
        data.maps[0].zoom = 2.0;
        data.create_map("Creado mientras tanto");
        let mut merged = sent.clone();
        merged["todos"] = json!([todo(NEW, "remota")]);
        assert!(apply(&mut data, &sent, &merged).unwrap());
        assert_eq!((data.maps.len(), data.todos.len()), (2, 1));
        assert_eq!(data.map(map).unwrap().zoom, 2.0);
    }

    #[test]
    fn decimals_do_not_look_like_changes_after_a_round_trip() {
        let mut data = Data::default();
        data.create_map("Mapa");
        for i in 0..500 {
            let mut n = data.maps[0].nodes[0].clone();
            (n.id, n.parent) = (data.new_id(), Some(n.id));
            (n.x, n.y) = (i as f32 * 0.1, i as f32 / 7.0);
            data.maps[0].nodes.push(n);
        }
        let v = shared(&data);
        let back = serde_json::from_str(&v.to_string()).unwrap();
        assert_eq!(shared(&to_data(back).unwrap()), v);
    }

    #[test]
    fn new_ids_grow_and_do_not_repeat() {
        let mut data = Data::default();
        let ids: Vec<u64> = (0..1000).map(|_| data.new_id()).collect();
        assert!(ids[0] >= NEW && ids.windows(2).all(|w| w[0] < w[1]));
    }
}
