//! End-to-end tests: the real `pacemanbot` binary against in-process mocks of
//! Discord (REST and gateway) and PaceMan (ActiveRunsService websocket,
//! UserService and live runs). Run with `cargo test --features e2e --test e2e`.

#![recursion_limit = "256"]

mod harness;

mod channel_commands;
mod commands;
mod common;
mod components;
mod config_errors;
mod discord_errors;
mod events;
mod feed;
mod finishes;
mod guilds;
mod head_faults;
mod heads;
mod leaderboard;
mod members;
mod migrate;
mod pace;
mod persistence;
mod ping_commands;
mod ping_rules;
mod presentation;
mod process;
mod role_commands;
mod whitelist;
