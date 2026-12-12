//! Everything the tablet shows about a mission, read from the .miz alone:
//! briefing, flight plan, radio presets, support assets, airfields,
//! briefing pictures and the mission's own kneeboard pages.

use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::airfields::{self, Airfields};
use crate::geo::{self, Geo};
use crate::lua::{self, Value};

const M_TO_FT: f64 = 3.28084;
const MS_TO_KT: f64 = 1.943844;
const M_PER_NM: f64 = 1852.0;
const KG_TO_LB: f64 = 2.20462;

pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "bmp", "gif", "webp"];

#[derive(Debug, Default, Serialize)]
pub struct Waypoint {
    pub num: usize,
    pub name: String,
    pub kind: String,
    pub alt: String,
    pub speed: String,
    pub hdg: String,
    pub dist: String,
    pub eta: String,
    pub bull: String,
    /// Map position (x north, y east, metres) and latitude/longitude.
    pub x: f64,
    pub y: f64,
    pub geo: Option<Geo>,
}

/// A named point on the map: bullseye, airfields.
#[derive(Debug, Default, Serialize)]
pub struct Spot {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub geo: Option<Geo>,
}

#[derive(Debug, Default, Serialize)]
pub struct Asset {
    pub role: String,
    pub name: String,
    pub freq: String,
    pub nav: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Place {
    pub role: String,
    pub name: String,
    pub tower: String,
    pub nav: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Channel {
    pub ch: i64,
    pub freq: String,
    #[serde(rename = "use")]
    pub label: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Preset {
    pub name: String,
    pub channels: Vec<Channel>,
}

#[derive(Debug, Default, Serialize)]
pub struct Member {
    pub callsign: String,
    pub name: String,
    pub you: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct Slot {
    pub unit: i64,
    pub label: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Mission {
    /// Content-based id: the same mission loaded again keeps its notes.
    pub key: String,
    pub file: String,
    pub title: String,
    pub theatre: String,
    pub when: String,
    pub weather: Vec<String>,
    pub situation: String,
    pub task: String,
    pub aircraft: String,
    pub aircraft_type: String,
    pub unit: i64,
    pub flight: String,
    pub callsign: String,
    pub group_freq: String,
    pub members: Vec<Member>,
    pub loadout: Vec<String>,
    pub waypoints: Vec<Waypoint>,
    pub total: String,
    pub presets: Vec<Preset>,
    pub assets: Vec<Asset>,
    pub places: Vec<Place>,
    pub airfields: Vec<airfields::Airfield>,
    /// For the route map: the bullseye and every airfield with a position.
    pub bullseye: Option<Spot>,
    pub map_airfields: Vec<Spot>,
    /// Zip entries: briefing pictures, then the mission's kneeboard pages.
    pub pictures: Vec<String>,
    pub kneeboard: Vec<String>,
    /// Client slots, when the mission has no single "Player" unit.
    pub slots: Vec<Slot>,
}

// ------------------------------------------------------------ formatting

pub fn mhz(mhz: f64, modulation: i64) -> String {
    let mut s = format!("{mhz:.3}");
    if s.ends_with('0') {
        s.pop();
    }
    if modulation == 1 {
        s.push_str(" FM");
    }
    s
}

pub fn hz(hz: f64, modulation: i64) -> String {
    mhz(hz / 1e6, modulation)
}

fn hhmm(seconds: f64) -> String {
    let s = (seconds.round() as i64).rem_euclid(86400);
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// DCS map: x = north, y = east. True bearing in degrees.
fn bearing(dx: f64, dy: f64) -> f64 {
    dy.atan2(dx).to_degrees().rem_euclid(360.0)
}

fn thousands(v: f64) -> String {
    let n = v.round() as i64;
    let digits = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// `{name = 'Colt21'}` → `Colt 2-1`; a number (Russian style) → itself.
fn callsign(cs: &Value) -> String {
    match cs {
        Value::Map(_) => {
            let name = cs.get("name").str().unwrap_or("");
            let letters: String = name
                .chars()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            let digits = &name[letters.len()..];
            if !letters.is_empty()
                && digits.len() >= 2
                && digits.chars().all(|c| c.is_ascii_digit())
            {
                format!("{letters} {}-{}", &digits[..1], &digits[1..])
            } else {
                name.to_string()
            }
        }
        Value::Num(n) => format!("{}", *n as i64),
        Value::Str(s) => s.clone(),
        _ => String::new(),
    }
}

/// The name pilots use for a DCS unit type: `FA-18C_hornet` → `F/A-18C`.
pub fn display_name(unit_type: &str) -> String {
    match unit_type {
        "FA-18C_hornet" => "F/A-18C",
        "F-16C_50" => "F-16C",
        "F-14A-135-GR" => "F-14A",
        "F-15ESE" => "F-15E",
        "AV8BNA" => "AV-8B",
        "A-10C_2" => "A-10C II",
        "AH-64D_BLK_II" => "AH-64D",
        "M-2000C" => "Mirage 2000C",
        // `Ka-50_3` → `Ka-50`, `AH-64D_BLK_II` → `AH-64D`: DCS adds the
        // variant after an underscore.
        other => other.split('_').next().unwrap_or(other),
    }
    .to_string()
}

/// What the cockpit calls the mission's radio `n` (`Radio[n]` of the unit).
/// Other aircraft get `Radio n` and the band its presets are in, so any
/// aircraft reads right without a table entry.
fn radio_name(unit_type: &str, n: i64, freqs: &[f64]) -> String {
    let name = match (unit_type, n) {
        ("FA-18C_hornet" | "AV8BNA", _) => return format!("COMM {n}"),
        ("F-16C_50", 1) => "COM 1 (UHF)",
        ("F-16C_50", 2) => "COM 2 (VHF)",
        ("F-14A-135-GR" | "F-14B", 1) => "UHF (ARC-159)",
        ("F-14A-135-GR" | "F-14B", 2) => "V/UHF (ARC-182)",
        _ => {
            return match band(freqs) {
                Some(b) => format!("Radio {n} ({b})"),
                None => format!("Radio {n}"),
            };
        }
    };
    name.into()
}

/// The band all these frequencies (MHz) are in.
fn band(freqs: &[f64]) -> Option<&'static str> {
    if freqs.is_empty() {
        return None;
    }
    let all = |r: std::ops::Range<f64>| freqs.iter().all(|f| r.contains(f));
    Some(if all(225.0..400.0) {
        "UHF"
    } else if all(30.0..88.0) {
        "FM"
    } else if all(30.0..225.0) {
        "VHF"
    } else if all(30.0..400.0) {
        "V/UHF"
    } else {
        return None;
    })
}

/// (index, value) of a Lua list, or of a map with numeric keys.
fn indexed(v: &Value) -> Vec<(i64, &Value)> {
    match v {
        Value::List(l) => l
            .iter()
            .enumerate()
            .map(|(i, v)| (i as i64 + 1, v))
            .collect(),
        Value::Map(m) => {
            let mut out: Vec<(i64, &Value)> = m
                .iter()
                .filter_map(|(k, v)| k.parse::<i64>().ok().map(|k| (k, v)))
                .collect();
            out.sort_by_key(|(k, _)| *k);
            out
        }
        _ => Vec::new(),
    }
}

// ------------------------------------------------------------ reading

struct Ctx<'a> {
    mission: &'a Value,
    dict: &'a Value,
}

impl Ctx<'_> {
    fn text(&self, v: &Value) -> String {
        match v.str() {
            Some(s) => self.dict.get(s).str().unwrap_or(s).trim().to_string(),
            None => String::new(),
        }
    }

    /// (coalition, category, group) of every group.
    fn groups(&self) -> Vec<(&str, &'static str, &Value)> {
        let mut out = Vec::new();
        if let Value::Map(sides) = self.mission.get("coalition") {
            for (side, c) in sides {
                for country in c.get("country").items() {
                    for cat in ["plane", "helicopter", "ship", "vehicle", "static"] {
                        for g in country.get(cat).get("group").items() {
                            out.push((side.as_str(), cat, g));
                        }
                    }
                }
            }
        }
        out
    }
}

/// Actions of a group's first waypoint (beacons, frequencies…).
fn first_actions(group: &Value) -> Vec<(&str, &Value)> {
    let mut out = Vec::new();
    if let Some(p) = group.get("route").get("points").items().first() {
        for t in p.get("task").get("params").get("tasks").items() {
            let a = t.get("params").get("action");
            if let Some(id) = a.get("id").str() {
                out.push((id, a.get("params")));
            }
        }
    }
    out
}

fn weather(m: &Value) -> Vec<String> {
    let w = m.get("weather");
    let mut lines = Vec::new();
    let mut winds = Vec::new();
    for (key, name) in [
        ("atGround", "SFC"),
        ("at2000", "6500 ft"),
        ("at8000", "26000 ft"),
    ] {
        let v = w.get("wind").get(key);
        if let Some(speed) = v.get("speed").num() {
            // DCS stores the direction the wind blows TO; pilots want FROM.
            let from = (v.get("dir").num().unwrap_or(0.0) + 180.0).rem_euclid(360.0);
            winds.push(format!("{name} {from:03.0}°/{:.0} kt", speed * MS_TO_KT));
        }
    }
    if !winds.is_empty() {
        lines.push(format!("Wind  {}", winds.join("   ")));
    }
    if let Some(qnh) = w.get("qnh").num() {
        lines.push(format!(
            "QNH  {:.2} inHg  /  {:.0} hPa",
            qnh * 0.0393701,
            qnh * 1.33322
        ));
    }
    let mut parts = Vec::new();
    if let Some(t) = w.get("season").get("temperature").num() {
        parts.push(format!("Temp {t:.0} °C"));
    }
    if let Some(vis) = w.get("visibility").get("distance").num() {
        parts.push(format!("Visibility {:.0} nm", (vis / M_PER_NM).min(99.0)));
    }
    let clouds = w.get("clouds");
    if let Some(base) = clouds.get("base").num() {
        let preset = clouds.get("preset").str().map(str::to_string);
        let density = clouds.get("density").num().filter(|d| *d > 0.0);
        if preset.is_some() || density.is_some() {
            let top = base + clouds.get("thickness").num().unwrap_or(0.0);
            let what = preset.unwrap_or_else(|| format!("density {}", density.unwrap_or(0.0)));
            parts.push(format!(
                "Clouds base {} ft, tops ~{} ft ({what})",
                thousands(base * M_TO_FT),
                thousands(top * M_TO_FT)
            ));
        }
    }
    if w.get("enable_fog").bool() {
        parts.push("Fog".into());
    }
    if !parts.is_empty() {
        lines.push(parts.join("   "));
    }
    lines
}

fn read_entry<R: Read + std::io::Seek>(z: &mut zip::ZipArchive<R>, name: &str) -> Option<String> {
    let mut f = z.by_name(name).ok()?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}

/// One image entry of a .miz (briefing picture or kneeboard page).
pub fn read_image(miz: &Path, entry: &str) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(File::open(miz).ok()?).ok()?;
    let mut f = z.by_name(entry).ok()?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).ok()?;
    Some(b)
}

fn is_image(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, e)| IMAGE_EXT.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Read a mission. `unit`: the slot to brief (0 = the Player unit or the first slot).
/// `terrain`: theatre id → the map's folder in the DCS install, for airfield names and frequencies.
pub fn read(
    miz: &Path,
    unit: i64,
    terrain: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<Mission, String> {
    let file = File::open(miz).map_err(|e| format!("{}: {e}", miz.display()))?;
    let mut z = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", miz.display()))?;
    let key = {
        let f = z
            .by_name("mission")
            .map_err(|_| "no 'mission' in the file".to_string())?;
        format!("{:08x}{:x}", f.crc32(), f.size())
    };
    let text = read_entry(&mut z, "mission").unwrap_or_default();
    let mut root = lua::parse_assignments(&text).map_err(|e| e.to_string())?;
    let mission = root.remove("mission").ok_or("no mission table")?;
    let dict = read_entry(&mut z, "l10n/DEFAULT/dictionary")
        .and_then(|t| lua::parse_assignments(&t).ok())
        .and_then(|mut r| r.remove("dictionary"))
        .unwrap_or(Value::Nil);
    let resources = read_entry(&mut z, "l10n/DEFAULT/mapResource")
        .and_then(|t| lua::parse_assignments(&t).ok())
        .and_then(|mut r| r.remove("mapResource"))
        .unwrap_or(Value::Nil);
    let names: Vec<String> = z
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .collect();

    let cx = Ctx {
        mission: &mission,
        dict: &dict,
    };
    let m = &mission;
    let mut d = Mission {
        key,
        file: miz.display().to_string(),
        ..Default::default()
    };
    d.title = cx.text(m.get("sortie"));
    if d.title.is_empty() {
        d.title = miz
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    d.theatre = m.get("theatre").str().unwrap_or("").to_string();
    let start = m.get("start_time").num().unwrap_or(0.0);
    let date = m.get("date");
    if !date.is_nil() {
        let n = |k: &str| date.get(k).num().unwrap_or(0.0) as i64;
        d.when = format!(
            "{:04}-{:02}-{:02}  {} local",
            n("Year"),
            n("Month"),
            n("Day"),
            hhmm(start)
        );
    }
    d.weather = weather(m);
    d.situation = cx.text(m.get("descriptionText"));

    // ---- the player: chosen slot, else skill "Player", else the first Client slot
    let groups = cx.groups();
    let mut player: Option<(&str, &Value, &Value)> = None;
    let mut first_client = None;
    for (side, _, g) in &groups {
        for u in g.get("units").items() {
            let skill = u.get("skill").str().unwrap_or("");
            let id = u.get("unitId").num().unwrap_or(-1.0) as i64;
            if skill == "Client" {
                let label = format!(
                    "{}  {}  ({})",
                    callsign(u.get("callsign")),
                    cx.text(g.get("name")),
                    display_name(u.get("type").str().unwrap_or(""))
                );
                d.slots.push(Slot { unit: id, label });
                first_client.get_or_insert((*side, *g, u));
            }
            if unit != 0 && id == unit && matches!(skill, "Player" | "Client") {
                player = Some((side, g, u));
            }
            if skill == "Player" && player.is_none() {
                player = Some((side, g, u));
            }
        }
    }
    let player = player.or(first_client);
    let side = player.map(|p| p.0).unwrap_or("blue");
    let task_key = match side {
        "red" => "descriptionRedTask",
        "neutrals" => "descriptionNeutralsTask",
        _ => "descriptionBlueTask",
    };
    d.task = cx.text(m.get(task_key));

    // briefing pictures for the player's side
    let pic_key = match side {
        "red" => "pictureFileNameR",
        "neutrals" => "pictureFileNameN",
        _ => "pictureFileNameB",
    };
    for v in m.get(pic_key).items() {
        if let Some(r) = v.str() {
            let file = resources.get(r).str().unwrap_or(r);
            let entry = format!("l10n/DEFAULT/{file}");
            if names.contains(&entry) && is_image(&entry) {
                d.pictures.push(entry);
            }
        }
    }

    let units: HashMap<i64, (&Value, &Value)> = groups
        .iter()
        .flat_map(|(_, _, g)| {
            g.get("units")
                .items()
                .into_iter()
                .map(move |u| (u.get("unitId").num().unwrap_or(-1.0) as i64, (*g, u)))
        })
        .collect();
    let terrain_dir = terrain(&d.theatre);
    let fields: std::sync::Arc<Airfields> = match &terrain_dir {
        Some(t) => airfields::of_map(t),
        None => Default::default(),
    };
    let proj = terrain_dir.as_deref().and_then(geo::of_map);
    let geo_of = |x: f64, y: f64| proj.map(|p| p.to_geo(x, y));
    d.map_airfields = fields
        .values()
        .filter_map(|a| {
            let (x, y) = a.pos?;
            Some(Spot {
                name: a.name.clone(),
                x,
                y,
                geo: geo_of(x, y),
            })
        })
        .collect();
    let place_name = |p: &Value| -> String {
        if let Some(id) = p.get("airdromeId").num() {
            let id = id as i64;
            return fields
                .get(&id)
                .map(|a| a.name.clone())
                .unwrap_or(format!("Airfield {id}"));
        }
        if let Some(link) = p.get("linkUnit").num()
            && let Some((g, u)) = units.get(&(link as i64))
        {
            let n = cx.text(u.get("name"));
            return if n.is_empty() {
                cx.text(g.get("name"))
            } else {
                n
            };
        }
        String::new()
    };

    let mut own_group: Option<&Value> = None;
    if let Some((_, g, u)) = player {
        own_group = Some(g);
        let t = u.get("type").str().unwrap_or("");
        d.aircraft_type = t.to_string();
        d.aircraft = display_name(t);
        d.unit = u.get("unitId").num().unwrap_or(0.0) as i64;
        d.flight = cx.text(g.get("name"));
        d.callsign = callsign(u.get("callsign"));
        if let Some(f) = g.get("frequency").num() {
            d.group_freq = mhz(f, g.get("modulation").num().unwrap_or(0.0) as i64);
        }
        for w in g.get("units").items() {
            d.members.push(Member {
                callsign: callsign(w.get("callsign")),
                name: cx.text(w.get("name")),
                you: std::ptr::eq(w, u),
            });
        }
        let p = u.get("payload");
        if let Some(fuel) = p.get("fuel").num() {
            d.loadout
                .push(format!("Fuel {} lb", thousands(fuel * KG_TO_LB)));
        }
        let mut cm = Vec::new();
        if let Some(c) = p.get("chaff").num() {
            cm.push(format!("Chaff {c:.0}"));
        }
        if let Some(f) = p.get("flare").num() {
            cm.push(format!("Flares {f:.0}"));
        }
        if let Some(g) = p.get("gun").num() {
            cm.push(format!("Gun {g:.0}%"));
        }
        if !cm.is_empty() {
            d.loadout.push(cm.join("   "));
        }

        // ---- flight plan
        let bull = m.get("coalition").get(side).get("bullseye");
        if let (Some(x), Some(y)) = (bull.get("x").num(), bull.get("y").num()) {
            d.bullseye = Some(Spot {
                name: "Bullseye".into(),
                x,
                y,
                geo: geo_of(x, y),
            });
        }
        let points = g.get("route").get("points").items();
        let mut total = 0.0;
        let mut prev: Option<(f64, f64)> = None;
        let mut ends: Vec<(&str, &Value)> = Vec::new();
        for (i, p) in points.iter().enumerate() {
            let (x, y) = (
                p.get("x").num().unwrap_or(0.0),
                p.get("y").num().unwrap_or(0.0),
            );
            let kind_raw = p.get("type").str().unwrap_or("");
            let ground = kind_raw.starts_with("TakeOff") || kind_raw.starts_with("Land");
            let mut name = cx.text(p.get("name"));
            if name.is_empty() {
                name = place_name(p);
            }
            let kind = match kind_raw {
                "TakeOff" | "TakeOffParking" | "TakeOffGround" => "Takeoff",
                "TakeOffParkingHot" | "TakeOffGroundHot" => "Takeoff (hot)",
                "Land" => "Landing",
                "LandingReFuAr" => "Land/refuel",
                _ => "",
            };
            if kind_raw.starts_with("TakeOff") {
                ends.push(("Departure", p));
            } else if kind_raw.starts_with("Land") {
                ends.push(("Arrival", p));
            }
            let alt = p.get("alt").num().unwrap_or(0.0) * M_TO_FT;
            let agl = p.get("alt_type").str() == Some("RADIO");
            let mut wp = Waypoint {
                num: i,
                name,
                kind: kind.into(),
                x,
                y,
                geo: geo_of(x, y),
                ..Default::default()
            };
            if !ground {
                wp.alt = format!("{}{}", thousands(alt), if agl { " AGL" } else { "" });
                wp.speed = format!("{:.0}", p.get("speed").num().unwrap_or(0.0) * MS_TO_KT);
            }
            if let Some((px, py)) = prev {
                let (dx, dy) = (x - px, y - py);
                let metres = dx.hypot(dy);
                total += metres;
                wp.hdg = format!("{:03.0}", bearing(dx, dy));
                wp.dist = format!("{:.1}", metres / M_PER_NM);
            }
            if let Some(eta) = p.get("ETA").num() {
                wp.eta = hhmm(start + eta);
                if p.get("ETA_locked").bool() && i > 0 {
                    wp.eta.push_str(" *");
                }
            }
            if let (Some(bx), Some(by)) = (bull.get("x").num(), bull.get("y").num()) {
                let (bx, by) = (x - bx, y - by);
                wp.bull = format!("{:03.0}/{:.0}", bearing(bx, by), bx.hypot(by) / M_PER_NM);
            }
            d.waypoints.push(wp);
            prev = Some((x, y));
        }
        d.total = format!("{:.0} nm", total / M_PER_NM);

        let mut seen = HashSet::new();
        for (role, p) in ends {
            if let Some(id) = p.get("airdromeId").num() {
                let id = id as i64;
                if !seen.insert((role, id)) {
                    continue;
                }
                let a = fields.get(&id).cloned().unwrap_or(airfields::Airfield {
                    name: format!("Airfield {id}"),
                    ..Default::default()
                });
                d.places.push(Place {
                    role: role.into(),
                    name: a.name,
                    tower: a.tower.join(" / "),
                    nav: a.nav.join(", "),
                });
            } else if p.get("linkUnit").num().is_some() {
                d.places.push(Place {
                    role: role.into(),
                    name: place_name(p),
                    tower: String::new(),
                    nav: "see support list".into(),
                });
            }
        }
    }

    // ---- coalition assets with something to dial
    let mut labels: BTreeMap<String, String> = BTreeMap::new();
    if !d.group_freq.is_empty() {
        labels.insert(d.group_freq.clone(), format!("{} (own flight)", d.flight));
    }
    for (c, cat, g) in &groups {
        if player.is_some() && *c != side {
            continue;
        }
        if own_group.is_some_and(|o| std::ptr::eq(o, *g)) {
            continue;
        }
        let actions = first_actions(g);
        let task = g.get("task").str().unwrap_or("");
        let first_unit = g
            .get("units")
            .items()
            .first()
            .copied()
            .unwrap_or(&Value::Nil);
        let mut nav: Vec<String> = Vec::new();
        let mut freq = String::new();
        for (id, prm) in &actions {
            let modulation = prm.get("modulation").num().unwrap_or(0.0) as i64;
            match *id {
                "ActivateBeacon" => {
                    if let Some(ch) = prm.get("channel").num() {
                        let mode = prm.get("modeChannel").str().unwrap_or("X");
                        let cs = prm.get("callsign").str().unwrap_or("");
                        nav.push(format!("TACAN {ch:.0}{mode} {cs}").trim().to_string());
                    }
                }
                "ActivateICLS" => {
                    if let Some(ch) = prm.get("channel").num() {
                        nav.push(format!("ICLS {ch:.0}"));
                    }
                }
                "ActivateLink4" => {
                    if let Some(f) = prm.get("frequency").num() {
                        nav.push(format!("Link 4 {}", hz(f, 0)));
                    }
                }
                "ActivateACLS" => nav.push("ACLS".into()),
                "SetFrequency" => {
                    if let Some(f) = prm.get("frequency").num() {
                        freq = hz(f, modulation);
                    }
                }
                _ => {}
            }
        }
        if matches!(*cat, "plane" | "helicopter")
            && freq.is_empty()
            && let Some(f) = g.get("frequency").num()
        {
            freq = mhz(f, g.get("modulation").num().unwrap_or(0.0) as i64);
        }
        if *cat == "ship"
            && freq.is_empty()
            && let Some(f) = first_unit.get("frequency").num().filter(|f| *f > 0.0)
        {
            freq = hz(f, first_unit.get("modulation").num().unwrap_or(0.0) as i64);
        }
        let is_carrier = *cat == "ship"
            && nav
                .iter()
                .any(|n| n.starts_with("TACAN") || n.starts_with("ICLS"));
        let role = if task == "Refueling" {
            "Tanker"
        } else if task == "AWACS" {
            "AWACS"
        } else if is_carrier {
            "Carrier/ship"
        } else if *cat == "ship" {
            continue; // plain ships: nothing to dial
        } else if actions.iter().any(|(a, _)| *a == "SetFrequency") {
            "Radio"
        } else if matches!(*cat, "plane" | "helicopter") && !nav.is_empty() {
            "Flight"
        } else {
            continue;
        };
        if is_carrier {
            // Base recovery course: the ship's first leg.
            let pts = g.get("route").get("points").items();
            if pts.len() >= 2 {
                let dx =
                    pts[1].get("x").num().unwrap_or(0.0) - pts[0].get("x").num().unwrap_or(0.0);
                let dy =
                    pts[1].get("y").num().unwrap_or(0.0) - pts[0].get("y").num().unwrap_or(0.0);
                if dx.hypot(dy) > 100.0 {
                    nav.push(format!("BRC {:03.0}°T", bearing(dx, dy)));
                }
            }
        }
        let mut name = cx.text(g.get("name"));
        let cs = callsign(first_unit.get("callsign"));
        if !cs.is_empty() && matches!(*cat, "plane" | "helicopter") {
            let squash = |s: &str| s.replace(' ', "").to_lowercase();
            name = if !name.is_empty() && !squash(&name).contains(&squash(&cs)) {
                format!("{cs}  ({name})")
            } else {
                cs
            };
        }
        if *cat == "ship"
            && let Some(t) = first_unit.get("type").str()
        {
            name = format!("{name}  [{t}]");
        }
        if freq.is_empty() && nav.is_empty() {
            continue;
        }
        if !freq.is_empty() {
            labels
                .entry(freq.clone())
                .or_insert_with(|| name.split("  ").next().unwrap_or("").to_string());
        }
        d.assets.push(Asset {
            role: role.into(),
            name,
            freq,
            nav: nav.join(", "),
        });
    }
    let order = |r: &str| match r {
        "Carrier/ship" => 0,
        "Tanker" => 1,
        "AWACS" => 2,
        "Radio" => 3,
        "Flight" => 4,
        _ => 9,
    };
    d.assets
        .sort_by(|a, b| (order(&a.role), &a.name).cmp(&(order(&b.role), &b.name)));
    for p in &d.places {
        for f in p.tower.split(" / ").filter(|f| !f.is_empty()) {
            labels
                .entry(f.to_string())
                .or_insert_with(|| format!("{} tower", p.name));
        }
    }
    labels
        .entry("243.00".into())
        .or_insert_with(|| "Guard".into());
    labels
        .entry("121.50".into())
        .or_insert_with(|| "Guard (VHF)".into());

    if let Some((_, _, u)) = player {
        for (n, radio) in indexed(u.get("Radio")) {
            let modulations = radio.get("modulations");
            let names = radio.get("channelsNames");
            let mut channels = Vec::new();
            let mut freqs = Vec::new();
            for (i, f) in indexed(radio.get("channels")) {
                let Some(f) = f.num() else { continue };
                freqs.push(f);
                let modulation = modulations.get(&i.to_string()).num().unwrap_or(0.0) as i64;
                let freq = mhz(f, modulation);
                let label = names
                    .get(&i.to_string())
                    .str()
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        labels
                            .get(freq.trim_end_matches(" FM"))
                            .cloned()
                            .unwrap_or_default()
                    });
                channels.push(Channel { ch: i, freq, label });
            }
            if !channels.is_empty() {
                d.presets.push(Preset {
                    name: radio_name(&d.aircraft_type, n, &freqs),
                    channels,
                });
            }
        }
    }

    // ---- every airfield of the map (divert options)
    let mut all: Vec<airfields::Airfield> = fields
        .values()
        .filter(|a| !a.name.is_empty())
        .cloned()
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    d.airfields = all;

    // ---- the mission's own kneeboard pages: common, then this aircraft's
    let common = "KNEEBOARD/IMAGES/".to_string();
    let own = format!("KNEEBOARD/{}/IMAGES/", d.aircraft_type);
    for prefix in [&common, &own] {
        let mut pages: Vec<&String> = names
            .iter()
            .filter(|n| n.starts_with(prefix.as_str()) && n.len() > prefix.len() && is_image(n))
            .collect();
        pages.sort_by(|a, b| crate::natural_cmp(a, b));
        d.kneeboard.extend(pages.into_iter().cloned());
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MISSION: &str = r#"
mission = {
    ["sortie"] = "DictKey_sortie_1",
    ["theatre"] = "Caucasus",
    ["start_time"] = 28800,
    ["date"] = { ["Day"] = 8, ["Year"] = 2019, ["Month"] = 8, },
    ["descriptionText"] = "Line one\nLine \"two\"",
    ["descriptionBlueTask"] = "Bomb the bridge",
    ["pictureFileNameB"] = { [1] = "ResKey_Pic_1", },
    ["weather"] = { ["qnh"] = 760, ["wind"] = { ["atGround"] = { ["speed"] = 5, ["dir"] = 90, }, }, },
    ["coalition"] = {
        ["blue"] = {
            ["bullseye"] = { ["x"] = 0, ["y"] = 0, },
            ["country"] = {
                [1] = {
                    ["plane"] = { ["group"] = {
                        [1] = {
                            ["name"] = "Hornets", ["frequency"] = 305, ["modulation"] = 0,
                            ["units"] = { [1] = { ["unitId"] = 1, ["type"] = "FA-18C_hornet",
                                ["skill"] = "Player", ["name"] = "Me",
                                ["payload"] = { ["fuel"] = 4900, ["chaff"] = 60, ["flare"] = 30, },
                                ["callsign"] = { [1] = 4, [2] = 1, [3] = 1, ["name"] = "Colt11", },
                                ["Radio"] = { [1] = { ["channels"] = { [1] = 305, [2] = 251, [3] = 262, },
                                                      ["modulations"] = { [1] = 0, [2] = 0, [3] = 0, }, }, },
                            }, },
                            ["route"] = { ["points"] = {
                                [1] = { ["x"] = 0, ["y"] = 0, ["alt"] = 0, ["type"] = "TakeOffParking",
                                        ["airdromeId"] = 24, ["ETA"] = 0, },
                                [2] = { ["x"] = 18520, ["y"] = 0, ["alt"] = 3048, ["alt_type"] = "BARO",
                                        ["speed"] = 231.5, ["type"] = "Turning Point", ["name"] = "IP",
                                        ["ETA"] = 300, ["ETA_locked"] = true, },
                            }, },
                        },
                        [2] = {
                            ["name"] = "Arco", ["task"] = "Refueling", ["frequency"] = 251,
                            ["units"] = { [1] = { ["unitId"] = 2, ["type"] = "KC135MPRS", ["skill"] = "High",
                                ["callsign"] = { [1] = 2, [2] = 1, [3] = 1, ["name"] = "Arco11", }, }, },
                            ["route"] = { ["points"] = { [1] = { ["x"] = 0, ["y"] = 0,
                                ["task"] = { ["params"] = { ["tasks"] = { [1] = { ["params"] = { ["action"] = {
                                    ["id"] = "ActivateBeacon",
                                    ["params"] = { ["channel"] = 45, ["modeChannel"] = "Y", ["callsign"] = "ARC", },
                                }, }, }, }, }, },
                            }, }, },
                        },
                    }, },
                },
            },
        },
    },
}
"#;

    #[test]
    fn reads_a_mission() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("dtk-miz-{}", std::process::id()));
        let terrain = dir.join("Caucasus");
        std::fs::create_dir_all(&terrain).unwrap();
        std::fs::write(terrain.join("Radio.lua"), "radio = {\n\t{\n\t\t-- Kobuleti\n\t\tradioId = 'airfield24_0';\n\t\tfrequency = {[UHF] = {MODULATIONTYPE_AM, 262000000.000000}, [VHF_HI] = {MODULATIONTYPE_AM, 133000000.000000}};\n\t\tsceneObjects = {};\n\t};\n}\n").unwrap();
        std::fs::write(terrain.join("Beacons.lua"), "beacons = {\n\t{\n\t\tdisplay_name = _('Kobuleti');\n\t\tbeaconId = 'airfield24_1';\n\t\ttype = BEACON_TYPE_TACAN;\n\t\tcallsign = 'KBL';\n\t\tchannel = 67;\n\t};\n}\n").unwrap();
        let miz = dir.join("test.miz");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&miz).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("mission", o).unwrap();
        z.write_all(MISSION.as_bytes()).unwrap();
        z.start_file("l10n/DEFAULT/dictionary", o).unwrap();
        z.write_all(br#"dictionary = { ["DictKey_sortie_1"] = "Bridge Strike", }"#)
            .unwrap();
        z.start_file("l10n/DEFAULT/mapResource", o).unwrap();
        z.write_all(br#"mapResource = { ["ResKey_Pic_1"] = "target.jpg", }"#)
            .unwrap();
        for f in [
            "l10n/DEFAULT/target.jpg",
            "KNEEBOARD/IMAGES/10_b.png",
            "KNEEBOARD/IMAGES/2_a.png",
            "KNEEBOARD/FA-18C_hornet/IMAGES/c.png",
            "KNEEBOARD/F-16C_50/IMAGES/viper.png",
        ] {
            z.start_file(f, o).unwrap();
            z.write_all(b"x").unwrap();
        }
        z.finish().unwrap();

        let t = terrain.clone();
        let d = read(&miz, 0, &move |th: &str| {
            (th == "Caucasus").then(|| t.clone())
        })
        .unwrap();
        assert_eq!(d.title, "Bridge Strike");
        assert_eq!(
            (d.callsign.as_str(), d.aircraft.as_str()),
            ("Colt 1-1", "F/A-18C")
        );
        assert_eq!(d.task, "Bomb the bridge");
        assert_eq!(d.situation, "Line one\nLine \"two\"");
        assert_eq!(d.when, "2019-08-08  08:00 local");
        assert!(d.weather[0].contains("SFC 270°/10 kt"), "{:?}", d.weather); // shown "from"
        assert_eq!(d.loadout, ["Fuel 10,803 lb", "Chaff 60   Flares 30"]);
        let w = &d.waypoints[1];
        assert_eq!(
            (
                w.name.as_str(),
                w.alt.as_str(),
                w.speed.as_str(),
                w.hdg.as_str(),
                w.dist.as_str(),
                w.eta.as_str(),
                w.bull.as_str()
            ),
            ("IP", "10,000", "450", "000", "10.0", "08:05 *", "000/10")
        );
        assert_eq!(d.waypoints[0].name, "Kobuleti");
        assert_eq!(d.assets.len(), 1);
        assert_eq!(
            (
                d.assets[0].role.as_str(),
                d.assets[0].freq.as_str(),
                d.assets[0].nav.as_str()
            ),
            ("Tanker", "251.00", "TACAN 45Y ARC")
        );
        assert_eq!(d.presets[0].name, "COMM 1");
        let c = &d.presets[0].channels;
        assert_eq!(
            (
                c[0].label.as_str(),
                c[1].label.as_str(),
                c[2].label.as_str()
            ),
            ("Hornets (own flight)", "Arco 1-1", "Kobuleti tower")
        );
        assert_eq!(
            (
                d.places[0].name.as_str(),
                d.places[0].tower.as_str(),
                d.places[0].nav.as_str()
            ),
            ("Kobuleti", "262.00 / 133.00", "TACAN 67X KBL")
        );
        assert_eq!(d.pictures, ["l10n/DEFAULT/target.jpg"]);
        assert_eq!(
            d.kneeboard,
            [
                "KNEEBOARD/IMAGES/2_a.png",
                "KNEEBOARD/IMAGES/10_b.png",
                "KNEEBOARD/FA-18C_hornet/IMAGES/c.png"
            ]
        );
        assert_eq!(
            read_image(&miz, "KNEEBOARD/IMAGES/2_a.png").as_deref(),
            Some(&b"x"[..])
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn aircraft_and_radio_names() {
        assert_eq!(super::display_name("F-16C_50"), "F-16C");
        assert_eq!(super::display_name("F-15ESE"), "F-15E");
        assert_eq!(super::display_name("F-14B"), "F-14B");
        assert_eq!(super::display_name("Ka-50_3"), "Ka-50");
        assert_eq!(super::display_name("MiG-29A"), "MiG-29A");
        let uhf = [251.0, 305.0];
        assert_eq!(super::radio_name("FA-18C_hornet", 2, &uhf), "COMM 2");
        assert_eq!(super::radio_name("F-16C_50", 1, &uhf), "COM 1 (UHF)");
        assert_eq!(super::radio_name("F-16C_50", 2, &[]), "COM 2 (VHF)");
        assert_eq!(super::radio_name("F-14B", 1, &uhf), "UHF (ARC-159)");
        assert_eq!(super::radio_name("F-14A-135-GR", 2, &[]), "V/UHF (ARC-182)");
        assert_eq!(super::radio_name("F-15ESE", 1, &uhf), "Radio 1 (UHF)");
        assert_eq!(
            super::radio_name("A-10C_2", 3, &[30.0, 40.5]),
            "Radio 3 (FM)"
        );
        assert_eq!(
            super::radio_name("UH-1H", 2, &[124.0, 131.0]),
            "Radio 2 (VHF)"
        );
        assert_eq!(
            super::radio_name("x", 1, &[124.0, 251.0]),
            "Radio 1 (V/UHF)"
        );
        assert_eq!(super::radio_name("x", 1, &[]), "Radio 1");
    }

    #[test]
    fn formats() {
        assert_eq!(mhz(255.0, 0), "255.00");
        assert_eq!(mhz(127.525, 0), "127.525");
        assert_eq!(mhz(30.0, 1), "30.00 FM");
        assert_eq!(hz(336_000_000.0, 0), "336.00");
        assert_eq!(hhmm(28800.0 + 300.0), "08:05");
        assert_eq!(thousands(13156.4), "13,156");
        assert_eq!(
            callsign(&lua::parse_assignments("c = { name = 'Colt21' }").unwrap()["c"]),
            "Colt 2-1"
        );
        assert_eq!(bearing(0.0, 1.0).round(), 90.0);
    }
}
