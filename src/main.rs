//! DCS Tablet Kneeboard: your DCS kneeboard, mission briefing, flight plan
//! and radio presets on a tablet, from files only. Nothing is installed into
//! DCS, nothing is captured from the screen, no display setting changes.

mod airfields;
mod geo;
mod live;
mod lua;
mod mission;
mod paths;
mod server;

use std::cmp::Ordering;
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;

const USAGE: &str = "\
dcs-tablet-kneeboard [options]

  --port <n>          port to listen on (default 8320)
  --saved-games <dir> DCS Saved Games folder (default: Saved Games\\DCS, found automatically)
  --dcs <dir>         DCS install folder (default: read from dcs.log, else Steam)
  --read <file.miz>   print what the tablet would show for a mission, as JSON, and exit
  --help";

pub fn log(msg: &str) {
    eprintln!("- {msg}");
}

/// File-name order: `page 2` before `page 10`, ignoring case.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut nx = String::new();
                while let Some(c) = a.peek().copied().filter(char::is_ascii_digit) {
                    nx.push(c);
                    a.next();
                }
                let mut ny = String::new();
                while let Some(c) = b.peek().copied().filter(char::is_ascii_digit) {
                    ny.push(c);
                    b.next();
                }
                let (tx, ty) = (nx.trim_start_matches('0'), ny.trim_start_matches('0'));
                let o = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// The address other devices on the network reach this PC by (no packet is sent).
fn lan_ip() -> Option<std::net::IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    s.local_addr().ok().map(|a| a.ip())
}

fn print_qr(url: &str) {
    let Ok(code) = qrcode::QrCode::new(url.as_bytes()) else {
        return;
    };
    let art = code
        .render::<qrcode::render::unicode::Dense1x2>()
        .dark_color(qrcode::render::unicode::Dense1x2::Light)
        .light_color(qrcode::render::unicode::Dense1x2::Dark)
        .quiet_zone(true)
        .build();
    println!("{art}");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut port, mut saved, mut dcs, mut read) = (8320u16, None, None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).unwrap_or(port),
            "--saved-games" => saved = args.next().map(PathBuf::from),
            "--dcs" => dcs = args.next().map(PathBuf::from),
            "--read" => read = args.next().map(PathBuf::from),
            _ => {
                println!("{USAGE}");
                return;
            }
        }
    }

    let saved = paths::saved_games(saved);
    let live = live::Live::new(saved.clone(), dcs);

    if let Some(miz) = read {
        let dcs = live.dcs();
        let m = mission::read(&miz, 0, &|t: &str| {
            dcs.as_deref().and_then(|d| paths::terrain_dir(d, t))
        });
        match m {
            Ok(m) => println!("{}", serde_json::to_string_pretty(&m).unwrap_or_default()),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let server = match tiny_http::Server::http(addr) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Can't listen on port {port}: {e}\nIs it already running? Try --port 8321.");
            std::process::exit(1);
        }
    };
    let url = format!(
        "http://{}:{port}/",
        lan_ip()
            .map(|i| i.to_string())
            .unwrap_or("localhost".into())
    );
    println!("DCS Tablet Kneeboard {}", env!("CARGO_PKG_VERSION"));
    println!("  Saved Games  {}", saved.display());
    println!(
        "  DCS          {}",
        live.dcs()
            .map(|d| d.display().to_string())
            .unwrap_or("not found yet (start DCS once)".into())
    );
    match live.mission() {
        Some(m) => println!("  Mission      {}", m.display()),
        None => println!("  Mission      none yet"),
    }
    println!("\nOn the tablet, open  {url}\n");
    print_qr(&url);
    println!("Leave this window open while you fly. Ctrl+C to stop.\n");

    live.watch();
    let app = server::App::new(live);
    for req in server.incoming_requests() {
        let app = app.clone();
        std::thread::spawn(move || app.handle(req));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn natural_order() {
        let mut v = vec!["Page 10", "page 2", "Page 1", "a"];
        v.sort_by(|a, b| super::natural_cmp(a, b));
        assert_eq!(v, ["a", "Page 1", "page 2", "Page 10"]);
    }
}
