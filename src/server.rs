//! The HTTP side: the tablet web app, the mission as JSON, image files.
//! Read-only: nothing here writes to DCS or to Saved Games.

use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use tiny_http::{Header, Request, Response};

use crate::live::Live;
use crate::mission::{self, IMAGE_EXT, Mission};
use crate::paths;

const INDEX: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");
const APP_CSS: &str = include_str!("../web/app.css");
const ICON: &str = include_str!("../web/icon.svg");
const ICON_192: &[u8] = include_bytes!("../web/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../web/icon-512.png");

type Cached = (u128, u64, Arc<Result<Mission, String>>);

pub struct App {
    pub live: Arc<Live>,
    missions: Mutex<HashMap<(PathBuf, i64), Cached>>,
}

impl App {
    pub fn new(live: Arc<Live>) -> Arc<App> {
        Arc::new(App {
            live,
            missions: Mutex::new(HashMap::new()),
        })
    }

    /// A mission, read once per file version (DCS rewrites tempMission.miz on each load).
    fn mission(&self, miz: &Path, unit: i64) -> Arc<Result<Mission, String>> {
        let (stamp, size) = stamp(miz);
        let key = (miz.to_path_buf(), unit);
        if let Some((s, z, m)) = self.missions.lock().unwrap().get(&key)
            && *s == stamp
            && *z == size
        {
            return m.clone();
        }
        let dcs = self.live.dcs();
        let started = std::time::Instant::now();
        let m = Arc::new(mission::read(miz, unit, &|theatre: &str| {
            dcs.as_deref().and_then(|d| paths::terrain_dir(d, theatre))
        }));
        match m.as_ref() {
            Ok(d) => crate::log(&format!(
                "Read \"{}\" in {} ms",
                d.title,
                started.elapsed().as_millis()
            )),
            Err(e) => crate::log(&format!("Can't read {}: {e}", miz.display())),
        }
        let mut cache = self.missions.lock().unwrap();
        if cache.len() > 24 {
            cache.clear();
        }
        cache.insert(key, (stamp, size, m.clone()));
        m
    }

    /// Only mission files from known places can be opened.
    fn allowed_miz(&self, p: &str) -> Option<PathBuf> {
        let p = PathBuf::from(p);
        let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
        if ext != "miz" && ext != "trk" {
            return None;
        }
        if self.live.mission().as_deref() == Some(p.as_path()) {
            return Some(p);
        }
        let real = p.canonicalize().ok()?;
        let mut roots = vec![self.live.saved.clone()];
        if let Some(d) = self.live.dcs() {
            roots.push(d);
        }
        roots
            .iter()
            .filter_map(|r| r.canonicalize().ok())
            .any(|r| real.starts_with(r))
            .then_some(p)
    }

    /// Only image files from kneeboard and chart folders can be read.
    fn allowed_file(&self, p: &str) -> Option<PathBuf> {
        let p = PathBuf::from(p);
        if !is_image(&p) {
            return None;
        }
        let real = p.canonicalize().ok()?;
        let mut roots = vec![self.live.saved.join("Kneeboard")];
        if let Some(d) = self.live.dcs() {
            roots.push(d.join("Mods").join("terrains"));
        }
        roots
            .iter()
            .filter_map(|r| r.canonicalize().ok())
            .any(|r| real.starts_with(r))
            .then_some(real)
    }

    // -------------------------------------------------------------- state

    fn state(&self, q: &HashMap<String, String>) -> Json {
        let generation = self.live.generation();
        let unit: i64 = q.get("unit").and_then(|u| u.parse().ok()).unwrap_or(0);
        let live_miz = self.live.mission();
        let (miz, preview) = match q.get("miz").filter(|s| !s.is_empty()) {
            Some(p) => match self.allowed_miz(p) {
                Some(m) => {
                    let preview = live_miz.as_deref() != Some(m.as_path());
                    (Some(m), preview)
                }
                None => {
                    return json!({ "generation": generation, "error": "That mission file can't be opened." });
                }
            },
            None => (live_miz.clone(), false),
        };
        let mission = miz.as_deref().map(|m| self.mission(m, unit));
        let mut sections: Vec<Json> = Vec::new();
        let mut error = Json::Null;
        let mut mission_json = Json::Null;
        let mut aircraft_types: Vec<String> = Vec::new();
        let mut theatre = String::new();

        if let (Some(m), Some(miz)) = (mission.as_deref(), miz.as_deref()) {
            match m {
                Ok(d) => {
                    let mut pages = vec![page(
                        "Briefing",
                        "briefing",
                        None,
                        format!("m:{}:briefing", d.key),
                    )];
                    if !d.waypoints.is_empty() {
                        pages.push(page(
                            "Flight plan",
                            "plan",
                            None,
                            format!("m:{}:plan", d.key),
                        ));
                        if d.waypoints.iter().any(|w| w.geo.is_some()) {
                            pages.push(page(
                                "Coordinates",
                                "coords",
                                None,
                                format!("m:{}:coords", d.key),
                            ));
                        }
                        pages.push(page(
                            "Route map",
                            "route",
                            None,
                            format!("m:{}:route", d.key),
                        ));
                    }
                    pages.push(page(
                        "Radios",
                        "radios",
                        None,
                        format!("m:{}:radios", d.key),
                    ));
                    if !d.airfields.is_empty() {
                        pages.push(page(
                            "Airfields",
                            "airfields",
                            None,
                            format!("m:{}:airfields", d.key),
                        ));
                    }
                    for e in d.pictures.iter().chain(d.kneeboard.iter()) {
                        let src = format!("/miz?m={}&e={}", enc(&miz.to_string_lossy()), enc(e));
                        pages.push(page(
                            &page_title(e),
                            "image",
                            Some(src),
                            format!("m:{}:{e}", d.key),
                        ));
                    }
                    pages.push(page(
                        "Mission notes",
                        "notes",
                        None,
                        format!("m:{}:notes", d.key),
                    ));
                    sections.push(json!({ "id": "mission", "title": "Mission", "pages": pages }));
                    if !d.aircraft_type.is_empty() {
                        aircraft_types.push(d.aircraft_type.clone());
                    }
                    theatre = d.theatre.clone();
                    mission_json = serde_json::to_value(d).unwrap_or(Json::Null);
                }
                Err(e) => error = json!(e),
            }
        }

        // Saved Games\DCS\Kneeboard: this aircraft's folder (all of them with
        // no mission), its sub-folders (tablet-only pages), then the common pages.
        let kb = self.live.saved.join("Kneeboard");
        if aircraft_types.is_empty() {
            aircraft_types = subdirs(&kb).iter().map(|d| name_of(d)).collect();
        }
        for t in &aircraft_types {
            let Some(dir) = paths::child_ci(&kb, t) else {
                continue;
            };
            push_folder(
                &mut sections,
                &format!("kb:{t}"),
                &format!("Kneeboard {}", short(t)),
                &dir,
            );
            // With several aircraft folders, say whose "Night" tab it is.
            let several = aircraft_types.len() > 1;
            for sub in subdirs(&dir) {
                let n = name_of(&sub);
                let title = if several {
                    format!("{} {n}", short(t))
                } else {
                    n.clone()
                };
                push_folder(&mut sections, &format!("kb:{t}/{n}"), &title, &sub);
            }
        }
        push_folder(&mut sections, "kb:common", "Kneeboard", &kb);

        // The map's charts (DCS install: Mods\terrains\<map>\Kneeboard): the
        // mission's map unless the tablet picked one (`map=`).
        let terrains = self
            .live
            .dcs()
            .map(|d| paths::terrains(&d))
            .unwrap_or_default();
        let find = |id: &str| {
            terrains
                .iter()
                .find(|(t, _)| !id.is_empty() && t.eq_ignore_ascii_case(id))
        };
        let map_missing = !theatre.is_empty() && find(&theatre).is_none();
        let chosen = q
            .get("map")
            .filter(|m| !m.is_empty() && m.as_str() != "auto")
            .cloned()
            .unwrap_or_else(|| theatre.clone());
        if let Some((id, dir)) = find(&chosen)
            && let Some(kb) = paths::child_ci(dir, "Kneeboard")
        {
            push_folder(
                &mut sections,
                &format!("charts:{id}"),
                &format!("Charts {}", spaced(id)),
                &kb,
            );
        }
        let maps: Vec<Json> = terrains
            .iter()
            .filter(|(_, dir)| {
                paths::child_ci(dir, "Kneeboard").is_some_and(|k| !images_in(&k).is_empty())
            })
            .map(|(id, _)| json!({ "id": id, "name": spaced(id) }))
            .collect();

        json!({
            "generation": generation,
            "preview": preview,
            "file": miz.map(|m| m.display().to_string()),
            "mission": mission_json,
            "error": error,
            "sections": sections,
            "maps": maps,
            "map_missing": map_missing,
        })
    }

    fn missions(&self) -> Json {
        let mut groups: Vec<Json> = Vec::new();
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(d) = self.live.dcs() {
            roots.push(d.join("Mods").join("campaigns"));
        }
        roots.push(self.live.saved.join("Mods").join("campaigns"));
        for root in roots {
            for dir in subdirs(&root) {
                let mut list = Vec::new();
                find_miz(&dir, &dir, 2, &mut list);
                if !list.is_empty() {
                    groups.push(json!({ "name": name_of(&dir), "missions": list }));
                }
            }
        }
        let mine = self.live.saved.join("Missions");
        let mut list = Vec::new();
        find_miz(&mine, &mine, 3, &mut list);
        if !list.is_empty() {
            groups.push(json!({ "name": "Saved Games\\Missions", "missions": list }));
        }
        groups.sort_by(|a, b| {
            crate::natural_cmp(
                a["name"].as_str().unwrap_or(""),
                b["name"].as_str().unwrap_or(""),
            )
        });
        json!({ "groups": groups })
    }

    // -------------------------------------------------------------- routing

    pub fn handle(&self, req: Request) {
        let url = req.url().to_string();
        let (path, query) = url.split_once('?').unwrap_or((&url, ""));
        let q = parse_query(query);
        let etag_in = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("If-None-Match"))
            .map(|h| h.value.as_str().to_string());
        let _ = match path {
            "/" | "/index.html" => req.respond(text(INDEX, "text/html; charset=utf-8")),
            "/app.js" => req.respond(text(APP_JS, "text/javascript; charset=utf-8")),
            "/app.css" => req.respond(text(APP_CSS, "text/css; charset=utf-8")),
            "/icon.svg" => req.respond(text(ICON, "image/svg+xml")),
            "/icon-192.png" => req.respond(png(ICON_192)),
            "/icon-512.png" => req.respond(png(ICON_512)),
            "/manifest.webmanifest" => req.respond(text(MANIFEST, "application/manifest+json")),
            "/api/state" => req.respond(json_response(&self.state(&q))),
            "/api/missions" => req.respond(json_response(&self.missions())),
            "/api/wait" => {
                let seen: u64 = q.get("gen").and_then(|g| g.parse().ok()).unwrap_or(0);
                let g = self.live.wait(seen, Duration::from_secs(25));
                req.respond(json_response(&json!({ "generation": g })))
            }
            "/miz" => {
                let file = q.get("m").and_then(|m| self.allowed_miz(m));
                let entry = q.get("e").filter(|e| is_image(Path::new(e.as_str())));
                match (file, entry) {
                    (Some(f), Some(e)) => {
                        let (s, z) = stamp(&f);
                        let etag = format!("\"{s:x}-{z:x}-{:x}\"", fnv(e));
                        if etag_in.as_deref() == Some(etag.as_str()) {
                            req.respond(Response::empty(304))
                        } else {
                            match mission::read_image(&f, e) {
                                Some(b) => req.respond(image(b, e, &etag)),
                                None => req.respond(Response::empty(404)),
                            }
                        }
                    }
                    _ => req.respond(Response::empty(404)),
                }
            }
            "/fs" => match q.get("p").and_then(|p| self.allowed_file(p)) {
                Some(f) => {
                    let (s, z) = stamp(&f);
                    let etag = format!("\"{s:x}-{z:x}\"");
                    if etag_in.as_deref() == Some(etag.as_str()) {
                        req.respond(Response::empty(304))
                    } else {
                        match fs::read(&f) {
                            Ok(b) => req.respond(image(b, &f.to_string_lossy(), &etag)),
                            Err(_) => req.respond(Response::empty(404)),
                        }
                    }
                }
                None => req.respond(Response::empty(404)),
            },
            _ => req.respond(Response::empty(404)),
        };
    }
}

const MANIFEST: &str = r##"{"name":"DCS Kneeboard","short_name":"Kneeboard","start_url":"/","display":"fullscreen","orientation":"any","background_color":"#111418","theme_color":"#1e2d46","icons":[{"src":"/icon-192.png","sizes":"192x192","type":"image/png"},{"src":"/icon-512.png","sizes":"512x512","type":"image/png","purpose":"any"},{"src":"/icon.svg","sizes":"any","type":"image/svg+xml"}]}"##;

// ------------------------------------------------------------------ helpers

fn page(title: &str, kind: &str, src: Option<String>, key: String) -> Json {
    json!({ "title": title, "kind": kind, "src": src, "key": key })
}

fn push_folder(sections: &mut Vec<Json>, id: &str, title: &str, dir: &Path) {
    let files = images_in(dir);
    if files.is_empty() {
        return;
    }
    let pages: Vec<Json> = files
        .iter()
        .map(|f| {
            let p = f.to_string_lossy();
            page(
                &page_title(&name_of(f)),
                "image",
                Some(format!("/fs?p={}", enc(&p))),
                format!("f:{p}"),
            )
        })
        .collect();
    sections.push(json!({ "id": id, "title": title, "pages": pages }));
}

fn images_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_image(p))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| crate::natural_cmp(&name_of(a), &name_of(b)));
    v
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| crate::natural_cmp(&name_of(a), &name_of(b)));
    v
}

fn find_miz(base: &Path, dir: &Path, depth: u32, out: &mut Vec<Json>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort_by(|a, b| crate::natural_cmp(&name_of(a), &name_of(b)));
    for p in entries {
        if p.is_dir() && depth > 0 {
            find_miz(base, &p, depth - 1, out);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("miz")) {
            let rel = p.strip_prefix(base).unwrap_or(&p).with_extension("");
            out.push(json!({ "title": rel.to_string_lossy(), "path": p.to_string_lossy() }));
        }
    }
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `KNEEBOARD/IMAGES/02_Comm_card.png` → `Comm card`.
pub fn page_title(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
    let t = stem.trim_start_matches(|c: char| {
        c.is_ascii_digit() || c == '_' || c == '-' || c == ' ' || c == '.'
    });
    let t = if t.is_empty() { stem } else { t };
    // Dashes are word separators only in names without spaces (`Ramp-start`);
    // otherwise they belong to the title (`F-14`, `Checklists 1 - taxi`).
    let t = if t.contains(' ') {
        t.replace('_', " ")
    } else {
        t.replace(['_', '-'], " ")
    };
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `MarianaIslandsWWII` → `Mariana Islands WWII`, `PersianGulf` → `Persian Gulf`.
fn spaced(id: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in id.chars() {
        if c.is_ascii_uppercase() && prev.is_some_and(|p| p.is_ascii_lowercase()) {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    out
}

fn short(t: &str) -> String {
    crate::mission::display_name(t)
}

fn is_image(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| IMAGE_EXT.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn stamp(p: &Path) -> (u128, u64) {
    fs::metadata(p)
        .map(|m| {
            let t = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos());
            (t.unwrap_or(0), m.len())
        })
        .unwrap_or((0, 0))
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap()
}

fn text(body: &'static str, ctype: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_data(body.as_bytes().to_vec())
        .with_header(header("Content-Type", ctype))
        .with_header(header("Cache-Control", "no-cache"))
}

fn png(bytes: &'static [u8]) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_data(bytes.to_vec())
        .with_header(header("Content-Type", "image/png"))
        .with_header(header("Cache-Control", "max-age=86400"))
}

fn json_response(v: &Json) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_data(serde_json::to_vec(v).unwrap_or_default())
        .with_header(header("Content-Type", "application/json"))
        .with_header(header("Cache-Control", "no-store"))
}

fn image(bytes: Vec<u8>, name: &str, etag: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let ctype = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "bmp" => "image/bmp",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    };
    Response::from_data(bytes)
        .with_header(header("Content-Type", ctype))
        .with_header(header("Cache-Control", "no-cache"))
        .with_header(header("ETag", etag))
}

pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (dec(k), dec(v))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_urls() {
        assert_eq!(page_title("KNEEBOARD/IMAGES/02_Comm_card.png"), "Comm card");
        assert_eq!(page_title("C:\\x\\001 - Ramp start.jpg"), "Ramp start");
        assert_eq!(page_title("1234.png"), "1234");
        assert_eq!(page_title("Ramp-start_card.png"), "Ramp start card");
        assert_eq!(
            page_title("02 Checklists 1 - engine start, taxi.png"),
            "Checklists 1 - engine start, taxi"
        );
        assert_eq!(page_title("04 F-14 RWR.png"), "F-14 RWR");
        assert_eq!(spaced("MarianaIslandsWWII"), "Mariana Islands WWII");
        assert_eq!(spaced("PersianGulf"), "Persian Gulf");
        let p = r"C:\Users\Me\Saved Games\DCS\Kneeboard\FA-18C_hornet\é 1.png";
        assert_eq!(dec(&enc(p)), p);
        assert_eq!(dec("a%2"), "a%2");
        assert_eq!(parse_query("m=a%20b&e=x")["m"], "a b");
    }
}
