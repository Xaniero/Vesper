import os
from PySide6.QtCore import QPointF, QRectF, Qt
from PySide6.QtGui import (
    QColor,
    QFontDatabase,
    QIcon,
    QLinearGradient,
    QPainter,
    QPainterPath,
    QPen,
    QPixmap,
    QRadialGradient,
)
from PySide6.QtWidgets import QFrame
from security_policy import validate_hex_color

APP_NAME = "Vesper"
APP_DIR = os.path.dirname(os.path.abspath(__file__))
FONTS_DIR = os.path.join(APP_DIR, "assets", "fonts")

FONT_UI = "Bahnschrift"
FONT_MONO = "Consolas"
_FONTS_LOADED = False

THEME_PRESETS = {
    "acid_mint": {
        "label": "Acid Mint",
        "accent": "#10F2A0",
        "accent_soft": "#6EE7B7",
        "surface_rgb": (10, 13, 14),
        "card_rgb": (15, 20, 22),
        "warn": "#F59E0B",
        "danger": "#F43F5E",
        "ok": "#10F2A0",
    },
    "copper_amber": {
        "label": "Molten Copper",
        "accent": "#F59E0B",
        "accent_soft": "#FCD34D",
        "surface_rgb": (15, 12, 10),
        "card_rgb": (22, 18, 15),
        "warn": "#FB923C",
        "danger": "#EF4444",
        "ok": "#34D399",
    },
    "monochrome_silver": {
        "label": "Titanium Mono",
        "accent": "#E4E4E7",
        "accent_soft": "#A1A1AA",
        "surface_rgb": (10, 10, 12),
        "card_rgb": (18, 18, 22),
        "warn": "#F59E0B",
        "danger": "#EF4444",
        "ok": "#34D399",
    },
    "emerald_noir": {
        "label": "Emerald Noir",
        "accent": "#10B981",
        "accent_soft": "#6EE7B7",
        "surface_rgb": (9, 14, 12),
        "card_rgb": (14, 22, 19),
        "warn": "#F59E0B",
        "danger": "#F43F5E",
        "ok": "#10B981",
    },
    "crimson_carbon": {
        "label": "Signal Coral",
        "accent": "#F43F5E",
        "accent_soft": "#FDA4AF",
        "surface_rgb": (15, 10, 12),
        "card_rgb": (23, 16, 18),
        "warn": "#F59E0B",
        "danger": "#FB7185",
        "ok": "#34D399",
    },
    "solar_gold": {
        "label": "Solar Gold",
        "accent": "#EAB308",
        "accent_soft": "#FDE047",
        "surface_rgb": (14, 13, 9),
        "card_rgb": (22, 20, 14),
        "warn": "#FB923C",
        "danger": "#F43F5E",
        "ok": "#4ADE80",
    },
}

FULL_THEME_PACKS = {
    "frost_ice": {
        "label": "Frost Ice",
        "subtitle": "Putih Kaca",
        "theme_preset": "monochrome_silver",
        "custom_accent": "#0284C7",
        "widget_bg_color": "#F1F5F9",
        "widget_surface_style": "glass",
        "dock_bg_color": "#F1F5F9",
        "dock_surface_style": "glass",
        "island_bg_color": "#F1F5F9",
        "island_surface_style": "glass",
        "glass_opacity": 182,
    },
    "pure_snow": {
        "label": "Pure Snow",
        "subtitle": "Putih Solid",
        "theme_preset": "monochrome_silver",
        "custom_accent": "#4F46E5",
        "widget_bg_color": "#FFFFFF",
        "widget_surface_style": "solid",
        "dock_bg_color": "#FFFFFF",
        "dock_surface_style": "solid",
        "island_bg_color": "#FFFFFF",
        "island_surface_style": "solid",
        "glass_opacity": 244,
    },
    "obsidian_glass": {
        "label": "Obsidian Glass",
        "subtitle": "Gelap Default",
        "theme_preset": "acid_mint",
        "custom_accent": "",
        "widget_bg_color": "",
        "widget_surface_style": "glass",
        "dock_bg_color": "",
        "dock_surface_style": "glass",
        "island_bg_color": "",
        "island_surface_style": "glass",
        "glass_opacity": 196,
    },
    "midnight_navy": {
        "label": "Midnight Navy",
        "subtitle": "Biru Malam",
        "theme_preset": "acid_mint",
        "custom_accent": "#38BDF8",
        "widget_bg_color": "#0F1B2E",
        "widget_surface_style": "glass",
        "dock_bg_color": "#0F1B2E",
        "dock_surface_style": "glass",
        "island_bg_color": "#0F1B2E",
        "island_surface_style": "glass",
        "glass_opacity": 208,
    },
    "deep_violet": {
        "label": "Deep Violet",
        "subtitle": "Ungu Gelap",
        "theme_preset": "crimson_carbon",
        "custom_accent": "#A78BFA",
        "widget_bg_color": "#1B122C",
        "widget_surface_style": "glass",
        "dock_bg_color": "#1B122C",
        "dock_surface_style": "glass",
        "island_bg_color": "#1B122C",
        "island_surface_style": "glass",
        "glass_opacity": 208,
    },
    "warm_sand": {
        "label": "Warm Sand",
        "subtitle": "Krem Hangat",
        "theme_preset": "copper_amber",
        "custom_accent": "#D97706",
        "widget_bg_color": "#F5EFE6",
        "widget_surface_style": "glass",
        "dock_bg_color": "#F5EFE6",
        "dock_surface_style": "glass",
        "island_bg_color": "#F5EFE6",
        "island_surface_style": "glass",
        "glass_opacity": 222,
    },
    "forest_slate": {
        "label": "Forest Slate",
        "subtitle": "Hijau Gelap",
        "theme_preset": "emerald_noir",
        "custom_accent": "#10B981",
        "widget_bg_color": "#0C1D18",
        "widget_surface_style": "glass",
        "dock_bg_color": "#0C1D18",
        "dock_surface_style": "glass",
        "island_bg_color": "#0C1D18",
        "island_surface_style": "glass",
        "glass_opacity": 208,
    },
    "rose_quartz": {
        "label": "Rose Quartz",
        "subtitle": "Merah Muda",
        "theme_preset": "crimson_carbon",
        "custom_accent": "#E11D48",
        "widget_bg_color": "#FDF2F8",
        "widget_surface_style": "glass",
        "dock_bg_color": "#FDF2F8",
        "dock_surface_style": "glass",
        "island_bg_color": "#FDF2F8",
        "island_surface_style": "glass",
        "glass_opacity": 220,
    },
}

SURFACE_SWATCHES = (
    ("Default", ""),
    ("Frost", "#F1F5F9"),
    ("Putih", "#FFFFFF"),
    ("Navy", "#0F1B2E"),
    ("Violet", "#1B122C"),
    ("Krem", "#F5EFE6"),
)

_ACTIVE_THEME = {
    "preset": "acid_mint",
    "accent": "#10F2A0",
    "accent_soft": "#6EE7B7",
    "accent_on": "#07100D",
    "surface_rgb": (10, 13, 14),
    "card_rgb": (15, 20, 22),
    "glass_alpha": 196,
    "widget_alpha": 196,
    "glass_radius": 18,
    "glass_sheen": True,
    "text_primary": "#F4F6F8",
    "text_secondary": "#9CA8B3",
    "text_muted": "#64707C",
    "warn": "#F59E0B",
    "danger": "#F43F5E",
    "ok": "#10F2A0",
    "roles": {},
}


def load_bundled_fonts():
    global FONT_UI, FONT_MONO, _FONTS_LOADED
    if _FONTS_LOADED:
        return
    _FONTS_LOADED = True
    ui_path = os.path.join(FONTS_DIR, "SpaceGrotesk-Regular.ttf")
    mono_path = os.path.join(FONTS_DIR, "JetBrainsMono-Regular.ttf")

    if os.path.isfile(ui_path):
        fid = QFontDatabase.addApplicationFont(ui_path)
        fams = QFontDatabase.applicationFontFamilies(fid) if fid >= 0 else []
        if fams:
            FONT_UI = fams[0]

    if os.path.isfile(mono_path):
        fid = QFontDatabase.addApplicationFont(mono_path)
        fams = QFontDatabase.applicationFontFamilies(fid) if fid >= 0 else []
        if fams:
            FONT_MONO = fams[0]


def _contrast_text_on(hex_color: str) -> str:
    c = QColor(hex_color)
    lum = 0.299 * c.red() + 0.587 * c.green() + 0.114 * c.blue()
    return "#080A0C" if lum > 142 else "#F8FAFC"


def _lighten_hex(hex_color: str, factor: int = 132) -> str:
    return QColor(hex_color).lighter(factor).name()


def _build_role_tokens(rgb: tuple, solid: bool, accent_hex: str) -> dict:
    r, g, b = rgb
    lum = 0.299 * r + 0.587 * g + 0.114 * b
    is_light = lum > 158.0
    acc_col = QColor(accent_hex)
    acc_lum = 0.299 * acc_col.red() + 0.587 * acc_col.green() + 0.114 * acc_col.blue()
    if is_light:
        accent_text = acc_col.darker(175).name() if acc_lum > 150.0 else acc_col.darker(118).name()
        return {
            "rgb": rgb,
            "solid": solid,
            "is_light": True,
            "text_primary": "#0F172A",
            "text_secondary": "#334155",
            "text_muted": "#64748B",
            "accent_text": accent_text,
            "chip_bg": "rgba(15, 23, 42, 16)",
            "chip_hover": "rgba(15, 23, 42, 30)",
            "chip_border": "rgba(15, 23, 42, 38)",
            "track_rgba": (15, 23, 42, 34),
            "divider_rgba": (15, 23, 42, 36),
            "dial_fill_rgba": (15, 23, 42, 14),
            "dial_rim_rgba": (15, 23, 42, 56),
            "dial_tick_hi_rgba": (15, 23, 42, 185),
            "dial_tick_lo_rgba": (15, 23, 42, 82),
        }
    return {
        "rgb": rgb,
        "solid": solid,
        "is_light": False,
        "text_primary": "#F4F6F8",
        "text_secondary": "#9CA8B3",
        "text_muted": "#64707C",
        "accent_text": accent_hex,
        "chip_bg": "rgba(255, 255, 255, 14)",
        "chip_hover": "rgba(255, 255, 255, 28)",
        "chip_border": "rgba(255, 255, 255, 26)",
        "track_rgba": (255, 255, 255, 34),
        "divider_rgba": (255, 255, 255, 38),
        "dial_fill_rgba": (255, 255, 255, 10),
        "dial_rim_rgba": (255, 255, 255, 42),
        "dial_tick_hi_rgba": (255, 255, 255, 175),
        "dial_tick_lo_rgba": (255, 255, 255, 72),
    }


def _hex_to_rgb_or(hex_str: str, fallback_rgb: tuple) -> tuple:
    valid = validate_hex_color(hex_str or "")
    if not valid:
        return fallback_rgb
    c = QColor(valid)
    return (c.red(), c.green(), c.blue())


def apply_theme_from_settings(settings: dict):
    preset_key = settings.get("theme_preset", "acid_mint")
    preset = THEME_PRESETS.get(preset_key, THEME_PRESETS["acid_mint"])
    custom = validate_hex_color(settings.get("custom_accent", ""))
    accent = custom if custom else preset["accent"]
    accent_soft = _lighten_hex(accent, 130) if custom else preset["accent_soft"]

    _ACTIVE_THEME["preset"] = preset_key
    _ACTIVE_THEME["accent"] = accent
    _ACTIVE_THEME["accent_soft"] = accent_soft
    _ACTIVE_THEME["accent_on"] = _contrast_text_on(accent)
    _ACTIVE_THEME["surface_rgb"] = preset["surface_rgb"]
    _ACTIVE_THEME["card_rgb"] = preset["card_rgb"]
    glass_a = max(0, min(255, int(settings.get("glass_opacity", 196))))
    _ACTIVE_THEME["glass_alpha"] = glass_a
    w_op = settings.get("widget_opacity", -1)
    if isinstance(w_op, int) and not isinstance(w_op, bool) and 0 <= w_op <= 255:
        _ACTIVE_THEME["widget_alpha"] = w_op
    else:
        _ACTIVE_THEME["widget_alpha"] = glass_a
    _ACTIVE_THEME["glass_radius"] = max(8, min(26, int(settings.get("glass_radius", 18))))
    _ACTIVE_THEME["glass_sheen"] = bool(settings.get("glass_sheen", True))
    _ACTIVE_THEME["warn"] = preset["warn"]
    _ACTIVE_THEME["danger"] = preset["danger"]
    _ACTIVE_THEME["ok"] = preset["ok"]

    w_rgb = _hex_to_rgb_or(settings.get("widget_bg_color", ""), preset["surface_rgb"])
    w_solid = (str(settings.get("widget_surface_style") or "glass") == "solid")
    d_rgb = _hex_to_rgb_or(settings.get("dock_bg_color", ""), preset["surface_rgb"])
    d_solid = (str(settings.get("dock_surface_style") or "glass") == "solid")

    roles = {
        "default": _build_role_tokens(preset["surface_rgb"], False, accent),
        "widget": _build_role_tokens(w_rgb, w_solid, accent),
        "dock": _build_role_tokens(d_rgb, d_solid, accent),
    }
    tile_styles = settings.get("widget_tile_styles") or {}
    if isinstance(tile_styles, dict):
        for tk, spec in tile_styles.items():
            if not isinstance(spec, dict):
                continue
            t_style = str(spec.get("style") or "").strip().lower()
            t_col = validate_hex_color(str(spec.get("color") or ""))
            if not t_style and not t_col:
                continue
            t_rgb = _hex_to_rgb_or(t_col, w_rgb) if t_col else w_rgb
            t_solid = w_solid if t_style not in ("solid", "glass") else (t_style == "solid")
            roles[f"widget:{tk}"] = _build_role_tokens(t_rgb, t_solid, accent)
    _ACTIVE_THEME["roles"] = roles


def role_surface(role: str = "widget") -> dict:
    roles = _ACTIVE_THEME.get("roles") or {}
    if role in roles:
        return roles[role]
    if role.startswith("widget:") and "widget" in roles:
        return roles["widget"]
    return _build_role_tokens(_ACTIVE_THEME["surface_rgb"], False, _ACTIVE_THEME["accent"])


def role_t(role: str, key: str):
    info = role_surface(role)
    if key in info:
        return info[key]
    return _ACTIVE_THEME[key]


def t(key: str):
    return _ACTIVE_THEME[key]


def accent_rgba(alpha: int) -> str:
    c = QColor(_ACTIVE_THEME["accent"])
    return f"rgba({c.red()}, {c.green()}, {c.blue()}, {alpha})"


def surface_rgba(alpha_offset: int = 0) -> str:
    r, g, b = _ACTIVE_THEME["surface_rgb"]
    a = max(0, min(255, _ACTIVE_THEME["glass_alpha"] + alpha_offset))
    return f"rgba({r}, {g}, {b}, {a})"


def card_rgba(alpha_offset: int = -12) -> str:
    r, g, b = _ACTIVE_THEME["card_rgb"]
    a = max(0, min(250, _ACTIVE_THEME["glass_alpha"] + alpha_offset))
    return f"rgba({r}, {g}, {b}, {a})"


class LiquidGlassFrame(QFrame):
    def __init__(self, parent=None, radius_override: int = None, alpha_offset: int = 0, surface_role: str = "widget"):
        super().__init__(parent)
        self._radius_override = radius_override
        self._alpha_offset = alpha_offset
        self._surface_role = surface_role
        self._highlighted = False
        self._flush_bottom = False
        self._transparent_mode = False
        self.setAttribute(Qt.WA_TranslucentBackground, True)

    def set_transparent_mode(self, transparent: bool):
        if self._transparent_mode != transparent:
            self._transparent_mode = transparent
            self.update()

    def set_highlighted(self, highlighted: bool):
        if self._highlighted != highlighted:
            self._highlighted = highlighted
            self.update()

    def set_flush_bottom(self, flush: bool):
        if self._flush_bottom != flush:
            self._flush_bottom = flush
            self.update()

    def paintEvent(self, event):
        if self._transparent_mode:
            return
        w, h = float(self.width()), float(self.height())
        if w < 4 or h < 4:
            return
        rad = 0.0 if self._flush_bottom else float(self._radius_override if self._radius_override is not None else _ACTIVE_THEME["glass_radius"])
        rad = min(rad, h / 2.0, w / 2.0)

        info = role_surface(self._surface_role)
        r, g, b = info["rgb"]
        is_solid = bool(info["solid"])
        is_light = bool(info["is_light"])
        raw_a = _ACTIVE_THEME["widget_alpha"] if self._surface_role.startswith("widget:") else _ACTIVE_THEME["glass_alpha"]
        eff_offset = int(round(self._alpha_offset * min(1.0, raw_a / 140.0)))
        glass_base = max(0, min(248, int(round(raw_a * 0.92)) + eff_offset))
        base_a = 253 if is_solid else glass_base
        acc = QColor(_ACTIVE_THEME["accent"])

        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)

        rect = QRectF(0.75, 0.75, w - 1.5, h - 1.5)
        path = QPainterPath()
        path.addRoundedRect(rect, rad, rad)

        bg = QLinearGradient(0, 0, 0, h)
        top_boost = min(14, base_a // 2)
        bot_boost = min(18 if is_light else 20, base_a // 2)
        if is_solid:
            if is_light:
                bg.setColorAt(0.0, QColor(min(255, r + 6), min(255, g + 6), min(255, b + 6), 255))
                bg.setColorAt(1.0, QColor(max(0, r - 8), max(0, g - 6), max(0, b - 4), 255))
            else:
                bg.setColorAt(0.0, QColor(min(255, r + 8), min(255, g + 8), min(255, b + 8), 253))
                bg.setColorAt(1.0, QColor(max(0, r - 4), max(0, g - 4), max(0, b - 4), 255))
        elif is_light:
            bg.setColorAt(0.0, QColor(min(255, r + 10), min(255, g + 10), min(255, b + 10), min(242, base_a + top_boost)))
            bg.setColorAt(0.5, QColor(r, g, b, base_a))
            bg.setColorAt(1.0, QColor(max(0, r - 10), max(0, g - 8), max(0, b - 6), min(246, base_a + bot_boost)))
        else:
            bg.setColorAt(0.0, QColor(min(255, r + 16), min(255, g + 18), min(255, b + 20), min(242, base_a + top_boost)))
            bg.setColorAt(0.45, QColor(r, g, b, base_a))
            bg.setColorAt(1.0, QColor(max(0, r - 4), max(0, g - 4), max(0, b - 4), min(246, base_a + bot_boost)))
        p.fillPath(path, bg)

        if not is_solid and _ACTIVE_THEME.get("glass_sheen", True) and base_a > 0:
            sheen_scale = min(1.0, base_a / 110.0)
            p.save()
            p.setClipPath(path)
            sheen = QLinearGradient(0, 0, 0, h * 0.48)
            sheen_top_a = int(round((104 if is_light else (52 if not self._highlighted else 68)) * sheen_scale))
            sheen_mid_a = int(round((28 if is_light else 14) * sheen_scale))
            sheen.setColorAt(0.0, QColor(255, 255, 255, sheen_top_a))
            sheen.setColorAt(0.42, QColor(255, 255, 255, sheen_mid_a))
            sheen.setColorAt(1.0, QColor(255, 255, 255, 0))
            p.fillRect(QRectF(0, 0, w, h * 0.48), sheen)

            glow_a = int(round((38 if is_light else (46 if self._highlighted else 24)) * sheen_scale))
            accent_glow = QRadialGradient(QPointF(w * 0.5, 0.0), max(w * 0.45, 70.0))
            accent_glow.setColorAt(0.0, QColor(acc.red(), acc.green(), acc.blue(), glow_a))
            accent_glow.setColorAt(1.0, QColor(acc.red(), acc.green(), acc.blue(), 0))
            p.fillRect(QRectF(0, 0, w, h), accent_glow)
            p.restore()

        rim = QLinearGradient(0, 0, 0, h)
        rim_scale = 1.0 if is_solid else min(1.0, max(0.48, base_a / 90.0))
        if self._highlighted:
            rim.setColorAt(0.0, QColor(acc.red(), acc.green(), acc.blue(), 230))
            rim.setColorAt(1.0, QColor(acc.red(), acc.green(), acc.blue(), 115))
        elif is_solid:
            if is_light:
                rim.setColorAt(0.0, QColor(acc.red(), acc.green(), acc.blue(), 140))
                rim.setColorAt(0.5, QColor(15, 23, 42, 62))
                rim.setColorAt(1.0, QColor(15, 23, 42, 84))
            else:
                rim.setColorAt(0.0, QColor(acc.red(), acc.green(), acc.blue(), 165))
                rim.setColorAt(0.5, QColor(255, 255, 255, 48))
                rim.setColorAt(1.0, QColor(acc.red(), acc.green(), acc.blue(), 95))
        elif is_light:
            rim.setColorAt(0.0, QColor(255, 255, 255, int(round(235 * rim_scale))))
            rim.setColorAt(0.35, QColor(15, 23, 42, int(round(48 * rim_scale))))
            rim.setColorAt(1.0, QColor(15, 23, 42, int(round(66 * rim_scale))))
        else:
            top_rim = 118 if _ACTIVE_THEME.get("glass_sheen", True) else 56
            rim.setColorAt(0.0, QColor(255, 255, 255, int(round(top_rim * rim_scale))))
            rim.setColorAt(0.35, QColor(255, 255, 255, int(round(40 * rim_scale))))
            rim.setColorAt(1.0, QColor(255, 255, 255, int(round(24 * rim_scale))))
        p.setBrush(Qt.NoBrush)
        p.setPen(QPen(rim, 1.4 if is_solid else 1.15))
        p.drawPath(path)
        p.end()


def make_vesper_pixmap(size: int = 44, accent_hex: str = None) -> QPixmap:
    scale = 4
    hi = size * scale
    raw = QPixmap(hi, hi)
    raw.fill(Qt.transparent)

    accent = QColor(accent_hex or _ACTIVE_THEME["accent"])
    accent_soft = QColor(_lighten_hex(accent.name(), 138))
    accent_deep = accent.darker(132)

    p = QPainter(raw)
    p.setRenderHint(QPainter.Antialiasing, True)
    p.setRenderHint(QPainter.SmoothPixmapTransform, True)

    s = float(hi)
    pad = s * 0.055
    rad = s * 0.245
    outer = QRectF(pad, pad, s - 2 * pad, s - 2 * pad)

    bg = QLinearGradient(0, 0, s, s)
    bg.setColorAt(0.0, QColor(20, 28, 46))
    bg.setColorAt(0.55, QColor(11, 16, 28))
    bg.setColorAt(1.0, QColor(5, 7, 14))
    p.setBrush(bg)
    p.setPen(Qt.NoPen)
    p.drawRoundedRect(outer, rad, rad)

    glow = QRadialGradient(QPointF(s * 0.62, s * 0.28), s * 0.58)
    glow.setColorAt(0.0, QColor(accent_soft.red(), accent_soft.green(), accent_soft.blue(), 86))
    glow.setColorAt(0.5, QColor(accent.red(), accent.green(), accent.blue(), 42))
    glow.setColorAt(1.0, QColor(0, 0, 0, 0))
    p.setBrush(glow)
    p.drawRoundedRect(outer, rad, rad)

    clip_path = QPainterPath()
    clip_path.addRoundedRect(outer, rad, rad)
    p.save()
    p.setClipPath(clip_path)
    sheen = QLinearGradient(0, pad, 0, s * 0.44)
    sheen.setColorAt(0.0, QColor(255, 255, 255, 38))
    sheen.setColorAt(1.0, QColor(255, 255, 255, 0))
    sheen_path = QPainterPath()
    sheen_path.moveTo(0, 0)
    sheen_path.lineTo(s, 0)
    sheen_path.lineTo(s, s * 0.37)
    sheen_path.cubicTo(s * 0.72, s * 0.30, s * 0.45, s * 0.29, 0, s * 0.41)
    sheen_path.closeSubpath()
    p.setBrush(sheen)
    p.drawPath(sheen_path)
    p.restore()

    rim = QLinearGradient(0, 0, s, s)
    rim.setColorAt(0.0, QColor(255, 255, 255, 138))
    rim.setColorAt(0.45, QColor(accent.red(), accent.green(), accent.blue(), 152))
    rim.setColorAt(1.0, QColor(accent_soft.red(), accent_soft.green(), accent_soft.blue(), 66))
    pen_w = max(2.0, s * 0.024)
    p.setBrush(Qt.NoBrush)
    p.setPen(QPen(rim, pen_w))
    p.drawRoundedRect(outer.adjusted(pen_w * 0.5, pen_w * 0.5, -pen_w * 0.5, -pen_w * 0.5), rad * 0.94, rad * 0.94)

    left_blade = QPainterPath()
    left_blade.moveTo(s * 0.225, s * 0.295)
    left_blade.lineTo(s * 0.370, s * 0.295)
    left_blade.lineTo(s * 0.500, s * 0.655)
    left_blade.lineTo(s * 0.500, s * 0.778)
    left_blade.lineTo(s * 0.445, s * 0.778)
    left_blade.closeSubpath()

    lg_left = QLinearGradient(s * 0.22, s * 0.28, s * 0.52, s * 0.78)
    lg_left.setColorAt(0.0, QColor(255, 255, 255))
    lg_left.setColorAt(1.0, QColor(203, 213, 225))
    p.setPen(Qt.NoPen)
    p.setBrush(lg_left)
    p.drawPath(left_blade)

    right_blade = QPainterPath()
    right_blade.moveTo(s * 0.630, s * 0.295)
    right_blade.lineTo(s * 0.775, s * 0.295)
    right_blade.lineTo(s * 0.555, s * 0.778)
    right_blade.lineTo(s * 0.500, s * 0.778)
    right_blade.lineTo(s * 0.452, s * 0.680)
    right_blade.closeSubpath()

    lg_right = QLinearGradient(s * 0.78, s * 0.28, s * 0.46, s * 0.78)
    lg_right.setColorAt(0.0, accent_soft)
    lg_right.setColorAt(0.5, accent)
    lg_right.setColorAt(1.0, accent_deep)
    p.setBrush(lg_right)
    p.drawPath(right_blade)

    cx, cy = s * 0.50, s * 0.315
    sr = s * 0.095
    st_glow = QRadialGradient(QPointF(cx, cy), sr * 1.35)
    st_glow.setColorAt(0.0, QColor(accent_soft.red(), accent_soft.green(), accent_soft.blue(), 190))
    st_glow.setColorAt(0.55, QColor(accent.red(), accent.green(), accent.blue(), 68))
    st_glow.setColorAt(1.0, QColor(0, 0, 0, 0))
    p.setBrush(st_glow)
    p.drawEllipse(QPointF(cx, cy), sr * 1.35, sr * 1.35)

    star = QPainterPath()
    star.moveTo(cx, cy - sr)
    star.cubicTo(cx + sr * 0.08, cy - sr * 0.22, cx + sr * 0.22, cy - sr * 0.08, cx + sr, cy)
    star.cubicTo(cx + sr * 0.22, cy + sr * 0.08, cx + sr * 0.08, cy + sr * 0.22, cx, cy + sr)
    star.cubicTo(cx - sr * 0.08, cy + sr * 0.22, cx - sr * 0.22, cy + sr * 0.08, cx - sr, cy)
    star.cubicTo(cx - sr * 0.22, cy - sr * 0.08, cx - sr * 0.08, cy - sr * 0.22, cx, cy - sr)
    star.closeSubpath()
    p.setBrush(QColor(255, 255, 255, 245))
    p.drawPath(star)

    p.end()
    return raw.scaled(size, size, Qt.KeepAspectRatio, Qt.SmoothTransformation)


def make_vesper_icon(size: int = 36, accent_hex: str = None) -> QIcon:
    ico = QIcon()
    for sz in (16, 24, 32, 48, 64):
        ico.addPixmap(make_vesper_pixmap(sz, accent_hex))
    if size not in (16, 24, 32, 48, 64):
        ico.addPixmap(make_vesper_pixmap(size, accent_hex))
    return ico


def draw_vector_icon(kind: str, size: int = 18, color: str = None) -> QPixmap:
    scale = 4
    hi = size * scale
    raw = QPixmap(hi, hi)
    raw.fill(Qt.transparent)

    p = QPainter(raw)
    p.setRenderHint(QPainter.Antialiasing, True)
    p.setRenderHint(QPainter.SmoothPixmapTransform, True)

    col = QColor(color or _ACTIVE_THEME["text_primary"])
    pen = QPen(col, max(1.6, size * 0.105) * scale, Qt.SolidLine, Qt.RoundCap, Qt.RoundJoin)
    p.setPen(pen)
    p.setBrush(Qt.NoBrush)

    s = float(hi)
    if kind == "folder":
        path = QPainterPath()
        path.moveTo(s * 0.14, s * 0.28)
        path.lineTo(s * 0.40, s * 0.28)
        path.lineTo(s * 0.49, s * 0.37)
        path.lineTo(s * 0.86, s * 0.37)
        path.lineTo(s * 0.86, s * 0.78)
        path.lineTo(s * 0.14, s * 0.78)
        path.closeSubpath()
        p.setBrush(QColor(col.red(), col.green(), col.blue(), 46))
        p.drawPath(path)
    elif kind == "widgets":
        gap = s * 0.10
        cell = s * 0.31
        for r in range(2):
            for c in range(2):
                p.drawRoundedRect(QRectF(s * 0.14 + c * (cell + gap), s * 0.14 + r * (cell + gap), cell, cell), s * 0.07, s * 0.07)
    elif kind == "plus":
        p.drawLine(QPointF(s * 0.50, s * 0.20), QPointF(s * 0.50, s * 0.80))
        p.drawLine(QPointF(s * 0.20, s * 0.50), QPointF(s * 0.80, s * 0.50))
    elif kind == "close":
        p.drawLine(QPointF(s * 0.24, s * 0.24), QPointF(s * 0.76, s * 0.76))
        p.drawLine(QPointF(s * 0.76, s * 0.24), QPointF(s * 0.24, s * 0.76))
    elif kind == "power":
        p.drawArc(QRectF(s * 0.19, s * 0.21, s * 0.62, s * 0.62), 130 * 16, 280 * 16)
        p.drawLine(QPointF(s * 0.50, s * 0.14), QPointF(s * 0.50, s * 0.46))
    elif kind == "play":
        p.setBrush(col)
        p.setPen(Qt.NoPen)
        tri = QPainterPath()
        tri.moveTo(s * 0.30, s * 0.18)
        tri.lineTo(s * 0.80, s * 0.50)
        tri.lineTo(s * 0.30, s * 0.82)
        tri.closeSubpath()
        p.drawPath(tri)
    elif kind == "pause":
        p.setBrush(col)
        p.setPen(Qt.NoPen)
        p.drawRoundedRect(QRectF(s * 0.24, s * 0.20, s * 0.18, s * 0.60), s * 0.05, s * 0.05)
        p.drawRoundedRect(QRectF(s * 0.58, s * 0.20, s * 0.18, s * 0.60), s * 0.05, s * 0.05)
    elif kind == "prev":
        p.setBrush(col)
        p.setPen(Qt.NoPen)
        p.drawRoundedRect(QRectF(s * 0.18, s * 0.23, s * 0.11, s * 0.54), s * 0.04, s * 0.04)
        tri = QPainterPath()
        tri.moveTo(s * 0.78, s * 0.22)
        tri.lineTo(s * 0.34, s * 0.50)
        tri.lineTo(s * 0.78, s * 0.78)
        tri.closeSubpath()
        p.drawPath(tri)
    elif kind == "next":
        p.setBrush(col)
        p.setPen(Qt.NoPen)
        p.drawRoundedRect(QRectF(s * 0.71, s * 0.23, s * 0.11, s * 0.54), s * 0.04, s * 0.04)
        tri = QPainterPath()
        tri.moveTo(s * 0.22, s * 0.22)
        tri.lineTo(s * 0.66, s * 0.50)
        tri.lineTo(s * 0.22, s * 0.78)
        tri.closeSubpath()
        p.drawPath(tri)
    elif kind == "volume":
        path = QPainterPath()
        path.moveTo(s * 0.16, s * 0.38)
        path.lineTo(s * 0.35, s * 0.38)
        path.lineTo(s * 0.56, s * 0.20)
        path.lineTo(s * 0.56, s * 0.80)
        path.lineTo(s * 0.35, s * 0.62)
        path.lineTo(s * 0.16, s * 0.62)
        path.closeSubpath()
        p.setBrush(col)
        p.drawPath(path)
        p.setBrush(Qt.NoBrush)
        p.drawArc(QRectF(s * 0.56, s * 0.34, s * 0.20, s * 0.32), -55 * 16, 110 * 16)
        p.drawArc(QRectF(s * 0.62, s * 0.22, s * 0.28, s * 0.56), -55 * 16, 110 * 16)
    elif kind == "mute":
        path = QPainterPath()
        path.moveTo(s * 0.14, s * 0.38)
        path.lineTo(s * 0.32, s * 0.38)
        path.lineTo(s * 0.52, s * 0.20)
        path.lineTo(s * 0.52, s * 0.80)
        path.lineTo(s * 0.32, s * 0.62)
        path.lineTo(s * 0.14, s * 0.62)
        path.closeSubpath()
        p.setBrush(col)
        p.drawPath(path)
        p.setBrush(Qt.NoBrush)
        p.drawLine(QPointF(s * 0.66, s * 0.36), QPointF(s * 0.86, s * 0.64))
        p.drawLine(QPointF(s * 0.86, s * 0.36), QPointF(s * 0.66, s * 0.64))
    elif kind == "headset":
        p.drawArc(QRectF(s * 0.18, s * 0.18, s * 0.64, s * 0.64), 0, 180 * 16)
        p.setBrush(col)
        p.drawRoundedRect(QRectF(s * 0.15, s * 0.48, s * 0.16, s * 0.30), s * 0.06, s * 0.06)
        p.drawRoundedRect(QRectF(s * 0.69, s * 0.48, s * 0.16, s * 0.30), s * 0.06, s * 0.06)
    elif kind == "mic":
        p.drawRoundedRect(QRectF(s * 0.36, s * 0.16, s * 0.28, s * 0.44), s * 0.14, s * 0.14)
        p.drawArc(QRectF(s * 0.24, s * 0.30, s * 0.52, s * 0.42), 180 * 16, 180 * 16)
        p.drawLine(QPointF(s * 0.50, s * 0.72), QPointF(s * 0.50, s * 0.86))
        p.drawLine(QPointF(s * 0.34, s * 0.86), QPointF(s * 0.66, s * 0.86))
    elif kind == "music":
        p.drawLine(QPointF(s * 0.42, s * 0.72), QPointF(s * 0.42, s * 0.24))
        p.drawLine(QPointF(s * 0.42, s * 0.24), QPointF(s * 0.78, s * 0.18))
        p.drawLine(QPointF(s * 0.78, s * 0.18), QPointF(s * 0.78, s * 0.64))
        p.setBrush(col)
        p.drawEllipse(QPointF(s * 0.33, s * 0.74), s * 0.10, s * 0.08)
        p.drawEllipse(QPointF(s * 0.69, s * 0.66), s * 0.10, s * 0.08)
    elif kind == "lyrics":
        p.drawLine(QPointF(s * 0.18, s * 0.26), QPointF(s * 0.82, s * 0.26))
        p.drawLine(QPointF(s * 0.18, s * 0.48), QPointF(s * 0.68, s * 0.48))
        p.drawLine(QPointF(s * 0.18, s * 0.70), QPointF(s * 0.52, s * 0.70))
        p.setBrush(col)
        p.drawEllipse(QPointF(s * 0.76, s * 0.70), s * 0.08, s * 0.08)
    elif kind == "clipboard":
        p.drawRoundedRect(QRectF(s * 0.20, s * 0.22, s * 0.60, s * 0.66), s * 0.08, s * 0.08)
        p.drawRoundedRect(QRectF(s * 0.35, s * 0.12, s * 0.30, s * 0.16), s * 0.05, s * 0.05)
        p.drawLine(QPointF(s * 0.33, s * 0.48), QPointF(s * 0.67, s * 0.48))
        p.drawLine(QPointF(s * 0.33, s * 0.66), QPointF(s * 0.57, s * 0.66))
    elif kind == "copy":
        p.drawRoundedRect(QRectF(s * 0.32, s * 0.30, s * 0.50, s * 0.54), s * 0.08, s * 0.08)
        p.drawLine(QPointF(s * 0.20, s * 0.66), QPointF(s * 0.20, s * 0.18))
        p.drawLine(QPointF(s * 0.20, s * 0.18), QPointF(s * 0.64, s * 0.18))
    elif kind == "trash":
        p.drawLine(QPointF(s * 0.20, s * 0.28), QPointF(s * 0.80, s * 0.28))
        p.drawLine(QPointF(s * 0.38, s * 0.16), QPointF(s * 0.62, s * 0.16))
        p.drawRoundedRect(QRectF(s * 0.28, s * 0.28, s * 0.44, s * 0.56), s * 0.06, s * 0.06)
        p.drawLine(QPointF(s * 0.44, s * 0.42), QPointF(s * 0.44, s * 0.70))
        p.drawLine(QPointF(s * 0.56, s * 0.42), QPointF(s * 0.56, s * 0.70))
    elif kind == "pin":
        p.drawEllipse(QPointF(s * 0.50, s * 0.32), s * 0.16, s * 0.16)
        p.drawLine(QPointF(s * 0.50, s * 0.48), QPointF(s * 0.50, s * 0.84))
    elif kind == "lock":
        p.drawRoundedRect(QRectF(s * 0.24, s * 0.44, s * 0.52, s * 0.40), s * 0.08, s * 0.08)
        p.drawArc(QRectF(s * 0.33, s * 0.18, s * 0.34, s * 0.44), 0, 180 * 16)
    elif kind == "unlock":
        p.drawRoundedRect(QRectF(s * 0.24, s * 0.44, s * 0.52, s * 0.40), s * 0.08, s * 0.08)
        p.drawArc(QRectF(s * 0.33, s * 0.16, s * 0.34, s * 0.42), 20 * 16, 160 * 16)
    elif kind == "settings":
        p.drawEllipse(QPointF(s * 0.50, s * 0.50), s * 0.20, s * 0.20)
        for deg in range(0, 360, 45):
            import math
            rad = math.radians(deg)
            p.drawLine(
                QPointF(s * 0.50 + math.cos(rad) * s * 0.28, s * 0.50 + math.sin(rad) * s * 0.28),
                QPointF(s * 0.50 + math.cos(rad) * s * 0.38, s * 0.50 + math.sin(rad) * s * 0.38),
            )
    elif kind == "external":
        p.drawRoundedRect(QRectF(s * 0.18, s * 0.28, s * 0.54, s * 0.54), s * 0.08, s * 0.08)
        p.drawLine(QPointF(s * 0.48, s * 0.52), QPointF(s * 0.82, s * 0.18))
        p.drawLine(QPointF(s * 0.58, s * 0.18), QPointF(s * 0.82, s * 0.18))
        p.drawLine(QPointF(s * 0.82, s * 0.18), QPointF(s * 0.82, s * 0.42))
    elif kind == "chevron_left":
        p.drawLine(QPointF(s * 0.62, s * 0.22), QPointF(s * 0.34, s * 0.50))
        p.drawLine(QPointF(s * 0.34, s * 0.50), QPointF(s * 0.62, s * 0.78))
    elif kind == "chevron_right":
        p.drawLine(QPointF(s * 0.38, s * 0.22), QPointF(s * 0.66, s * 0.50))
        p.drawLine(QPointF(s * 0.66, s * 0.50), QPointF(s * 0.38, s * 0.78))
    elif kind == "check":
        p.drawLine(QPointF(s * 0.20, s * 0.52), QPointF(s * 0.42, s * 0.74))
        p.drawLine(QPointF(s * 0.42, s * 0.74), QPointF(s * 0.80, s * 0.28))
    elif kind == "image":
        p.drawRoundedRect(QRectF(s * 0.16, s * 0.20, s * 0.68, s * 0.60), s * 0.08, s * 0.08)
        p.drawEllipse(QPointF(s * 0.35, s * 0.38), s * 0.07, s * 0.07)
        p.drawLine(QPointF(s * 0.20, s * 0.74), QPointF(s * 0.48, s * 0.48))
        p.drawLine(QPointF(s * 0.48, s * 0.48), QPointF(s * 0.80, s * 0.74))
    elif kind == "swap":
        p.drawLine(QPointF(s * 0.18, s * 0.36), QPointF(s * 0.82, s * 0.36))
        p.drawLine(QPointF(s * 0.66, s * 0.20), QPointF(s * 0.82, s * 0.36))
        p.drawLine(QPointF(s * 0.82, s * 0.64), QPointF(s * 0.18, s * 0.64))
        p.drawLine(QPointF(s * 0.34, s * 0.80), QPointF(s * 0.18, s * 0.64))
    elif kind == "windows":
        p.drawRoundedRect(QRectF(s * 0.16, s * 0.24, s * 0.52, s * 0.44), s * 0.07, s * 0.07)
        p.drawLine(QPointF(s * 0.32, s * 0.78), QPointF(s * 0.82, s * 0.78))
        p.drawLine(QPointF(s * 0.82, s * 0.36), QPointF(s * 0.82, s * 0.78))
    elif kind == "globe":
        p.drawEllipse(QRectF(s * 0.16, s * 0.16, s * 0.68, s * 0.68))
        p.drawEllipse(QRectF(s * 0.33, s * 0.16, s * 0.34, s * 0.68))
        p.drawLine(QPointF(s * 0.18, s * 0.50), QPointF(s * 0.82, s * 0.50))
    elif kind == "sun":
        import math
        p.drawEllipse(QPointF(s * 0.50, s * 0.50), s * 0.19, s * 0.19)
        for deg in range(0, 360, 45):
            rad = math.radians(deg)
            p.drawLine(
                QPointF(s * 0.50 + math.cos(rad) * s * 0.28, s * 0.50 + math.sin(rad) * s * 0.28),
                QPointF(s * 0.50 + math.cos(rad) * s * 0.38, s * 0.50 + math.sin(rad) * s * 0.38),
            )
    elif kind == "cloud":
        p.drawArc(QRectF(s * 0.26, s * 0.26, s * 0.40, s * 0.40), 10 * 16, 175 * 16)
        p.drawArc(QRectF(s * 0.14, s * 0.44, s * 0.30, s * 0.30), 90 * 16, 180 * 16)
        p.drawArc(QRectF(s * 0.52, s * 0.40, s * 0.34, s * 0.34), -90 * 16, 185 * 16)
        p.drawLine(QPointF(s * 0.29, s * 0.74), QPointF(s * 0.69, s * 0.74))
    elif kind == "rain":
        p.drawArc(QRectF(s * 0.24, s * 0.16, s * 0.42, s * 0.38), 10 * 16, 175 * 16)
        p.drawArc(QRectF(s * 0.14, s * 0.32, s * 0.28, s * 0.26), 90 * 16, 180 * 16)
        p.drawArc(QRectF(s * 0.54, s * 0.28, s * 0.32, s * 0.30), -90 * 16, 185 * 16)
        p.drawLine(QPointF(s * 0.28, s * 0.58), QPointF(s * 0.70, s * 0.58))
        p.drawLine(QPointF(s * 0.32, s * 0.68), QPointF(s * 0.26, s * 0.84))
        p.drawLine(QPointF(s * 0.52, s * 0.68), QPointF(s * 0.46, s * 0.84))
        p.drawLine(QPointF(s * 0.70, s * 0.68), QPointF(s * 0.64, s * 0.84))
    elif kind == "search":
        p.drawEllipse(QPointF(s * 0.44, s * 0.44), s * 0.24, s * 0.24)
        p.drawLine(QPointF(s * 0.62, s * 0.62), QPointF(s * 0.82, s * 0.82))
    elif kind == "notes":
        p.drawRoundedRect(QRectF(s * 0.20, s * 0.16, s * 0.60, s * 0.68), s * 0.08, s * 0.08)
        p.drawLine(QPointF(s * 0.32, s * 0.36), QPointF(s * 0.68, s * 0.36))
        p.drawLine(QPointF(s * 0.32, s * 0.52), QPointF(s * 0.68, s * 0.52))
        p.drawLine(QPointF(s * 0.32, s * 0.68), QPointF(s * 0.54, s * 0.68))
    elif kind == "download":
        p.drawLine(QPointF(s * 0.50, s * 0.16), QPointF(s * 0.50, s * 0.68))
        p.drawLine(QPointF(s * 0.30, s * 0.48), QPointF(s * 0.50, s * 0.68))
        p.drawLine(QPointF(s * 0.70, s * 0.48), QPointF(s * 0.50, s * 0.68))
        p.drawLine(QPointF(s * 0.22, s * 0.82), QPointF(s * 0.78, s * 0.82))
    elif kind == "task":
        p.drawRoundedRect(QRectF(s * 0.16, s * 0.16, s * 0.68, s * 0.68), s * 0.14, s * 0.14)
        p.drawLine(QPointF(s * 0.32, s * 0.51), QPointF(s * 0.45, s * 0.64))
        p.drawLine(QPointF(s * 0.45, s * 0.64), QPointF(s * 0.69, s * 0.37))
    elif kind == "star":
        import math
        path = QPainterPath()
        for i in range(10):
            ang = math.radians(-90 + i * 36)
            rad = s * (0.36 if i % 2 == 0 else 0.16)
            pt = QPointF(s * 0.50 + math.cos(ang) * rad, s * 0.52 + math.sin(ang) * rad)
            if i == 0:
                path.moveTo(pt)
            else:
                path.lineTo(pt)
        path.closeSubpath()
        p.setBrush(QColor(col.red(), col.green(), col.blue(), 48))
        p.drawPath(path)
    elif kind == "flag":
        p.drawLine(QPointF(s * 0.26, s * 0.16), QPointF(s * 0.26, s * 0.84))
        path = QPainterPath()
        path.moveTo(s * 0.26, s * 0.18)
        path.lineTo(s * 0.78, s * 0.30)
        path.lineTo(s * 0.26, s * 0.52)
        path.closeSubpath()
        p.setBrush(QColor(col.red(), col.green(), col.blue(), 52))
        p.drawPath(path)
    elif kind == "bolt":
        path = QPainterPath()
        path.moveTo(s * 0.56, s * 0.14)
        path.lineTo(s * 0.24, s * 0.54)
        path.lineTo(s * 0.48, s * 0.54)
        path.lineTo(s * 0.42, s * 0.86)
        path.lineTo(s * 0.76, s * 0.44)
        path.lineTo(s * 0.52, s * 0.44)
        path.closeSubpath()
        p.setBrush(QColor(col.red(), col.green(), col.blue(), 54))
        p.drawPath(path)
    elif kind == "book":
        p.drawRoundedRect(QRectF(s * 0.16, s * 0.22, s * 0.34, s * 0.58), s * 0.06, s * 0.06)
        p.drawRoundedRect(QRectF(s * 0.50, s * 0.22, s * 0.34, s * 0.58), s * 0.06, s * 0.06)
        p.drawLine(QPointF(s * 0.26, s * 0.40), QPointF(s * 0.40, s * 0.40))
        p.drawLine(QPointF(s * 0.60, s * 0.40), QPointF(s * 0.74, s * 0.40))
    elif kind == "briefcase":
        p.drawRoundedRect(QRectF(s * 0.16, s * 0.32, s * 0.68, s * 0.48), s * 0.09, s * 0.09)
        p.drawRoundedRect(QRectF(s * 0.36, s * 0.18, s * 0.28, s * 0.14), s * 0.05, s * 0.05)
        p.drawLine(QPointF(s * 0.16, s * 0.54), QPointF(s * 0.84, s * 0.54))
    elif kind == "bell":
        p.drawArc(QRectF(s * 0.26, s * 0.18, s * 0.48, s * 0.48), 0, 180 * 16)
        p.drawLine(QPointF(s * 0.26, s * 0.42), QPointF(s * 0.20, s * 0.70))
        p.drawLine(QPointF(s * 0.74, s * 0.42), QPointF(s * 0.80, s * 0.70))
        p.drawLine(QPointF(s * 0.18, s * 0.70), QPointF(s * 0.82, s * 0.70))
        p.drawArc(QRectF(s * 0.41, s * 0.70, s * 0.18, s * 0.14), 180 * 16, 180 * 16)
    elif kind == "heart":
        path = QPainterPath()
        path.moveTo(s * 0.50, s * 0.80)
        path.cubicTo(s * 0.14, s * 0.56, s * 0.14, s * 0.22, s * 0.34, s * 0.22)
        path.cubicTo(s * 0.44, s * 0.22, s * 0.50, s * 0.32, s * 0.50, s * 0.34)
        path.cubicTo(s * 0.50, s * 0.32, s * 0.56, s * 0.22, s * 0.66, s * 0.22)
        path.cubicTo(s * 0.86, s * 0.22, s * 0.86, s * 0.56, s * 0.50, s * 0.80)
        p.setBrush(QColor(col.red(), col.green(), col.blue(), 48))
        p.drawPath(path)
    elif kind == "timer":
        p.drawEllipse(QRectF(s * 0.20, s * 0.26, s * 0.60, s * 0.60))
        p.drawLine(QPointF(s * 0.40, s * 0.14), QPointF(s * 0.60, s * 0.14))
        p.drawLine(QPointF(s * 0.50, s * 0.14), QPointF(s * 0.50, s * 0.26))
        p.drawLine(QPointF(s * 0.50, s * 0.56), QPointF(s * 0.50, s * 0.39))
        p.drawLine(QPointF(s * 0.50, s * 0.56), QPointF(s * 0.64, s * 0.56))
    elif kind == "eyedropper":
        p.drawLine(QPointF(s * 0.22, s * 0.78), QPointF(s * 0.60, s * 0.40))
        p.drawLine(QPointF(s * 0.54, s * 0.30), QPointF(s * 0.70, s * 0.46))
        p.drawRoundedRect(QRectF(s * 0.60, s * 0.18, s * 0.20, s * 0.20), s * 0.06, s * 0.06)
        p.setBrush(col)
        p.drawEllipse(QPointF(s * 0.22, s * 0.78), s * 0.06, s * 0.06)
    elif kind == "camera":
        p.drawRoundedRect(QRectF(s * 0.14, s * 0.28, s * 0.72, s * 0.52), s * 0.10, s * 0.10)
        p.drawLine(QPointF(s * 0.34, s * 0.28), QPointF(s * 0.40, s * 0.18))
        p.drawLine(QPointF(s * 0.40, s * 0.18), QPointF(s * 0.60, s * 0.18))
        p.drawLine(QPointF(s * 0.60, s * 0.18), QPointF(s * 0.66, s * 0.28))
        p.drawEllipse(QPointF(s * 0.50, s * 0.54), s * 0.14, s * 0.14)

    p.end()
    return raw.scaled(size, size, Qt.KeepAspectRatio, Qt.SmoothTransformation)


TODO_ICON_OPTIONS = (
    ("task", "Tugas"),
    ("star", "Prioritas"),
    ("flag", "Target"),
    ("bolt", "Cepat"),
    ("book", "Belajar"),
    ("briefcase", "Proyek"),
    ("bell", "Pengingat"),
    ("heart", "Pribadi"),
)
TODO_ICON_KEYS = tuple(k for k, _lbl in TODO_ICON_OPTIONS)
