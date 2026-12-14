//! Embeds the app icon in Folio.exe so Explorer, pinned taskbar entries and the release zip
//! show it. The icon is drawn by src/icon.rs at each size; there is no binary asset to keep
//! in sync. MSVC links the compiled resource (.res) directly; MinGW needs `windres` to turn
//! it into an object file. Without windres the exe has no file icon, and the window icon
//! (set at runtime from the same drawing) still works.
//!
//! It also turns `FOLIO_RELEASE` (set by rust/release.ps1) into `cfg(folio_release)`, which
//! leaves the source checkout path out of the shipped exe (see `terminal::root`).
#[path = "src/icon.rs"]
mod icon;
use std::{env, fs, path::PathBuf, process::Command};

const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-env-changed=FOLIO_RELEASE");
    println!("cargo::rustc-check-cfg=cfg(folio_release)");
    if env::var_os("FOLIO_RELEASE").is_some_and(|v| !v.is_empty()) {
        println!("cargo:rustc-cfg=folio_release");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let images: Vec<(u32, Vec<u8>)> = SIZES.iter().map(|&s| (s, png(s))).collect();
    let res = out.join("folio-icon.res");
    fs::write(&res, resource(&images)).expect("write folio-icon.res");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins={}", res.display());
        return;
    }
    let obj = out.join("folio-icon.o");
    let converted = ["windres", "x86_64-w64-mingw32-windres"].iter().any(|tool| {
        Command::new(tool)
            .args(["--input-format=res", "--output-format=coff", "-i"])
            .arg(&res)
            .arg("-o")
            .arg(&obj)
            .status()
            .is_ok_and(|s| s.success())
    });
    if converted {
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    } else {
        println!("cargo:warning=windres was not found, so Folio.exe has no file icon (the window icon is unaffected)");
    }
}

/// The icon at `size` as a PNG, which icon resources accept at every size since Windows Vista.
fn png(size: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, size, size);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Best);
    let mut w = enc.write_header().expect("png header");
    w.write_image_data(&icon::rgba(size)).expect("png data");
    w.finish().expect("png end");
    bytes
}

/// A compiled resource file: one RT_ICON per size and the RT_GROUP_ICON that lists them.
fn resource(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    let mut r = Vec::new();
    // Every .res file starts with an empty entry.
    entry(&mut r, 0, 0, 0, &[]);
    for (i, (_, data)) in images.iter().enumerate() {
        entry(&mut r, RT_ICON, i as u16 + 1, 0x1010, data);
    }
    // GRPICONDIR: reserved, type 1 (icon), count, then one 14-byte GRPICONDIRENTRY per image.
    let mut group = vec![0, 0, 1, 0];
    group.extend((images.len() as u16).to_le_bytes());
    for (i, (size, data)) in images.iter().enumerate() {
        let side = if *size >= 256 { 0 } else { *size as u8 };
        group.extend([side, side, 0, 0]);
        group.extend(1u16.to_le_bytes());
        group.extend(32u16.to_le_bytes());
        group.extend((data.len() as u32).to_le_bytes());
        group.extend((i as u16 + 1).to_le_bytes());
    }
    entry(&mut r, RT_GROUP_ICON, 1, 0x1030, &group);
    r
}

/// One resource: a 32-byte header with numeric type and name, then the data, 4-byte aligned.
fn entry(r: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    r.extend((data.len() as u32).to_le_bytes());
    r.extend(32u32.to_le_bytes());
    r.extend([0xff, 0xff]);
    r.extend(kind.to_le_bytes());
    r.extend([0xff, 0xff]);
    r.extend(name.to_le_bytes());
    r.extend(0u32.to_le_bytes()); // data version
    r.extend(flags.to_le_bytes()); // memory flags
    r.extend(0u16.to_le_bytes()); // language neutral
    r.extend(0u32.to_le_bytes()); // version
    r.extend(0u32.to_le_bytes()); // characteristics
    r.extend(data);
    while r.len() % 4 != 0 {
        r.push(0);
    }
}
