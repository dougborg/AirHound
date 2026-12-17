//! AirHound library — portable surveillance detection engine.
//!
//! One of three portable layers in the AirHound toolkit (alongside the
//! [signature schema](../schemas/signatures.v1.schema.json) and
//! [companion event protocol schema](../schemas/device-message.v1.schema.json)).
//! This crate contains all scanning, filtering, and protocol logic with no
//! platform dependencies, testable on any host with `cargo test`. Platform
//! binaries (ESP32 firmware, Linux daemon, Kismet companion) are thin consumers
//! that provide radio access and output sinks.
//!
//! The library is organized in two code layers:
//! - **Layer 1** (implemented): `scanner`, `filter`, `defaults`, `protocol`,
//!   `comm`, `board` — `no_std`, no allocator, no external dependencies.
//! - **Layer 2** (planned): `gps`, `tracker`, `channel`, `export`, `wids` —
//!   behind feature gates, progressively requiring `alloc` or `std`.

#![cfg_attr(coverage_nightly, feature(coverage_attribute))]
#![cfg_attr(not(test), no_std)]

pub mod ble_data;
pub mod ble_plan;
#[cfg(any(feature = "firmware", test))]
pub mod ble_scan_control;
#[cfg(any(feature = "m5stickc", test))]
pub mod ble_transport;
pub mod board;
pub mod buttons;
pub mod comm;
pub mod defaults;
#[cfg(any(feature = "m5stickc", test))]
pub mod display_render;
pub mod fatal_marker;
pub mod filter;
#[cfg(any(feature = "firmware", test))]
pub mod health_output;
pub mod mac_index;
pub mod observations;
pub mod odid;
#[cfg(any(feature = "firmware", test))]
pub mod output_pool;
pub mod protocol;
pub mod proximity;
#[cfg(any(feature = "m5-retained-progress", test))]
pub mod retained_progress;
pub mod rules;
pub mod scanner;
pub mod serial_output;
#[cfg(any(feature = "uart-integrity-diagnostic", test))]
pub mod uart_integrity;
pub mod watchlist;

pub mod evidence;

pub mod wifi_frequency;

pub mod ble_health;
