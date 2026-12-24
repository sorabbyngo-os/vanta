use std::{env, fs, path::Path};

fn installed_memory() -> u64 {
    let root = Path::new("/sys/firmware/dmi/entries");
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut total = 0u64;

    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("17-") {
            continue;
        }
        let Ok(raw) = fs::read(entry.path().join("raw")) else {
            continue;
        };
        if raw.len() < 14 || raw[0] != 17 {
            continue;
        }

        let size = u16::from_le_bytes([raw[12], raw[13]]);
        let bytes = match size {
            0 | 0xffff => 0,
            0x7fff if raw.len() >= 32 => {
                u32::from_le_bytes([raw[28], raw[29], raw[30], raw[31]]) as u64 * 1_048_576
            }
            0x7fff => 0,
            value if value & 0x8000 != 0 => (value & 0x7fff) as u64 * 1000,
            value => value as u64 * 1_048_576,
        };
        total = total.saturating_add(bytes);
    }
    total
}

fn main() {
    let destination = env::args()
        .nth(1)
        .unwrap_or_else(|| "/run/vanta/installed-memory-bytes".into());
    let total = installed_memory();

    if total == 0 {
        eprintln!("No installed memory information found in SMBIOS.");
        std::process::exit(1);
    }

    let path = Path::new(&destination);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create inventory directory");
    }
    fs::write(path, total.to_string()).expect("write memory inventory");
    println!("Installed memory: {total} bytes");
}
