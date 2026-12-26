//! `intuigui`: the operator screen.
//!
//! `intuigui` runs on the mock controller (a stand-in for demos); `intuigui --linuxcnc`
//! connects to a running LinuxCNC through `linuxcncrsh` on 127.0.0.1:5007 and `halcmd`.
//! `--ini FILE` reads the port and passwords from the `linuxcncrsh` line of LinuxCNC's INI
//! file (default: port 5007 and LinuxCNC's published passwords).
//! `intuigui --setup FILE` prepares that INI file: own passwords, and LinuxCNC opens
//! IntuiGUI when it starts. `--version` prints the version.
//! `--programs DIR` lists the programs, IntuiCAM projects, parts (STEP, STL) and scans of
//! `DIR` on the program page (default: the current folder).
//! `--scans DIR` says that the lathe has a profile scanner whose program writes its
//! `profile-v1.json` files to `DIR`; `--beam-ahead MM` is how far its beam runs in front of
//! the tool plane (default: the Intui lathe's 109 mm, a design value). `--simulated-scanner`
//! stands in for one; the mock controller has it without asking.
//! `--viewer` lets phones and browsers in the network watch from the start (it can also be
//! switched on at the foot of the screen); `--viewer-port PORT` (default 8080) and
//! `--viewer-files DIR` (the built page of `crates/intuigui-viewer`) change where.
//!
//! `--models DIR` names the folder with the machines' 3D models (a `linuxcnc-lathe-sim`
//! checkout; default: the one the `--ini` file lies in).
//!
//! `--language en|de` chooses the language for this start (default: the one last chosen at
//! the foot of the screen, else the system's).
//!
//! In a browser (`trunk serve` in `crates/intuigui-app`) it runs the demo on the mock
//! controller instead, see `web.rs`.
//!
//! The desktop items below are `cfg(not(target_arch = "wasm32"))`: no processes,
//! sockets or folders in a browser.

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
fn main() {
    web::start();
}

#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use intuigui_app::IntuiGui;
#[cfg(not(target_arch = "wasm32"))]
use intuigui_app::settings::Settings;
#[cfg(not(target_arch = "wasm32"))]
use intuigui_controller::Controller;
#[cfg(not(target_arch = "wasm32"))]
use intuigui_words::{set_language, tr};

#[cfg(not(target_arch = "wasm32"))]
struct App(IntuiGui);

#[cfg(not(target_arch = "wasm32"))]
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.ui(ui);
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

/// The window without a controller, with the reason.
#[cfg(not(target_arch = "wasm32"))]
struct NoController(String);

#[cfg(not(target_arch = "wasm32"))]
impl eframe::App for NoController {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Frame::central_panel(ui.style()).show(ui, |ui| {
            intuigui_app::no_controller(ui, &self.0);
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn controller() -> Result<Box<dyn Controller>, String> {
    if std::env::args().any(|a| a == "--linuxcnc") {
        let mut config = intuigui_backend_linuxcnc::LinuxCncConfig::default();
        if let Some(ini) = option("--ini") {
            config.rsh = std::fs::read_to_string(&ini)
                .map_err(|e| e.to_string())
                .and_then(|t| intuigui_backend_linuxcnc::rsh::RshConfig::from_ini(&t))
                .map_err(|e| format!("{ini}: {e}"))?;
        }
        let c = connect(&config).map_err(|e| tr!("Cannot connect to LinuxCNC: {e}."))?;
        Ok(Box::new(c))
    } else {
        Ok(Box::new(intuigui_backend_mock::MockLathe::new(
            intuigui_backend_mock::MockConfig::modulathe_v2(),
        )))
    }
}

/// Connects as soon as LinuxCNC is up: LinuxCNC starts applications (`[APPLICATIONS]`)
/// before `linuxcncrsh`, so the first attempts find nobody listening.
#[cfg(not(target_arch = "wasm32"))]
fn connect(
    config: &intuigui_backend_linuxcnc::LinuxCncConfig,
) -> Result<intuigui_backend_linuxcnc::LinuxCnc, String> {
    const LONGEST_START: Duration = Duration::from_secs(60);
    let start = std::time::Instant::now();
    while std::net::TcpStream::connect(&config.rsh.address).is_err() {
        if start.elapsed() > LONGEST_START {
            return Err(tr!("nothing answers at {}", config.rsh.address));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    intuigui_backend_linuxcnc::LinuxCnc::connect(config).map_err(|e| e.to_string())
}

/// `--version` and `--setup FILE`, which need no window; `None` when neither is given.
#[cfg(not(target_arch = "wasm32"))]
fn without_window() -> Option<Result<(), String>> {
    if std::env::args().any(|a| a == "--version") {
        // The package's version, set by packaging/build-deb.sh.
        println!(
            "intuigui {}",
            option_env!("INTUIGUI_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
        );
        return Some(Ok(()));
    }
    if !std::env::args().any(|a| a == "--setup") {
        return None;
    }
    let Some(ini) = option("--setup") else {
        return Some(Err("usage: intuigui --setup FILE.ini".into()));
    };
    Some(prepare(std::path::Path::new(&ini)).map(|()| {
        println!(
            "{ini} is ready: LinuxCNC now has its own passwords on this machine and opens \
                 IntuiGUI when it starts. Only the file's owner can read it.\n\
                 Start it with: linuxcnc \"{ini}\""
        );
    }))
}

#[cfg(all(not(target_arch = "wasm32"), unix))]
fn prepare(ini: &std::path::Path) -> Result<(), String> {
    intuigui_backend_linuxcnc::setup::prepare(ini)
}

/// LinuxCNC runs on Linux only.
#[cfg(all(not(target_arch = "wasm32"), not(unix)))]
fn prepare(_ini: &std::path::Path) -> Result<(), String> {
    Err("--setup works on the Linux machine that runs LinuxCNC".into())
}

#[cfg(not(target_arch = "wasm32"))]
fn option(name: &str) -> Option<String> {
    std::env::args().skip_while(|a| a != name).nth(1)
}

#[cfg(not(target_arch = "wasm32"))]
fn program_dir() -> std::path::PathBuf {
    option("--programs").map_or_else(|| ".".into(), std::path::PathBuf::from)
}

#[cfg(not(target_arch = "wasm32"))]
fn model_folder() -> Option<std::path::PathBuf> {
    option("--models")
        .map(Into::into)
        .or_else(|| intuigui_app::lathe_model::folder_of(std::path::Path::new(&option("--ini")?)))
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    let saved = intuigui_app::settings::path().map(|p| Settings::load(&p));
    set_language(
        saved
            .unwrap_or_default()
            .language(option("--language").as_deref()),
    );
    match without_window().unwrap_or_else(window) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("intuigui: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// The scanner the options name. On a real controller a simulated one has to be asked for.
#[cfg(not(target_arch = "wasm32"))]
fn scanner() -> Result<Option<intuigui_app::scan_cycle::Scanner>, String> {
    use intuigui_app::scan_cycle::{INTUI_AHEAD, Scanner, Source};
    let flag = |f: &str| std::env::args().any(|a| a == f);
    if let Some(dir) = option("--scans") {
        let ahead = match option("--beam-ahead") {
            Some(t) => t
                .parse()
                .ok()
                .filter(|v: &f64| v.is_finite())
                .ok_or(format!("--beam-ahead {t}: not a length"))?,
            None => INTUI_AHEAD,
        };
        let source = Source::Folder(dir.into());
        return Ok(Some(Scanner { ahead, source }));
    }
    Ok((flag("--simulated-scanner") || !flag("--linuxcnc")).then(Scanner::simulated))
}

#[cfg(not(target_arch = "wasm32"))]
fn window() -> Result<(), String> {
    let scanner = scanner()?;
    let controller = controller();
    let failure = controller.as_ref().err().cloned();
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("IntuiGUI")
            .with_inner_size([1280.0, 800.0]),
        ..Default::default()
    };
    intuicam_view::gpu::ask_for(&mut options.wgpu_options);
    eframe::run_native(
        "IntuiGUI",
        options,
        Box::new(|cc| {
            let controller = match controller {
                Ok(controller) => controller,
                Err(reason) => {
                    intuigui_app::design::install(&cc.egui_ctx);
                    return Ok(Box::new(NoController(reason)));
                }
            };
            let mut gui = IntuiGui::with_theme_file(controller, &cc.egui_ctx);
            if let Some(path) = intuigui_app::settings::path() {
                gui.keep_settings(path);
            }
            gui.machine.set_program_dir(program_dir());
            gui.machine.set_sticks(intuigui_app::stick::watch());
            if let Some(s) = scanner {
                gui.machine.set_scanner(s);
            }
            let port = option("--viewer-port").and_then(|p| p.parse().ok());
            gui.phone
                .set_up(port, option("--viewer-files").as_deref().map(AsRef::as_ref));
            if std::env::args().any(|a| a == "--viewer") {
                gui.phone.switch_on();
            }
            if let Some(state) = &cc.wgpu_render_state {
                intuicam_view::gpu::install(&cc.egui_ctx, state);
            }
            if let Some(folder) = model_folder() {
                gui.machine.set_model_folder(folder);
            }
            Ok(Box::new(App(gui)))
        }),
    )
    .map_err(|e| e.to_string())?;
    failure.map_or(Ok(()), Err)
}
