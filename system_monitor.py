import ctypes
from dataclasses import dataclass
import os
import time

from win32_native import (
    FILETIME,
    GpuUsageMonitor,
    MEMORYSTATUSEX,
    TemperatureMonitor,
    get_active_window_info,
    get_system_drive_usage,
    kernel32,
    read_battery_status,
    read_total_rx_bytes,
)

kernel32.GetSystemTimes.argtypes = [ctypes.POINTER(FILETIME), ctypes.POINTER(FILETIME), ctypes.POINTER(FILETIME)]
kernel32.GetSystemTimes.restype = ctypes.c_bool
kernel32.GlobalMemoryStatusEx.argtypes = [ctypes.POINTER(MEMORYSTATUSEX)]
kernel32.GlobalMemoryStatusEx.restype = ctypes.c_bool


@dataclass
class SystemSnapshot:
    cpu_percent: float = 0.0
    cpu_temp_c: float = None
    gpu_percent: float = 0.0
    gpu_temp_c: float = None
    gpu_detail: str = "GPU: 0%"
    ram_percent: float = 0.0
    ram_used_gb: float = 0.0
    ram_total_gb: float = 0.0
    disk_percent: float = 0.0
    disk_free_gb: float = 0.0
    has_battery: bool = False
    battery_percent: int = 100
    is_charging: bool = True
    net_down_bps: float = 0.0
    foreground_title: str = "Desktop"
    foreground_fullscreen: bool = False


class SystemMonitor:
    def __init__(self):
        self._own_pid = os.getpid()
        self._prev_idle = 0
        self._prev_kernel = 0
        self._prev_user = 0
        self._primed = False
        self._gpu = GpuUsageMonitor()
        self._temps = TemperatureMonitor()
        self._prev_rx = read_total_rx_bytes()
        self._prev_rx_ts = time.monotonic()
        self._read_cpu()

    def _read_cpu(self) -> float:
        idle, kernel, user = FILETIME(), FILETIME(), FILETIME()
        if not kernel32.GetSystemTimes(ctypes.byref(idle), ctypes.byref(kernel), ctypes.byref(user)):
            return 0.0
        cur_idle = idle.to_int()
        cur_kernel = kernel.to_int()
        cur_user = user.to_int()
        if not self._primed:
            self._prev_idle, self._prev_kernel, self._prev_user = cur_idle, cur_kernel, cur_user
            self._primed = True
            return 0.0
        d_idle = cur_idle - self._prev_idle
        d_total = (cur_kernel - self._prev_kernel) + (cur_user - self._prev_user)
        self._prev_idle, self._prev_kernel, self._prev_user = cur_idle, cur_kernel, cur_user
        if d_total <= 0:
            return 0.0
        return max(0.0, min(100.0, (d_total - d_idle) * 100.0 / d_total))

    def capture(self) -> SystemSnapshot:
        snap = SystemSnapshot()
        snap.cpu_percent = self._read_cpu()
        snap.gpu_percent, snap.gpu_detail = self._gpu.read_percent()
        snap.cpu_temp_c, snap.gpu_temp_c = self._temps.read_temps()

        mem = MEMORYSTATUSEX()
        mem.dwLength = ctypes.sizeof(MEMORYSTATUSEX)
        if kernel32.GlobalMemoryStatusEx(ctypes.byref(mem)) and mem.ullTotalPhys > 0:
            gb = 1024.0 ** 3
            snap.ram_percent = float(mem.dwMemoryLoad)
            snap.ram_total_gb = mem.ullTotalPhys / gb
            snap.ram_used_gb = (mem.ullTotalPhys - mem.ullAvailPhys) / gb

        snap.has_battery, snap.battery_percent, snap.is_charging = read_battery_status()

        now_ts = time.monotonic()
        cur_rx = read_total_rx_bytes()
        dt = now_ts - self._prev_rx_ts
        if dt > 0.2 and cur_rx >= self._prev_rx:
            snap.net_down_bps = (cur_rx - self._prev_rx) / dt
        self._prev_rx = cur_rx
        self._prev_rx_ts = now_ts

        snap.disk_percent, snap.disk_free_gb, _ = get_system_drive_usage()
        snap.foreground_title, snap.foreground_fullscreen = get_active_window_info(self._own_pid)
        return snap

    def close(self):
        self._gpu.close()
        self._temps.close()
