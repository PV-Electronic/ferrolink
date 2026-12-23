//! Windows (MSVC) only: embeds the program icon and the application manifest into the exe.

use std::path::PathBuf;

/// Icon shared with the Windows setup.
const ICON: &str = "../../packaging/windows/ferrolink.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=ferrolink.manifest");
    println!("cargo:rerun-if-changed={ICON}");
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") != "windows" || target("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let dir = PathBuf::from(target("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(target("OUT_DIR")).join("icon.res");
    let ico = std::fs::read(dir.join(ICON)).expect("read ferrolink.ico");
    std::fs::write(&out, icon_resource(&ico)).expect("write icon.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        dir.join("ferrolink.manifest").display()
    );
}

/// A compiled resource file (`.res`) holding the images of `ico` as one icon group.
fn icon_resource(ico: &[u8]) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    let word = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let dword =
        |at: usize| u32::from_le_bytes([ico[at], ico[at + 1], ico[at + 2], ico[at + 3]]) as usize;
    let count = word(4);
    let mut res = Vec::new();
    // A `.res` file starts with an empty entry.
    entry(&mut res, 0, 0, &[]);
    let mut group = [0u16, 1, count]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect::<Vec<u8>>();
    for id in 1..=count {
        let at = 6 + 16 * usize::from(id - 1);
        let (size, offset) = (dword(at + 8), dword(at + 12));
        entry(&mut res, RT_ICON, id, &ico[offset..offset + size]);
        group.extend_from_slice(&ico[at..at + 12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, &group);
    res
}

/// Appends one resource with a numeric type and name, padded to four bytes.
fn entry(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    let size = u32::try_from(data.len()).expect("icon image size");
    res.extend_from_slice(&size.to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    for id in [kind, name] {
        res.extend_from_slice(&0xFFFFu16.to_le_bytes());
        res.extend_from_slice(&id.to_le_bytes());
    }
    let (flags, language): (u16, u16) = if kind == 0 { (0, 0) } else { (0x1010, 0x0409) };
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&language.to_le_bytes());
    res.extend_from_slice(&[0; 8]);
    res.extend_from_slice(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
