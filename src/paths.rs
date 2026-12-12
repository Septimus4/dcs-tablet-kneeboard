//! Where DCS keeps things: the Saved Games folder and the install folder.

use std::fs;
use std::path::{Path, PathBuf};

/// `Saved Games\DCS` (or `DCS.openbeta`): the one whose dcs.log was written last.
pub fn saved_games(arg: Option<PathBuf>) -> PathBuf {
    if let Some(p) = arg {
        return p;
    }
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default();
    let base = home.join("Saved Games");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for name in ["DCS", "DCS.openbeta", "DCS.release_server"] {
        let dir = base.join(name);
        if !dir.is_dir() {
            continue;
        }
        let t = fs::metadata(dir.join("Logs").join("dcs.log"))
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
            best = Some((t, dir));
        }
    }
    best.map(|(_, d)| d).unwrap_or_else(|| base.join("DCS"))
}

/// DCS install folder from a dcs.log line such as
/// `APP (Main): Command line: G:\...\DCSWorld\bin\DCS.exe --restarted`.
pub fn dcs_from_log_line(line: &str) -> Option<PathBuf> {
    let rest = &line[line.find("Command line:")? + "Command line:".len()..];
    let rest = rest.trim().trim_start_matches('"');
    let lower = rest.to_ascii_lowercase();
    let exe = lower.find("dcs.exe")?;
    let bin = Path::new(&rest[..exe]); // ...\DCSWorld\bin\  (or bin-mt)
    let root = bin.parent()?;
    root.join("Mods").is_dir().then(|| root.to_path_buf())
}

/// Fallback when dcs.log has nothing: Steam libraries, then the standalone default.
pub fn dcs_guess() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for steam in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
        let vdf = Path::new(steam)
            .join("steamapps")
            .join("libraryfolders.vdf");
        if let Ok(text) = fs::read_to_string(&vdf) {
            let re = regex_lite::Regex::new(r#""path"\s+"([^"]+)""#).unwrap();
            for c in re.captures_iter(&text) {
                let lib = c[1].replace("\\\\", "\\");
                candidates.push(
                    Path::new(&lib)
                        .join("steamapps")
                        .join("common")
                        .join("DCSWorld"),
                );
            }
        }
    }
    for drive in b'C'..=b'H' {
        let d = drive as char;
        candidates.push(PathBuf::from(format!(
            r"{d}:\SteamLibrary\steamapps\common\DCSWorld"
        )));
        candidates.push(PathBuf::from(format!(
            r"{d}:\Program Files\Eagle Dynamics\DCS World"
        )));
        candidates.push(PathBuf::from(format!(r"{d}:\DCS World")));
    }
    candidates
        .into_iter()
        .find(|p| p.join("Mods").join("terrains").is_dir())
}

/// Terrain folder of a theatre id (`Caucasus`, `PersianGulf`…), read from
/// each terrain's entry.lua (`self_ID = "..."`), falling back to the folder name.
pub fn terrain_dir(dcs: &Path, theatre: &str) -> Option<PathBuf> {
    if theatre.is_empty() {
        return None;
    }
    let terrains = dcs.join("Mods").join("terrains");
    let re = regex_lite::Regex::new(r#"self_ID\s*=\s*["']([^"']+)["']"#).unwrap();
    let mut by_name = None;
    for e in fs::read_dir(&terrains).ok()?.flatten() {
        let dir = e.path();
        if let Ok(text) = fs::read_to_string(dir.join("entry.lua"))
            && re
                .captures(&text)
                .is_some_and(|c| c[1].eq_ignore_ascii_case(theatre))
        {
            return Some(dir);
        }
        if e.file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(theatre)
        {
            by_name = Some(dir);
        }
    }
    by_name
}

/// Every installed map: its theatre id (`self_ID` in entry.lua, or the folder
/// name) and folder, sorted by id. Demo maps (DemoMods) are not installed.
pub fn terrains(dcs: &Path) -> Vec<(String, PathBuf)> {
    let re = regex_lite::Regex::new(r#"self_ID\s*=\s*["']([^"']+)["']"#).unwrap();
    let mut list: Vec<(String, PathBuf)> = fs::read_dir(dcs.join("Mods").join("terrains"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .map(|dir| {
            let id = fs::read_to_string(dir.join("entry.lua"))
                .ok()
                .and_then(|t| re.captures(&t).map(|c| c[1].to_string()))
                .unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into());
            (id, dir)
        })
        .collect();
    list.sort_by_key(|(id, _)| id.to_ascii_lowercase());
    list
}

/// A child folder matched without regard to case (`Kneeboard` / `kneeboard`).
pub fn child_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name) && e.path().is_dir())
        .map(|e| e.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_from_log() {
        let tmp = std::env::temp_dir().join("dtk-paths-test");
        fs::create_dir_all(tmp.join("DCSWorld").join("Mods")).unwrap();
        let line = format!(
            "2026-12-10 13:52:21.015 INFO    APP (Main): Command line: {}\\DCSWorld\\bin\\DCS.exe --restarted",
            tmp.display()
        );
        assert_eq!(dcs_from_log_line(&line), Some(tmp.join("DCSWorld")));
        assert_eq!(dcs_from_log_line("nothing here"), None);
    }
}
