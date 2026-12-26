//! The page that shows the lathe on a phone or in a browser (roadmap phase 8, issue #138).
//!
//! It draws what the operator's screen publishes ([`intuigui_bridge::feed`]) and has
//! nothing to press: no command, no field, no setting of the machine. [`page`] is
//! host-independent and tested without a browser; `main.rs` puts it on the web page.
//!
//! [`backplot`], [`design`] and [`state`] are what the operator's screen draws the same way;
//! it takes them from here, so the two cannot drift apart.

#![forbid(unsafe_code)]

pub mod backplot;
pub mod design;
pub mod glb;
pub mod machine3d;
pub mod page;
pub mod progress;
pub mod state;
