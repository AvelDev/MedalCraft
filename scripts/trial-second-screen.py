"""Everything about the second picture that needs real monitors, the graphics card or windows.

  cargo build -p medalcraft-desktop --features gui
  cargo build -p medalcraft-cli --features windows-native
  cargo build -p medalcraft-platform --features windows-native --example trial_clock
  python scripts/trial-second-screen.py --yes [--part screens|app|sizes] [--ffmpeg ffmpeg.exe]

ONLY with the consent of the person at the computer and never while they play. About 7 minutes:

  screens, about 3 minutes. Records a clock window on the main monitor as the game and the other
      monitor as the second picture: a part of it, the whole of it, and one window. Seen on the
      desktop: two striped 640x480 windows without a frame (the one on the second monitor stays
      above the rest) and the icon of MedalCraft near the clock, three times. Uses NVENC or
      another encoder of the graphics card. What the monitors show is recorded for some seconds;
      the files are read by numbers and deleted at once.
  app, about 2 minutes. Clicks through the program on a desktop of its own that nobody sees:
      copying from the card, the player, the editor and as one film, then pictures of the
      windows in Polish, Russian and German for a person to look at. Test pattern and the encoder
      of the processor, no real screen.
  sizes, about 2 minutes. On the same unseen desktop: the question about the size with its keys,
      copying with a remembered size and new clips that are made smaller, for two files each.

It moves no mouse, presses no keys, plays no sound and leaves the clipboard, the usual settings,
the library and other copies of MedalCraft alone. Without --yes it only checks its own settings
files and shows nothing. By hand remain: unplugging the monitor, a game that fills the chosen
monitor, monitors with different scaling.
"""

import argparse
import ctypes
import ctypes.wintypes as w
import os
import re
import shutil
import statistics
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUILT = ROOT / "target" / "debug"
NO_WINDOW, IDLE = 0x08000000, 0x40
# An unusual one: nobody else holds it, and the program does not start without any.
HOTKEY = "Ctrl+Alt+Shift+F20"
CLOCK = (640, 480)

args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
args.add_argument("--yes", action="store_true", help="the person at the computer agreed")
args.add_argument("--part", choices=["all", "screens", "app", "sizes"], default="all")
args.add_argument("--exe", type=Path, default=BUILT / "medalcraft-desktop.exe")
args.add_argument("--cli", type=Path, default=BUILT / "medalcraft-cli.exe")
args.add_argument("--clock", type=Path, default=BUILT / "examples" / "trial_clock.exe")
args.add_argument("--ffmpeg", default=shutil.which("ffmpeg"))
args.add_argument("--folder", type=Path, default=Path(tempfile.gettempdir()) / f"medalcraft-second-{os.getpid()}")
args = args.parse_args()

for needed in (args.exe, args.cli, args.clock, args.ffmpeg):
    if not needed or not Path(needed).exists():
        sys.exit(f"missing: {needed}")
if args.folder.exists():
    sys.exit(f"{args.folder} already exists")
WORK = args.folder.resolve()
WORK.mkdir(parents=True)

failed = []


def check(name, good, detail=""):
    print(f"{'ok  ' if good else 'FAIL'} {name}  {detail}", flush=True)
    if not good:
        failed.append(name)


def until(test, seconds, step=0.1):
    end = time.time() + seconds
    while time.time() < end:
        found = test()
        if found:
            return found
        time.sleep(step)
    return None


def environment(config):
    return dict(
        os.environ,
        MEDALCRAFT_CONFIG=str(config),
        MEDALCRAFT_FFMPEG=str(args.ffmpeg),
        MEDALCRAFT_TEST_AUDIO_OUTPUT="silent",
        MEDALCRAFT_TEST_CLIPBOARD=str(WORK / "clipboard.txt"),
        NO_COLOR="1",
        RUST_LOG="warn,medalcraft=info",
    )


def cli(config, *command):
    return subprocess.run(
        [str(args.cli), *command], env=environment(config), capture_output=True,
        text=True, encoding="utf-8", errors="replace", creationflags=NO_WINDOW, timeout=60,
    )


def write(name, text):
    """A settings file that the program will take; a refused one would show a window."""
    config = WORK / name / "config.toml"
    (config.parent / "clips").mkdir(parents=True)
    config.write_text(text.replace("@CLIPS@", (config.parent / "clips").as_posix()), encoding="utf-8")
    shown = cli(config, "config", "show")
    if shown.returncode:
        sys.exit(f"the program would refuse {config}:\n{shown.stderr}{shown.stdout}")
    return config


def log(config):
    files = (config.parent / "config.logs").glob("*.log")
    return "".join(f.read_text(encoding="utf-8", errors="replace") for f in files)


def clips(config):
    found = (config.parent / "clips").rglob("*.mp4")
    return sorted(p for p in found if ".medalcraft" not in p.parts and not p.name.startswith("."))


def pair(config):
    found = clips(config)
    second = [p for p in found if "second screen" in p.name]
    game = [p for p in found if "second screen" not in p.name]
    return (game[0], second[0]) if game and second else None


def threads(pid):
    kernel = ctypes.windll.kernel32
    kernel.CreateToolhelp32Snapshot.restype = ctypes.c_void_p

    class Entry(ctypes.Structure):
        _fields_ = [(n, w.DWORD) for n in ("size", "use", "tid", "pid", "a", "b", "c")]

    snapshot = ctypes.c_void_p(kernel.CreateToolhelp32Snapshot(4, 0))
    entry = Entry(ctypes.sizeof(Entry))
    more = kernel.Thread32First(snapshot, ctypes.byref(entry))
    while more:
        if entry.pid == pid:
            yield entry.tid
        more = kernel.Thread32Next(snapshot, ctypes.byref(entry))
    kernel.CloseHandle(snapshot)


def save_clip(pid):
    """What Windows sends for the hotkey, only to this process; no key is pressed."""
    for tid in list(threads(pid)):
        ctypes.windll.user32.PostThreadMessageW(tid, 0x312, 0, 0)


def quit_program(config, process):
    # Ends only the copies of this file.
    try:
        subprocess.run([str(args.exe), "--quit"], env=environment(config), creationflags=NO_WINDOW, timeout=70)
        process.wait(15)
    except subprocess.TimeoutExpired:
        process.kill()


# --- Two real monitors -------------------------------------------------------------------------


def monitors():
    probe = write("probe", f'[clips]\ndirectory="@CLIPS@"\nhotkey="{HOTKEY}"\n')
    line = re.compile(r"^\d+: \S+ (\d+)x(\d+) \((-?\d+), (-?\d+)\) (\S.*)$", re.M)
    found = [(*map(int, m.groups()[:4]), m[5].strip()) for m in line.finditer(cli(probe, "displays").stdout)]
    main = next((m for m in found if m[2:4] == (0, 0)), None)
    other = next((m for m in found if m[2:4] != (0, 0)), None)
    return main, other


def screens_config(mode, other):
    monitor = f"monitor='{other[4]}'"
    choice = {
        "region": f'source="region"\n{monitor}\nregion={{x=40,y=40,width={CLOCK[0]},height={CLOCK[1]}}}',
        "monitor": f'source="monitor"\n{monitor}',
        "window": 'source="window"\nprogram="mc_clock_second.exe"',
    }[mode]
    # A game that runs already must not become the source.
    names = subprocess.run(
        ["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True, errors="replace", creationflags=NO_WINDOW
    ).stdout
    others = {m for m in re.findall(r'^"([^"\']+)"', names, re.M)} | {"mc_clock_second.exe"}
    ignored = ",".join(f"'{n}'" for n in sorted(others))
    return write(f"screens-{mode}", f"""
[capture]
target="game-window"
draw_cursor=false
[clips]
directory="@CLIPS@"
clip_seconds=6
hotkey="{HOTKEY}"
[hotkeys]
recording=""
screenshot=""
[audio]
game_audio="off"
microphone="off"
[detection]
trigger="games"
extra_games=["mc_clock_game.exe"]
ignored=[{ignored}]
[second.choice]
{choice}
[ui]
on_close="quit"
tray_explained=true
save_sound=false
overlay=false
""")


def frames(path, crop):
    """The time in the file and the clock in the picture, for every frame."""
    raw = WORK / "frames.raw"
    picture = f"crop={crop}," if crop else ""
    said = subprocess.run(
        [args.ffmpeg, "-hide_banner", "-nostats", "-y", "-i", path, "-map", "0:v:0", "-vf",
         f"{picture}scale=16:1:flags=area,format=gray,showinfo", "-fps_mode", "passthrough", "-f", "rawvideo", raw],
        capture_output=True, text=True, errors="replace", creationflags=NO_WINDOW | IDLE,
    ).stderr
    data = raw.read_bytes()
    raw.unlink()
    times = [float(t) for t in re.findall(r"pts_time:\s*([\d.]+)", said)]
    values = [sum((c > 125) << bit for bit, c in enumerate(data[i:i + 16])) for i in range(0, len(data) - 15, 16)]
    hours, minutes, seconds = re.search(r"Duration: (\d+):(\d+):([\d.]+)", said).groups()
    return int(hours) * 3600 + int(minutes) * 60 + float(seconds), list(zip(times, values))


def apart(a, b):
    return (a - b + 32768) % 65536 - 32768


def compare(mode, files, crop):
    (game_length, game), (second_length, second) = frames(files[0], None), frames(files[1], crop)
    first, shown, at = game[0][1], [], 0
    for t, value in game:
        while at + 1 < len(second) and second[at + 1][0] <= t + 1e-4:
            at += 1
        shown.append(apart(second[at][1], value))
    drift = [statistics.median(apart(v, first) - t * 1000 for t, v in part) for part in (game, second)]
    difference = drift[1] - drift[0]
    frame = 1000 / 30
    check(f"{mode}: one length", abs(game_length - second_length) <= frame / 1000,
          f"{game_length:.2f} and {second_length:.2f} s")
    check(f"{mode}: one time", abs(difference) <= frame and abs(statistics.median(shown)) <= frame,
          f"clock against the file {difference:.1f} ms, the same moment {statistics.median(shown)} ms (a frame is {frame:.0f} ms)")


def screens(prepared, main, other):
    for mode, config in prepared.items():
        started, program = [], None
        game_exe, second_exe = config.parent / "mc_clock_game.exe", config.parent / "mc_clock_second.exe"
        shutil.copy(args.clock, game_exe)
        shutil.copy(args.clock, second_exe)

        def clock(exe, x, y, *top):
            process = subprocess.Popen([exe, "60", str(x), str(y), *top], creationflags=NO_WINDOW)
            started.append(process)
            return process

        try:
            program = subprocess.Popen([args.exe, "--background"], env=environment(config), creationflags=NO_WINDOW | IDLE)
            if not until(lambda: "library read" in log(config), 40):
                check(f"{mode}: start", False)
                continue
            second = clock(second_exe, other[2] + 40, other[3] + 40, "top")
            clock(game_exe, max(0, main[0] - CLOCK[0] - 100), max(0, main[1] - CLOCK[1] - 100))
            if not until(lambda: "second picture recorded" in log(config), 40):
                check(f"{mode}: recording", False, "\n".join(log(config).splitlines()[-8:]))
                continue
            time.sleep(8)
            save_clip(program.pid)
            files = until(lambda: pair(config), 25)
            check(f"{mode}: two files", bool(files))
            if files:
                time.sleep(2)
                compare(mode, files, f"{CLOCK[0]}:{CLOCK[1]}:40:40" if mode == "monitor" else None)
            if mode == "window":
                before = len(log(config))
                second.kill()
                time.sleep(5)
                check("window closed: the game goes on", program.poll() is None and "capture stops" not in log(config)[before:])
                before = len(log(config))
                clock(second_exe, other[2] + 40, other[3] + 40)
                check("window back: recorded again", bool(until(lambda: "second picture recorded" in log(config)[before:], 15)))
        finally:
            for process in started:
                process.kill()
            if program:
                quit_program(config, program)
            # Pictures of the screens of a person: gone at once.
            shutil.rmtree(config.parent / "clips", ignore_errors=True)


# --- The program on a desktop that nobody sees -------------------------------------------------

LANGUAGES = ["pl", "ru", "de"]


def app_config(language, other, name="app", sizes="copy_mb=0"):
    second = f"[second.choice]\nsource=\"monitor\"\nmonitor='{other[4]}'" if other else ""
    # The test pattern takes a test pattern for the second picture as well.
    return write(f"{name}-{language}", f"""
[capture]
target="test-pattern"
encoder="software"
allow_software_fallback=true
width=1280
height=720
fps=30
bitrate=3000000
[clips]
directory="@CLIPS@"
clip_seconds=5
hotkey="{HOTKEY}"
[hotkeys]
recording=""
screenshot=""
[audio]
game_audio="off"
microphone="off"
[detection]
trigger="always"
[cloud]
enabled=false
[sizes]
{sizes}
{second}
[ui]
language="{language if language in LANGUAGES else LANGUAGES[0]}"
on_close="quit"
tray_explained=true
save_sound=false
overlay=false
""")


class Hidden:
    """The program with a desktop of its own; it gets messages, never real input."""

    def __init__(self, config):
        self.user, self.gdi = ctypes.WinDLL("user32"), ctypes.WinDLL("gdi32")
        user, handle = self.user, ctypes.c_void_p
        for call in (user.CreateDesktopW, user.GetThreadDesktop, user.GetDC, self.gdi.CreateCompatibleDC, self.gdi.CreateCompatibleBitmap,
                     self.gdi.SelectObject):
            call.restype = handle
        user.PostMessageW.argtypes = [handle, w.UINT, ctypes.c_size_t, ctypes.c_ssize_t]
        user.SetProcessDpiAwarenessContext(handle(-4))
        self.config = config
        name = f"medalcraft-trial-{os.getpid()}"
        self.desk = handle(user.CreateDesktopW(name, None, None, 0, 0x10000000, None))
        assert self.desk, "no desktop"
        # Windows takes messages only from its own desktop.
        self.before = handle(user.GetThreadDesktop(ctypes.windll.kernel32.GetCurrentThreadId()))
        assert user.SetThreadDesktop(self.desk), "the desktop cannot be used"

        class Startup(ctypes.Structure):
            _fields_ = [("cb", w.DWORD), ("a", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR)] + [
                (f"n{i}", w.DWORD) for i in range(8)] + [("show", w.WORD), ("more", w.WORD), ("b", handle)] + [
                (f"h{i}", w.HANDLE) for i in range(3)]

        class Made(ctypes.Structure):
            _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]

        start, made = Startup(), Made()
        start.cb, start.desktop = ctypes.sizeof(start), f"winsta0\\{name}"
        block = "".join(f"{k}={v}\0" for k, v in environment(config).items()) + "\0"
        kernel = ctypes.windll.kernel32
        assert kernel.CreateProcessW(
            None, ctypes.create_unicode_buffer(f'"{args.exe}"'), None, None, False, 0x400 | IDLE | NO_WINDOW,
            ctypes.create_unicode_buffer(block), None, ctypes.byref(start), ctypes.byref(made)), "not started"
        self.process, self.pid = handle(made.process), made.pid
        self.window = until(self.find, 60)

    def find(self):
        found = []

        @ctypes.WINFUNCTYPE(w.BOOL, ctypes.c_void_p, w.LPARAM)
        def each(window, _):
            pid, title = w.DWORD(), ctypes.create_unicode_buffer(64)
            self.user.GetWindowThreadProcessId(ctypes.c_void_p(window), ctypes.byref(pid))
            self.user.GetWindowTextW(ctypes.c_void_p(window), title, 64)
            if pid.value == self.pid and title.value == "MedalCraft" and self.user.IsWindowVisible(ctypes.c_void_p(window)):
                found.append(window)
            return True

        self.user.EnumDesktopWindows(self.desk, each, 0)
        return ctypes.c_void_p(found[0]) if found else None

    def scale(self):
        return self.user.GetDpiForWindow(self.window) / 96

    def resize(self, width, height):
        q, area = self.scale(), w.RECT()
        area.right, area.bottom = round(width * q), round(height * q)
        style = [self.user.GetWindowLongW(self.window, i) for i in (-16, -20)]
        self.user.AdjustWindowRectExForDpi(ctypes.byref(area), style[0], False, style[1], round(96 * q))
        self.user.SetWindowPos(self.window, None, 20, 20, area.right - area.left, area.bottom - area.top, 0x14)
        time.sleep(1)

    def click(self, x, y, wait=1.0):
        place = round(y * self.scale()) << 16 | round(x * self.scale())
        for message, buttons in ((0x200, 0), (0x201, 1), (0x202, 0)):
            self.user.PostMessageW(self.window, message, buttons, place)
        time.sleep(wait)

    def key(self, code, wait=0.6):
        arrow = 1 << 24 if 0x25 <= code <= 0x28 else 0
        scan = self.user.MapVirtualKeyW(code, 0) << 16 | arrow | 1
        self.user.PostMessageW(self.window, 0x100, code, scan)
        self.user.PostMessageW(self.window, 0x101, code, scan | 3 << 30)
        time.sleep(wait)

    def picture(self, name):
        user, gdi, handle, area = self.user, self.gdi, ctypes.c_void_p, w.RECT()
        user.GetClientRect(self.window, ctypes.byref(area))
        width, height = area.right, area.bottom
        screen = handle(user.GetDC(self.window))
        memory = handle(gdi.CreateCompatibleDC(screen))
        bitmap = handle(gdi.CreateCompatibleBitmap(screen, width, height))
        gdi.SelectObject(memory, bitmap)
        user.PrintWindow(self.window, memory, 3)
        head = struct.pack("IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
        data = ctypes.create_string_buffer(width * height * 4)
        gdi.GetDIBits(memory, bitmap, 0, height, data, head, 0)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(memory)
        user.ReleaseDC(self.window, screen)
        rgb = bytearray(width * height * 3)
        for channel in range(3):
            rgb[channel::3] = data.raw[2 - channel::4]
        rows = b"".join(b"\0" + rgb[y * width * 3:(y + 1) * width * 3] for y in range(height))
        part = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
        (WORK / f"{name}.png").write_bytes(
            b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))

    def end(self):
        kernel = ctypes.windll.kernel32
        if self.window:
            self.user.PostMessageW(self.window, 0x10, 0, 0)
        if kernel.WaitForSingleObject(self.process, 60000):
            kernel.TerminateProcess(self.process, 1)
        self.user.SetThreadDesktop(self.before)
        self.user.CloseDesktop(self.desk)


def copied(seconds=15):
    file = WORK / "clipboard.txt"
    text = until(lambda: file.exists() and file.read_text(encoding="utf-8"), seconds)
    file.unlink(missing_ok=True)
    return sorted(Path(p) for p in (text or "").splitlines())


ESCAPE, V, ENTER, RIGHT = 0x1B, 0x56, 0x0D, 0x27
# Places in a window of 1280x800, in units that do not depend on the scale.
LIBRARY, SETTINGS, SECOND_SECTION = (36, 146), (36, 764), (168, 171)
CARD, CARD_COPY, CARD_MENU = (510, 264), (448, 437), (628, 370)
COPY, COPY_MENU, FILM_CORNER, EDIT, EDITOR_COPY = (1096, 188), (1096, 230), (1040, 380), (1096, 314), (1184, 84)


def app(prepared):
    for language, config in prepared.items():
        program = Hidden(config)
        try:
            if not program.window or not until(lambda: "second picture recorded" in log(config), 60):
                check(f"app {language}: start", False, "\n".join(log(config).splitlines()[-8:]))
                continue
            program.resize(1280, 800)
            time.sleep(7)
            save_clip(program.pid)
            files = until(lambda: pair(config), 60)
            check(f"app {language}: two files", bool(files))
            if not files:
                continue
            time.sleep(3)
            game, second = files
            program.click(*LIBRARY, 2)
            program.click(*CARD_MENU)
            program.picture(f"{language}-1-card-menu")
            program.key(ESCAPE)
            if language == LANGUAGES[0]:
                program.click(*CARD_COPY)
                check("the card copies both", copied() == sorted(files))
            program.click(*CARD, 4)
            program.click(*COPY_MENU)
            program.picture(f"{language}-2-player-menu")
            program.key(ESCAPE)
            if language == LANGUAGES[0]:
                program.click(*COPY)
                check("the player copies the game it shows", copied() == [game])
                program.key(V, 2)
                program.click(*COPY)
                check("the player copies the second screen it shows", copied() == [second])
                program.click(*COPY_MENU)
                program.click(*FILM_CORNER)
                film = copied(120)
                check("one film of both", len(film) == 1 and film[0] not in files and film[0].exists(), str(film))
                program.click(*EDIT, 4)
                program.click(*EDITOR_COPY)
                got = copied(60)
                check("the editor copies the picture it shows", len(got) == 1 and got[0] != game, str(got))
            else:
                program.click(*EDIT, 4)
            program.picture(f"{language}-3-editor")
            program.click(*SETTINGS, 2)
            program.click(*SECOND_SECTION, 3)
            program.picture(f"{language}-4-settings")
        finally:
            program.end()


# What the settings say about sizes, for each start of the program.
SIZES = {"ask": "", "remembered": "copy_mb=1", "shrink": "copy_mb=0\nshrink_mb=1"}


def sizes(prepared):
    for name, config in prepared.items():
        program = Hidden(config)
        try:
            if not program.window or not until(lambda: "second picture recorded" in log(config), 60):
                check(f"{name}: start", False, "\n".join(log(config).splitlines()[-8:]))
                continue
            program.resize(1280, 800)
            time.sleep(7)
            save_clip(program.pid)
            files = until(lambda: pair(config), 60)
            check(f"{name}: two files", bool(files))
            if not files:
                continue
            time.sleep(3)
            program.click(*LIBRARY, 2)
            if name == "ask":
                program.click(*CARD_COPY)
                check("nothing is copied before the answer", not copied(2))
                program.picture("sizes-1-question")
                program.key(ENTER)
                check("Enter takes the last choice, no limit", copied() == sorted(files))
                program.click(*CARD_COPY)
                program.key(RIGHT)
                program.picture("sizes-2-ten")
                program.key(ENTER)
                check("small files are copied as they are", copied() == sorted(files))
                check("the choice is remembered for the next question", "last_mb = 10" in config.read_text(encoding="utf-8"))
            elif name == "remembered":
                program.click(*CARD_COPY)
                made = copied(120)
                small = [p for p in made if p.exists() and p.stat().st_size <= 1_000_000]
                check("a remembered size: both files below 1 MB", len(small) == 2 and not set(made) & set(files), str(made))
                program.picture("sizes-3-said")
            else:
                program.picture("sizes-4-shrinking")
                done = until(lambda: all(p.stat().st_size <= 1_000_000 for p in files), 180, 1)
                check("both new files get below 1 MB", bool(done), str([p.stat().st_size for p in files]))
                check("nothing is left behind", not list((config.parent / "clips" / ".medalcraft" / "smaller").glob("*")))
                time.sleep(2)
                program.picture("sizes-5-done")
        finally:
            program.end()


main, other = monitors()
if args.part in ("all", "screens") and not (main and other):
    sys.exit("two monitors are needed for the part `screens`; use --part app")
on_screens = {m: screens_config(m, other) for m in ("region", "monitor", "window")} if args.part in ("all", "screens") else {}
in_app = {n: app_config(n, other) for n in LANGUAGES} if args.part in ("all", "app") else {}
in_sizes = {n: app_config(n, other, "sizes", s) for n, s in SIZES.items()} if args.part in ("all", "sizes") else {}
if not args.yes:
    shutil.rmtree(WORK)
    sys.exit("The settings are fine; nothing was shown or recorded. Read the top of this file, ask the person at the computer and add --yes.")
begun = time.time()
if on_screens:
    screens(on_screens, main, other)
if in_app:
    app(in_app)
if in_sizes:
    sizes(in_sizes)
if in_app or in_sizes:
    print(f"look at the pictures in {WORK}")
print(f"{'FAILED: ' + ', '.join(failed) if failed else 'passed'} after {time.time() - begun:.0f} s")
sys.exit(bool(failed))
