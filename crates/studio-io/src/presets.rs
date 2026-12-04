//! Streaming presets: for each platform, where its ingest is, what picture and bitrate it
//! recommends, and what a person needs to paste. The numbers are each service's public guidance as
//! the project understood it when written (they change; check the service's page when in doubt):
//! none of this was verified against a live account. Every preset uses a keyframe every 2 seconds
//! and AAC audio at 48 kHz stereo, which all of these accept.

use crate::broadcast::{DestKind, DestSpec};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: DestKind,
    /// The ingest address, or empty when the service gives one per event or per broadcast.
    pub url: &'static str,
    /// Where the address and key come from, in words for the card.
    pub where_to_find: &'static str,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    /// What to know before using it (limits, approvals, orientation).
    pub note: &'static str,
}

const ALL: &[Preset] = &[
    Preset {
        id: "youtube",
        name: "YouTube Live",
        kind: DestKind::Rtmp,
        url: "rtmps://a.rtmps.youtube.com:443/live2",
        where_to_find: "YouTube Studio, Go live, Stream: copy the stream key.",
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 6000,
        audio_kbps: 128,
        note: "YouTube suggests 4.5 to 9 Mbit/s for 1080p at 30 frames; 720p works at 3 to 4 Mbit/s.",
    },
    Preset {
        id: "twitch",
        name: "Twitch",
        kind: DestKind::Rtmp,
        url: "rtmps://live.twitch.tv:443/app",
        where_to_find: "Twitch Creator Dashboard, Settings, Stream: copy the primary stream key.",
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 6000,
        audio_kbps: 160,
        note: "Twitch caps video at about 6 Mbit/s; a keyframe every 2 seconds is required.",
    },
    Preset {
        id: "facebook",
        name: "Facebook Live",
        kind: DestKind::Rtmp,
        url: "rtmps://live-api-s.facebook.com:443/rtmp/",
        where_to_find: "Facebook Live Producer: copy the stream key (it works once for that live video).",
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 4000,
        audio_kbps: 128,
        note: "Facebook asks for RTMPS and at most about 4 Mbit/s at 1080p; the key changes for each live video.",
    },
    Preset {
        id: "linkedin",
        name: "LinkedIn Live",
        kind: DestKind::Rtmp,
        url: "",
        where_to_find: "LinkedIn Live (needs access approved by LinkedIn): create the event, then copy its stream URL and key.",
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 4500,
        audio_kbps: 128,
        note: "LinkedIn gives a new address and key for every event, and only approved pages and profiles can stream.",
    },
    Preset {
        id: "x",
        name: "X (Twitter)",
        kind: DestKind::Rtmp,
        url: "",
        where_to_find: "X Media Studio, Producer: create the broadcast, then copy its stream URL and key.",
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 5000,
        audio_kbps: 128,
        note: "X gives a new address and key for every broadcast, and the account needs access to Producer.",
    },
    Preset {
        id: "instagram",
        name: "Instagram Live",
        kind: DestKind::Rtmp,
        url: "rtmps://live-upload.instagram.com:443/rtmp/",
        where_to_find: "Instagram's live producer on the web (when your account has it): copy the stream key.",
        width: 720,
        height: 1280,
        fps: 30,
        video_kbps: 3500,
        audio_kbps: 128,
        note: "Instagram is tall (9 by 16): the picture is scaled to fit, so frame for a vertical screen. Not every account has the live producer.",
    },
    Preset {
        id: "rtmp",
        name: "Custom RTMP or RTMPS",
        kind: DestKind::Rtmp,
        url: "",
        where_to_find: "Your streaming service or server: the address (rtmp:// or rtmps://) and the key.",
        width: 1280,
        height: 720,
        fps: 30,
        video_kbps: 3000,
        audio_kbps: 128,
        note: "",
    },
    Preset {
        id: "srt",
        name: "Custom SRT",
        kind: DestKind::Srt,
        url: "",
        where_to_find: "The receiver's address as host:port; the key is the stream id if it uses one.",
        width: 1920,
        height: 1080,
        fps: 30,
        video_kbps: 6000,
        audio_kbps: 128,
        note: "",
    },
    Preset {
        id: "whip",
        name: "Custom WHIP",
        kind: DestKind::Whip,
        url: "",
        where_to_find: "The service's WHIP endpoint address; the key is the bearer token if it asks for one.",
        width: 1280,
        height: 720,
        fps: 30,
        video_kbps: 3000,
        audio_kbps: 128,
        note: "WHIP carries only the picture for now (the sound goes to the local backup).",
    },
];

pub fn all() -> &'static [Preset] {
    ALL
}

pub fn find(id: &str) -> Option<&'static Preset> {
    ALL.iter().find(|p| p.id == id)
}

impl Preset {
    /// A destination made from this preset (no key); `url` overrides the preset's address.
    pub fn spec(&self, dest_id: &str, name: Option<&str>, url: Option<&str>) -> DestSpec {
        let mut s = DestSpec::new(
            dest_id,
            name.unwrap_or(self.name),
            self.kind,
            url.unwrap_or(self.url),
        );
        s.width = self.width;
        s.height = self.height;
        s.fps = self.fps;
        s.video_kbps = self.video_kbps;
        s.audio_kbps = self.audio_kbps;
        s
    }
}
