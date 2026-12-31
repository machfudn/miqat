use crate::audio::{default_audio_path, resolve_audio, PlayingInfo};
use crate::config::{Config, PrayerKind, ZONES};
use crate::schedule::{City, FetchCmd};
use crate::{ErrKind, Shared, ViewState};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use tray_icon::TrayIcon;

pub fn apply_brutalist_theme(ctx: &egui::Context, dark_mode: bool) {
    let theme = if dark_mode {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let mut style = (*ctx.style_of(theme)).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(12);

    let (bg, card_bg, ink, accent) = if dark_mode {
        (
            egui::Color32::from_rgb(18, 18, 18),
            egui::Color32::from_rgb(28, 28, 31),
            egui::Color32::from_rgb(244, 243, 238),
            egui::Color32::from_rgb(255, 230, 0),
        )
    } else {
        (
            egui::Color32::from_rgb(244, 243, 238),
            egui::Color32::WHITE,
            egui::Color32::from_rgb(17, 17, 17),
            egui::Color32::from_rgb(255, 230, 0),
        )
    };

    let mut v = if dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = bg;
    v.window_fill = bg;
    v.faint_bg_color = card_bg;
    v.extreme_bg_color = if dark_mode {
        egui::Color32::from_rgb(14, 14, 16)
    } else {
        egui::Color32::WHITE
    };
    v.override_text_color = Some(ink);
    v.weak_text_color = Some(if dark_mode {
        egui::Color32::from_rgb(184, 184, 194)
    } else {
        egui::Color32::from_rgb(74, 74, 82)
    });
    v.selection.bg_fill = if dark_mode {
        egui::Color32::from_rgb(56, 56, 66)
    } else {
        accent
    };
    v.selection.stroke = egui::Stroke::new(2.0, if dark_mode { accent } else { ink });
    v.window_corner_radius = egui::CornerRadius::ZERO;
    v.window_stroke = egui::Stroke::new(2.0, ink);

    let border = egui::Stroke::new(2.0, ink);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::ZERO;
        w.bg_stroke = border;
        w.fg_stroke = egui::Stroke::new(1.5, ink);
    }
    v.widgets.noninteractive.bg_fill = card_bg;
    v.widgets.inactive.bg_fill = card_bg;
    v.widgets.open.bg_fill = card_bg;
    v.widgets.open.fg_stroke = egui::Stroke::new(1.5, ink);
    if dark_mode {
        let hover_bg = egui::Color32::from_rgb(46, 46, 54);
        let active_bg = egui::Color32::from_rgb(58, 58, 68);
        v.widgets.hovered.bg_fill = hover_bg;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(2.0, accent);
        v.widgets.hovered.fg_stroke = egui::Stroke::new(2.0, ink);
        v.widgets.active.bg_fill = active_bg;
        v.widgets.active.bg_stroke = egui::Stroke::new(2.0, accent);
        v.widgets.active.fg_stroke = egui::Stroke::new(2.0, ink);
    } else {
        v.widgets.hovered.bg_fill = accent;
        v.widgets.hovered.fg_stroke = egui::Stroke::new(2.0, ink);
        v.widgets.active.bg_fill = accent;
        v.widgets.active.fg_stroke = egui::Stroke::new(2.0, ink);
    }

    style.visuals = v.clone();
    ctx.set_style_of(theme, style);
    ctx.set_visuals(v);
}

pub fn brutalist_card(ui: &mut egui::Ui, dark_mode: bool, add_contents: impl FnOnce(&mut egui::Ui)) {
    let (card_bg, ink) = if dark_mode {
        (
            egui::Color32::from_rgb(28, 28, 31),
            egui::Color32::from_rgb(244, 243, 238),
        )
    } else {
        (egui::Color32::WHITE, egui::Color32::from_rgb(17, 17, 17))
    };
    egui::Frame::new()
        .fill(card_bg)
        .stroke(egui::Stroke::new(2.0, ink))
        .corner_radius(egui::CornerRadius::ZERO)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
    ui.add_space(8.0);
}

pub fn calendar_date_picker(ui: &mut egui::Ui, id: &str, date_opt: &mut Option<String>) {
    use chrono::Datelike;
    let today = chrono::Local::now().date_naive();
    let selected = date_opt
        .as_deref()
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let btn_text = selected
        .map(|d| d.format("%d-%m-%Y").to_string())
        .unwrap_or_else(|| "Pilih Tanggal".to_string());

    let state_id = ui.make_persistent_id(id);
    let mut view_ym: (i32, u32) = ui.ctx().data_mut(|d| {
        d.get_temp::<(i32, u32)>(state_id)
            .unwrap_or_else(|| {
                let base = selected.unwrap_or(today);
                (base.year(), base.month())
            })
    });

    ui.menu_button(btn_text, |ui| {
        let (y, m) = view_ym;
        let month_names = [
            "Januari", "Februari", "Maret", "April", "Mei", "Juni",
            "Juli", "Agustus", "September", "Oktober", "November", "Desember",
        ];
        let m_name = month_names.get((m.saturating_sub(1)) as usize).copied().unwrap_or("");
        ui.horizontal(|ui| {
            if ui.button("<").clicked() {
                view_ym = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
            }
            ui.label(egui::RichText::new(format!("{m_name} {y}")).strong());
            if ui.button(">").clicked() {
                view_ym = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
            }
        });
        ui.separator();

        let first_day = chrono::NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(today);
        let start_wd = first_day.weekday().num_days_from_monday() as usize;
        let next_m = if m == 12 {
            chrono::NaiveDate::from_ymd_opt(y + 1, 1, 1)
        } else {
            chrono::NaiveDate::from_ymd_opt(y, m + 1, 1)
        };
        let days_in_month = next_m
            .map(|nm| nm.signed_duration_since(first_day).num_days() as u32)
            .unwrap_or(30);

        egui::Grid::new(format!("{id}_grid")).spacing([4.0, 4.0]).show(ui, |ui| {
            for h in ["Sn", "Sl", "Rb", "Km", "Jm", "Sb", "Mg"] {
                ui.label(egui::RichText::new(h).strong());
            }
            ui.end_row();
            for _ in 0..start_wd {
                ui.label("");
            }
            let mut col = start_wd;
            for day in 1..=days_in_month {
                if let Some(d) = chrono::NaiveDate::from_ymd_opt(y, m, day) {
                    let is_sel = selected == Some(d);
                    if ui.add(egui::Button::selectable(is_sel, format!("{day:02}"))).clicked() {
                        *date_opt = Some(d.format("%Y-%m-%d").to_string());
                        ui.close();
                    }
                }
                col += 1;
                if col == 7 {
                    ui.end_row();
                    col = 0;
                }
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Hari Ini").clicked() {
                *date_opt = Some(today.format("%Y-%m-%d").to_string());
                view_ym = (today.year(), today.month());
                ui.close();
            }
            if ui.button("Kosongkan").clicked() {
                *date_opt = None;
                ui.close();
            }
        });
    });

    ui.ctx().data_mut(|d| d.insert_temp(state_id, view_ym));
}

pub fn display_error(view: &ViewState) -> Option<(ErrKind, String)> {
    if !view.err_system.is_empty() {
        Some((ErrKind::System, view.err_system.clone()))
    } else if !view.err_audio.is_empty() {
        Some((ErrKind::Audio, view.err_audio.clone()))
    } else if !view.err_fetch.is_empty() {
        Some((ErrKind::Fetch, view.err_fetch.clone()))
    } else {
        None
    }
}

fn potong(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect()
    }
}

const WEEKDAY_LABELS: [&str; 7] = ["Sen", "Sel", "Rab", "Kam", "Jum", "Sab", "Min"];

fn fmt_short_date(s: &str) -> Option<String> {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().map(|nd| nd.format("%d-%m").to_string())
}

fn weekday_summary(weekdays: &[u8]) -> String {
    let mut sorted: Vec<u8> = weekdays.iter().copied().filter(|w| *w < 7).collect();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.is_empty() || sorted.len() == 7 {
        return "Setiap hari".to_string();
    }
    let shown: Vec<&str> = sorted.iter().take(3).map(|w| WEEKDAY_LABELS[*w as usize]).collect();
    if sorted.len() > 3 {
        format!("{}, …+{}", shown.join(", "), sorted.len() - 3)
    } else {
        shown.join(", ")
    }
}

fn date_range_summary(start: &Option<String>, end: &Option<String>) -> String {
    match (start.as_deref(), end.as_deref()) {
        (Some(s), Some(e)) => match (fmt_short_date(s), fmt_short_date(e)) {
            (Some(a), Some(b)) => format!("{a} s/d {b}"),
            _ => "Semua".to_string(),
        },
        (Some(s), None) => fmt_short_date(s).map(|a| format!("dari {a}")).unwrap_or_else(|| "Semua".to_string()),
        (None, Some(e)) => fmt_short_date(e).map(|b| format!("sampai {b}")).unwrap_or_else(|| "Semua".to_string()),
        (None, None) => "Semua".to_string(),
    }
}

pub fn validate_audio_pick(path: &Path) -> Result<String, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if ext != "mp3" && ext != "wav" {
        return Err(format!("Berkas harus MP3 atau WAV (diterima: .{ext})"));
    }
    match std::fs::metadata(path) {
        Ok(m) => {
            if m.len() > 20 * 1024 * 1024 {
                return Err("Berkas lebih dari 20 MB".to_string());
            }
            Ok(ext)
        }
        Err(e) => Err(format!("Tidak bisa membaca berkas: {e}")),
    }
}

fn provider_label(id: &str) -> &'static str {
    match id {
        "myquran" => "MyQuran v2 (Gratis, Tanpa Token)",
        "sihat" => "SIHAT Kemenag (Perlu Token)",
        "equran" => "EQuran.id (Gratis, Tanpa Token)",
        "zakiego" => "ZAKIEGO (Gratis, Tanpa Token)",
        "aladhan" => "Aladhan (Gratis, Tanpa Token)",
        _ => "MyQuran v2 (Gratis, Tanpa Token)",
    }
}

fn provider_short_name(id: &str) -> &'static str {
    match id {
        "myquran" => "MyQuran v2",
        "sihat" => "SIHAT Kemenag",
        "equran" => "EQuran.id",
        "zakiego" => "ZAKIEGO",
        "aladhan" => "Aladhan",
        _ => "MyQuran v2",
    }
}

fn tz_short_label(tz: &str) -> &'static str {
    match tz {
        "Asia/Makassar" => "WITA",
        "Asia/Jayapura" => "WIT",
        _ => "WIB",
    }
}

fn format_location_title(cfg: &Config) -> String {
    let kota = cfg.kota_nama.trim();
    let kel = cfg.kelurahan.trim();
    let kec = cfg.kecamatan.trim();
    let area = if !kel.is_empty() { kel } else { kec };

    if !area.is_empty() {
        // Jika area sudah mengandung nama kota (mis. fallback input "Utan Kayu, Jakarta Timur"),
        // tampilkan langsung tanpa menduplikasi kota.
        if kota.is_empty()
            || area.eq_ignore_ascii_case(kota)
            || area.to_ascii_lowercase().contains(&kota.to_ascii_lowercase())
        {
            area.to_string()
        } else {
            format!("{area}, {kota}")
        }
    } else if !kota.is_empty() {
        kota.to_string()
    } else {
        "Jadwal Sholat — Lokasi belum dipilih".to_string()
    }
}

fn format_location_subtitle(cfg: &Config) -> String {
    let prov = cfg.provinsi.trim();
    let title = format_location_title(cfg);
    let kota = cfg.kota_nama.trim();
    if prov.is_empty()
        || prov.eq_ignore_ascii_case(kota)
        || prov.eq_ignore_ascii_case(&title)
        || title.to_ascii_lowercase().contains(&prov.to_ascii_lowercase())
    {
        String::new()
    } else {
        prov.to_string()
    }
}

fn format_indo_date(date: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    let hari = match date.weekday() {
        chrono::Weekday::Mon => "Senin",
        chrono::Weekday::Tue => "Selasa",
        chrono::Weekday::Wed => "Rabu",
        chrono::Weekday::Thu => "Kamis",
        chrono::Weekday::Fri => "Jumat",
        chrono::Weekday::Sat => "Sabtu",
        chrono::Weekday::Sun => "Minggu",
    };
    let bulan = match date.month() {
        1 => "Januari",
        2 => "Februari",
        3 => "Maret",
        4 => "April",
        5 => "Mei",
        6 => "Juni",
        7 => "Juli",
        8 => "Agustus",
        9 => "September",
        10 => "Oktober",
        11 => "November",
        12 => "Desember",
        _ => "",
    };
    format!("{hari}, {} {bulan} {}", date.day(), date.year())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowStatus {
    Next,
    Upcoming,
    Done,
    Disabled,
    Unavailable,
}

fn compute_row_status(
    jam: &str,
    pk: PrayerKind,
    next_kind: Option<PrayerKind>,
    now_time: chrono::NaiveTime,
    cfg: &Config,
) -> RowStatus {
    let is_past = chrono::NaiveTime::parse_from_str(jam.trim(), "%H:%M")
        .map(|t| t <= now_time)
        .unwrap_or(false);
    if !cfg.is_prayer_enabled(pk) {
        RowStatus::Disabled
    } else if Some(pk) == next_kind {
        RowStatus::Next
    } else if is_past {
        RowStatus::Done
    } else {
        RowStatus::Upcoming
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuSection {
    JadwalSholat,
    JadwalKhusus,
    SumberData,
    AudioPengingat,
    Sistem,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchKind {
    Cities,
    EquranCities,
    SihatProvinces,
    SihatKabupaten,
}

pub struct MiqatApp {
    shared: std::sync::Arc<Shared>,
    fetch_tx: Sender<FetchCmd>,
    exe_path: PathBuf,
    cfg: Config,
    picked: Option<City>,
    search_gen: u64,
    last_rendered_gen: u64,
    search_kind: SearchKind,
    search_q: String,
    eq_prov: String,
    sihat_prov: String,
    sihat_provinces: Vec<City>,
    exit: bool,
    hidden: bool,
    autostart_on: bool,
    tray: Option<TrayIcon>,
    tray_autostart: Option<tray_icon::menu::CheckMenuItem>,
    last_tooltip: String,
    browse_status: String,
    active_menu: MenuSection,
    geo_q: String,
    geo_results: Vec<City>,
    geo_status: String,
    diag_status: String,
    update_url: String,
    custom_expanded: Option<usize>,
    custom_delete_confirm: Option<usize>,
    seek_preview: Option<f32>,
    health_ctx: Option<crate::audio::AudioContext>,
    health_sleep_secs: Option<u32>,
    health_last_poll: Option<std::time::Instant>,
}

impl MiqatApp {
    pub fn new(
        shared: std::sync::Arc<Shared>,
        fetch_tx: Sender<FetchCmd>,
        tray: Option<TrayIcon>,
        tray_autostart: Option<tray_icon::menu::CheckMenuItem>,
        exe_path: PathBuf,
        start_hidden: bool,
    ) -> Self {
        let (cfg, autostart_on, eq_prov, sihat_prov) = {
            let g = shared.lock();
            (
                g.config.clone(),
                g.autostart.unwrap_or(false),
                g.config.provinsi.clone(),
                g.config.provinsi.clone(),
            )
        };
        Self {
            shared,
            fetch_tx,
            exe_path,
            cfg,
            picked: None,
            search_gen: 0,
            last_rendered_gen: 0,
            search_kind: SearchKind::Cities,
            search_q: String::new(),
            eq_prov,
            sihat_prov,
            sihat_provinces: Vec::new(),
            exit: false,
            hidden: start_hidden,
            autostart_on,
            tray,
            tray_autostart,
            last_tooltip: String::new(),
            browse_status: String::new(),
            active_menu: MenuSection::JadwalSholat,
            geo_q: String::new(),
            geo_results: Vec::new(),
            geo_status: String::new(),
            diag_status: String::new(),
            update_url: String::new(),
            custom_expanded: None,
            custom_delete_confirm: None,
            seek_preview: None,
            health_ctx: None,
            health_sleep_secs: None,
            health_last_poll: None,
        }
    }

    fn now_local(&self, tz: &str) -> chrono::DateTime<chrono::FixedOffset> {
        chrono::Utc::now().with_timezone(&crate::config::fixed_offset(tz))
    }

    fn next_prayer(
        &self,
        today: &crate::schedule::DaySchedule,
        tz: &str,
    ) -> Option<(PrayerKind, String, String)> {
        let now = self.now_local(tz);
        let date = now.date_naive();
        if today.date != date.format("%Y-%m-%d").to_string() {
            return None;
        }
        for k in PrayerKind::ALL {
            let jam = today.time(k);
            if jam.is_empty() {
                continue;
            }
            let Some(t) = chrono::NaiveTime::parse_from_str(jam, "%H:%M").ok() else {
                continue;
            };
            let target = date.and_time(t);
            let now_n = now.naive_local();
            if target >= now_n {
                let diff = target - now_n;
                let secs = diff.num_seconds().max(0);
                let cd = format!(
                    "{:02}:{:02}:{:02}",
                    secs / 3600,
                    (secs % 3600) / 60,
                    secs % 60
                );
                return Some((k, jam.to_string(), cd));
            }
        }
        None
    }

    fn do_test(&mut self, kind: PrayerKind) {
        if self.shared.player.is_playing()
            && self
                .shared
                .player
                .playing_info()
                .map(|i| i.is_auto)
                .unwrap_or(false)
        {
            self.browse_status = "Sedang memutar adzan otomatis; hentikan dulu jika ingin memutar manual.".to_string();
            return;
        }
        let (data_dir, cfg) = {
            let g = self.shared.lock();
            (g.exe_dir.join("data"), g.config.clone())
        };
        let (path, _fb) = resolve_audio(&data_dir, &cfg, kind);
        let off = cfg.offset_secs();
        self.shared.logger.write(
            off,
            "ADZAN-MANUAL",
            &format!("Manual memutar adzan {} file {}", kind.label(), path.display()),
        );
        let info = PlayingInfo {
            label: kind.label().to_string(),
            kind: Some(kind),
            is_auto: false,
        };
        let opts = crate::audio::PlayOptions {
            force_host_audio: cfg.force_host_audio,
            auto_unmute_min: cfg.auto_unmute_master.then_some(cfg.min_master_volume),
        };
        let vol = cfg.effective_volume(Some(kind));
        match self.shared.player.play_with_info(&path, vol, off, opts, info) {
            Ok(()) => {
                self.shared.clear_error(ErrKind::Audio);
                self.browse_status = format!("Tes bunyi {} berhasil", kind.label());
            }
            Err(e) => {
                let label = kind.label();
                self.shared.report(
                    ErrKind::Audio,
                    Some(&format!("Tes bunyi {label} gagal")),
                    format!("manual adzan {label} gagal: {e}"),
                );
                self.browse_status = format!("Tes bunyi {label} gagal: {e}");
            }
        }
    }

    fn do_browse(&mut self, kind: PrayerKind) {
        let picked = rfd::FileDialog::new()
            .add_filter("Berkas MP3/WAV", &["mp3", "wav"])
            .pick_file();
        let Some(src) = picked else { return };
        match validate_audio_pick(&src) {
            Err(e) => {
                self.browse_status = e.clone();
                let off = self.shared.lock().config.offset_secs();
                self.shared.logger.write(off, "AUDIO", &e);
            }
            Ok(ext) => {
                let data_dir = self.shared.lock().exe_dir.join("data");
                let audio_dir = data_dir.join("audio");
                let _ = std::fs::create_dir_all(&audio_dir);
                let dest = audio_dir.join(format!("{}.{}", kind.key(), ext));
                let other_ext = if ext == "mp3" { "wav" } else { "mp3" };
                let other = audio_dir.join(format!("{}.{}", kind.key(), other_ext));
                let file_name = src
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let do_work = |shared: &std::sync::Arc<Shared>, dest: &Path| -> Result<(), String> {
                    std::fs::copy(&src, dest)
                        .map_err(|e| format!("Tidak bisa menyalin berkas: {e}"))?;
                    let _ = std::fs::remove_file(&other);
                    let mut g = shared.lock();
                    g.config.audio.insert(kind.key().to_string(), dest.to_path_buf().to_string_lossy().to_string());
                    g.config
                        .save(&data_dir.join("config.json"))
                        .map_err(|e| format!("Tidak bisa menyimpan pengaturan: {e}"))?;
                    Ok(())
                };
                match do_work(&self.shared, &dest) {
                    Ok(()) => {
                        let off = self.shared.lock().config.offset_secs();
                        self.shared.logger.write(
                            off,
                            "INFO",
                            &format!(
                                "pilih berkas {}: {} -> data/audio/{}.{}",
                                kind.label(),
                                src.display(),
                                kind.key(),
                                ext
                            ),
                        );
                        self.cfg.audio.insert(
                            kind.key().to_string(),
                            dest.to_string_lossy().to_string(),
                        );
                        self.browse_status =
                            format!("MP3 {} diganti: {}", kind.label(), file_name);
                    }
                    Err(e) => {
                        let label = kind.label();
                        self.shared.report(
                            ErrKind::System,
                            Some(&format!("Gagal menyimpan MP3 {label}")),
                            e.clone(),
                        );
                        self.browse_status = format!("Gagal menyimpan MP3 {label}: {e}");
                    }
                }
            }
        }
    }

    fn apply_city(&mut self, city: &City) {
        self.cfg.kota_id = city.id.clone();
        self.cfg.kota_nama = city.name.clone();
        if !city.province.is_empty() {
            self.cfg.provinsi = city.province.clone();
        }
        // Mode kota: bersihkan area presisi agar kembali ke tampilan kota.
        self.cfg.kecamatan.clear();
        self.cfg.kelurahan.clear();
        self.cfg.slug = city.slug.clone();
        if city.lat != 0.0 {
            self.cfg.lat = city.lat;
        }
        if city.lng != 0.0 {
            self.cfg.lng = city.lng;
        }
        if ZONES.contains(&city.timezone.as_str()) {
            self.cfg.timezone = city.timezone.clone();
        }
        self.picked = Some(city.clone());
    }

    fn cmd_for_year_month(&self, cfg: &Config, force: bool) -> (i32, u32) {
        let now = self.now_local(&cfg.timezone);
        use chrono::Datelike;
        let (y, m) = (now.year(), now.month());
        let _ = self.fetch_tx.send(FetchCmd::EnsureMonth {
            cfg: cfg.clone(),
            y,
            m,
            force,
        });
        (y, m)
    }

    fn send_ensure(&self, cfg: &Config, force: bool) {
        let (y, m) = self.cmd_for_year_month(cfg, force);
        let (ny, nm) = crate::schedule::next_month(y, m);
        let _ = self.fetch_tx.send(FetchCmd::EnsureMonth {
            cfg: cfg.clone(),
            y: ny,
            m: nm,
            force,
        });
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        self.hidden = false;
        let off = self.shared.lock().config.offset_secs();
        self.shared
            .logger
            .write(off, "TRAY", "jendela ditampilkan dari tray");
    }
}

impl eframe::App for MiqatApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Event tray.
        while let Ok(ev) = tray_icon::TrayIconEvent::receiver().try_recv() {
            if matches!(ev, tray_icon::TrayIconEvent::DoubleClick { .. }) {
                self.show_window(ctx);
            }
        }
        while let Ok(ev) = tray_icon::menu::MenuEvent::receiver().try_recv() {
            let id = ev.id.as_ref();
            match id {
                "show" => self.show_window(ctx),
                "tray_pause" => {
                    let off = self.shared.lock().config.offset_secs();
                    if self.shared.player.is_playing() {
                        if self.shared.player.is_paused() {
                            self.shared.player.resume(off);
                        } else {
                            self.shared.player.pause(off);
                        }
                    }
                }
                "tray_stop" => {
                    let off = self.shared.lock().config.offset_secs();
                    self.shared.player.stop(off);
                }
                "menu_jadwal" => {
                    self.active_menu = MenuSection::JadwalSholat;
                    self.show_window(ctx);
                }
                "menu_khusus" => {
                    self.active_menu = MenuSection::JadwalKhusus;
                    self.show_window(ctx);
                }
                "menu_sumber" => {
                    self.active_menu = MenuSection::SumberData;
                    self.show_window(ctx);
                }
                "menu_audio" => {
                    self.active_menu = MenuSection::AudioPengingat;
                    self.show_window(ctx);
                }
                "menu_sistem" => {
                    self.active_menu = MenuSection::Sistem;
                    self.show_window(ctx);
                }
                "autostart" => {
                    let next = !self.autostart_on;
                    if crate::set_autostart_task(&self.exe_path, next).is_ok() {
                        self.autostart_on = next;
                        self.shared.lock().autostart = Some(next);
                        if let Some(item) = &self.tray_autostart {
                            item.set_checked(next);
                        }
                    }
                }
                "restart" => {
                    let _ = std::process::Command::new(&self.exe_path).spawn();
                    self.exit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                "quit" => {
                    self.exit = true;
                    let off = self.shared.lock().config.offset_secs();
                    self.shared.logger.write(off, "TRAY", "keluar via menu tray");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }

        let (attention, view, tz) = {
            let g = self.shared.lock();
            (g.view.attention, g.view.clone(), g.config.timezone.clone())
        };
        if attention {
            self.shared.lock().view.attention = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Critical,
            ));
        }

        // Tooltip tray hanya bila berubah.
        let desired = if let Some((_, msg)) = display_error(&view) {
            format!("Miqat Adzan - Ada masalah: {}", potong(&msg, 120))
        } else if let Some(today) = &view.today {
            if let Some((k, jam, _)) = self.next_prayer(today, &tz) {
                format!("Miqat Adzan - berikutnya {} {}", k.label(), jam)
            } else {
                "Miqat Adzan".to_string()
            }
        } else {
            "Miqat Adzan".to_string()
        };
        if desired != self.last_tooltip {
            let was_problem =
                self.last_tooltip.starts_with("Miqat Adzan - Ada masalah:");
            let is_problem = desired.starts_with("Miqat Adzan - Ada masalah:");
            if self.tray.is_some() {
                if let Some(t) = &self.tray {
                    let _ = t.set_tooltip(Some(desired.clone()));
                }
                let off = self.shared.lock().config.offset_secs();
                if is_problem && !was_problem {
                    self.shared
                        .logger
                        .write(off, "TRAY", "tooltip berisi masalah");
                } else if !is_problem && was_problem {
                    self.shared
                        .logger
                        .write(off, "TRAY", "tooltip kembali normal");
                }
            }
            self.last_tooltip = desired;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Tutup jendela -> sembunyi ke tray (bila tray ada).
        if ctx.input(|i| i.viewport().close_requested()) && !self.exit && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden = true;
            let off = self.shared.lock().config.offset_secs();
            self.shared.logger.write(off, "TRAY", "sembunyi ke tray");
        }

        // Snapshot bersama.
        let (view, shared_cfg, autostart_state, exe_dir, search_state) = {
            let g = self.shared.lock();
            (
                g.view.clone(),
                g.config.clone(),
                g.autostart,
                g.exe_dir.clone(),
                g.search.clone(),
            )
        };

        // Sinkron hasil pencarian provinsi SIHAT.
        if search_state.gen != self.last_rendered_gen && search_state.gen != 0 {
            if search_state.provider == "sihat-provinsi" {
                self.sihat_provinces = search_state.results.clone();
            }
            self.last_rendered_gen = search_state.gen;
        }

        let data_dir = exe_dir.join("data");

        apply_brutalist_theme(&ctx, self.cfg.dark_mode);

        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(180.0)
            .size_range(150.0..=300.0)
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.heading("Miqat");
                ui.separator();
                ui.selectable_value(&mut self.active_menu, MenuSection::JadwalSholat, "Jadwal Sholat");
                ui.selectable_value(&mut self.active_menu, MenuSection::JadwalKhusus, "Jadwal Khusus");
                ui.selectable_value(&mut self.active_menu, MenuSection::SumberData, "Sumber Data & API");
                ui.selectable_value(&mut self.active_menu, MenuSection::AudioPengingat, "Audio & Pengingat");
                ui.selectable_value(&mut self.active_menu, MenuSection::Sistem, "Notifikasi & Log");
                ui.separator();
                if self.shared.player.is_playing() {
                    let off = self.shared.lock().config.offset_secs();
                    let label = self
                        .shared
                        .player
                        .playing_info()
                        .map(|i| format!("{} ({})", i.label, i.mode_str()))
                        .unwrap_or_else(|| "Audio".to_string());
                    ui.label(format!("Memutar: {label}"));

                    let dur_ms = self.shared.player.duration_ms();
                    let pos_ms = self.shared.player.position_ms().min(dur_ms);
                    let dur_sec = (dur_ms as f32 / 1000.0).max(1.0);
                    let mut slider_sec = self.seek_preview.unwrap_or(pos_ms as f32 / 1000.0);

                    let resp = ui.add(
                        egui::Slider::new(&mut slider_sec, 0.0..=dur_sec)
                            .show_value(false),
                    );
                    if resp.dragged() || resp.changed() {
                        self.seek_preview = Some(slider_sec);
                    }
                    if resp.drag_stopped() || (resp.clicked() && !resp.dragged()) {
                        self.shared.player.seek((slider_sec * 1000.0) as u64);
                        self.seek_preview = None;
                    } else if !resp.dragged() {
                        self.seek_preview = None;
                    }

                    let fmt_time = |secs: u64| -> String {
                        format!("{:02}:{:02}", secs / 60, secs % 60)
                    };
                    let cur_s = (slider_sec as u64).min(dur_ms / 1000);
                    let tot_s = dur_ms / 1000;
                    ui.label(
                        egui::RichText::new(format!("{} / {}", fmt_time(cur_s), fmt_time(tot_s)))
                            .small()
                            .monospace(),
                    );

                    ui.horizontal(|ui| {
                        if self.shared.player.is_paused() {
                            if ui.button("Lanjutkan").clicked() {
                                self.shared.player.resume(off);
                            }
                        } else if ui.button("Jeda").clicked() {
                            self.shared.player.pause(off);
                        }
                        if ui.button("Berhenti").clicked() {
                            self.shared.player.stop(off);
                        }
                    });
                } else {
                    self.seek_preview = None;
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(6.0);
                    let tema_lbl = if self.cfg.dark_mode { "Tema: Dark" } else { "Tema: Light" };
                    if ui.button(tema_lbl).clicked() {
                        self.cfg.dark_mode = !self.cfg.dark_mode;
                    }
                    let has_err = !view.err_system.is_empty()
                        || !view.err_audio.is_empty()
                        || !view.err_fetch.is_empty();
                    if !has_err {
                        ui.label(egui::RichText::new("● Status: Normal").size(13.5).strong().color(egui::Color32::from_rgb(80, 180, 100)));
                    } else if ui.link(egui::RichText::new("● Ada Error (Lihat Log)").size(13.5).strong().color(egui::Color32::from_rgb(230, 90, 90))).clicked() {
                        self.active_menu = MenuSection::Sistem;
                    }
                    ui.separator();
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if self.active_menu == MenuSection::JadwalSholat {
            // Header lokasi & waktu lokal yang kontekstual.
            let now_here = self.now_local(&shared_cfg.timezone);
            let tz_lbl = tz_short_label(&shared_cfg.timezone);
            let kota_judul = format_location_title(&shared_cfg);
            ui.heading(kota_judul);
            let subloc = format_location_subtitle(&shared_cfg);
            if !subloc.is_empty() {
                ui.label(egui::RichText::new(subloc).weak());
            }
            ui.label(format!(
                "{} · {} {tz_lbl}",
                format_indo_date(now_here.date_naive()),
                now_here.format("%H:%M:%S")
            ));

            let source_name = if shared_cfg.manual_mode {
                "Mode Manual (Offline)".to_string()
            } else if !view.source_label.is_empty() {
                view.source_label.clone()
            } else {
                provider_short_name(&shared_cfg.kota_provider).to_string()
            };
            let updated_part = view.cache_at.as_ref().map(|at| {
                let raw = at.strip_prefix("cache ").unwrap_or(at.as_str());
                if raw.len() >= 16 {
                    if let Ok(nd) = chrono::NaiveDate::parse_from_str(&raw[..10], "%Y-%m-%d") {
                        format!("{}{}", nd.format("%d-%m-%Y"), &raw[10..16])
                    } else {
                        raw.to_string()
                    }
                } else if raw.len() >= 10 {
                    if let Ok(nd) = chrono::NaiveDate::parse_from_str(&raw[..10], "%Y-%m-%d") {
                        format!("{}{}", nd.format("%d-%m-%Y"), &raw[10..])
                    } else {
                        raw.to_string()
                    }
                } else {
                    raw.to_string()
                }
            });
            match updated_part {
                Some(upd) => {
                    ui.label(egui::RichText::new(format!("Sumber: {source_name} · Diperbarui {upd}")).weak());
                }
                None => {
                    ui.label(egui::RichText::new(format!("Sumber: {source_name}")).weak());
                }
            }
            if !view.status.is_empty() {
                ui.label(&view.status);
            }

            if !shared_cfg.manual_mode && shared_cfg.kota_id.trim().is_empty() {
                ui.group(|ui| {
                    ui.label(
                        egui::RichText::new(
                            "Lokasi belum dipilih. Pilih kota di menu Sumber Data & API untuk memuat jadwal.",
                        )
                        .strong(),
                    );
                });
            }

            // Banner audio bawaan.
            if shared_cfg.audio.is_empty() {
                ui.group(|ui| {
                    ui.label(egui::RichText::new(
                        "Audio masih memakai nada bawaan. Pilih berkas MP3/WAV adzan di bagian Audio per waktu atau menu Audio & Pengingat.",
                    ));
                });
            }

            // Banner error.
            if let Some((kind, msg)) = display_error(&view) {
                ui.group(|ui| {
                    ui.label(format!(
                        "Terakhir ada masalah: {msg} — detail di data\\app.log"
                    ));
                    if ui.button("Tutup").clicked() {
                        self.shared.clear_error(kind);
                    }
                });
            }

            // Berikutnya + countdown (Hero Card).
            if let Some(today) = &view.today {
                brutalist_card(ui, self.cfg.dark_mode, |ui| {
                    if let Some((k, jam, cd)) = self.next_prayer(today, &shared_cfg.timezone) {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("Waktu Sholat Berikutnya").weak());
                                ui.heading(format!("{} — {jam} {tz_lbl}", k.label()));
                                let mut notes = Vec::new();
                                let off = shared_cfg.offsets.get(k.key()).copied().unwrap_or(0);
                                if off != 0 {
                                    notes.push(format!("Koreksi jadwal {off:+} menit"));
                                }
                                if shared_cfg.pre_adzan_minutes > 0 {
                                    notes.push(format!("Pengingat aktif {} menit sebelumnya", shared_cfg.pre_adzan_minutes));
                                }
                                if !shared_cfg.is_prayer_enabled(k) {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(235, 165, 50),
                                        "Adzan dinonaktifkan untuk waktu ini",
                                    );
                                }
                                if !notes.is_empty() {
                                    ui.label(egui::RichText::new(notes.join(" · ")).weak());
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(egui::RichText::new("tersisa").weak());
                                ui.heading(egui::RichText::new(cd).strong());
                            });
                        });
                    } else {
                        ui.label("Seluruh waktu sholat hari ini telah selesai atau jadwal belum tersedia.");
                    }
                });
            }

            ui.separator();

            // Tabel hari ini.
            ui.label(egui::RichText::new("Jadwal hari ini").strong());
            let now_time = now_here.time();
            let rows: Vec<(String, String, PrayerKind, RowStatus)> = if let Some(today) = &view.today {
                let nxt = self.next_prayer(today, &shared_cfg.timezone).map(|(k, _, _)| k);
                today
                    .rows()
                    .into_iter()
                    .map(|(label, jam, pk)| {
                        let st = compute_row_status(jam, pk, nxt, now_time, &shared_cfg);
                        let jam2 = if jam.is_empty() { "—".to_string() } else { jam.to_string() };
                        (label.to_string(), jam2, pk, st)
                    })
                    .collect()
            } else {
                crate::schedule::DaySchedule::default()
                    .rows()
                    .into_iter()
                    .map(|(l, _, pk)| (l.to_string(), "—".to_string(), pk, RowStatus::Unavailable))
                    .collect()
            };
            let mut test_click: Option<PrayerKind> = None;
            egui::Grid::new("hari_ini")
                .striped(true)
                .min_col_width(92.0)
                .show(ui, |ui| {
                    for h in ["Waktu", "Jam", "Aksi"] {
                        ui.label(egui::RichText::new(h).strong().weak());
                    }
                    ui.end_row();
                    for (label, jam, pk, status) in &rows {
                        let is_muted = *status == RowStatus::Done;
                        let is_next = *status == RowStatus::Next;
                        let lbl_txt = if is_next {
                            egui::RichText::new(label).strong()
                        } else if is_muted {
                            egui::RichText::new(label).weak()
                        } else {
                            egui::RichText::new(label)
                        };
                        ui.label(lbl_txt);

                        let off = shared_cfg.offsets.get(pk.key()).copied().unwrap_or(0);
                        let jam_display = if off != 0 {
                            format!("{jam} ({off:+} mnt)")
                        } else {
                            jam.clone()
                        };
                        let jam_txt = if is_next {
                            egui::RichText::new(jam_display).strong()
                        } else if is_muted {
                            egui::RichText::new(jam_display).weak()
                        } else {
                            egui::RichText::new(jam_display)
                        };
                        ui.label(jam_txt);

                        let k = *pk;
                        let is_this_playing = self.shared.player.is_playing()
                            && self
                                .shared
                                .player
                                .playing_info()
                                .and_then(|i| i.kind)
                                == Some(k);
                        let is_auto_playing = self.shared.player.is_playing()
                            && self
                                .shared
                                .player
                                .playing_info()
                                .map(|i| i.is_auto)
                                .unwrap_or(false);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!is_auto_playing, egui::Button::new("Mainkan"))
                                .clicked()
                            {
                                test_click = Some(k);
                            }
                            if is_this_playing {
                                let off = self.shared.lock().config.offset_secs();
                                if self.shared.player.is_paused() {
                                    if ui.button("Lanjutkan").clicked() {
                                        self.shared.player.resume(off);
                                    }
                                } else if ui.button("Jeda").clicked() {
                                    self.shared.player.pause(off);
                                }
                                if ui.button("Berhenti").clicked() {
                                    self.shared.player.stop(off);
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
            if let Some(k) = test_click {
                self.do_test(k);
            }

            ui.separator();

            // Audio per waktu.
            ui.label(egui::RichText::new("Audio per waktu").strong());
            ui.label(egui::RichText::new("Berkas audio yang dipakai saat adzan otomatis.").weak());
            let mut browse_click: Option<PrayerKind> = None;
            let mut test_click2: Option<PrayerKind> = None;
            for k in PrayerKind::ALL {
                let aktif = resolve_audio(&data_dir, &shared_cfg, k);
                let nama = aktif
                    .0
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "default.mp3 (bawaan)".to_string());
                let mut meta = Vec::new();
                if aktif.1 {
                    meta.push("bawaan".to_string());
                }
                if !shared_cfg.is_prayer_enabled(k) {
                    meta.push("adzan nonaktif".to_string());
                }
                if let Some(v) = shared_cfg.prayer_volumes.get(k.key()) {
                    meta.push(format!("vol {v}%"));
                }
                let nama_disp = if meta.is_empty() {
                    nama
                } else {
                    format!("{nama} ({})", meta.join(", "))
                };
                ui.horizontal(|ui| {
                    ui.add_sized([68.0, 18.0], egui::Label::new(format!("{}:", k.label())));
                    ui.label(&nama_disp);
                    if ui.button("Pilih Berkas…").clicked() {
                        browse_click = Some(k);
                    }
                    let is_auto_playing = self.shared.player.is_playing()
                        && self
                            .shared
                            .player
                            .playing_info()
                            .map(|i| i.is_auto)
                            .unwrap_or(false);
                    if ui
                        .add_enabled(!is_auto_playing, egui::Button::new("Mainkan"))
                        .clicked()
                    {
                        test_click2 = Some(k);
                    }
                    let is_this_playing = self.shared.player.is_playing()
                        && self
                            .shared
                            .player
                            .playing_info()
                            .and_then(|i| i.kind)
                            == Some(k);
                    if is_this_playing {
                        let off = self.shared.lock().config.offset_secs();
                        if self.shared.player.is_paused() {
                            if ui.button("Lanjutkan").clicked() {
                                self.shared.player.resume(off);
                            }
                        } else if ui.button("Jeda").clicked() {
                            self.shared.player.pause(off);
                        }
                        if ui.button("Berhenti").clicked() {
                            self.shared.player.stop(off);
                        }
                    }
                });
            }
            if let Some(k) = browse_click {
                self.do_browse(k);
            }
            if let Some(k) = test_click2 {
                self.do_test(k);
            }
            if !self.browse_status.is_empty() {
                ui.label(&self.browse_status);
            }

            ui.separator();

            }

            // Pengaturan per menu sidebar.
            if self.active_menu != MenuSection::JadwalSholat {
                    if self.active_menu == MenuSection::SumberData {
                    ui.heading("Sumber Data & API");
                    ui.separator();
                    ui.checkbox(&mut self.cfg.auto_fetch, "Auto-Fetch Jadwal dari API (Otomatis)");
                    // Provider.
                    let mut providers: Vec<(String, String)> = vec![
                        ("myquran".into(), "MyQuran v2 (Gratis, Tanpa Token)".into()),
                        ("equran".into(), "EQuran.id (Gratis, Tanpa Token)".into()),
                        ("zakiego".into(), "ZAKIEGO (Gratis, Tanpa Token)".into()),
                        ("aladhan".into(), "Aladhan (Gratis, Tanpa Token)".into()),
                        ("sihat".into(), "SIHAT Kemenag (Perlu Token)".into()),
                    ];
                    let _ = &mut providers;
                    egui::ComboBox::from_label("Provider")
                        .selected_text(provider_label(&self.cfg.kota_provider))
                        .show_ui(ui, |ui| {
                            for (id, label) in &providers {
                                ui.selectable_value(
                                    &mut self.cfg.kota_provider,
                                    id.clone(),
                                    label.clone(),
                                );
                            }
                        });

                    if self.cfg.kota_provider == "sihat"
                        && self.cfg.sihat_token.trim().is_empty()
                    {
                        ui.label("Isi token SIHAT untuk mengaktifkan provider resmi Kemenag");
                        ui.hyperlink_to(
                            "sihat.kemenag.go.id/pengembang/ajukan",
                            "https://sihat.kemenag.go.id/pengembang/ajukan",
                        );
                    }

                    // Token API (hanya tampil untuk provider dalam daftar TOKEN_PROVIDERS).
                    const TOKEN_PROVIDERS: &[&str] = &["sihat"];
                    if TOKEN_PROVIDERS.contains(&self.cfg.kota_provider.as_str()) {
                        ui.horizontal(|ui| {
                            ui.label(format!("Token {}:", provider_label(&self.cfg.kota_provider)));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.cfg.sihat_token)
                                    .password(true)
                                    .hint_text("wajib diisi untuk provider ini"),
                            );
                        });
                    }

                    // Pencarian kota.
                    match self.cfg.kota_provider.as_str() {
                        "equran" => {
                            ui.horizontal(|ui| {
                                ui.label("Provinsi:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.eq_prov)
                                        .desired_width(180.0),
                                );
                                if ui.button("Muat daftar kota").clicked() {
                                    self.search_kind = SearchKind::EquranCities;
                                    self.search_gen += 1;
                                    let _ = self.fetch_tx.send(FetchCmd::EquranCities {
                                        provinsi: self.eq_prov.clone(),
                                        gen: self.search_gen,
                                    });
                                }
                            });
                            self.cfg.provinsi = self.eq_prov.clone();
                        }
                        "sihat" => {
                            ui.horizontal(|ui| {
                                if ui.button("Muat provinsi").clicked() {
                                    self.search_kind = SearchKind::SihatProvinces;
                                    self.search_gen += 1;
                                    let _ = self.fetch_tx.send(FetchCmd::SihatProvinces {
                                        gen: self.search_gen,
                                    });
                                }
                                if !self.sihat_provinces.is_empty() {
                                    let mut picked_code = self.sihat_prov.clone();
                                    egui::ComboBox::from_label("Provinsi")
                                        .selected_text(
                                            self.sihat_provinces
                                                .iter()
                                                .find(|c| c.id == self.sihat_prov)
                                                .map(|c| c.name.clone())
                                                .unwrap_or_else(|| "pilih provinsi".into()),
                                        )
                                        .show_ui(ui, |ui| {
                                            for c in &self.sihat_provinces {
                                                ui.selectable_value(
                                                    &mut picked_code,
                                                    c.id.clone(),
                                                    c.name.clone(),
                                                );
                                            }
                                        });
                                    if picked_code != self.sihat_prov {
                                        self.sihat_prov = picked_code;
                                    }
                                }
                                if ui.button("Muat kabupaten").clicked() {
                                    self.search_kind = SearchKind::SihatKabupaten;
                                    self.search_gen += 1;
                                    let _ = self.fetch_tx.send(FetchCmd::SihatKabupaten {
                                        provinsi2digit: self.sihat_prov.clone(),
                                        gen: self.search_gen,
                                    });
                                }
                            });
                        }
                        _ => {
                            ui.horizontal(|ui| {
                                ui.label("Cari kota:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.search_q)
                                        .desired_width(180.0),
                                );
                                if ui.button("Cari").clicked() {
                                    self.search_kind = SearchKind::Cities;
                                    self.search_gen += 1;
                                    let cfg_snap = self.cfg.clone();
                                    let _ = self.fetch_tx.send(FetchCmd::SearchCities {
                                        provider: self.cfg.kota_provider.clone(),
                                        cfg: cfg_snap,
                                        q: self.search_q.clone(),
                                        gen: self.search_gen,
                                    });
                                }
                            });
                        }
                    }

                    // Hasil pencarian.
                    if search_state.gen != 0
                        && search_state.gen == self.search_gen
                        && search_state.provider == self.cfg.kota_provider
                        || (self.search_kind == SearchKind::EquranCities
                            && search_state.provider == "equran"
                            && search_state.gen == self.search_gen)
                        || (self.search_kind == SearchKind::SihatKabupaten
                            && search_state.provider == "sihat-kabupaten"
                            && search_state.gen == self.search_gen)
                        || (self.search_kind == SearchKind::SihatProvinces
                            && search_state.provider == "sihat-provinsi"
                            && search_state.gen == self.search_gen)
                    {
                        if !search_state.message.is_empty() {
                            ui.label(&search_state.message);
                        }
                        let mut clicked: Option<City> = None;
                        egui::ScrollArea::vertical()
                            .max_height(140.0)
                            .id_salt("hasil_cari")
                            .show(ui, |ui| {
                                for c in &search_state.results {
                                    let teks = if c.province.is_empty() {
                                        c.name.clone()
                                    } else {
                                        format!("{} ({})", c.name, c.province)
                                    };
                                    let aktif = self.picked.as_ref().map(|p| p.id == c.id && p.name == c.name).unwrap_or(false);
                                    if ui
                                        .selectable_label(aktif, teks)
                                        .clicked()
                                    {
                                        clicked = Some(c.clone());
                                    }
                                }
                            });
                        if let Some(c) = clicked {
                            self.apply_city(&c);
                        }
                    }

                    // Kota terpilih (edit manual).
                    ui.horizontal(|ui| {
                        ui.label("Kota (id):");
                        ui.add(egui::TextEdit::singleline(&mut self.cfg.kota_id).desired_width(110.0));
                        ui.label("Nama:");
                        ui.add(egui::TextEdit::singleline(&mut self.cfg.kota_nama).desired_width(180.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Provinsi:");
                        ui.add(egui::TextEdit::singleline(&mut self.cfg.provinsi).desired_width(180.0));
                        ui.label("Slug:");
                        ui.add(egui::TextEdit::singleline(&mut self.cfg.slug).desired_width(120.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Lintang:");
                        ui.add(egui::DragValue::new(&mut self.cfg.lat).speed(0.001).range(-90.0..=90.0));
                        ui.label("Bujur:");
                        ui.add(egui::DragValue::new(&mut self.cfg.lng).speed(0.001).range(-180.0..=180.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Zona waktu:");
                        let zona_label = match self.cfg.timezone.as_str() {
                            "Asia/Makassar" => "WITA (Asia/Makassar)",
                            "Asia/Jayapura" => "WIT (Asia/Jayapura)",
                            _ => "WIB (Asia/Jakarta)",
                        };
                        egui::ComboBox::from_label("")
                            .selected_text(zona_label)
                            .show_ui(ui, |ui| {
                                for z in ZONES {
                                    let l = match z {
                                        "Asia/Makassar" => "WITA (Asia/Makassar)",
                                        "Asia/Jayapura" => "WIT (Asia/Jayapura)",
                                        _ => "WIB (Asia/Jakarta)",
                                    };
                                    ui.selectable_value(&mut self.cfg.timezone, z.to_string(), l);
                                }
                            });
                    });
                    ui.add_space(4.0);
                    ui.label("Cari Spesifik (Kecamatan / Kelurahan — Presisi Koordinat):");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.geo_q)
                                .desired_width(220.0)
                                .hint_text("Contoh: Utan Kayu, Jakarta Timur"),
                        );
                        if ui.button("Cari Koordinat").clicked() {
                            let agent = ureq::Agent::new_with_defaults();
                            match crate::schedule::geocode_wilayah(&agent, &self.geo_q) {
                                Ok(list) => {
                                    self.geo_status = format!("{} hasil ditemukan", list.len());
                                    self.geo_results = list;
                                }
                                Err(e) => {
                                    self.geo_status = e;
                                }
                            }
                        }
                    });
                    if !self.geo_status.is_empty() {
                        ui.label(&self.geo_status);
                    }
                    if !self.geo_results.is_empty() {
                        let mut picked_geo: Option<City> = None;
                        egui::ScrollArea::vertical()
                            .id_salt("geo_results")
                            .max_height(180.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    for c in &self.geo_results {
                                        if ui.button(format!("{} ({:.4}, {:.4})", c.name, c.lat, c.lng)).clicked() {
                                            picked_geo = Some(c.clone());
                                        }
                                    }
                                });
                            });
                        if let Some(c) = picked_geo {
                            self.cfg.kota_provider = "aladhan".to_string();
                            self.cfg.kota_id = c.id.clone();
                            self.cfg.kota_nama = if c.slug.is_empty() { c.name.clone() } else { c.slug.clone() };
                            self.cfg.provinsi = c.province.clone();
                            self.cfg.kecamatan = c.kecamatan.clone();
                            self.cfg.kelurahan = if !c.kelurahan.is_empty() || !c.kecamatan.is_empty() {
                                c.kelurahan.clone()
                            } else {
                                self.geo_q.trim().to_string()
                            };
                            self.cfg.lat = c.lat;
                            self.cfg.lng = c.lng;
                            self.geo_status = format!("Dipilih: {:.4}, {:.4} (Provider: Aladhan)", c.lat, c.lng);
                        }
                    }

                    ui.add_space(4.0);
                    ui.label("Detail Lokasi Tersimpan (dapat diisi manual):");
                    ui.horizontal(|ui| {
                        ui.label("Kota:");
                        ui.add(egui::TextEdit::singleline(&mut self.cfg.kota_nama).desired_width(140.0));
                        ui.label("Provinsi:");
                        ui.add(egui::TextEdit::singleline(&mut self.cfg.provinsi).desired_width(140.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Lintang:");
                        ui.add(egui::DragValue::new(&mut self.cfg.lat).speed(0.01).fixed_decimals(4));
                        ui.label("Bujur:");
                        ui.add(egui::DragValue::new(&mut self.cfg.lng).speed(0.01).fixed_decimals(4));
                    });
                    }
                    if self.active_menu == MenuSection::AudioPengingat {
                    ui.heading("Audio & Pengingat");
                    ui.separator();

                    // Refresh status health ringan tiap 5 detik saat tab ini aktif.
                    let should_refresh_health = self
                        .health_last_poll
                        .map(|t| t.elapsed() >= std::time::Duration::from_secs(5))
                        .unwrap_or(true);
                    if should_refresh_health {
                        self.health_ctx = Some(crate::audio::probe_audio_context());
                        self.health_sleep_secs = crate::audio::query_sleep_timeout_secs();
                        if let Some(actual) = read_rdp_host_audio_policy() {
                            self.cfg.force_host_audio = actual;
                        }
                        self.health_last_poll = Some(std::time::Instant::now());
                    }

                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.strong("Status Audio & Sistem");
                            if ui.small_button("Periksa Ulang").clicked() {
                                self.health_ctx = Some(crate::audio::probe_audio_context());
                                self.health_sleep_secs = crate::audio::query_sleep_timeout_secs();
                                if let Some(actual) = read_rdp_host_audio_policy() {
                                    self.cfg.force_host_audio = actual;
                                }
                                self.health_last_poll = Some(std::time::Instant::now());
                            }
                        });
                        if let Some(ctx) = &self.health_ctx {
                            let sesi_text = if ctx.remote_session {
                                "RDP (suara berisiko dialihkan)"
                            } else {
                                "Console (Lokal)"
                            };
                            let dev_text = ctx
                                .default_device
                                .as_deref()
                                .unwrap_or("<tidak ada>");
                            let master_text = match (ctx.master_volume_pct, ctx.master_muted) {
                                (Some(v), Some(m)) => {
                                    format!("{v}% ({})", if m { "MUTED" } else { "unmuted" })
                                }
                                _ => "tidak terbaca".to_string(),
                            };
                            let sleep_text = match self.health_sleep_secs {
                                Some(0) => "Never (Aman)".to_string(),
                                Some(s) => format!("{} menit (berisiko PC tidur)", s / 60),
                                None => "tidak terbaca".to_string(),
                            };
                            ui.label(format!("Sesi: {sesi_text}"));
                            ui.label(format!("Output Default: {dev_text}"));
                            ui.label(format!("Master Volume Windows: {master_text}"));
                            ui.label(format!("Sleep AC: {sleep_text}"));
                            let warns = crate::audio::collect_silent_risk_warnings(ctx, self.cfg.volume);
                            for w in warns {
                                ui.colored_label(egui::Color32::from_rgb(235, 165, 50), format!("⚠ {w}"));
                            }
                        }
                    });
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(format!("Volume Global: {}", self.cfg.volume));
                        if ui
                            .add(egui::Slider::new(&mut self.cfg.volume, 0..=100).text(""))
                            .changed()
                            && self.shared.player.is_playing()
                        {
                            let has_override = self
                                .shared
                                .player
                                .playing_info()
                                .and_then(|i| i.kind)
                                .map(|k| self.cfg.prayer_volumes.contains_key(k.key()))
                                .unwrap_or(false);
                            if !has_override {
                                self.shared.player.set_volume(self.cfg.volume);
                            }
                        }
                    });
                    ui.checkbox(
                        &mut self.cfg.auto_unmute_master,
                        "Auto-unmute & atur minimum Master Volume saat adzan (kembali semula setelah selesai)",
                    );
                    if self.cfg.auto_unmute_master {
                        ui.horizontal(|ui| {
                            ui.label(format!("Minimum Master Volume: {}%", self.cfg.min_master_volume));
                            ui.add(egui::Slider::new(&mut self.cfg.min_master_volume, 10..=100).text(""));
                        });
                    }
                    if ui
                        .checkbox(
                            &mut self.cfg.prevent_sleep,
                            "Cegah PC Sleep saat Miqat aktif",
                        )
                        .changed()
                    {
                        let ok = crate::audio::apply_prevent_sleep(self.cfg.prevent_sleep);
                        self.shared.logger.write(
                            self.cfg.offset_secs(),
                            if ok { "INFO" } else { "WARN" },
                            &format!(
                                "Cegah PC Sleep diubah ke {}: {}",
                                if self.cfg.prevent_sleep { "ON" } else { "OFF" },
                                if ok { "ok" } else { "gagal" }
                            ),
                        );
                    }
                    let mut host_audio_on = self.cfg.force_host_audio;
                    if ui
                        .checkbox(
                            &mut host_audio_on,
                            "Prioritaskan Audio di PC Host (saat Remote)",
                        )
                        .changed()
                    {
                        match apply_rdp_host_audio_policy(host_audio_on) {
                            Ok(()) => {
                                self.cfg.force_host_audio = host_audio_on;
                                self.shared.logger.write(
                                    self.cfg.offset_secs(),
                                    "RDP",
                                    &format!(
                                        "Kebijakan audio RDP PC Host diubah ke {} (berlaku pada koneksi RDP berikutnya)",
                                        if host_audio_on { "ON" } else { "OFF" }
                                    ),
                                );
                                self.browse_status =
                                    "Pengaturan audio PC Host disimpan (berlaku pada koneksi RDP berikutnya)."
                                        .to_string();
                            }
                            Err(e) => {
                                self.shared.logger.write(
                                    self.cfg.offset_secs(),
                                    "WARN",
                                    &format!("Gagal mengubah kebijakan audio RDP PC Host: {e}"),
                                );
                                self.browse_status = format!("Gagal mengubah pengaturan PC Host: {e}");
                            }
                        }
                    }

                    // Autostart langsung berlaku.
                    match autostart_state {
                        None => {
                            ui.add_enabled(false, egui::Checkbox::new(&mut self.autostart_on, "Jalankan otomatis saat Windows login"));
                            ui.label("memeriksa status autostart…");
                        }
                        Some(_v) => {
                            self.autostart_on = autostart_state.unwrap_or(false);
                            let mut on = self.autostart_on;
                            if ui
                                .checkbox(&mut on, "Jalankan otomatis saat Windows login")
                                .changed()
                            {
                                match crate::set_autostart_task(&self.exe_path, on) {
                                    Ok(()) => {
                                        self.autostart_on = on;
                                        self.shared.lock().autostart = Some(on);
                                        if let Some(item) = &self.tray_autostart {
                                            item.set_checked(on);
                                        }
                                        self.shared.clear_error(ErrKind::System);
                                        self.browse_status = format!(
                                            "Autostart login {}",
                                            if on { "ON" } else { "OFF" }
                                        );
                                        let off2 = self.shared.lock().config.offset_secs();
                                        self.shared.logger.write(
                                            off2,
                                            "INFO",
                                            &format!("autostart {}", if on { "ON" } else { "OFF" }),
                                        );
                                    }
                                    Err(e) => {
                                        let cur = self.shared.lock().autostart.unwrap_or(false);
                                        self.autostart_on = cur;
                                        self.shared.report(
                                            ErrKind::System,
                                            Some("Gagal mengubah autostart"),
                                            format!("gagal mengubah autostart: {e}"),
                                        );
                                    }
                                }
                            }
                        }
                    }

                    ui.separator();
                    ui.collapsing("Koreksi Waktu, Mode Manual & Pengingat", |ui| {
                        ui.checkbox(&mut self.cfg.manual_mode, "Mode Manual / Offline (tanpa API)");
                        if self.cfg.manual_mode {
                            ui.label("Jam Sholat Manual (HH:MM):");
                            for kind in PrayerKind::ALL {
                                ui.horizontal(|ui| {
                                    ui.label(format!("{:8}:", kind.label()));
                                    let entry = self
                                        .cfg
                                        .manual_times
                                        .entry(kind.key().to_string())
                                        .or_insert_with(|| "05:00".to_string());
                                    ui.add(egui::TextEdit::singleline(entry).desired_width(60.0));
                                });
                            }
                        }

                        ui.add_space(4.0);
                        ui.label("Aktif/Nonaktif & Volume per Waktu Sholat:");
                        for kind in PrayerKind::ALL {
                            ui.horizontal(|ui| {
                                let mut enabled = self.cfg.is_prayer_enabled(kind);
                                if ui.checkbox(&mut enabled, format!("{:8}", kind.label())).changed() {
                                    self.cfg.prayer_enabled.insert(kind.key().to_string(), enabled);
                                }
                                let custom_vol = self.cfg.prayer_volumes.get(kind.key()).copied();
                                let mut vol_val = custom_vol.unwrap_or(self.cfg.volume);
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut vol_val)
                                            .range(0..=100)
                                            .suffix("%"),
                                    )
                                    .changed()
                                {
                                    self.cfg.prayer_volumes.insert(kind.key().to_string(), vol_val);
                                    if self.shared.player.is_playing()
                                        && self
                                            .shared
                                            .player
                                            .playing_info()
                                            .and_then(|i| i.kind)
                                            == Some(kind)
                                    {
                                        self.shared.player.set_volume(vol_val);
                                    }
                                }
                                if custom_vol.is_some() {
                                    if ui.small_button("Reset Global").clicked() {
                                        self.cfg.prayer_volumes.remove(kind.key());
                                        if self.shared.player.is_playing()
                                            && self
                                                .shared
                                                .player
                                                .playing_info()
                                                .and_then(|i| i.kind)
                                                == Some(kind)
                                        {
                                            self.shared.player.set_volume(self.cfg.volume);
                                        }
                                    }
                                } else {
                                    ui.weak("(global)");
                                }
                            });
                        }

                        ui.add_space(4.0);
                        ui.label("Koreksi / Offset Waktu Sholat (± menit):");
                        for kind in PrayerKind::ALL {
                            ui.horizontal(|ui| {
                                ui.label(format!("{:8}:", kind.label()));
                                let off = self
                                    .cfg
                                    .offsets
                                    .entry(kind.key().to_string())
                                    .or_insert(0);
                                ui.add(egui::DragValue::new(off).range(-60..=60).suffix(" mnt"));
                            });
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Pengingat sebelum adzan:");
                            ui.add(
                                egui::DragValue::new(&mut self.cfg.pre_adzan_minutes)
                                    .range(0..=60)
                                    .suffix(" mnt (0=mati)"),
                            );
                        });
                        if self.cfg.pre_adzan_minutes > 0 {
                            ui.horizontal(|ui| {
                                ui.label("Audio pengingat:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.cfg.pre_adzan_audio)
                                        .desired_width(220.0)
                                        .hint_text("Kosong = audio bawaan"),
                                );
                                if ui.button("Pilih...").clicked() {
                                    if let Some(p) = rfd::FileDialog::new()
                                        .add_filter("Audio", &["wav", "mp3", "ogg", "flac"])
                                        .pick_file()
                                    {
                                        self.cfg.pre_adzan_audio = p.to_string_lossy().to_string();
                                    }
                                }
                            });
                        }
                    });

                    }
                    if self.active_menu == MenuSection::JadwalKhusus {
                        ui.heading("Jadwal Khusus (Non-Sholat)");
                        ui.separator();

                        // Render list ringkas
                        let mut to_remove: Option<usize> = None;

                        for (idx, ev) in self.cfg.custom_events.iter_mut().enumerate() {
                            let is_expanded = self.custom_expanded == Some(idx);
                            let is_delete_confirm = self.custom_delete_confirm == Some(idx);

                            // Kalau ada confirm hapus item lain, sembunyikan item ini
                            if self.custom_delete_confirm.is_some() && !is_delete_confirm {
                                continue;
                            }

                            brutalist_card(ui, self.cfg.dark_mode, |ui| {
                                if is_delete_confirm {
                                    // Baris konfirmasi hapus inline
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!("Hapus \"{}\"?", ev.title))
                                                .color(egui::Color32::from_rgb(220, 60, 60))
                                                .strong(),
                                        );
                                        if ui.button("Ya, hapus").clicked() {
                                            to_remove = Some(idx);
                                        }
                                        if ui.button("Batal").clicked() {
                                            self.custom_delete_confirm = None;
                                        }
                                    });
                                    return;
                                }

                                // Baris ringkas - klik label judul/jam/badge toggle expand
                                let mut clicked_row = false;
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut ev.enabled, "");

                                    let title_label = egui::Label::new(
                                        egui::RichText::new(&ev.title).strong().monospace(),
                                    )
                                    .truncate()
                                    .sense(egui::Sense::click());
                                    if ui.add_sized([200.0, 20.0], title_label).clicked() {
                                        clicked_row = true;
                                    }

                                    let time_label = egui::Label::new(
                                        egui::RichText::new(&ev.time)
                                            .monospace()
                                            .color(if self.cfg.dark_mode { egui::Color32::from_rgb(180, 180, 180) } else { egui::Color32::from_rgb(80, 80, 80) }),
                                    )
                                    .sense(egui::Sense::click());
                                    if ui.add(time_label).clicked() {
                                        clicked_row = true;
                                    }

                                    let wd_sum = weekday_summary(&ev.weekdays);
                                    let date_sum = date_range_summary(&ev.start_date, &ev.end_date);
                                    let badge_label = egui::Label::new(
                                        egui::RichText::new(format!("{} • {}", wd_sum, date_sum))
                                            .small()
                                            .color(if self.cfg.dark_mode { egui::Color32::from_rgb(140, 140, 140) } else { egui::Color32::from_rgb(100, 100, 100) }),
                                    )
                                    .sense(egui::Sense::click());
                                    if ui.add(badge_label).clicked() {
                                        clicked_row = true;
                                    }

                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.button("Hapus").clicked() {
                                            self.custom_delete_confirm = Some(idx);
                                            self.custom_expanded = None;
                                        }
                                        if ui.button(if is_expanded { "▾" } else { "▸" }).clicked() {
                                            clicked_row = true;
                                        }
                                    });
                                });

                                if clicked_row {
                                    self.custom_expanded = if is_expanded { None } else { Some(idx) };
                                    self.custom_delete_confirm = None;
                                }

                                // Panel expand
                                if is_expanded {
                                    ui.add_space(8.0);
                                    ui.separator();
                                    ui.add_space(4.0);

                                    egui::Grid::new(format!("custom_expand_grid_{idx}"))
                                        .num_columns(2)
                                        .spacing([12.0, 6.0])
                                        .min_col_width(100.0)
                                        .show(ui, |ui| {
                                            // Judul
                                            ui.label("Judul:");
                                            ui.add(
                                                egui::TextEdit::singleline(&mut ev.title)
                                                    .desired_width(f32::INFINITY)
                                                    .hint_text("Judul jadwal"),
                                            );
                                            ui.end_row();

                                            // Jam: HH dan MM combo side-by-side
                                            ui.label("Jam:");
                                            ui.horizontal(|ui| {
                                                let (mut hh, mut mm) = ev
                                                    .time
                                                    .split_once(':')
                                                    .and_then(|(h, m)| Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?)))
                                                    .unwrap_or((8, 0));
                                                egui::ComboBox::from_id_salt(format!("ev_hh_{idx}"))
                                                    .width(52.0)
                                                    .selected_text(format!("{hh:02}"))
                                                    .show_ui(ui, |ui| {
                                                        for h in 0..24 {
                                                            ui.selectable_value(&mut hh, h, format!("{h:02}"));
                                                        }
                                                    });
                                                ui.label(":");
                                                egui::ComboBox::from_id_salt(format!("ev_mm_{idx}"))
                                                    .width(52.0)
                                                    .selected_text(format!("{mm:02}"))
                                                    .show_ui(ui, |ui| {
                                                        for m in 0..60 {
                                                            ui.selectable_value(&mut mm, m, format!("{m:02}"));
                                                        }
                                                    });
                                                ev.time = format!("{hh:02}:{mm:02}");
                                            });
                                            ui.end_row();

                                            // Mode Jadwal: Rutin (Hari) vs Rentang Tanggal
                                            let mut use_date_range = ev.start_date.is_some() || ev.end_date.is_some();
                                            ui.label("Mode:");
                                            ui.horizontal(|ui| {
                                                if ui.add(egui::Button::selectable(!use_date_range, "Rutin (Hari)")).clicked() {
                                                    use_date_range = false;
                                                    ev.start_date = None;
                                                    ev.end_date = None;
                                                }
                                                if ui.add(egui::Button::selectable(use_date_range, "Rentang Tanggal")).clicked() {
                                                    use_date_range = true;
                                                    ev.weekdays.clear();
                                                    if ev.start_date.is_none() {
                                                        ev.start_date = Some(chrono::Local::now().date_naive().format("%Y-%m-%d").to_string());
                                                    }
                                                }
                                            });
                                            ui.end_row();

                                            if !use_date_range {
                                                ui.label("Hari:");
                                                ui.horizontal_wrapped(|ui| {
                                                    if ev.weekdays.is_empty() {
                                                        ui.label(
                                                            egui::RichText::new("Semua hari (klik chip untuk pilih khusus):")
                                                                .small()
                                                                .color(if self.cfg.dark_mode { egui::Color32::from_rgb(184, 184, 194) } else { egui::Color32::from_rgb(74, 74, 82) }),
                                                        );
                                                    }
                                                    for (wd_idx, wd_label) in WEEKDAY_LABELS.iter().enumerate() {
                                                        let is_selected = !ev.weekdays.is_empty() && ev.weekdays.contains(&(wd_idx as u8));
                                                        if ui.add(egui::Button::selectable(is_selected, *wd_label)).clicked() {
                                                            if is_selected {
                                                                ev.weekdays.retain(|w| *w != wd_idx as u8);
                                                            } else {
                                                                ev.weekdays.push(wd_idx as u8);
                                                            }
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            } else {
                                                ui.label("Dari:");
                                                calendar_date_picker(ui, &format!("cal_from_{idx}"), &mut ev.start_date);
                                                ui.end_row();

                                                ui.label("Sampai:");
                                                calendar_date_picker(ui, &format!("cal_to_{idx}"), &mut ev.end_date);
                                                ui.end_row();
                                            }

                                            // Audio
                                            ui.label("Audio:");
                                            ui.horizontal(|ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut ev.audio_path)
                                                        .desired_width((ui.available_width() - 90.0).max(120.0))
                                                        .hint_text("Kosong = audio bawaan"),
                                                );
                                                if ui.button("Pilih...").clicked() {
                                                    if let Some(p) = rfd::FileDialog::new()
                                                        .add_filter("Audio", &["wav", "mp3", "ogg", "flac"])
                                                        .pick_file()
                                                    {
                                                        ev.audio_path = p.to_string_lossy().to_string();
                                                    }
                                                }
                                            });
                                            ui.end_row();

                                            // Validasi ringan: start <= end
                                            if let (Some(s), Some(e)) = (ev.start_date.as_deref(), ev.end_date.as_deref()) {
                                                if s > e {
                                                    ui.label("");
                                                    ui.label(
                                                        egui::RichText::new("⚠ Tanggal mulai harus ≤ tanggal akhir")
                                                            .small()
                                                            .color(egui::Color32::from_rgb(220, 60, 60)),
                                                    );
                                                    ui.end_row();
                                                }
                                            }
                                        });

                                    ui.add_space(4.0);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.button("Tutup").clicked() {
                                            self.custom_expanded = None;
                                        }
                                    });
                                }
                            });
                        }

                        // Tombol tambah di bawah list
                        ui.add_space(8.0);
                        if ui.button("+ Tambah Jadwal Custom").clicked() {
                            let id = format!(
                                "custom_{}",
                                std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis())
                                    .unwrap_or(0)
                            );
                            self.cfg.custom_events.push(crate::config::CustomSchedule {
                                id,
                                title: "Pengingat Custom".to_string(),
                                start_date: None,
                                end_date: None,
                                weekdays: Vec::new(),
                                time: "08:00".to_string(),
                                audio_path: String::new(),
                                enabled: true,
                            });
                            self.custom_expanded = Some(self.cfg.custom_events.len() - 1);
                            self.custom_delete_confirm = None;
                        }

                        if let Some(idx) = to_remove {
                            self.cfg.custom_events.remove(idx);
                            // Adjust expanded index
                            if let Some(exp) = self.custom_expanded {
                                if exp >= idx {
                                    self.custom_expanded = if exp == 0 { None } else { Some(exp - 1) };
                                }
                            }
                            self.custom_delete_confirm = None;
                        }
                    }

                    if self.active_menu == MenuSection::Sistem {
                    ui.heading("Notifikasi & Log Aktivitas");
                    ui.separator();
                        ui.checkbox(&mut self.cfg.notify_on_error, "Tampilkan notifikasi saat terjadi error");
                        ui.checkbox(&mut self.cfg.notify_pre_adzan, "Tampilkan notifikasi pengingat sebelum adzan");
                        ui.checkbox(&mut self.cfg.notify_adzan, "Tampilkan notifikasi saat waktu adzan tiba");
                        ui.add_space(4.0);
                        if ui.button("Cek Kesehatan Audio & Jam").clicked() {
                            let audio_svc = std::process::Command::new("sc")
                                .args(["query", "Audiosrv"])
                                .output()
                                .map(|o| {
                                    let s = String::from_utf8_lossy(&o.stdout);
                                    if s.contains("RUNNING") { "Audiosrv: RUNNING" } else { "Audiosrv: TIDAK AKTIF" }
                                })
                                .unwrap_or("Audiosrv: gagal cek");
                            let ntp = std::process::Command::new("w32tm")
                                .args(["/query", "/status"])
                                .output()
                                .map(|o| {
                                    if o.status.success() { "NTP: Tersinkronisasi" } else { "NTP: Belum sinkron / mati" }
                                })
                                .unwrap_or("NTP: gagal cek");
                            self.diag_status = format!("{audio_svc} | {ntp}");
                        }
                        if !self.diag_status.is_empty() {
                            ui.label(&self.diag_status);
                        }
                        ui.add_space(4.0);
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("Backup & Restore Pengaturan").strong());
                        ui.horizontal(|ui| {
                            if ui.button("Backup (.json)...").clicked() {
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("JSON", &["json"])
                                    .set_file_name("miqat_config_backup.json")
                                    .save_file()
                                {
                                    match self.cfg.save(&p) {
                                        Ok(()) => {
                                            self.shared.logger.write(
                                                self.cfg.offset_secs(),
                                                "UI",
                                                &format!("Backup pengaturan ke {}", p.display()),
                                            );
                                            self.browse_status = format!("Backup tersimpan ke {}", p.display());
                                        }
                                        Err(e) => {
                                            self.shared.logger.write(
                                                self.cfg.offset_secs(),
                                                "ERROR",
                                                &format!("Backup pengaturan gagal: {e}"),
                                            );
                                            self.browse_status = format!("Backup gagal: {e}");
                                        }
                                    }
                                }
                            }
                            if ui.button("Restore (.json)...").clicked() {
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("JSON", &["json"])
                                    .pick_file()
                                {
                                    let (loaded, status) = Config::load(&p);
                                    match status {
                                        crate::config::LoadStatus::Loaded => {
                                            self.cfg = loaded;
                                            let _ = self.cfg.save(&data_dir.join("config.json"));
                                            self.shared.lock().config = self.cfg.clone();
                                            self.shared.logger.write(
                                                self.cfg.offset_secs(),
                                                "UI",
                                                &format!("Restore pengaturan dari {}", p.display()),
                                            );
                                            self.browse_status = "Pengaturan berhasil di-restore".to_string();
                                        }
                                        crate::config::LoadStatus::Missing => {
                                            self.shared.logger.write(
                                                self.cfg.offset_secs(),
                                                "WARN",
                                                &format!("Restore gagal: file tidak ditemukan ({})", p.display()),
                                            );
                                            self.browse_status = "File restore tidak ditemukan".to_string();
                                        }
                                        crate::config::LoadStatus::Corrupt(e) => {
                                            self.shared.logger.write(
                                                self.cfg.offset_secs(),
                                                "ERROR",
                                                &format!("Restore gagal: file rusak ({e})"),
                                            );
                                            self.browse_status = format!("File restore rusak: {e}");
                                        }
                                    }
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(format!("Update Aplikasi (Versi: v{})", env!("CARGO_PKG_VERSION"))).strong());
                        ui.horizontal(|ui| {
                            if ui.button("Cek Update").clicked() {
                                let agent = ureq::Agent::new_with_defaults();
                                match agent
                                    .get("https://api.github.com/repos/machfudn/miqat/releases/latest")
                                    .header("User-Agent", "miqat-adzan")
                                    .call()
                                    .and_then(|r| r.into_body().read_to_string())
                                {
                                    Ok(body) => {
                                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                                            let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("");
                                            let html = v.get("html_url").and_then(|u| u.as_str()).unwrap_or("");
                                            let cur = format!("v{}", env!("CARGO_PKG_VERSION"));
                                            if !tag.is_empty() && tag != cur {
                                                self.update_url = html.to_string();
                                                self.browse_status = format!("Tersedia update: {tag} (saat ini {cur})");
                                            } else {
                                                self.update_url.clear();
                                                self.browse_status = format!("Sudah versi terbaru ({cur})");
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        self.browse_status = format!("Gagal cek update: {e}");
                                    }
                                }
                            }
                            if !self.update_url.is_empty() && ui.button("Download Update").clicked() {
                                let _ = std::process::Command::new("cmd")
                                    .args(["/c", "start", "", &self.update_url])
                                    .spawn();
                            }
                        });
                        ui.add_space(4.0);
                        brutalist_card(ui, self.cfg.dark_mode, |ui| {
                            let log_path = data_dir.join("app.log");
                            ui.horizontal(|ui| {
                                ui.label("Log Terbaru (data/app.log, 7 hari):");
                                if ui.button("Salin Log").clicked() {
                                    match std::fs::read_to_string(&log_path) {
                                        Ok(content) if !content.trim().is_empty() => {
                                            ui.ctx().copy_text(content);
                                            self.browse_status =
                                                "Seluruh log berhasil disalin".to_string();
                                        }
                                        _ => {
                                            self.browse_status =
                                                "Belum ada log untuk disalin".to_string();
                                        }
                                    }
                                }
                                if ui.button("Hapus Log").clicked() {
                                    self.shared.logger.clear();
                                    self.browse_status = "Log berhasil dihapus".to_string();
                                }
                            });
                            let log_content = std::fs::read_to_string(&log_path)
                                .ok()
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| "(Belum ada log)".to_string());
                            let log_h = (ui.available_height() - 70.0).max(240.0);
                            egui::ScrollArea::vertical()
                                .id_salt("log_viewer")
                                .max_height(log_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.monospace(log_content);
                                });
                        });
                    }

                    // Simpan.
                    ui.add_space(6.0);
                    if ui.button("Simpan Perubahan").clicked() {
                        let jalan_ulang;
                        let mut simpan_err: Option<String> = None;
                        {
                            let mut g = self.shared.lock();
                            let lama = g.config.clone();
                            jalan_ulang = lama.kota_id != self.cfg.kota_id
                                || lama.kota_provider != self.cfg.kota_provider
                                || lama.timezone != self.cfg.timezone
                                || lama.kota_nama != self.cfg.kota_nama;
                            match self.cfg.save(&data_dir.join("config.json")) {
                                Ok(()) => {
                                    g.config = self.cfg.clone();
                                }
                                Err(e) => {
                                    simpan_err = Some(e);
                                }
                            }
                        }
                        match simpan_err {
                            Some(e) => {
                                self.shared.report(
                                    ErrKind::System,
                                    Some("Gagal menyimpan pengaturan"),
                                    format!("gagal menyimpan pengaturan: {e}"),
                                );
                            }
                            None => {
                                let off = self.shared.lock().config.offset_secs();
                                self.shared.logger.write(
                                    off,
                                    "INFO",
                                    &format!(
                                        "config disimpan kota={} provider={} zona={} volume={}",
                                        self.cfg.kota_id,
                                        self.cfg.kota_provider,
                                        self.cfg.timezone,
                                        self.cfg.volume
                                    ),
                                );
                                if jalan_ulang {
                                    self.send_ensure(&self.cfg.clone(), false);
                                }
                                self.browse_status = "Pengaturan disimpan".to_string();
                            }
                        }
                    }
            }

            if self.active_menu == MenuSection::JadwalSholat {
            ui.separator();

            // Tabel bulan ini.
            brutalist_card(ui, self.cfg.dark_mode, |ui| {
                ui.label(egui::RichText::new(format!(
                    "Jadwal bulan ini{}",
                    if view.month_label.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", view.month_label)
                    }
                )).strong());
                let hari_ini = self.now_local(&shared_cfg.timezone).format("%Y-%m-%d").to_string();
                let col_w = (ui.available_width() / 7.0 - 12.0).max(70.0);
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .id_salt("bulan_ini")
                    .show(ui, |ui| {
                        egui::Grid::new("bulan_ini")
                            .striped(true)
                            .min_col_width(col_w)
                            .show(ui, |ui| {
                            for h in ["Tanggal", "Subuh", "Dzuhur", "Ashar", "Maghrib", "Isya", "Khusus"] {
                                ui.label(egui::RichText::new(h).strong());
                            }
                            ui.end_row();
                            let upcoming: Vec<&crate::schedule::DaySchedule> = view
                                .month
                                .iter()
                                .filter(|d| d.date >= hari_ini)
                                .collect();
                            if upcoming.is_empty() {
                                ui.label(egui::RichText::new("Belum ada jadwal untuk sisa bulan ini.").weak());
                                for _ in 0..6 {
                                    ui.label("");
                                }
                                ui.end_row();
                            } else {
                                for d in upcoming {
                                    let ini = d.date == hari_ini;
                                    let ddmmyyyy = chrono::NaiveDate::parse_from_str(&d.date, "%Y-%m-%d")
                                        .map(|nd| nd.format("%d-%m-%Y").to_string())
                                        .unwrap_or_else(|_| d.date.clone());
                                    let tgl = if ini {
                                        egui::RichText::new(format!("{ddmmyyyy} (Hari ini)")).strong()
                                    } else {
                                        egui::RichText::new(ddmmyyyy)
                                    };
                                    ui.label(tgl);
                                    let sel = |s: &String| {
                                        if ini {
                                            egui::RichText::new(if s.is_empty() { "—" } else { s.as_str() }).strong()
                                        } else {
                                            egui::RichText::new(if s.is_empty() { "—" } else { s.as_str() })
                                        }
                                    };
                                    ui.label(sel(&d.subuh));
                                    ui.label(sel(&d.dzuhur));
                                    ui.label(sel(&d.ashar));
                                    ui.label(sel(&d.maghrib));
                                    ui.label(sel(&d.isya));
                                    let custom_txt: String = {
                                        let mut items = Vec::new();
                                        let wd = chrono::NaiveDate::parse_from_str(&d.date, "%Y-%m-%d")
                                            .ok()
                                            .map(|nd| {
                                                use chrono::Datelike;
                                                nd.weekday().num_days_from_monday() as u8
                                            });
                                        for ev in &self.cfg.custom_events {
                                            if !ev.enabled {
                                                continue;
                                            }
                                            let date_ok = match (&ev.start_date, &ev.end_date) {
                                                (Some(s), Some(e)) => &d.date >= s && &d.date <= e,
                                                (Some(s), None) => &d.date == s,
                                                (None, Some(e)) => &d.date <= e,
                                                (None, None) => true,
                                            };
                                            let wd_ok = ev.weekdays.is_empty()
                                                || wd.map(|w| ev.weekdays.contains(&w)).unwrap_or(false);
                                            if date_ok && wd_ok {
                                                items.push(format!("{} - {}", ev.time, ev.title));
                                            }
                                        }
                                        if items.is_empty() { "—".to_string() } else { items.join(", ") }
                                    };
                                    ui.label(sel(&custom_txt));
                                    ui.end_row();
                                }
                            }
                        });
                });
            });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Muat Ulang Jadwal").clicked() {
                    let cfg2 = self.shared.lock().config.clone();
                    self.send_ensure(&cfg2, true);
                }
                let _ = default_audio_path(&data_dir);
                ui.label(self.browse_status.clone());
            });
            }
            });
        });

        ctx.request_repaint_after(std::time::Duration::from_secs(1));
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn validasi_pilih_berkas() {
        let dir = std::env::temp_dir().join(format!("miqat_browse_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("lagu.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(validate_audio_pick(&txt).is_err());

        let mp3 = dir.join("ADZAN.MP3");
        std::fs::write(&mp3, b"x").unwrap();
        assert_eq!(validate_audio_pick(&mp3).unwrap(), "mp3");

        let wav = dir.join("a.wav");
        std::fs::write(&wav, b"x").unwrap();
        assert_eq!(validate_audio_pick(&wav).unwrap(), "wav");

        // >20 MB: sparse via set_len.
        let besar = dir.join("besar.mp3");
        let f = std::fs::File::create(&besar).unwrap();
        f.set_len(21 * 1024 * 1024).unwrap();
        drop(f);
        let r = validate_audio_pick(&besar);
        assert!(r.is_err(), "berkas >20MB harus ditolak: {r:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn helper_label_jadwal_sholat() {
        assert_eq!(tz_short_label("Asia/Jakarta"), "WIB");
        assert_eq!(tz_short_label("Asia/Makassar"), "WITA");
        assert_eq!(tz_short_label("Asia/Jayapura"), "WIT");
        assert_eq!(provider_short_name("myquran"), "MyQuran v2");
        assert!(!provider_short_name("myquran").contains("Gratis"));

        // Mode kota.
        let mut cfg = Config::default();
        cfg.kota_nama = "KOTA KEDIRI".to_string();
        cfg.provinsi = "Jawa Timur".to_string();
        assert_eq!(format_location_title(&cfg), "KOTA KEDIRI");
        assert_eq!(format_location_subtitle(&cfg), "Jawa Timur");

        // Mode kota saat provinsi sama dengan kota.
        let mut cfg_same = Config::default();
        cfg_same.kota_nama = "Daerah Khusus Ibukota Jakarta".to_string();
        cfg_same.provinsi = "Daerah Khusus Ibukota Jakarta".to_string();
        assert_eq!(format_location_title(&cfg_same), "Daerah Khusus Ibukota Jakarta");
        assert_eq!(format_location_subtitle(&cfg_same), "");

        // Mode presisi (kelurahan + kota + provinsi).
        let mut cfg_prec = Config::default();
        cfg_prec.kelurahan = "Utan Kayu".to_string();
        cfg_prec.kecamatan = "Matraman".to_string();
        cfg_prec.kota_nama = "Jakarta Timur".to_string();
        cfg_prec.provinsi = "Daerah Khusus Ibukota Jakarta".to_string();
        assert_eq!(format_location_title(&cfg_prec), "Utan Kayu, Jakarta Timur");
        assert_eq!(format_location_subtitle(&cfg_prec), "Daerah Khusus Ibukota Jakarta");

        // Mode presisi (hanya kecamatan + kota).
        cfg.kecamatan = "Mojoroto".to_string();
        assert_eq!(format_location_title(&cfg), "Mojoroto, KOTA KEDIRI");
        assert_eq!(format_location_subtitle(&cfg), "Jawa Timur");

        let nd = chrono::NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        assert_eq!(format_indo_date(nd), "Rabu, 30 Desember 2026");

        cfg.prayer_enabled.insert("subuh".to_string(), false);
        let now = chrono::NaiveTime::from_hms_opt(12, 0, 0).unwrap();
        assert!(compute_row_status("04:00", PrayerKind::Subuh, None, now, &cfg) == RowStatus::Disabled);
        assert!(compute_row_status("11:30", PrayerKind::Dzuhur, None, now, &cfg) == RowStatus::Done);
        assert!(compute_row_status("15:00", PrayerKind::Ashar, Some(PrayerKind::Ashar), now, &cfg) == RowStatus::Next);
        assert!(compute_row_status("18:00", PrayerKind::Maghrib, Some(PrayerKind::Ashar), now, &cfg) == RowStatus::Upcoming);
    }
}

const RDP_POLICY_KEY: &str =
    r"HKLM\SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services";

fn parse_reg_dword_value(output: &str, value_name: &str) -> Option<u32> {
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let name = parts.next()?;
        if !name.eq_ignore_ascii_case(value_name) {
            continue;
        }
        let typ = parts.next()?;
        if !typ.eq_ignore_ascii_case("REG_DWORD") {
            continue;
        }
        let val = parts.next()?;
        if let Some(hex) = val.strip_prefix("0x").or_else(|| val.strip_prefix("0X")) {
            return u32::from_str_radix(hex, 16).ok();
        }
        return val.parse::<u32>().ok();
    }
    None
}

fn read_rdp_host_audio_policy() -> Option<bool> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("reg.exe")
        .args(["query", RDP_POLICY_KEY, "/v", "fDisableAudio"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_reg_dword_value(&text, "fDisableAudio").map(|v| v != 0)
}

fn apply_rdp_host_audio_policy(enable: bool) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: usize,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: usize,
        lp_id_list: *mut std::ffi::c_void,
        lp_class: *const u16,
        hkey_class: usize,
        dw_hot_key: u32,
        h_icon_or_monitor: usize,
        h_process: usize,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(p_exec_info: *mut ShellExecuteInfoW) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(h_handle: usize, dw_milliseconds: u32) -> u32;
        fn GetExitCodeProcess(h_process: usize, lp_exit_code: *mut u32) -> i32;
        fn CloseHandle(h_object: usize) -> i32;
    }

    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
    const WAIT_OBJECT_0: u32 = 0;

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let val = if enable { "1" } else { "0" };
    let params = format!(
        "add \"{RDP_POLICY_KEY}\" /v fDisableAudio /t REG_DWORD /d {val} /f"
    );
    let verb = to_wide("runas");
    let file = to_wide("reg.exe");
    let args = to_wide(&params);

    let mut sei = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: 0,
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: args.as_ptr(),
        lp_directory: std::ptr::null(),
        n_show: 0, // SW_HIDE
        h_inst_app: 0,
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: 0,
        dw_hot_key: 0,
        h_icon_or_monitor: 0,
        h_process: 0,
    };

    let launched = unsafe { ShellExecuteExW(&mut sei) };
    if launched == 0 {
        return Err("UAC dibatalkan atau gagal menjalankan reg.exe".to_string());
    }

    if sei.h_process != 0 {
        let wait = unsafe { WaitForSingleObject(sei.h_process, 15_000) };
        let mut exit_code: u32 = u32::MAX;
        let got_exit = if wait == WAIT_OBJECT_0 {
            unsafe { GetExitCodeProcess(sei.h_process, &mut exit_code) != 0 }
        } else {
            false
        };
        unsafe { CloseHandle(sei.h_process) };
        if wait != WAIT_OBJECT_0 {
            return Err("Timeout menunggu reg.exe selesai".to_string());
        }
        if !got_exit || exit_code != 0 {
            return Err(format!("reg.exe gagal (exit code {exit_code})"));
        }
    }

    match read_rdp_host_audio_policy() {
        Some(actual) if actual == enable => Ok(()),
        Some(actual) => Err(format!(
            "Verifikasi registry gagal: diharapkan {}, terbaca {}",
            if enable { "1" } else { "0" },
            if actual { "1" } else { "0" }
        )),
        None => Err("Verifikasi registry gagal: nilai fDisableAudio tidak terbaca".to_string()),
    }
}
