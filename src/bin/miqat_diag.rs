use chrono::Local;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Wrap},
    Terminal,
};
use std::{
    backtrace::Backtrace,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn mciSendStringW(cmd: *const u16, ret: *mut u16, ret_len: u32, hwnd: usize) -> u32;
    fn waveOutGetNumDevs() -> u32;
    fn waveOutGetDevCapsW(uDeviceID: usize, pwoc: *mut WaveOutCapsW, cbwoc: u32) -> u32;
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(nIndex: i32) -> i32;
}

const SM_REMOTESESSION: i32 = 0x1000;
const RDP_TCP_KEY: &str =
    r"HKLM\SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp";

#[repr(C)]
struct WaveOutCapsW {
    w_mid: u16,
    w_pid: u16,
    v_driver_version: u32,
    sz_pname: [u16; 32],
    dw_formats: u32,
    w_channels: u16,
    w_reserved1: u16,
    dw_support: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeStatus {
    Ok,
    Warn,
    Fail,
    Off,
}

impl ProbeStatus {
    fn label(self) -> &'static str {
        match self {
            ProbeStatus::Ok => " OK ",
            ProbeStatus::Warn => "WARN",
            ProbeStatus::Fail => "FAIL",
            ProbeStatus::Off => " OFF",
        }
    }

    fn color(self) -> Color {
        match self {
            ProbeStatus::Ok => Color::Green,
            ProbeStatus::Warn => Color::Yellow,
            ProbeStatus::Fail => Color::Red,
            ProbeStatus::Off => Color::DarkGray,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeKind {
    RdpSession,
    AudioDevices,
    AudioService,
    PowerSleep,
    RdpAudioRegistry,
    ConfigAndFiles,
    MiqatProcess,
    Autostart,
}

struct ProbeItem {
    kind: ProbeKind,
    name: &'static str,
    default_val: &'static str,
    enabled: bool,
    status: ProbeStatus,
    detail: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConfirmAction {
    None,
    TestAudio,
    SleepNever,
    TsconLock,
    ToggleRdpAudioRegistry,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BannerKind {
    Info,
    Success,
    Failed,
    Confirm,
}

struct AppState {
    probes: Vec<ProbeItem>,
    table_state: TableState,
    log_lines: Vec<String>,
    log_scroll: usize,
    follow_log: bool,
    status_banner: String,
    banner_kind: BannerKind,
    confirm: ConfirmAction,
    show_help: bool,
    data_dir: PathBuf,
    last_poll: Instant,
}

impl AppState {
    fn new() -> Self {
        let data_dir = resolve_data_dir();
        let probes = vec![
            ProbeItem {
                kind: ProbeKind::RdpSession,
                name: "RDP / Session",
                default_val: "Console",
                enabled: true,
                status: ProbeStatus::Off,
                detail: String::new(),
            },
            ProbeItem {
                kind: ProbeKind::AudioDevices,
                name: "Audio Output",
                default_val: "Speaker Fisik",
                enabled: true,
                status: ProbeStatus::Off,
                detail: String::new(),
            },
            ProbeItem {
                kind: ProbeKind::AudioService,
                name: "Windows Audio",
                default_val: "RUNNING",
                enabled: true,
                status: ProbeStatus::Off,
                detail: String::new(),
            },
            ProbeItem {
                kind: ProbeKind::PowerSleep,
                name: "Power / Sleep",
                default_val: "Never (0)",
                enabled: true,
                status: ProbeStatus::Off,
                detail: String::new(),
            },
            ProbeItem {
                kind: ProbeKind::RdpAudioRegistry,
                name: "RDP Audio Policy",
                default_val: "fDisableAudio=1",
                enabled: true,
                status: ProbeStatus::Off,
                detail: String::new(),
            },
            ProbeItem {
                kind: ProbeKind::ConfigAndFiles,
                name: "Config & Audio",
                default_val: "audio=true",
                enabled: true,
                status: ProbeStatus::Off,
                detail: String::new(),
            },
            ProbeItem {
                kind: ProbeKind::MiqatProcess,
                name: "Miqat Process",
                default_val: "Berjalan",
                enabled: true,
                status: ProbeStatus::Off,
                detail: String::new(),
            },
            ProbeItem {
                kind: ProbeKind::Autostart,
                name: "Autostart Key",
                default_val: "Terdaftar",
                enabled: true,
                status: ProbeStatus::Off,
                detail: String::new(),
            },
        ];

        let mut table_state = TableState::default();
        table_state.select(Some(0));

        let mut state = Self {
            probes,
            table_state,
            log_lines: Vec::new(),
            log_scroll: 0,
            follow_log: true,
            status_banner:
                "Monitor real-time aktif (1 detik). Tekan [h] untuk bantuan, [Space] untuk ON/OFF probe."
                    .to_string(),
            banner_kind: BannerKind::Info,
            confirm: ConfirmAction::None,
            show_help: false,
            data_dir,
            last_poll: Instant::now() - Duration::from_secs(10),
        };
        state.diag_log_action("INIT", true, "miqat-diag dimulai.");
        state.refresh_all();
        state
    }

    fn diag_log_action(&self, action: &str, ok: bool, msg: &str) {
        let _ = fs::create_dir_all(&self.data_dir);
        let path = self.data_dir.join("diag.log");
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
            let tag = if ok { "SUCCESS" } else { "FAILED" };
            let bt = Backtrace::force_capture();
            let _ = writeln!(f, "[{ts}] [DIAG] [{action}] [{tag}] {msg}");
            let _ = writeln!(f, "--- Backtrace ---\n{bt}");
        }
    }

    fn set_action_result(&mut self, action: &str, ok: bool, msg: String) {
        let prefix = if ok { "[SUCCESS]" } else { "[FAILED]" };
        self.status_banner = format!("{prefix} {msg}");
        self.banner_kind = if ok {
            BannerKind::Success
        } else {
            BannerKind::Failed
        };
        self.diag_log_action(action, ok, &msg);
        self.refresh_all();
    }

    fn refresh_all(&mut self) {
        for probe in &mut self.probes {
            if !probe.enabled {
                probe.status = ProbeStatus::Off;
                probe.detail = "Dinonaktifkan oleh user".to_string();
                continue;
            }
            let (st, detail) = match probe.kind {
                ProbeKind::RdpSession => check_rdp_session(),
                ProbeKind::AudioDevices => check_audio_devices(),
                ProbeKind::AudioService => check_audio_service(),
                ProbeKind::PowerSleep => check_power_sleep(),
                ProbeKind::RdpAudioRegistry => check_rdp_audio_registry(),
                ProbeKind::ConfigAndFiles => check_config_and_files(&self.data_dir),
                ProbeKind::MiqatProcess => check_miqat_process(),
                ProbeKind::Autostart => check_autostart(),
            };
            probe.status = st;
            probe.detail = detail;
        }
        self.load_logs();
        self.last_poll = Instant::now();
    }

    fn load_logs(&mut self) {
        let mut combined = Vec::new();
        for name in ["app.log", "diag.log"] {
            let p = self.data_dir.join(name);
            if let Ok(content) = fs::read_to_string(&p) {
                for line in content
                    .lines()
                    .rev()
                    .take(80)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                {
                    combined.push(format!("[{name}] {line}"));
                }
            }
        }
        if combined.is_empty() {
            combined.push(format!(
                "Belum ada log di {} (app.log / diag.log).",
                self.data_dir.display()
            ));
        }
        self.log_lines = combined;
        if self.follow_log {
            self.log_scroll = self.log_lines.len().saturating_sub(1);
        }
    }

    fn toggle_selected(&mut self) {
        if let Some(idx) = self.table_state.selected() {
            let Some(p) = self.probes.get_mut(idx) else {
                return;
            };
            p.enabled = !p.enabled;
            let state_str = if p.enabled { "ON" } else { "OFF" };
            let msg = format!("Probe '{}' diubah menjadi {state_str}.", p.name);
            self.set_action_result("TOGGLE_PROBE", true, msg);
        }
    }

    fn toggle_all(&mut self) {
        let any_off = self.probes.iter().any(|p| !p.enabled);
        for p in &mut self.probes {
            p.enabled = any_off;
        }
        let state_str = if any_off { "ON" } else { "OFF" };
        let msg = format!("Semua probe diubah menjadi {state_str}.");
        self.set_action_result("TOGGLE_ALL", true, msg);
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.probes.len();
        if len == 0 {
            return;
        }
        let cur = self.table_state.selected().unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(len as isize) as usize;
        self.table_state.select(Some(next));
    }
}

fn resolve_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("data");
            if candidate.exists() {
                return candidate;
            }
        }
    }
    PathBuf::from("data")
}

fn run_hidden(cmd: &str, args: &[&str]) -> io::Result<std::process::Output> {
    let mut c = Command::new(cmd);
    c.args(args);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c.output()
}

fn check_rdp_session() -> (ProbeStatus, String) {
    #[cfg(windows)]
    {
        let is_remote = unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 };
        let session_info = query_current_session_line();
        if is_remote {
            (
                ProbeStatus::Warn,
                format!("Sesi RDP aktif ({session_info}). Tekan [l] untuk tscon+Lock saat keluar."),
            )
        } else {
            (
                ProbeStatus::Ok,
                format!("Sesi Console lokal ({session_info})."),
            )
        }
    }
    #[cfg(not(windows))]
    {
        (ProbeStatus::Warn, "Bukan Windows".to_string())
    }
}

fn query_current_session_line() -> String {
    let username = std::env::var("USERNAME").unwrap_or_default();
    if let Ok(out) = run_hidden("query", &["user", &username]) {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines().skip(1) {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                return trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
            }
        }
    }
    "session tidak terbaca".to_string()
}

fn check_audio_devices() -> (ProbeStatus, String) {
    #[cfg(windows)]
    {
        let count = unsafe { waveOutGetNumDevs() };
        if count == 0 {
            return (
                ProbeStatus::Fail,
                "0 device output terdeteksi! Speaker tidak tersedia.".to_string(),
            );
        }
        let mut names = Vec::new();
        let mut has_physical = false;
        let mut only_hdmi = true;
        for idx in 0..count {
            let mut caps = unsafe { std::mem::zeroed::<WaveOutCapsW>() };
            let res = unsafe {
                waveOutGetDevCapsW(
                    idx as usize,
                    &mut caps as *mut WaveOutCapsW,
                    std::mem::size_of::<WaveOutCapsW>() as u32,
                )
            };
            if res == 0 {
                let end = caps
                    .sz_pname
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(caps.sz_pname.len());
                let name = String::from_utf16_lossy(&caps.sz_pname[..end]);
                let lower = name.to_ascii_lowercase();
                if !lower.contains("remote audio") {
                    has_physical = true;
                    if !lower.contains("hdmi") && !lower.contains("display") {
                        only_hdmi = false;
                    }
                }
                names.push(name);
            }
        }
        if !has_physical {
            (
                ProbeStatus::Fail,
                format!(
                    "Hanya Remote Audio ({}). Speaker fisik belum aktif.",
                    names.join(", ")
                ),
            )
        } else if only_hdmi {
            (
                ProbeStatus::Warn,
                format!(
                    "Device fisik hanya HDMI/Display ({}). Bisa mati saat layar standby.",
                    names.join(", ")
                ),
            )
        } else {
            (
                ProbeStatus::Ok,
                format!("{} device: {}", count, names.join(" | ")),
            )
        }
    }
    #[cfg(not(windows))]
    {
        (ProbeStatus::Warn, "Bukan Windows".to_string())
    }
}

fn check_audio_service() -> (ProbeStatus, String) {
    match run_hidden("sc", &["query", "Audiosrv"]) {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("RUNNING") {
                (ProbeStatus::Ok, "Service Audiosrv RUNNING.".to_string())
            } else {
                (
                    ProbeStatus::Fail,
                    "Service Audiosrv TIDAK RUNNING.".to_string(),
                )
            }
        }
        Err(e) => (ProbeStatus::Fail, format!("Gagal cek Audiosrv: {e}")),
    }
}

fn check_power_sleep() -> (ProbeStatus, String) {
    match run_hidden(
        "powercfg",
        &["/query", "SCHEME_CURRENT", "SUB_SLEEP", "STANDBYIDLE"],
    ) {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let ac_hex = text
                .lines()
                .find(|l| l.contains("Current AC Power Setting Index:"))
                .and_then(|l| l.split(':').nth(1))
                .map(|s| s.trim().to_string());
            if let Some(hex) = ac_hex {
                let secs = u32::from_str_radix(hex.trim_start_matches("0x"), 16).unwrap_or(1);
                if secs == 0 {
                    (ProbeStatus::Ok, "AC Sleep = Never (0 detik).".to_string())
                } else {
                    (
                        ProbeStatus::Warn,
                        format!("AC Sleep = {} menit. Tekan [p] untuk set Never.", secs / 60),
                    )
                }
            } else {
                (
                    ProbeStatus::Warn,
                    "Tidak dapat membaca indeks sleep AC.".to_string(),
                )
            }
        }
        Err(e) => (ProbeStatus::Fail, format!("Gagal cek powercfg: {e}")),
    }
}

fn read_rdp_audio_registry() -> Option<u32> {
    let out = run_hidden("reg", &["query", RDP_TCP_KEY, "/v", "fDisableAudio"]).ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.contains("fDisableAudio") {
            let last = line.split_whitespace().last()?;
            if let Some(hex) = last.strip_prefix("0x") {
                return u32::from_str_radix(hex, 16).ok();
            }
            return last.parse::<u32>().ok();
        }
    }
    None
}

fn check_rdp_audio_registry() -> (ProbeStatus, String) {
    match read_rdp_audio_registry() {
        Some(1) => (
            ProbeStatus::Ok,
            "fDisableAudio=1 (Remote Audio nonaktif, speaker fisik target dipakai).".to_string(),
        ),
        Some(v) => (
            ProbeStatus::Warn,
            format!("fDisableAudio={v} (Remote Audio aktif). Tekan [d] untuk nonaktifkan."),
        ),
        None => (
            ProbeStatus::Warn,
            "fDisableAudio belum diset (default Remote Audio aktif). Tekan [d] untuk set 1."
                .to_string(),
        ),
    }
}

fn check_config_and_files(data_dir: &Path) -> (ProbeStatus, String) {
    let cfg_path = data_dir.join("config.json");
    if !cfg_path.exists() {
        return (
            ProbeStatus::Warn,
            format!("config.json belum ada di {}.", data_dir.display()),
        );
    }
    let Ok(raw) = fs::read_to_string(&cfg_path) else {
        return (ProbeStatus::Fail, "Gagal membaca config.json.".to_string());
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return (
            ProbeStatus::Fail,
            "Format config.json tidak valid.".to_string(),
        );
    };
    let audio_enabled = val
        .get("audio_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let audio_dir = data_dir.join("audio");
    let mp3_count = fs::read_dir(&audio_dir)
        .map(|rd| rd.filter_map(|e| e.ok()).count())
        .unwrap_or(0);
    if !audio_enabled {
        (
            ProbeStatus::Warn,
            format!("audio_enabled = false di config.json ({mp3_count} file di data/audio)."),
        )
    } else if mp3_count == 0 {
        (
            ProbeStatus::Warn,
            "audio_enabled = true, tapi folder data/audio kosong.".to_string(),
        )
    } else {
        (
            ProbeStatus::Ok,
            format!("audio_enabled = true, {mp3_count} file audio tersedia."),
        )
    }
}

fn check_miqat_process() -> (ProbeStatus, String) {
    match run_hidden("tasklist", &["/FI", "IMAGENAME eq miqat-adzan.exe", "/NH"]) {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.to_ascii_lowercase().contains("miqat-adzan.exe") {
                (
                    ProbeStatus::Ok,
                    "miqat-adzan.exe sedang berjalan.".to_string(),
                )
            } else {
                (
                    ProbeStatus::Warn,
                    "miqat-adzan.exe tidak ditemukan di tasklist.".to_string(),
                )
            }
        }
        Err(e) => (ProbeStatus::Fail, format!("Gagal cek tasklist: {e}")),
    }
}

fn check_autostart() -> (ProbeStatus, String) {
    match run_hidden(
        "reg",
        &[
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "MiqatAdzan",
        ],
    ) {
        Ok(out) if out.status.success() => (
            ProbeStatus::Ok,
            "Registry Run\\MiqatAdzan terdaftar.".to_string(),
        ),
        _ => (
            ProbeStatus::Warn,
            "Registry Run\\MiqatAdzan tidak ditemukan.".to_string(),
        ),
    }
}

fn wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn test_play_audio(data_dir: &Path) -> (bool, String) {
    let audio_dir = data_dir.join("audio");
    let sample = fs::read_dir(&audio_dir).ok().and_then(|mut rd| {
        rd.find_map(|e| {
            let p = e.ok()?.path();
            if p.is_file() {
                Some(p)
            } else {
                None
            }
        })
    });
    let Some(path) = sample else {
        return (
            false,
            "Test Audio gagal: tidak ada file audio di data/audio.".to_string(),
        );
    };
    #[cfg(windows)]
    {
        let alias = "miqat_diag_test";
        let open_cmd = format!("open \"{}\" type mpegvideo alias {}", path.display(), alias);
        let mut buf = vec![0u16; 128];
        let code = unsafe { mciSendStringW(wide(&open_cmd).as_ptr(), buf.as_mut_ptr(), 128, 0) };
        if code != 0 {
            return (
                false,
                format!("MCI open gagal (kode {code}) untuk {}", path.display()),
            );
        }
        let play_cmd = format!("play {} from 0", alias);
        let pcode = unsafe { mciSendStringW(wide(&play_cmd).as_ptr(), buf.as_mut_ptr(), 128, 0) };
        std::thread::sleep(Duration::from_millis(1500));
        let close_cmd = format!("close {}", alias);
        unsafe { mciSendStringW(wide(&close_cmd).as_ptr(), buf.as_mut_ptr(), 128, 0) };
        if pcode == 0 {
            (
                true,
                format!("Test Audio berhasil (1.5s) pada {}", path.display()),
            )
        } else {
            (false, format!("MCI play gagal (kode {pcode})"))
        }
    }
    #[cfg(not(windows))]
    {
        (
            false,
            format!("Test Audio tidak didukung di non-Windows: {}", path.display()),
        )
    }
}

fn execute_tscon_lock() -> (bool, String) {
    let username = std::env::var("USERNAME").unwrap_or_default();
    let out = match run_hidden("query", &["user", &username]) {
        Ok(o) => o,
        Err(e) => return (false, format!("Gagal query user: {e}")),
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let session_id = text
        .lines()
        .skip(1)
        .filter_map(|line| {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 3 {
                cols.iter()
                    .find(|c| c.chars().all(|ch| ch.is_ascii_digit()))
                    .copied()
            } else {
                None
            }
        })
        .next();

    let Some(id) = session_id else {
        return (false, "Gagal menemukan Session ID untuk tscon.".to_string());
    };

    let windir = std::env::var("windir").unwrap_or_else(|_| r"C:\Windows".to_string());
    let tscon_path = format!(r"{windir}\System32\tscon.exe");
    match run_hidden(&tscon_path, &[id, "/dest:console"]) {
        Ok(res) if res.status.success() => {
            let _ = run_hidden("rundll32.exe", &["user32.dll,LockWorkStation"]);
            (
                true,
                format!("tscon {id} /dest:console + LockWorkStation berhasil dijalankan."),
            )
        }
        Ok(res) => (
            false,
            format!(
                "tscon gagal (exit {:?}): {}",
                res.status.code(),
                String::from_utf8_lossy(&res.stderr).trim()
            ),
        ),
        Err(e) => (false, format!("Gagal menjalankan tscon.exe: {e}")),
    }
}

fn execute_sleep_never() -> (bool, String) {
    match run_hidden("powercfg", &["/change", "standby-timeout-ac", "0"]) {
        Ok(res) if res.status.success() => (true, "AC Sleep berhasil diubah ke Never (0).".to_string()),
        Ok(res) => (
            false,
            format!(
                "powercfg gagal (exit {:?}): {}",
                res.status.code(),
                String::from_utf8_lossy(&res.stderr).trim()
            ),
        ),
        Err(e) => (false, format!("Gagal menjalankan powercfg: {e}")),
    }
}

fn execute_toggle_rdp_audio_registry() -> (bool, String) {
    let current = read_rdp_audio_registry().unwrap_or(0);
    let next = if current == 1 { "0" } else { "1" };
    match run_hidden(
        "reg",
        &[
            "add",
            RDP_TCP_KEY,
            "/v",
            "fDisableAudio",
            "/t",
            "REG_DWORD",
            "/d",
            next,
            "/f",
        ],
    ) {
        Ok(res) if res.status.success() => (
            true,
            format!("Registry fDisableAudio berhasil diubah ke {next} (efektif pada koneksi RDP baru)."),
        ),
        Ok(res) => (
            false,
            format!(
                "reg add gagal (exit {:?}): {}",
                res.status.code(),
                String::from_utf8_lossy(&res.stderr).trim()
            ),
        ),
        Err(e) => (false, format!("Gagal menjalankan reg add: {e}")),
    }
}

fn main() -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = AppState::new();

    loop {
        if app.last_poll.elapsed() >= Duration::from_secs(1) {
            app.refresh_all();
        }

        terminal.draw(|f| draw_ui(f, &mut app))?;

        if event::poll(Duration::from_millis(150))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }

                if app.show_help {
                    match key.code {
                        KeyCode::Char('h') | KeyCode::Esc | KeyCode::Char('q') => {
                            app.show_help = false;
                        }
                        _ => {}
                    }
                    continue;
                }

                if app.confirm != ConfirmAction::None {
                    match key.code {
                        KeyCode::Char('y') | KeyCode::Char('Y') => {
                            let (action_name, (ok, msg)) = match app.confirm {
                                ConfirmAction::TestAudio => ("TEST_AUDIO", test_play_audio(&app.data_dir)),
                                ConfirmAction::SleepNever => ("SLEEP_NEVER", execute_sleep_never()),
                                ConfirmAction::TsconLock => ("TSCON_LOCK", execute_tscon_lock()),
                                ConfirmAction::ToggleRdpAudioRegistry => {
                                    ("RDP_AUDIO_REG", execute_toggle_rdp_audio_registry())
                                }
                                ConfirmAction::None => ("NONE", (true, String::new())),
                            };
                            app.confirm = ConfirmAction::None;
                            app.set_action_result(action_name, ok, msg);
                        }
                        _ => {
                            app.confirm = ConfirmAction::None;
                            app.status_banner = "Aksi dibatalkan oleh user.".to_string();
                            app.banner_kind = BannerKind::Info;
                        }
                    }
                    continue;
                }

                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => break,
                    KeyCode::Char('h') => app.show_help = true,
                    KeyCode::Up | KeyCode::Char('k') => app.move_selection(-1),
                    KeyCode::Down | KeyCode::Char('j') => app.move_selection(1),
                    KeyCode::Char(' ') | KeyCode::Enter => app.toggle_selected(),
                    KeyCode::Char('a') => app.toggle_all(),
                    KeyCode::Char('r') => {
                        app.refresh_all();
                        app.status_banner = "Refresh manual selesai.".to_string();
                        app.banner_kind = BannerKind::Info;
                    }
                    KeyCode::Char('t') => {
                        app.confirm = ConfirmAction::TestAudio;
                        app.banner_kind = BannerKind::Confirm;
                        app.status_banner =
                            "Konfirmasi: Jalankan Test Audio via MCI sekarang? [y/N]".to_string();
                    }
                    KeyCode::Char('l') => {
                        app.confirm = ConfirmAction::TsconLock;
                        app.banner_kind = BannerKind::Confirm;
                        app.status_banner =
                            "Konfirmasi: Jalankan tscon /dest:console + LockWorkStation? [y/N]"
                                .to_string();
                    }
                    KeyCode::Char('p') => {
                        app.confirm = ConfirmAction::SleepNever;
                        app.banner_kind = BannerKind::Confirm;
                        app.status_banner =
                            "Konfirmasi: Ubah AC Sleep menjadi Never (powercfg)? [y/N]"
                                .to_string();
                    }
                    KeyCode::Char('d') => {
                        app.confirm = ConfirmAction::ToggleRdpAudioRegistry;
                        app.banner_kind = BannerKind::Confirm;
                        app.status_banner =
                            "Konfirmasi: Toggle Registry fDisableAudio (RDP-Tcp)? [y/N]"
                                .to_string();
                    }
                    KeyCode::PageUp => {
                        app.follow_log = false;
                        app.log_scroll = app.log_scroll.saturating_sub(5);
                    }
                    KeyCode::PageDown => {
                        app.log_scroll =
                            (app.log_scroll + 5).min(app.log_lines.len().saturating_sub(1));
                        if app.log_scroll + 1 >= app.log_lines.len() {
                            app.follow_log = true;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}

fn draw_ui(f: &mut ratatui::Frame, app: &mut AppState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(12),
            Constraint::Min(8),
            Constraint::Length(3),
        ])
        .split(f.area());

    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            " MIQAT DIAGNOSTICS TUI ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  [Space] ON/OFF  [a] Semua  [t] Test Audio  [p] Sleep=Never  [d] fDisableAudio  [l] tscon+Lock  [h] Bantuan  [q] Keluar"),
    ]))
    .block(Block::default().borders(Borders::ALL).title(" Kontrol "));
    f.render_widget(header, chunks[0]);

    let rows = app.probes.iter().map(|p| {
        let toggle = if p.enabled { "[ON ]" } else { "[OFF]" };
        let st_style = Style::default()
            .fg(p.status.color())
            .add_modifier(Modifier::BOLD);
        Row::new(vec![
            Cell::from(toggle),
            Cell::from(Span::styled(p.status.label(), st_style)),
            Cell::from(p.name),
            Cell::from(p.default_val),
            Cell::from(p.detail.as_str()),
        ])
    });

    let table = Table::new(
        rows,
        [
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Length(17),
            Constraint::Length(16),
            Constraint::Min(28),
        ],
    )
    .header(
        Row::new(["State", "Ind.", "Probe", "Default", "Detail"])
            .style(Style::default().add_modifier(Modifier::BOLD).fg(Color::Cyan)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Indikator Real-Time (1 detik) "),
    )
    .row_highlight_style(Style::default().bg(Color::DarkGray));

    f.render_stateful_widget(table, chunks[1], &mut app.table_state);

    let log_height = chunks[2].height.saturating_sub(2) as usize;
    let total = app.log_lines.len();
    let end = (app.log_scroll + 1).min(total);
    let start = end.saturating_sub(log_height.max(1));
    let visible_logs: Vec<Line> = app.log_lines[start..end]
        .iter()
        .map(|l| {
            let color = if l.contains("ERROR") || l.contains("FAILED") || l.contains("FAIL") {
                Color::Red
            } else if l.contains("SUCCESS") {
                Color::Green
            } else if l.contains("WARN") || l.contains("[DIAG]") {
                Color::Yellow
            } else {
                Color::Gray
            };
            Line::from(Span::styled(l.as_str(), Style::default().fg(color)))
        })
        .collect();

    let log_title = if app.follow_log {
        " Live Log (app.log + diag.log) [AUTO-FOLLOW] (PgUp/PgDn scroll) "
    } else {
        " Live Log (app.log + diag.log) [PAUSED] (PgUp/PgDn scroll) "
    };
    let logs = Paragraph::new(visible_logs)
        .block(Block::default().borders(Borders::ALL).title(log_title))
        .wrap(Wrap { trim: false });
    f.render_widget(logs, chunks[2]);

    let banner_color = match app.banner_kind {
        BannerKind::Success => Color::Green,
        BannerKind::Failed => Color::Red,
        BannerKind::Confirm => Color::Yellow,
        BannerKind::Info => Color::White,
    };
    let footer = Paragraph::new(app.status_banner.as_str())
        .style(Style::default().fg(banner_color))
        .block(Block::default().borders(Borders::ALL).title(" Status "));
    f.render_widget(footer, chunks[3]);

    if app.show_help {
        draw_help_overlay(f);
    }
}

fn draw_help_overlay(f: &mut ratatui::Frame) {
    let area = centered_rect(82, 82, f.area());
    f.render_widget(Clear, area);

    let help_text = vec![
        Line::from(Span::styled(
            "PANDUAN MIQAT DIAGNOSTICS TUI",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "1. Shortcut Tombol:",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from("  - Space / Enter : Aktifkan atau nonaktifkan probe yang dipilih (ON/OFF)."),
        Line::from("  - a             : Aktifkan atau nonaktifkan semua probe sekaligus."),
        Line::from("  - t             : Test Audio via MCI pada file di data/audio (konfirmasi y/N)."),
        Line::from("  - p             : Set AC Sleep = Never via powercfg (konfirmasi y/N)."),
        Line::from("  - d             : Toggle Registry fDisableAudio (1/0) pada RDP-Tcp (konfirmasi y/N)."),
        Line::from("  - l             : Jalankan tscon /dest:console + LockWorkStation (konfirmasi y/N)."),
        Line::from("  - r             : Refresh manual semua probe."),
        Line::from("  - PgUp / PgDn   : Scroll log app.log & diag.log."),
        Line::from("  - h / Esc       : Tutup jendela bantuan ini."),
        Line::from(""),
        Line::from(Span::styled(
            "2. Penjelasan Probe & Nilai Default:",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from("  - RDP / Session    : Memastikan sesi berjalan di Console lokal, bukan RDP."),
        Line::from("  - Audio Output     : Memastikan speaker fisik terdeteksi (bukan Remote Audio / HDMI saja)."),
        Line::from("  - Windows Audio    : Memastikan service Audiosrv berstatus RUNNING."),
        Line::from("  - Power / Sleep    : Memastikan AC Sleep = Never (0) agar scheduler tidak tertidur."),
        Line::from("  - RDP Audio Policy : fDisableAudio=1 menonaktifkan Remote Audio sehingga speaker fisik target tetap dipakai."),
        Line::from("  - Config & Audio   : Memeriksa config.json (audio_enabled=true) dan file di data/audio."),
        Line::from("  - Miqat Process    : Memeriksa apakah miqat-adzan.exe sedang berjalan."),
        Line::from("  - Autostart Key    : Memeriksa registry Run\\MiqatAdzan."),
        Line::from(""),
        Line::from(Span::styled(
            "3. Catatan Log & Backtrace:",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from("  - Setiap aksi dicatat ke data/diag.log beserta status [SUCCESS]/[FAILED] dan backtrace."),
    ];

    let popup = Paragraph::new(help_text)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Bantuan / Dokumentasi (Tekan [h] atau [Esc] untuk menutup) "),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(popup, area);
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
