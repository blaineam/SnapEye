use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt, CreateWindowAux, ImageFormat, PropMode,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::COPY_DEPTH_FROM_PARENT;

/// A top-level X11 window whose area is the editor's space.
pub struct EditorWindow {
    conn: RustConnection,
    window: u32,
}

impl EditorWindow {
    /// Create and map a window with a client area of `width` by `height`. Needs `DISPLAY`.
    pub fn create(title: &str, width: u32, height: u32) -> Result<EditorWindow, String> {
        let (conn, screen_no) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let screen = conn.setup().roots[screen_no].clone();
        let window = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            screen.root,
            0,
            0,
            width as u16,
            height as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().background_pixel(screen.white_pixel),
        )
        .map_err(|e| e.to_string())?;
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        )
        .map_err(|e| e.to_string())?;
        conn.map_window(window).map_err(|e| e.to_string())?;
        conn.flush().map_err(|e| e.to_string())?;
        Ok(EditorWindow { conn, window })
    }

    /// The X window id to give a plug-in editor as its parent (`X11EmbedWindowID`).
    pub fn handle(&self) -> u64 {
        self.window as u64
    }

    fn geometry(&self, w: u32) -> Option<(u32, u32)> {
        let g = self.conn.get_geometry(w).ok()?.reply().ok()?;
        Some((g.width as u32, g.height as u32))
    }

    pub fn client_size(&self) -> (u32, u32) {
        self.geometry(self.window).unwrap_or((0, 0))
    }

    fn first_child(&self) -> Option<u32> {
        let t = self.conn.query_tree(self.window).ok()?.reply().ok()?;
        t.children.first().copied()
    }

    /// Size of the first child window (the plug-in's editor view), if it made one.
    pub fn child_size(&self) -> Option<(u32, u32)> {
        self.geometry(self.first_child()?)
    }

    /// The colour (0xRRGGBB) of one pixel of the editor's child window.
    pub fn child_pixel(&self, x: i16, y: i16) -> Option<u32> {
        let c = self.first_child()?;
        let img = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, c, x, y, 1, 1, !0)
            .ok()?
            .reply()
            .ok()?;
        let d = img.data;
        (d.len() >= 3).then(|| (d[2] as u32) << 16 | (d[1] as u32) << 8 | d[0] as u32)
    }

    pub fn resize_client(&self, width: u32, height: u32) {
        let _ = self.conn.configure_window(
            self.window,
            &ConfigureWindowAux::new().width(width).height(height),
        );
        let _ = self.conn.flush();
    }

    /// Ask the editor's view to repaint (its background is painted by the X server).
    pub fn invalidate(&self) {
        if let Some(c) = self.first_child() {
            let _ = self.conn.clear_area(true, c, 0, 0, 0, 0);
        }
        let _ = self.conn.flush();
    }

    /// Let the X server and the plug-in's own connection catch up for `how_long`.
    pub fn pump(&self, how_long: Duration) {
        let end = Instant::now() + how_long;
        while Instant::now() < end {
            // a round trip makes sure the server has handled everything sent so far
            let _ = self.conn.get_input_focus().map(|c| c.reply());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
    }
}
