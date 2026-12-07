//! The archives the dependency tests serve as `file://` sources, made and
//! hashed with what each system has: Windows' own `tar`, which writes zips
//! too, and `certutil` there; elsewhere the `tar` and `sha256sum` on
//! `PATH`, and a zip written here, since GNU tar writes none.

use std::path::Path;
use std::process::Command;

/// Runs the system's `tar` with `args` in `dir`.
pub fn tar(dir: &Path, args: &[&str]) {
    #[cfg(windows)]
    let program = {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        Path::new(&root).join(r"System32\tar.exe")
    };
    #[cfg(not(windows))]
    let program = std::path::PathBuf::from("tar");
    let out = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .expect("tar should run");
    assert!(
        out.status.success(),
        "tar {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Packs `members` of `dir`, files or directories, into the zip `out`, a
/// path from `dir`; each is named in it from `dir`.
pub fn zip(dir: &Path, out: &str, members: &[&str]) {
    #[cfg(windows)]
    {
        let mut args = vec!["-a", "-cf", out];
        args.extend_from_slice(members);
        tar(dir, &args);
    }
    #[cfg(not(windows))]
    {
        let mut files = Vec::new();
        for member in members {
            gather(dir, member, &mut files);
        }
        let entries: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        std::fs::write(dir.join(out), zip_of(&entries)).expect("the zip should be written");
    }
}

/// Every file at or under `name` in `dir`, by its `/`-separated name from
/// `dir`, in name order.
#[cfg(not(windows))]
fn gather(dir: &Path, name: &str, files: &mut Vec<(String, Vec<u8>)>) {
    let path = dir.join(name);
    if path.is_dir() {
        let mut entries: Vec<String> = std::fs::read_dir(&path)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        entries.sort();
        for entry in entries {
            gather(dir, &format!("{name}/{entry}"), files);
        }
    } else {
        files.push((name.to_owned(), std::fs::read(&path).unwrap()));
    }
}

/// The SHA-256 of `file`, in lowercase hex.
pub fn sha256(file: &Path) -> String {
    #[cfg(windows)]
    {
        let out = Command::new("certutil")
            .args(["-hashfile", &file.display().to_string(), "SHA256"])
            .output()
            .expect("certutil should run");
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .nth(1)
            .expect("certutil prints the hash on its second line")
            .replace(' ', "")
            .to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        let out = Command::new("sha256sum")
            .arg(file)
            .output()
            .expect("sha256sum should run");
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .expect("sha256sum prints the hash first")
            .to_ascii_lowercase()
    }
}

/// A zip of `files`, by name and contents, stored without compression.
pub fn zip_of<D: AsRef<[u8]>>(files: &[(&str, D)]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let (name, data) = (name.as_bytes(), data.as_ref());
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let header = |signature: u32| {
            let mut h = signature.to_le_bytes().to_vec();
            h.extend_from_slice(&20u16.to_le_bytes()); // version needed
            h.extend_from_slice(&0u16.to_le_bytes()); // flags
            h.extend_from_slice(&0u16.to_le_bytes()); // stored
            h.extend_from_slice(&0u32.to_le_bytes()); // time and date
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h
        };
        out.extend(header(0x0403_4b50));
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        let mut c = 0x0201_4b50u32.to_le_bytes().to_vec();
        c.extend_from_slice(&20u16.to_le_bytes()); // version made by
        c.extend(header(0).split_off(4));
        c.extend_from_slice(&[0; 12]); // extra, comment, disk, attributes
        c.extend_from_slice(&offset.to_le_bytes());
        c.extend_from_slice(name);
        central.extend(c);
    }
    let start = out.len() as u32;
    let count = files.len() as u16;
    out.extend(central.iter());
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
