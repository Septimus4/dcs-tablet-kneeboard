//! Map coordinates to latitude/longitude and MGRS.
//!
//! Every DCS map is a transverse Mercator projection of WGS 84. Its
//! settings sit in an encrypted file, but each beacon in the map's
//! Beacons.lua gives both its map position and its latitude/longitude, so
//! the projection is worked out from those: no table to keep up to date,
//! and new maps work as they come.

use regex_lite::Regex;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const A: f64 = 6_378_137.0;
const F: f64 = 1.0 / 298.257_223_563;
const K0: f64 = 0.9996;

/// Krüger series constants (Karney 2011), to 6th order in n: millimetre
/// accuracy far beyond the width of any map.
struct Series {
    a: f64,
    e: f64,
    alpha: [f64; 6],
    beta: [f64; 6],
}

fn series() -> &'static Series {
    static S: OnceLock<Series> = OnceLock::new();
    S.get_or_init(|| {
        let n = F / (2.0 - F);
        let (n2, n3, n4, n5, n6) = (n * n, n.powi(3), n.powi(4), n.powi(5), n.powi(6));
        Series {
            a: A / (1.0 + n) * (1.0 + n2 / 4.0 + n4 / 64.0 + n6 / 256.0),
            e: (F * (2.0 - F)).sqrt(),
            alpha: [
                n / 2.0 - 2.0 * n2 / 3.0 + 5.0 * n3 / 16.0 + 41.0 * n4 / 180.0 - 127.0 * n5 / 288.0
                    + 7891.0 * n6 / 37800.0,
                13.0 * n2 / 48.0 - 3.0 * n3 / 5.0 + 557.0 * n4 / 1440.0 + 281.0 * n5 / 630.0
                    - 1_983_433.0 * n6 / 1_935_360.0,
                61.0 * n3 / 240.0 - 103.0 * n4 / 140.0
                    + 15061.0 * n5 / 26880.0
                    + 167_603.0 * n6 / 181_440.0,
                49561.0 * n4 / 161_280.0 - 179.0 * n5 / 168.0 + 6_601_661.0 * n6 / 7_257_600.0,
                34729.0 * n5 / 80640.0 - 3_418_889.0 * n6 / 1_995_840.0,
                212_378_941.0 * n6 / 319_334_400.0,
            ],
            beta: [
                n / 2.0 - 2.0 * n2 / 3.0 + 37.0 * n3 / 96.0 - n4 / 360.0 - 81.0 * n5 / 512.0
                    + 96199.0 * n6 / 604_800.0,
                n2 / 48.0 + n3 / 15.0 - 437.0 * n4 / 1440.0 + 46.0 * n5 / 105.0
                    - 1_118_711.0 * n6 / 3_870_720.0,
                17.0 * n3 / 480.0 - 37.0 * n4 / 840.0 - 209.0 * n5 / 4480.0 + 5569.0 * n6 / 90720.0,
                4397.0 * n4 / 161_280.0 - 11.0 * n5 / 504.0 - 830_251.0 * n6 / 7_257_600.0,
                4583.0 * n5 / 161_280.0 - 108_847.0 * n6 / 3_991_680.0,
                20_648_693.0 * n6 / 638_668_800.0,
            ],
        }
    })
}

/// Transverse Mercator, scale K0, no false origin: (easting, northing) in m.
fn forward(lat: f64, lon: f64, cm: f64) -> (f64, f64) {
    let s = series();
    let (phi, dl) = (lat.to_radians(), (lon - cm).to_radians());
    let sp = phi.sin();
    let t = (sp.atanh() - s.e * (s.e * sp).atanh()).sinh();
    let xi1 = t.atan2(dl.cos());
    let eta1 = (dl.sin() / (1.0 + t * t).sqrt()).atanh();
    let (mut xi, mut eta) = (xi1, eta1);
    for (j, a) in s.alpha.iter().enumerate() {
        let k = 2.0 * (j as f64 + 1.0);
        xi += a * (k * xi1).sin() * (k * eta1).cosh();
        eta += a * (k * xi1).cos() * (k * eta1).sinh();
    }
    (K0 * s.a * eta, K0 * s.a * xi)
}

/// The inverse of `forward`: (lat, lon) in degrees.
fn inverse(east: f64, north: f64, cm: f64) -> (f64, f64) {
    let s = series();
    let (xi, eta) = (north / (K0 * s.a), east / (K0 * s.a));
    let (mut xi1, mut eta1) = (xi, eta);
    for (j, b) in s.beta.iter().enumerate() {
        let k = 2.0 * (j as f64 + 1.0);
        xi1 -= b * (k * xi).sin() * (k * eta).cosh();
        eta1 -= b * (k * xi).cos() * (k * eta).sinh();
    }
    let tau1 = xi1.sin() / (eta1.sinh().powi(2) + xi1.cos().powi(2)).sqrt();
    let dl = eta1.sinh().atan2(xi1.cos());
    // Conformal latitude → latitude, by Newton's method.
    let e2 = s.e * s.e;
    let mut tau = tau1;
    for _ in 0..10 {
        let sigma = (s.e * (s.e * tau / (1.0 + tau * tau).sqrt()).atanh()).sinh();
        let taui = tau * (1.0 + sigma * sigma).sqrt() - sigma * (1.0 + tau * tau).sqrt();
        let d = (tau1 - taui) / (1.0 + taui * taui).sqrt() * (1.0 + (1.0 - e2) * tau * tau)
            / ((1.0 - e2) * (1.0 + tau * tau).sqrt());
        tau += d;
        if d.abs() < 1e-14 {
            break;
        }
    }
    (tau.atan().to_degrees(), cm + dl.to_degrees())
}

/// A map's projection: DCS x is north, y (z in 3D) is east.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    pub cm: f64,
    pub fe: f64,
    pub fn_: f64,
}

impl Projection {
    /// Fit to (x, y, lat, lon) points: the central meridian that fits best,
    /// with the false origin averaged. None when nothing fits within 50 m.
    pub fn fit(points: &[(f64, f64, f64, f64)]) -> Option<Projection> {
        if points.len() < 2 {
            return None;
        }
        let mean_lon = points.iter().map(|p| p.3).sum::<f64>() / points.len() as f64;
        let mut best: Option<(f64, Projection)> = None;
        for cm in (mean_lon.round() as i64 - 15)..=(mean_lon.round() as i64 + 15) {
            let cm = cm as f64;
            let tm: Vec<(f64, f64)> = points.iter().map(|p| forward(p.2, p.3, cm)).collect();
            let n = points.len() as f64;
            let fe = points.iter().zip(&tm).map(|(p, t)| p.1 - t.0).sum::<f64>() / n;
            let fn_ = points.iter().zip(&tm).map(|(p, t)| p.0 - t.1).sum::<f64>() / n;
            let rms = (points
                .iter()
                .zip(&tm)
                .map(|(p, t)| (p.1 - t.0 - fe).powi(2) + (p.0 - t.1 - fn_).powi(2))
                .sum::<f64>()
                / n)
                .sqrt();
            if best.as_ref().is_none_or(|b| rms < b.0) {
                best = Some((rms, Projection { cm, fe, fn_ }));
            }
        }
        best.filter(|b| b.0 < 50.0).map(|b| b.1)
    }

    pub fn to_geo(self, x: f64, y: f64) -> Geo {
        let (lat, lon) = inverse(y - self.fe, x - self.fn_, self.cm);
        Geo {
            lat,
            lon,
            mgrs: mgrs(lat, lon),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Geo {
    pub lat: f64,
    pub lon: f64,
    pub mgrs: String,
}

/// The map's projection, from its Beacons.lua; cached per terrain folder.
pub fn of_map(dir: &Path) -> Option<Projection> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<Projection>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(p) = cache.lock().unwrap().get(dir) {
        return *p;
    }
    let text = fs::read(dir.join("Beacons.lua"))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let p = Projection::fit(&beacon_points(&text));
    cache.lock().unwrap().insert(dir.to_path_buf(), p);
    p
}

/// (x, y, lat, lon) of each beacon that has both.
pub fn beacon_points(text: &str) -> Vec<(f64, f64, f64, f64)> {
    let re = Regex::new(
        r"position\s*=\s*\{\s*(-?[\d.]+)\s*,\s*-?[\d.]+\s*,\s*(-?[\d.]+)\s*\}[^{}]*?positionGeo\s*=\s*\{\s*latitude\s*=\s*(-?[\d.]+)\s*,\s*longitude\s*=\s*(-?[\d.]+)",
    )
    .unwrap();
    re.captures_iter(text)
        .filter_map(|c| {
            Some((
                c[1].parse().ok()?,
                c[2].parse().ok()?,
                c[3].parse().ok()?,
                c[4].parse().ok()?,
            ))
        })
        .collect()
}

/// MGRS to 1 m: `37T GG 12345 67890`.
pub fn mgrs(lat: f64, lon: f64) -> String {
    if !(-80.0..84.0).contains(&lat) {
        return String::new(); // polar: UPS, not used by any map
    }
    let mut zone = ((lon + 180.0) / 6.0).floor() as i64 % 60 + 1;
    if (56.0..64.0).contains(&lat) && (3.0..12.0).contains(&lon) {
        zone = 32;
    }
    if (72.0..84.0).contains(&lat) && (0.0..42.0).contains(&lon) {
        zone = match lon {
            l if l < 9.0 => 31,
            l if l < 21.0 => 33,
            l if l < 33.0 => 35,
            _ => 37,
        };
    }
    let band = b"CDEFGHJKLMNPQRSTUVWX"[(((lat + 80.0) / 8.0).floor() as usize).min(19)] as char;
    let cm = (zone * 6 - 183) as f64;
    let (e, n) = forward(lat, lon, cm);
    let (e, n) = (e + 500_000.0, if lat < 0.0 { n + 10_000_000.0 } else { n });
    let cols = [b"STUVWXYZ", b"ABCDEFGH", b"JKLMNPQR"][(zone % 3) as usize];
    let col = cols[((e / 100_000.0).floor() as usize).clamp(1, 8) - 1] as char;
    let rows = b"ABCDEFGHJKLMNPQRSTUV";
    let row_i = ((n / 100_000.0).floor() as i64 + if zone % 2 == 0 { 5 } else { 0 }).rem_euclid(20);
    let row = rows[row_i as usize] as char;
    format!(
        "{zone}{band} {col}{row} {:05} {:05}",
        (e.floor() as i64).rem_euclid(100_000),
        (n.floor() as i64).rem_euclid(100_000)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mgrs_reference_points() {
        assert_eq!(mgrs(0.0, 0.0), "31N AA 66021 00000");
        // On a zone's central meridian: easting 500 km, letters E (odd
        // zones) and N (even zones); rows start at F in even zones.
        assert_eq!(mgrs(0.0, 3.0), "31N EA 00000 00000");
        assert_eq!(mgrs(0.0, 9.0), "32N NF 00000 00000");
        // Southern hemisphere: northing counts from 10,000 km south.
        assert!(mgrs(-51.7, -57.8).starts_with("21F "));
    }

    #[test]
    fn round_trip() {
        for (lat, lon) in [(41.6, 41.6), (33.5, 36.3), (-51.7, -57.8), (69.0, 33.0)] {
            let cm = (lon / 3.0f64).round() * 3.0 + 4.0;
            let (e, n) = forward(lat, lon, cm);
            let (la, lo) = inverse(e, n, cm);
            assert!(
                (la - lat).abs() < 1e-9 && (lo - lon).abs() < 1e-9,
                "{la} {lo}"
            );
        }
    }

    #[test]
    fn fits_a_map_from_its_beacons() {
        // Points made with a known projection come back with it.
        let truth = Projection {
            cm: 33.0,
            fe: -99517.0,
            fn_: -4_998_115.0,
        };
        let pts: Vec<_> = [(41.6, 41.6), (43.4, 39.9), (42.2, 42.5), (44.6, 38.0)]
            .iter()
            .map(|&(lat, lon)| {
                let (e, n) = forward(lat, lon, truth.cm);
                (n + truth.fn_, e + truth.fe, lat, lon)
            })
            .collect();
        let p = Projection::fit(&pts).unwrap();
        assert_eq!(p.cm, 33.0);
        assert!((p.fe - truth.fe).abs() < 0.01 && (p.fn_ - truth.fn_).abs() < 0.01);
        let g = p.to_geo(pts[0].0, pts[0].1);
        assert!((g.lat - 41.6).abs() < 1e-9 && (g.lon - 41.6).abs() < 1e-9);
    }

    /// Against the installed maps: `DCS_TERRAINS=<...\Mods\terrains> cargo
    /// test installed_maps -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn installed_maps() {
        let root = std::env::var("DCS_TERRAINS").expect("DCS_TERRAINS");
        for d in fs::read_dir(root).unwrap().flatten() {
            let text = fs::read(d.path().join("Beacons.lua"))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            let pts = beacon_points(&text);
            let Some(p) = Projection::fit(&pts) else {
                println!("{:?}: no fit ({} points)", d.file_name(), pts.len());
                continue;
            };
            let worst = pts
                .iter()
                .map(|q| {
                    let g = p.to_geo(q.0, q.1);
                    let dn = (g.lat - q.2) * 111_320.0;
                    let de = (g.lon - q.3) * 111_320.0 * q.2.to_radians().cos();
                    dn.hypot(de)
                })
                .fold(0.0, f64::max);
            println!(
                "{:?}: cm {} fe {:.1} fn {:.1}, {} beacons, worst {:.1} m",
                d.file_name(),
                p.cm,
                p.fe,
                p.fn_,
                pts.len(),
                worst
            );
            assert!(worst < 20.0);
        }
    }

    #[test]
    fn reads_beacon_positions() {
        let text = "{\n display_name = _('Batumi');\n position = { -356584.812500, 10.030140, 618472.437500 };\n direction = -54.4;\n positionGeo = { latitude = 41.601731, longitude = 41.612203 };\n}";
        assert_eq!(
            beacon_points(text),
            [(-356584.8125, 618472.4375, 41.601731, 41.612203)]
        );
    }
}
