// Logger append + rotasi ke app.log.1. Tanpa dependensi selain chrono.

use chrono::{FixedOffset, Utc};
use std::fs::{File, OpenOptions};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DEFAULT_LIMIT: u64 = 5_000_000;

pub struct Logger {
    path: PathBuf,
    limit: u64,
    file: Mutex<Option<File>>,
}

impl Logger {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        Self::open_with_limit(path, DEFAULT_LIMIT)
    }

    pub fn open_with_limit(path: &Path, limit: u64) -> std::io::Result<Self> {
        let f = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            limit,
            file: Mutex::new(Some(f)),
        })
    }

    pub fn disabled() -> Self {
        Self {
            path: PathBuf::new(),
            limit: DEFAULT_LIMIT,
            file: Mutex::new(None),
        }
    }

    pub fn enabled(&self) -> bool {
        self.file.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    fn rotate(&self, slot: &mut Option<File>) {
        // Handle wajib ditutup dulu: Windows tidak mengizinkan rename file terbuka.
        *slot = None;
        let backup = self.path.with_extension("log.1");
        let _ = std::fs::remove_file(&backup);
        if std::fs::rename(&self.path, &backup).is_err() {
            // Rotasi gagal: buka ulang apa adanya, jangan kehilangan log.
            if let Ok(f) = OpenOptions::new().create(true).append(true).open(&self.path) {
                *slot = Some(f);
            }
            return;
        }
        if let Ok(f) = OpenOptions::new().create(true).append(true).open(&self.path) {
            *slot = Some(f);
        }
    }

    pub fn write(&self, offset_secs: i32, tag: &str, msg: &str) {
        let offset = FixedOffset::east_opt(offset_secs)
            .unwrap_or_else(|| FixedOffset::east_opt(7 * 3600).unwrap());
        let now = Utc::now().with_timezone(&offset);
        let full_msg = if matches!(tag, "ERROR" | "AUDIO" | "PANIC") && !msg.contains("Backtrace:") {
            let bt = std::backtrace::Backtrace::force_capture();
            format!("{msg}\nBacktrace:\n{bt}")
        } else {
            msg.to_string()
        };
        let line = format!("{} [{}] {}\n", now.format("%Y-%m-%d %H:%M:%S %z"), tag, full_msg);
        let mut slot = match self.file.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if slot.is_none() {
            return;
        }
        let over = std::fs::metadata(&self.path)
            .map(|m| m.len() > self.limit)
            .unwrap_or(false);
        if over {
            self.rotate(&mut slot);
        }
        if let Some(f) = slot.as_mut() {
            let _ = f.seek(std::io::SeekFrom::End(0));
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
    }

    pub fn clear(&self) {
        let mut slot = match self.file.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if slot.is_none() || self.path.as_os_str().is_empty() {
            return;
        }
        *slot = None;
        let backup = self.path.with_extension("log.1");
        let _ = std::fs::remove_file(&backup);
        if let Ok(f) = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.path)
        {
            *slot = Some(f);
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn rotasi_memindahkan_baris_lama() {
        let dir = std::env::temp_dir().join(format!("miqat-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.log");
        let log = Logger::open_with_limit(&path, 200).unwrap();
        for i in 0..20 {
            log.write(7 * 3600, "INFO", &format!("baris nomor {i} untuk memenuhi limit"));
        }
        let backup = path.with_extension("log.1");
        assert!(backup.is_file(), "app.log.1 harus ada setelah rotasi");
        let current = std::fs::read_to_string(&path).unwrap();
        assert!(!current.is_empty(), "app.log baru harus berisi baris terakhir");
        assert!(
            current.contains("[INFO] baris nomor 19"),
            "baris terakhir harus ada di file baru: {current:?}"
        );
        let old = std::fs::read_to_string(&backup).unwrap();
        assert!(
            old.contains("[INFO] baris nomor"),
            "app.log.1 harus berisi baris lama: {old:?}"
        );
        assert!(
            !old.contains("baris nomor 19"),
            "baris terakhir harus di app.log, bukan app.log.1: {old:?}"
        );
        // format baris persis: yyyy-mm-dd HH:MM:SS +0700 [TAG] pesan
        let first = old.lines().next().unwrap();
        let re_ok = first.len() > 26
            && first.as_bytes()[4] == b'-'
            && first.as_bytes()[10] == b' '
            && &first[20..25] == "+0700"
            && first[26..].starts_with("[INFO] ");
        assert!(re_ok, "format baris salah: {first:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
