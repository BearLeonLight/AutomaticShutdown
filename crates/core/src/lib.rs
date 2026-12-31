//! Platform-independent scheduling logic. Nothing here reads the clock, the
//! idle timer or the OS: callers pass those in, so every rule is testable.

pub mod config;
pub mod engine;
pub mod model;
pub mod schedule;

pub use config::{CloseAction, Config, QuitService, Settings};
pub use engine::{Effect, Engine, Event, Phase, ReminderView, TaskStatus};
pub use model::*;
