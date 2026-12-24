//! The way from the operator's screen to phones and browsers (roadmap phase 8, issue
//! #138): [`feed`] is what goes over it, [`server`] sends it out on the local network.
//!
//! It goes one way only. The operator's screen, which holds the one connection to the
//! controller, publishes a snapshot; this crate passes it on. It knows no `Controller`,
//! gets no handle to one, and reads nothing from a viewer but which file it asks for, so
//! no request can become a command.

#![forbid(unsafe_code)]

pub mod feed;
#[cfg(not(target_arch = "wasm32"))]
pub mod server;
