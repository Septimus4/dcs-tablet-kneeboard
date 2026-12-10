//! What DCS is doing, learned from files only: the current mission comes
//! from `loadMission <path>` lines in dcs.log, the install folder from its
//! `Command line:` line. A file watcher wakes us up; nothing polls.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};

#[derive(Default)]
struct Inner {
    generation: u64,
    mission: Option<PathBuf>,
    dcs: Option<PathBuf>,
    log_offset: u64,
    log_created: Option<std::time::SystemTime>,
    partial: Vec<u8>,
}

pub struct Live {
    pub saved: PathBuf,
    dcs_fallback: Option<PathBuf>,
    inner: Mutex<Inner>,
    changed: Condvar,
}

impl Live {
    pub fn new(saved: PathBuf, dcs_arg: Option<PathBuf>) -> Arc<Live> {
        let fallback = dcs_arg.clone().or_else(crate::paths::dcs_guess);
        let live = Arc::new(Live {
            saved,
            dcs_fallback: fallback,
            inner: Mutex::new(Inner {
                generation: 1,
                dcs: dcs_arg,
                ..Default::default()
            }),
            changed: Condvar::new(),
        });
        live.scan_log();
        live
    }

    pub fn log_path(&self) -> PathBuf {
        self.saved.join("Logs").join("dcs.log")
    }

    pub fn generation(&self) -> u64 {
        self.inner.lock().unwrap().generation
    }

    pub fn mission(&self) -> Option<PathBuf> {
        self.inner.lock().unwrap().mission.clone()
    }

    pub fn dcs(&self) -> Option<PathBuf> {
        self.inner
            .lock()
            .unwrap()
            .dcs
            .clone()
            .or_else(|| self.dcs_fallback.clone())
    }

    pub fn bump(&self) {
        let mut i = self.inner.lock().unwrap();
        i.generation += 1;
        self.changed.notify_all();
    }

    /// Wait until something changes (or `timeout`); returns the generation.
    pub fn wait(&self, seen: u64, timeout: Duration) -> u64 {
        let i = self.inner.lock().unwrap();
        let (i, _) = self
            .changed
            .wait_timeout_while(i, timeout, |i| i.generation == seen)
            .unwrap();
        i.generation
    }

    /// Read what dcs.log gained since last time.
    pub fn scan_log(&self) {
        let path = self.log_path();
        let Ok(mut f) = File::open(&path) else { return };
        let meta = f.metadata().ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let created = meta.and_then(|m| m.created().ok());
        let mut i = self.inner.lock().unwrap();
        if len < i.log_offset || created != i.log_created {
            i.log_created = created;
            // DCS started again: a new log.
            i.log_offset = 0;
            i.partial.clear();
        }
        if len == i.log_offset || f.seek(SeekFrom::Start(i.log_offset)).is_err() {
            return;
        }
        let mut new = Vec::new();
        if f.read_to_end(&mut new).is_err() {
            return;
        }
        i.log_offset += new.len() as u64;
        let mut buf = std::mem::take(&mut i.partial);
        buf.extend_from_slice(&new);
        let cut = buf
            .iter()
            .rposition(|&b| b == b'\n')
            .map(|p| p + 1)
            .unwrap_or(0);
        i.partial = buf.split_off(cut);
        let mut changed = false;
        for line in String::from_utf8_lossy(&buf).lines() {
            if let Some(m) = mission_path(line) {
                crate::log(&format!("Mission loaded: {}", m.display()));
                i.mission = Some(m);
                changed = true;
            } else if line.contains("Command line:")
                && let Some(d) = crate::paths::dcs_from_log_line(line)
            {
                i.dcs = Some(d);
            }
        }
        if changed {
            i.generation += 1;
            self.changed.notify_all();
        }
    }

    /// Watch Saved Games: dcs.log (missions) and Kneeboard (pages added or removed).
    pub fn watch(self: &Arc<Self>) {
        let (tx, rx) = mpsc::channel();
        let mut watcher =
            match notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
                if let Ok(e) = r {
                    let _ = tx.send(e.paths);
                }
            }) {
                Ok(w) => w,
                Err(e) => {
                    crate::log(&format!(
                        "No file watcher ({e}): refresh the tablet by hand."
                    ));
                    return;
                }
            };
        if let Err(e) = watcher.watch(&self.saved, RecursiveMode::Recursive) {
            crate::log(&format!(
                "Can't watch {} ({e}): refresh the tablet by hand.",
                self.saved.display()
            ));
            return;
        }
        let live = self.clone();
        std::thread::spawn(move || {
            let _keep = watcher;
            let kneeboard = live.saved.join("Kneeboard");
            let log = live.log_path();
            while let Ok(first) = rx.recv() {
                // A burst of events (DCS writing its log) becomes one pass.
                let mut paths: Vec<PathBuf> = first;
                while let Ok(more) = rx.recv_timeout(Duration::from_millis(250)) {
                    paths.extend(more);
                }
                if paths.iter().any(|p| same_file(p, &log)) {
                    live.scan_log();
                }
                if paths.iter().any(|p| p.starts_with(&kneeboard)) {
                    live.bump();
                }
            }
        });
    }
}

/// `Dispatcher (Main): loadMission C:\...\tempMission.miz` → the path.
/// The later `loadMission Done: Control passed to the player` is not one.
fn mission_path(line: &str) -> Option<PathBuf> {
    let p = line.find("loadMission ")?;
    let rest = line[p + "loadMission ".len()..].trim().trim_matches('"');
    let lower = rest.to_ascii_lowercase();
    (lower.ends_with(".miz") || lower.ends_with(".trk")).then(|| PathBuf::from(rest))
}

fn same_file(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn follows_the_log() {
        let saved = std::env::temp_dir().join(format!("dtk-live-{}", std::process::id()));
        std::fs::create_dir_all(saved.join("Logs")).unwrap();
        let log = saved.join("Logs").join("dcs.log");
        std::fs::write(
            &log,
            "x INFO Dispatcher (Main): loadMission C:\\a\\one.miz\r\n",
        )
        .unwrap();
        let live = Live::new(saved.clone(), Some(saved.clone()));
        assert_eq!(live.mission(), Some(PathBuf::from("C:\\a\\one.miz")));
        let g = live.generation();
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(
            f,
            "x INFO Dispatcher (Main): loadMission Done: Control passed to the player\r"
        )
        .unwrap();
        write!(f, "x INFO Dispatcher (Main): loadMiss").unwrap();
        live.scan_log();
        assert_eq!(live.generation(), g); // half a line: nothing yet
        writeln!(f, "ion C:\\a\\two.miz\r").unwrap();
        live.scan_log();
        assert_eq!(live.mission(), Some(PathBuf::from("C:\\a\\two.miz")));
        assert_eq!(live.generation(), g + 1);
        std::fs::write(&log, "new log\n").unwrap(); // DCS restarted
        live.scan_log();
        assert_eq!(live.mission(), Some(PathBuf::from("C:\\a\\two.miz")));
        let _ = std::fs::remove_dir_all(saved);
    }
}
