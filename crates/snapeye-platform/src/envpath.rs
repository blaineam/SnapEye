//! Editing a `PATH`-style list (semicolon separated) without disturbing the rest of it. Pure
//! string work, so the installer's logic is tested on every OS.

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches(['\\', '/'])
        .eq_ignore_ascii_case(b.trim_end_matches(['\\', '/']))
}

/// `existing` with `dir` added, unless it is already there (any case, with or without a
/// trailing slash). Empty entries are dropped.
pub fn add(existing: &str, dir: &str) -> String {
    let mut parts: Vec<&str> = existing.split(';').filter(|p| !p.is_empty()).collect();
    if !parts.iter().any(|p| same(p, dir)) {
        parts.push(dir);
    }
    parts.join(";")
}

/// `existing` without `dir`, leaving every other entry exactly as it was.
pub fn remove(existing: &str, dir: &str) -> String {
    existing
        .split(';')
        .filter(|p| !p.is_empty() && !same(p, dir))
        .collect::<Vec<_>>()
        .join(";")
}

pub fn contains(existing: &str, dir: &str) -> bool {
    existing.split(';').any(|p| same(p, dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_once_and_keeps_the_rest() {
        let p = r"C:\Windows;C:\Tools\bin";
        let a = add(p, r"C:\Users\me\SnapEye");
        assert_eq!(a, r"C:\Windows;C:\Tools\bin;C:\Users\me\SnapEye");
        assert_eq!(
            add(&a, r"c:\users\ME\snapeye\"),
            a,
            "already there, any case or slash"
        );
        assert_eq!(add("", r"C:\x"), r"C:\x");
    }

    #[test]
    fn removes_only_ours() {
        let p = r"C:\Windows;C:\Users\me\SnapEye;C:\Tools";
        assert_eq!(remove(p, r"C:\Users\me\SnapEye"), r"C:\Windows;C:\Tools");
        assert_eq!(remove(p, r"C:\nothing"), p);
        assert_eq!(remove(r"C:\Users\me\SnapEye", r"C:\Users\me\SnapEye"), "");
        assert!(contains(p, r"C:\USERS\me\snapeye"));
        assert!(!contains(p, r"C:\Users\me"));
    }
}
