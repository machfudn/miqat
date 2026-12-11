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

const SM_REMOTESESSION: i32 = 0x1000;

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

/// Mencari device output fisik pertama di PC Host (selain "Remote Audio").
fn find_host_wave_device() -> Option<(u32, String)> {
    let count = unsafe { waveOutGetNumDevs() };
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
            if !name.to_ascii_lowercase().contains("remote audio") {
                return Some((idx, name));
            }
        }
    }
    None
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

enum AudioCmd {
    Play {
        path: PathBuf,
        volume_pct: u8,
        offset_secs: i32,
        force_host_audio: bool,
        info: PlayingInfo,
        reply: std::sync::mpsc::Sender<Result<(), String>>,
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
            let mut active_path = String::new();
            let mut active_offset: i32 = 7 * 3600;
            let mut active_start = std::time::Instant::now();

            let stop_current = |alias_opt: &mut Option<String>,
                                logger_ref: &Logger,
                                info_ref: &std::sync::Mutex<Option<PlayingInfo>>,
                                playing_ref: &std::sync::atomic::AtomicBool,
                                paused_ref: &std::sync::atomic::AtomicBool,
                                offset_secs: i32| {
                if let Some(alias) = alias_opt.take() {
                    let _ = mci(&format!("stop {alias}"));
                    let _ = mci(&format!("close {alias}"));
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
                playing_ref.store(false, Ordering::SeqCst);
                paused_ref.store(false, Ordering::SeqCst);
                pos_t.store(0, Ordering::SeqCst);
                dur_t.store(0, Ordering::SeqCst);
            };

            loop {
                let cmd_res = if active_alias.is_some() {
                    rx.recv_timeout(std::time::Duration::from_millis(300))
                } else {
                    rx.recv().map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected)
                };

                match cmd_res {
                    Ok(AudioCmd::Play {
                        path,
                        volume_pct,
                        offset_secs,
                        force_host_audio,
                        info,
                        reply,
                    }) => {
                        if force_host_audio && is_remote_session() {
                            match find_host_wave_device() {
                                Some((idx, name)) => {
                                    logger_t.write(
                                        offset_secs,
                                        "AUDIO",
                                        &format!("Sesi RDP terdeteksi; menggunakan device fisik PC Host #{idx}: {name}"),
                                    );
                                }
                                None => {
                                    logger_t.write(
                                        offset_secs,
                                        "WARN",
                                        "Sesi RDP terdeteksi dan 'Prioritaskan Audio di PC Host' aktif, tetapi tidak ada device fisik PC Host yang terlihat (kemungkinan dialihkan oleh RDP). Fallback ke default device.",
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
                            &logger_t,
                            &info_t,
                            &playing_t,
                            &paused_t,
                            offset_secs,
                        );

                        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
                        let alias = format!("mq{n}");
                        let ext = path
                            .extension()
                            .map(|e| e.to_string_lossy().to_lowercase())
                            .unwrap_or_default();
                        let typ = if ext == "wav" { "waveaudio" } else { "mpegvideo" };
                        let path_disp = path.display().to_string();

                        let open_cmd = format!("open \"{}\" type {} alias {}", path_disp, typ, alias);
                        let (code, _) = mci(&open_cmd);
                        let (code, _) = if code != 0 {
                            let fallback_open = format!("open \"{}\" alias {}", path_disp, alias);
                            mci(&fallback_open)
                        } else {
                            (code, String::new())
                        };

                        if code != 0 {
                            logger_t.write(
                                offset_secs,
                                "WARN",
                                &format!("MCI {code} pada '{open_cmd}', mencoba fallback MediaPlayer untuk {path_disp}"),
                            );
                            let ps_path = path_disp.replace('\'', "''");
                            let vol_f = (volume_pct as f32 / 100.0).clamp(0.0, 1.0);
                            let script = format!(
                                "Add-Type -AssemblyName PresentationCore; $p = New-Object System.Windows.Media.MediaPlayer; $p.Volume = {vol_f}; $p.Open([Uri]::new('{ps_path}')); $p.Play(); Start-Sleep -Seconds 1; while ($p.Position -lt $p.NaturalDuration.TimeSpan) {{ Start-Sleep -Milliseconds 500 }}; $p.Close()"
                            );
                            use std::os::windows::process::CommandExt;
                            const CREATE_NO_WINDOW: u32 = 0x08000000;
                            let res = match std::process::Command::new("powershell")
                                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
                                .creation_flags(CREATE_NO_WINDOW)
                                .spawn()
                            {
                                Ok(_) => {
                                    logger_t.write(
                                        offset_secs,
                                        "AUDIO",
                                        &format!(
                                            "mulai bunyi {} ({}) (fallback MediaPlayer) {path_disp}",
                                            info.label,
                                            info.mode_str()
                                        ),
                                    );
                                    Ok(())
                                }
                                Err(e) => Err(format!(
                                    "MCI {code} & fallback MediaPlayer gagal (cek Service Audiosrv / perangkat audio): {e}"
                                )),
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

                        let vol_cmd = format!("setaudio {} volume {}", alias, volume_pct as u32 * 10);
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

                        logger_t.write(
                            offset_secs,
                            "AUDIO",
                            &format!(
                                "mulai bunyi {} ({}) {} volume {volume_pct}",
                                info.label,
                                info.mode_str(),
                                path_disp
                            ),
                        );
                        let _ = reply.send(Ok(()));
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
            false,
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
        force_host_audio: bool,
        info: PlayingInfo,
    ) -> Result<(), String> {
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        self.tx
            .send(AudioCmd::Play {
                path: path.to_path_buf(),
                volume_pct,
                offset_secs,
                force_host_audio,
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
