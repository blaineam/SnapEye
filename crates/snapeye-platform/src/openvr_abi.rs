//! The slice of Valve's OpenVR C API that SnapEye uses: interface version
//! strings, enum values, and the position of each function in the function
//! tables (`FnTable:IVRCompositor_029` and friends). The real `openvr_api.dll`
//! and the fake used in CI both agree with the vendored header
//! (`crates/snapeye-testkit/vendor/openvr/openvr_capi.h`); a test parses that
//! header and fails if any number here drifts from it.

use std::ffi::c_void;

pub const COMPOSITOR_VERSION: &str = "IVRCompositor_029";
pub const SYSTEM_VERSION: &str = "IVRSystem_026";

/// `EVRApplicationType::VRApplication_Background`: reads the compositor but never
/// starts SteamVR or takes over the headset.
pub const APP_BACKGROUND: i32 = 3;
pub const INIT_NONE: i32 = 0;
pub const INIT_NO_SERVER_FOR_BACKGROUND_APP: i32 = 121;
pub const INIT_HMD_NOT_FOUND: i32 = 108;
pub const INIT_HMD_NOT_FOUND_PRESENCE_FAILED: i32 = 126;
pub const COMPOSITOR_NONE: i32 = 0;
pub const HIDDEN_AREA_STANDARD: i32 = 0;
pub const DEVICE_HMD: u32 = 0;
/// `ETrackedDeviceProperty::Prop_ModelNumber_String`.
pub const PROP_MODEL_NUMBER: i32 = 1001;

/// Index of each function in its function table (every entry is one pointer).
pub const COMPOSITOR_GET_MIRROR_TEXTURE_D3D11: usize = 35;
pub const COMPOSITOR_RELEASE_MIRROR_TEXTURE_D3D11: usize = 36;
pub const COMPOSITOR_FN_COUNT: usize = 53;
pub const SYSTEM_GET_HIDDEN_AREA_MESH: usize = 34;
pub const SYSTEM_GET_STRING_PROPERTY: usize = 28;
pub const SYSTEM_FN_COUNT: usize = 51;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HiddenAreaMesh {
    /// `HmdVector2_t[]`: pairs of floats, three vertices per triangle.
    pub vertex_data: *const f32,
    pub triangle_count: u32,
}

pub type InitInternal = unsafe extern "C" fn(error: *mut i32, app_type: i32) -> isize;
pub type ShutdownInternal = unsafe extern "C" fn();
pub type IsHmdPresent = unsafe extern "C" fn() -> bool;
pub type IsRuntimeInstalled = unsafe extern "C" fn() -> bool;
pub type GetGenericInterface = unsafe extern "C" fn(version: *const u8, error: *mut i32) -> isize;
pub type GetInitErrorDescription = unsafe extern "C" fn(error: i32) -> *const u8;
pub type GetMirrorTextureD3D11 =
    unsafe extern "C" fn(eye: i32, device: *mut c_void, view: *mut *mut c_void) -> i32;
pub type ReleaseMirrorTextureD3D11 = unsafe extern "C" fn(view: *mut c_void);
pub type GetHiddenAreaMeshFn = unsafe extern "C" fn(eye: i32, kind: i32) -> HiddenAreaMesh;
pub type GetStringProperty = unsafe extern "C" fn(
    device: u32,
    prop: i32,
    buffer: *mut u8,
    size: u32,
    error: *mut i32,
) -> u32;

#[cfg(test)]
mod tests {
    use super::*;

    const RAW_HEADER: &str = include_str!("../../snapeye-testkit/vendor/openvr/openvr_capi.h");

    /// The header with CRLF folded to LF (a Windows checkout may convert it).
    static HEADER: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| RAW_HEADER.replace("\r\n", "\n"));

    /// Function names in a `struct VR_<name>_FnTable { ... };` block, in order.
    fn table(name: &str) -> Vec<String> {
        let start = HEADER
            .as_str()
            .find(&format!("struct VR_{name}_FnTable\n"))
            .unwrap_or_else(|| panic!("no table {name}"));
        let body = &HEADER.as_str()[start..];
        let body = &body[..body.find("};").unwrap()];
        body.lines()
            .filter_map(|l| {
                let i = l.find("*")?;
                let rest = &l[i + 1..];
                let end = rest.find(")(")?;
                Some(rest[..end].to_string())
            })
            .collect()
    }

    fn version(name: &str) -> String {
        let key = format!("{name}_Version = \"");
        let i = HEADER.as_str().find(&key).expect("version string") + key.len();
        HEADER.as_str()[i..i + HEADER.as_str()[i..].find('"').unwrap()].to_string()
    }

    fn enum_value(name: &str) -> i32 {
        let key = format!("{name} = ");
        let i = HEADER
            .as_str()
            .find(&key)
            .unwrap_or_else(|| panic!("no {name}"))
            + key.len();
        let end = HEADER.as_str()[i..].find([',', '\n']).unwrap();
        HEADER.as_str()[i..i + end].trim().parse().unwrap()
    }

    #[test]
    fn versions_match_the_vendored_header() {
        assert_eq!(version("IVRCompositor"), COMPOSITOR_VERSION);
        assert_eq!(version("IVRSystem"), SYSTEM_VERSION);
    }

    #[test]
    fn compositor_table_layout_matches_the_header() {
        let t = table("IVRCompositor");
        assert_eq!(t.len(), COMPOSITOR_FN_COUNT);
        assert_eq!(
            t[COMPOSITOR_GET_MIRROR_TEXTURE_D3D11],
            "GetMirrorTextureD3D11"
        );
        assert_eq!(
            t[COMPOSITOR_RELEASE_MIRROR_TEXTURE_D3D11],
            "ReleaseMirrorTextureD3D11"
        );
    }

    #[test]
    fn system_table_layout_matches_the_header() {
        let t = table("IVRSystem");
        assert_eq!(t.len(), SYSTEM_FN_COUNT);
        assert_eq!(t[SYSTEM_GET_HIDDEN_AREA_MESH], "GetHiddenAreaMesh");
        assert_eq!(
            t[SYSTEM_GET_STRING_PROPERTY],
            "GetStringTrackedDeviceProperty"
        );
    }

    #[test]
    fn enum_values_match_the_header() {
        assert_eq!(
            enum_value("EVRApplicationType_VRApplication_Background"),
            APP_BACKGROUND
        );
        assert_eq!(
            enum_value("EVRInitError_VRInitError_Init_NoServerForBackgroundApp"),
            INIT_NO_SERVER_FOR_BACKGROUND_APP
        );
        assert_eq!(
            enum_value("EVRInitError_VRInitError_Init_HmdNotFound"),
            INIT_HMD_NOT_FOUND
        );
        assert_eq!(
            enum_value("EVRInitError_VRInitError_Init_HmdNotFoundPresenceFailed"),
            INIT_HMD_NOT_FOUND_PRESENCE_FAILED
        );
        assert_eq!(
            enum_value("ETrackedDeviceProperty_Prop_ModelNumber_String"),
            PROP_MODEL_NUMBER
        );
        assert_eq!(
            enum_value("EHiddenAreaMeshType_k_eHiddenAreaMesh_Standard"),
            HIDDEN_AREA_STANDARD
        );
    }

    #[test]
    fn the_functions_we_call_have_the_signatures_we_assume() {
        // The two mirror-texture functions, as the header declares them.
        assert!(HEADER.as_str().contains(
            "EVRCompositorError (OPENVR_FNTABLE_CALLTYPE *GetMirrorTextureD3D11)(EVREye eEye, void * pD3D11DeviceOrResource, void ** ppD3D11ShaderResourceView);"
        ));
        assert!(HEADER.as_str().contains(
            "void (OPENVR_FNTABLE_CALLTYPE *ReleaseMirrorTextureD3D11)(void * pD3D11ShaderResourceView);"
        ));
        assert!(HEADER.as_str().contains("EVREye_Eye_Left = 0"));
        assert!(HEADER.as_str().contains("EVREye_Eye_Right = 1"));
    }
}
