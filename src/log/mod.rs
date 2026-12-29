#[allow(clippy::module_inception)]
// Existing layout: the module's main type lives in a same-named file.
mod log;
mod log_level;
pub use log::Log;
pub use log_level::LogLevel;
