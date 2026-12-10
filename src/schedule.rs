// Provider jadwal, cache bulanan, dan fetch-worker (EnsureMonth chain).

use crate::config::{atomic_write, PrayerKind};
use crate::{ErrKind, Shared};
use chrono::{Datelike as _, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DaySchedule {
    pub date: String,
    #[serde(default)]
    pub imsak: String,
    #[serde(default)]
    pub subuh: String,
    #[serde(default)]
    pub terbit: String,
    #[serde(default)]
    pub dhuha: String,
    #[serde(default)]
    pub dzuhur: String,
    #[serde(default)]
    pub ashar: String,
    #[serde(default)]
    pub maghrib: String,
    #[serde(default)]
    pub isya: String,
    #[serde(default)]
    pub source: String,
}

impl DaySchedule {
    pub fn time(&self, kind: PrayerKind) -> &str {
        match kind {
            PrayerKind::Subuh => &self.subuh,
            PrayerKind::Dzuhur => &self.dzuhur,
            PrayerKind::Ashar => &self.ashar,
            PrayerKind::Maghrib => &self.maghrib,
            PrayerKind::Isya => &self.isya,
        }
    }

    pub fn rows(&self) -> Vec<(&'static str, &str, Option<PrayerKind>)> {
        vec![
            ("Imsak", &self.imsak, None),
            ("Subuh", &self.subuh, Some(PrayerKind::Subuh)),
            ("Terbit", &self.terbit, None),
            ("Dhuha", &self.dhuha, None),
            ("Dzuhur", &self.dzuhur, Some(PrayerKind::Dzuhur)),
            ("Ashar", &self.ashar, Some(PrayerKind::Ashar)),
            ("Maghrib", &self.maghrib, Some(PrayerKind::Maghrib)),
            ("Isya", &self.isya, Some(PrayerKind::Isya)),
        ]
    }
}

#[derive(Clone, Debug, Default)]
pub struct City {
    pub id: String,
    pub name: String,
    pub province: String,
    pub slug: String,
    pub lat: f64,
    pub lng: f64,
    pub timezone: String,
}

impl City {
    pub fn from_cfg(cfg: &crate::config::Config) -> City {
        City {
            id: cfg.kota_id.clone(),
            name: cfg.kota_nama.clone(),
            province: cfg.provinsi.clone(),
            slug: cfg.slug.clone(),
            lat: cfg.lat,
            lng: cfg.lng,
            timezone: cfg.timezone.clone(),
        }
    }
}

#[derive(Debug)]
pub enum FetchError {
    RateLimited,
    Retryable(String),
    Fatal(String),
}

impl FetchError {
    pub fn describe(&self) -> String {
        match self {
            FetchError::RateLimited => "rate limit (429)".to_string(),
            FetchError::Retryable(s) => s.clone(),
            FetchError::Fatal(s) => s.clone(),
        }
    }
}

pub fn make_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into()
}

fn classify(e: ureq::Error) -> FetchError {
    match e {
        ureq::Error::StatusCode(429) => FetchError::RateLimited,
        ureq::Error::StatusCode(c) if c >= 500 => {
            FetchError::Retryable(format!("HTTP {c}"))
        }
        ureq::Error::StatusCode(c) => FetchError::Fatal(format!("HTTP {c}")),
        ureq::Error::Timeout(_) => FetchError::Retryable("timeout".to_string()),
        ureq::Error::Io(io) => FetchError::Retryable(format!("io: {io}")),
        other => FetchError::Fatal(format!("{other}")),
    }
}

pub fn get_json(
    agent: &ureq::Agent,
    url: &str,
    query: &[(&str, String)],
    headers: &[(String, String)],
) -> Result<serde_json::Value, FetchError> {
    let mut req = agent.get(url);
    for (k, v) in query {
        req = req.query(k, v.as_str());
    }
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let mut resp = req.call().map_err(classify)?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| FetchError::Retryable(format!("baca body: {e}")))?;
    serde_json::from_str(&body).map_err(|e| FetchError::Fatal(format!("parse JSON: {e}")))
}

fn s(v: &serde_json::Value, key: &str) -> String {
    match v.get(key) {
        Some(serde_json::Value::String(x)) => x.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn arr<'a>(v: &'a serde_json::Value, key: &str) -> Result<&'a Vec<serde_json::Value>, String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .ok_or_else(|| format!("field '{key}' bukan array"))
}

// "03:40 (WIB)" -> "03:40"
fn trim_suffix_time(x: &str) -> String {
    x.split_whitespace().next().unwrap_or("").to_string()
}

#[allow(dead_code)]
fn day_from(y: i32, m: u32, d: u32, src: &str) -> Result<DaySchedule, String> {
    let date = NaiveDate::from_ymd_opt(y, m, d)
        .ok_or_else(|| format!("tanggal tidak valid {y}-{m}-{d}"))?
        .format("%Y-%m-%d")
        .to_string();
    Ok(DaySchedule {
        date,
        source: src.to_string(),
        ..Default::default()
    })
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let first = NaiveDate::from_ymd_opt(y, m, 1).unwrap();
    let next = NaiveDate::from_ymd_opt(ny, nm, 1).unwrap();
    next.signed_duration_since(first).num_days() as u32
}

pub fn next_month(y: i32, m: u32) -> (i32, u32) {
    if m == 12 {
        (y + 1, 1)
    } else {
        (y, m + 1)
    }
}

pub fn prev_month(y: i32, m: u32) -> (i32, u32) {
    if m == 1 {
        (y - 1, 12)
    } else {
        (y, m - 1)
    }
}

pub fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

// ---------- parser murni (diuji dari fixture) ----------

pub fn parse_myquran_search(v: &serde_json::Value) -> Result<Vec<City>, String> {
    let data = arr(v, "data")?;
    Ok(data
        .iter()
        .map(|x| City {
            id: s(x, "id"),
            name: s(x, "lokasi"),
            ..Default::default()
        })
        .filter(|c| !c.id.is_empty() && !c.name.is_empty())
        .collect())
}

pub fn parse_myquran_day(x: &serde_json::Value, src: &str) -> DaySchedule {
    DaySchedule {
        date: s(x, "date"),
        imsak: s(x, "imsak"),
        subuh: s(x, "subuh"),
        terbit: s(x, "terbit"),
        dhuha: s(x, "dhuha"),
        dzuhur: s(x, "dzuhur"),
        ashar: s(x, "ashar"),
        maghrib: s(x, "maghrib"),
        isya: s(x, "isya"),
        source: src.to_string(),
    }
}

pub fn parse_myquran_month(v: &serde_json::Value, src: &str) -> Result<Vec<DaySchedule>, String> {
    let jadwal = v
        .get("data")
        .and_then(|d| d.get("jadwal"))
        .ok_or("data.jadwal tidak ada")?;
    let list = jadwal
        .as_array()
        .ok_or("data.jadwal bukan array (bentuk bulanan tidak cocok)")?;
    Ok(list.iter().map(|x| parse_myquran_day(x, src)).collect())
}

pub fn parse_myquran_daily(v: &serde_json::Value, src: &str) -> Result<DaySchedule, String> {
    let jadwal = v
        .get("data")
        .and_then(|d| d.get("jadwal"))
        .ok_or("data.jadwal tidak ada")?;
    if !jadwal.is_object() {
        return Err("data.jadwal bukan object".into());
    }
    Ok(parse_myquran_day(jadwal, src))
}

pub fn parse_sihat_month(v: &serde_json::Value, src: &str) -> Result<Vec<DaySchedule>, String> {
    let data = arr(v, "data")?;
    let mut out = Vec::new();
    for x in data {
        out.push(DaySchedule {
            date: s(x, "tanggal_masehi"),
            imsak: s(x, "imsak"),
            subuh: s(x, "subuh"),
            terbit: String::new(),
            dhuha: String::new(),
            dzuhur: s(x, "zuhur"),
            ashar: s(x, "ashar"),
            maghrib: s(x, "maghrib"),
            isya: s(x, "isya"),
            source: src.to_string(),
        });
    }
    Ok(out)
}

// Daftar wilayah SIHAT toleran: item string atau object berkode+nama.
pub fn parse_sihat_wilayah(v: &serde_json::Value) -> Result<Vec<City>, String> {
    let data = match v.get("data") {
        Some(serde_json::Value::Array(a)) => a.clone(),
        _ => return Err("data SIHAT bukan array".into()),
    };
    let mut out = Vec::new();
    for x in &data {
        if let Some(name) = x.as_str() {
            out.push(City {
                id: name.to_string(),
                name: name.to_string(),
                ..Default::default()
            });
            continue;
        }
        let kode = ["kode", "kode_provinsi", "kode_kabupaten", "id"]
            .iter()
            .map(|k| s(x, k))
            .find(|t| !t.is_empty())
            .unwrap_or_default();
        let nama = ["nama_provinsi", "nama_kabupaten", "nama", "provinsi", "kabupaten", "name"]
            .iter()
            .map(|k| s(x, k))
            .find(|t| !t.is_empty())
            .unwrap_or_default();
        if !nama.is_empty() {
            out.push(City {
                id: if kode.is_empty() { nama.clone() } else { kode },
                name: nama,
                ..Default::default()
            });
        }
    }
    Ok(out)
}

pub fn parse_equran_kabkota(v: &serde_json::Value, provinsi: &str) -> Result<Vec<City>, String> {
    let data = arr(v, "data")?;
    let mut out = Vec::new();
    for x in data {
        if let Some(name) = x.as_str() {
            out.push(City {
                id: name.to_string(),
                name: name.to_string(),
                province: provinsi.to_string(),
                ..Default::default()
            });
        }
    }
    Ok(out)
}

pub fn parse_equran_month(v: &serde_json::Value, src: &str) -> Result<Vec<DaySchedule>, String> {
    let jadwal = v
        .get("data")
        .and_then(|d| d.get("jadwal"))
        .ok_or("data.jadwal tidak ada")?;
    let list = jadwal.as_array().ok_or("data.jadwal bukan array")?;
    Ok(list
        .iter()
        .map(|x| DaySchedule {
            date: s(x, "tanggal_lengkap"),
            imsak: s(x, "imsak"),
            subuh: s(x, "subuh"),
            terbit: s(x, "terbit"),
            dhuha: s(x, "dhuha"),
            dzuhur: s(x, "dzuhur"),
            ashar: s(x, "ashar"),
            maghrib: s(x, "maghrib"),
            isya: s(x, "isya"),
            source: src.to_string(),
        })
        .collect())
}

pub fn parse_zakiego_search(v: &serde_json::Value) -> Result<Vec<City>, String> {
    let cities = arr(v, "cities")?;
    Ok(cities
        .iter()
        .map(|x| City {
            id: s(x, "id"),
            name: s(x, "name"),
            province: s(x, "province"),
            slug: s(x, "slug"),
            lat: x.get("latitude").and_then(|n| n.as_f64()).unwrap_or(0.0),
            lng: x.get("longitude").and_then(|n| n.as_f64()).unwrap_or(0.0),
            timezone: s(x, "timezone"),
        })
        .filter(|c| !c.slug.is_empty())
        .collect())
}

fn parse_zakiego_day(x: &serde_json::Value, src: &str) -> Result<DaySchedule, String> {
    let t = x.get("times").ok_or("times tidak ada")?;
    Ok(DaySchedule {
        date: s(x, "date"),
        imsak: s(x, "imsak"),
        subuh: s(t, "fajr"),
        terbit: s(t, "sunrise"),
        dhuha: s(t, "dhuha"),
        dzuhur: s(t, "dhuhr"),
        ashar: s(t, "asr"),
        maghrib: s(t, "maghrib"),
        isya: s(t, "isha"),
        source: src.to_string(),
    })
}

pub fn parse_zakiego_month(v: &serde_json::Value, src: &str) -> Result<Vec<DaySchedule>, String> {
    let days = arr(v, "days")?;
    let mut out = Vec::new();
    for x in days {
        out.push(parse_zakiego_day(x, src)?);
    }
    Ok(out)
}

pub fn parse_aladhan_month(v: &serde_json::Value, src: &str) -> Result<Vec<DaySchedule>, String> {
    let data = arr(v, "data")?;
    let mut out = Vec::new();
    for x in data {
        let t = x.get("timings").ok_or("timings tidak ada")?;
        let gd = s(
            x.get("date")
                .and_then(|d| d.get("gregorian"))
                .unwrap_or(&serde_json::Value::Null),
            "date",
        );
        // format "DD-MM-YYYY"
        let parts: Vec<&str> = gd.split('-').collect();
        let date = if parts.len() == 3 {
            format!("{}-{:0>2}-{:0>2}", parts[2], parts[1], parts[0])
        } else {
            String::new()
        };
        out.push(DaySchedule {
            date,
            imsak: trim_suffix_time(&s(t, "Imsak")),
            subuh: trim_suffix_time(&s(t, "Fajr")),
            terbit: trim_suffix_time(&s(t, "Sunrise")),
            dhuha: String::new(),
            dzuhur: trim_suffix_time(&s(t, "Dhuhr")),
            ashar: trim_suffix_time(&s(t, "Asr")),
            maghrib: trim_suffix_time(&s(t, "Maghrib")),
            isya: trim_suffix_time(&s(t, "Isha")),
            source: src.to_string(),
        });
    }
    Ok(out)
}

// ---------- trait Provider ----------

pub trait Provider: Send + Sync {
    #[allow(dead_code)]
    fn id(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn source_label(&self) -> &'static str;
    fn search(
        &self,
        agent: &ureq::Agent,
        cfg: &crate::config::Config,
        q: &str,
    ) -> Result<Vec<City>, FetchError>;
    fn month(
        &self,
        agent: &ureq::Agent,
        cfg: &crate::config::Config,
        city: &City,
        y: i32,
        m: u32,
    ) -> Result<Vec<DaySchedule>, FetchError>;
}

fn fatal(s: String) -> FetchError {
    FetchError::Fatal(s)
}

fn path_escape(seg: &str) -> String {
    let mut out = String::new();
    for b in seg.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

const MYQURAN: &str = "https://api.myquran.com/v2";
pub struct MyQuran;
impl Provider for MyQuran {
    fn id(&self) -> &'static str {
        "myquran"
    }
    fn label(&self) -> &'static str {
        "MyQuran v2"
    }
    fn source_label(&self) -> &'static str {
        "MyQuran v2 (Kemenag)"
    }
    fn search(
        &self,
        agent: &ureq::Agent,
        _cfg: &crate::config::Config,
        q: &str,
    ) -> Result<Vec<City>, FetchError> {
        if q.trim().is_empty() {
            return Err(fatal("kata pencarian kosong".into()));
        }
        let url = format!("{MYQURAN}/sholat/kota/cari/{}", path_escape(q.trim()));
        let v = get_json(agent, &url, &[], &[])?;
        parse_myquran_search(&v).map_err(fatal)
    }
    fn month(
        &self,
        agent: &ureq::Agent,
        _cfg: &crate::config::Config,
        city: &City,
        y: i32,
        m: u32,
    ) -> Result<Vec<DaySchedule>, FetchError> {
        let url = format!("{MYQURAN}/sholat/jadwal/{}/{}/{:02}", city.id, y, m);
        match get_json(agent, &url, &[], &[]) {
            Ok(v) => match parse_myquran_month(&v, self.source_label()) {
                Ok(days) if !days.is_empty() => return Ok(days),
                Ok(_) => {}
                Err(_) => {}
            },
            Err(e @ FetchError::RateLimited) => return Err(e),
            Err(FetchError::Retryable(_)) => {}
            Err(e) => return Err(e),
        }
        // Fallback: loop harian.
        let mut out = Vec::new();
        for d in 1..=days_in_month(y, m) {
            let url = format!("{MYQURAN}/sholat/jadwal/{}/{}/{:02}/{:02}", city.id, y, m, d);
            let v = get_json(agent, &url, &[], &[])?;
            out.push(parse_myquran_daily(&v, self.source_label()).map_err(fatal)?);
        }
        Ok(out)
    }
}

const SIHAT: &str = "https://sihat.kemenag.dev/api/v1/public";
pub struct Sihat;
impl Sihat {
    fn headers(cfg: &crate::config::Config) -> Vec<(String, String)> {
        vec![(
            "Authorization".to_string(),
            format!("Bearer {}", cfg.sihat_token),
        )]
    }
}
impl Provider for Sihat {
    fn id(&self) -> &'static str {
        "sihat"
    }
    fn label(&self) -> &'static str {
        "SIHAT Kemenag"
    }
    fn source_label(&self) -> &'static str {
        "SIHAT Kemenag"
    }
    fn search(
        &self,
        _agent: &ureq::Agent,
        _cfg: &crate::config::Config,
        _q: &str,
    ) -> Result<Vec<City>, FetchError> {
        Err(fatal(
            "SIHAT memakai daftar provinsi/kabupaten di Pengaturan".into(),
        ))
    }
    fn month(
        &self,
        agent: &ureq::Agent,
        cfg: &crate::config::Config,
        city: &City,
        y: i32,
        m: u32,
    ) -> Result<Vec<DaySchedule>, FetchError> {
        if cfg.sihat_token.trim().is_empty() {
            return Err(fatal("token SIHAT kosong".into()));
        }
        let q: Vec<(&str, String)> = vec![
            ("wilayah", city.id.clone()),
            ("tahun", y.to_string()),
            ("bulan", format!("{m:02}")),
        ];
        let h = Self::headers(cfg);
        let url = format!("{SIHAT}/jadwal-salat/bulanan");
        let v = get_json(agent, &url, &q, &h)?;
        parse_sihat_month(&v, self.source_label()).map_err(fatal)
    }
}

pub fn sihat_provinces(
    agent: &ureq::Agent,
    cfg: &crate::config::Config,
) -> Result<Vec<City>, FetchError> {
    let h = Sihat::headers(cfg);
    let v = get_json(agent, &format!("{SIHAT}/wilayah/provinsi"), &[], &h)?;
    parse_sihat_wilayah(&v).map_err(fatal)
}

pub fn sihat_kabupaten(
    agent: &ureq::Agent,
    cfg: &crate::config::Config,
    provinsi2: &str,
) -> Result<Vec<City>, FetchError> {
    let h = Sihat::headers(cfg);
    let v = get_json(
        agent,
        &format!("{SIHAT}/wilayah/kabupaten"),
        &[("provinsi", provinsi2.to_string())],
        &h,
    )?;
    parse_sihat_wilayah(&v).map_err(fatal)
}

const EQURAN: &str = "https://equran.id/api/v2/shalat";
pub struct Equran;
impl Provider for Equran {
    fn id(&self) -> &'static str {
        "equran"
    }
    fn label(&self) -> &'static str {
        "EQuran.id"
    }
    fn source_label(&self) -> &'static str {
        "EQuran.id"
    }
    fn search(
        &self,
        agent: &ureq::Agent,
        cfg: &crate::config::Config,
        q: &str,
    ) -> Result<Vec<City>, FetchError> {
        if cfg.provinsi.trim().is_empty() {
            return Err(fatal("isi nama provinsi dulu".into()));
        }
        let v = get_json(
            agent,
            &format!("{EQURAN}/kabkota"),
            &[("provinsi", cfg.provinsi.clone())],
            &[],
        )?;
        let all = parse_equran_kabkota(&v, &cfg.provinsi).map_err(fatal)?;
        let ql = q.trim().to_lowercase();
        Ok(all
            .into_iter()
            .filter(|c| ql.is_empty() || c.name.to_lowercase().contains(&ql))
            .collect())
    }
    fn month(
        &self,
        agent: &ureq::Agent,
        cfg: &crate::config::Config,
        city: &City,
        y: i32,
        m: u32,
    ) -> Result<Vec<DaySchedule>, FetchError> {
        let nama = if city.name.trim().is_empty() {
            cfg.kota_nama.clone()
        } else {
            city.name.clone()
        };
        let v = get_json(
            agent,
            &format!("{EQURAN}/"),
            &[
                ("provinsi", cfg.provinsi.clone()),
                ("kabkota", nama),
                ("bulan", m.to_string()),
                ("tahun", y.to_string()),
            ],
            &[],
        )?;
        parse_equran_month(&v, self.source_label()).map_err(fatal)
    }
}

pub fn equran_cities(
    agent: &ureq::Agent,
    provinsi: &str,
) -> Result<Vec<City>, FetchError> {
    let v = get_json(
        agent,
        &format!("{EQURAN}/kabkota"),
        &[("provinsi", provinsi.to_string())],
        &[],
    )?;
    parse_equran_kabkota(&v, provinsi).map_err(fatal)
}

const ZAKIEGO: &str = "https://sholat.zakiego.com/api/v1";
pub struct Zakiego;
impl Provider for Zakiego {
    fn id(&self) -> &'static str {
        "zakiego"
    }
    fn label(&self) -> &'static str {
        "ZAKIEGO"
    }
    fn source_label(&self) -> &'static str {
        "ZAKIEGO (kemendagri)"
    }
    fn search(
        &self,
        agent: &ureq::Agent,
        _cfg: &crate::config::Config,
        q: &str,
    ) -> Result<Vec<City>, FetchError> {
        let v = get_json(
            agent,
            &format!("{ZAKIEGO}/cities"),
            &[("q", q.trim().to_string())],
            &[],
        )?;
        parse_zakiego_search(&v).map_err(fatal)
    }
    fn month(
        &self,
        agent: &ureq::Agent,
        _cfg: &crate::config::Config,
        city: &City,
        y: i32,
        m: u32,
    ) -> Result<Vec<DaySchedule>, FetchError> {
        if city.slug.trim().is_empty() {
            return Err(fatal("slug ZAKIEGO kosong".into()));
        }
        let v = get_json(
            agent,
            &format!("{ZAKIEGO}/schedule/{}", path_escape(&city.slug)),
            &[("month", format!("{y}-{m:02}"))],
            &[],
        )?;
        match parse_zakiego_month(&v, self.source_label()) {
            Ok(days) if !days.is_empty() => return Ok(days),
            _ => {}
        }
        let mut out = Vec::new();
        for d in 1..=days_in_month(y, m) {
            let v = get_json(
                agent,
                &format!("{ZAKIEGO}/schedule/{}", path_escape(&city.slug)),
                &[("date", format!("{y}-{m:02}-{d:02}"))],
                &[],
            )?;
            out.push(parse_zakiego_day(&v, self.source_label()).map_err(fatal)?);
        }
        Ok(out)
    }
}

pub struct Aladhan;
impl Provider for Aladhan {
    fn id(&self) -> &'static str {
        "aladhan"
    }
    fn label(&self) -> &'static str {
        "Aladhan M20"
    }
    fn source_label(&self) -> &'static str {
        "Aladhan M20"
    }
    fn search(
        &self,
        _agent: &ureq::Agent,
        cfg: &crate::config::Config,
        _q: &str,
    ) -> Result<Vec<City>, FetchError> {
        if cfg.lat == 0.0 && cfg.lng == 0.0 {
            return Err(fatal("isi lat/lng dulu di Pengaturan".into()));
        }
        Ok(vec![City {
            id: cfg.kota_id.clone(),
            name: if cfg.kota_nama.is_empty() {
                "Koordinat pilihan".into()
            } else {
                cfg.kota_nama.clone()
            },
            province: cfg.provinsi.clone(),
            slug: cfg.slug.clone(),
            lat: cfg.lat,
            lng: cfg.lng,
            timezone: cfg.timezone.clone(),
        }])
    }
    fn month(
        &self,
        agent: &ureq::Agent,
        _cfg: &crate::config::Config,
        city: &City,
        y: i32,
        m: u32,
    ) -> Result<Vec<DaySchedule>, FetchError> {
        if city.lat == 0.0 && city.lng == 0.0 {
            return Err(fatal("lat/lng kosong".into()));
        }
        let v = get_json(
            agent,
            &format!("https://api.aladhan.com/v1/calendar/{y}/{m}"),
            &[
                ("latitude", city.lat.to_string()),
                ("longitude", city.lng.to_string()),
                ("method", "20".to_string()),
            ],
            &[],
        )?;
        parse_aladhan_month(&v, self.source_label()).map_err(fatal)
    }
}

pub fn provider_by_id(id: &str) -> Option<Box<dyn Provider>> {
    match id {
        "myquran" => Some(Box::new(MyQuran)),
        "sihat" => Some(Box::new(Sihat)),
        "equran" => Some(Box::new(Equran)),
        "zakiego" => Some(Box::new(Zakiego)),
        "aladhan" => Some(Box::new(Aladhan)),
        _ => None,
    }
}

pub fn geocode_wilayah(agent: &ureq::Agent, query: &str) -> Result<Vec<City>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let body = agent
        .get("https://nominatim.openstreetmap.org/search")
        .header("User-Agent", "miqat-adzan/0.1")
        .query("q", q)
        .query("format", "json")
        .query("addressdetails", "1")
        .query("countrycodes", "id")
        .query("limit", "8")
        .call()
        .map_err(|e| format!("Gagal menghubungi Nominatim: {e}"))?
        .into_body()
        .read_to_string()
        .map_err(|e| format!("Gagal membaca respons Nominatim: {e}"))?;
    let arr: Vec<serde_json::Value> =
        serde_json::from_str(&body).map_err(|e| format!("Format JSON Nominatim tidak valid: {e}"))?;
    let mut out = Vec::new();
    for item in arr {
        let lat: f64 = item
            .get("lat")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0);
        let lng: f64 = item
            .get("lon")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0);
        let display = item
            .get("display_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let addr = item.get("address");
        let prov = addr
            .and_then(|a| a.get("state"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let kota = addr
            .and_then(|a| {
                a.get("city")
                    .or_else(|| a.get("county"))
                    .or_else(|| a.get("municipality"))
                    .or_else(|| a.get("town"))
            })
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        out.push(City {
            timezone: "Asia/Jakarta".to_string(),
            id: format!("{lat:.4},{lng:.4}"),
            name: display,
            province: prov,
            slug: kota,
            lat,
            lng,
        });
    }
    Ok(out)
}

// ---------- cache ----------

#[derive(Clone, Serialize, Deserialize)]
pub struct CacheFile {
    pub fetched_at: String,
    pub provider: String,
    pub city: String,
    pub days: Vec<DaySchedule>,
}

pub fn cache_path(data_dir: &Path, provider: &str, city_id: &str, y: i32, m: u32) -> PathBuf {
    data_dir.join("cache").join(format!(
        "{}_{}_{:04}-{:02}.json",
        sanitize_id(provider),
        sanitize_id(city_id),
        y,
        m
    ))
}

pub fn load_cache(path: &Path, y: i32, m: u32) -> Option<CacheFile> {
    let bytes = std::fs::read(path).ok()?;
    let c: CacheFile = serde_json::from_slice(&bytes).ok()?;
    if c.days.len() as u32 == days_in_month(y, m) {
        Some(c)
    } else {
        None
    }
}

pub fn save_cache(path: &Path, c: &CacheFile) -> Result<(), String> {
    let s = serde_json::to_string_pretty(c).map_err(|e| e.to_string())?;
    atomic_write(path, s.as_bytes()).map_err(|e| format!("gagal menulis cache: {e}"))
}

fn synth_from_nearest(
    data_dir: &Path,
    cfg: &crate::config::Config,
    y: i32,
    m: u32,
) -> Option<Vec<DaySchedule>> {
    // Cari cache bulan terdekat sebelumnya (mundur maks 3 bulan, provider apa pun, kota sama).
    let (mut cy, mut cm) = (y, m);
    for _ in 0..3 {
        (cy, cm) = prev_month(cy, cm);
        let dir = data_dir.join("cache");
        let rd = std::fs::read_dir(&dir).ok()?;
        let mut best: Option<(String, CacheFile)> = None;
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if !name.contains(&format!("_{}_", sanitize_id(&cfg.kota_id))) {
                continue;
            }
            if let Some(c) = load_cache(&ent.path(), cy, cm) {
                if best.is_none() {
                    best = Some((name, c));
                }
            }
        }
        if let Some((_, c)) = best {
            let dim = days_in_month(y, m);
            let mut out = Vec::new();
            for d in 1..=dim {
                let src = c.days.get((d - 1) as usize).or(c.days.last())?.clone();
                let mut day = src;
                day.date = format!("{y:04}-{m:02}-{d:02}");
                if !day.source.contains("(cache lalu)") {
                    day.source = format!("{} (cache lalu)", day.source);
                }
                out.push(day);
            }
            return Some(out);
        }
    }
    None
}

// ---------- perintah fetch ----------

#[derive(Clone)]
pub enum FetchCmd {
    EnsureMonth {
        cfg: crate::config::Config,
        y: i32,
        m: u32,
        force: bool,
    },
    SearchCities {
        provider: String,
        cfg: crate::config::Config,
        q: String,
        gen: u64,
    },
    EquranCities {
        provinsi: String,
        gen: u64,
    },
    SihatProvinces {
        gen: u64,
    },
    SihatKabupaten {
        provinsi2digit: String,
        gen: u64,
    },
}

fn log_line(shared: &Shared, tag: &str, msg: String) {
    let off = {
        let g = shared.lock();
        g.config.offset_secs()
    };
    shared.logger.write(off, tag, &msg);
}

fn try_provider(
    agent: &ureq::Agent,
    shared: &Shared,
    pid: &str,
    cfg: &crate::config::Config,
    city: &City,
    y: i32,
    m: u32,
) -> Result<Vec<DaySchedule>, String> {
    let prov = provider_by_id(pid).ok_or_else(|| format!("provider '{pid}' tidak dikenal"))?;
    log_line(
        shared,
        "FETCH",
        format!(
            "muat jadwal {} bulan {:04}-{:02} kota {}",
            prov.label(),
            y,
            m,
            city.name
        ),
    );
    let mut last = String::new();
    for attempt in 0..2 {
        match prov.month(agent, cfg, city, y, m) {
            Ok(days) => {
                if days.len() as u32 == days_in_month(y, m) {
                    return Ok(days);
                }
                last = format!(
                    "jumlah hari {} bukan {}",
                    days.len(),
                    days_in_month(y, m)
                );
            }
            Err(FetchError::RateLimited) => {
                last = "rate limit (429)".into();
                log_line(
                    shared,
                    "FETCH",
                    format!("{} gagal ({}): {}", prov.label(), y, last),
                );
                break;
            }
            Err(FetchError::Retryable(e)) => {
                last = e;
                log_line(
                    shared,
                    "FETCH",
                    format!(
                        "{} gagal percobaan {} ({:04}-{:02}): {}",
                        prov.label(),
                        attempt + 1,
                        y,
                        m,
                        last
                    ),
                );
                if attempt == 0 {
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
            Err(FetchError::Fatal(e)) => {
                last = e;
                log_line(
                    shared,
                    "FETCH",
                    format!("{} gagal ({:04}-{:02}): {}", prov.label(), y, m, last),
                );
                break;
            }
        }
    }
    Err(last)
}

fn ensure_month(shared: &Shared, cfg: &crate::config::Config, y: i32, m: u32, force: bool) {
    if cfg.kota_id.trim().is_empty() && cfg.kota_provider != "aladhan" {
        return;
    }
    let data_dir = {
        let g = shared.lock();
        g.exe_dir.join("data")
    };
    let city = City::from_cfg(cfg);
    let city_key = if cfg.kota_provider == "sihat" || cfg.kota_provider == "zakiego" {
        if cfg.kota_provider == "zakiego" && !cfg.slug.is_empty() {
            cfg.kota_id.clone()
        } else {
            cfg.kota_id.clone()
        }
    } else {
        cfg.kota_id.clone()
    };
    let now_local = Utc::now().with_timezone(&crate::config::fixed_offset(&cfg.timezone));
    let is_current = (now_local.year() as i32, now_local.month()) == (y, m);
    let today_str = now_local.format("%Y-%m-%d").to_string();

    let finish = |shared: &Shared, days: Vec<DaySchedule>, label_cache: Option<String>, pid: &str| {
        let pid_owned = pid.to_string();
        let mut g = shared.lock();
        if is_current {
            g.view.month = days.clone();
            g.view.today = days.iter().find(|d| d.date == today_str).cloned();
            g.view.source_label = days
                .first()
                .map(|d| d.source.clone())
                .unwrap_or_default();
            g.view.cache_at = label_cache;
        }
        drop(g);
        if is_current {
            shared.clear_error(ErrKind::Fetch);
        }
        let _ = pid_owned;
    };

    // 1) cache disk valid (bukan force)
    if !force {
        let p = cache_path(&data_dir, &cfg.kota_provider, &city_key, y, m);
        if let Some(c) = load_cache(&p, y, m) {
            log_line(
                shared,
                "FETCH",
                format!(
                    "pakai cache {:04}-{:02} dari {}",
                    y, m, c.fetched_at
                ),
            );
            finish(shared, c.days, Some(format!("cache {}", c.fetched_at)), &c.provider);
            return;
        }
    }

    // rantai fallback
    let mut chain: Vec<String> = vec![cfg.kota_provider.clone()];
    for p in ["myquran", "equran", "zakiego", "aladhan"] {
        if !chain.iter().any(|x| x == p) {
            chain.push(p.to_string());
        }
    }
    let agent = make_agent();
    let mut last_err = String::new();
    for pid in &chain {
        let eligible = match pid.as_str() {
            "equran" => !cfg.provinsi.trim().is_empty() && !cfg.kota_nama.trim().is_empty(),
            "zakiego" => !cfg.slug.trim().is_empty(),
            "aladhan" => cfg.lat != 0.0 || cfg.lng != 0.0,
            "sihat" => !cfg.sihat_token.trim().is_empty(),
            _ => !city_key.trim().is_empty() || pid == "aladhan",
        };
        if !eligible {
            continue;
        }
        if pid == "sihat" && cfg.sihat_token.trim().is_empty() {
            continue;
        }
        match try_provider(&agent, shared, pid, cfg, &city, y, m) {
            Ok(mut days) => {
                let _ = &mut days;
                let label = days.first().map(|d| d.source.clone()).unwrap_or_default();
                let fetched_at = now_local.format("%Y-%m-%d %H:%M:%S %z").to_string();
                let cache = CacheFile {
                    fetched_at: fetched_at.clone(),
                    provider: pid.clone(),
                    city: city.name.clone(),
                    days: days.clone(),
                };
                let p = cache_path(&data_dir, pid, &city_key, y, m);
                match save_cache(&p, &cache) {
                    Ok(()) => {}
                    Err(e) => log_line(shared, "FETCH", e),
                }
                log_line(
                    shared,
                    "FETCH",
                    format!(
                        "sukses {} {:04}-{:02}: {} ({} hari) pukul {}",
                        pid, y, m, label, days.len(), fetched_at
                    ),
                );
                finish(shared, days, Some(fetched_at), pid);
                return;
            }
            Err(e) => last_err = format!("{}: {}", pid, e),
        }
    }

    // sintesis cache lalu
    if let Some(mut days) = synth_from_nearest(&data_dir, cfg, y, m) {
        let label = days.first().map(|d| d.source.clone()).unwrap_or_default();
        log_line(
            shared,
            "FETCH",
            format!("semua provider gagal, sintesis cache lalu {:04}-{:02}: {}", y, m, label),
        );
        let cache = CacheFile {
            fetched_at: now_local.format("%Y-%m-%d %H:%M:%S %z").to_string(),
            provider: "sintesis".to_string(),
            city: city.name.clone(),
            days: days.clone(),
        };
        let p = cache_path(&data_dir, "sintesis", &city_key, y, m);
        let _ = save_cache(&p, &cache);
        days.retain(|_| true);
        finish(shared, days, Some("cache lalu (offline)".to_string()), "sintesis");
        return;
    }

    let msg = if last_err.is_empty() {
        "tidak ada provider yang bisa dipakai".to_string()
    } else {
        last_err
    };
    shared.report(
        ErrKind::Fetch,
        Some(&format!(
            "Jadwal bulan {:04}-{:02} gagal dimuat",
            y, m
        )),
        format!("jadwal {:04}-{:02} gagal semua provider: {}", y, m, msg),
    );
}

fn set_search(shared: &Shared, gen: u64, provider: &str, results: Vec<City>, message: String) {
    let mut g = shared.lock();
    g.search.gen = gen;
    g.search.provider = provider.to_string();
    g.search.results = results;
    g.search.message = message;
}

pub fn run_worker(rx: Receiver<FetchCmd>, shared: &Shared) {
    let agent = make_agent();
    while let Ok(cmd) = rx.recv() {
        match cmd {
            FetchCmd::EnsureMonth { cfg, y, m, force } => {
                ensure_month(shared, &cfg, y, m, force)
            }
            FetchCmd::SearchCities {
                provider,
                cfg,
                q,
                gen,
            } => match provider_by_id(&provider) {
                Some(p) => match p.search(&agent, &cfg, &q) {
                    Ok(mut results) => {
                        let n = results.len();
                        // lengkapi kota dari provider yang minim field
                        for c in results.iter_mut() {
                            if c.province.is_empty() {
                                c.province = cfg.provinsi.clone();
                            }
                            if c.timezone.is_empty() {
                                c.timezone = cfg.timezone.clone();
                            }
                        }
                        set_search(
                            shared,
                            gen,
                            &provider,
                            results,
                            format!("{} hasil ditemukan", n),
                        );
                    }
                    Err(e) => {
                        log_line(shared, "FETCH", format!("cari kota {} gagal: {}", provider, e.describe()));
                        set_search(shared, gen, &provider, vec![], format!("Pencarian gagal: {}", e.describe()));
                    }
                },
                None => set_search(shared, gen, &provider, vec![], "Provider tidak dikenal".into()),
            },
            FetchCmd::EquranCities { provinsi, gen } => match equran_cities(&agent, &provinsi) {
                Ok(results) => {
                    let n = results.len();
                    set_search(shared, gen, "equran", results, format!("{} kota/kabupaten", n));
                }
                Err(e) => set_search(
                    shared,
                    gen,
                    "equran",
                    vec![],
                    format!("Gagal memuat daftar kota: {}", e.describe()),
                ),
            },
            FetchCmd::SihatProvinces { gen } => {
                let cfg = { shared.lock().config.clone() };
                match sihat_provinces(&agent, &cfg) {
                    Ok(results) => {
                        let n = results.len();
                        set_search(shared, gen, "sihat-provinsi", results, format!("{} provinsi", n));
                    }
                    Err(e) => set_search(
                        shared,
                        gen,
                        "sihat-provinsi",
                        vec![],
                        format!("Gagal memuat provinsi: {}", e.describe()),
                    ),
                }
            }
            FetchCmd::SihatKabupaten {
                provinsi2digit,
                gen,
            } => {
                let cfg = { shared.lock().config.clone() };
                match sihat_kabupaten(&agent, &cfg, &provinsi2digit) {
                    Ok(results) => {
                        let n = results.len();
                        set_search(shared, gen, "sihat-kabupaten", results, format!("{} kabupaten/kota", n));
                    }
                    Err(e) => set_search(
                        shared,
                        gen,
                        "sihat-kabupaten",
                        vec![],
                        format!("Gagal memuat kabupaten: {}", e.describe()),
                    ),
                }
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn fixture(name: &str) -> serde_json::Value {
        let _ = name;
        let path = format!("tests/fixtures/{name}");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("fixture hilang: {path}"));
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn parser_myquran() {
        let cari = fixture("myquran_cari.json");
        let cities = parse_myquran_search(&cari).unwrap();
        assert_eq!(cities.len(), 2);
        assert_eq!(cities[1].id, "1632");
        assert_eq!(cities[1].name, "KOTA KEDIRI");

        let harian = fixture("myquran_harian.json");
        let d = parse_myquran_daily(&harian, "MyQuran v2 (Kemenag)").unwrap();
        assert_eq!(d.date, "2026-12-09");
        assert_eq!(d.subuh, "03:44");
        assert_eq!(d.isya, "19:00");

        let bulanan = fixture("myquran_bulanan.json");
        let days = parse_myquran_month(&bulanan, "MyQuran v2 (Kemenag)").unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(days[0].dzuhur, "11:24");
    }

    #[test]
    fn parser_sihat() {
        let v = fixture("sihat_bulanan.json");
        let days = parse_sihat_month(&v, "SIHAT Kemenag").unwrap();
        assert_eq!(days[0].dzuhur, "11:24");
        assert_eq!(days[0].terbit, "");
        assert_eq!(days[0].dhuha, "");
    }

    #[test]
    fn parser_equran() {
        let v = fixture("equran_jadwal.json");
        let days = parse_equran_month(&v, "EQuran.id").unwrap();
        assert_eq!(days[0].date, "2026-12-01");
        assert_eq!(days[0].subuh, "03:42");
        let k = fixture("equran_kabkota.json");
        let cities = parse_equran_kabkota(&k, "Jawa Timur").unwrap();
        assert_eq!(cities[0].name, "Kab. Bangkalan");
    }

    #[test]
    fn parser_zakiego() {
        let v = fixture("zakiego_month.json");
        let days = parse_zakiego_month(&v, "ZAKIEGO (kemendagri)").unwrap();
        assert_eq!(days[0].subuh, "03:42");
        assert_eq!(days[0].dzuhur, "11:24");
        let c = fixture("zakiego_cities.json");
        let cities = parse_zakiego_search(&c).unwrap();
        assert_eq!(cities[0].slug, "kab-kediri");
        assert!(cities[0].lat != 0.0);
    }

    #[test]
    fn parser_aladhan_sufiks_terpotong() {
        let v = fixture("aladhan_calendar.json");
        let days = parse_aladhan_month(&v, "Aladhan M20").unwrap();
        assert_eq!(days[0].date, "2026-12-01");
        assert_eq!(days[0].subuh, "03:40");
        assert!(!days[0].subuh.contains(' '));
    }

    #[test]
    fn jumlah_hari_bulan() {
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2028, 2), 29);
    }
}
