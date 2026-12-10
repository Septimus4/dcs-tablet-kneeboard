//! Regenerates the icons from web/icon.svg:
//!   web/icon-192.png, web/icon-512.png  (tablet home screen)
//!   assets/icon.ico                     (the exe, 16 to 256 px)
//!
//!   cargo run --example make_icons

use std::fs;

fn render(tree: &resvg::usvg::Tree, size: u32) -> Vec<u8> {
    let mut pix = resvg::tiny_skia::Pixmap::new(size, size).unwrap();
    let s = size as f32 / tree.size().width();
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(s, s),
        &mut pix.as_mut(),
    );
    pix.encode_png().unwrap()
}

fn main() {
    let svg = fs::read("web/icon.svg").expect("run from the repository root");
    let tree = resvg::usvg::Tree::from_data(
        &svg,
        &resvg::usvg::Options::default(),
        &resvg::usvg::Resolvers::default(),
    )
    .unwrap();

    for size in [192, 512] {
        fs::write(format!("web/icon-{size}.png"), render(&tree, size)).unwrap();
    }

    // ICO with PNG entries (Windows Vista and later read them at every size).
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| render(&tree, s)).collect();
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, img) in sizes.iter().zip(&images) {
        let d = if *s >= 256 { 0 } else { *s as u8 };
        ico.extend_from_slice(&[d, d, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes()); // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        ico.extend_from_slice(&(img.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in &images {
        ico.extend_from_slice(img);
    }
    fs::create_dir_all("assets").unwrap();
    fs::write("assets/icon.ico", ico).unwrap();
    println!("wrote web/icon-192.png, web/icon-512.png, assets/icon.ico");
}
