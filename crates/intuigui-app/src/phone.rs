//! Lets phones and browsers in the workshop's network watch (roadmap phase 8, issue #138):
//! the switch and the QR code on the lathe's screen, and what the viewers get to see.
//!
//! What is published is a copy of what this screen has read; `intuigui-bridge` hands it
//! on. Nothing comes back: the server has no way to this screen or the controller. It is
//! off until the operator switches it on (or `--viewer` does), and off again after a
//! restart. The address holds a key, new every time, so only who sees the code can watch
//! (issue #155).

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Align2, Button, Color32, Rect, RichText, Ui, vec2};
use intuigui_bridge::feed::{MESSAGES, Message, MessageKind, Snapshot};
use intuigui_bridge::server::{DEFAULT_PORT, Page, Server, local_address};
use intuigui_words::tr;
use qrcodegen::{QrCode, QrCodeEcc};

use crate::design::{self, Role, space, text};
use crate::log::Kind;
use crate::machine::MachinePage;
pub use crate::twin_shapes::ToPhones;

/// The button at the foot of the screen.
#[must_use]
pub fn label() -> &'static str {
    tr!("Watch on a phone")
}

/// Where the package puts the viewer's page.
pub const PAGE_DIR: &str = "/usr/share/intuigui/viewer";

/// How often the viewers get news.
const PUBLISH_EVERY: Duration = Duration::from_millis(100);

/// Side of the QR code, points: read from an arm's length off a 10" screen.
const CODE_SIZE: f32 = 220.0;

/// The switch, and the server while it is on.
pub struct Phone {
    server: Option<Server>,
    problem: Option<String>,
    open: bool,
    port: u16,
    page_dir: PathBuf,
    published: Option<Instant>,
}

impl Default for Phone {
    fn default() -> Phone {
        Phone {
            server: None,
            problem: None,
            open: false,
            port: DEFAULT_PORT,
            page_dir: PAGE_DIR.into(),
            published: None,
        }
    }
}

/// What the viewers see of `page`.
pub fn snapshot(page: &MachinePage) -> Snapshot {
    let status = page.status().cloned();
    let mut s =
        Snapshot::new(status.ok_or_else(|| {
            tr!("The lathe's screen gets no status from its controller.").to_string()
        }));
    s.machine = page.machine_name().map(Into::into);
    s.notice = page.notice.map(|n| n().into());
    s.messages = page
        .log()
        .entries()
        .iter()
        .rev()
        .take(MESSAGES)
        .map(|e| Message {
            at_s: e.at.as_secs_f64(),
            kind: match e.kind {
                Kind::Error => MessageKind::Error,
                Kind::Message => MessageKind::Message,
                Kind::Refused => MessageKind::Refused,
            },
            text: e.text.clone(),
        })
        .collect();
    s
}

/// The address a phone opens, as text and QR code. Without the `key` the server shows nothing.
pub fn link(ip: Ipv4Addr, port: u16, key: &str) -> String {
    format!("http://{ip}:{port}/{key}/")
}

impl Phone {
    /// Another port or folder of the viewer's page than the usual ones.
    pub fn set_up(&mut self, port: Option<u16>, page_dir: Option<&Path>) {
        self.port = port.unwrap_or(self.port);
        if let Some(d) = page_dir {
            self.page_dir = d.into();
        }
    }

    /// Starts showing the lathe on the network.
    pub fn switch_on(&mut self) {
        let started = Page::load(&self.page_dir)
            .map_err(|e| tr!("The page for phones is not installed ({e})."))
            .and_then(|page| {
                Server::start(SocketAddr::from((Ipv4Addr::UNSPECIFIED, self.port)), page)
                    .map_err(|e| tr!("Phones cannot watch: {e}."))
            });
        self.published = None;
        match started {
            Ok(s) => (self.server, self.problem) = (Some(s), None),
            Err(e) => (self.server, self.problem) = (None, Some(e)),
        }
    }

    /// Ends it; phones that are watching lose the contact.
    pub fn switch_off(&mut self) {
        self.server = None;
    }

    /// The server, while it is on.
    pub fn server(&self) -> Option<&Server> {
        self.server.as_ref()
    }

    /// Why it could not be switched on.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Hands what `page` shows to the viewers.
    pub fn publish(&mut self, page: &mut MachinePage) {
        page.set_watched(self.server.is_some());
        let Some(server) = &self.server else { return };
        if self.published.is_some_and(|t| t.elapsed() < PUBLISH_EVERY) {
            return;
        }
        self.published = Some(Instant::now());
        let program = page
            .status()
            .and_then(|s| page.program_page().running(s))
            .map(|lines| lines.join("\n"));
        let (machine_3d, shapes) = page.twin_to_phones().unzip();
        let mut now = snapshot(page);
        now.machine_3d = machine_3d;
        server.publish(now, program.as_deref(), shapes.as_ref());
    }

    /// The button that opens the panel; it says when the lathe is being shown.
    pub fn button(&mut self, ui: &mut Ui) {
        let label = if self.server.is_some() {
            tr!("Watch on a phone: on")
        } else {
            label()
        };
        if ui.selectable_label(self.open, label).clicked() {
            self.open = !self.open;
        }
    }

    /// The panel with the switch and the code. It lies on the page without locking it:
    /// everything beside it can still be pressed. It stands on the left, because the
    /// buttons that pause and stop are in the middle and on the right of every page.
    pub fn panel(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        egui::Area::new(egui::Id::unique("phone"))
            .anchor(Align2::LEFT_BOTTOM, vec2(space::L, -72.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(space::M)
                    .show(ui, |ui| self.contents(ui));
            });
    }

    fn contents(&mut self, ui: &mut Ui) {
        ui.set_width(320.0);
        ui.spacing_mut().item_spacing.y = space::S;
        ui.label(RichText::new(label()).heading());
        let on = self
            .server
            .as_ref()
            .map(|s| (s.address().port(), s.key().to_string(), s.viewers()));
        match (&on, local_address()) {
            (Some((port, key, viewers)), Some(ip)) => {
                let link = link(ip, *port, key);
                ui.vertical_centered(|ui| code(ui, &link));
                ui.label(RichText::new(&link).font(text::body()));
                ui.label(
                    RichText::new(tr!(
                        "Point the phone's camera at the code. The phone has to be in the \
                         same network. Only someone with this code can watch; it is a new \
                         one every time. Watching now: {viewers}."
                    ))
                    .font(text::small()),
                );
            }
            (Some(_), None) => {
                ui.label(tr!(
                    "This computer is in no network, so no phone can reach it."
                ));
            }
            (None, _) => {
                ui.label(
                    RichText::new(tr!(
                        "Shows the machine's state, the program and the tool position on \
                         phones and computers in this network. Nobody can control the machine \
                         with it."
                    ))
                    .font(text::small()),
                );
            }
        }
        if let Some(why) = &self.problem {
            design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(why).font(text::small()).color(ink));
            });
        }
        let label = if on.is_some() {
            tr!("Stop showing")
        } else {
            tr!("Show on phones")
        };
        if wide(ui, label) {
            if on.is_some() {
                self.switch_off();
            } else {
                self.switch_on();
            }
        }
        if wide(ui, tr!("Close")) {
            self.open = false;
        }
    }
}

fn wide(ui: &mut Ui, label: &str) -> bool {
    let size = vec2(ui.available_width(), design::TOUCH_MIN);
    ui.add_sized(size, Button::new(RichText::new(label).font(text::body())))
        .clicked()
}

/// `link` as a QR code (ISO/IEC 18004), dark on light in every theme, with the four
/// modules of quiet space the standard asks for (clause **unverified**).
fn code(ui: &mut Ui, link: &str) {
    const QUIET: i32 = 4;
    let Ok(qr) = QrCode::encode_text(link, QrCodeEcc::Medium) else {
        return;
    };
    let (rect, _) = ui.allocate_exact_size(vec2(CODE_SIZE, CODE_SIZE), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, Color32::WHITE);
    #[allow(clippy::cast_precision_loss)]
    let module = CODE_SIZE / (qr.size() + 2 * QUIET) as f32;
    for y in 0..qr.size() {
        for x in 0..qr.size() {
            if qr.get_module(x, y) {
                #[allow(clippy::cast_precision_loss)]
                let at = rect.min + vec2((x + QUIET) as f32, (y + QUIET) as f32) * module;
                painter.rect_filled(
                    Rect::from_min_size(at, vec2(module, module)),
                    0.0,
                    Color32::BLACK,
                );
            }
        }
    }
}
