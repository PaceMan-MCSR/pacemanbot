mod event_handler_impl;
#[allow(clippy::module_inception)] // The repository names each module after its main file.
mod handler;
pub use handler::Handler;
