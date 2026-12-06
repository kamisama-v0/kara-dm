//! Ekstrak otomatis arsip yang selesai diunduh, dengan 7-Zip: zip, 7z, rar, tar dan set multi-part
//! (`nama.part1.rar`, `nama.7z.001`, `nama.zip.001`, `nama.rar` + `.r00`, `nama.zip` + `.z01`). Arsip
//! diekstrak ke folder kerja di dalam folder temp, lalu dipindah ke folder unduhan: isi tunggal dipindah apa
//! adanya, isi lebih dari satu masuk ke folder bernama arsipnya. Berkas arsip sendiri tidak dihapus.

use std::path::{Path, PathBuf};

/// Satu arsip (atau satu set volume): `first` = nama berkas volume pertama (yang dibuka 7-Zip), `stem` = nama
/// arsip tanpa ekstensi/nomor volume (untuk folder hasil).
#[derive(Debug, PartialEq, Eq)]
pub struct Archive {
    pub first: String,
    pub stem: String,
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Arsip yang bisa diekstrak dari nama berkasnya. Arsip termampat tar (`.tar.gz` dll.), `.gz` tunggal dan image
/// disk (`.iso`, `.img`) sengaja tidak: 7-Zip hanya membuka satu lapis, dan image disk biasanya dipakai apa adanya.
pub fn archive_of(name: &str) -> Option<Archive> {
    let lower = name.to_ascii_lowercase();
    let (rest, ext) = lower.rsplit_once('.')?;
    let base = |len: usize| name[..len].to_string();
    // nama.part3.rar
    if ext == "rar"
        && let Some((stem, part)) = rest.rsplit_once('.')
        && let Some(n) = part.strip_prefix("part")
        && digits(n)
        && !stem.is_empty()
    {
        let first = format!("{}.part{:0w$}.rar", base(stem.len()), 1, w = n.len());
        return Some(Archive { first, stem: base(stem.len()) });
    }
    // nama.7z.001, nama.zip.002, nama.rar.001
    if digits(ext)
        && ext.len() == 3
        && let Some((stem, inner)) = rest.rsplit_once('.')
        && matches!(inner, "7z" | "zip" | "rar")
        && !stem.is_empty()
    {
        return Some(Archive { first: format!("{}.001", base(rest.len())), stem: base(stem.len()) });
    }
    // nama.r00 (RAR gaya lama, volume pertama nama.rar) dan nama.z01 (zip terbelah, dibuka lewat nama.zip)
    if ext.len() == 3 && !rest.is_empty() && digits(&ext[1..]) {
        let first = match &ext[..1] {
            "r" => "rar",
            "z" => "zip",
            _ => return None,
        };
        return Some(Archive { first: format!("{}.{first}", base(rest.len())), stem: base(rest.len()) });
    }
    if matches!(ext, "zip" | "7z" | "rar" | "tar") && !rest.is_empty() {
        return Some(Archive { first: name.to_string(), stem: base(rest.len()) });
    }
    None
}

/// Program 7-Zip: salinan yang dibundel, instalasi 7-Zip di Windows, atau `7zz`/`7z`/`7za` di PATH.
pub fn seven_zip() -> Option<PathBuf> {
    if let Some(p) = crate::platform::bundled_tool("7z") {
        return Some(p);
    }
    #[cfg(windows)]
    for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Some(pf) = std::env::var_os(var) {
            for dir in ["7-Zip", "7-Zip-Zstandard"] {
                let p = Path::new(&pf).join(dir).join("7z.exe");
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let names: &[&str] = if cfg!(windows) { &["7z.exe", "7za.exe"] } else { &["7zz", "7z", "7za"] };
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).find_map(|d| names.iter().map(|n| d.join(n)).find(|p| p.is_file()))
}

/// Perintah 7-Zip untuk mengekstrak `archive` ke `out` dengan `password` (kosong = tanpa password: `-p` kosong
/// mencegah 7-Zip menunggu ketikan password, arsip terenkripsi langsung gagal dengan "Wrong password").
pub fn command(seven_zip: &Path, archive: &Path, out: &Path, password: &str) -> std::process::Command {
    let mut c = crate::platform::command(seven_zip);
    c.arg("x").arg("-y").arg("-bso0").arg("-bsp0").arg(format!("-o{}", out.display())).arg(format!("-p{password}"));
    c.arg("--").arg(archive);
    c
}

/// Pesan galat 7-Zip karena password salah atau tidak ada.
pub fn wrong_password(error: &str) -> bool {
    error.to_ascii_lowercase().contains("password")
}

/// Pindahkan hasil ekstrak dari folder kerja `work` ke `dir`: satu berkas/folder dipindah apa adanya, lebih dari
/// satu dikumpulkan dalam folder `stem`. Nama yang sudah dipakai di `dir` diberi akhiran " (1)", " (2)", ….
/// Mengembalikan path hasil.
pub fn finish(work: &Path, dir: &Path, stem: &str) -> std::io::Result<PathBuf> {
    let entries: Vec<PathBuf> = std::fs::read_dir(work)?.flatten().map(|e| e.path()).collect();
    if let [single] = entries.as_slice() {
        let name = single.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let target = dir.join(free_name(dir, &name, !single.is_dir()));
        std::fs::rename(single, &target)?;
        let _ = std::fs::remove_dir(work);
        Ok(target)
    } else {
        let target = dir.join(free_name(dir, stem, false));
        std::fs::rename(work, &target)?;
        Ok(target)
    }
}

/// Nama yang belum ada di `dir`; untuk berkas akhiran disisipkan sebelum ekstensi.
fn free_name(dir: &Path, name: &str, is_file: bool) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if is_file && !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut candidate = name.to_string();
    let mut i = 1;
    while dir.join(&candidate).exists() {
        candidate = format!("{stem} ({i}){ext}");
        i += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(first: &str, stem: &str) -> Option<Archive> {
        Some(Archive { first: first.into(), stem: stem.into() })
    }

    #[test]
    fn recognises_archives_and_volume_sets() {
        assert_eq!(archive_of("Game.zip"), a("Game.zip", "Game"));
        assert_eq!(archive_of("data.tar"), a("data.tar", "data"));
        assert_eq!(archive_of("Movie.part2.rar"), a("Movie.part1.rar", "Movie"));
        assert_eq!(archive_of("Movie.part01.rar"), a("Movie.part01.rar", "Movie"));
        assert_eq!(archive_of("big.7z.003"), a("big.7z.001", "big"));
        assert_eq!(archive_of("big.zip.001"), a("big.zip.001", "big"));
        assert_eq!(archive_of("old.r07"), a("old.rar", "old"));
        assert_eq!(archive_of("split.z02"), a("split.zip", "split"));
        for no in ["src.tar.gz", "disk.iso", "file.gz", "video.mp4", "readme", ".zip", "track.001"] {
            assert_eq!(archive_of(no), None, "{no}");
        }
    }

    /// Dengan 7-Zip sungguhan (dilewati bila tidak ada): password kosong gagal sebagai "wrong password", password
    /// benar berhasil, dan set volume `.7z.001…` dibuka dari volume pertama.
    #[test]
    fn real_7zip_passwords_and_volumes() {
        let Some(z) = seven_zip() else { return };
        let root = std::env::temp_dir().join(format!("kara-dm-7z-{}", crate::model::new_id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), "hello").unwrap();
        std::fs::write(root.join("b.bin"), vec![7u8; 4096]).unwrap();
        let pack = |args: &[&str]| {
            let ok = crate::platform::command(&z).current_dir(&root).args(args).output().unwrap().status.success();
            assert!(ok, "7z {args:?}");
        };
        pack(&["a", "-psecret", "-mhe=on", "enc.7z", "a.txt"]);
        pack(&["a", "-v1k", "-mx0", "vol.7z", "b.bin"]);
        let run = |archive: &str, pw: &str, out: &str| {
            let o = command(&z, &root.join(archive), &root.join(out), pw).stdin(std::process::Stdio::null()).output();
            let o = o.unwrap();
            (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned())
        };
        let (ok, err) = run("enc.7z", "", "o1");
        assert!(!ok && wrong_password(&err), "{err}");
        assert!(run("enc.7z", "secret", "o2").0);
        assert_eq!(std::fs::read_to_string(root.join("o2").join("a.txt")).unwrap(), "hello");
        assert_eq!(archive_of("vol.7z.004").unwrap().first, "vol.7z.001");
        assert!(run("vol.7z.001", "", "o3").0);
        assert_eq!(std::fs::metadata(root.join("o3").join("b.bin")).unwrap().len(), 4096);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn finish_moves_single_entry_or_wraps_many() {
        let root = std::env::temp_dir().join(format!("kara-dm-extract-{}", crate::model::new_id()));
        let dir = root.join("dl");
        let work = root.join("w1");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(work.join("a.txt"), "1").unwrap();
        std::fs::write(dir.join("a.txt"), "old").unwrap();
        assert_eq!(finish(&work, &dir, "pack").unwrap(), dir.join("a (1).txt"));
        assert!(!work.exists());

        let work = root.join("w2");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("x"), "1").unwrap();
        std::fs::write(work.join("y"), "2").unwrap();
        assert_eq!(finish(&work, &dir, "pack").unwrap(), dir.join("pack"));
        assert!(dir.join("pack").join("y").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }
}
