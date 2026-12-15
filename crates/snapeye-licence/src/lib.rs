//! The SnapEye Studio plan outside the stores: Windows, Linux and the direct (DMG) Mac build.
//!
//! The licensing service (`licensed.wemiller.com`) is the source of truth. This crate holds the
//! licence it issues (`SNP1.<claims>.<signature>`), verifies it **offline** against the Ed25519 keys
//! pinned in `endpoints.json` (a copy of `Licensing/clients/endpoints.json`), refreshes it in the
//! background, sends the person to Stripe Checkout in their browser, claims what they bought, and
//! turns all of it into one grant for the engine (`StudioState::set_entitlement`). The engine
//! decides what a plan allows; nothing here ever touches a recording or a project.
//!
//! Plain capture never calls this crate. Design: `design/studio-paid.md`.

pub mod b64u;
pub mod grant;
pub mod http;
pub mod service;
pub mod store;
pub mod verify;

pub use service::{Config, Manager, Outcome, PlanInfo};
