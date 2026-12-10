<div align="center">
  <a href="https://github.com/machfudn/miqat">
    <img src="assets/icon.png" alt="Miqat Adzan" width="128" height="128">
  </a>
  <h1>Miqat Adzan</h1>
  <p><strong>Aplikasi desktop Windows ringan untuk jadwal sholat, pengingat, dan pemutar adzan otomatis.</strong></p>
  <p>
    <a href="https://github.com/machfudn/miqat/releases/latest"><img src="https://img.shields.io/github/v/release/machfudn/miqat?label=Release&style=flat-square" alt="Latest Release"></a>
    <a href="https://github.com/machfudn/miqat/actions/workflows/build.yml"><img src="https://img.shields.io/github/actions/workflow/status/machfudn/miqat/build.yml?branch=main&label=Build&style=flat-square" alt="Build Status"></a>
    <a href="https://github.com/machfudn/miqat/issues"><img src="https://img.shields.io/github/issues/machfudn/miqat?style=flat-square" alt="Issues"></a>
  </p>
</div>

---

## Ikhtisar

**Miqat Adzan** adalah aplikasi desktop Windows (native, tidak pakai Electron) yang berjalan di *System Tray* untuk:

- Menampilkan **jadwal waktu sholat harian** akurat berdasarkan kota/lokasi Anda
- Memutar **audio adzan otomatis** saat waktu sholat tiba (Subuh, Dzuhur, Ashar, Maghrib, Isya)
- Memberikan **pengingat sebelum adzan** (Pre-Adzan) dengan notifikasi & audio
- Mendukung **jadwal khusus** kustom untuk kebutuhan pribadi
- Menyediakan **backup/restore** pengaturan dan **log aktivitas** terpisah (otomatis vs manual)

> [!NOTE]
> Miqat dirancang hemat sumber daya. Menutup jendela (**X**) hanya menyembunyikan ke **System Tray** — scheduler dan audio tetap berjalan di latar belakang.

---

## Ikon Aplikasi

Ikon Miqat — **kartu hitam membulat dengan bulan sabit & bintang putih** — dibuat secara *procedural* 32×32 di `src/main.rs::tray_icon_rgba()` (tanpa berkas gambar di aplikasi). Berkas `assets/icon.png` (256×256) di repo ini dihasilkan dari algoritma yang sama, agar README menampilkan ikon yang sama dengan ikon tray aplikasi.

---

## Fitur Utama

| Fitur | Deskripsi |
|-------|-----------|
| **Multi-Provider Jadwal** | MyQuran (Kemenag), eQuran.id, Zakiego, Aladhan M20, Sihat (Kemenag) |
| **Geocoding Otomatis** | Pencarian kota via Nominatim (OpenStreetMap) |
| **Cache Bulanan** | Jadwal disimpan lokal (`data/cache/`) — tetap jalan *offline* |
| **Audio Per-Waktu** | File terpisah: `subuh.mp3`, `dzuhur.mp3`, `ashar.mp3`, `maghrib.mp3`, `isya.mp3` |
| **Custom Audio** | Ganti audio bawaan dengan file sendiri via dialog |
| **Pre-Adzan** | Notifikasi + audio pengingat *N* menit sebelum sholat |
| **Jadwal Khusus** | Pengingat/audio kustom berdasarkan rentang tanggal, hari dalam seminggu, dan jam (`HH:MM`) |
| **Tema** | *Broken Black* (gelap) & *Broken White* (terang) |
| **Auto-Start Windows** | Registry `HKCU\...\Run` via toggle UI/menu tray, atau Task Scheduler via `pasang.bat` |
| **Backup/Restore** | Ekspor/impor `config.json` lengkap |
| **Log Terpisah** | `[ADZAN-OTOMATIS]` vs `[ADZAN-MANUAL]` + tombol hapus |

---

## Instalasi

### 1. Unduh Rilis Terbaru
Buka halaman **[Releases](https://github.com/machfudn/miqat/releases/latest)** → unduh `miqat-adzan-windows-x64.zip` → ekstrak ke folder pilihan (mis. `C:\MiqatAdzan`).

### 2. Jalankan Pertama Kali
- **Dengan jendela**: Double-click `miqat-adzan.exe`
- **Langsung ke tray (tanpa jendela)**: `miqat-adzan.exe --tray`

### 3. (Opsional) Auto-Start Saat Login Windows
Double-click **`pasang.bat`** di folder yang sama — akan membuat *Task Scheduler* entry `MiqatAdzan` dengan *Run on Logon*. Atau aktifkan via UI: **Menu → Audio & Pengingat → "Jalankan otomatis saat Windows login"**, atau centang **Auto Nyala (Windows)** di menu System Tray.

> [!TIP]
> `pasang.bat` harus dijalankan dari folder yang sama dengan `miqat-adzan.exe` (menggunakan `%~dp0` untuk path relatif).

---

## Konfigurasi Awal (Alur Kerja)

```mermaid
flowchart TD
    A[1. Buka Aplikasi] --> B[2. Pilih Menu Sumber Data &amp; API]
    B --> C[3. Pilih Provider API &amp; Cari Lokasi/Kota]
    C --> D[4. Atur Audio Adzan &amp; Pengingat]
    D --> E[5. Klik Simpan Perubahan]
    E --> F[6. Aplikasi Mengambil Jadwal &amp; Menyimpan Cache]
    F --> G[7. Scheduler Berjalan Otomatis di Latar Belakang]
    G --> H{Waktu Sholat / Pengingat Tiba?}
    H -- Ya --> I[Notifikasi Windows + Putar Audio Otomatis]
    H -- Belum --> G
    I --> J[Kontrol Mainkan / Jeda / Berhenti di UI atau System Tray]
```

1. **Sumber Data & API** → pilih provider (default: *MyQuran*) → cari & pilih kota
2. **Audio & Pengingat** → atur volume, pilih file audio per waktu sholat, set menit *Pre-Adzan*
3. **Simpan Perubahan** → aplikasi fetch jadwal & simpan cache bulanan
4. Selesai — scheduler jalan otomatis di background

---

## Penggunaan Harian

| Aksi | Cara |
|------|------|
| Buka jendela utama | Double-click ikon **System Tray** (bulan sabit + bintang) |
| Sembunyikan ke tray | Klik tombol **X** di jendela (bukan *Quit*) |
| Mainkan adzan manual | Tombol **▶** di samping waktu sholat / Sidebar / Menu Tray |
| Jeda / Lanjutkan | Tombol **⏸ / ▶** saat audio diputar |
| Berhenti audio | Tombol **■** di UI atau menu Tray → *Berhenti Audio* |
| Lihat log | Menu **Notifikasi & Log** (bagian *Log Aktivitas*) |
| Backup pengaturan | Menu **Notifikasi & Log** → *Backup* → simpan `.json` |
| Restore pengaturan | Menu **Notifikasi & Log** → *Restore* → pilih file `.json` |
| Keluar total | Menu Tray → **Keluar** (menghentikan scheduler & audio) |

---

## Teknologi

| Komponen | Teknologi |
|----------|-----------|
| **Bahasa** | Rust (Edition 2021) |
| **GUI** | `eframe` / `egui` (immediate mode) |
| **System Tray** | `tray-icon` (cross-platform, native Windows) |
| **HTTP Client** | `ureq` + `rustls` (TLS native, tanpa OpenSSL) |
| **Waktu & Zona** | `chrono` + `FixedOffset` (IANA zone IDs: Asia/Jakarta, Makassar, Jayapura) |
| **Serialisasi** | `serde` + `serde_json` |
| **File Dialog** | `rfd` (native Windows dialog) |
| **Audio** | Windows MCI (`winmm.dll`) + fallback `MediaPlayer` (COM) |
| **Build Profile** | `lto = "fat"`, `strip = true`, `opt-level = "s"` |

---

## Struktur Proyek

```
miqat/
├── src/
│   ├── main.rs        # Entry point, single-instance, tray, autostart, copy assets
│   ├── app.rs         # GUI (eframe/egui): sidebar, tabs, theme, config UI
│   ├── config.rs      # Config struct, defaults, atomic JSON load/save
│   ├── schedule.rs    # Providers (MyQuran, eQuran, Zakiego, Aladhan, Sihat), cache, geocoding
│   ├── scheduler.rs   # Background thread: eval jadwal, offset, pre-adzan, custom schedules
│   ├── audio.rs       # MCI player + MediaPlayer fallback, pre-flight check
│   └── log.rs         # Append-only log writer (data/app.log)
├── assets/
│   ├── audio/         # Built-in adzan MP3 (subuh, dzuhur, ashar, maghrib, isya)
│   ├── default-adzan.wav  # Fallback single file
│   └── icon.png       # Ikon Miqat 256×256 (dari `tray_icon_rgba()`), untuk README
├── tests/fixtures/    # JSON fixtures untuk unit test
├── .github/workflows/ # CI: build, test, package zip, release on tag
├── pasang.bat         # Auto-start installer (Task Scheduler)
├── Cargo.toml         # Manifest
└── README.md
```

> `data/` (config.json, cache, log, audio user) dibuat otomatis di sisi exe saat pertama jalan. Folder ini di-ignore git.

---

## Build dari Sumber

```bash
# Prasyarat: Rust toolchain stable (msvc target)
rustup default stable-x86_64-pc-windows-msvc

# Clone & build
git clone https://github.com/machfudn/miqat.git
cd miqat
cargo build --release

# Binary: target/release/miqat-adzan.exe
# Jalankan: ./target/release/miqat-adzan.exe
```

CI GitHub Actions otomatis build Windows, tes, package zip, dan buat Release saat push tag `v*`.

---


## Pembuat

Dikembangkan oleh **[machfudn](https://github.com/machfudn/miqat)**.