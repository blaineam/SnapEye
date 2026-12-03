//! Everything X11: reading pixels, the display and window lists, key grabs.

use snapeye_core::{Error, Frame, MonitorInfo, PixelFormat, Rect, Result, WindowInfo};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{Atom, AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, MapState, Window},
    },
    rust_connection::RustConnection,
};

pub fn be(ctx: &str) -> impl Fn(&dyn std::fmt::Display) -> Error + '_ {
    move |e| Error::Backend(format!("{ctx}: {e}"))
}

pub struct X11 {
    pub conn: RustConnection,
    pub root: Window,
    pub root_rect: Rect,
}

impl X11 {
    pub fn connect() -> Result<Self> {
        let (conn, n) = x11rb::connect(None).map_err(|e| be("cannot reach the X server")(&e))?;
        let screen = &conn.setup().roots[n];
        let root_rect = Rect::new(
            0,
            0,
            u32::from(screen.width_in_pixels),
            u32::from(screen.height_in_pixels),
        );
        let root = screen.root;
        Ok(X11 {
            conn,
            root,
            root_rect,
        })
    }

    fn atom(&self, name: &str) -> Option<Atom> {
        self.conn
            .intern_atom(false, name.as_bytes())
            .ok()?
            .reply()
            .ok()
            .map(|r| r.atom)
    }

    /// Read `rect` (clamped to the screen) from the root window.
    pub fn grab(&self, rect: Rect) -> Result<Frame> {
        let r = rect
            .intersect(&self.root_rect)
            .ok_or_else(|| Error::Backend("that area is outside the screen".into()))?;
        let err = be("could not read the screen");
        let reply = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                r.x as i16,
                r.y as i16,
                r.width as u16,
                r.height as u16,
                !0,
            )
            .map_err(|e| err(&e))?
            .reply()
            .map_err(|e| err(&e))?;
        let setup = self.conn.setup();
        let bpp = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == reply.depth)
            .map_or(0, |f| f.bits_per_pixel);
        if bpp != 32 {
            return Err(Error::Backend(format!(
                "the screen uses {bpp} bits per pixel; only 32 is supported"
            )));
        }
        let mut data = reply.data;
        if data.len() < r.width as usize * r.height as usize * 4 {
            return Err(Error::Backend("the X server sent a short image".into()));
        }
        if setup.image_byte_order == ImageOrder::MSB_FIRST {
            for px in data.as_chunks_mut::<4>().0 {
                px.reverse();
            }
        }
        for px in data.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        Ok(Frame {
            width: r.width,
            height: r.height,
            format: PixelFormat::Bgra8,
            stride: r.width as usize * 4,
            data,
            pts_us: 0,
        })
    }

    pub fn monitors(&self) -> Vec<MonitorInfo> {
        let mut out: Vec<MonitorInfo> = Vec::new();
        if let Some(reply) = self
            .conn
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|c| c.reply().ok())
        {
            // With monitors set by the user, the server also lists the whole screen as an
            // automatic one that merely covers them; it is not a display.
            let any_set = reply.monitors.iter().any(|m| !m.automatic);
            for m in reply.monitors {
                if m.width == 0 || m.height == 0 || (any_set && m.automatic) {
                    continue;
                }
                let name = self
                    .conn
                    .get_atom_name(m.name)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                    .unwrap_or_default();
                out.push(MonitorInfo {
                    index: 0,
                    name,
                    rect: Rect::new(
                        i32::from(m.x),
                        i32::from(m.y),
                        u32::from(m.width),
                        u32::from(m.height),
                    ),
                    primary: m.primary,
                    scale_percent: 100,
                    hdr: false,
                    sdr_white_nits: 80,
                });
            }
        }
        if out.is_empty() {
            out.push(MonitorInfo {
                index: 0,
                name: "screen".into(),
                rect: self.root_rect,
                primary: true,
                scale_percent: 100,
                hdr: false,
                sdr_white_nits: 80,
            });
        }
        out.sort_by_key(|m| (m.rect.x, m.rect.y));
        for (i, m) in out.iter_mut().enumerate() {
            m.index = i as u32;
        }
        out
    }

    fn windows_property(&self, atom: &str) -> Vec<u32> {
        let Some(a) = self.atom(atom) else {
            return Vec::new();
        };
        self.conn
            .get_property(false, self.root, a, AtomEnum::WINDOW, 0, 8192)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default()
    }

    fn title(&self, w: Window) -> String {
        for (name, ty) in [
            ("_NET_WM_NAME", self.atom("UTF8_STRING")),
            ("WM_NAME", Some(AtomEnum::STRING.into())),
        ] {
            let (Some(a), Some(ty)) = (self.atom(name), ty) else {
                continue;
            };
            if let Some(r) = self
                .conn
                .get_property(false, w, a, ty, 0, 1024)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                if !r.value.is_empty() {
                    return String::from_utf8_lossy(&r.value).into_owned();
                }
            }
        }
        String::new()
    }

    /// Top-most first. Uses the window manager's stacking list; with no window manager (a bare
    /// X server) falls back to the root's mapped children, which are in stacking order too.
    pub fn windows(&self) -> Vec<WindowInfo> {
        let mut ids = self.windows_property("_NET_CLIENT_LIST_STACKING");
        if ids.is_empty() {
            ids = self.windows_property("_NET_CLIENT_LIST");
        }
        if ids.is_empty() {
            ids = self
                .conn
                .query_tree(self.root)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|t| t.children)
                .unwrap_or_default();
        }
        ids.reverse();
        let active = self
            .atom("_NET_ACTIVE_WINDOW")
            .and_then(|a| {
                self.conn
                    .get_property(false, self.root, a, AtomEnum::WINDOW, 0, 1)
                    .ok()?
                    .reply()
                    .ok()?
                    .value32()?
                    .next()
            })
            .unwrap_or(0);
        let mut out = Vec::new();
        for id in ids {
            let Some(attrs) = self
                .conn
                .get_window_attributes(id)
                .ok()
                .and_then(|c| c.reply().ok())
            else {
                continue;
            };
            if attrs.map_state != MapState::VIEWABLE || attrs.override_redirect {
                continue;
            }
            let title = self.title(id);
            if title.is_empty() {
                continue;
            }
            let (Some(geo), Some(pos)) = (
                self.conn.get_geometry(id).ok().and_then(|c| c.reply().ok()),
                self.conn
                    .translate_coordinates(id, self.root, 0, 0)
                    .ok()
                    .and_then(|c| c.reply().ok()),
            ) else {
                continue;
            };
            out.push(WindowInfo {
                id: u64::from(id),
                title,
                rect: Rect::new(
                    i32::from(pos.dst_x),
                    i32::from(pos.dst_y),
                    u32::from(geo.width),
                    u32::from(geo.height),
                ),
                active: id == active,
            });
        }
        out
    }
}
