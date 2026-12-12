//! Airfield names, tower frequencies, TACAN and ILS of a map, read with
//! patterns from its Radio.lua and Beacons.lua (they hold code, not only data).

use regex_lite::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::mission::hz;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Airfield {
    pub name: String,
    pub tower: Vec<String>,
    pub nav: Vec<String>,
    /// Map position (x north, y east) of one of its beacons.
    #[serde(skip)]
    pub pos: Option<(f64, f64)>,
}

pub type Airfields = BTreeMap<i64, Airfield>;

/// Cached per terrain folder: the files don't change while DCS runs.
pub fn of_map(dir: &Path) -> Arc<Airfields> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Airfields>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(a) = cache.lock().unwrap().get(dir) {
        return a.clone();
    }
    let radio = fs::read(dir.join("Radio.lua")).map(|b| String::from_utf8_lossy(&b).into_owned());
    let beacons =
        fs::read(dir.join("Beacons.lua")).map(|b| String::from_utf8_lossy(&b).into_owned());
    let a = Arc::new(parse(
        &radio.unwrap_or_default(),
        &beacons.unwrap_or_default(),
    ));
    cache.lock().unwrap().insert(dir.to_path_buf(), a.clone());
    a
}

pub fn parse(radio: &str, beacons: &str) -> Airfields {
    let mut out: Airfields = BTreeMap::new();
    let block = Regex::new(r"(?s)\{\s*--\s*([^\n]+)\n(.*?)sceneObjects").unwrap();
    let radio_id = Regex::new(r"radioId\s*=\s*'airfield(\d+)_").unwrap();
    for c in block.captures_iter(radio) {
        let (name, body) = (c[1].trim().to_string(), &c[2]);
        let Some(id) = radio_id
            .captures(body)
            .and_then(|m| m[1].parse::<i64>().ok())
        else {
            continue;
        };
        let info = out.entry(id).or_insert_with(|| Airfield {
            name,
            ..Default::default()
        });
        for band in ["UHF", "VHF_HI"] {
            let re = Regex::new(&format!(
                r"\[{band}\]\s*=\s*\{{\s*MODULATIONTYPE_(\w+),\s*([\d.]+)"
            ))
            .unwrap();
            if let Some(f) = re.captures(body) {
                info.tower.push(hz(f[2].parse::<f64>().unwrap_or(0.0), 0));
            }
        }
    }

    let display = Regex::new(r"\bdisplay_name\s*=").unwrap();
    let beacon_id = Regex::new(r"beaconId\s*=\s*'airfield(\d+)_").unwrap();
    let kind = Regex::new(r"type\s*=\s*BEACON_TYPE_(\w+)").unwrap();
    let name_re = Regex::new(r"display_name\s*=\s*_\('([^']*)'\)").unwrap();
    let callsign = Regex::new(r"callsign\s*=\s*'([^']*)'").unwrap();
    let channel = Regex::new(r"channel\s*=\s*(\d+)").unwrap();
    let freq = Regex::new(r"frequency\s*=\s*([\d.]+)").unwrap();
    let direction = Regex::new(r"direction\s*=\s*(-?[\d.]+)").unwrap();
    let position =
        Regex::new(r"position\s*=\s*\{\s*(-?[\d.]+)\s*,\s*-?[\d.]+\s*,\s*(-?[\d.]+)").unwrap();
    let starts: Vec<usize> = display.find_iter(beacons).map(|m| m.start()).collect();
    for (n, &s) in starts.iter().enumerate() {
        let body = &beacons[s..starts.get(n + 1).copied().unwrap_or(beacons.len())];
        let (Some(id), Some(t)) = (beacon_id.captures(body), kind.captures(body)) else {
            continue;
        };
        let Ok(id) = id[1].parse::<i64>() else {
            continue;
        };
        let info = out.entry(id).or_default();
        if info.name.is_empty() {
            info.name = name_re
                .captures(body)
                .map(|c| c[1].to_string())
                .unwrap_or_else(|| format!("Airfield {id}"));
        }
        if info.pos.is_none()
            && let Some(p) = position.captures(body)
            && let (Ok(x), Ok(y)) = (p[1].parse(), p[2].parse())
        {
            info.pos = Some((x, y));
        }
        let cs = callsign
            .captures(body)
            .map(|c| c[1].to_string())
            .unwrap_or_default();
        match &t[1] {
            "TACAN" | "VORTAC" => {
                if let Some(ch) = channel.captures(body) {
                    info.nav
                        .push(format!("TACAN {}X {cs}", &ch[1]).trim().to_string());
                }
            }
            "ILS_LOCALIZER" => {
                if let Some(f) = freq.captures(body) {
                    let rwy = direction
                        .captures(body)
                        .and_then(|d| d[1].parse::<f64>().ok())
                        .map(|d| format!(" rwy {:03.0}°T", d.rem_euclid(360.0)))
                        .unwrap_or_default();
                    let f = hz(f[1].parse::<f64>().unwrap_or(0.0), 0);
                    info.nav
                        .push(format!("ILS {f} {cs}{rwy}").trim().to_string());
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn kobuleti() {
        let radio = "radio = {\n\t{\n\t\t-- Kobuleti\n\t\tradioId = 'airfield24_0';\n\t\tfrequency = {[UHF] = {MODULATIONTYPE_AM, 262000000.000000}, [VHF_HI] = {MODULATIONTYPE_AM, 133000000.000000}};\n\t\tsceneObjects = {};\n\t};\n}\n";
        let beacons = "beacons = {\n\t{\n\t\tdisplay_name = _('Kobuleti');\n\t\tbeaconId = 'airfield24_1';\n\t\ttype = BEACON_TYPE_TACAN;\n\t\tcallsign = 'KBL';\n\t\tchannel = 67;\n\t};\n\t{\n\t\tdisplay_name = _('Kobuleti');\n\t\tbeaconId = 'airfield24_2';\n\t\ttype = BEACON_TYPE_ILS_LOCALIZER;\n\t\tcallsign = 'IKB';\n\t\tfrequency = 111500000.000000;\n\t\tdirection = 63.5;\n\t};\n}\n";
        let a = super::parse(radio, beacons);
        let k = &a[&24];
        assert_eq!(k.name, "Kobuleti");
        assert_eq!(k.tower, ["262.00", "133.00"]);
        assert_eq!(k.nav, ["TACAN 67X KBL", "ILS 111.50 IKB rwy 064°T"]);
    }
}
