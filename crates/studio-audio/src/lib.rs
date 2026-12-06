//! SnapEye Studio's audio maths, as pure logic: decibels and pan law, a mixer graph with buses,
//! meters and soft clipping, delay lines for the program delay and latency compensation, and the
//! description of plugin chains with the interface a plugin host implements. No audio devices and
//! no plugin host here; those are platform work that plugs into these interfaces.

pub mod clip;
pub mod db;
pub mod delay;
pub mod demo;
pub mod meter;
pub mod mixer;
pub mod plugin;
pub mod track;

pub use mixer::{Bus, BusSend, Channel, Mixer, Stereo};
pub use plugin::{Chain, ChainSpec, PluginFormat, PluginHost, PluginInstance, SlotSpec};
