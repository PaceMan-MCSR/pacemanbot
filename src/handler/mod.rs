mod event_handler_impl;
#[allow(clippy::module_inception)] // The module's main type lives in a file named after it.
mod handler;
pub use handler::Handler;
