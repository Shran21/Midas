//! Remote-support media: what both the encoder and the transport side need.

pub mod adapt;
pub mod capture;
pub mod codec;
pub mod encoding;
pub mod files;
pub mod frame;
pub mod input;
pub mod link;
pub mod mp4;
#[cfg(feature = "webrtc")]
pub mod peer;
pub mod recording;
#[cfg(feature = "webrtc")]
pub mod run;
#[cfg(feature = "webrtc")]
pub mod session;
#[cfg(all(any(test, feature = "testing"), feature = "webrtc"))]
pub mod testing;
pub mod transfer;
#[cfg(feature = "webrtc")]
pub mod turn;
