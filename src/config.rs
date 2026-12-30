// Config serde (data/config.json), timezone tetap, PrayerKind.

use chrono::FixedOffset;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const ZONES: [&str; 3] = ["Asia/Jakarta", "Asia/Makassar", "Asia/Jayapura"];

pub fn tz_offset_secs(tz: &str) -> i32 {
    match tz {
        "Asia/Makassar" => 8 * 3600,
        "Asia/Jayapura" => 9 * 3600,
        _ => 7 * 3600, // Asia/Jakarta dan fallback
    }
}

pub fn fixed_offset(tz: &str) -> FixedOffset {
    FixedOffset::east_opt(tz_offset_secs(tz)).unwrap()
}

// Tulis atomik: tmp lalu rename; di Windows hapus tujuan dulu bila rename pertama gagal.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp: PathBuf = {
        let mut s = path.as_os_str().to_os_string();
        s.push(".tmp");
        PathBuf::from(s)
    };
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(path);
            match std::fs::rename(&tmp, path) {
                Ok(()) => Ok(()),
                Err(_) => Err(e),
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PrayerKind {
    Subuh,
    Dzuhur,
    Ashar,
    Maghrib,
    Isya,
}

impl PrayerKind {
    pub const ALL: [PrayerKind; 5] = [
        PrayerKind::Subuh,
        PrayerKind::Dzuhur,
        PrayerKind::Ashar,
        PrayerKind::Maghrib,
        PrayerKind::Isya,
    ];

    pub fn key(&self) -> &'static str {
        match self {
            PrayerKind::Subuh => "subuh",
            PrayerKind::Dzuhur => "dzuhur",
            PrayerKind::Ashar => "ashar",
            PrayerKind::Maghrib => "maghrib",
            PrayerKind::Isya => "isya",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            PrayerKind::Subuh => "Subuh",
            PrayerKind::Dzuhur => "Dzuhur",
            PrayerKind::Ashar => "Ashar",
            PrayerKind::Maghrib => "Maghrib",
            PrayerKind::Isya => "Isya",
        }
    }

    pub fn from_key(s: &str) -> Option<PrayerKind> {
        Self::ALL.iter().copied().find(|k| k.key() == s)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomSchedule {
    pub id: String,
    pub title: String,
    /// Tanggal mulai (YYYY-MM-DD). None = tanpa batas awal.
    #[serde(default)]
    pub start_date: Option<String>,
    /// Tanggal akhir (YYYY-MM-DD). None = hanya `start_date` (jika diisi) atau tanpa batas akhir.
    #[serde(default)]
    pub end_date: Option<String>,
    /// Hari dalam seminggu (0 = Senin .. 6 = Minggu). Kosong = semua hari.
    #[serde(default)]
    pub weekdays: Vec<u8>,
    /// Jam bunyi (HH:MM).
    pub time: String,
    #[serde(default)]
    pub audio_path: String,
    #[serde(default = "d_true")]
    pub enabled: bool,
}

fn d_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "d_provider")]
    pub kota_provider: String,
    #[serde(default)]
    pub kota_id: String,
    #[serde(default)]
    pub kota_nama: String,
    #[serde(default)]
    pub provinsi: String,
    #[serde(default)]
    pub kecamatan: String,
    #[serde(default)]
    pub kelurahan: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub lat: f64,
    #[serde(default)]
    pub lng: f64,
    #[serde(default = "d_zona")]
    pub timezone: String,
    #[serde(default)]
    pub sihat_token: String,
    #[serde(default = "d_volume")]
    pub volume: u8,
    #[serde(default)]
    pub audio: HashMap<String, String>,
    #[serde(default)]
    pub offsets: HashMap<String, i32>,
    #[serde(default)]
    pub pre_adzan_minutes: u32,
    #[serde(default)]
    pub pre_adzan_audio: String,
    #[serde(default)]
    pub manual_mode: bool,
    #[serde(default)]
    pub manual_times: HashMap<String, String>,
    #[serde(default)]
    pub custom_events: Vec<CustomSchedule>,
    #[serde(default = "d_true")]
    pub notify_on_error: bool,
    #[serde(default = "d_true")]
    pub notify_pre_adzan: bool,
    #[serde(default = "d_true")]
    pub notify_adzan: bool,
    #[serde(default = "d_true")]
    pub auto_fetch: bool,
    #[serde(default = "d_true")]
    pub dark_mode: bool,
    #[serde(default)]
    pub force_host_audio: bool,
    #[serde(default)]
    pub auto_unmute_master: bool,
    #[serde(default = "d_min_master_vol")]
    pub min_master_volume: u8,
    #[serde(default)]
    pub prevent_sleep: bool,
    #[serde(default)]
    pub prayer_enabled: HashMap<String, bool>,
    #[serde(default)]
    pub prayer_volumes: HashMap<String, u8>,
}

fn d_provider() -> String {
    "myquran".to_string()
}
fn d_zona() -> String {
    "Asia/Jakarta".to_string()
}
fn d_volume() -> u8 {
    80
}
fn d_min_master_vol() -> u8 {
    60
}

impl Default for Config {
    fn default() -> Self {
        Self {
            kota_provider: d_provider(),
            kota_id: String::new(),
            kota_nama: String::new(),
            provinsi: String::new(),
            kecamatan: String::new(),
            kelurahan: String::new(),
            slug: String::new(),
            lat: 0.0,
            lng: 0.0,
            timezone: d_zona(),
            sihat_token: String::new(),
            volume: d_volume(),
            audio: HashMap::new(),
            offsets: HashMap::new(),
            pre_adzan_minutes: 0,
            pre_adzan_audio: String::new(),
            manual_mode: false,
            manual_times: HashMap::new(),
            custom_events: Vec::new(),
            notify_on_error: true,
            notify_pre_adzan: true,
            notify_adzan: true,
            auto_fetch: true,
            dark_mode: true,
            force_host_audio: false,
            auto_unmute_master: false,
            min_master_volume: d_min_master_vol(),
            prevent_sleep: false,
            prayer_enabled: HashMap::new(),
            prayer_volumes: HashMap::new(),
        }
    }
}

pub enum LoadStatus {
    Loaded,
    Missing,
    Corrupt(String),
}

impl Config {
    pub fn normalize(&mut self) {
        if !ZONES.contains(&self.timezone.as_str()) {
            self.timezone = d_zona();
        }
        self.volume = self.volume.min(100);
        self.min_master_volume = self.min_master_volume.min(100);
        for v in self.prayer_volumes.values_mut() {
            *v = (*v).min(100);
        }
        if self.kota_provider.trim().is_empty() {
            self.kota_provider = d_provider();
        }
    }

    pub fn is_prayer_enabled(&self, kind: PrayerKind) -> bool {
        self.prayer_enabled.get(kind.key()).copied().unwrap_or(true)
    }

    pub fn effective_volume(&self, kind: Option<PrayerKind>) -> u8 {
        match kind {
            Some(k) => self
                .prayer_volumes
                .get(k.key())
                .copied()
                .unwrap_or(self.volume)
                .min(100),
            None => self.volume.min(100),
        }
    }

    pub fn load(path: &Path) -> (Config, LoadStatus) {
        match std::fs::read(path) {
            Err(_) => (Config::default(), LoadStatus::Missing),
            Ok(bytes) => match serde_json::from_slice::<Config>(&bytes) {
                Ok(mut c) => {
                    c.normalize();
                    (c, LoadStatus::Loaded)
                }
                Err(e) => (Config::default(), LoadStatus::Corrupt(e.to_string())),
            },
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut c = self.clone();
        c.normalize();
        let s = serde_json::to_string_pretty(&c).map_err(|e| e.to_string())?;
        atomic_write(path, s.as_bytes()).map_err(|e| format!("gagal menulis config: {e}"))
    }

    pub fn offset_secs(&self) -> i32 {
        tz_offset_secs(&self.timezone)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn hilang_default() {
        let p = Path::new("pasti-tidak-ada-12345.json");
        let (c, st) = Config::load(p);
        assert!(matches!(st, LoadStatus::Missing));
        assert_eq!(c.kota_provider, "myquran");
        assert_eq!(c.timezone, "Asia/Jakarta");
        assert_eq!(c.volume, 80);
    }

    #[test]
    fn roundtrip_dan_validasi() {
        let dir = std::env::temp_dir().join(format!("miqat-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        let mut c = Config::default();
        c.kota_id = "1632".into();
        c.kota_nama = "KOTA KEDIRI".into();
        c.timezone = "Asia/Tokyo".into(); // tidak valid -> dinormalisasi saat load
        c.save(&p).unwrap();
        let (back, st) = Config::load(&p);
        assert!(matches!(st, LoadStatus::Loaded));
        assert_eq!(back.kota_id, "1632");
        assert_eq!(back.kota_nama, "KOTA KEDIRI");
        assert_eq!(back.timezone, "Asia/Jakarta");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offset_zona() {
        assert_eq!(tz_offset_secs("Asia/Jakarta"), 25200);
        assert_eq!(tz_offset_secs("Asia/Makassar"), 28800);
        assert_eq!(tz_offset_secs("Asia/Jayapura"), 32400);
        assert_eq!(tz_offset_secs("ngaco"), 25200);
    }

    #[test]
    fn config_baru_default_dan_volume_per_sholat() {
        let legacy = r#"{"kota_provider":"myquran","volume":75}"#;
        let mut c: Config = serde_json::from_str(legacy).unwrap();
        c.normalize();
        assert!(!c.auto_unmute_master);
        assert_eq!(c.min_master_volume, 60);
        assert!(!c.prevent_sleep);
        assert!(c.is_prayer_enabled(PrayerKind::Subuh));
        assert_eq!(c.effective_volume(Some(PrayerKind::Ashar)), 75);

        c.prayer_enabled.insert("subuh".to_string(), false);
        c.prayer_volumes.insert("ashar".to_string(), 150);
        c.min_master_volume = 120;
        c.normalize();
        assert!(!c.is_prayer_enabled(PrayerKind::Subuh));
        assert!(c.is_prayer_enabled(PrayerKind::Dzuhur));
        assert_eq!(c.effective_volume(Some(PrayerKind::Ashar)), 100);
        assert_eq!(c.min_master_volume, 100);
    }
}
