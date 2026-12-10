use crate::audio::{default_audio_path, resolve_audio, Player};
use crate::config::{Config, PrayerKind, ZONES};
use crate::schedule::{City, FetchCmd};
use crate::{ErrKind, Shared, ViewState};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use tray_icon::TrayIcon;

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
    test_player: Player,
    geo_q: String,
    geo_results: Vec<City>,
    geo_status: String,
    diag_status: String,
    playing_label: String,
    update_url: String,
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
        let test_player = Player::new(shared.logger.clone());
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
            test_player,
            geo_q: String::new(),
            geo_results: Vec::new(),
            geo_status: String::new(),
            diag_status: String::new(),
            playing_label: String::new(),
            update_url: String::new(),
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
        let (data_dir, cfg) = {
            let g = self.shared.lock();
            (g.exe_dir.join("data"), g.config.clone())
        };
        let (path, _fb) = resolve_audio(&data_dir, &cfg, kind);
        let off = cfg.offset_secs();
        self.playing_label = kind.label().to_string();
        self.shared.logger.write(off, "TEST", &format!("Mainkan {}", kind.label()));
        match self.test_player.play(&path, cfg.volume, off) {
            Ok(()) => {
                self.shared.clear_error(ErrKind::Audio);
                self.browse_status = format!("Tes bunyi {} berhasil", kind.label());
            }
            Err(e) => {
                let label = kind.label();
                self.shared.report(
                    ErrKind::Audio,
                    Some(&format!("Tes bunyi {label} gagal")),
                    format!("tes bunyi {label}: {e}"),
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
                return;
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

        let mut visuals = if self.cfg.dark_mode {
            let mut v = egui::Visuals::dark();
            v.panel_fill = egui::Color32::from_rgb(24, 24, 27);
            v.window_fill = egui::Color32::from_rgb(24, 24, 27);
            v.override_text_color = Some(egui::Color32::from_rgb(235, 235, 240));
            v
        } else {
            let mut v = egui::Visuals::light();
            v.panel_fill = egui::Color32::from_rgb(245, 244, 240);
            v.window_fill = egui::Color32::from_rgb(245, 244, 240);
            v.override_text_color = Some(egui::Color32::from_rgb(28, 28, 30));
            v
        };
        visuals.widgets.noninteractive.fg_stroke.color = if self.cfg.dark_mode {
            egui::Color32::from_rgb(225, 225, 230)
        } else {
            egui::Color32::from_rgb(35, 35, 40)
        };
        ctx.set_visuals(visuals);

        egui::Panel::left("sidebar")
            .resizable(false)
            .default_size(150.0)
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
                if self.test_player.is_playing() {
                    ui.label(format!("Memutar: {}", if self.playing_label.is_empty() { "Audio" } else { &self.playing_label }));
                    ui.horizontal(|ui| {
                        if self.test_player.is_paused() {
                            if ui.button("Lanjutkan").clicked() {
                                self.test_player.resume();
                            }
                        } else if ui.button("Jeda").clicked() {
                            self.test_player.pause();
                        }
                        if ui.button("Berhenti").clicked() {
                            self.test_player.stop();
                        }
                    });
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(6.0);
                    let tema_lbl = if self.cfg.dark_mode { "Tema: Broken Black" } else { "Tema: Broken White" };
                    if ui.button(tema_lbl).clicked() {
                        self.cfg.dark_mode = !self.cfg.dark_mode;
                    }
                    let has_err = !view.err_system.is_empty()
                        || !view.err_audio.is_empty()
                        || !view.err_fetch.is_empty();
                    if !has_err {
                        ui.label(egui::RichText::new("● Status: Normal").small().color(egui::Color32::from_rgb(80, 180, 100)));
                    } else if ui.link(egui::RichText::new("● Ada Error (Lihat Log)").small().color(egui::Color32::from_rgb(230, 90, 90))).clicked() {
                        self.active_menu = MenuSection::Sistem;
                    }
                    ui.separator();
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if self.active_menu == MenuSection::JadwalSholat {
            // Header.
            ui.horizontal(|ui| {
                let kota = if shared_cfg.kota_nama.is_empty() {
                    "Belum dipilih".to_string()
                } else {
                    shared_cfg.kota_nama.clone()
                };
                ui.heading(format!("Miqat Adzan — {kota}"));
                ui.label(provider_label(&shared_cfg.kota_provider));
            });
            if !view.source_label.is_empty() {
                ui.label(format!("Sumber: {}", view.source_label));
            }
            if let Some(at) = &view.cache_at {
                let raw = at.strip_prefix("cache ").unwrap_or(at.as_str());
                let formatted_at = if raw.len() >= 10 {
                    if let Ok(nd) = chrono::NaiveDate::parse_from_str(&raw[..10], "%Y-%m-%d") {
                        format!("{}{}", nd.format("%d-%m-%Y"), &raw[10..])
                    } else {
                        at.clone()
                    }
                } else {
                    at.clone()
                };
                ui.label(format!("Cache diambil: {formatted_at}"));
            }
            if !view.status.is_empty() {
                ui.label(&view.status);
            }

            if shared_cfg.kota_id.trim().is_empty() {
                ui.group(|ui| {
                    ui.label(
                        egui::RichText::new(
                            "Pilih kota terlebih dahulu di Pengaturan — jadwal belum dimuat.",
                        )
                        .strong(),
                    );
                });
            }

            // Banner audio nada tes (kontingensi Langkah 8).
            if shared_cfg.audio.is_empty() {
                ui.group(|ui| {
                    ui.label(egui::RichText::new(
                        "Audio masih nada tes — Pilih berkas MP3 adzan Anda di bagian Audio",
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
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if let Some((k, jam, cd)) = self.next_prayer(today, &shared_cfg.timezone) {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("Waktu Sholat Berikutnya").small().weak());
                                ui.heading(format!("{} — {}", k.label(), jam));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.heading(egui::RichText::new(cd).strong());
                            });
                        });
                    } else {
                        ui.label("Berikutnya: — (hari ini selesai / jadwal kosong)");
                    }
                });
            }

            ui.separator();

            // Tabel hari ini.
            ui.label(egui::RichText::new("Jadwal hari ini").strong());
            let rows: Vec<(String, String, Option<PrayerKind>, bool)> = if let Some(today) = &view.today {
                let nxt = self.next_prayer(today, &shared_cfg.timezone).map(|(k, _, _)| k);
                today
                    .rows()
                    .into_iter()
                    .map(|(label, jam, pk)| {
                        let lewat = pk.map(|k| Some(k) != nxt).unwrap_or(false);
                        let jam2 = if jam.is_empty() { "—".to_string() } else { jam.to_string() };
                        (label.to_string(), jam2, pk, lewat)
                    })
                    .collect()
            } else {
                crate::schedule::DaySchedule::default()
                    .rows()
                    .into_iter()
                    .map(|(l, _, pk)| (l.to_string(), "—".to_string(), pk, false))
                    .collect()
            };
            let mut test_click: Option<PrayerKind> = None;
            egui::Grid::new("hari_ini")
                .striped(true)
                .show(ui, |ui| {
                    for (label, jam, pk, lewat) in &rows {
                        if *lewat {
                            ui.label(egui::RichText::new(label).weak());
                        } else {
                            ui.label(label);
                        }
                        ui.label(jam);
                        if let Some(k) = pk {
                            if ui.button("Mainkan").clicked() {
                                test_click = Some(*k);
                            }
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
            if let Some(k) = test_click {
                self.do_test(k);
            }

            ui.separator();

            // Audio per waktu.
            ui.label(egui::RichText::new("Audio per waktu").strong());
            let mut browse_click: Option<PrayerKind> = None;
            let mut test_click2: Option<PrayerKind> = None;
            for k in PrayerKind::ALL {
                let aktif = resolve_audio(&data_dir, &shared_cfg, k);
                let nama = aktif
                    .0
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "default.mp3 (bawaan)".to_string());
                let nama = if aktif.1 {
                    format!("{nama} (bawaan)")
                } else {
                    nama
                };
                ui.horizontal(|ui| {
                    ui.label(format!("{}:", k.label()));
                    ui.label(&nama);
                    if ui.button("Pilih Berkas…").clicked() {
                        browse_click = Some(k);
                    }
                    if ui.button("Mainkan").clicked() {
                        test_click2 = Some(k);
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
                                .hint_text("Contoh: Cipayung, Jakarta Timur"),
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
                            .max_height(110.0)
                            .show(ui, |ui| {
                                for c in &self.geo_results {
                                    if ui.button(format!("{} ({:.4}, {:.4})", c.name, c.lat, c.lng)).clicked() {
                                        picked_geo = Some(c.clone());
                                    }
                                }
                            });
                        if let Some(c) = picked_geo {
                            self.cfg.kota_provider = "aladhan".to_string();
                            self.cfg.kota_id = c.id.clone();
                            self.cfg.kota_nama = if c.slug.is_empty() { c.name.clone() } else { c.slug.clone() };
                            self.cfg.provinsi = c.province.clone();
                            self.cfg.kelurahan = self.geo_q.clone();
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
                    ui.horizontal(|ui| {
                        ui.label(format!("Volume: {}", self.cfg.volume));
                        ui.add(egui::Slider::new(&mut self.cfg.volume, 0..=100).text(""));
                    });
                    ui.checkbox(&mut self.cfg.force_host_audio, "Prioritaskan Audio di PC Host (saat Remote)");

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
                        }
                        let mut remove_idx: Option<usize> = None;
                        for (idx, ev) in self.cfg.custom_events.iter_mut().enumerate() {
                            ui.group(|ui| {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut ev.enabled, "");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut ev.title)
                                            .desired_width(160.0)
                                            .hint_text("Judul jadwal"),
                                    );
                                    ui.label("Jam:");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut ev.time)
                                            .desired_width(55.0)
                                            .hint_text("HH:MM"),
                                    );
                                    if ui.button("Hapus").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                });
                                ui.horizontal(|ui| {
                                    let mut s = ev.start_date.clone().unwrap_or_default();
                                    let mut e = ev.end_date.clone().unwrap_or_default();
                                    ui.label("Dari:");
                                    if ui.add(
                                        egui::TextEdit::singleline(&mut s)
                                            .desired_width(90.0)
                                            .hint_text("YYYY-MM-DD"),
                                    ).changed() {
                                        ev.start_date = if s.trim().is_empty() { None } else { Some(s) };
                                    }
                                    ui.label("Sampai:");
                                    if ui.add(
                                        egui::TextEdit::singleline(&mut e)
                                            .desired_width(90.0)
                                            .hint_text("YYYY-MM-DD"),
                                    ).changed() {
                                        ev.end_date = if e.trim().is_empty() { None } else { Some(e) };
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Audio:");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut ev.audio_path)
                                            .desired_width(220.0)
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
                            });
                        }
                        if let Some(idx) = remove_idx {
                            self.cfg.custom_events.remove(idx);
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
                                        Ok(()) => self.browse_status = format!("Backup tersimpan ke {}", p.display()),
                                        Err(e) => self.browse_status = format!("Backup gagal: {e}"),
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
                                            self.browse_status = "Pengaturan berhasil di-restore".to_string();
                                        }
                                        crate::config::LoadStatus::Missing => {
                                            self.browse_status = "File restore tidak ditemukan".to_string();
                                        }
                                        crate::config::LoadStatus::Corrupt(e) => {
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
                                    .and_then(|r| Ok(r.into_body().read_to_string()?))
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
                        ui.label("Log Terbaru (data/app.log):");
                        let log_path = data_dir.join("app.log");
                        let log_tail = std::fs::read_to_string(&log_path)
                            .map(|s| {
                                let lines: Vec<&str> = s.lines().collect();
                                let start = lines.len().saturating_sub(25);
                                lines[start..].join("\n")
                            })
                            .unwrap_or_else(|_| "(Belum ada log)".to_string());
                        egui::ScrollArea::vertical()
                            .id_salt("log_viewer")
                            .max_height(140.0)
                            .show(ui, |ui| {
                                ui.monospace(log_tail);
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
            ui.label(egui::RichText::new(format!(
                "Jadwal bulan ini{}",
                if view.month_label.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", view.month_label)
                }
            )).strong());
            let hari_ini = self.now_local(&shared_cfg.timezone).format("%Y-%m-%d").to_string();
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .id_salt("bulan_ini")
                .show(ui, |ui| {
                    egui::Grid::new("bulan_ini")
                        .striped(true)
                        .show(ui, |ui| {
                            for h in ["Tanggal", "Subuh", "Dzuhur", "Ashar", "Maghrib", "Isya"] {
                                ui.label(egui::RichText::new(h).strong());
                            }
                            ui.end_row();
                            if view.month.is_empty() {
                                ui.label("—");
                                for _ in 0..8 {
                                    ui.label("—");
                                }
                                ui.end_row();
                            } else {
                                let mut sorted_month: Vec<&crate::schedule::DaySchedule> = view.month.iter().collect();
                                sorted_month.sort_by_key(|d| if d.date >= hari_ini { 0 } else { 1 });
                                for d in sorted_month {
                                    let ini = d.date == hari_ini;
                                    let ddmmyyyy = chrono::NaiveDate::parse_from_str(&d.date, "%Y-%m-%d")
                                        .map(|nd| nd.format("%d-%m-%Y").to_string())
                                        .unwrap_or_else(|_| d.date.clone());
                                    let tgl = if ini {
                                        egui::RichText::new(ddmmyyyy).strong()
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
                                    ui.end_row();
                                }
                            }
                        });
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Muat Ulang Jadwal").clicked() {
                    let cfg2 = self.shared.lock().config.clone();
                    self.send_ensure(&cfg2, true);
                }
                let _ = default_audio_path(&data_dir);
                ui.label(&self.browse_status.clone());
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
}
