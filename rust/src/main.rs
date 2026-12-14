#![windows_subsystem = "windows"]
mod canvas;
mod chrome;
mod dialogs;
mod model;
mod theme;
mod agent;
#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod perf_tests;
mod clipboard;
mod context;
mod crew;
mod export;
mod find;
mod flow;
mod frame;
mod help;
mod history;
mod icon;
mod ink;
mod library;
mod links;
mod minimap;
mod motion;
mod palette;
mod providers;
mod relay;
mod scene;
mod selection;
mod settings;
mod shapes;
mod storage;
mod terminal;
mod toast;
mod tools;
mod ux;
mod welcome;
mod workspace;
use context::{fit_image, IMAGE};
use eframe::egui::*;
use library::{short, Browser, Library};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use terminal::{Terminal, NAMES};
use canvas::sketch;
use model::*;
use theme::*;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Dialog {
    Create(bool),
    Add,
    Close(u64),
    Send(u64, u64),
    Quit,
}
struct App {
    setup: workspace::Setup,
    lib: Browser,
    data: Book,
    terms: HashMap<u64, Terminal>,
    history: Option<(Vec<Item>, Vec<(u64, u64)>)>,
    focus: Option<u64>,
    chosen: usize,
    tool: usize,
    source: Option<u64>,
    dialog: Option<Dialog>,
    pan: Vec2,
    z: f32,
    dirty: bool,
    notice: String,
    task: String,
    texture: TextureHandle,
    path: PathBuf,
    allow_exit: bool,
    shot: String,
    frames: u32,
    pending: Option<(u64, f64)>,
    /// Agent roles, handoffs and flow animations (agents feature).
    crew: crew::Crew,
    _lock: Option<fs::File>,
    /// Board editor state: selection, gestures, styles, undo history, camera glide.
    ed: selection::Editor,
    /// Design layer: prefs, toasts, palette, help, settings and overlay motion (ux.rs).
    ux: ux::Ux,
}
impl eframe::App for App {
    /// Keyboard focus moves (Tab, arrows) and scripted capture pointers (see ux.rs `input_hook`).
    fn raw_input_hook(&mut self, _: &Context, raw: &mut RawInput) {
        self.input_hook(raw);
    }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let time = ctx.input(|i| i.time);
        let r = ctx.screen_rect();
        if self.frames == 0 {
            self.fit(r);
            self.frames = 1;
        }
        self.ux_begin(ctx, r);

        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_exit
            && self.shot.is_empty()
            && self.terms.values().any(|t| !t.ended)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Quit);
            self.notice.clear();
        }
        if let Some((id, when)) = self.pending {
            if time >= when {
                self.pending = None;
                if let Some(t) = self.terms.get(&id) {
                    self.notice = match t.send(b"\r") {
                        Ok(()) => "Sent to the terminal. Check the agent response.".into(),
                        Err(e) => e,
                    };
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(45));
            }
        }
        // Overlays (palette, help, settings) block the board like dialogs do.
        let modal = self.dialog.is_some() || self.ux.overlay_open();
        let image_paste = clipboard::take();
        if !modal {
            let dropped = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            if !dropped.is_empty() {
                self.files(ctx, dropped);
            }
            if image_paste {
                self.paste_image(ctx, true);
            }
        }
        CentralPanel::default()
            .frame(Frame::NONE.fill(t().paper))
            .show(ctx, |ui| {
                self.board(ui, r, ctx);
                self.sidebar(ui, r, ctx);
            });
        if let Some(d) = self.dialog {
            self.modal(ctx, r, d, time)
        } else if !modal && self.pending.is_none() {
            if let Some(t) = self
                .focus
                .and_then(|id| self.terms.get(&id))
                .filter(|t| !t.ended)
            {
                if let Err(e) = t.keyboard(ctx) {
                    self.notice = e;
                }
            } else if !self.ux.esc_taken && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.reset();
            }
        }
        if self.dirty {
            self.history = None;
        }
        if !image_paste {
            self.service(ctx);
        }
        self.autosave(ctx);
        // Dialog motion, overlays, and `notice` turned into toasts (after service and save,
        // so their messages show this frame).
        self.ux_end(ctx, r);
        if !self.shot.is_empty() {
            // Frames can be a few ms apart: hold the last one until staged motion has settled.
            if self.frames < 144 || time > 1.8 {
                self.frames += 1;
            }
            ctx.request_repaint();
            self.capture_tick(ctx);
            self.export_capture(ctx);
            if self.capture_due(time) {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
            }
            for event in ctx.input(|i| i.events.clone()) {
                if let Event::Screenshot { image, .. } = event {
                    // A fresh FOLIO_HOME (or an installed copy) has no build folder yet.
                    let _ = fs::create_dir_all(format!("{}/build", crate::terminal::root()));
                    let mut enc = png::Encoder::new(
                        fs::File::create(format!(
                            "{}/build/{}.png",
                            crate::terminal::root(),
                            self.ux.shot_name(&self.shot)
                        ))
                        .unwrap(),
                        image.size[0] as u32,
                        image.size[1] as u32,
                    );
                    enc.set_color(png::ColorType::Rgba);
                    enc.set_depth(png::BitDepth::Eight);
                    enc.write_header()
                        .unwrap()
                        .write_image_data(
                            &image
                                .pixels
                                .iter()
                                .flat_map(|c| c.to_array())
                                .collect::<Vec<_>>(),
                        )
                        .unwrap();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}
fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let shot = args
        .next()
        .filter(|s| {
            matches!(
                s.as_str(),
                "paper"
                    | "picker"
                    | "shell"
                    | "links"
                    | "bundle"
                    | "library"
                    | "search"
                    | "rename"
                    | "trash"
                    | "export"
                    | "ink"
                    | "narrow"
                    | "agents"
                    | "agents-narrow"
                    | "agents-edit"
                    | "agents-roles"
                    | "agents-relay"
                    | "crew"
                    | "picker-crew"
                    | "install"
                    | "quit"
                    | "picker-narrow"
                    | "night"
                    | "palette"
                    | "help"
                    | "toasts"
                    | "welcome"
                    | "settings"
                    | "dialog"
                    | "hover"
                    | "tools"
                    | "connect"
                    | "connect-link"
                    | "connect-edit"
                    | "export-ink"
                    | "export-connect"
                    | "export-frames"
                    | "export-selection"
                    | "focus"
                    | "scale"
                    | "whatsnew"
                    | "frames"
                    | "find"
            )
        })
        .unwrap_or_default();
    // `<mode> narrow` captures at the minimum window size and writes <mode>-narrow.png.
    let narrow = !shot.is_empty() && std::env::args().skip(2).any(|a| a == "narrow");
    // `<mode> night` captures any design state in Night paper (writes <mode>-night.png).
    let night = !shot.is_empty() && std::env::args().skip(2).any(|a| a == "night");
    // Library loading. A real session takes the single-instance lock and loads
    // data/library.json, migrating older formats or recovering from a backup.
    let path = PathBuf::from(crate::terminal::root()).join("data/library.json");
    let start = if shot.is_empty() {
        match storage::open(&path) {
            Ok(start) => Some(start),
            Err(why) => {
                storage::refuse(why);
                return Ok(());
            }
        }
    } else {
        None
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Folio")
            .with_icon(IconData {
                rgba: icon::rgba(256),
                width: 256,
                height: 256,
            })
            .with_inner_size(if narrow || shot == "narrow" || shot.ends_with("-narrow") { [820., 580.] } else { [1220., 770.] })
            .with_min_inner_size([820., 580.]),
        ..Default::default()
    };
    eframe::run_native(
        // Window title; storage::refuse finds the open window by it.
        "Folio",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            clipboard::install(cc);
            let mut fonts = FontDefinitions::default();
            // Segoe UI for text, Segoe UI Semibold for emphasis, Cascadia Mono (or Consolas)
            // for terminals. The first file found wins; egui's bundled fonts stay as fallback.
            for (name, family, files) in [
                ("body", FontFamily::Proportional, &["segoeui"][..]),
                ("bold", FontFamily::Name("bold".into()), &["seguisb"][..]),
                ("code", FontFamily::Monospace, &["CascadiaMono", "consola"][..]),
            ] {
                let mut list = fonts.families[&if name == "code" {
                    FontFamily::Monospace
                } else {
                    FontFamily::Proportional
                }]
                    .clone();
                if let Some(bytes) = files
                    .iter()
                    .find_map(|f| fs::read(format!("C:/Windows/Fonts/{f}.ttf")).ok())
                {
                    fonts
                        .font_data
                        .insert(name.into(), FontData::from_owned(bytes).into());
                    list.insert(0, name.into());
                }
                fonts.families.insert(family, list);
            }
            fonts.font_data.insert(
                "lucide".into(),
                FontData::from_static(include_bytes!("../assets/lucide.ttf")).into(),
            );
            fonts
                .families
                .insert(FontFamily::Name("lucide".into()), vec!["lucide".into()]);
            ctx.set_fonts(fonts);
            // Look-and-feel prefs live in data/settings.json; captures use defaults.
            let mut ux = ux::Ux {
                narrow,
                night,
                ..Default::default()
            };
            if shot.is_empty() {
                let prefs_path = path.with_file_name("settings.json");
                ux.prefs = ux::Prefs::load(&prefs_path);
                ux.prefs_path = Some(prefs_path);
            }
            ux.prefs.dark = ux.prefs.dark || night || shot == "night";
            set_theme(if ux.prefs.dark { NIGHT } else { LIGHT });
            apply_visuals(ctx);
            fs::create_dir_all(&Book::default().folder)?;
            let (mut data, lock, mut notice, save) = match start {
                Some(s) => (s.book, Some(s.lock), s.notice, s.save),
                None => {
                    let mut b = Book::default();
                    b.init();
                    (b, None, String::new(), false)
                }
            };
            let bind = path.with_file_name("bind-project.json");
            let changed = lock.is_some()
                && workspace::apply_binding(&mut data, &bind).unwrap_or_else(|e| {
                    notice = format!("Project folder binding not applied: {e}");
                    false
                });
            let crew = if lock.is_some() {
                crew::Crew::load(path.with_file_name("crew.json"))
            } else {
                crew::Crew::default()
            };
            let mut app = App {
                crew,
                lib: Browser::default(),
                setup: workspace::Setup::default(),
                data,
                path,
                texture: grain(ctx),
                terms: HashMap::new(),
                history: None,
                focus: None,
                chosen: 0,
                tool: 0,
                source: None,
                dialog: None,
                pan: Vec2::ZERO,
                z: 1.,
                dirty: false,
                notice,
                task: "Use all linked references and notes for the current task.".into(),
                allow_exit: false,
                shot,
                frames: 0,
                pending: None,
                _lock: lock,
                ed: Default::default(),
                ux,
            };
            // New, migrated or recovered libraries are written on the first autosave.
            app.lib.touched = save;
            if changed {
                app.lib.touched = true;
                app.save_board();
                if !app.lib.store.pending {
                    let _ = fs::rename(&bind, bind.with_extension("applied"));
                }
            }
            app.load_images(ctx);
            if matches!(app.shot.as_str(), "library" | "search" | "rename" | "trash" | "export") {
                app.sample_library(ctx);
            }
            // Find installed agent CLIs early so the New terminal picker opens settled.
            providers::refresh(ctx);
            if matches!(app.shot.as_str(), "night" | "palette" | "toasts" | "help" | "settings") {
                for name in ["Checkout redesign", "Agent playground"] {
                    let mut page = library::Page::default();
                    page.group = app.data.library.group.clone();
                    page.project = name.into();
                    app.data.library.others.push(page);
                }
            }
            if matches!(app.shot.as_str(), "links" | "bundle" | "night" | "palette" | "toasts") {
                app.data.library.right = app.shot == "bundle";
                app.data.library.project = "Navigation study".into();
                app.data.items.clear();
                // A sample project folder, so captures never show where Folio runs from.
                app.data.folder = "C:/Projects/navigation-study".into();
                let folder = app.data.folder.clone();
                let mut note = Item::new(1, NOTE, -610., -72., folder.clone());
                note.body="Keep the same navigation bar across both layouts. Match the spacing in the first reference.".into();
                app.data.items.push(note);
                for (id, source, y) in [(2, "picker", -340.), (3, "paper", 24.)] {
                    let mut item = Item::new(id, IMAGE, -275., y, folder.clone());
                    item.body = format!("Reference {id}.png");
                    item.w = 430.;
                    item.h = 315.;
                    // Run `paper` and `picker` first; a missing capture shows as unavailable.
                    if let Ok(img) =
                        image::open(Path::new(crate::terminal::root()).join(format!("build/{source}.png")))
                    {
                        app.lib.images.insert(id, context::texture(ctx, img));
                    }
                    app.data.items.push(item);
                }
                let mut agent = Item::new(4, 1, 270., -147., folder);
                agent.w = 430.;
                agent.h = 300.;
                app.data.items.push(agent);
                app.data.links = vec![(1, 2), (1, 3), (2, 4), (3, 4)];
                app.data.next = 5;
                if app.shot == "bundle" {
                    app.review(4);
                }
            }
            if matches!(app.shot.as_str(), "ink" | "narrow") {
                app.ink_scene();
                app.data.library.hidden = app.shot == "ink";
            }
            if app.shot.starts_with("connect") {
                app.connect_scene(ctx);
            }
            if app.shot.starts_with("export-") {
                app.export_scene(ctx);
            }
            if matches!(app.shot.as_str(), "frames" | "find") {
                app.frames_scene();
            }
            if matches!(app.shot.as_str(), "picker" | "picker-narrow" | "install") {
                if let Ok(raw) = fs::read(&app.path) {
                    if let Ok(mut saved) = serde_json::from_slice::<Book>(&raw) {
                        let _ = workspace::apply_binding(&mut saved, &bind);
                        app.data.folder = saved.folder;
                        app.data.library.project = saved.library.project;
                    }
                }

                providers::warm();
                app.open_setup(false);
                if app.shot == "install" {
                    providers::simulate_missing(2);
                    app.chosen = 2;
                    app.setup.role = crew::Role::suggested(2);
                }
            }
            if app.shot.starts_with("agents") || app.shot == "quit" || app.shot == "crew" {
                app.capture_agents(ctx);
            }
            if app.shot == "shell" {
                app.data.items.truncate(1);
                app.add(3, ctx).unwrap();
                app.terms[&3].send(crew::SHELL_DEMO.as_bytes()).unwrap();
            }
            if narrow {
                app.shot.push_str("-narrow");
            }
            Ok(Box::new(app))
        }),
    )
}
#[cfg(test)]
impl App {
    /// An app with a default book and no window, for egui-driven tests.
    pub(crate) fn headless(ctx: &Context, path: PathBuf) -> Self {
        let mut data = Book::default();
        data.init();
        App {
            lib: Browser::default(),
            setup: workspace::Setup::default(),
            data,
            path,
            texture: grain(ctx),
            terms: HashMap::new(),
            history: None,
            focus: None,
            chosen: 0,
            tool: 0,
            source: None,
            dialog: None,
            pan: Vec2::ZERO,
            z: 1.,
            dirty: false,
            notice: String::new(),
            task: "Only read this file".into(),
            allow_exit: false,
            shot: String::new(),
            frames: 0,
            pending: None,
            _lock: None,
            ed: Default::default(),
            crew: crew::Crew::default(),
            ux: ux::Ux::default(),
        }
    }
}
#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn linked_pixels() {
        let mut a = Item::new(1, SKETCH, 0., 0., String::new());
        assert!(a.image().is_err());
        // Saved before styles existed: the default graphite pen.
        a.lines.push(vec![[10., 10.], [90., 90.]]);
        let red = Pen {
            color: 1,
            size: 2,
            marker: false,
        };
        a.push_stroke(vec![[150., 20.], [300., 20.]], red);
        let ochre = Pen {
            color: 2,
            size: 1,
            marker: true,
        };
        a.push_stroke(vec![[150., 120.], [300., 120.]], ochre);
        let pix = tiny_skia::Pixmap::decode_png(&a.image().unwrap()).unwrap();
        assert_eq!(pix.width(), 930);
        let at = |x, y| pix.pixel(x, y).unwrap();
        assert_eq!(at(100, 100).red(), 51, "middle of the graphite stroke");
        assert_eq!((at(450, 40).red(), at(450, 40).green()), (196, 66), "vermilion ink");
        assert_eq!(at(280, 160).red(), 255, "paper");
        // Tapered start: the edge row that is inked mid-stroke is still paper near the start.
        assert!(at(450, 35).green() < 120);
        assert!(at(304, 35).green() > 240);
        // Highlighter: a translucent ochre wash over the paper.
        let h = at(450, 240);
        assert!(h.red() > 240 && (200..245).contains(&h.green()) && (100..215).contains(&h.blue()));
    }
}
/// A headless App for egui-driven tests (no terminals, no persistence).
#[cfg(test)]
pub(crate) fn test_app(ctx: &Context) -> App {
    let mut f = FontDefinitions::default();
    for name in ["bold", "lucide"] {
        f.families.insert(
            FontFamily::Name(name.into()),
            f.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(f);
    let path = Path::new(crate::terminal::root()).join("build/qa-local");
    fs::create_dir_all(&path).unwrap();
    let mut app = App::headless(ctx, path.join("ux-test.json"));
    app.data.folder = path.display().to_string();
    app
}
/// Runs one frame through the same pipeline as `update()` (minus terminals and persistence).
#[cfg(test)]
pub(crate) fn test_frame(ctx: &Context, a: &mut App, r: Rect, events: Vec<Event>) {
    let mut raw = RawInput {
        screen_rect: Some(r),
        events,
        ..Default::default()
    };
    a.input_hook(&mut raw);
    let _ = ctx.run(
        raw,
        |ctx| {
            a.ux_begin(ctx, r);
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                a.board(ui, r, ctx);
                a.sidebar(ui, r, ctx);
            });
            if let Some(d) = a.dialog {
                a.modal(ctx, r, d, 1.)
            }
            a.ux_end(ctx, r);
        },
    );
}
#[cfg(test)]
#[test]
fn canvas_workflow() {
    let ctx = Context::default();
    let mut f = FontDefinitions::default();
    for name in ["bold", "lucide"] {
        f.families.insert(
            FontFamily::Name(name.into()),
            f.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(f);
    let path = Path::new(crate::terminal::root()).join("build/qa-local");
    fs::create_dir_all(&path).unwrap();
    let mut app = App::headless(&ctx, path.join("test.json"));
    app.data.library.hidden = true;
    app.data.items.truncate(1);
    app.data.folder = path.display().to_string();
    let r = rr(0., 0., 1220., 770.);
    let frame = |a: &mut App, events: Vec<Event>| test_frame(&ctx, a, r, events);
    let click = |a: &mut App, pos: Pos2, end: Pos2| {
        frame(a, vec![]);
        frame(a, vec![]);
        for pressed in [true, false] {
            let pos = if pressed { pos } else { end };
            frame(
                a,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::default(),
                    },
                ],
            );
            if pressed && pos != end {
                frame(a, vec![Event::PointerMoved(end)]);
            }
        }
    };
    click(&mut app, pos2(294., 28.), pos2(294., 28.));
    assert!(!app.data.library.hidden);
    click(&mut app, pos2(124., 191.), pos2(124., 191.));
    // Library options menu → move the library to the right.
    let more = app.lib.rects[&library::Target::Ui("more")].center();
    click(&mut app, more, more);
    for _ in 0..12 {
        frame(&mut app, vec![]);
    }
    let side = app.lib.rects[&library::Target::Ui("menu:side")].center();
    click(&mut app, side, side);
    assert!(app.data.library.right);
    click(&mut app, pos2(294., 28.), pos2(294., 28.));
    assert!(app.data.library.hidden);
    click(&mut app, pos2(512., 325.), pos2(600., 387.));
    assert!(!app.find(1).lines.is_empty());
    click(&mut app, pos2(1133., 31.), pos2(1133., 31.));
    assert!(app.dialog == Some(Dialog::Add));
    click(&mut app, pos2(703., 225.), pos2(703., 225.));
    assert_eq!(app.chosen, 3);
    click(&mut app, pos2(824., 132.), pos2(824., 132.));
    assert!(app.terms.contains_key(&3), "{}", app.notice);
    // Adding an item glides the camera to fit; let the 220 ms glide finish.
    for _ in 0..20 {
        frame(&mut app, vec![]);
    }
    let o = app.find(3);
    let corner =
        r.center() - vec2(0., 14.) + app.pan + vec2(o.x + o.w, o.y + o.h) * app.z - vec2(10., 10.);
    click(&mut app, corner, corner - vec2(66., 34.));
    assert!(app.find(3).w < 550.);
    // PowerShell starts slowly on busy machines and CI runners, and PSReadLine keeps keys typed
    // before a command runs for the next prompt, so wait for each step instead of sleeping.
    let wait_for = |t: &Terminal, text: &str| {
        let waited = std::time::Instant::now();
        while !t.contains(text) && waited.elapsed() < std::time::Duration::from_secs(20) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    let t = &app.terms[&3];
    wait_for(t, "PS ");
    // 4417 is printed once Read-Host is about to read (the echoed command shows only the sum).
    t.send(b"Write-Host (4000+417); $s=Read-Host; if($s.Contains('folio-sketch-')){Write-Output (70+11+1000)}\r")
        .unwrap();
    wait_for(t, "4417");
    // Substitute only the provider selector in this isolated test. PowerShell reads text without executing it.
    app.data.items.iter_mut().find(|v| v.id == 3).unwrap().kind = 1;
    app.choose_link(1);
    app.choose_link(3);
    assert!(matches!(app.dialog, Some(Dialog::Send(1, 3))));
    app.send_image(1, 3, 0.).unwrap();
    // The handoff is recorded and particles start along the link (agents feature).
    assert_eq!(app.crew.handoffs.last().map(|h| (h.agent, h.outgoing, h.summary.as_str())), Some((3, false, "1 sketch")));
    assert_eq!(app.crew.flows.len(), 1);
    std::thread::sleep(std::time::Duration::from_millis(400));
    app.terms[&3].send(b"\r").unwrap();
    wait_for(&app.terms[&3], "1081");
    assert!(app.terms[&3].contains("1081"), "{}", app.terms[&3].visible_text());
    assert!(app.data.links.contains(&(1, 3)));
    app.save_board();
    let restored: Book = serde_json::from_slice(&fs::read(&app.path).unwrap()).unwrap();
    assert_eq!(restored.links, vec![(1, 3)]);
    // An agent board edit applies as one batch, shows the banner and undoes in one step.
    let before = (app.data.items.len(), app.data.links.len());
    let ops = serde_json::json!({"ops": [["note", "From the agent", 40, 40], ["link", -1, 3]]});
    assert_eq!(app.request(&ctx, 3, &ops).unwrap()["ok"], 2);
    assert_eq!((app.data.items.len(), app.data.links.len()), (before.0 + 1, before.1 + 1));
    assert!(app.history.is_some() && app.crew.edit.is_some());
    app.dirty = false;
    frame(&mut app, vec![]);
    app.undo_agent_edit(&ctx);
    assert_eq!((app.data.items.len(), app.data.links.len()), before);
    assert!(app.history.is_none() && app.crew.edit.is_none());
    let mut note = Item::new(4, NOTE, 0., 0., String::new());
    note.body = "Match navbar on every screen".into();
    app.data.items.push(note);
    app.data.next = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64;
    let first = app.data.next;
    for color in [20u8, 90, 160] {
        let img = image::RgbaImage::from_pixel(30, 20, image::Rgba([color, 11, 21, 255]));
        app.import(
            &ctx,
            image::DynamicImage::ImageRgba8(img),
            format!("Ref {color}"),
        )
        .unwrap();
    }
    let ids = [first, first + 1, first + 2];
    for image in ids {
        app.data.links.extend([(4, image), (image, 3)]);
    }
    app.data.links.push((first + 1, first));
    app.data
        .items
        .push(Item::new(5, NOTE, 0., 0., String::new()));
    app.data.items.push(Item::new(6, 2, 0., 0., String::new()));
    app.data.links.extend([(5, 6), (first, 6)]);
    assert_eq!(
        app.data.connected(3),
        vec![1, 4, first, first + 1, first + 2]
    );
    let request = app.stage(3).unwrap();
    let file = request
        .split_whitespace()
        .find(|v| v.ends_with("context.json"))
        .unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(path.join(file)).unwrap()).unwrap();
    let nodes = manifest["items"].as_array().unwrap();
    assert_eq!(nodes.len(), 5);
    assert_eq!(
        nodes
            .iter()
            .filter(|v| v["text"] == "Match navbar on every screen")
            .count(),
        1
    );
    for n in nodes.iter().filter(|v| v["type"] == "Image") {
        assert!(path
            .join(file)
            .parent()
            .unwrap()
            .join(n["file"].as_str().unwrap())
            .is_file());
    }
    assert_eq!(nodes.iter().filter(|v| v["type"] == "Image").count(), 3);
    app.data.library.others.push(library::Page::default());
    app.data.switch(0);
    assert!(app.data.items.is_empty());
    app.data.switch(0);
    assert_eq!(app.data.connected(3).len(), 5);
    for id in ids {
        let file = app.find(id).asset();
        assert!(file.starts_with(Path::new(crate::terminal::root()).join("data/images")));
        fs::remove_file(file).unwrap();
    }
}
