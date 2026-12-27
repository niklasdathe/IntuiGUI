//! The browser's side: the feed, the program's text, and the canvas.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use intuigui_bridge::feed::{FEED_PATH, PROGRAM_PATH, model_path};
use intuigui_viewer::{design, page::ViewerPage};
use intuigui_words::{Language, set_language, tr};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{EventSource, MessageEvent};

/// How long to wait before opening a refused feed again, seconds. A feed that breaks off
/// is opened again by the browser itself.
const RETRY_S: f64 = 3.0;

/// What has come from the lathe and is not yet on the page.
#[derive(Default)]
struct Inbox {
    events: VecDeque<String>,
    program: Option<(u64, String)>,
    asking: bool,
    shapes: Option<(u64, bool, Vec<u8>)>,
    asking_shapes: bool,
    /// The server does not take this page's key.
    refused: bool,
}

struct Feed {
    source: Option<EventSource>,
    opened: f64,
    on_message: Closure<dyn FnMut(MessageEvent)>,
    ctx: egui::Context,
    inbox: Rc<RefCell<Inbox>>,
}

impl Feed {
    fn new(ctx: egui::Context, inbox: Rc<RefCell<Inbox>>) -> Feed {
        let (repaint, events) = (ctx.clone(), inbox.clone());
        let on_message = Closure::new(move |e: MessageEvent| {
            if let Some(data) = e.data().as_string() {
                events.borrow_mut().events.push_back(data);
                repaint.request_repaint();
            }
        });
        Feed {
            source: None,
            opened: f64::NEG_INFINITY,
            on_message,
            ctx,
            inbox,
        }
    }

    fn keep_open(&mut self, now: f64) {
        let closed = self
            .source
            .as_ref()
            .is_none_or(|s| s.ready_state() == EventSource::CLOSED);
        if self.inbox.borrow().refused {
            return;
        }
        if closed && now - self.opened >= RETRY_S {
            self.opened = now;
            if self.source.is_some() {
                self.ask_why();
            }
            self.source = EventSource::new(FEED_PATH).ok();
            if let Some(s) = &self.source {
                s.set_onmessage(Some(self.on_message.as_ref().unchecked_ref()));
            }
        }
    }
}

impl Feed {
    /// An `EventSource` does not say why it was closed; the status of a `HEAD` does.
    fn ask_why(&self) {
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            if status_of(FEED_PATH).await == Some(403) {
                inbox.borrow_mut().refused = true;
                ctx.request_repaint();
            }
        });
    }
}

async fn status_of(path: &str) -> Option<u16> {
    let head = web_sys::RequestInit::new();
    head.set_method("HEAD");
    let response = web_sys::window()?.fetch_with_str_and_init(path, &head);
    let response = wasm_bindgen_futures::JsFuture::from(response).await.ok()?;
    let response: web_sys::Response = response.dyn_into().ok()?;
    Some(response.status())
}

struct App {
    page: ViewerPage,
    feed: Feed,
    inbox: Rc<RefCell<Inbox>>,
    started: web_time::Instant,
}

impl App {
    fn fetch_shapes(&self, ctx: &egui::Context, revision: u64, fine: bool) {
        if std::mem::replace(&mut self.inbox.borrow_mut().asking_shapes, true) {
            return;
        }
        let (inbox, ctx) = (self.inbox.clone(), ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let file = shapes(revision, fine).await;
            let mut inbox = inbox.borrow_mut();
            inbox.asking_shapes = false;
            // Without them the next event of the feed asks again.
            if let Some(file) = file {
                inbox.shapes = Some((revision, fine, file));
                ctx.request_repaint();
            }
        });
    }

    fn fetch_program(&self, ctx: &egui::Context, revision: u64) {
        if std::mem::replace(&mut self.inbox.borrow_mut().asking, true) {
            return;
        }
        let (inbox, ctx) = (self.inbox.clone(), ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let text = program_text(revision).await;
            let mut inbox = inbox.borrow_mut();
            inbox.asking = false;
            inbox.program = text.map(|t| (revision, t));
            ctx.request_repaint();
        });
    }
}

async fn fetch(url: &str) -> Option<web_sys::Response> {
    let response = web_sys::window()?.fetch_with_str(url);
    let response = wasm_bindgen_futures::JsFuture::from(response).await.ok()?;
    let response: web_sys::Response = response.dyn_into().ok()?;
    response.ok().then_some(response)
}

async fn shapes(revision: u64, fine: bool) -> Option<Vec<u8>> {
    let response = fetch(&model_path(revision, fine)).await?;
    let bytes = wasm_bindgen_futures::JsFuture::from(response.array_buffer().ok()?);
    Some(js_sys::Uint8Array::new(&bytes.await.ok()?).to_vec())
}

async fn program_text(revision: u64) -> Option<String> {
    let response = fetch(&format!("{PROGRAM_PATH}?revision={revision}")).await?;
    let text = wasm_bindgen_futures::JsFuture::from(response.text().ok()?);
    text.await.ok()?.as_string()
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let now = self.started.elapsed().as_secs_f64();
        self.feed.keep_open(now);
        let (events, program, shapes, refused) = {
            let mut inbox = self.inbox.borrow_mut();
            let events = std::mem::take(&mut inbox.events);
            (
                events,
                inbox.program.take(),
                inbox.shapes.take(),
                inbox.refused,
            )
        };
        if refused {
            self.page.refused();
        }
        for e in events {
            self.page.receive(&e, now);
        }
        if let Some((revision, text)) = program {
            self.page.set_program(revision, text);
        }
        if let Some((revision, fine, file)) = shapes {
            self.page.set_shapes(revision, fine, &file);
        }
        if let Some((revision, fine)) = self.page.wants_shapes() {
            self.fetch_shapes(ui.ctx(), revision, fine);
        }
        if let Some(revision) = self.page.wants_program() {
            self.fetch_program(ui.ctx(), revision);
        }
        egui::Frame::new()
            .fill(design::palette(ui.ctx()).page)
            .inner_margin(design::space::S)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                self.page.ui(ui, now);
            });
        // The age of the news grows also when nothing comes.
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}

/// Start the viewer on the `<canvas id="viewer">` of the page.
pub fn start() {
    wasm_bindgen_futures::spawn_local(async {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        // The phone's own language (HTML, `navigator.language`), not the lathe's.
        let tag = web_sys::window().and_then(|w| w.navigator().language());
        set_language(tag.and_then(|t| Language::of_tag(&t)).unwrap_or_default());
        let loading = document.get_element_by_id("loading");
        let say = |text: &str| {
            if let Some(el) = &loading {
                el.set_text_content(Some(text));
            }
        };
        let Some(canvas) = document
            .get_element_by_id("viewer")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        else {
            say(tr!("The page has no canvas."));
            return;
        };
        let mut options = eframe::WebOptions::default();
        intuicam_view::gpu::ask_for(&mut options.wgpu_options);
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                options,
                Box::new(|cc| {
                    design::install(&cc.egui_ctx);
                    if let Some(card) = &cc.wgpu_render_state {
                        intuicam_view::gpu::install(&cc.egui_ctx, card);
                    }
                    // Light or dark as the phone is.
                    intuicam_theme::set_preference(
                        &cc.egui_ctx,
                        intuicam_theme::Preference::System,
                    );
                    let inbox = Rc::new(RefCell::new(Inbox::default()));
                    Ok(Box::new(App {
                        page: ViewerPage::default(),
                        feed: Feed::new(cc.egui_ctx.clone(), inbox.clone()),
                        inbox,
                        started: web_time::Instant::now(),
                    }))
                }),
            )
            .await;
        match result {
            Ok(()) => {
                if let Some(el) = &loading {
                    el.remove();
                }
            }
            Err(e) => say(&tr!(
                "This browser cannot draw the page (it needs WebGPU or WebGL2): {e:?}"
            )),
        }
    });
}
