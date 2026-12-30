//! Every user may create a folder below `%ProgramData%`. Whoever does so before MIDAS is
//! installed owns it for good, whatever rights are set on it later, and could change what the
//! system's own services read there. So a folder counts only when the system or its
//! administrators own it, and a new one is born with its rights.

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{PRIVATE, VISIBLE, claim, set_aside};
