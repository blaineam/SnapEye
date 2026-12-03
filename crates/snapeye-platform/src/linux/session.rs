//! Which kind of desktop session this is. Decides how everything else is done: an X11 session
//! can be read and grabbed directly; a Wayland one only through the desktop portal.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    X11,
    Wayland,
    /// No display at all (a console, an SSH shell).
    None,
}

impl Session {
    /// `get` looks an environment variable up (a closure so tests need no real environment).
    pub fn detect(get: &dyn Fn(&str) -> Option<String>) -> Session {
        let set = |k: &str| get(k).is_some_and(|v| !v.is_empty());
        match get("SNAPEYE_SESSION").as_deref() {
            Some("x11") => return Session::X11,
            Some("wayland") => return Session::Wayland,
            _ => {}
        }
        if set("WAYLAND_DISPLAY") {
            Session::Wayland
        } else if set("DISPLAY") {
            Session::X11
        } else {
            Session::None
        }
    }

    pub fn current() -> Session {
        Session::detect(&|k| std::env::var(k).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(vars: &'static [(&'static str, &'static str)]) -> Session {
        Session::detect(&|k| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        })
    }

    #[test]
    fn picks_the_session() {
        assert_eq!(with(&[]), Session::None);
        assert_eq!(with(&[("DISPLAY", ":0")]), Session::X11);
        // XWayland sets both; Wayland wins because XWayland shows only X clients.
        assert_eq!(
            with(&[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")]),
            Session::Wayland
        );
        assert_eq!(with(&[("DISPLAY", "")]), Session::None);
        assert_eq!(
            with(&[("WAYLAND_DISPLAY", "w"), ("SNAPEYE_SESSION", "x11")]),
            Session::X11
        );
    }
}
