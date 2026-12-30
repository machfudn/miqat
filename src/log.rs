// Logger append + rotasi ke app.log.1. Tanpa dependensi selain chrono.

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Utc};
use std::fs::{File, OpenOptions};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DEFAULT_LIMIT: u64 = 50_000_000;
pub const RETENTION_DAYS: i64 = 7;

pub struct Logger {
    path: PathBuf,
    limit: u64,
    file: Mutex<Option<File>>,
    last_prune_day: Mutex<Option<NaiveDate>>,
}

impl Logger {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        Self::open_with_limit(path, DEFAULT_LIMIT)
    }

    pub fn open_with_limit(path: &Path, limit: u64) -> std::io::Result<Self> {
        let cutoff = Utc::now().fixed_offset() - Duration::days(RETENTION_DAYS);
        prune_file(path, cutoff);
        let f = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            limit,
            file: Mutex::new(Some(f)),
            last_prune_day: Mutex::new(Some(Utc::now().date_naive())),
        })
    }

    pub fn disabled() -> Self {
        Self {
            path: PathBuf::new(),
            limit: DEFAULT_LIMIT,
            file: Mutex::new(None),
            last_prune_day: Mutex::new(None),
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
        let full_msg = if matches!(tag, "ERROR" | "PANIC") && !msg.contains("Backtrace:") {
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
        let today = now.date_naive();
        let should_prune = self
            .last_prune_day
            .lock()
            .map(|mut d| {
                if *d != Some(today) {
                    *d = Some(today);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if should_prune {
            *slot = None;
            let cutoff = now - Duration::days(RETENTION_DAYS);
            prune_file(&self.path, cutoff);
            if let Ok(f) = OpenOptions::new().create(true).append(true).open(&self.path) {
                *slot = Some(f);
            }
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

fn prune_file(path: &Path, cutoff: DateTime<FixedOffset>) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    if content.is_empty() {
        return;
    }
    let pruned = prune_old_entries(&content, cutoff);
    if pruned.len() != content.len() {
        let _ = std::fs::write(path, pruned);
    }
}

fn prune_old_entries(content: &str, cutoff: DateTime<FixedOffset>) -> String {
    let mut out = String::with_capacity(content.len());
    let mut keep_current = true;
    for line in content.lines() {
        if let Some(ts) = parse_log_timestamp(line) {
            keep_current = ts >= cutoff;
        }
        if keep_current {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn parse_log_timestamp(line: &str) -> Option<DateTime<FixedOffset>> {
    // Format: "YYYY-MM-DD HH:MM:SS +0700 [TAG] ..."
    let prefix = line.get(..25)?;
    DateTime::parse_from_str(prefix, "%Y-%m-%d %H:%M:%S %z").ok()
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

    #[test]
    fn hapus_otomatis_log_lebih_dari_seminggu() {
        let now = DateTime::parse_from_str("2026-12-15 08:00:00 +0700", "%Y-%m-%d %H:%M:%S %z").unwrap();
        let cutoff = now - Duration::days(RETENTION_DAYS);
        let sample = "\
2026-12-01 08:00:00 +0700 [INFO] lama sekali\n\
2026-12-07 08:00:00 +0700 [ERROR] error lama\n\
Backtrace:\n\
   0: frame_lama\n\
2026-12-08 08:00:00 +0700 [INFO] tepat 7 hari\n\
2026-12-15 07:59:00 +0700 [INFO] baru\n";
        let pruned = prune_old_entries(sample, cutoff);
        assert!(!pruned.contains("lama sekali"));
        assert!(!pruned.contains("error lama"));
        assert!(!pruned.contains("frame_lama"));
        assert!(pruned.contains("tepat 7 hari"));
        assert!(pruned.contains("baru"));
    }

    #[test]
    fn backtrace_hanya_untuk_error_dan_panic() {
        let dir = std::env::temp_dir().join(format!("miqat-log-bt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.log");
        let log = Logger::open_with_limit(&path, 50_000).unwrap();
        log.write(7 * 3600, "AUDIO", "mulai bunyi Ashar");
        log.write(7 * 3600, "ERROR", "gagal membuka file");
        let content = std::fs::read_to_string(&path).unwrap();
        let mut audio_line_ok = false;
        let mut error_has_bt = false;
        for block in content.split("\n20") {
            if block.contains("[AUDIO] mulai bunyi Ashar") {
                audio_line_ok = !block.contains("Backtrace:");
            }
            if block.contains("[ERROR] gagal membuka file") {
                error_has_bt = block.contains("Backtrace:");
            }
        }
        assert!(audio_line_ok, "log AUDIO sukses tidak boleh memuat Backtrace: {content}");
        assert!(error_has_bt, "log ERROR harus memuat Backtrace: {content}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
