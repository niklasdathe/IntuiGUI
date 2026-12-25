//! The browser preview: IntuiGUI's demo ([`intuigui_app::demo`]) started on the page's
//! canvas (`index.html`, built with trunk and deployed by `.github/workflows/pages.yml`).

use std::time::Duration;

use intuigui_app::IntuiGui;
use intuigui_words::{Language, set_language, tr};
use wasm_bindgen::JsCast;

struct App(IntuiGui);

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.ui(ui);
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

/// Start the demo on the `<canvas id="intuigui">` of the page.
pub fn start() {
    wasm_bindgen_futures::spawn_local(async {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        // as the browser is set (HTML, `navigator.language`)
        let tag = web_sys::window().and_then(|w| w.navigator().language());
        set_language(tag.and_then(|t| Language::of_tag(&t)).unwrap_or_default());
        let status = |text: &str| {
            if let Some(el) = document.get_element_by_id("loading") {
                el.set_text_content(Some(text));
            }
        };
        let Some(canvas) = document
            .get_element_by_id("intuigui")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        else {
            status(tr!("IntuiGUI failed to start: the page has no canvas."));
            return;
        };
        let mut options = eframe::WebOptions::default();
        intuicam_view::gpu::ask_for(&mut options.wgpu_options);
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                options,
                Box::new(|cc| {
                    // The shared Intui theme, touch density; the browser has no theme file.
                    intuigui_app::design::install(&cc.egui_ctx);
                    if let Some(state) = &cc.wgpu_render_state {
                        intuicam_view::gpu::install(&cc.egui_ctx, state);
                    }
                    Ok(Box::new(App(intuigui_app::demo::demo_app())))
                }),
            )
            .await;
        match result {
            Ok(()) => {
                if let Some(el) = document.get_element_by_id("loading") {
                    el.remove();
                }
            }
            Err(e) => status(&tr!(
                "IntuiGUI failed to start (WebGPU or WebGL2 is required): {e:?}"
            )),
        }
    });
}
