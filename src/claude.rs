// Lectura incremental de transcripts JSONL de Claude Code y caché binaria (puerto de Data en TokensWidget.cs).
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::config::Paths;
use crate::util::{extended_path, parse_iso_ms, write_atomic, Rec};

const CACHE_MAGIC: [u8; 4] = *b"AQBC";
const CACHE_VERSION: u32 = 1;
const MAX_CACHE_BYTES: u64 = 256 * 1024 * 1024;
const USAGE_TAG: &[u8] = b"\"usage\"";
const FILE_SHARE_ALL: u32 = 0x1 | 0x2 | 0x4; // read | write | delete

#[derive(Default)]
struct FileState {
    offset: u64,
    recs: Vec<Rec>,
}

pub struct Claude {
    root: PathBuf,
    cache_file: PathBuf,
    files: HashMap<String, FileState>,
    cache_read: bool,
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
struct JsonlUsage {
    #[serde(default)]
    input_tokens: Option<i64>,
    #[serde(default)]
    output_tokens: Option<i64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<i64>,
    #[serde(default)]
    cache_read_input_tokens: Option<i64>,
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
        }
    }

    pub fn forget(&mut self) {
        self.files.clear();
        self.cache_read = true;
    }

    /// Lectura incremental: los .jsonl solo crecen; se guarda hasta qué byte se leyó cada uno.
    pub fn load_records(&mut self) -> Vec<Rec> {
        if !self.cache_read {
            self.read_cache();
            self.cache_read = true;
        }
        let mut changed = false;
        let mut present = HashSet::new();

        let root_ext = extended_path(&self.root);
        let mut jsonl_paths = Vec::new();
        collect_jsonl(&root_ext, &mut jsonl_paths);

        for path in jsonl_paths {
            let size = match fs::metadata(&path) {
                Ok(m) => m.len(),
                Err(_) => continue,
            };
            let key = path.to_string_lossy().into_owned();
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
                if size > st.offset && read_new(&path, st, size) {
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
            return;
        }
        let data = match fs::read(&self.cache_file) {
            Ok(d) => d,
            Err(_) => return,
        };
        if let Some(parsed) = decode_cache(&data) {
            self.files = parsed;
        }
    }

    fn write_cache(&self) {
        // Tras revocar, la consulta en vuelo no debe recrear la caché borrada.
        if crate::is_revoked() {
            return;
        }
        let data = encode_cache(&self.files);
        let _ = write_atomic(&self.cache_file, &data);
    }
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

fn read_new(path: &Path, st: &mut FileState, size: u64) -> bool {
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

    let mut start = 0;
    for i in 0..=end {
        if buf[i] != b'\n' {
            continue;
        }
        parse_line(&buf[start..i], &mut index, &mut st.recs);
        start = i + 1;
    }
    st.offset += (end + 1) as u64;
    true
}

/// Solo se parsean líneas que contienen `"usage"`: el resto (texto, imágenes) se salta sin decodificar.
fn parse_line(line: &[u8], index: &mut HashMap<String, usize>, out: &mut Vec<Rec>) {
    if line.is_empty() || !contains_bytes(line, USAGE_TAG) {
        return;
    }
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
        format!(
            "{}:{}",
            id,
            parsed.request_id.as_deref().unwrap_or("")
        )
    });
    let uses = [
        u.input_tokens.unwrap_or(0),
        u.output_tokens.unwrap_or(0),
        u.cache_creation_input_tokens.unwrap_or(0),
        u.cache_read_input_tokens.unwrap_or(0),
    ];

    if let Some(ref k) = key {
        if let Some(&at) = index.get(k) {
            // La respuesta se escribe varias veces mientras se genera; gana la copia con más output.
            if uses[1] > out[at].u[1] {
                out[at].u = uses;
            }
            return;
        }
        index.insert(k.clone(), out.len());
    }
    out.push(Rec {
        t: ts,
        s: parsed.session_id.map(|c| c.into_owned()),
        k: key,
        u: uses,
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

// --- Caché binaria: contadores, sesión y clave; nunca contenido de conversaciones ---

fn encode_cache(files: &HashMap<String, FileState>) -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice(&CACHE_MAGIC);
    out.extend_from_slice(&CACHE_VERSION.to_le_bytes());
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (path, st) in files {
        put_str(&mut out, path);
        out.extend_from_slice(&st.offset.to_le_bytes());
        out.extend_from_slice(&(st.recs.len() as u32).to_le_bytes());
        for r in &st.recs {
            out.extend_from_slice(&r.t.to_le_bytes());
            put_opt_str(&mut out, r.s.as_deref());
            put_opt_str(&mut out, r.k.as_deref());
            for x in r.u {
                out.extend_from_slice(&x.to_le_bytes());
            }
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
fn decode_cache(data: &[u8]) -> Option<HashMap<String, FileState>> {
    let mut cur = data;
    if read_bytes(&mut cur, 4)? != CACHE_MAGIC {
        return None;
    }
    if read_u32(&mut cur)? != CACHE_VERSION {
        return None;
    }
    let file_count = read_u32(&mut cur)? as usize;
    // Mínimo por archivo: 4 (path len) + 8 (offset) + 4 (rec count) = 16 bytes.
    if file_count.checked_mul(16)? > cur.len() {
        return None;
    }
    let mut map = HashMap::with_capacity(file_count.min(256));
    for _ in 0..file_count {
        let path = read_str(&mut cur)?;
        let offset = read_u64(&mut cur)?;
        let rec_count = read_u32(&mut cur)? as usize;
        // Mínimo por registro: 8 (t) + 1 (s) + 1 (k) + 32 (u) = 42 bytes.
        if rec_count.checked_mul(42)? > cur.len() {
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
            recs.push(Rec { t, s, k, u });
        }
        map.insert(path, FileState { offset, recs });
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
        // Misma clave dentro de un archivo: mantiene el primer timestamp y toma el mayor output.
        let l1 = br#"{"type":"assistant","timestamp":"2026-12-20T10:00:00Z","sessionId":"s1","requestId":"r1","message":{"id":"m1","usage":{"input_tokens":100,"output_tokens":10,"cache_creation_input_tokens":5,"cache_read_input_tokens":20}}}"#;
        let l2 = br#"{"type":"assistant","timestamp":"2026-12-20T10:00:05Z","sessionId":"s1","requestId":"r1","message":{"id":"m1","usage":{"input_tokens":100,"output_tokens":50,"cache_creation_input_tokens":5,"cache_read_input_tokens":20}}}"#;
        let bad = br#"{"type":"assistant","usage":BROKEN"#;
        parse_line(l1, &mut idx, &mut recs);
        parse_line(bad, &mut idx, &mut recs);
        parse_line(l2, &mut idx, &mut recs);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].t, parse_iso_ms("2026-12-20T10:00:00Z").unwrap());
        assert_eq!(recs[0].u[1], 50);

        // Entre archivos: gana la copia con mayor output.
        let other = Rec {
            t: parse_iso_ms("2026-12-20T10:00:02Z").unwrap(),
            s: Some("s2".to_string()),
            k: Some("m1:r1".to_string()),
            u: [100, 80, 5, 20],
        };
        let merged = dedup_across_files([&recs[0], &other].into_iter());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].u[1], 80);
    }

    #[test]
    fn corrupt_cache_never_panics_or_allocates() {
        assert!(decode_cache(b"").is_none());
        assert!(decode_cache(b"AQBC\x01\x00\x00\x00").is_none());
        // Versión equivocada
        assert!(decode_cache(b"AQBC\x99\x00\x00\x00\x00\x00\x00\x00").is_none());
        // Cantidad enorme de archivos en un archivo diminuto (no debe intentar reservar memoria)
        let mut fake = Vec::new();
        fake.extend_from_slice(&CACHE_MAGIC);
        fake.extend_from_slice(&CACHE_VERSION.to_le_bytes());
        fake.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_cache(&fake).is_none());
        // Cadena con longitud mayor al tamaño restante
        let mut bad_str = Vec::new();
        bad_str.extend_from_slice(&CACHE_MAGIC);
        bad_str.extend_from_slice(&CACHE_VERSION.to_le_bytes());
        bad_str.extend_from_slice(&1u32.to_le_bytes());
        bad_str.extend_from_slice(&u32::MAX.to_le_bytes());
        bad_str.extend_from_slice(&[0u8; 20]);
        assert!(decode_cache(&bad_str).is_none());
    }
}
