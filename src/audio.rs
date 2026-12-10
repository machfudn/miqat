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

pub struct Player {
    pub logger: Arc<Logger>,
    active_alias: std::sync::Mutex<Option<String>>,
    paused: std::sync::atomic::AtomicBool,
}

impl Player {
    pub fn new(logger: Arc<Logger>) -> Self {
        Self {
            logger,
            active_alias: std::sync::Mutex::new(None),
            paused: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub fn is_playing(&self) -> bool {
        self.active_alias.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn pause(&self) {
        if let Ok(g) = self.active_alias.lock() {
            if let Some(alias) = g.as_deref() {
                let _ = mci(&format!("pause {alias}"));
                self.paused.store(true, Ordering::SeqCst);
            }
        }
    }

    pub fn resume(&self) {
        if let Ok(g) = self.active_alias.lock() {
            if let Some(alias) = g.as_deref() {
                let _ = mci(&format!("resume {alias}"));
                self.paused.store(false, Ordering::SeqCst);
            }
        }
    }

    pub fn stop(&self) {
        if let Ok(mut g) = self.active_alias.lock() {
            if let Some(alias) = g.take() {
                let _ = mci(&format!("stop {alias}"));
                let _ = mci(&format!("close {alias}"));
            }
        }
        self.paused.store(false, Ordering::SeqCst);
    }

    // Hasil: Ok(()) atau Err(pesan berisi kode MCI + perintah + path).
    pub fn play(&self, path: &Path, volume_pct: u8, offset_secs: i32) -> Result<(), String> {
        // Pre-flight check: pastikan file ada dan tidak 0 bytes.
        let meta = std::fs::metadata(path).map_err(|e| {
            format!("File audio tidak ditemukan ({}): {e}", path.display())
        })?;
        if meta.len() == 0 {
            return Err(format!("File audio kosong/corrupt (0 bytes): {}", path.display()));
        }

        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let alias = format!("mq{n}");
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let typ = if ext == "wav" { "waveaudio" } else { "mpegvideo" };
        let path_disp = path.display().to_string();

        let open_cmd = format!("open \"{}\" type {} alias {}", path_disp, typ, alias);
        // Lapis 1: coba open dengan type; jika gagal (mis. MCI 277), coba open auto-detect tanpa type.
        let (code, _) = mci(&open_cmd);
        let (code, _) = if code != 0 {
            let fallback_open = format!("open \"{}\" alias {}", path_disp, alias);
            mci(&fallback_open)
        } else {
            (code, String::new())
        };
        if code != 0 {
            // Lapis 2: fallback ke Windows MediaPlayer via PowerShell (CREATE_NO_WINDOW).
            self.logger.write(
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
            return match std::process::Command::new("powershell")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
            {
                Ok(_) => {
                    self.logger.write(
                        offset_secs,
                        "AUDIO",
                        &format!("mulai bunyi (fallback MediaPlayer) {path_disp}"),
                    );
                    Ok(())
                }
                Err(e) => Err(format!(
                    "MCI {code} & fallback MediaPlayer gagal (cek Service Audiosrv / perangkat audio): {e}"
                )),
            };
        }
        let _ = wide_path(path); // referensi helper path (dipakai jalur lain)

        let vol_cmd = format!("setaudio {} volume {}", alias, volume_pct as u32 * 10);
        let (code, _) = mci(&vol_cmd);
        if code != 0 {
            self.logger.write(
                offset_secs,
                "WARN",
                &format!("MCI {code} pada perintah '{vol_cmd}' (abaikan volume, lanjut putar)"),
            );
        }

        let play_cmd = format!("play {alias}");
        let (code, _) = mci(&play_cmd);
        if code != 0 {
            let _ = mci(&format!("close {alias}"));
            return Err(format!(
                "MCI {code} pada perintah '{play_cmd}' untuk {path_disp}"
            ));
        }

        self.stop();
        if let Ok(mut g) = self.active_alias.lock() {
            *g = Some(alias.clone());
        }
        self.paused.store(false, Ordering::SeqCst);

        self.logger.write(
            offset_secs,
            "AUDIO",
            &format!("mulai bunyi {path_disp} volume {volume_pct}"),
        );

        let logger = self.logger.clone();
        let alias2 = alias.clone();
        let path2 = path_disp.clone();
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let (code, text) = mci(&format!("status {alias2} mode"));
                if code != 0 {
                    if code != 263 {
                        logger.write(
                            offset_secs,
                            "ERROR",
                            &format!("status MCI gagal untuk {path2}: {code}"),
                        );
                    }
                    let _ = mci(&format!("close {alias2}"));
                    return;
                }
                if text.contains("stopped") {
                    let _ = mci(&format!("close {alias2}"));
                    logger.write(
                        offset_secs,
                        "AUDIO",
                        &format!(
                            "selesai {path2} setelah {} detik",
                            start.elapsed().as_secs()
                        ),
                    );
                    return;
                }
            }
        });
        Ok(())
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
