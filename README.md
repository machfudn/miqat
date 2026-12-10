# Miqat Adzan

Aplikasi adzan otomatis untuk Windows: satu berkas `miqat-adzan.exe` (native Rust, tanpa web, tanpa server). Membunyikan adzan Subuh, Dzuhur, Ashar, Maghrib, dan Isya tepat waktu dari jadwal Kemenag per kabupaten/kota. Tetap berjalan offline dari cache, tanpa operator.

## Pemasangan

1. Salin `miqat-adzan.exe` ke folder pilihan Anda (mis. `C:\Miqat\`).
2. Jalankan `miqat-adzan.exe`. Folder `data\` dibuat otomatis di samping exe.
3. Di jendela aplikasi: buka **Pengaturan**, pilih provider (bawaan: MyQuran v2), cari kota Anda, klik hasil, lalu **Simpan**. Tabel jadwal akan terisi.

> Aplikasi membaca/menulis folder `data\` di samping exe — jangan taruh exe di folder yang tidak bisa ditulis (mis. `C:\Program Files\` tanpa izin admin).

## Autostart & tray

- Centang **Jalankan otomatis saat Windows login** di Pengaturan (langsung berlaku, lewat Task Scheduler `MiqatAdzan`), atau jalankan `pasang.bat`.
- Klik **X** pada jendela: aplikasi bersembunyi ke tray (ikon bulan sabit) dan jadwal tetap berjalan. Double-click ikon tray untuk menampilkan lagi; menu tray **Keluar** untuk berhenti total.
- Matikan autostart: hilangkan centang di Pengaturan, atau manual:
  `schtasks /Delete /TN "MiqatAdzan" /F`
- Jalankan manual tersembunyi di tray: `miqat-adzan.exe --tray`.
- Hanya satu instance yang boleh berjalan; instance kedua langsung keluar.
- Pindah folder exe: aplikasi memperbaiki path autostart sendiri saat berikutnya jalan.

## Mengganti bunyi adzan

Di bagian **Audio per waktu**, klik **Pilih Berkas…** untuk tiap waktu shalat. Berkas disalin ke `data\audio\subuh.mp3` (atau `.wav`), `dzuhur.mp3`, `ashar.mp3`, `maghrib.mp3`, `isya.mp3` (maks 20 MB). Tombol **Tes** memutar bunyinya. Tanpa berkas pilihan, dipakai `data\audio\default.mp3` bila ada, selain itu audio bawaan nada tes — selama belum memilih berkas, muncul pengingat kuning "Audio masih nada tes".

Catatan: pemutaran memakai MCI bawaan Windows. MP3 dengan codec tak umum bisa gagal bunyi (pesan masuk banner + log, lalu dicoba sekali file default). Gunakan MP3 standar atau WAV bila gagal.

## Jadwal & cache

Provider jadwal (semua kecuali SIHAT, tanpa token): MyQuran v2, EQuran.id, ZAKIEGO, Aladhan (koordinat). SIHAT Kemenag hanya bila token diisi di Pengaturan (daftar di `sihat.kemenag.go.id/pengembang/ajukan`); tanpa token opsi SIHAT tidak muncul. Jadwal bulanan disimpan di `data\cache\` — saat offline aplikasi tetap memakai cache bulan berjalan. Bila semua provider gagal dan cache lama ada, dipakai cache bulan lalu (label sumber: "cache lalu").

## Bila ada masalah

Banner kuning di jendela menampilkan masalah terakhir; detail lengkap di `data\app.log`. Ikon tray berubah bertuliskan "Miqat Adzan - Ada masalah: ..." dan taskbar berkedip saat jendela tersembunyi.

Jam PC harus akurat: aktifkan **Set time automatically** di Settings > Time & language > Date & time (Windows). Adzan yang lewat lebih dari 120 detik sejak waktunya tidak dibunyikan susulan (dicatat `[SKIP]` di log) agar tidak bunyi mendadak berurutan.

## Privasi

Tidak ada server, tidak ada port terbuka, tidak ada telemetri. Aplikasi hanya menghubungi API jadwal publik saat memuat jadwal. Token SIHAT disimpan di `data\config.json` dan tidak pernah masuk log.
