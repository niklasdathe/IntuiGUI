//! The viewer's page in the browser (`index.html`, built with trunk): connects the feed of
//! IntuiGUI on the lathe with [`intuigui_viewer::page`].
//!
//! It speaks to the lathe twice: an `EventSource` (WHATWG HTML, "Server-sent events"),
//! which can only receive, and a `GET` of the program's text.

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
fn main() {
    web::start();
}

/// Runs in a browser only.
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    println!(
        "intuigui-viewer is a page for the browser. Switch it on in IntuiGUI: Watch on a phone."
    );
}
