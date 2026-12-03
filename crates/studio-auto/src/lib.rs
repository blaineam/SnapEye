//! SnapEye Studio's automatic parts, as pure logic: voice-activity detection, the auto-director
//! with look-ahead, keyword spotting with a safe standby/resume state machine, and the pluggable
//! recogniser interface. No audio devices and no speech models here; those plug in from outside.

pub mod activity;
pub mod auto_studio;
pub mod director;
pub mod keyword;
pub mod layout_auto;
pub mod recogniser;
pub mod vad;
pub mod voice;

pub use activity::{Activity, Lookahead};
pub use auto_studio::{AutoStudio, Autopilot, PilotSurface};
pub use director::{replay, Camera, Cut, Director, DirectorConfig, Reason};
pub use keyword::{Grammar, Hypothesis, VoiceAction};
pub use layout_auto::{AutoLayout, LayoutInputs, LayoutRules};
pub use recogniser::{FakeRecogniser, Recogniser};
pub use vad::{Vad, VadConfig};
pub use voice::VoiceControl;
