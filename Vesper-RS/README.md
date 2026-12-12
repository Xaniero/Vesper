# Vesper-RS (v2.0.0)

Native desktop shell untuk Windows 10 & 11 yang ditulis penuh dalam **Rust + Win32 + Direct2D/DirectWrite + WinRT SMTC + WASAPI** tanpa ketergantungan WebView2 maupun runtime Python.

## Fitur Utama

- **Floating Dock Modular**: 4 gaya tata letak (`Modular`, `Pills`, `Capsule`, `Bar`) dengan efek gelombang hover 100 FPS, floating glass tooltip, jam digital, mini media player, cuaca live, ring baterai/CPU, tombol kunci widget, serta timpa penuh Taskbar Windows (dengan pengaman pemulihan otomatis).
- **Menu Bar Atas**: Bilah menu kaca dengan reservasi area kerja resmi (`SHAppBarMessage`), judul aplikasi aktif dinamis, dropdown aksi jendela, akses cepat Spotlight, Aplikasi, Color Picker, dan Control Center.
- **Dynamic Island**: 3 state dengan animasi 100 FPS (`Handle`, `Collapsed`, `Expanded`) + gesture tarik atas/bawah, kontrol media SMTC & foobar2000, cover art terverifikasi artis, running lyrics sinkron & lirik polos scrollable, volume flyout menggantung ke bawah, Pomodoro timer, Clipboard Shelf, dan Audio Hub 3-tab (`Sound Mixer`, `Output`, `Input Mic`).
- **8 Desktop Glass Widgets**: Jam analog/digital, Cuaca Open-Meteo, Monitor Sistem (CPU/GPU/RAM + suhu), Media Mini, Baterai, Kalender & To-Do interaktif, Favorites, serta Search Bar + Greeting (draggable, resizable, magnetic snap, dan transparansi 0%-100%).
- **Spotlight Search & Applications Grid (`Alt + Space`)**: Pencarian aplikasi terpasang, Launchpad grid 5 kolom, pencarian file Desktop/Documents/Downloads, riwayat Clipboard, dan kalkulator cepat.
- **Color Picker Layar (`#HEX` / `RGB` / `HSL`)**: Eyedropper ambil warna piksel langsung dari layar, variasi 5 shade, riwayat warna, 1-klik salin, dan terapkan langsung sebagai warna aksen Vesper.
- **Control Center Native**: Pengaturan tema & transparansi kaca, pengelola aplikasi Dock/Favorites, editor To-Do, ekspor/impor profil JSON, dan autostart Windows.

## Build dari Source

Prasyarat: Rust toolchain (`stable-x86_64-pc-windows-msvc`) + Visual Studio Build Tools (C++ & Windows 10/11 SDK).

```powershell
cargo test
cargo build --release
```

Hasil kompilasi berupa 1 executable mandiri (~1.9 MB) di `target\release\vesper.exe`.
