mod event_handler_impl;
#[allow(clippy::module_inception)]
// Existing layout: the module's main type lives in a same-named file.
mod handler;
pub use handler::Handler;
