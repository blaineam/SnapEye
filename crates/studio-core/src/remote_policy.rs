//! What a paired phone may ask of Studio. Every door a phone comes through asks [`refusal`] before
//! the engine sees the request: the phone remote's `/api/studio` (Windows, Linux, tests) and the
//! Mac's (through the C interface). The Studio page on the computer itself is not asked.
//!
//! A phone **runs the show and edits its words**: switching, cues, titles, the mixer's levels,
//! slides, comments, starting and stopping the recording and the stream. It does **not set up the
//! computer**: nothing that names or reads a file or folder, adds a capture source or a device,
//! loads a plug-in, reaches another address on the network, touches stream keys and destinations,
//! key maps or the virtual camera, or invites someone in.
//!
//! Everything not listed here is refused, so a new press is the computer's alone until it is added.
//! Guests and unpaired devices never get here: without the remote's token nothing is answered.

use serde_json::Value;

/// Requests a phone may make.
const OPS: &[&str] = &[
    "state",
    "press",
    "set_option",
    "catalog",
    "picture",
    "thumbnail",
    "design_preview",
    // the slides remote: a named command, or a slide action (checked for files like any argument)
    "slides",
    "slides_remote",
];

/// Presses a phone may make, by exact id.
const PRESSES: &[&str] = &[
    // switching and the show's clock
    "take",
    "cut",
    "back",
    "go",
    "record",
    "standby",
    "pause",
    "pause_set",
    "pause_card_set",
    "title_off",
    "stream_start",
    "stream_stop",
    "stream_select",
    // cues, rundowns, shows and presets (saved inside the project)
    "cue_add",
    "cue_remove",
    "cue_move",
    "cue_rename",
    "cue_set_actions",
    "cue_media",
    "cue_bug",
    "cue_layout",
    "rundown_new",
    "rundown_save",
    "rundown_load",
    "rundown_delete",
    "rundown_undo",
    "rundown_redo",
    "show_add",
    "show_edit",
    "show_delete",
    "show_duplicate",
    "show_open",
    "preset_save",
    "preset_apply",
    "preset_delete",
    // titles, overlays, marks and layouts
    "design_add",
    "design_edit",
    "design_delete",
    "design_show",
    "design_hide",
    "design_layer_add",
    "design_layer_edit",
    "design_layer_delete",
    "design_layer_move",
    "design_apply_preset",
    "design_save_preset",
    "design_delete_preset",
    "overlay_add",
    "overlay_edit",
    "overlay_delete",
    "overlay_show",
    "overlay_hide",
    "bug_set",
    "bug_enable",
    "bug_clear",
    "layout_save",
    "layout_delete",
    "layout_assign",
    "layout_clear",
    "builtin_scene_add",
    "visualizer_set",
    "output_format_set",
    "output_format_clear",
    "guides_set",
    "thumbnails_watch",
    "thumbnails_unwatch",
    // clips already on the computer
    "media_play",
    "media_pause",
    "media_stop",
    "media_restart",
    "media_seek",
    "media_set_volume",
    "media_toggle",
    "media_set",
    "media_clip_add",
    "media_remove",
    "media_scene",
    // guests already invited, and comments
    "guest_admit",
    "guest_preview",
    "guest_take",
    "guest_mute",
    "guest_rename",
    "guest_remove",
    "comment_add",
    "comment_pin",
    "comment_hide",
    "comment_ban",
    "comment_show",
    "comment_clear",
    // sound
    "channel_rename",
    "plugin_bypass",
    "cleanup_bypass",
    "cleanup_feature",
    "cleanup_freeze",
    "cleanup_learn",
    "cleanup_loudness",
    "cleanup_strength",
    // automation, speech and captions
    "auto",
    "auto_layout",
    "auto_layout_resume",
    "auto_resume",
    "voice_cancel",
    "auto_arm",
    "auto_continue",
    "auto_hold",
    "auto_sensitivity",
    "auto_test",
    "auto_undo",
    "follow_arm",
    "follow_external_speech",
    "follow_load",
    "follow_sensitivity",
    "follow_undo",
    "follow_words",
    "captions_on",
    "captions_burn",
    "captions_hide",
    "captions_sidecar",
    "captions_stream",
    "captions_delay",
    "caption_position",
    "caption_size",
    "caption_say",
    "caption_correct",
    // slides and presentation
    "slides_next",
    "slides_prev",
    "slides_action",
    "pres_enable",
    "pres_program",
    "pres_goto",
    "pres_step",
    "pres_trigger",
    "pres_clear",
    "pres_countdown",
    "pres_clock_offset",
    "pres_identify",
    "pres_identify_stop",
    "pres_stage_set",
    "pres_look_apply",
    "pres_look_save",
    "pres_slide_edit",
    "pres_song_add",
    "pres_song_save",
    "pres_scripture_add",
    "pres_announce_add",
    "pres_item_move",
    "pres_item_remove",
    // cameras that are already set up
    "cam_ptz",
    "cam_ptz_stop",
    "cam_preset",
    "cam_set",
    "match_auto",
    "match_clear",
    "match_lock",
    "match_reference",
    "match_run",
    // the picture key
    "chroma_on",
    "chroma_set",
    "chroma_preset",
    "chroma_pick",
    "chroma_keyer",
];

/// Presses that carry their target in the id (`preview:wide`).
const PRESS_PREFIXES: &[&str] = &[
    "preview:",
    "layout:",
    "cue:",
    "title:",
    "overlay_toggle:",
    "media_toggle:",
    "mute:",
    "mutebus:",
    "solo:",
    "edit:",
];

const OPTIONS: &[&str] = &[
    "transition",
    "duration_ms",
    "layout_easing",
    "layout_ms",
    "pace",
    "follow_sensitivity",
];
const OPTION_PREFIXES: &[&str] = &["gain:", "pan:", "busgain:", "monitor:"];

/// Argument names that mean "a file or folder on the computer".
const FILE_KEYS: &[&str] = &[
    "path",
    "file",
    "folder",
    "image",
    "file_path",
    "thumbnail",
    "thumbnail_path",
    "keys_file",
];

/// File types the engine reads, so that a bare file name is not taken for ordinary words.
const FILE_TYPES: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "svg", "gif", "bmp", "tif", "tiff", "heic", "mp4", "m4v", "mov",
    "mkv", "webm", "avi", "wav", "mp3", "aac", "m4a", "flac", "ogg", "pdf", "pptx", "key", "odp",
    "json", "txt", "ttf", "otf", "cube",
];

/// The code a refusal carries, for a client that wants to say it its own way.
pub const CODE: &str = "computer_only";

/// Why a paired phone may not make this request, or `None` when it may.
pub fn refusal(request: &Value) -> Option<&'static str> {
    const NO: &str = "That is set up on the computer, not from a phone";
    const FILES: &str = "Files on the computer are chosen on the computer";
    let op = request["op"].as_str().unwrap_or_default();
    if !OPS.contains(&op) {
        return Some(NO);
    }
    let id = request["id"].as_str().unwrap_or_default();
    let listed = |exact: &[&str], prefixes: &[&str]| {
        exact.contains(&id)
            || prefixes
                .iter()
                .any(|p| id.len() > p.len() && id.starts_with(p))
    };
    match op {
        "press" if !listed(PRESSES, PRESS_PREFIXES) => return Some(NO),
        "set_option" if !listed(OPTIONS, OPTION_PREFIXES) => return Some(NO),
        _ => {}
    }
    // A cue that drives something outside the engine is written on the computer.
    if matches!(id, "cue_add" | "cue_set_actions") && has_host_action(request) {
        return Some(NO);
    }
    names_a_file(request).then_some(FILES)
}

/// The refusal as a reply in the wire format.
pub fn reply(why: &str) -> Value {
    serde_json::json!({"ok": false, "error": why, "code": CODE})
}

fn has_host_action(v: &Value) -> bool {
    match v {
        Value::Object(o) => {
            o.get("type").and_then(Value::as_str) == Some("host") || o.values().any(has_host_action)
        }
        Value::Array(a) => a.iter().any(has_host_action),
        _ => false,
    }
}

/// True when any argument, however deep, names a file: by its argument's name, or because the text
/// itself is a path (a title field can feed a picture layer, so the name alone is not enough).
fn names_a_file(v: &Value) -> bool {
    match v {
        Value::Object(o) => o.iter().any(|(k, inner)| {
            let named = FILE_KEYS.contains(&k.as_str())
                && inner
                    .as_str()
                    // `{logo}` takes the picture from a field, which is checked as its own text.
                    .is_some_and(|s| !s.is_empty() && !(s.starts_with('{') && s.ends_with('}')));
            named || names_a_file(inner)
        }),
        Value::Array(a) => a.iter().any(names_a_file),
        Value::String(s) => looks_like_a_path(s),
        _ => false,
    }
}

fn looks_like_a_path(s: &str) -> bool {
    let s = s.trim();
    if s.starts_with("data:") {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    let mut chars = s.chars();
    let (first, second, third) = (chars.next(), chars.next(), chars.next());
    let drive = first.is_some_and(|c| c.is_ascii_alphabetic())
        && second == Some(':')
        && matches!(third, Some('\\' | '/'));
    // "/Users/me/x" or "/etc", not "/ live /" or a lone "/".
    let rooted = first == Some('/') && second.is_some_and(|c| !c.is_whitespace() && c != '/');
    let web = lower.starts_with("http://") || lower.starts_with("https://");
    let file_type = !web
        && lower
            .rsplit_once('.')
            .is_some_and(|(stem, ext)| !stem.is_empty() && FILE_TYPES.contains(&ext))
        && (s.contains(['/', '\\']) || !s.contains(char::is_whitespace));
    drive
        || rooted
        || file_type
        || lower.starts_with("file:")
        || s.starts_with("~/")
        || s.starts_with("~\\")
        || s.starts_with("\\\\")
        || s.starts_with("//")
        || s.contains("../")
        || s.contains("..\\")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn press(id: &str, arg: Value) -> Value {
        json!({"op": "press", "id": id, "arg": arg})
    }

    #[test]
    fn a_phone_runs_the_show() {
        for id in [
            "take",
            "cut",
            "go",
            "record",
            "preview:wide",
            "mute:mic1",
            "stream_start",
        ] {
            assert_eq!(refusal(&json!({"op": "press", "id": id})), None, "{id}");
        }
        assert_eq!(refusal(&json!({"op": "state", "slim": true})), None);
        assert_eq!(
            refusal(&json!({"op": "set_option", "id": "gain:mic1", "value": -6})),
            None
        );
        // Camera moves say which way with `dir`; titles say whatever the operator likes.
        assert_eq!(
            refusal(&press("cam_ptz", json!({"camera": "c", "dir": "left"}))),
            None
        );
        for words in [
            "/ LIVE /",
            "and/or",
            "Visit snapeye.app",
            "https://example.com/a.png",
            "Take 1. Take 2.",
        ] {
            let r = press("design_edit", json!({"id": "t", "fields": {"name": words}}));
            assert_eq!(refusal(&r), None, "{words}");
        }
        assert_eq!(
            refusal(&press("design_layer_edit", json!({"image": "{logo}"}))),
            None
        );
        assert_eq!(refusal(&press("bug_set", json!({"image": ""}))), None);
    }

    #[test]
    fn a_title_field_cannot_smuggle_a_path_in() {
        for path in [
            "/Users/me/secret.png",
            "/etc",
            "~/Pictures/a",
            "C:\\Users\\me\\a",
            "\\\\server\\share",
            "file:///etc/passwd",
            "../../a",
            "photo.png",
            "Pictures/my photo.jpg",
        ] {
            let r = press("design_edit", json!({"fields": {"logo": path}}));
            assert!(refusal(&r).is_some(), "{path}");
        }
    }
}
