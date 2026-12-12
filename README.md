<p align="center">
  <img src="assets/vesper-banner.png" alt="Vesper - Dynamic Island, Floating Dock & Liquid Glass Widgets untuk Windows" width="640" />
</p>

# Vesper

**Dynamic Island, Floating Dock, Menu Bar, Spotlight, dan Liquid Glass Widgets dalam satu aplikasi ringan untuk Windows 10 & 11.**

> **Baru — Vesper-RS v2.0 (Native Rust + Direct2D):**
> Versi native super ringan (~1.9 MB binary tunggal, zero WebView2/Python runtime) kini tersedia di folder [`Vesper-RS/`](Vesper-RS/README.md) dengan **Modular Floating Dock** (efek gelombang hover & tooltip), **Menu Bar Atas**, **Spotlight Search + Applications Grid (`Alt+Space`)**, **Color Picker Eyedropper**, **Control Center native**, **Dynamic Island 100 FPS**, dan **8 Desktop Glass Widgets**.

Vesper menggabungkan kontrol musik dan lirik sinkron, dock peluncur aplikasi melayang, monitor CPU/GPU/RAM, kalender To-Do, cuaca, dan utilitas layar cepat ke dalam satu tampilan kaca yang seragam tanpa perlu memasang beberapa aplikasi kustomisasi terpisah.

---

## Fitur Utama

### 1. Dynamic Island Interaktif
- Kontrol media Windows (SMTC) dengan tampilan sampul album, durasi lagu, dan lirik sinkron.
- Tombol cepat untuk menampilkan atau menyembunyikan lirik dengan garis pemisah tipis di tengah panel.
- Pilihan warna kustom bergaya **Solid** maupun **Liquid Glass** yang kontras teksnya menyesuaikan otomatis.
- Dilengkapi telemetri kecepatan jaringan, Clipboard Shelf, dan **Pomodoro Focus Timer**.
- Otomatis bersembunyi saat game atau video diputar fullscreen sejati, namun tetap tampil saat aplikasi biasa seperti Chrome dimaksimalkan.

### 2. Floating Dock Fleksibel
- Mendukung tiga gaya tata letak: **Pills**, **Bar**, dan **Centered Capsule**.
- Mendukung aplikasi Desktop (`.exe`), Microsoft Store, serta pintasan web yang terbuka di browser utama pilihan Anda.
- Tombol **Kunci Widget** terdedikasi langsung di Dock sehingga posisi widget tetap bisa dikunci meski widget jam tidak dipakai.
- Klik kanan ikon aplikasi atau tombol lompat musik langsung membuka menu konteks yang sesuai.

### 3. Liquid Glass Widgets
- **Jam & Tanggal**, **Cuaca Lokal**, **Monitor Sistem (CPU, GPU, RAM)**, **Pemutar Media**, **Kalender & To-Do** (mendukung sinkronisasi `.ics`), **Favorites**, serta **Search Bar & Greeting**.
- Ukuran font seluruh widget menyesuaikan secara proporsional saat widget diperbesar atau diperkecil.
- Dilengkapi **Quick Color Picker** dan **Screen Snip** untuk kebutuhan kerja harian.

### 4. Ringan, Auto-Update & Tour Pengguna Baru
- **Tour Interaktif Pertama Kali:** Panduan langkah demi langkah 5 tahap otomatis tampil saat pertama kali dibuka (bisa dilewati atau diulang kapan saja lewat Pengaturan -> Umum atau System Tray).
- **Auto-Update 1 Klik:** Vesper memeriksa rilis terbaru di GitHub secara berkala dan memperbarui file aplikasi tanpa menghapus pengaturan maupun runtime Python Anda.
- **Migrasi Otomatis dari Vela:** Pengguna lama Vela otomatis mendapatkan salinan tema, widget, dan daftar To-Do mereka saat pertama kali menjalankan Vesper.
- **Ekspor & Impor Profil (`.json`)** serta opsi **Jalankan Otomatis Saat Windows Menyala** langsung lewat shortcut `pythonw.exe` tanpa skrip VBS.

---

## Cara Pemasangan

### Pemasangan Otomatis (Tanpa Python Terpasang)
1. Unduh seluruh file dari repositori ini (atau paket rilis terbaru di halaman **Releases**).
2. Ekstrak folder ke lokasi permanen (misalnya `C:\Apps\Vesper`).
3. Klik dua kali **`Pasang_Vesper.bat`**. Installer akan mengunduh runtime Python embeddable, memasang dependensi `PySide6`, membuat shortcut **Vesper** di Desktop, lalu menjalankan aplikasi otomatis.

### Menjalankan dari Source (Sudah Punya Python 3.10+)
```powershell
git clone https://github.com/Xaniero/Vesper.git
cd Vesper
pip install -r requirements.txt
pythonw vesper.pyw
```

---

## Aset Brand

- [assets/vesper-icon.svg](assets/vesper-icon.svg) / [assets/vesper-icon.png](assets/vesper-icon.png) / [Vesper.ico](Vesper.ico)
- [assets/vesper-banner.svg](assets/vesper-banner.svg) / [assets/vesper-banner.png](assets/vesper-banner.png)

## Lisensi

Dirilis di bawah [Lisensi MIT](LICENSE).
