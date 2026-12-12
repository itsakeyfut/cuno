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

/// The CRC-32 zip and gzip check their contents with.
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

/// A zip of `files`, by name and contents, stored without compression.
pub fn zip_of<D: AsRef<[u8]>>(files: &[(&str, D)]) -> Vec<u8> {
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

/// One member of a tar written by [`tar_of`].
pub enum TarEntry<'a> {
    /// A file, by name and contents.
    File(&'a str, &'a [u8]),
    /// A symbolic link, by name and what it points at.
    Link(&'a str, &'a str),
}

/// A `.tar.gz` of `entries`, in order, its gzip stored without
/// compression: what no system `tar` here writes without making a link on
/// disk first, which Windows does not allow without privilege.
pub fn tar_gz_of(entries: &[TarEntry<'_>]) -> Vec<u8> {
    fn field(header: &mut [u8], at: usize, len: usize, value: &[u8]) {
        header[at..at + value.len().min(len)].copy_from_slice(&value[..value.len().min(len)]);
    }
    let mut out = Vec::new();
    for entry in entries {
        let (name, data, kind, link): (&str, &[u8], u8, &str) = match entry {
            TarEntry::File(name, data) => (name, data, b'0', ""),
            TarEntry::Link(name, target) => (name, &[], b'2', target),
        };
        let mut header = [0u8; 512];
        field(&mut header, 0, 100, name.as_bytes());
        field(&mut header, 100, 8, b"0000644\0");
        field(&mut header, 108, 8, b"0000000\0");
        field(&mut header, 116, 8, b"0000000\0");
        field(
            &mut header,
            124,
            12,
            format!("{:011o}\0", data.len()).as_bytes(),
        );
        field(&mut header, 136, 12, b"00000000000\0");
        field(&mut header, 148, 8, b"        ");
        header[156] = kind;
        field(&mut header, 157, 100, link.as_bytes());
        field(&mut header, 257, 6, b"ustar\0");
        field(&mut header, 263, 2, b"00");
        let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        field(&mut header, 148, 8, format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.resize(out.len() + 1024, 0);
    // gzip of stored deflate blocks, each at most 65535 bytes.
    let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    let blocks: Vec<&[u8]> = out.chunks(65535).collect();
    for (i, block) in blocks.iter().enumerate() {
        gz.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        gz.extend_from_slice(&len.to_le_bytes());
        gz.extend_from_slice(&(!len).to_le_bytes());
        gz.extend_from_slice(block);
    }
    gz.extend_from_slice(&crc32(&out).to_le_bytes());
    gz.extend_from_slice(&(out.len() as u32).to_le_bytes());
    gz
}
