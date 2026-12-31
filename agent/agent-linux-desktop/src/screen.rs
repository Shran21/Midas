//! What a session needs of a desktop, whichever way that shows itself.

use midas_agent_core::media::{
    capture::{Frame, Monitor, Rect},
    input::Event,
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub trait Eyes {
    fn monitors(&mut self) -> Result<Vec<Monitor>>;
    /// What `view` shows now, with the pointer.
    fn capture(&mut self, view: Rect) -> Result<Frame>;
}

pub trait Hands: Send {
    fn act(&mut self, events: &[Event]) -> Result<()>;
    /// Lets go of whatever is still held down.
    fn release(&mut self) -> Result<()>;
}
