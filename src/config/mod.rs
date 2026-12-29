#[allow(clippy::module_inception)]
// Existing layout: the module's main type lives in a same-named file.
mod config;
mod consts;
mod parsers;

pub use config::Config;
pub use consts::*;
pub use parsers::*;
