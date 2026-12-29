//! End-to-end tests: the real `pacemanbot` binary against in-process mocks of
//! Discord (REST and gateway) and PaceMan (ActiveRunsService websocket,
//! UserService and live runs). Run with `cargo test --features e2e --test e2e`.

#![recursion_limit = "256"]

mod harness;

mod commands;
mod components;
mod config_cases;
mod discord_errors;
mod events;
mod feed_cases;
mod finishes;
mod guilds;
mod heads;
mod members;
mod pace;
mod ping_rules;
mod presentation;
mod process;
mod role_commands;
mod runner_commands;
mod whitelist;
