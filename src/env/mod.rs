#[allow(clippy::module_inception)] // The module's main type lives in a file named after it.
mod env;

pub use env::Env;
