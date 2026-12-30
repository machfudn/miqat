// Scheduler thread: tick 1 detik, due_actions murni, tembak adzan.

use crate::audio::{
    apply_prevent_sleep, collect_silent_risk_warnings, default_audio_path, probe_audio_context,
    resolve_audio, PlayOptions, PlayingInfo,
};
use crate::config::{fixed_offset, PrayerKind};
use crate::schedule::{next_month, DaySchedule, FetchCmd};
use crate::{ErrKind, Shared};
use chrono::{Datelike as _, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};
use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Due {
    Fire,
    SkipPast,
}

fn parse_hhmm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

fn apply_offset(time: NaiveTime, minutes: i32) -> NaiveTime {
    let secs = time.num_seconds_from_midnight() as i64 + (minutes as i64) * 60;
    let wrapped = secs.rem_euclid(86_400) as u32;
    NaiveTime::from_num_seconds_from_midnight_opt(wrapped, 0).unwrap_or(time)
}

pub fn effective_day_schedule(
    today_str: &str,
    api_today: Option<&DaySchedule>,
    cfg: &crate::config::Config,
) -> Option<DaySchedule> {
    let mut base = if cfg.manual_mode {
        let mut d = DaySchedule {
            date: today_str.to_string(),
            source: "Manual (Offline)".to_string(),
            ..Default::default()
        };
        for kind in PrayerKind::ALL {
            if let Some(t) = cfg.manual_times.get(kind.key()) {
                match kind {
                    PrayerKind::Subuh => d.subuh = t.clone(),
                    PrayerKind::Dzuhur => d.dzuhur = t.clone(),
                    PrayerKind::Ashar => d.ashar = t.clone(),
                    PrayerKind::Maghrib => d.maghrib = t.clone(),
                    PrayerKind::Isya => d.isya = t.clone(),
                }
            }
        }
        d
    } else {
        api_today?.clone()
    };

    if !cfg.offsets.is_empty() {
        for kind in PrayerKind::ALL {
            let off = cfg.offsets.get(kind.key()).copied().unwrap_or(0);
            if off == 0 {
                continue;
            }
            if let Some(t) = parse_hhmm(base.time(kind)) {
                let adj = apply_offset(t, off).format("%H:%M").to_string();
                match kind {
                    PrayerKind::Subuh => base.subuh = adj,
                    PrayerKind::Dzuhur => base.dzuhur = adj,
                    PrayerKind::Ashar => base.ashar = adj,
                    PrayerKind::Maghrib => base.maghrib = adj,
                    PrayerKind::Isya => base.isya = adj,
                }
            }
        }
    }
    Some(base)
}

fn custom_event_matches_date(
    ev: &crate::config::CustomSchedule,
    today_str: &str,
    weekday_mon0: u8,
) -> bool {
    if !ev.enabled {
        return false;
    }
    if !ev.weekdays.is_empty() && !ev.weekdays.contains(&weekday_mon0) {
        return false;
    }
    match (ev.start_date.as_deref(), ev.end_date.as_deref()) {
        (Some(s), Some(e)) => today_str >= s && today_str <= e,
        (Some(s), None) => today_str == s,
        (None, Some(e)) => today_str <= e,
        (None, None) => true,
    }
}

pub fn due_actions(
    now: NaiveDateTime,
    today: &DaySchedule,
    fired: &HashSet<String>,
    skipped: &HashSet<String>,
) -> Vec<(PrayerKind, Due)> {
    let mut out = Vec::new();
    let date = NaiveDate::parse_from_str(&today.date, "%Y-%m-%d").ok();
    let Some(date) = date else { return out };
    for kind in PrayerKind::ALL {
        let t = today.time(kind);
        let Some(time) = parse_hhmm(t) else { continue };
        let key = format!("{}:{}", today.date, kind.key());
        if fired.contains(&key) || skipped.contains(&key) {
            continue;
        }
        let target = date.and_time(time);
        let diff = now.signed_duration_since(target).num_seconds();
        if (0..=120).contains(&diff) {
            out.push((kind, Due::Fire));
        } else if diff > 120 {
            out.push((kind, Due::SkipPast));
        }
    }
    out
}

pub fn run(shared: &Shared, fetch_tx: Sender<FetchCmd>) {
    let player = shared.player.clone();
    {
        let cfg = shared.lock().config.clone();
        shared.logger.write(
            cfg.offset_secs(),
            "INFO",
            &format!(
                "Scheduler aktif (timezone={}, manual_mode={}, auto_fetch={})",
                cfg.timezone, cfg.manual_mode, cfg.auto_fetch
            ),
        );
    }
    let mut last_date: Option<NaiveDate> = None;
    let mut pending_since: Option<Instant> = None;
    let mut warned_for: Option<NaiveDate> = None;
    let mut last_hb: Option<(NaiveDate, u32)> = None;
    let mut last_now_naive: Option<NaiveDateTime> = None;
    let mut last_retry: Option<Instant> = None;
    let mut fallback_warned_for: Option<NaiveDate> = None;
    let mut last_prevent_sleep: Option<bool> = None;

    loop {
        std::thread::sleep(Duration::from_secs(1));

        let (cfg, today, ctx) = {
            let g = shared.lock();
            (g.config.clone(), g.view.today.clone(), g.ctx.clone())
        };
        if last_prevent_sleep != Some(cfg.prevent_sleep) {
            last_prevent_sleep = Some(cfg.prevent_sleep);
            let ok = apply_prevent_sleep(cfg.prevent_sleep);
            shared.logger.write(
                cfg.offset_secs(),
                if ok { "INFO" } else { "WARN" },
                &format!(
                    "Cegah PC Sleep {}: {}",
                    if cfg.prevent_sleep { "ON" } else { "OFF" },
                    if ok { "diterapkan" } else { "gagal" }
                ),
            );
        }
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
        let offset = fixed_offset(&cfg.timezone);
        let now_local = Utc::now().with_timezone(&offset);
        let now_naive_cur = now_local.naive_local();
        if let Some(prev) = last_now_naive {
            let jump = now_naive_cur.signed_duration_since(prev).num_seconds();
            if !(-5..=120).contains(&jump) {
                let mut g = shared.lock();
                g.fired.clear();
                g.skipped.clear();
                shared.logger.write(
                    cfg.offset_secs(),
                    "INFO",
                    &format!("Perubahan jam sistem terdeteksi ({jump}s), reset status jadwal harian"),
                );
            }
        }
        last_now_naive = Some(now_naive_cur);
        let today_date = now_local.date_naive();
        let today_str = today_date.format("%Y-%m-%d").to_string();

        // Rollover tanggal / today kosong.
        let today_matches = today
            .as_ref()
            .map(|t| t.date == today_str)
            .unwrap_or(false);
        if last_date != Some(today_date) {
            last_date = Some(today_date);
            pending_since = Some(Instant::now());
            last_retry = Some(Instant::now());
            {
                let mut g = shared.lock();
                g.fired.retain(|k| k.starts_with(&today_str));
                g.skipped.retain(|k| k.starts_with(&today_str));
            }
            let (y, m) = (today_date.year(), today_date.month());
            shared.logger.write(
                cfg.offset_secs(),
                "INFO",
                &format!("tanggal berubah ke {today_str} (bersihkan riwayat jadwal lama)"),
            );
            if cfg.auto_fetch && !cfg.manual_mode {
                let _ = fetch_tx.send(FetchCmd::EnsureMonth {
                    cfg: cfg.clone(),
                    y,
                    m,
                    force: false,
                });
                // Prefetch bulan berikutnya saat memasuki 3 hari terakhir bulan berjalan.
                if today_date.day() >= 28 {
                    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
                    let _ = fetch_tx.send(FetchCmd::EnsureMonth {
                        cfg: cfg.clone(),
                        y: ny,
                        m: nm,
                        force: false,
                    });
                }
            }
        } else if !today_matches && cfg.auto_fetch && !cfg.manual_mode {
            // Retry berkala setiap 15 menit jika jadwal hari ini masih kosong/gagal fetch.
            let should_retry = last_retry
                .map(|t| t.elapsed() >= Duration::from_secs(900))
                .unwrap_or(true);
            if should_retry {
                last_retry = Some(Instant::now());
                let (y, m) = (today_date.year(), today_date.month());
                shared.logger.write(
                    cfg.offset_secs(),
                    "INFO",
                    &format!("Retry ambil jadwal bulan {y}-{m:02} karena jadwal hari ini belum tersedia"),
                );
                let _ = fetch_tx.send(FetchCmd::EnsureMonth {
                    cfg: cfg.clone(),
                    y,
                    m,
                    force: false,
                });
            }
        }
        if !today_matches {
            if let Some(since) = pending_since {
                if since.elapsed() >= Duration::from_secs(10)
                    && warned_for != Some(today_date)
                {
                    warned_for = Some(today_date);
                    shared.logger.write(
                        cfg.offset_secs(),
                        "WARN",
                        &format!("jadwal hari ini kosong ({today_str})"),
                    );
                }
            }
        } else {
            pending_since = None;
        }

        // Heartbeat: menit 0 sekali per jam, siapkan bulan depan.
        if now_local.minute() == 0 {
            let key = (today_date, now_local.hour());
            if last_hb != Some(key) {
                last_hb = Some(key);
                shared.logger.write(
                    cfg.offset_secs(),
                    "INFO",
                    &format!(
                        "Heartbeat scheduler: now={} tz={} today_str={} today_view={}",
                        now_local.format("%Y-%m-%d %H:%M:%S"),
                        cfg.timezone,
                        today_str,
                        today.as_ref().map(|t| t.date.as_str()).unwrap_or("<none>")
                    ),
                );
                let (ny, nm) = next_month(today_date.year(), today_date.month());
                {
                    let g = shared.lock();
                    let has_next = g
                        .view
                        .month
                        .first()
                        .map(|d| d.date.starts_with(&format!("{ny:04}-{nm:02}")))
                        .unwrap_or(false);
                    if !has_next {
                        drop(g);
                        let _ = fetch_tx.send(FetchCmd::EnsureMonth {
                            cfg: cfg.clone(),
                            y: ny,
                            m: nm,
                            force: false,
                        });
                    }
                }
            }
        }

        // Bersihkan set lama bila terlalu besar.
        {
            let mut g = shared.lock();
            if g.fired.len() > 62 || g.skipped.len() > 62 {
                g.fired.retain(|k| k.starts_with(&today_str));
                g.skipped.retain(|k| k.starts_with(&today_str));
            }
        }

        let (fired, skipped) = {
            let g = shared.lock();
            (g.fired.clone(), g.skipped.clone())
        };
        let now_naive = now_local.naive_local();
        let data_dir = shared.lock().exe_dir.join("data");

        // Evaluasi jadwal custom non-sholat (independen dari jadwal API).
        let weekday_mon0 = now_local.weekday().num_days_from_monday() as u8;
        for ev in &cfg.custom_events {
            if !custom_event_matches_date(ev, &today_str, weekday_mon0) {
                continue;
            }
            let Some(t) = parse_hhmm(&ev.time) else { continue };
            let key = format!("{today_str}:custom:{}", ev.id);
            if fired.contains(&key) || skipped.contains(&key) {
                continue;
            }
            let target = today_date.and_time(t);
            let diff = now_naive.signed_duration_since(target).num_seconds();
            if (0..=120).contains(&diff) {
                shared.lock().fired.insert(key);
                let path = if ev.audio_path.trim().is_empty() {
                    default_audio_path(&data_dir)
                } else {
                    std::path::PathBuf::from(&ev.audio_path)
                };
                shared.logger.write(
                    cfg.offset_secs(),
                    "CUSTOM-OTOMATIS",
                    &format!("Memutar otomatis '{}' ({}) file {}", ev.title, ev.time, path.display()),
                );
                if cfg.notify_adzan {
                    crate::send_notification("Jadwal Khusus", &format!("{} ({})", ev.title, ev.time));
                }
                let opts = PlayOptions {
                    force_host_audio: cfg.force_host_audio,
                    auto_unmute_min: cfg.auto_unmute_master.then_some(cfg.min_master_volume),
                };
                if let Err(e) = player.play_with_info(
                    &path,
                    cfg.volume,
                    cfg.offset_secs(),
                    opts,
                    PlayingInfo {
                        label: ev.title.clone(),
                        kind: None,
                        is_auto: true,
                    },
                ) {
                    shared.logger.write(
                        cfg.offset_secs(),
                        "ERROR",
                        &format!("Gagal memutar otomatis '{}' ({}): {e}", ev.title, ev.time),
                    );
                }
            } else if diff > 120 {
                shared.lock().skipped.insert(key);
            }
        }

        let today_eff = effective_day_schedule(&today_str, today.as_ref(), &cfg).or_else(|| {
            let last_cached = shared.lock().view.month.last().cloned();
            if let Some(mut fb) = last_cached {
                fb.date = today_str.clone();
                if fallback_warned_for != Some(today_date) {
                    fallback_warned_for = Some(today_date);
                    shared.logger.write(
                        cfg.offset_secs(),
                        "WARN",
                        &format!("Jadwal {today_str} belum tersedia, menggunakan jadwal cache terakhir sebagai fallback"),
                    );
                }
                Some(fb)
            } else {
                None
            }
        });
        let Some(today) = today_eff else {
            continue;
        };
        if today.date != today_str {
            continue;
        }

        // Pengingat sebelum adzan (pre-adzan).
        if cfg.pre_adzan_minutes > 0 {
            for kind in PrayerKind::ALL {
                if !cfg.is_prayer_enabled(kind) {
                    continue;
                }
                let Some(t) = parse_hhmm(today.time(kind)) else { continue };
                let pre_t = apply_offset(t, -(cfg.pre_adzan_minutes as i32));
                let key = format!("{}:{}:pre", today.date, kind.key());
                if fired.contains(&key) || skipped.contains(&key) {
                    continue;
                }
                let target = today_date.and_time(pre_t);
                let diff = now_naive.signed_duration_since(target).num_seconds();
                if (0..=120).contains(&diff) {
                    shared.lock().fired.insert(key);
                    let path = if cfg.pre_adzan_audio.trim().is_empty() {
                        default_audio_path(&data_dir)
                    } else {
                        std::path::PathBuf::from(&cfg.pre_adzan_audio)
                    };
                    let vol = cfg.effective_volume(Some(kind));
                    let opts = PlayOptions {
                        force_host_audio: cfg.force_host_audio,
                        auto_unmute_min: cfg.auto_unmute_master.then_some(cfg.min_master_volume),
                    };
                    shared.logger.write(
                        cfg.offset_secs(),
                        "PENGINGAT-OTOMATIS",
                        &format!("Memutar otomatis pengingat {} ({} menit sebelum)", kind.label(), cfg.pre_adzan_minutes),
                    );
                    if cfg.notify_pre_adzan {
                        crate::send_notification(
                            "Pengingat Adzan",
                            &format!("{} menit lagi menuju {}", cfg.pre_adzan_minutes, kind.label()),
                        );
                    }
                    if let Err(e) = player.play_with_info(
                        &path,
                        vol,
                        cfg.offset_secs(),
                        opts,
                        PlayingInfo {
                            label: format!("Pengingat {}", kind.label()),
                            kind: Some(kind),
                            is_auto: true,
                        },
                    ) {
                        let bt = std::backtrace::Backtrace::force_capture();
                        shared.logger.write(
                            cfg.offset_secs(),
                            "ERROR",
                            &format!("Gagal memutar pengingat {}: {e}\nBacktrace:\n{bt}", kind.label()),
                        );
                    }
                } else if diff > 120 {
                    shared.lock().skipped.insert(key);
                }
            }
        }

        let actions = due_actions(now_naive, &today, &fired, &skipped);

        for (kind, due) in actions {
            let key = format!("{}:{}", today.date, kind.key());
            let target_hhmm = today.time(kind).to_string();
            match due {
                Due::SkipPast => {
                    shared.lock().skipped.insert(key);
                    shared.logger.write(
                        cfg.offset_secs(),
                        "SKIP",
                        &format!(
                            "{} {} lewat >120 dtk, tidak dibunyikan",
                            kind.label(),
                            target_hhmm
                        ),
                    );
                }
                Due::Fire => {
                    // Kunci fired dulu: kegagalan tidak diulang tiap detik.
                    shared.lock().fired.insert(key);
                    if !cfg.is_prayer_enabled(kind) {
                        shared.logger.write(
                            cfg.offset_secs(),
                            "SKIP",
                            &format!(
                                "{} {} dinonaktifkan oleh pengguna, tidak dibunyikan",
                                kind.label(),
                                target_hhmm
                            ),
                        );
                        continue;
                    }
                    let (path, is_fallback) = resolve_audio(&data_dir, &cfg, kind);
                    let vol = cfg.effective_volume(Some(kind));
                    let opts = PlayOptions {
                        force_host_audio: cfg.force_host_audio,
                        auto_unmute_min: cfg.auto_unmute_master.then_some(cfg.min_master_volume),
                    };
                    shared.logger.write(
                        cfg.offset_secs(),
                        "ADZAN-OTOMATIS",
                        &format!(
                            "Otomatis memutar adzan {} target {} nyata {} vol {}% file {}{}",
                            kind.label(),
                            target_hhmm,
                            now_local.format("%H:%M:%S"),
                            vol,
                            path.display(),
                            if is_fallback { " (bawaan)" } else { "" }
                        ),
                    );
                    if cfg.notify_adzan {
                        crate::send_notification(
                            "Waktu Adzan",
                            &format!("Telah masuk waktu {} ({})", kind.label(), target_hhmm),
                        );
                    }
                    let info = PlayingInfo {
                        label: kind.label().to_string(),
                        kind: Some(kind),
                        is_auto: true,
                    };
                    match player.play_with_info(&path, vol, cfg.offset_secs(), opts, info.clone()) {
                        Ok(()) => {
                            shared.clear_error(ErrKind::Audio);
                            if cfg.notify_on_error {
                                let warns = collect_silent_risk_warnings(&probe_audio_context(), vol);
                                if let Some(first) = warns.first() {
                                    crate::send_notification(
                                        "Peringatan Audio Miqat",
                                        &format!("Adzan {} berisiko tidak terdengar: {first}", kind.label()),
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            let bt = std::backtrace::Backtrace::force_capture();
                            if cfg.notify_on_error {
                                crate::send_notification("Error Audio Miqat", &e);
                            }
                            shared.logger.write(
                                cfg.offset_secs(),
                                "AUDIO",
                                &format!("gagal bunyi {}: {e}\nBacktrace:\n{bt}", kind.label()),
                            );
                            if !is_fallback {
                                // Coba sekali file bawaan.
                                let def = default_audio_path(&data_dir);
                                shared.logger.write(
                                    cfg.offset_secs(),
                                    "AUDIO",
                                    &format!(
                                        "coba file bawaan {} untuk {}",
                                        def.display(),
                                        kind.label()
                                    ),
                                );
                                match player.play_with_info(&def, vol, cfg.offset_secs(), opts, info) {
                                    Ok(()) => shared.clear_error(ErrKind::Audio),
                                    Err(e2) => shared.report(
                                        ErrKind::Audio,
                                        Some(&format!(
                                            "Adzan {} gagal bunyi — file pilihan dan default sama-sama gagal",
                                            kind.label()
                                        )),
                                        format!(
                                            "bunyi {} gagal: pilihan: {e}; bawaan: {e2}",
                                            kind.label()
                                        ),
                                    ),
                                }
                            } else {
                                shared.report(
                                    ErrKind::Audio,
                                    Some(&format!("Adzan {} gagal bunyi", kind.label())),
                                    format!("bunyi {} gagal: {e}", kind.label()),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn day(date: &str, subuh: &str) -> DaySchedule {
        DaySchedule {
            date: date.into(),
            subuh: subuh.into(),
            dzuhur: "11:28".into(),
            ashar: "14:53".into(),
            maghrib: "17:44".into(),
            isya: "19:00".into(),
            ..Default::default()
        }
    }

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn batas_jendela_120_detik() {
        let today = day("2026-12-09", "03:44");
        let fired = HashSet::new();
        let skipped = HashSet::new();

        // tepat 0 dtk -> Fire Subuh
        let a = due_actions(at("2026-12-09 03:44:00"), &today, &fired, &skipped);
        assert!(a.contains(&(PrayerKind::Subuh, Due::Fire)), "{a:?}");

        // +119 dtk -> Fire
        let a = due_actions(at("2026-12-09 03:45:59"), &today, &fired, &skipped);
        assert!(a.contains(&(PrayerKind::Subuh, Due::Fire)), "{a:?}");

        // +120 dtk -> Fire
        let a = due_actions(at("2026-12-09 03:46:00"), &today, &fired, &skipped);
        assert!(a.contains(&(PrayerKind::Subuh, Due::Fire)), "{a:?}");

        // +121 dtk -> SkipPast saja untuk Subuh
        let a = due_actions(at("2026-12-09 03:46:01"), &today, &fired, &skipped);
        assert!(a.contains(&(PrayerKind::Subuh, Due::SkipPast)), "{a:?}");
        assert!(!a.contains(&(PrayerKind::Subuh, Due::Fire)), "{a:?}");

        // sudah fired -> tidak double-fire
        let mut fired2 = HashSet::new();
        fired2.insert("2026-12-09:subuh".to_string());
        let a = due_actions(at("2026-12-09 03:44:30"), &today, &fired2, &skipped);
        assert!(!a.iter().any(|(k, _)| *k == PrayerKind::Subuh), "{a:?}");

        // ganti tanggal -> Fire lagi
        let tomorrow = day("2026-12-10", "03:44");
        let a = due_actions(at("2026-12-10 03:44:00"), &tomorrow, &fired2, &skipped);
        assert!(a.contains(&(PrayerKind::Subuh, Due::Fire)), "{a:?}");
    }
}
