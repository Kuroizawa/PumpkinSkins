//! Pure-Rust core logic for PumpkinSkins (SkinsRestorer port for Pumpkin MC).
//!
//! Contains zero Pumpkin API calls so the entire crate compiles and runs unit tests
//! natively on the host as well as compiling cleanly to `wasm32-wasip2`.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::indexing_slicing
    )
)]

pub mod api;
pub mod codec;
pub mod commands;
pub mod config;
pub mod connections;
pub mod error;
pub mod gui;
pub mod event;
pub mod messages;
pub mod model;
pub mod packets;
pub mod platform;
pub mod proxy;
pub mod refresh;
pub mod storage;
pub mod utils;
pub mod update;
pub mod uuid_utils;
pub mod validation;
