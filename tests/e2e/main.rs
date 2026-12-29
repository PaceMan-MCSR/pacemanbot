//! End-to-end tests: the real `pacemanbot` binary against in-process mocks of
//! Discord (REST and gateway) and PaceMan (ActiveRunsService websocket,
//! UserService and live runs). Run with `cargo test --features e2e --test e2e`.

#![recursion_limit = "256"]

mod harness;

mod commands;
mod common;
mod config_errors;
mod feed;
mod finishes;
mod heads;
mod pace;
mod ping_commands;
mod ping_rules;
mod presentation;
mod role_commands;
mod whitelist;
