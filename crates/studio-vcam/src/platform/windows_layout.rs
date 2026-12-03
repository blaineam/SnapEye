//! Names and paths shared by SnapEye and the Windows camera source DLL (kept platform neutral so
//! the layout can be unit tested anywhere).

/// Registry-free: the ring lives in a file the camera source DLL (run by the Windows Frame Server
/// as LocalService) can read. Per-user data folders are not readable by that service, so the
/// ring goes under the machine-wide ProgramData with an ACL for the current user and LocalService.
pub fn ring_file_name(session: &str) -> String {
    format!("snapeye-vcam-{}.ring", sanitize(session))
}

/// The Media Foundation virtual camera's friendly name and symbolic link prefix.
pub const CAMERA_FRIENDLY_NAME: &str = "SnapEye Camera";
/// CLSID of the media source COM class in the camera DLL.
pub const SOURCE_CLSID: &str = "{6E7B2D1C-5A0F-4C57-9F2E-5E4B1B6A7D31}";

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe() {
        assert_eq!(ring_file_name("a b/../c"), "snapeye-vcam-a_b____c.ring");
        assert!(SOURCE_CLSID.starts_with('{') && SOURCE_CLSID.len() == 38);
    }
}
