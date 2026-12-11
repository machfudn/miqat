#![windows_subsystem = "windows"]
// Miqat Adzan — aplikasi adzan otomatis native Windows (Rust, satu .exe, tanpa web).

mod app;
mod audio;
mod config;
mod log;
mod schedule;
mod scheduler;

use config::{Config, LoadStatus};
use log::Logger;
use schedule::{City, DaySchedule, FetchCmd};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use tray_icon::menu::{Menu, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use chrono::Datelike as _;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrKind {
    Fetch,
    Audio,
    System,
}

#[derive(Clone, Default)]
pub struct ViewState {
    pub today: Option<DaySchedule>,
    pub month: Vec<DaySchedule>,
    pub month_label: String,
    pub source_label: String,
    pub cache_at: Option<String>,
    pub status: String,
    pub err_fetch: String,
    pub err_audio: String,
    pub err_system: String,
    pub attention: bool,
}

#[derive(Clone, Default)]
pub struct SearchState {
    pub gen: u64,
    pub provider: String,
    pub results: Vec<City>,
    pub message: String,
}

pub struct SharedInner {
    pub config: Config,
    pub exe_dir: PathBuf,
    pub view: ViewState,
    pub autostart: Option<bool>,
    pub search: SearchState,
    pub fired: HashSet<String>,
    pub skipped: HashSet<String>,
    pub ctx: Option<eframe::egui::Context>,
}

pub struct Shared {
    pub logger: Arc<Logger>,
    pub player: Arc<audio::Player>,
    inner: Mutex<SharedInner>,
}

fn potong(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect()
    }
}

impl Shared {
    pub fn new(logger: Arc<Logger>, inner: SharedInner) -> Self {
        let player = Arc::new(audio::Player::new(logger.clone()));
        Self {
            logger,
            player,
            inner: Mutex::new(inner),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, SharedInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    // Selalu tercatat ke log; bila ui ada, tampil di banner + attention (taskbar/tooltip).
    pub fn report(&self, source: ErrKind, ui: Option<&str>, msg: String) {
        let (offset, tag) = {
            let g = self.lock();
            let tag = match source {
                ErrKind::Fetch => "FETCH",
                ErrKind::Audio => "AUDIO",
                ErrKind::System => "ERROR",
            };
            (g.config.offset_secs(), tag)
        };
        self.logger.write(offset, tag, &msg);
        if let Some(text) = ui {
            let mut g = self.lock();
            let t = potong(text, 160);
            match source {
                ErrKind::Fetch => g.view.err_fetch = t,
                ErrKind::Audio => g.view.err_audio = t,
                ErrKind::System => g.view.err_system = t,
            }
            g.view.attention = true;
        }
    }

    pub fn clear_error(&self, source: ErrKind) {
        let mut g = self.lock();
        match source {
            ErrKind::Fetch => g.view.err_fetch.clear(),
            ErrKind::Audio => g.view.err_audio.clear(),
            ErrKind::System => g.view.err_system.clear(),
        }
    }
}

// ---------- autostart (schtasks per-user ONLOGON) ----------

pub const TASK_NAME: &str = "MiqatAdzan";

pub fn autostart_args(exe: &Path, enable: bool) -> Vec<String> {
    if enable {
        vec![
            "/Create".to_string(),
            "/TN".to_string(),
            TASK_NAME.to_string(),
            "/TR".to_string(),
            format!("\"{}\" --tray", exe.display()),
            "/SC".to_string(),
            "ONLOGON".to_string(),
            "/RL".to_string(),
            "LIMITED".to_string(),
            "/F".to_string(),
        ]
    } else {
        vec![
            "/Delete".to_string(),
            "/TN".to_string(),
            TASK_NAME.to_string(),
            "/F".to_string(),
        ]
    }
}

const RUN_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

pub fn set_autostart_task(exe: &Path, enable: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let mut cmd = std::process::Command::new("reg");
    cmd.creation_flags(CREATE_NO_WINDOW);
    if enable {
        let val = format!("\"{}\" --tray", exe.display());
        cmd.args(["add", RUN_REG_KEY, "/v", TASK_NAME, "/t", "REG_SZ", "/d", &val, "/f"]);
    } else {
        cmd.args(["delete", RUN_REG_KEY, "/v", TASK_NAME, "/f"]);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("gagal menjalankan reg: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = stderr.lines().next().unwrap_or("").trim();
        Err(format!("reg keluar dengan kode {:?}: {}", out.status.code(), first))
    }
}

pub fn autostart_task_exists() -> Option<bool> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let out = std::process::Command::new("reg")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["query", RUN_REG_KEY, "/v", TASK_NAME])
        .output()
        .ok()?;
    Some(out.status.success())
}

pub fn send_notification(title: &str, body: &str) {
    let t = title.replace('\'', "''");
    let b = body.replace('\'', "''");
    std::thread::spawn(move || {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $n = New-Object System.Windows.Forms.NotifyIcon; $n.Icon = [System.Drawing.SystemIcons]::Information; $n.Visible = $true; $n.ShowBalloonTip(5000, '{t}', '{b}', [System.Windows.Forms.ToolTipIcon]::Info); Start-Sleep -Seconds 6; $n.Dispose()"
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    });
}

// ---------- single instance ----------

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attr: *mut std::ffi::c_void, owner: i32, name: *const u16) -> *mut std::ffi::c_void;
    fn GetLastError() -> u32;
}

fn single_instance_handle() -> Option<*mut std::ffi::c_void> {
    let name: Vec<u16> = "Local\\MiqatAdzanSingleInstance"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let h = unsafe { CreateMutexW(std::ptr::null_mut(), 1, name.as_ptr()) };
    if h.is_null() {
        return None;
    }
    let err = unsafe { GetLastError() };
    if err == 183 {
        // ERROR_ALREADY_EXISTS
        return None;
    }
    Some(h)
}

// ---------- tray ----------

fn tray_icon_rgba() -> Vec<u8> {
    // Card hitam membulat + bulan sabit & bintang putih (32x32 RGBA).
    let mut px = vec![0u8; 32 * 32 * 4];
    for y in 0..32i32 {
        for x in 0..32i32 {
            // Rounded square card (margin 1px, radius 6px).
            let in_card = if !(1..=30).contains(&x) || !(1..=30).contains(&y) {
                false
            } else {
                let cx = x.clamp(7, 24);
                let cy = y.clamp(7, 24);
                (x - cx).pow(2) + (y - cy).pow(2) <= 6 * 6
            };
            if !in_card {
                continue;
            }
            let in_moon = (x - 14).pow(2) + (y - 16).pow(2) <= 9 * 9
                && (x - 18).pow(2) + (y - 13).pow(2) > 7 * 7;
            let dx = (x - 22).abs();
            let dy = (y - 11).abs();
            let in_star = (dx <= 3 && dy == 0) || (dy <= 3 && dx == 0) || (dx <= 1 && dy <= 1);
            let i = ((y * 32 + x) * 4) as usize;
            if in_moon || in_star {
                px[i] = 255;
                px[i + 1] = 255;
                px[i + 2] = 255;
                px[i + 3] = 255;
            } else {
                px[i] = 18;
                px[i + 1] = 18;
                px[i + 2] = 20;
                px[i + 3] = 255;
            }
        }
    }
    px
}

pub fn build_tray() -> Result<(TrayIcon, tray_icon::menu::CheckMenuItem), String> {
    use tray_icon::menu::{CheckMenuItem, PredefinedMenuItem};
    let menu = Menu::new();
    let item_show = MenuItem::with_id("show", "Tampilkan", true, None);
    let item_jadwal = MenuItem::with_id("menu_jadwal", "Jadwal Sholat", true, None);
    let item_khusus = MenuItem::with_id("menu_khusus", "Jadwal Khusus", true, None);
    let item_sumber = MenuItem::with_id("menu_sumber", "Sumber Data & API", true, None);
    let item_audio = MenuItem::with_id("menu_audio", "Audio & Pengingat", true, None);
    let item_sistem = MenuItem::with_id("menu_sistem", "Notifikasi & Log", true, None);
    let item_pause = MenuItem::with_id("tray_pause", "Jeda / Lanjutkan Audio", true, None);
    let item_stop = MenuItem::with_id("tray_stop", "Berhenti Audio", true, None);
    let auto_on = autostart_task_exists().unwrap_or(false);
    let item_autostart = CheckMenuItem::with_id("autostart", "Auto Nyala (Windows)", true, auto_on, None);
    let item_restart = MenuItem::with_id("restart", "Restart Aplikasi", true, None);
    let item_quit = MenuItem::with_id("quit", "Keluar", true, None);

    for item in [
        &item_show as &dyn tray_icon::menu::IsMenuItem,
        &PredefinedMenuItem::separator(),
        &item_pause,
        &item_stop,
        &PredefinedMenuItem::separator(),
        &item_jadwal,
        &item_khusus,
        &item_sumber,
        &item_audio,
        &item_sistem,
        &PredefinedMenuItem::separator(),
        &item_autostart,
        &item_restart,
        &PredefinedMenuItem::separator(),
        &item_quit,
    ] {
        menu.append(item)
            .map_err(|e| format!("menu tray gagal: {e}"))?;
    }
    let icon = Icon::from_rgba(tray_icon_rgba(), 32, 32)
        .map_err(|e| format!("ikon tray gagal: {e}"))?;
    let tray = TrayIconBuilder::new()
        .with_id("miqat-tray")
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_tooltip("Miqat Adzan")
        .build()
        .map_err(|e| format!("ikon tray gagal dibuat: {e}"))?;
    Ok((tray, item_autostart))
}

fn main() {
    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("miqat-adzan.exe"));
    let exe_dir = exe_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let data_dir = exe_dir.join("data");
    // Salin audio bawaan dari assets/audio/ ke data/audio/ bila belum ada.
    let assets_audio = exe_dir.join("assets").join("audio");
    if assets_audio.is_dir() {
        let data_audio = data_dir.join("audio");
        let _ = std::fs::create_dir_all(&data_audio);
        if let Ok(entries) = std::fs::read_dir(&assets_audio) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.is_file() {
                    if let Some(name) = p.file_name() {
                        let dst = data_audio.join(name);
                        if !dst.exists() {
                            let _ = std::fs::copy(&p, &dst);
                        }
                    }
                }
            }
        }
    }
    let audio_dir = data_dir.join("audio");
    let cache_dir = data_dir.join("cache");
    for d in [&data_dir, &audio_dir, &cache_dir] {
        let _ = std::fs::create_dir_all(d);
    }

    // Logger (gagal -> disabled + pesan untuk banner awal).
    let log_path = data_dir.join("app.log");
    let (logger, log_err): (Arc<Logger>, Option<String>) = match Logger::open(&log_path) {
        Ok(l) => (Arc::new(l), None),
        Err(e) => (
            Arc::new(Logger::disabled()),
            Some(format!("Tidak bisa membuka log: {e}")),
        ),
    };

    let panic_logger = logger.clone();
    std::panic::set_hook(Box::new(move |info| {
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic tanpa pesan".to_string()
        };
        let loc = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "lokasi tidak diketahui".to_string());
        panic_logger.write(7 * 3600, "PANIC", &format!("{msg} (di {loc})"));
    }));

    let start_tray_arg = std::env::args().any(|a| a == "--tray");

    // Single instance.
    let _mutex = match single_instance_handle() {
        Some(h) => h,
        None => {
            logger.write(
                7 * 3600,
                "ERROR",
                "instance lain sudah berjalan — instance kedua keluar",
            );
            return;
        }
    };
    let _keep = _mutex;

    // Config.
    let config_path = data_dir.join("config.json");
    let (mut cfg, load_status) = Config::load(&config_path);
    cfg.normalize();
    let off = cfg.offset_secs();
    let cfg_status_msg = match &load_status {
        LoadStatus::Loaded => "config dimuat dari config.json".to_string(),
        LoadStatus::Missing => "config.json belum ada — memakai default".to_string(),
        LoadStatus::Corrupt(e) => format!("config.json rusak ({e}) — memakai default"),
    };
    logger.write(off, "STARTUP", &format!("exe: {}", exe_path.display()));
    logger.write(
        off,
        "STARTUP",
        &format!(
            "mode --tray: {}",
            if start_tray_arg { "ya" } else { "tidak" }
        ),
    );
    logger.write(off, "STARTUP", &cfg_status_msg);
    logger.write(
        off,
        "STARTUP",
        &format!(
            "kota terpilih: {}",
            if cfg.kota_nama.is_empty() {
                "(belum dipilih)"
            } else {
                cfg.kota_nama.as_str()
            }
        ),
    );

    // Audio bawaan: ekstrak sekali bila belum ada default.mp3/default.wav.
    let def_mp3 = audio_dir.join("default.mp3");
    let def_wav = audio_dir.join("default.wav");
    if !def_mp3.is_file() && !def_wav.is_file() {
        let bytes: &[u8] = include_bytes!("../assets/default-adzan.wav");
        match std::fs::write(&def_wav, bytes) {
            Ok(()) => logger.write(
                off,
                "STARTUP",
                "audio bawaan nada tes diekstrak ke data/audio/default.wav",
            ),
            Err(e) => logger.write(
                off,
                "ERROR",
                &format!("gagal mengekstrak audio bawaan: {e}"),
            ),
        }
    }

    // Autostart: cek task, self-heal path bila ada.
    let autostart_state: Option<bool>;
    let mut autostart_report: Option<String> = None;
    match autostart_task_exists() {
        Some(v) => {
            autostart_state = Some(v);
            logger.write(
                off,
                "STARTUP",
                &format!("query autostart: {}", if v { "ada" } else { "tidak ada" }),
            );
            if v {
                match set_autostart_task(&exe_path, true) {
                    Ok(()) => logger.write(
                        off,
                        "STARTUP",
                        "autostart self-heal OK (path exe terkini + --tray)",
                    ),
                    Err(e) => {
                        autostart_report = Some(format!(
                            "Autostart tetap ada tetapi gagal diperbarui: {e}"
                        ));
                    }
                }
            }
        }
        None => {
            autostart_state = Some(false);
            autostart_report = Some("Tidak bisa memeriksa autostart".to_string());
            logger.write(off, "ERROR", "gagal menjalankan schtasks untuk cek autostart");
        }
    }

    let shared = Arc::new(Shared::new(
        logger.clone(),
        SharedInner {
            config: cfg.clone(),
            exe_dir: exe_dir.clone(),
            view: ViewState::default(),
            autostart: autostart_state,
            search: SearchState::default(),
            fired: HashSet::new(),
            skipped: HashSet::new(),
            ctx: None,
        },
    ));

    if let Some(e) = &log_err {
        let mut g = shared.lock();
        g.view.err_system = potong(e, 160);
        g.view.attention = true;
    }
    if let Some(msg) = autostart_report {
        shared.report(ErrKind::System, Some(&msg.clone()), msg);
    }
    if let LoadStatus::Corrupt(reason) = &load_status {
        shared.report(
            ErrKind::System,
            Some("config.json rusak — memakai pengaturan default"),
            format!("config.json rusak, memakai default: {reason}"),
        );
    }

    // Thread fetch-worker + scheduler.
    let (fetch_tx, fetch_rx) = mpsc::channel::<FetchCmd>();
    {
        let sh = shared.clone();
        std::thread::spawn(move || schedule::run_worker(fetch_rx, &sh));
    }
    {
        let sh = shared.clone();
        let tx = fetch_tx.clone();
        std::thread::spawn(move || scheduler::run(&sh, tx));
    }

    // Jadwal bulan ini + depan di awal (bila kota terpilih).
    if !cfg.kota_id.trim().is_empty() || (cfg.kota_provider == "aladhan" && (cfg.lat != 0.0 || cfg.lng != 0.0)) {
        let now_local = chrono::Utc::now().with_timezone(&config::fixed_offset(&cfg.timezone));
        let (y, m) = (now_local.year(), now_local.month());
        let _ = fetch_tx.send(FetchCmd::EnsureMonth {
            cfg: cfg.clone(),
            y,
            m,
            force: false,
        });
        let (ny, nm) = schedule::next_month(y, m);
        let _ = fetch_tx.send(FetchCmd::EnsureMonth {
            cfg: cfg.clone(),
            y: ny,
            m: nm,
            force: false,
        });
    }

    // Tray di main thread sebelum GUI.
    let mut tray: Option<TrayIcon> = None;
    let mut tray_autostart: Option<tray_icon::menu::CheckMenuItem> = None;
    match build_tray() {
        Ok((t, a)) => {
            logger.write(off, "STARTUP", "ikon tray OK");
            tray = Some(t);
            tray_autostart = Some(a);
        }
        Err(e) => {
            logger.write(off, "ERROR", &format!("ikon tray gagal: {e}"));
            shared.report(
                ErrKind::System,
                Some("Ikon tray gagal dibuat — jendela tetap tampil"),
                e,
            );
        }
    }
    let log_disabled = !logger.enabled();
    let start_hidden = start_tray_arg && tray.is_some() && !log_disabled;
    if start_tray_arg && !start_hidden {
        logger.write(
            off,
            "ERROR",
            "--tray diminta tetapi tray/log tidak tersedia — jendela tetap tampil",
        );
    }

    let mut tray_opt = tray;
    let shared_c = shared.clone();
    let fetch_c = fetch_tx.clone();
    let exe_c = exe_path.clone();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([760.0, 640.0])
            .with_min_inner_size([560.0, 480.0])
            .with_visible(!start_hidden)
            .with_icon(std::sync::Arc::new(eframe::egui::IconData {
                rgba: tray_icon_rgba(),
                width: 32,
                height: 32,
            }))
            .with_title("Miqat Adzan"),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Miqat Adzan",
        options,
        Box::new(move |cc| {
            {
                let mut g = shared_c.lock();
                g.ctx = Some(cc.egui_ctx.clone());
            }
            Ok(Box::new(app::MiqatApp::new(
                shared_c.clone(),
                fetch_c.clone(),
                tray_opt.take(),
                tray_autostart.take(),
                exe_c.clone(),
                start_hidden,
            )))
        }),
    );
    if let Err(e) = result {
        logger.write(off, "ERROR", &format!("jendela gagal berjalan: {e}"));
    }
    let _ = _keep;
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn autostart_args_persis() {
        let exe = Path::new(r"C:\Miqat\miqat-adzan.exe");
        let on = autostart_args(exe, true);
        assert_eq!(
            on,
            vec![
                "/Create",
                "/TN",
                "MiqatAdzan",
                "/TR",
                "\"C:\\Miqat\\miqat-adzan.exe\" --tray",
                "/SC",
                "ONLOGON",
                "/RL",
                "LIMITED",
                "/F"
            ]
        );
        let off = autostart_args(exe, false);
        assert_eq!(off, vec!["/Delete", "/TN", "MiqatAdzan", "/F"]);
    }
}
