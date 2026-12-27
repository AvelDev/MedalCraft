//! Monitors, windows of games and the active window of an X11 session. Every call opens its
//! own short connection, so a restarted X server does no harm.
use crate::displays::DisplayInfo;
use medalcraft_core::detection::GameWindow;
use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::{
        randr::ConnectionExt as _,
        res::{ClientIdMask, ClientIdSpec, ConnectionExt as _},
        xproto::{Atom, AtomEnum, ConnectionExt as _, MapState, Window},
    },
    rust_connection::RustConnection,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Splash screens, tray helpers and tooltips are smaller than this.
const MIN_SIDE: u16 = 200;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_ACTIVE_WINDOW,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_FULLSCREEN,
    }
}

struct Screen {
    x: RustConnection,
    root: Window,
    atoms: Atoms,
}

impl Screen {
    /// `None` under Wayland: XWayland knows only a part of the windows and no picture.
    fn open() -> Option<Self> {
        if medalcraft_core::session::is_wayland() {
            return None;
        }
        let open = || -> Result<Self> {
            let (x, screen) = x11rb::connect(None)?;
            let root = x.setup().roots[screen].root;
            let atoms = Atoms::new(&x)?.reply()?;
            Ok(Self { x, root, atoms })
        };
        open()
            .inspect_err(|e| tracing::debug!(error = %e, "no X11 display"))
            .ok()
    }

    fn list(&self, window: Window, name: Atom, kind: AtomEnum) -> Result<Vec<u32>> {
        let reply = self
            .x
            .get_property(false, window, name, kind, 0, 4096)?
            .reply()?;
        Ok(reply.value32().map(Iterator::collect).unwrap_or_default())
    }

    /// The X server knows the process of a local client; the property is only what the
    /// program says about itself.
    fn pid(&self, window: Window) -> Result<u32> {
        let ask = [ClientIdSpec {
            client: window,
            mask: ClientIdMask::LOCAL_CLIENT_PID,
        }];
        let known = self.x.res_query_client_ids(&ask)?.reply();
        let known = known.ok().and_then(|r| {
            let id = r
                .ids
                .into_iter()
                .find(|i| i.spec.mask == ClientIdMask::LOCAL_CLIENT_PID)?;
            id.value.first().copied().filter(|pid| *pid != 0)
        });
        let said = || self.list(window, self.atoms._NET_WM_PID, AtomEnum::CARDINAL);
        Ok(match known {
            Some(pid) => pid,
            None => said()?.first().copied().unwrap_or(0),
        })
    }

    fn describe(&self, window: Window) -> Result<Option<TopWindow>> {
        let size = self.x.get_geometry(window)?.reply()?;
        if size.width < MIN_SIDE || size.height < MIN_SIDE {
            return Ok(None);
        }
        let shown = self.x.get_window_attributes(window)?.reply()?.map_state;
        let state = self.list(window, self.atoms._NET_WM_STATE, AtomEnum::ATOM)?;
        Ok(Some(TopWindow {
            pid: self.pid(window)?,
            window: GameWindow {
                handle: window.into(),
                minimized: shown != MapState::VIEWABLE
                    || state.contains(&self.atoms._NET_WM_STATE_HIDDEN),
                size: Some((size.width, size.height)),
            },
            area: u64::from(size.width) * u64::from(size.height),
            whole_screen: shown == MapState::VIEWABLE
                && state.contains(&self.atoms._NET_WM_STATE_FULLSCREEN),
        }))
    }

    fn windows(&self) -> Result<Vec<TopWindow>> {
        let all = self.list(self.root, self.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW)?;
        // A window may close between the questions.
        let found = all.into_iter().filter_map(|w| self.describe(w).ok()?);
        Ok(found.filter(|w| w.pid != 0).collect())
    }

    fn active_pid(&self) -> Result<Option<u32>> {
        let active = self.list(self.root, self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW)?;
        let Some(window) = active.first().copied().filter(|w| *w != 0) else {
            return Ok(None);
        };
        Ok(Some(self.pid(window)?).filter(|pid| *pid != 0))
    }

    fn monitors(&self) -> Result<Vec<DisplayInfo>> {
        let reply = match self.x.randr_get_monitors(self.root, true)?.reply() {
            Ok(reply) => reply,
            Err(ReplyError::X11Error(_)) => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut found = Vec::new();
        for m in reply.monitors {
            let name = self.x.get_atom_name(m.name)?.reply()?.name;
            found.push(DisplayInfo {
                index: 0,
                name: String::from_utf8_lossy(&name).into_owned(),
                title: String::new(),
                // The name of the socket.
                id: String::from_utf8_lossy(&name).into_owned(),
                handle: 0,
                x: m.x.into(),
                y: m.y.into(),
                width: m.width.into(),
                height: m.height.into(),
                primary: m.primary,
                ..DisplayInfo::default()
            });
        }
        // The first one is the default in the settings.
        found.sort_by_key(|m| (!m.primary, m.x, m.y));
        for (index, m) in (0..).zip(&mut found) {
            m.index = index;
        }
        Ok(found)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TopWindow {
    pub pid: u32,
    pub window: GameWindow,
    pub area: u64,
    pub whole_screen: bool,
}

fn ask<T: Default>(question: impl FnOnce(&Screen) -> Result<T>) -> T {
    let Some(screen) = Screen::open() else {
        return T::default();
    };
    question(&screen).unwrap_or_else(|e| {
        tracing::debug!(error = %e, "X11 did not answer");
        T::default()
    })
}

/// Windows that can be the picture of a game.
pub fn windows() -> Vec<TopWindow> {
    ask(Screen::windows)
}

pub fn active_pid() -> Option<u32> {
    ask(Screen::active_pid)
}

pub fn monitors() -> Vec<DisplayInfo> {
    ask(Screen::monitors)
}
