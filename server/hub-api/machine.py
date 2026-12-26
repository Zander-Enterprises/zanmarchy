"""The server's own figures for the Server screen."""
import os
import subprocess

from drives import main_drive, read_status
from files import read_small
from values import number, space_of

CPU_SAMPLE_SECONDS, GPU_SECONDS = 0.1, 1.0
MEBIBYTE = 1024 * 1024


def text_of(path):
    try:
        return read_small(path, MEBIBYTE)[0].decode("utf-8", "replace")
    except OSError:
        return None


def uptime_seconds(proc):
    try:
        return number(int(float(text_of(os.path.join(proc, "uptime")).split()[0])), 0)
    except (AttributeError, IndexError, ValueError, OverflowError):
        return None


def cpu_times(proc):
    """(all, idle) time since start, over every processor."""
    try:
        first = text_of(os.path.join(proc, "stat")).splitlines()[0].split()
        times = [int(field) for field in first[1:9]]
        return sum(times), times[3] + times[4]
    except (AttributeError, IndexError, ValueError):
        return None


def cpu_percent(proc, clock):
    before = cpu_times(proc)
    if before is None:
        return None
    clock.sleep(CPU_SAMPLE_SECONDS)
    after = cpu_times(proc)
    if after is None or after[0] <= before[0]:
        return None
    total, idle = after[0] - before[0], after[1] - before[1]
    return max(0, min(100, round(100 * (total - idle) / total)))


def memory(proc):
    try:
        lines = text_of(os.path.join(proc, "meminfo")).splitlines()
        kibibytes = {name: rest.split()[0] for name, _, rest in (line.partition(":") for line in lines) if rest}
        total, available = int(kibibytes["MemTotal"]) * 1024, int(kibibytes["MemAvailable"]) * 1024
    except (AttributeError, IndexError, KeyError, ValueError):
        return None
    return space_of(total - available, total)


# --- The graphics card: (percent busy, bytes used, bytes in all), None where unread

def amd_figures(gpu):
    def figure(name):
        try:
            return int(text_of(os.path.join(gpu.device, name)))
        except (TypeError, ValueError):
            return None

    return figure("gpu_busy_percent"), figure("mem_info_vram_used"), figure("mem_info_vram_total")


def nvidia_figures(gpu):
    query = [gpu.command, "--query-gpu=utilization.gpu,memory.used,memory.total", "--format=csv,noheader,nounits"]
    try:
        output = subprocess.run(query, capture_output=True, timeout=GPU_SECONDS, check=True).stdout
        fields = output.decode("utf-8", "replace").splitlines()[0].split(",")
    except (OSError, IndexError, subprocess.SubprocessError):
        fields = []
    busy, used, total = [int(field) if field.strip().isdecimal() else None for field in (fields + ["", "", ""])[:3]]
    return busy, None if used is None else used * MEBIBYTE, None if total is None else total * MEBIBYTE


def graphics_card(gpu):
    if gpu is None:
        return None
    busy, used, total = {"amd": amd_figures, "nvidia": nvidia_figures}[gpu.source](gpu)
    busy, video_memory = number(busy, 0, 100), space_of(used, total)
    if busy is None and video_memory is None:
        return None
    return {"name": gpu.name, "used_percent": busy, "memory": video_memory}


def server_figures(settings, clock):
    proc = settings.proc_folder
    main = main_drive(settings, read_status(settings), int(clock.time()))
    return {"uptime_seconds": uptime_seconds(proc), "cpu_percent": cpu_percent(proc, clock),
            "memory": memory(proc), "disk": main["space"], "gpu": graphics_card(settings.gpu)}
