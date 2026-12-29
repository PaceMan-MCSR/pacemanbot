#[allow(clippy::module_inception)] // The repository names each module after its main file.
mod log;
mod log_level;
pub use log::Log;
pub use log_level::LogLevel;
