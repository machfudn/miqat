// Audio via FFI MCI winmm.dll. Tanpa crate audio.

use crate::config::{Config, PrayerKind};
use crate::log::Logger;
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

#[link(name = "winmm")]
extern "system" {
    fn mciSendStringW(cmd: *const u16, ret: *mut u16, ret_len: u32, hwnd: usize) -> u32;
    fn waveOutGetNumDevs() -> u32;
    fn waveOutGetDevCapsW(uDeviceID: usize, pwoc: *mut WaveOutCapsW, cbwoc: u32) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(nIndex: i32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn SetThreadExecutionState(es_flags: u32) -> u32;
}

const ES_CONTINUOUS: u32 = 0x8000_0000;
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

/// Mengatur pencegahan PC Sleep selama Miqat aktif.
pub fn apply_prevent_sleep(enabled: bool) -> bool {
    let flags = if enabled {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    unsafe { SetThreadExecutionState(flags) != 0 }
}

/// Membaca nilai AC standby/sleep timeout (detik) dari output `powercfg`.
pub fn parse_powercfg_ac_index(output: &str) -> Option<u32> {
    for line in output.lines() {
        if line.contains("Current AC Power Setting Index:") {
            let val = line.split(':').nth(1)?.trim();
            if let Some(hex) = val.strip_prefix("0x").or_else(|| val.strip_prefix("0X")) {
                return u32::from_str_radix(hex, 16).ok();
            }
            return val.parse::<u32>().ok();
        }
    }
    None
}

/// Mengecek timeout Sleep AC PC Windows (0 = Never).
pub fn query_sleep_timeout_secs() -> Option<u32> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("powercfg")
        .args(["/query", "SCHEME_CURRENT", "SUB_SLEEP", "STANDBYIDLE"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_powercfg_ac_index(&text)
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv_reserved: *mut std::ffi::c_void, dw_co_init: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const Guid,
        p_unk_outer: *mut std::ffi::c_void,
        dw_cls_context: u32,
        riid: *const Guid,
        ppv: *mut *mut std::ffi::c_void,
    ) -> i32;
}

const SM_REMOTESESSION: i32 = 0x1000;
const WAVE_MAPPER: usize = u32::MAX as usize;
const COINIT_MULTITHREADED: u32 = 0x0;
const CLSCTX_ALL: u32 = 0x17;
const E_RENDER: i32 = 0;
const E_CONSOLE: i32 = 0;
const S_OK: i32 = 0;
const S_FALSE: i32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
    data1: 0xBCDE0395,
    data2: 0xE52F,
    data3: 0x467C,
    data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};

const IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
    data1: 0xA95664D2,
    data2: 0x9614,
    data3: 0x4F35,
    data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};

const IID_IAUDIO_ENDPOINT_VOLUME: Guid = Guid {
    data1: 0x5CDF2C82,
    data2: 0x841E,
    data3: 0x4546,
    data4: [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
};

#[repr(C)]
struct ComObj {
    vtbl: *const *const std::ffi::c_void,
}

unsafe fn com_release(obj: *mut ComObj) {
    if !obj.is_null() {
        let release: unsafe extern "system" fn(*mut ComObj) -> u32 =
            std::mem::transmute(*(*obj).vtbl.add(2));
        let _ = release(obj);
    }
}

/// Membaca master volume (0..=100) dan status mute dari default render endpoint via CoreAudio COM.
fn probe_master_volume_and_mute() -> (Option<u8>, Option<bool>, Option<u32>) {
    unsafe {
        let hr_init = CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED);
        let should_uninit = hr_init == S_OK || hr_init == S_FALSE;
        let rpc_changed = hr_init == (0x80010106u32 as i32);
        if hr_init < 0 && !rpc_changed {
            return (None, None, Some(hr_init as u32));
        }

        let result = (|| -> Result<(u8, bool), i32> {
            let mut enum_raw: *mut std::ffi::c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_MM_DEVICE_ENUMERATOR,
                std::ptr::null_mut(),
                CLSCTX_ALL,
                &IID_IMM_DEVICE_ENUMERATOR,
                &mut enum_raw,
            );
            if hr < 0 || enum_raw.is_null() {
                return Err(hr);
            }
            let enumerator = enum_raw as *mut ComObj;

            let get_default: unsafe extern "system" fn(
                *mut ComObj,
                i32,
                i32,
                *mut *mut ComObj,
            ) -> i32 = std::mem::transmute(*(*enumerator).vtbl.add(4));
            let mut device: *mut ComObj = std::ptr::null_mut();
            let hr = get_default(enumerator, E_RENDER, E_CONSOLE, &mut device);
            com_release(enumerator);
            if hr < 0 || device.is_null() {
                return Err(hr);
            }

            let activate: unsafe extern "system" fn(
                *mut ComObj,
                *const Guid,
                u32,
                *mut std::ffi::c_void,
                *mut *mut std::ffi::c_void,
            ) -> i32 = std::mem::transmute(*(*device).vtbl.add(3));
            let mut vol_raw: *mut std::ffi::c_void = std::ptr::null_mut();
            let hr = activate(
                device,
                &IID_IAUDIO_ENDPOINT_VOLUME,
                CLSCTX_ALL,
                std::ptr::null_mut(),
                &mut vol_raw,
            );
            com_release(device);
            if hr < 0 || vol_raw.is_null() {
                return Err(hr);
            }
            let ep_vol = vol_raw as *mut ComObj;

            let get_scalar: unsafe extern "system" fn(*mut ComObj, *mut f32) -> i32 =
                std::mem::transmute(*(*ep_vol).vtbl.add(9));
            let mut scalar: f32 = 0.0;
            let hr_vol = get_scalar(ep_vol, &mut scalar);

            let get_mute: unsafe extern "system" fn(*mut ComObj, *mut i32) -> i32 =
                std::mem::transmute(*(*ep_vol).vtbl.add(15));
            let mut muted_raw: i32 = 0;
            let hr_mute = get_mute(ep_vol, &mut muted_raw);

            com_release(ep_vol);

            if hr_vol < 0 {
                return Err(hr_vol);
            }
            if hr_mute < 0 {
                return Err(hr_mute);
            }
            let pct = (scalar.clamp(0.0, 1.0) * 100.0).round() as u8;
            Ok((pct, muted_raw != 0))
        })();

        if should_uninit {
            CoUninitialize();
        }

        match result {
            Ok((pct, muted)) => (Some(pct), Some(muted), None),
            Err(hr) => (None, None, Some(hr as u32)),
        }
    }
}

/// Mengatur master volume (0..=100) dan status mute pada default render endpoint via CoreAudio COM.
fn set_master_volume_and_mute(volume_pct: u8, muted: bool) -> Result<(), u32> {
    unsafe {
        let hr_init = CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED);
        let should_uninit = hr_init == S_OK || hr_init == S_FALSE;
        let rpc_changed = hr_init == (0x80010106u32 as i32);
        if hr_init < 0 && !rpc_changed {
            return Err(hr_init as u32);
        }

        let result = (|| -> Result<(), i32> {
            let mut enum_raw: *mut std::ffi::c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_MM_DEVICE_ENUMERATOR,
                std::ptr::null_mut(),
                CLSCTX_ALL,
                &IID_IMM_DEVICE_ENUMERATOR,
                &mut enum_raw,
            );
            if hr < 0 || enum_raw.is_null() {
                return Err(hr);
            }
            let enumerator = enum_raw as *mut ComObj;

            let get_default: unsafe extern "system" fn(
                *mut ComObj,
                i32,
                i32,
                *mut *mut ComObj,
            ) -> i32 = std::mem::transmute(*(*enumerator).vtbl.add(4));
            let mut device: *mut ComObj = std::ptr::null_mut();
            let hr = get_default(enumerator, E_RENDER, E_CONSOLE, &mut device);
            com_release(enumerator);
            if hr < 0 || device.is_null() {
                return Err(hr);
            }

            let activate: unsafe extern "system" fn(
                *mut ComObj,
                *const Guid,
                u32,
                *mut std::ffi::c_void,
                *mut *mut std::ffi::c_void,
            ) -> i32 = std::mem::transmute(*(*device).vtbl.add(3));
            let mut vol_raw: *mut std::ffi::c_void = std::ptr::null_mut();
            let hr = activate(
                device,
                &IID_IAUDIO_ENDPOINT_VOLUME,
                CLSCTX_ALL,
                std::ptr::null_mut(),
                &mut vol_raw,
            );
            com_release(device);
            if hr < 0 || vol_raw.is_null() {
                return Err(hr);
            }
            let ep_vol = vol_raw as *mut ComObj;

            let set_scalar: unsafe extern "system" fn(*mut ComObj, f32, *const Guid) -> i32 =
                std::mem::transmute(*(*ep_vol).vtbl.add(7));
            let scalar = (volume_pct.min(100) as f32) / 100.0;
            let hr_vol = set_scalar(ep_vol, scalar, std::ptr::null());

            let set_mute: unsafe extern "system" fn(*mut ComObj, i32, *const Guid) -> i32 =
                std::mem::transmute(*(*ep_vol).vtbl.add(14));
            let hr_mute = set_mute(ep_vol, if muted { 1 } else { 0 }, std::ptr::null());

            com_release(ep_vol);

            if hr_vol < 0 {
                return Err(hr_vol);
            }
            if hr_mute < 0 {
                return Err(hr_mute);
            }
            Ok(())
        })();

        if should_uninit {
            CoUninitialize();
        }
        result.map_err(|hr| hr as u32)
    }
}

#[derive(Clone, Copy, Debug)]
struct SavedMasterState {
    volume_pct: u8,
    muted: bool,
}

fn needs_auto_unmute(ctx: &AudioContext, min_vol: u8) -> Option<(u8, u8)> {
    let cur_vol = ctx.master_volume_pct?;
    let cur_muted = ctx.master_muted?;
    let min_clamped = min_vol.min(100);
    if cur_muted || cur_vol < min_clamped {
        Some((cur_vol, cur_vol.max(min_clamped)))
    } else {
        None
    }
}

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

fn is_remote_session() -> bool {
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

fn wave_device_name(device_id: usize) -> Option<String> {
    let mut caps = unsafe { std::mem::zeroed::<WaveOutCapsW>() };
    let res = unsafe {
        waveOutGetDevCapsW(
            device_id,
            &mut caps as *mut WaveOutCapsW,
            std::mem::size_of::<WaveOutCapsW>() as u32,
        )
    };
    if res != 0 {
        return None;
    }
    let end = caps
        .sz_pname
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(caps.sz_pname.len());
    Some(String::from_utf16_lossy(&caps.sz_pname[..end]))
}

fn list_wave_devices() -> Vec<String> {
    let count = unsafe { waveOutGetNumDevs() };
    let mut out = Vec::new();
    for idx in 0..count {
        if let Some(name) = wave_device_name(idx as usize) {
            out.push(name);
        }
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct AudioContext {
    pub remote_session: bool,
    pub default_device: Option<String>,
    pub devices: Vec<String>,
    pub master_volume_pct: Option<u8>,
    pub master_muted: Option<bool>,
    pub com_error: Option<u32>,
}

pub fn probe_audio_context() -> AudioContext {
    AudioContext::probe()
}

impl AudioContext {
    pub fn probe() -> Self {
        let remote_session = is_remote_session();
        let default_device = wave_device_name(WAVE_MAPPER);
        let devices = list_wave_devices();
        let (master_volume_pct, master_muted, com_error) = probe_master_volume_and_mute();
        Self {
            remote_session,
            default_device,
            devices,
            master_volume_pct,
            master_muted,
            com_error,
        }
    }

    pub fn summary(&self) -> String {
        let sesi = if self.remote_session { "RDP" } else { "Console" };
        let default = self.default_device.as_deref().unwrap_or("<tidak ada>");
        let devices = if self.devices.is_empty() {
            "<kosong>".to_string()
        } else {
            self.devices.join(", ")
        };
        let master = match (self.master_volume_pct, self.master_muted) {
            (Some(v), Some(m)) => format!("{v}% ({})", if m { "MUTED" } else { "unmuted" }),
            _ => match self.com_error {
                Some(hr) => format!("n/a (hr=0x{hr:08X})"),
                None => "n/a".to_string(),
            },
        };
        format!("sesi={sesi} default=\"{default}\" devices=[{devices}] master={master}")
    }

    fn first_host_device(&self) -> Option<(usize, &str)> {
        self.devices
            .iter()
            .enumerate()
            .find(|(_, name)| !name.to_ascii_lowercase().contains("remote audio"))
            .map(|(i, s)| (i, s.as_str()))
    }
}

pub fn collect_silent_risk_warnings(ctx: &AudioContext, app_volume_pct: u8) -> Vec<String> {
    let mut warnings = Vec::new();
    if ctx.remote_session {
        warnings.push(
            "Sesi RDP aktif saat audio diputar; suara kemungkinan dialihkan ke Remote Audio kecuali kebijakan OS (fDisableAudio=1) atau tscon /dest:console aktif".to_string(),
        );
    }
    if ctx.devices.is_empty() {
        warnings.push("Tidak ada perangkat output waveOut yang terdeteksi di Windows".to_string());
    } else if ctx
        .default_device
        .as_deref()
        .map(|d| d.to_ascii_lowercase().contains("remote audio"))
        .unwrap_or(false)
    {
        warnings.push(
            "Default output device Windows adalah 'Remote Audio', sehingga speaker fisik PC Host tidak menerima suara".to_string(),
        );
    }
    if ctx.master_muted == Some(true) {
        warnings.push("Master volume Windows sedang MUTE".to_string());
    }
    if ctx.master_volume_pct == Some(0) {
        warnings.push("Master volume Windows bernilai 0%".to_string());
    }
    if app_volume_pct == 0 {
        warnings.push("Volume aplikasi Miqat bernilai 0%".to_string());
    }
    warnings
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn wide(s: &str) -> Vec<u16> {
    OsString::from(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

fn mci(cmd: &str) -> (u32, String) {
    let c = wide(cmd);
    let mut buf = vec![0u16; 128];
    let code = unsafe {
        mciSendStringW(
            c.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            0,
        )
    };
    let text = String::from_utf16_lossy(&buf)
        .trim_end_matches('\0')
        .to_string();
    (code, text)
}

#[derive(Clone, Debug)]
pub struct PlayingInfo {
    pub label: String,
    pub kind: Option<PrayerKind>,
    pub is_auto: bool,
}

impl PlayingInfo {
    pub fn mode_str(&self) -> &'static str {
        if self.is_auto { "Otomatis" } else { "Manual" }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PlayOptions {
    pub force_host_audio: bool,
    pub auto_unmute_min: Option<u8>,
}

fn mci_set_volume_cmd(alias: &str, volume_pct: u8) -> String {
    format!("setaudio {alias} volume to {}", (volume_pct.min(100) as u32) * 10)
}

fn should_use_mediaplayer_for_wav(ext: &str, volume_pct: u8) -> bool {
    ext == "wav" && volume_pct < 100
}

enum AudioCmd {
    Play {
        path: PathBuf,
        volume_pct: u8,
        offset_secs: i32,
        opts: PlayOptions,
        info: PlayingInfo,
        reply: std::sync::mpsc::Sender<Result<(), String>>,
    },
    SetVolume {
        volume_pct: u8,
    },
    Pause {
        offset_secs: i32,
    },
    Resume {
        offset_secs: i32,
    },
    Stop {
        offset_secs: i32,
    },
    Seek {
        pos_ms: u64,
    },
}

pub struct Player {
    pub logger: Arc<Logger>,
    tx: std::sync::mpsc::Sender<AudioCmd>,
    playing: Arc<std::sync::atomic::AtomicBool>,
    playing_info: Arc<std::sync::Mutex<Option<PlayingInfo>>>,
    paused: Arc<std::sync::atomic::AtomicBool>,
    position_ms: Arc<std::sync::atomic::AtomicU64>,
    duration_ms: Arc<std::sync::atomic::AtomicU64>,
}

impl Player {
    pub fn new(logger: Arc<Logger>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<AudioCmd>();
        let playing = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let playing_info = Arc::new(std::sync::Mutex::new(None::<PlayingInfo>));
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let position_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let duration_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));

        let logger_t = logger.clone();
        let playing_t = playing.clone();
        let info_t = playing_info.clone();
        let paused_t = paused.clone();
        let pos_t = position_ms.clone();
        let dur_t = duration_ms.clone();

        std::thread::spawn(move || {
            let mut active_alias: Option<String> = None;
            let mut active_child: Option<std::process::Child> = None;
            let mut active_path = String::new();
            let mut active_offset: i32 = 7 * 3600;
            let mut active_start = std::time::Instant::now();
            let mut saved_master: Option<SavedMasterState> = None;

            let restore_master = |saved_opt: &mut Option<SavedMasterState>,
                                  logger_ref: &Logger,
                                  offset_secs: i32| {
                if let Some(saved) = saved_opt.take() {
                    match set_master_volume_and_mute(saved.volume_pct, saved.muted) {
                        Ok(()) => logger_ref.write(
                            offset_secs,
                            "AUDIO",
                            &format!(
                                "Pulihkan master volume Windows ke {}% ({})",
                                saved.volume_pct,
                                if saved.muted { "MUTED" } else { "unmuted" }
                            ),
                        ),
                        Err(hr) => logger_ref.write(
                            offset_secs,
                            "WARN",
                            &format!("Gagal memulihkan master volume Windows (hr=0x{hr:08X})"),
                        ),
                    }
                }
            };

            let stop_current = |alias_opt: &mut Option<String>,
                                child_opt: &mut Option<std::process::Child>,
                                saved_opt: &mut Option<SavedMasterState>,
                                logger_ref: &Logger,
                                info_ref: &std::sync::Mutex<Option<PlayingInfo>>,
                                playing_ref: &std::sync::atomic::AtomicBool,
                                paused_ref: &std::sync::atomic::AtomicBool,
                                offset_secs: i32| {
                let mut stopped_any = false;
                if let Some(alias) = alias_opt.take() {
                    let _ = mci(&format!("stop {alias}"));
                    let _ = mci(&format!("close {alias}"));
                    stopped_any = true;
                }
                if let Some(mut child) = child_opt.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                    stopped_any = true;
                }
                if stopped_any {
                    if let Ok(mut g) = info_ref.lock() {
                        if let Some(info) = g.take() {
                            logger_ref.write(
                                offset_secs,
                                "AUDIO",
                                &format!("Berhenti {} ({})", info.label, info.mode_str()),
                            );
                        }
                    }
                }
                restore_master(saved_opt, logger_ref, offset_secs);
                playing_ref.store(false, Ordering::SeqCst);
                paused_ref.store(false, Ordering::SeqCst);
                pos_t.store(0, Ordering::SeqCst);
                dur_t.store(0, Ordering::SeqCst);
            };

            loop {
                let cmd_res = if active_alias.is_some() || active_child.is_some() {
                    rx.recv_timeout(std::time::Duration::from_millis(300))
                } else {
                    rx.recv().map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected)
                };

                match cmd_res {
                    Ok(AudioCmd::Play {
                        path,
                        volume_pct,
                        offset_secs,
                        opts,
                        info,
                        reply,
                    }) => {
                        let force_host_audio = opts.force_host_audio;
                        let mut audio_ctx = AudioContext::probe();
                        if force_host_audio && audio_ctx.remote_session {
                            match audio_ctx.first_host_device() {
                                Some((idx, name)) => {
                                    logger_t.write(
                                        offset_secs,
                                        "WARN",
                                        &format!(
                                            "Sesi RDP terdeteksi dan 'Prioritaskan Audio di PC Host' aktif: device fisik #{idx} '{name}' terlihat, tetapi MCI tetap memutar ke default audio endpoint Windows (routing fisik ditentukan kebijakan OS fDisableAudio=1 atau tscon /dest:console)"
                                        ),
                                    );
                                }
                                None => {
                                    logger_t.write(
                                        offset_secs,
                                        "WARN",
                                        "Sesi RDP terdeteksi dan 'Prioritaskan Audio di PC Host' aktif, tetapi tidak ada device fisik PC Host yang terlihat (kemungkinan dialihkan oleh RDP). MCI tetap memakai default device Windows.",
                                    );
                                }
                            }
                        }
                        let meta = match std::fs::metadata(&path) {
                            Ok(m) => m,
                            Err(e) => {
                                let _ = reply.send(Err(format!(
                                    "File audio tidak ditemukan ({}): {e}",
                                    path.display()
                                )));
                                continue;
                            }
                        };
                        if meta.len() == 0 {
                            let _ = reply.send(Err(format!(
                                "File audio kosong/corrupt (0 bytes): {}",
                                path.display()
                            )));
                            continue;
                        }

                        stop_current(
                            &mut active_alias,
                            &mut active_child,
                            &mut saved_master,
                            &logger_t,
                            &info_t,
                            &playing_t,
                            &paused_t,
                            offset_secs,
                        );

                        if let Some(min_vol) = opts.auto_unmute_min {
                            audio_ctx = AudioContext::probe();
                            if let Some((cur_vol, target_vol)) = needs_auto_unmute(&audio_ctx, min_vol) {
                                let cur_muted = audio_ctx.master_muted.unwrap_or(false);
                                match set_master_volume_and_mute(target_vol, false) {
                                    Ok(()) => {
                                        saved_master = Some(SavedMasterState {
                                            volume_pct: cur_vol,
                                            muted: cur_muted,
                                        });
                                        audio_ctx.master_volume_pct = Some(target_vol);
                                        audio_ctx.master_muted = Some(false);
                                        logger_t.write(
                                            offset_secs,
                                            "AUDIO",
                                            &format!(
                                                "Auto-unmute aktif: master Windows {cur_vol}% ({}) -> {target_vol}% (unmuted)",
                                                if cur_muted { "MUTED" } else { "unmuted" }
                                            ),
                                        );
                                    }
                                    Err(hr) => {
                                        logger_t.write(
                                            offset_secs,
                                            "WARN",
                                            &format!("Auto-unmute gagal mengatur master volume Windows (hr=0x{hr:08X})"),
                                        );
                                    }
                                }
                            }
                        }

                        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
                        let alias = format!("mq{n}");
                        let ext = path
                            .extension()
                            .map(|e| e.to_string_lossy().to_lowercase())
                            .unwrap_or_default();
                        let typ = if ext == "wav" { "waveaudio" } else { "mpegvideo" };
                        let path_disp = path.display().to_string();
                        let use_wav_mediaplayer = should_use_mediaplayer_for_wav(&ext, volume_pct);

                        let (code, open_cmd) = if use_wav_mediaplayer {
                            logger_t.write(
                                offset_secs,
                                "AUDIO",
                                &format!(
                                    "File .wav dengan volume {volume_pct}% (<100%): menggunakan MediaPlayer agar volume aktif (MCI waveaudio tidak mendukung setaudio)"
                                ),
                            );
                            (u32::MAX, String::new())
                        } else {
                            let open_cmd =
                                format!("open \"{}\" type {} alias {}", path_disp, typ, alias);
                            let (code, _) = mci(&open_cmd);
                            let (code, _) = if code != 0 {
                                let fallback_open =
                                    format!("open \"{}\" alias {}", path_disp, alias);
                                mci(&fallback_open)
                            } else {
                                (code, String::new())
                            };
                            (code, open_cmd)
                        };

                        if code != 0 {
                            if !use_wav_mediaplayer {
                                logger_t.write(
                                    offset_secs,
                                    "WARN",
                                    &format!("MCI {code} pada '{open_cmd}', mencoba fallback MediaPlayer untuk {path_disp}"),
                                );
                            }
                            let ps_path = path_disp.replace('\'', "''");
                            let vol_f = (volume_pct.min(100) as f32 / 100.0).clamp(0.0, 1.0);
                            let script = format!(
                                "Add-Type -AssemblyName PresentationCore; $p = New-Object System.Windows.Media.MediaPlayer; $p.Volume = {vol_f}; $p.Open([Uri]::new('{ps_path}')); $p.Play(); $w = 0; while (-not $p.NaturalDuration.HasTimeSpan -and $w -lt 10) {{ Start-Sleep -Milliseconds 200; $w++ }}; if ($p.NaturalDuration.HasTimeSpan) {{ while ($p.Position -lt $p.NaturalDuration.TimeSpan) {{ Start-Sleep -Milliseconds 500 }} }}; $p.Close()"
                            );
                            use std::os::windows::process::CommandExt;
                            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                            let res = match std::process::Command::new("powershell")
                                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
                                .creation_flags(CREATE_NO_WINDOW)
                                .spawn()
                            {
                                Ok(child) => {
                                    active_child = Some(child);
                                    active_path = path_disp.clone();
                                    active_offset = offset_secs;
                                    active_start = std::time::Instant::now();
                                    if let Ok(mut g) = info_t.lock() {
                                        *g = Some(info.clone());
                                    }
                                    playing_t.store(true, Ordering::SeqCst);
                                    paused_t.store(false, Ordering::SeqCst);
                                    let backend_lbl = if use_wav_mediaplayer {
                                        "MediaPlayer"
                                    } else {
                                        "fallback MediaPlayer"
                                    };
                                    logger_t.write(
                                        offset_secs,
                                        "AUDIO",
                                        &format!(
                                            "mulai bunyi {} ({}) ({backend_lbl}) {path_disp} volume {volume_pct} force_host={} {}",
                                            info.label,
                                            info.mode_str(),
                                            if force_host_audio { "ON" } else { "OFF" },
                                            audio_ctx.summary()
                                        ),
                                    );
                                    for warn in collect_silent_risk_warnings(&audio_ctx, volume_pct) {
                                        logger_t.write(offset_secs, "WARN", &warn);
                                    }
                                    Ok(())
                                }
                                Err(e) => {
                                    restore_master(&mut saved_master, &logger_t, offset_secs);
                                    if use_wav_mediaplayer {
                                        Err(format!(
                                            "MediaPlayer untuk .wav (volume {volume_pct}%) gagal dijalankan: {e}"
                                        ))
                                    } else {
                                        Err(format!(
                                            "MCI {code} & fallback MediaPlayer gagal (cek Service Audiosrv / perangkat audio): {e}"
                                        ))
                                    }
                                }
                            };
                            let _ = reply.send(res);
                            continue;
                        }

                        let _ = wide_path(&path);
                        let _ = mci(&format!("set {alias} time format milliseconds"));
                        let (lcode, ltext) = mci(&format!("status {alias} length"));
                        let total_ms = if lcode == 0 {
                            ltext.trim().parse::<u64>().unwrap_or(0)
                        } else {
                            0
                        };
                        dur_t.store(total_ms, Ordering::SeqCst);
                        pos_t.store(0, Ordering::SeqCst);

                        let vol_cmd = mci_set_volume_cmd(&alias, volume_pct);
                        let (vcode, _) = mci(&vol_cmd);
                        if vcode != 0 {
                            logger_t.write(
                                offset_secs,
                                "WARN",
                                &format!("MCI {vcode} pada perintah '{vol_cmd}' (abaikan volume, lanjut putar)"),
                            );
                        }

                        let play_cmd = format!("play {alias}");
                        let (pcode, _) = mci(&play_cmd);
                        if pcode != 0 {
                            let _ = mci(&format!("close {alias}"));
                            restore_master(&mut saved_master, &logger_t, offset_secs);
                            let _ = reply.send(Err(format!(
                                "MCI {pcode} pada perintah '{play_cmd}' untuk {path_disp}"
                            )));
                            continue;
                        }

                        active_alias = Some(alias);
                        active_path = path_disp.clone();
                        active_offset = offset_secs;
                        active_start = std::time::Instant::now();
                        if let Ok(mut g) = info_t.lock() {
                            *g = Some(info.clone());
                        }
                        playing_t.store(true, Ordering::SeqCst);
                        paused_t.store(false, Ordering::SeqCst);

                        let dur_secs = total_ms / 1000;
                        logger_t.write(
                            offset_secs,
                            "AUDIO",
                            &format!(
                                "mulai bunyi {} ({}) {} volume {volume_pct} durasi={dur_secs}s force_host={} {}",
                                info.label,
                                info.mode_str(),
                                path_disp,
                                if force_host_audio { "ON" } else { "OFF" },
                                audio_ctx.summary()
                            ),
                        );
                        for warn in collect_silent_risk_warnings(&audio_ctx, volume_pct) {
                            logger_t.write(offset_secs, "WARN", &warn);
                        }
                        let _ = reply.send(Ok(()));
                    }
                    Ok(AudioCmd::SetVolume { volume_pct }) => {
                        if let Some(alias) = active_alias.as_deref() {
                            let vol_cmd = mci_set_volume_cmd(alias, volume_pct);
                            let (vcode, _) = mci(&vol_cmd);
                            if vcode != 0 {
                                logger_t.write(
                                    active_offset,
                                    "WARN",
                                    &format!("MCI {vcode} pada perintah live '{vol_cmd}'"),
                                );
                            }
                        }
                    }
                    Ok(AudioCmd::Pause { offset_secs }) => {
                        if let Some(alias) = active_alias.as_deref() {
                            let _ = mci(&format!("pause {alias}"));
                            paused_t.store(true, Ordering::SeqCst);
                            if let Ok(g) = info_t.lock() {
                                if let Some(info) = g.as_ref() {
                                    logger_t.write(
                                        offset_secs,
                                        "AUDIO",
                                        &format!("Jeda {} ({})", info.label, info.mode_str()),
                                    );
                                }
                            }
                        }
                    }
                    Ok(AudioCmd::Resume { offset_secs }) => {
                        if let Some(alias) = active_alias.as_deref() {
                            let _ = mci(&format!("resume {alias}"));
                            paused_t.store(false, Ordering::SeqCst);
                            if let Ok(g) = info_t.lock() {
                                if let Some(info) = g.as_ref() {
                                    logger_t.write(
                                        offset_secs,
                                        "AUDIO",
                                        &format!("Lanjutkan {} ({})", info.label, info.mode_str()),
                                    );
                                }
                            }
                        }
                    }
                    Ok(AudioCmd::Stop { offset_secs }) => {
                        stop_current(
                            &mut active_alias,
                            &mut active_child,
                            &mut saved_master,
                            &logger_t,
                            &info_t,
                            &playing_t,
                            &paused_t,
                            offset_secs,
                        );
                    }
                    Ok(AudioCmd::Seek { pos_ms }) => {
                        if let Some(alias) = active_alias.as_deref() {
                            let dur = dur_t.load(Ordering::SeqCst);
                            let clamped = if dur > 0 { pos_ms.min(dur) } else { pos_ms };
                            let _ = mci(&format!("seek {alias} to {clamped}"));
                            if !paused_t.load(Ordering::SeqCst) {
                                let _ = mci(&format!("play {alias}"));
                            }
                            pos_t.store(clamped, Ordering::SeqCst);
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        let child_done = match active_child.as_mut() {
                            Some(child) => match child.try_wait() {
                                Ok(Some(_)) | Err(_) => true,
                                Ok(None) => false,
                            },
                            None => false,
                        };
                        if child_done {
                            active_child = None;
                            restore_master(&mut saved_master, &logger_t, active_offset);
                            playing_t.store(false, Ordering::SeqCst);
                            paused_t.store(false, Ordering::SeqCst);
                            pos_t.store(0, Ordering::SeqCst);
                            dur_t.store(0, Ordering::SeqCst);
                            if let Some(info) = info_t.lock().ok().and_then(|mut g| g.take()) {
                                logger_t.write(
                                    active_offset,
                                    "AUDIO",
                                    &format!(
                                        "selesai {} ({}) (fallback MediaPlayer) {} setelah {} detik",
                                        info.label,
                                        info.mode_str(),
                                        active_path,
                                        active_start.elapsed().as_secs()
                                    ),
                                );
                            }
                        }
                        if let Some(alias) = active_alias.as_deref() {
                            let (pcode, ptext) = mci(&format!("status {alias} position"));
                            if pcode == 0 {
                                if let Ok(p) = ptext.trim().parse::<u64>() {
                                    pos_t.store(p, Ordering::SeqCst);
                                }
                            }
                            let (code, text) = mci(&format!("status {alias} mode"));
                            if code != 0 || text.contains("stopped") {
                                let _ = mci(&format!("close {alias}"));
                                active_alias = None;
                                restore_master(&mut saved_master, &logger_t, active_offset);
                                playing_t.store(false, Ordering::SeqCst);
                                paused_t.store(false, Ordering::SeqCst);
                                pos_t.store(0, Ordering::SeqCst);
                                dur_t.store(0, Ordering::SeqCst);
                                let info_done = info_t.lock().ok().and_then(|mut g| g.take());
                                if code != 0 && code != 263 {
                                    let lbl = info_done
                                        .as_ref()
                                        .map(|i| i.label.as_str())
                                        .unwrap_or("Audio");
                                    logger_t.write(
                                        active_offset,
                                        "ERROR",
                                        &format!("status MCI gagal untuk {lbl} ({active_path}): {code}"),
                                    );
                                } else if text.contains("stopped") {
                                    if let Some(info) = info_done {
                                        logger_t.write(
                                            active_offset,
                                            "AUDIO",
                                            &format!(
                                                "selesai {} ({}) {} setelah {} detik",
                                                info.label,
                                                info.mode_str(),
                                                active_path,
                                                active_start.elapsed().as_secs()
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });

        Self {
            logger,
            tx,
            playing,
            playing_info,
            paused,
            position_ms,
            duration_ms,
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::SeqCst)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn position_ms(&self) -> u64 {
        self.position_ms.load(Ordering::SeqCst)
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_ms.load(Ordering::SeqCst)
    }

    pub fn seek(&self, pos_ms: u64) {
        let _ = self.tx.send(AudioCmd::Seek { pos_ms });
    }

    pub fn set_volume(&self, volume_pct: u8) {
        let _ = self.tx.send(AudioCmd::SetVolume { volume_pct });
    }

    pub fn playing_info(&self) -> Option<PlayingInfo> {
        self.playing_info.lock().ok().and_then(|g| g.clone())
    }

    pub fn pause(&self, offset_secs: i32) {
        let _ = self.tx.send(AudioCmd::Pause { offset_secs });
    }

    pub fn resume(&self, offset_secs: i32) {
        let _ = self.tx.send(AudioCmd::Resume { offset_secs });
    }

    pub fn stop(&self, offset_secs: i32) {
        let _ = self.tx.send(AudioCmd::Stop { offset_secs });
    }

    pub fn play(&self, path: &Path, volume_pct: u8, offset_secs: i32) -> Result<(), String> {
        self.play_with_info(
            path,
            volume_pct,
            offset_secs,
            PlayOptions::default(),
            PlayingInfo {
                label: "Audio".to_string(),
                kind: None,
                is_auto: false,
            },
        )
    }

    // Hasil: Ok(()) atau Err(pesan berisi kode MCI + perintah + path).
    pub fn play_with_info(
        &self,
        path: &Path,
        volume_pct: u8,
        offset_secs: i32,
        opts: PlayOptions,
        info: PlayingInfo,
    ) -> Result<(), String> {
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        self.tx
            .send(AudioCmd::Play {
                path: path.to_path_buf(),
                volume_pct,
                offset_secs,
                opts,
                info,
                reply: reply_tx,
            })
            .map_err(|e| format!("Audio thread tidak aktif: {e}"))?;
        reply_rx
            .recv()
            .map_err(|e| format!("Gagal menerima status audio: {e}"))?
    }
}

// (path, is_fallback)
pub fn resolve_audio(data_dir: &Path, cfg: &Config, kind: PrayerKind) -> (PathBuf, bool) {
    let audio_dir = data_dir.join("audio");
    if let Some(name) = cfg.audio.get(kind.key()) {
        // Hanya komponen nama berkas: anti path traversal.
        let file_name = Path::new(name)
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        if !file_name.is_empty() {
            let cand = audio_dir.join(&file_name);
            if cand.is_file() {
                return (cand, false);
            }
        }
    }
    let mp3 = audio_dir.join("default.mp3");
    if mp3.is_file() {
        return (mp3, true);
    }
    (audio_dir.join("default.wav"), true)
}

pub fn default_audio_path(data_dir: &Path) -> PathBuf {
    let audio_dir = data_dir.join("audio");
    let mp3 = audio_dir.join("default.mp3");
    if mp3.is_file() {
        mp3
    } else {
        audio_dir.join("default.wav")
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn peringatan_bisu_console_normal_kosong() {
        let ctx = AudioContext {
            remote_session: false,
            default_device: Some("Speakers (Realtek)".to_string()),
            devices: vec!["Speakers (Realtek)".to_string()],
            master_volume_pct: Some(80),
            master_muted: Some(false),
            com_error: None,
        };
        assert!(collect_silent_risk_warnings(&ctx, 100).is_empty());
    }

    #[test]
    fn peringatan_bisu_mendeteksi_semua_kondisi_berisiko() {
        let ctx = AudioContext {
            remote_session: true,
            default_device: Some("Remote Audio".to_string()),
            devices: vec!["Remote Audio".to_string()],
            master_volume_pct: Some(0),
            master_muted: Some(true),
            com_error: None,
        };
        let warns = collect_silent_risk_warnings(&ctx, 0);
        assert!(warns.iter().any(|w| w.contains("RDP")), "{warns:?}");
        assert!(warns.iter().any(|w| w.contains("Remote Audio")), "{warns:?}");
        assert!(warns.iter().any(|w| w.contains("MUTE")), "{warns:?}");
        assert!(warns.iter().any(|w| w.contains("Master volume Windows bernilai 0%")), "{warns:?}");
        assert!(warns.iter().any(|w| w.contains("Volume aplikasi Miqat bernilai 0%")), "{warns:?}");
    }

    #[test]
    fn peringatan_bisu_mendeteksi_device_kosong() {
        let ctx = AudioContext {
            remote_session: false,
            default_device: None,
            devices: vec![],
            master_volume_pct: Some(50),
            master_muted: Some(false),
            com_error: None,
        };
        let warns = collect_silent_risk_warnings(&ctx, 50);
        assert!(warns.iter().any(|w| w.contains("Tidak ada perangkat output")), "{warns:?}");
    }

    #[test]
    fn needs_auto_unmute_logika() {
        let ok_ctx = AudioContext {
            master_volume_pct: Some(75),
            master_muted: Some(false),
            ..Default::default()
        };
        assert_eq!(needs_auto_unmute(&ok_ctx, 60), None);

        let muted_ctx = AudioContext {
            master_volume_pct: Some(80),
            master_muted: Some(true),
            ..Default::default()
        };
        assert_eq!(needs_auto_unmute(&muted_ctx, 60), Some((80, 80)));

        let low_ctx = AudioContext {
            master_volume_pct: Some(25),
            master_muted: Some(false),
            ..Default::default()
        };
        assert_eq!(needs_auto_unmute(&low_ctx, 60), Some((25, 60)));
    }

    #[test]
    fn parse_powercfg_ac_index_hex() {
        let sample = "\
  Power Setting GUID: 29f6c1db-86da-48c5-9fdb-f2b67b1f44da  (Sleep after)
    Current AC Power Setting Index: 0x00000708
    Current DC Power Setting Index: 0x00000384
";
        assert_eq!(parse_powercfg_ac_index(sample), Some(1800));
        assert_eq!(
            parse_powercfg_ac_index("    Current AC Power Setting Index: 0x00000000\n"),
            Some(0)
        );
        assert_eq!(parse_powercfg_ac_index("tanpa data"), None);
    }

    #[test]
    fn mci_set_volume_syntax_dan_wav_fallback() {
        assert_eq!(mci_set_volume_cmd("mq1", 80), "setaudio mq1 volume to 800");
        assert_eq!(mci_set_volume_cmd("mq2", 0), "setaudio mq2 volume to 0");
        assert_eq!(mci_set_volume_cmd("mq3", 150), "setaudio mq3 volume to 1000");

        assert!(should_use_mediaplayer_for_wav("wav", 50));
        assert!(!should_use_mediaplayer_for_wav("wav", 100));
        assert!(!should_use_mediaplayer_for_wav("mp3", 50));
    }
}
