<p align="center">
  <img src="assets/vesper-banner.png" alt="Vesper - Native Desktop Shell untuk Windows 10 & 11" width="640" />
</p>

# Vesper

**Desktop shell ringan untuk Windows 10 & 11 yang ditulis penuh dengan Rust, Win32 API, Direct2D/DirectWrite, WinRT SMTC, dan WASAPI.**

Vesper menggabungkan **Dynamic Island**, **Floating Dock Modular**, **Menu Bar Atas + Quick Control Center**, **Spotlight Search (`Alt + Space`)**, **Desktop Glass Widgets**, **BatteryHub nirkabel**, **Color Picker Layar**, dan **Drag-and-Drop Clipboard Shelf** ke dalam satu executable mandiri (~3.3 MB) tanpa ketergantungan Python maupun WebView2.

---

## Fitur Utama

### 1. Dynamic Island Interaktif
- **3 Mode + Gesture Tarik:** Mode `Handle`, `Collapsed`, dan `Expanded` dengan animasi halus yang dapat ditarik ke bawah atau didorong ke atas dari seluruh permukaan kapsul (tetap responsif hingga transparansi `0%`).
- **Kontrol Media Universal & Lirik Sinkron:** Mendukung WinRT SMTC, foobar2000, Spotify, serta pemutar media di browser (YouTube Web / Chromium / Firefox) lengkap dengan cover album terverifikasi artis, running lyrics sinkron, klik baris lirik untuk seek, dan kalibrasi offset waktu lirik.
- **Drag-and-Drop Clipboard Shelf:** Tarik file, gambar, atau folder dari File Explorer langsung ke Dynamic Island atau Dock bawah untuk menyimpannya sementara. Item di dalam Shelf bisa diseret balik keluar (native OLE drag-and-drop) ke WhatsApp, Browser, Discord, atau Explorer, diklik untuk salin file (`Ctrl+V`), dibuka langsung, atau di-**Pin** agar tidak ikut terhapus saat dibersihkan.
- **Audio Hub 3-Tab & Pomodoro Timer:** Pengatur volume per-aplikasi (WASAPI Sound Mixer), pemilih perangkat Output/Input Mic, dan Focus Timer bawaan.
- **Auto-Hide Fullscreen:** Otomatis bersembunyi saat game atau video diputar fullscreen sejati.

### 2. Floating Dock Modular & Multi-Monitor
- **4 Gaya Tata Letak:** `Modular`, `Pills`, `Capsule`, dan `Bar` dengan efek gelombang hover, tooltip melayang, dan animasi auto-dodge saat jendela dimaksimalkan.
- **Aplikasi, Link Web & Running Apps:** Mendukung aplikasi `.exe`, aplikasi Microsoft Store (UWP/MSIX), link website kustom dengan badge warna khusus, serta strip aplikasi berjalan yang dapat di-scroll hingga 24 jendela.
- **Modul Terintegrasi:** Jam digital, mini media player, cuaca live, ring baterai/CPU, modul **BatteryHub** terpisah, tombol kunci widget, serta tombol matikan Vesper.
- **Multi-Monitor Follow Cursor & Opsi Timpa Taskbar:** Dock bisa berpindah otomatis mengikuti layar tempat kursor berada dan mendukung opsi menimpa Taskbar Windows dengan pemulihan otomatis saat Vesper ditutup.

### 3. Menu Bar Atas & Quick Control Center
- Bilah atas bergaya macOS dengan reservasi area kerja (`SHAppBarMessage`), judul & kontrol jendela aktif, overflow ikon System Tray yang bisa diklik kanan untuk buka/tutup aplikasi, serta tombol akses Spotlight dan Control Center.
- **Quick Panel yang Bisa Diatur Ulang:** Panel kontrol cepat dengan latar blur untuk Wi-Fi, Bluetooth, Media, kecerahan layar, volume, screenshot, color picker, dan BatteryHub yang ukuran serta urutan tile-nya bisa diubah langsung.

### 4. Desktop Glass Widgets & Sinkronisasi Kalender
- **9 Widget Melayang:** Jam Analog/Digital, Cuaca Open-Meteo, Monitor Sistem & Suhu (CPU/GPU/RAM), Media Mini Player, Baterai Laptop, **BatteryHub Perangkat Nirkabel** (mouse/headset/controller via Bluetooth PnP, XInput, dan dongle HID 2.4GHz), Kalender & Agenda To-Do, Favorites Launcher, serta Search Bar + Sapaan.
- **Sinkronisasi Kalender Eksternal (`.ics`):** Mendukung tautan `https://` / `webcal://` (Google Calendar, Outlook, Apple iCloud) maupun file `.ics` lokal, lengkap dengan warna tenggat To-Do otomatis dan daftar jadwal harian.
- **Tata Letak Responsif:** Mendukung drag-and-drop langsung dari Galeri Widget ke desktop, ubah ukuran bebas, Magnetic Snap, kustomisasi warna/gaya per-widget (`Liquid Glass` atau `Solid`), transparansi `0%-100%`, serta tetap menempel di desktop saat `Win + D`.

### 5. Control Center, Setup Wizard & Spotlight
- **Setup Wizard Pertama Kali:** Deteksi otomatis resolusi, DPI, dan posisi taskbar Windows untuk memilih preset tata letak tanpa tabrakan.
- **Control Center Native:** Pratinjau langsung sebelum menyimpan perubahan, Studio Warna HSL + Eyedropper layar (`#HEX`), pengelola aplikasi & link web, pengaturan kalender/cuaca/browser utama/pemutar musik, serta **Ekspor & Impor Template Profil (`.json`)** lintas PC.
- **Spotlight Search (`Alt + Space`):** Pencarian aplikasi terpasang, Launchpad grid, pencarian file Desktop/Documents/Downloads, riwayat Clipboard, kalkulator cepat, dan pencarian web.

---

## Cara Pemasangan

### Unduh Langsung (Disarankan)
Cocok untuk semua pengguna Windows 10 & 11 tanpa perlu memasang Rust atau runtime tambahan:

1. Buka halaman **[Rilis Terbaru (Releases)](https://github.com/Xaniero/Vesper/releases/latest)**.
2. Unduh **`vesper.exe`** (atau **`Vesper-vX.X.X-Portable.zip`**).
3. Pindahkan `vesper.exe` ke folder permanen (misalnya `Documents\Vesper\vesper.exe`), lalu jalankan dengan klik dua kali.
4. Jika muncul peringatan biru Windows SmartScreen (*"Windows protected your PC"*), klik **More info** lalu **Run anyway**.
5. Ikuti **Setup Wizard** singkat untuk memilih tema, posisi taskbar, dan tata letak widget.
6. Untuk menjalankan otomatis saat Windows menyala, buka **Control Center** -> **Taskbar & Dock** -> aktifkan **Autostart Windows**.

> **Catatan Smart App Control (Windows 11):** Karena `vesper.exe` adalah proyek open-source tanpa sertifikat *code-signing* berbayar, fitur Smart App Control Windows 11 dapat memblokir executable dari internet. Pengguna yang mengaktifkan Smart App Control dapat melakukan build mandiri langsung dari source code di bawah ini.

### Build dari Source (Rust)
Prasyarat: Rust toolchain (`stable-x86_64-pc-windows-msvc`) dan Visual Studio Build Tools (Desktop development with C++ + Windows 10/11 SDK).

```powershell
git clone https://github.com/Xaniero/Vesper.git
cd Vesper
cargo test
cargo build --release
```

Hasil kompilasi tersedia di `target\release\vesper.exe`.

---

## Struktur Proyek

```text
Vesper/
├── src/
│   ├── main.rs            # Entry point, event loop Win32, tray, hotkey, sinkronisasi layanan
│   ├── island.rs          # Dynamic Island, lirik sinkron, Clipboard Shelf, Pomodoro, Audio Hub
│   ├── dock.rs            # Floating Dock modular, hover wave, multi-monitor follow cursor
│   ├── menubar.rs         # Menu Bar atas, Quick Control Center, System Tray overflow
│   ├── widgets.rs         # 9 Desktop Glass Widgets & tata letak responsif
│   ├── settings_ui.rs     # Control Center native, Studio Warna, Galeri Widget, Ekspor/Impor
│   ├── onboarding.rs      # Setup Wizard pertama kali
│   ├── spotlight.rs       # Spotlight Search & Applications Grid (Alt+Space)
│   ├── color_picker.rs    # Eyedropper warna layar (#HEX / RGB / HSL)
│   ├── media.rs           # WinRT SMTC, foobar2000, WASAPI + fallback browser, LRCLIB/iTunes
│   ├── audio.rs           # WASAPI Sound Mixer per-aplikasi & pengalih perangkat audio
│   ├── peripherals.rs     # BatteryHub (Bluetooth PnP, XInput, dongle HID 2.4GHz)
│   ├── calendar_sync.rs   # Parser & sinkronisasi kalender eksternal (.ics / webcal / https)
│   ├── weather.rs         # Layanan cuaca & geocoding Open-Meteo
│   ├── config.rs          # Skema pengaturan JSON, tema, sanitasi
│   ├── render.rs          # Mesin grafis Direct2D/DirectWrite & layered surface
│   └── platform.rs        # Win32 helper, file drop, OLE drag-out, Taskbar guard, monitor sistem
├── assets/                # Ikon & banner brand Vesper
├── build.rs               # Kompilasi resource ikon & metadata versi Windows
├── vesper.rc              # Resource ikon & VERSIONINFO Windows
└── Cargo.toml             # Konfigurasi crate Rust
```

---

## Lisensi

Dirilis di bawah [Lisensi MIT](LICENSE).
