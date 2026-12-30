//! Zero-dependency Windows PE icon resource compiler (`layo.ico` -> `layo_icon.res`).
//! Embeds our crisp multi-resolution Layo icon into `layo.exe` (Explorer, Taskbar, Alt+Tab, Tray)
//! with zero external build-dependencies and works even without `rc.exe` on PATH!

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/layo.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("../../assets/layo.ico");
    let Ok(ico) = fs::read(&ico_path) else {
        return;
    };
    if ico.len() < 6 {
        return;
    }

    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if count == 0 || ico.len() < 6 + count * 16 {
        return;
    }

    let mut res = Vec::new();
    // Standard 32-byte empty RES header record
    res.extend_from_slice(&[
        0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00,
        0xFF, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);

    // Build RT_GROUP_ICON (type 14, id 1) and individual RT_ICON (type 3, id 1..=count)
    let mut grp = Vec::with_capacity(6 + count * 14);
    grp.extend_from_slice(&[0, 0, 1, 0]);
    grp.extend_from_slice(&(count as u16).to_le_bytes());

    for i in 0..count {
        let entry_off = 6 + i * 16;
        let img_size = u32::from_le_bytes([
            ico[entry_off + 8],
            ico[entry_off + 9],
            ico[entry_off + 10],
            ico[entry_off + 11],
        ]) as usize;
        let img_off = u32::from_le_bytes([
            ico[entry_off + 12],
            ico[entry_off + 13],
            ico[entry_off + 14],
            ico[entry_off + 15],
        ]) as usize;
        if img_off + img_size > ico.len() {
            continue;
        }

        let icon_id = (i + 1) as u16;
        // GRPICONDIRENTRY: first 12 bytes from ICONDIRENTRY + 2-byte resource ID
        grp.extend_from_slice(&ico[entry_off..entry_off + 12]);
        grp.extend_from_slice(&icon_id.to_le_bytes());

        // Emit RT_ICON (type = 3)
        push_res_entry(&mut res, 3, icon_id, &ico[img_off..img_off + img_size]);
    }

    // Emit RT_GROUP_ICON (type = 14, id = 1)
    push_res_entry(&mut res, 14, 1, &grp);

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res_path = out_dir.join("layo_icon.res");
    if fs::write(&res_path, &res).is_ok() {
        println!("cargo:rustc-link-arg={}", res_path.display());
    }
}

fn push_res_entry(out: &mut Vec<u8>, res_type: u16, res_id: u16, data: &[u8]) {
    let data_size = data.len() as u32;
    let header_size: u32 = 32; // fixed header size for numeric type + numeric id

    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&header_size.to_le_bytes());
    // Type = numeric ordinal (0xFFFF, res_type)
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    // Name = numeric ordinal (0xFFFF, res_id)
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    // DataVersion (4), MemoryFlags (2), LanguageId (2), Version (4), Characteristics (4)
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0x0030u16.to_le_bytes()); // MOVEABLE | PURE
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // en-US neutral
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}
