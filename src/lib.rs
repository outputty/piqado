#![forbid(unsafe_code)]
#![deny(clippy::wildcard_imports, clippy::await_holding_lock)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod adapters;
pub mod agents;
pub mod board;
pub mod daemon;
pub mod domain;
pub mod examples;
pub mod mcp;
pub mod ports;
pub mod schema;
pub mod services;
pub mod store;
pub mod tui;
