@echo off
setlocal
chcp 65001 >nul
title Pasang Vesper Desktop
cd /d "%~dp0"

echo ======================================================
echo   VESPER - Pemasangan Otomatis (Cukup Tunggu Sebentar)
echo ======================================================
echo.
echo   Tidak perlu install Python manual.
echo   Pastikan komputer terhubung ke internet.
echo.

set "RT_DIR=%~dp0runtime"
set "PY_EXE=%RT_DIR%\python.exe"
set "PYW_EXE=%RT_DIR%\pythonw.exe"
set "ZIP_TMP=%RT_DIR%\py_embed.zip"
set "PIP_TMP=%RT_DIR%\get-pip.py"

if not exist "%PYW_EXE%" (
    echo [1/4] Mengunduh Python resmi 3.11.9 ^(10 MB^)...
    if not exist "%RT_DIR%" mkdir "%RT_DIR%"
    curl.exe -fSL "https://www.python.org/ftp/python/3.11.9/python-3.11.9-embed-amd64.zip" -o "%ZIP_TMP%"
    if errorlevel 1 (
        echo.
        echo [GAGAL] Tidak bisa mengunduh Python resmi. Periksa koneksi internet Anda lalu coba lagi.
        pause
        exit /b 1
    )
    tar.exe -xf "%ZIP_TMP%" -C "%RT_DIR%"
    if exist "%ZIP_TMP%" del /f /q "%ZIP_TMP%"
    if not exist "%PYW_EXE%" (
        echo.
        echo [GAGAL] Gagal mengekstrak paket Python. Coba jalankan ulang Pasang_Vesper.bat.
        pause
        exit /b 1
    )

    (
        echo python311.zip
        echo .
        echo ..
        echo Lib\site-packages
        echo import site
    ) > "%RT_DIR%\python311._pth"

    echo       Menyiapkan pip resmi...
    curl.exe -fSL "https://bootstrap.pypa.io/get-pip.py" -o "%PIP_TMP%"
    if errorlevel 1 (
        echo.
        echo [GAGAL] Tidak bisa mengunduh pip. Periksa koneksi internet Anda lalu coba lagi.
        pause
        exit /b 1
    )
    "%PY_EXE%" "%PIP_TMP%" --no-warn-script-location --quiet
    if exist "%PIP_TMP%" del /f /q "%PIP_TMP%"
    if errorlevel 1 (
        echo.
        echo [GAGAL] Gagal menyiapkan komponen pemasangan. Periksa internet lalu coba lagi.
        pause
        exit /b 1
    )
) else (
    echo [1/4] Mesin aplikasi sudah siap.
)

echo [2/4] Memasang tampilan Vesper ^(~75 MB, tunggu 1-2 menit^)...
"%PY_EXE%" -m pip install --no-warn-script-location --disable-pip-version-check -r "%~dp0requirements.txt"
if errorlevel 1 (
    echo.
    echo [GAGAL] Gagal memasang tampilan Vesper. Periksa koneksi internet Anda lalu klik ulang Pasang_Vesper.bat.
    pause
    exit /b 1
)

echo [3/4] Membuat ikon Vesper di Desktop dan folder ini...
"%PY_EXE%" -c "import os, sys; sys.path.insert(0, os.getcwd()); import win32_native; win32_native.create_vesper_install_shortcuts(os.getcwd())"

echo [4/4] Menjalankan Vesper...
echo.
echo ======================================================
echo   SELESAI! Vesper akan segera aktif di layar Anda.
echo   Lain kali cukup klik ikon "Vesper" di Desktop.
echo ======================================================
echo.
start "" /d "%~dp0" "%PYW_EXE%" "%~dp0vesper.pyw"
timeout /t 2 >nul
exit /b 0
