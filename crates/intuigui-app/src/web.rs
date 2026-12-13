//! The browser preview: IntuiGUI's demo ([`intuigui_app::demo`]) started on the page's
//! canvas (`index.html`, built with trunk and deployed by `.github/workflows/pages.yml`).

use std::time::Duration;

use intuigui_app::IntuiGui;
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
        let status = |text: &str| {
            if let Some(el) = document.get_element_by_id("loading") {
                el.set_text_content(Some(text));
            }
        };
        let Some(canvas) = document
            .get_element_by_id("intuigui")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        else {
            status("IntuiGUI failed to start: the page has no canvas.");
            return;
        };
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| {
                    // The shared Intui theme, touch density; the browser has no theme file.
                    intuigui_app::design::install(&cc.egui_ctx);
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
            Err(e) => status(&format!(
                "IntuiGUI failed to start (WebGPU or WebGL2 is required): {e:?}"
            )),
        }
    });
}
