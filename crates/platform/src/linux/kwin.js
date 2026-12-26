// Runs inside KWin and tells MedalCraft which windows there are. Under Wayland no program may
// ask about the windows of others, and only the desktop itself knows them. kwin.rs fills in
// the words in capitals.
const service = "@SERVICE@";
const app = "@APP@";
// Our processes as KWin counts them: a sandbox has numbers of its own.
const ours = [@PID@];

function describe(w) {
    const g = w.frameGeometry;
    const o = w.output;
    const scale = o ? o.devicePixelRatio : 1;
    const all = o ? o.geometry : null;
    const covers = all && g.x <= all.x && g.y <= all.y
        && g.x + g.width >= all.x + all.width && g.y + g.height >= all.y + all.height;
    return {
        id: String(w.internalId),
        pid: w.pid,
        class: String(w.resourceClass),
        desktop: String(w.desktopFileName),
        title: String(w.caption),
        width: Math.round(g.width * scale),
        height: Math.round(g.height * scale),
        full: Boolean(w.fullScreen || covers),
        minimized: Boolean(w.minimized),
        active: w === workspace.activeWindow,
        monitor: o ? String(o.name) : ""
    };
}

const timer = new QTimer();
timer.singleShot = true;
// Moving a window gives many changes.
timer.interval = 100;
timer.timeout.connect(function () {
    const found = [];
    for (const w of workspace.windowList()) {
        if (w.normalWindow && w.pid > 0) {
            found.push(describe(w));
        }
    }
    callDBus(service, "/io/github/aveldev/MedalCraft/Windows",
        "io.github.aveldev.MedalCraft.Windows", "Report", JSON.stringify(found));
});

function changed() {
    timer.start();
}

// The message above the game must not be in the recording. KWin has this since Plasma 6.6.
function hide(w) {
    if (w.onScreenDisplay && ours.indexOf(w.pid) >= 0 && "excludeFromCapture" in w) {
        w.excludeFromCapture = true;
    }
}

function meet(w) {
    if (String(w.desktopFileName) === app && ours.indexOf(w.pid) < 0) {
        ours.push(w.pid);
    }
    hide(w);
    if (w.normalWindow) {
        w.fullScreenChanged.connect(changed);
        w.minimizedChanged.connect(changed);
        w.frameGeometryChanged.connect(changed);
        w.outputChanged.connect(changed);
        w.captionChanged.connect(changed);
        w.windowClassChanged.connect(changed);
        changed();
    }
}

workspace.windowList().forEach(meet);
workspace.windowAdded.connect(meet);
workspace.windowRemoved.connect(changed);
workspace.windowActivated.connect(changed);
changed();
