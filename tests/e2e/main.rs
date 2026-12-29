//! End-to-end tests: the real `pacemanbot` binary against in-process mocks of
//! Discord (REST and gateway) and PaceMan (ActiveRunsService websocket,
//! UserService and live runs). Run with `cargo test --features e2e --test e2e`.

#![recursion_limit = "256"]

mod harness;

mod cards;
mod commands;
mod feed;
mod pace;
mod pings;
mod roles;
mod runner_pings;
mod util;
mod whitelist;
