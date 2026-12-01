import os
import re

DANGEROUS_EXTENSIONS = {
    ".exe", ".com", ".bat", ".cmd", ".ps1", ".vbs", ".vbe",
    ".js", ".jse", ".wsf", ".wsh", ".msi", ".msp", ".scr",
    ".pif", ".hta", ".cpl", ".msc", ".reg", ".lnk", ".url",
}

BIDI_CONTROLS = {
    "\u202a", "\u202b", "\u202c", "\u202d", "\u202e",
    "\u2066", "\u2067", "\u2068", "\u2069", "\u200e", "\u200f",
}

AUMID_PATTERN = re.compile(r"^[A-Za-z0-9._-]+![A-Za-z0-9._-]+$")
HEX_COLOR_PATTERN = re.compile(r"^#[0-9A-Fa-f]{6}$")
REPEATED_SYMBOLS_PATTERN = re.compile(r"([^\w\s])\1{1,}")


def contains_bidi_control(name: str) -> bool:
    return any(ch in BIDI_CONTROLS for ch in (name or ""))


def is_dangerous_extension(ext: str) -> bool:
    return (ext or "").lower() in DANGEROUS_EXTENSIONS


def is_safe_aumid(aumid: str) -> bool:
    if not aumid or len(aumid) > 160:
        return False
    return bool(AUMID_PATTERN.match(aumid.strip()))


def validate_hex_color(value: str) -> str:
    val = (value or "").strip()
    return val.upper() if HEX_COLOR_PATTERN.match(val) else ""


def validate_todo_text(raw: str):
    cleaned = "".join(ch for ch in (raw or "") if ch >= " " and ch not in BIDI_CONTROLS).strip()
    cleaned = re.sub(r"\s+", " ", cleaned)
    if not cleaned:
        return False, "Tugas tidak boleh kosong."
    if len(cleaned) > 120:
        return False, "Maksimal 120 karakter."
    letters = sum(1 for ch in cleaned if ch.isalnum())
    if letters < 2:
        return False, "Minimal 2 huruf atau angka."
    if REPEATED_SYMBOLS_PATTERN.search(cleaned):
        return False, "Hindari tanda baca berulang seperti -- atau ..."
    return True, cleaned


def is_safe_web_url(url: str):
    from urllib.parse import urlparse

    raw = (url or "").strip()
    if not raw or len(raw) > 512:
        return False, ""
    if any(ord(ch) < 32 or ch in BIDI_CONTROLS for ch in raw):
        return False, ""
    if "://" not in raw:
        raw = "https://" + raw
    try:
        parsed = urlparse(raw)
    except ValueError:
        return False, ""
    if parsed.scheme not in ("https", "http"):
        return False, ""
    host = (parsed.hostname or "").strip().lower()
    if not host or "." not in host or host.startswith(".") or host.endswith("."):
        return False, ""
    return True, raw


def is_safe_https_url(url: str, allowed_hosts) -> bool:
    from urllib.parse import urlparse

    if not url or len(url) > 512:
        return False
    try:
        parsed = urlparse(url)
    except ValueError:
        return False
    if parsed.scheme != "https" or not parsed.hostname:
        return False
    host = parsed.hostname.lower()
    for pat in allowed_hosts:
        if pat.startswith("*."):
            suffix = pat[1:]
            if host.endswith(suffix) and len(host) > len(suffix):
                return True
        elif host == pat:
            return True
    return False


def is_safe_local_executable(path: str):
    if not path or not path.strip():
        return False, ""
    raw = path.strip()
    if raw.startswith("\\\\") or raw.startswith("//"):
        return False, ""
    try:
        full = os.path.abspath(raw)
    except (ValueError, OSError):
        return False, ""
    if full.startswith("\\\\"):
        return False, ""
    if os.path.splitext(full)[1].lower() != ".exe":
        return False, ""
    if not os.path.isfile(full):
        return False, ""
    return True, full
