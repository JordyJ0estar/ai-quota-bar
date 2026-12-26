// Lectura incremental de transcripts JSONL de Claude Code y caché binaria (puerto de Data en TokensWidget.cs).
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use crate::config::Paths;
use crate::usage;
use crate::util::{extended_path, parse_iso_ms, write_atomic, Rec};

const CACHE_MAGIC: [u8; 4] = *b"AQBC";
const CACHE_VERSION: u32 = 2;
const MAX_CACHE_BYTES: u64 = 256 * 1024 * 1024;
const USAGE_TAG: &[u8] = b"\"usage\"";
const FILE_SHARE_ALL: u32 = 0x1 | 0x2 | 0x4; // read | write | delete

#[derive(Default)]
struct FileState {
    offset: u64,
    project: Option<Arc<str>>,
    recs: Vec<Rec>,
}

pub struct Claude {
    root: PathBuf,
    cache_file: PathBuf,
    files: HashMap<String, FileState>,
    cache_read: bool,
    names: bool,
    cache_dirty: bool,
}

#[derive(Deserialize)]
struct JsonlLine<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(rename = "sessionId", borrow)]
    session_id: Option<Cow<'a, str>>,
    #[serde(rename = "requestId", borrow)]
    request_id: Option<Cow<'a, str>>,
    message: Option<JsonlMessage<'a>>,
}

#[derive(Deserialize)]
struct JsonlMessage<'a> {
    #[serde(borrow)]
    id: Option<Cow<'a, str>>,
    usage: Option<JsonlUsage>,
}

#[derive(Deserialize)]
struct JsonlLineNamed<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(rename = "sessionId", borrow)]
    session_id: Option<Cow<'a, str>>,
    #[serde(rename = "requestId", borrow)]
    request_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    cwd: Option<Cow<'a, str>>,
    message: Option<JsonlMessageNamed<'a>>,
}

#[derive(Deserialize)]
struct JsonlMessageNamed<'a> {
    #[serde(borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    usage: Option<JsonlUsage>,
}

#[derive(Deserialize)]
struct JsonlCacheCreation {
    #[serde(default)]
    ephemeral_1h_input_tokens: Option<i64>,
}

#[derive(Deserialize)]
struct JsonlUsage {
    #[serde(default)]
    input_tokens: Option<i64>,
    #[serde(default)]
    output_tokens: Option<i64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<i64>,
    #[serde(default)]
    cache_read_input_tokens: Option<i64>,
    #[serde(default)]
    cache_creation: Option<JsonlCacheCreation>,
}

impl Claude {
    pub fn new(paths: &Paths) -> Self {
        Self::with_paths(
            paths.claude_dir.join("projects"),
            paths.file("usage-cache.bin"),
        )
    }

    pub fn with_paths(root: PathBuf, cache_file: PathBuf) -> Self {
        Self {
            root,
            cache_file,
            files: HashMap::new(),
            cache_read: false,
            names: false,
            cache_dirty: false,
        }
    }

    /// Si cambia el permiso de nombres, descarta el estado en memoria; al apagarlo, borra una caché con nombres.
    pub fn set_names(&mut self, names: bool) {
        if self.names != names {
            self.names = names;
            self.files.clear();
            if self.cache_read {
                self.cache_dirty = true;
            }
        }
        if !names && cache_has_names(&self.cache_file) {
            let _ = fs::remove_file(&self.cache_file);
            self.files.clear();
            self.cache_dirty = true;
        }
    }

    pub fn forget(&mut self) {
        self.files.clear();
        self.cache_read = true;
        self.cache_dirty = false;
    }

    /// Lectura incremental: los .jsonl solo crecen; se guarda hasta qué byte se leyó cada uno.
    pub fn load_records(&mut self) -> Vec<Rec> {
        if !self.cache_read {
            self.read_cache();
            self.cache_read = true;
        }
        let mut changed = std::mem::take(&mut self.cache_dirty);
        let mut present = HashSet::new();

        let root_ext = extended_path(&self.root);
        let mut jsonl_paths = Vec::new();
        collect_jsonl(&root_ext, &mut jsonl_paths);

        for path in jsonl_paths {
            let size = match fs::metadata(&path) {
                Ok(m) => m.len(),
                Err(_) => continue,
            };
            let key = file_key(&path);
            present.insert(key.clone());

            let reset = match self.files.get(&key) {
                Some(st) => size < st.offset,
                None => true,
            };
            if reset {
                self.files.insert(key.clone(), FileState::default());
                changed = true;
            }
            if let Some(st) = self.files.get_mut(&key) {
                if size > st.offset && read_new(&path, st, size, self.names) {
                    changed = true;
                }
            }
        }

        let before = self.files.len();
        self.files.retain(|k, _| present.contains(k));
        if self.files.len() != before {
            changed = true;
        }

        if changed {
            self.write_cache();
        }

        dedup_across_files(self.files.values().flat_map(|st| st.recs.iter()))
    }

    fn read_cache(&mut self) {
        self.files.clear();
        let meta = match fs::metadata(&self.cache_file) {
            Ok(m) => m,
            Err(_) => return,
        };
        if meta.len() > MAX_CACHE_BYTES {
            self.cache_dirty = true;
            return;
        }
        let data = match fs::read(&self.cache_file) {
            Ok(d) => d,
            Err(_) => return,
        };
        if let Some(parsed) = decode_cache(&data, self.names) {
            self.files = parsed;
        } else {
            // Versión vieja o distinto permiso de nombres: se reconstruye y sobrescribe en disco.
            self.cache_dirty = true;
        }
    }

    fn write_cache(&self) {
        // Tras revocar, la consulta en vuelo no debe recrear la caché borrada.
        if crate::is_revoked() {
            return;
        }
        let data = encode_cache(&self.files, self.names);
        let _ = write_atomic(&self.cache_file, &data);
    }
}

/// Clave de un registro en la caché: un hash, porque la ruta lleva el nombre de la carpeta del proyecto.
fn file_key(path: &Path) -> String {
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn collect_jsonl(dir: &Path, out: &mut Vec<PathBuf>) {
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_dir() {
            collect_jsonl(&path, out);
        } else if ft.is_file() {
            let is_jsonl = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"));
            if is_jsonl {
                out.push(path);
            }
        }
    }
}

fn read_new(path: &Path, st: &mut FileState, size: u64, names: bool) -> bool {
    let to_read = (size - st.offset) as usize;
    let mut f = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_ALL)
        .open(path)
    {
        Ok(f) => f,
        Err(_) => return false,
    };
    if f.seek(SeekFrom::Start(st.offset)).is_err() {
        return false;
    }
    let mut buf = vec![0u8; to_read];
    let mut read = 0;
    while read < buf.len() {
        match f.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => break,
        }
    }
    buf.truncate(read);

    // Solo líneas completas: la última puede estar a medio escribir por Claude Code.
    let end = match buf.iter().rposition(|&b| b == b'\n') {
        Some(i) => i,
        None => return false,
    };

    let mut index: HashMap<String, usize> = HashMap::new();
    for (i, r) in st.recs.iter().enumerate() {
        if let Some(ref k) = r.k {
            index.insert(k.clone(), i);
        }
    }

    let mut models: HashMap<String, Arc<str>> = HashMap::new();
    let had_project = st.project.is_some();
    let mut start = 0;
    for i in 0..=end {
        if buf[i] != b'\n' {
            continue;
        }
        parse_line(
            &buf[start..i],
            names,
            &mut st.project,
            &mut models,
            &mut index,
            &mut st.recs,
        );
        start = i + 1;
    }
    if !had_project && st.project.is_some() {
        for r in &mut st.recs {
            if r.p.is_none() {
                r.p = st.project.clone();
            }
        }
    }
    st.offset += (end + 1) as u64;
    true
}

/// Solo se parsean líneas que contienen `"usage"`: el resto (texto, imágenes) se salta sin decodificar.
fn parse_line(
    line: &[u8],
    names: bool,
    project: &mut Option<Arc<str>>,
    models: &mut HashMap<String, Arc<str>>,
    index: &mut HashMap<String, usize>,
    out: &mut Vec<Rec>,
) {
    if line.is_empty() || !contains_bytes(line, USAGE_TAG) {
        return;
    }
    let (ts, session_id, key, u, cwd, model_raw) = if names {
        let parsed: JsonlLineNamed<'_> = match serde_json::from_slice(line) {
            Ok(v) => v,
            Err(_) => return,
        };
        if parsed.kind.as_deref() != Some("assistant") {
            return;
        }
        let msg = match parsed.message {
            Some(m) => m,
            None => return,
        };
        let u = match msg.usage {
            Some(u) => u,
            None => return,
        };
        let ts = match parsed.timestamp.as_deref().and_then(parse_iso_ms) {
            Some(t) => t,
            None => return,
        };
        let key = msg.id.map(|id| {
            format!("{}:{}", id, parsed.request_id.as_deref().unwrap_or(""))
        });
        (ts, parsed.session_id, key, u, parsed.cwd, msg.model)
    } else {
        let parsed: JsonlLine<'_> = match serde_json::from_slice(line) {
            Ok(v) => v,
            Err(_) => return,
        };
        if parsed.kind.as_deref() != Some("assistant") {
            return;
        }
        let msg = match parsed.message {
            Some(m) => m,
            None => return,
        };
        let u = match msg.usage {
            Some(u) => u,
            None => return,
        };
        let ts = match parsed.timestamp.as_deref().and_then(parse_iso_ms) {
            Some(t) => t,
            None => return,
        };
        let key = msg.id.map(|id| {
            format!("{}:{}", id, parsed.request_id.as_deref().unwrap_or(""))
        });
        (ts, parsed.session_id, key, u, None, None)
    };

    // El proyecto del archivo es el de su primera línea de uso; nunca se guarda la ruta completa.
    if names && project.is_none() {
        if let Some(c) = cwd.as_deref() {
            let short = usage::project_name(c);
            if !short.is_empty() {
                *project = Some(Arc::from(short));
            }
        }
    }
    let model = if names {
        model_raw.as_deref().filter(|s| !s.is_empty()).map(|m| {
            if let Some(arc) = models.get(m) {
                arc.clone()
            } else {
                let arc: Arc<str> = Arc::from(m);
                models.insert(m.to_string(), arc.clone());
                arc
            }
        })
    } else {
        None
    };

    let uses = [
        u.input_tokens.unwrap_or(0),
        u.output_tokens.unwrap_or(0),
        u.cache_creation_input_tokens.unwrap_or(0),
        u.cache_read_input_tokens.unwrap_or(0),
    ];
    let h = u
        .cache_creation
        .and_then(|c| c.ephemeral_1h_input_tokens)
        .unwrap_or(0);

    if let Some(ref k) = key {
        if let Some(&at) = index.get(k) {
            // La respuesta se escribe varias veces mientras se genera; gana la copia con más output.
            if uses[1] > out[at].u[1] {
                out[at].u = uses;
                out[at].h = h;
                if model.is_some() {
                    out[at].m = model;
                }
            }
            return;
        }
        index.insert(k.clone(), out.len());
    }
    out.push(Rec {
        t: ts,
        s: session_id.map(|c| c.into_owned()),
        k: key,
        u: uses,
        p: project.clone(),
        m: model,
        h,
    });
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Deduplicación entre archivos (sesiones reanudadas copian mensajes): gana la copia con más output.
fn dedup_across_files<'a>(recs: impl Iterator<Item = &'a Rec>) -> Vec<Rec> {
    let mut best: HashMap<&'a str, &'a Rec> = HashMap::new();
    let mut all: Vec<Rec> = Vec::new();
    for r in recs {
        match r.k.as_deref() {
            None => all.push(r.clone()),
            Some(k) => {
                // En empate de output se desempata de forma determinista para no depender del orden del mapa.
                let replace = match best.get(k) {
                    Some(cur) => {
                        r.u[1] > cur.u[1]
                            || (r.u[1] == cur.u[1]
                                && (r.t, r.s.as_deref(), r.u) < (cur.t, cur.s.as_deref(), cur.u))
                    }
                    None => true,
                };
                if replace {
                    best.insert(k, r);
                }
            }
        }
    }
    all.extend(best.into_values().cloned());
    all.sort_by(|a, b| {
        a.t.cmp(&b.t)
            .then_with(|| a.s.as_deref().cmp(&b.s.as_deref()))
            .then_with(|| a.k.as_deref().cmp(&b.k.as_deref()))
    });
    all
}

// --- Caché binaria v2: contadores, sesión, clave y (si hay permiso) proyecto y modelo; nunca conversaciones ---

/// Lee solo los 9 bytes de cabecera para saber si la caché en disco guarda nombres.
fn cache_has_names(path: &Path) -> bool {
    let mut f = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_ALL)
        .open(path)
    {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut hdr = [0u8; 9];
    if f.read_exact(&mut hdr).is_err() {
        return false;
    }
    hdr[0..4] == CACHE_MAGIC
        && u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) == CACHE_VERSION
        && hdr[8] == 1
}

fn encode_cache(files: &HashMap<String, FileState>, names: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice(&CACHE_MAGIC);
    out.extend_from_slice(&CACHE_VERSION.to_le_bytes());
    out.push(u8::from(names));
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (path, st) in files {
        put_str(&mut out, path);
        out.extend_from_slice(&st.offset.to_le_bytes());
        put_opt_str(&mut out, if names { st.project.as_deref() } else { None });
        out.extend_from_slice(&(st.recs.len() as u32).to_le_bytes());
        for r in &st.recs {
            out.extend_from_slice(&r.t.to_le_bytes());
            put_opt_str(&mut out, r.s.as_deref());
            put_opt_str(&mut out, r.k.as_deref());
            for x in r.u {
                out.extend_from_slice(&x.to_le_bytes());
            }
            out.extend_from_slice(&r.h.to_le_bytes());
            put_opt_str(&mut out, if names { r.m.as_deref() } else { None });
        }
    }
    out
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn put_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(v) => {
            out.push(1);
            put_str(out, v);
        }
        None => out.push(0),
    }
}

/// Decodifica la caché sin confiar en las longitudes del archivo (nunca hace reservas gigantes ni pánicos).
fn decode_cache(data: &[u8], expected_names: bool) -> Option<HashMap<String, FileState>> {
    let mut cur = data;
    if read_bytes(&mut cur, 4)? != CACHE_MAGIC {
        return None;
    }
    if read_u32(&mut cur)? != CACHE_VERSION {
        return None;
    }
    let names_byte = read_u8(&mut cur)?;
    if names_byte > 1 || (names_byte == 1) != expected_names {
        return None;
    }
    let file_count = read_u32(&mut cur)? as usize;
    // Mínimo por archivo: 4 (path len) + 8 (offset) + 1 (project) + 4 (rec count) = 17 bytes.
    if file_count.checked_mul(17)? > cur.len() {
        return None;
    }
    let mut map = HashMap::with_capacity(file_count.min(256));
    let mut models: HashMap<String, Arc<str>> = HashMap::new();
    for _ in 0..file_count {
        let path = read_str(&mut cur)?;
        let offset = read_u64(&mut cur)?;
        let project: Option<Arc<str>> = read_opt_str(&mut cur)?.map(Arc::from);
        if !expected_names && project.is_some() {
            return None;
        }
        let rec_count = read_u32(&mut cur)? as usize;
        // Mínimo por registro: 8 (t) + 1 (s) + 1 (k) + 32 (u) + 8 (h) + 1 (m) = 51 bytes.
        if rec_count.checked_mul(51)? > cur.len() {
            return None;
        }
        let mut recs = Vec::with_capacity(rec_count.min(256));
        for _ in 0..rec_count {
            let t = read_i64(&mut cur)?;
            let s = read_opt_str(&mut cur)?;
            let k = read_opt_str(&mut cur)?;
            let u = [
                read_i64(&mut cur)?,
                read_i64(&mut cur)?,
                read_i64(&mut cur)?,
                read_i64(&mut cur)?,
            ];
            let h = read_i64(&mut cur)?;
            let m = read_opt_str(&mut cur)?.map(|ms| {
                if let Some(arc) = models.get(&ms) {
                    arc.clone()
                } else {
                    let arc: Arc<str> = Arc::from(ms.as_str());
                    models.insert(ms, arc.clone());
                    arc
                }
            });
            if !expected_names && m.is_some() {
                return None;
            }
            recs.push(Rec {
                t,
                s,
                k,
                u,
                p: project.clone(),
                m,
                h,
            });
        }
        map.insert(
            path,
            FileState {
                offset,
                project,
                recs,
            },
        );
    }
    if !cur.is_empty() {
        return None;
    }
    Some(map)
}

fn read_bytes<'a>(cur: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    if cur.len() < n {
        return None;
    }
    let (head, tail) = cur.split_at(n);
    *cur = tail;
    Some(head)
}

fn read_u8(cur: &mut &[u8]) -> Option<u8> {
    Some(read_bytes(cur, 1)?[0])
}

fn read_u32(cur: &mut &[u8]) -> Option<u32> {
    let b: [u8; 4] = read_bytes(cur, 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(b))
}

fn read_u64(cur: &mut &[u8]) -> Option<u64> {
    let b: [u8; 8] = read_bytes(cur, 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(b))
}

fn read_i64(cur: &mut &[u8]) -> Option<i64> {
    let b: [u8; 8] = read_bytes(cur, 8)?.try_into().ok()?;
    Some(i64::from_le_bytes(b))
}

fn read_str(cur: &mut &[u8]) -> Option<String> {
    let len = read_u32(cur)? as usize;
    let bytes = read_bytes(cur, len)?;
    std::str::from_utf8(bytes).ok().map(|s| s.to_string())
}

fn read_opt_str(cur: &mut &[u8]) -> Option<Option<String>> {
    match read_u8(cur)? {
        0 => Some(None),
        1 => Some(Some(read_str(cur)?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_within_and_across_files() {
        let mut idx = HashMap::new();
        let mut recs = Vec::new();
        let mut proj = None;
        let mut models = HashMap::new();
        // Misma clave dentro de un archivo: mantiene el primer timestamp y toma el mayor output.
        let l1 = br#"{"type":"assistant","timestamp":"2026-12-20T10:00:00Z","sessionId":"s1","requestId":"r1","cwd":"C:\\dev\\mi-app","message":{"id":"m1","model":"claude-opus-5-6","usage":{"input_tokens":100,"output_tokens":10,"cache_creation_input_tokens":50,"cache_read_input_tokens":20,"cache_creation":{"ephemeral_1h_input_tokens":15}}}}"#;
        let l2 = br#"{"type":"assistant","timestamp":"2026-12-20T10:00:05Z","sessionId":"s1","requestId":"r1","cwd":"C:\\dev\\otra","message":{"id":"m1","model":"claude-opus-5-6","usage":{"input_tokens":100,"output_tokens":50,"cache_creation_input_tokens":50,"cache_read_input_tokens":20,"cache_creation":{"ephemeral_1h_input_tokens":25}}}}"#;
        let bad = br#"{"type":"assistant","usage":BROKEN"#;
        parse_line(l1, true, &mut proj, &mut models, &mut idx, &mut recs);
        parse_line(bad, true, &mut proj, &mut models, &mut idx, &mut recs);
        parse_line(l2, true, &mut proj, &mut models, &mut idx, &mut recs);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].t, parse_iso_ms("2026-12-20T10:00:00Z").unwrap());
        assert_eq!(recs[0].u[1], 50);
        assert_eq!(recs[0].h, 25);
        assert_eq!(recs[0].p.as_deref(), Some("mi-app"));
        assert_eq!(recs[0].m.as_deref(), Some("claude-opus-5-6"));

        // Sin permiso de nombres: sigue leyendo `h`, pero ignora proyecto y modelo.
        let mut idx_off = HashMap::new();
        let mut recs_off = Vec::new();
        let mut proj_off = None;
        let mut models_off = HashMap::new();
        parse_line(l1, false, &mut proj_off, &mut models_off, &mut idx_off, &mut recs_off);
        assert_eq!(recs_off.len(), 1);
        assert_eq!(recs_off[0].h, 15);
        assert!(recs_off[0].p.is_none());
        assert!(recs_off[0].m.is_none());

        // Entre archivos: gana la copia con mayor output.
        let other = Rec {
            t: parse_iso_ms("2026-12-20T10:00:02Z").unwrap(),
            s: Some("s2".to_string()),
            k: Some("m1:r1".to_string()),
            u: [100, 80, 50, 20],
            p: Some(Arc::from("mi-app")),
            m: Some(Arc::from("claude-opus-5-6")),
            h: 25,
        };
        let merged = dedup_across_files([&recs[0], &other].into_iter());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].u[1], 80);
    }

    #[test]
    fn cache_round_trip_with_and_without_names_and_mismatch() {
        let mut files = HashMap::new();
        let proj: Arc<str> = Arc::from("demo-app");
        let model: Arc<str> = Arc::from("claude-opus-5-6");
        files.insert(
            "a.jsonl".to_string(),
            FileState {
                offset: 123,
                project: Some(proj.clone()),
                recs: vec![Rec {
                    t: 1_766_540_000_000,
                    s: Some("s1".to_string()),
                    k: Some("m1:r1".to_string()),
                    u: [10, 20, 30, 40],
                    p: Some(proj),
                    m: Some(model),
                    h: 12,
                }],
            },
        );

        // Con nombres: ida y vuelta exacta; rechaza al pedir sin nombres.
        let with_names = encode_cache(&files, true);
        let decoded = decode_cache(&with_names, true).unwrap();
        let st = decoded.get("a.jsonl").unwrap();
        assert_eq!(st.offset, 123);
        assert_eq!(st.project.as_deref(), Some("demo-app"));
        assert_eq!(st.recs.len(), 1);
        assert_eq!(st.recs[0].p.as_deref(), Some("demo-app"));
        assert_eq!(st.recs[0].m.as_deref(), Some("claude-opus-5-6"));
        assert_eq!(st.recs[0].h, 12);
        assert!(decode_cache(&with_names, false).is_none());

        // Sin nombres: descarta proyecto y modelo en disco y rechaza al pedir con nombres.
        let without_names = encode_cache(&files, false);
        let decoded_off = decode_cache(&without_names, false).unwrap();
        let st_off = decoded_off.get("a.jsonl").unwrap();
        assert!(st_off.project.is_none());
        assert!(st_off.recs[0].p.is_none());
        assert!(st_off.recs[0].m.is_none());
        assert_eq!(st_off.recs[0].h, 12);
        assert!(decode_cache(&without_names, true).is_none());
    }

    #[test]
    fn corrupt_cache_never_panics_or_allocates() {
        assert!(decode_cache(b"", false).is_none());
        assert!(decode_cache(b"AQBC\x01\x00\x00\x00\x00\x00\x00\x00", false).is_none());
        // Versión equivocada
        assert!(decode_cache(b"AQBC\x99\x00\x00\x00\x00\x00\x00\x00\x00", false).is_none());
        // Byte de nombres inválido
        assert!(decode_cache(b"AQBC\x02\x00\x00\x00\x02\x00\x00\x00\x00", false).is_none());
        // Cantidad enorme de archivos en un archivo diminuto (no debe intentar reservar memoria)
        let mut fake = Vec::new();
        fake.extend_from_slice(&CACHE_MAGIC);
        fake.extend_from_slice(&CACHE_VERSION.to_le_bytes());
        fake.push(0);
        fake.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_cache(&fake, false).is_none());
        // Cadena con longitud mayor al tamaño restante
        let mut bad_str = Vec::new();
        bad_str.extend_from_slice(&CACHE_MAGIC);
        bad_str.extend_from_slice(&CACHE_VERSION.to_le_bytes());
        bad_str.push(1);
        bad_str.extend_from_slice(&1u32.to_le_bytes());
        bad_str.extend_from_slice(&u32::MAX.to_le_bytes());
        bad_str.extend_from_slice(&[0u8; 20]);
        assert!(decode_cache(&bad_str, true).is_none());
    }

    #[test]
    fn set_names_false_deletes_named_cache_without_loading_and_keeps_unnamed() {
        let dir = std::env::temp_dir().join("aqb-claude-set-names-cache-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let root = dir.join("projects");
        let cache_file = dir.join("usage-cache.bin");

        let mut files = HashMap::new();
        let proj: Arc<str> = Arc::from("demo-app");
        files.insert(
            "a.jsonl".to_string(),
            FileState {
                offset: 10,
                project: Some(proj.clone()),
                recs: vec![Rec {
                    t: 1_766_540_000_000,
                    s: None,
                    k: None,
                    u: [1, 2, 3, 4],
                    p: Some(proj),
                    m: Some(Arc::from("claude-opus-5-6")),
                    h: 0,
                }],
            },
        );

        // Caché en disco con nombres -> set_names(false) en instancia nueva la borra sin llamar load_records.
        fs::write(&cache_file, encode_cache(&files, true)).unwrap();
        let mut c1 = Claude::with_paths(root.clone(), cache_file.clone());
        c1.set_names(false);
        assert!(!cache_file.exists());

        // Caché en disco sin nombres -> se conserva intacta.
        fs::write(&cache_file, encode_cache(&files, false)).unwrap();
        let mut c2 = Claude::with_paths(root, cache_file.clone());
        c2.set_names(false);
        assert!(cache_file.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn incremental_read_keeps_first_usage_line_project() {
        use std::io::Write;

        let dir = std::env::temp_dir().join("aqb-claude-two-part-project-test");
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("projects");
        fs::create_dir_all(&root).unwrap();
        let jsonl = root.join("sess.jsonl");
        let cache_file = dir.join("usage-cache.bin");

        let line1 = "{\"type\":\"assistant\",\"timestamp\":\"2026-12-26T10:00:00Z\",\"sessionId\":\"s1\",\"requestId\":\"r1\",\"cwd\":\"C:\\\\dev\\\\proyecto-uno\",\"message\":{\"id\":\"m1\",\"model\":\"claude-opus-5-6\",\"usage\":{\"input_tokens\":100,\"output_tokens\":20}}}\n";
        let line2 = "{\"type\":\"assistant\",\"timestamp\":\"2026-12-26T10:05:00Z\",\"sessionId\":\"s1\",\"requestId\":\"r2\",\"cwd\":\"C:\\\\dev\\\\otra-carpeta\",\"message\":{\"id\":\"m2\",\"model\":\"claude-opus-5-6\",\"usage\":{\"input_tokens\":150,\"output_tokens\":30}}}\n";
        let line3 = "{\"type\":\"assistant\",\"timestamp\":\"2026-12-26T10:10:00Z\",\"sessionId\":\"s1\",\"requestId\":\"r3\",\"cwd\":\"C:\\\\dev\\\\tercera\",\"message\":{\"id\":\"m3\",\"model\":\"claude-opus-5-6\",\"usage\":{\"input_tokens\":200,\"output_tokens\":40}}}\n";

        fs::write(&jsonl, line1).unwrap();
        let mut c = Claude::with_paths(root.clone(), cache_file.clone());
        c.set_names(true);
        let recs1 = c.load_records();
        assert_eq!(recs1.len(), 1);
        // La ruta del registro no queda en la caché: contiene el nombre de la carpeta.
        assert!(!contains_bytes(&fs::read(&cache_file).unwrap(), b"sess.jsonl"));
        assert_eq!(recs1[0].p.as_deref(), Some("proyecto-uno"));

        // Segunda parte del mismo archivo con otro cwd: conserva "proyecto-uno".
        OpenOptions::new()
            .append(true)
            .open(&jsonl)
            .unwrap()
            .write_all(line2.as_bytes())
            .unwrap();
        let recs2 = c.load_records();
        assert_eq!(recs2.len(), 2);
        assert!(recs2.iter().all(|r| r.p.as_deref() == Some("proyecto-uno")));

        // Reanudando desde la caché en disco con una tercera parte con otro cwd: también conserva "proyecto-uno".
        OpenOptions::new()
            .append(true)
            .open(&jsonl)
            .unwrap()
            .write_all(line3.as_bytes())
            .unwrap();
        let mut c2 = Claude::with_paths(root, cache_file);
        c2.set_names(true);
        let recs3 = c2.load_records();
        assert_eq!(recs3.len(), 3);
        assert!(recs3.iter().all(|r| r.p.as_deref() == Some("proyecto-uno")));

        let _ = fs::remove_dir_all(&dir);
    }
}
