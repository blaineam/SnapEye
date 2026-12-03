//! AirPlay availability. See `design/STUDIO-AIRPLAY.md`: SnapEye sends to AirPlay only through the
//! Apple operating systems' own routes (native iOS/iPadOS app; on a Mac an AirPlay display is just a
//! monitor). No AirPlay sender is implemented here for Windows or Linux because the video
//! protocol needs Apple's proprietary FairPlay authentication.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    /// Listed in the output picker; the native shell provides the route.
    Available { note: &'static str },
    /// Hidden from the picker; the text is shown in the help for "Other screens".
    Unavailable { reason: &'static str },
}

pub const ALTERNATIVES: &str = "Use the browser output on a smart TV, Fire TV or tablet, Chromecast, NDI to a PC that drives the screen, a Miracast wireless display (it appears as a monitor), or an HDMI cable. Apple TV has no web browser; to reach one, use SnapEye on a Mac, iPhone or iPad with AirPlay.";

pub fn availability_for(os: &str) -> Availability {
    match os {
        "macos" => Availability::Available { note: "An AirPlay display chosen in System Settings > Displays appears in the monitor list; no separate AirPlay output is needed." },
        "ios" => Availability::Available { note: "Choose the TV with the AirPlay button; slides go to the TV as a second screen." },
        "windows" => Availability::Unavailable { reason: "AirPlay needs Apple's proprietary FairPlay handshake, which only Apple devices can do legitimately, so SnapEye on Windows cannot send to AirPlay." },
        "linux" => Availability::Unavailable { reason: "AirPlay needs Apple's proprietary FairPlay handshake, which only Apple devices can do legitimately, so SnapEye on Linux cannot send to AirPlay." },
        _ => Availability::Unavailable { reason: "AirPlay is only available from Apple devices." },
    }
}

pub fn availability() -> Availability {
    availability_for(std::env::consts::OS)
}
