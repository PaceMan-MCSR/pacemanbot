#[allow(clippy::module_inception)] // The module's main type lives in a file named after it.
mod log;
mod log_level;
pub use log::Log;
pub use log_level::LogLevel;
