//! End-to-end tests: the real `pacemanbot` binary against in-process mocks of
//! Discord (REST and gateway) and PaceMan (ActiveRunsService websocket,
//! UserService and live runs). Run with `cargo test --features e2e --test e2e`.

#![recursion_limit = "256"]

mod harness;

mod cards;
mod channel_commands;
mod commands;
mod components;
mod discord_errors;
mod events;
mod feed;
mod guilds;
mod heads;
mod leaderboard;
mod members;
mod migrate;
mod pace;
mod persistence;
mod pings;
mod process;
mod roles;
mod runner_pings;
mod util;
mod whitelist;
