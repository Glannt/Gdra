use crate::ui::i18n::tr;
use eframe::egui::{self, ColorImage, TextureOptions};
use std::{path::PathBuf, sync::mpsc::{self, Receiver, Sender}};
use crate::{
    engine::preview::{self, PreviewOutput},
    models::conversion::{Compression, OutputFormat},
    security,
    state::app_state::AppState,
    ui::{components::{details_modal, file_table, preview_panel::{PreviewData, PreviewView}, sidebar, title_bar}, i18n, pages, theme},
    utils,
};

/// Everything that changes the preview result.
type PreviewKey = (PathBuf, OutputFormat, u8, u8, Option<u32>, Option<u32>, Compression);
type PreviewMsg = (u64, PreviewKey, Result<PreviewOutput, String>);

pub struct ImageConverterApp {
    state: AppState,
    preview: Option<PreviewData>,
    preview_error: Option<String>,
    requested: Option<PreviewKey>,
    generation: u64,
    generation_done: u64,
    tx: Sender<PreviewMsg>,
    rx: Receiver<PreviewMsg>,
    view: PreviewView,
    details: Option<usize>,
    placed: bool,
    /// When to hand unused memory back to Windows (`platform::trim_memory`); see `schedule_trim`.
    trim_at: Option<std::time::Instant>,
    /// Last frame's "something is busy or shown" state, to trim once it goes quiet.
    busy: bool,
    was_minimized: bool,
    nav: usize,
    theme_mode: theme::Mode,
    lang: i18n::Choice,
    lightness: f32,
    /// Quarantine folder content shown on the Security tab.
    quarantine: Vec<security::quarantine::Entry>,
    jobs: crate::domain::jobs::Jobs,
    wheel: crate::ui::wheel::Wheel,
    signals: Receiver<crate::platform::Signal>,
    /// Tray "Pause": Explorer drags no longer open the wheel.
    paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Set by tray "Exit"; otherwise closing the window only hides it (resident app, SPEC FR-GEN-001).
    exiting: bool,
    toast: Option<pages::jobs::Toast>,
    /// SPEC FR-GEN-012: no wheel bloom/rotation.
    reduced_motion: bool,
    tray_menu: crate::ui::tray_menu::TrayMenu,
    /// Settings for the wheel: hotkey being recorded, hover delay.
    wheel_prefs: crate::ui::wheel::Prefs,
    general: pages::settings::General,
    info: Option<crate::ui::info_window::InfoWindow>,
    editor: Option<crate::ui::editor_window::EditorWindow>,
    /// Last (acrylic on, light theme, tint) given to DWM.
    backdrop: Option<(bool, bool, u8)>,
    /// False once Windows refused the Acrylic backdrop.
    backdrop_ok: bool,
    /// First-run guide (SPEC S16) still to show.
    guide: bool,
    settings_tab: usize,
    /// Hide the window on the first frame (autostart `--minimized` or the "start minimized" setting).
    hide_on_start: bool,
    prompt_seen: usize,
    ffmpeg: crate::ui::ffmpeg_prompt::FfmpegPrompt,
    /// The audio work that waits for the FFmpeg download.
    pending: Option<Pending>,
}

enum Pending { Submit(crate::domain::registry::Descriptor, crate::domain::context::FileContext, String), Retry(u64) }

impl ImageConverterApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        theme::install_fonts(&cc.egui_ctx);
        let get = |k: &str| cc.storage.and_then(|s| s.get_string(k)).unwrap_or_default();
        let lang = i18n::Choice::from_key(&get("lang"));
        i18n::set(lang.resolve());
        theme::apply(&cc.egui_ctx);
        let (tx, rx) = mpsc::channel();
        let repaint = cc.egui_ctx.clone();
        let notify: crate::platform::Notify = std::sync::Arc::new(move || repaint.request_repaint());
        let (sig_tx, signals) = mpsc::channel();
        let paused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if !crate::platform::isolated() { crate::platform::start(sig_tx, notify.clone(), paused.clone()); }
        let mut state = AppState::default();
        let saved = get("convert_format");
        if let Some(f) = OutputFormat::ALL.into_iter().find(|f| f.extension() == saved) { state.convert_format = f; }
        state.auto_scan = get("auto_scan") != "0";
        if let Some(text) = cc.storage.and_then(|s| s.get_string("presets")) { state.presets = crate::state::presets::load(&text); }
        state.scan_opts.defender = get("defender") == "1";
        state.scan_opts.clamav = get("clamav") == "1";
        state.scan_opts.deep = get("deep_scan") == "1";
        // Files/folders passed on the command line (e.g. dropped onto the .exe) are queued like a drop.
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        if !args.is_empty() { state.add_paths(args); }
        let mut app = Self { state, preview: None, preview_error: None, requested: None, generation: 0, generation_done: 0,
            tx, rx, view: PreviewView::default(), details: None,
            // eframe restores a saved window itself (and clamps it to the monitors); only centre on first launch.
            placed: cc.storage.and_then(|s| s.get_string("window")).is_some(), nav: 0, trim_at: Some(std::time::Instant::now() + std::time::Duration::from_secs(3)), busy: false, was_minimized: false,
            theme_mode: theme::Mode::from_key(&get("theme_mode")), lang, lightness: -1.0, quarantine: vec![], prompt_seen: 0, ffmpeg: Default::default(), pending: None,
            jobs: crate::domain::jobs::Jobs::new(notify), wheel: Default::default(), signals, paused, exiting: false, toast: None,
            // Off by default: Windows "Show animations" is often off on PCs where people still want the wheel to move.
            reduced_motion: get("wheel_motion_off") == "1",
            tray_menu: Default::default(), wheel_prefs: crate::ui::wheel::Prefs::load(&get),
            general: pages::settings::General::load(&get), settings_tab: 0, hide_on_start: false, info: None, editor: None, backdrop: None, backdrop_ok: true, guide: get("onboarded") != "1" };
        // Debug demo runs read the real settings; they must still show their window.
        app.hide_on_start = (app.general.start_minimized || std::env::args().any(|a| a == "--minimized")) && !crate::platform::isolated();
        // Debug demo runs keep their jobs out of the real history file.
        if !crate::platform::isolated() { app.jobs.load_history(security::data_dir().join("jobs.tsv"), app.general.history_days as u64); }
        app.apply_nav(get("tab").parse().unwrap_or(0));
        // Debug builds: open the click-mode wheel at (600, 400) on these files, to look at it without a drag.
        #[cfg(debug_assertions)]
        if let Ok(p) = std::env::var("GDRA_DEMO_WHEEL") { app.wheel.open(600, 400, false, std::env::split_paths(&p).collect()); }
        #[cfg(debug_assertions)]
        if std::env::var_os("GDRA_DEMO_MENU").is_some() { app.tray_menu.toggle(1500, 1000); }
        #[cfg(debug_assertions)]
        if let Ok(p) = std::env::var("GDRA_DEMO_INFO") { app.info = Some(crate::ui::info_window::InfoWindow::new(p.into())); }
        #[cfg(debug_assertions)]
        if let Ok(t) = std::env::var("GDRA_DEMO_TAB") { app.apply_nav(t.parse().unwrap_or(4)); app.settings_tab = std::env::var("GDRA_DEMO_SUB").ok().and_then(|s| s.parse().ok()).unwrap_or(0); }
        #[cfg(debug_assertions)]
        if let Some(s) = std::env::var("GDRA_DEMO_KEYEDIT").ok().and_then(|s| s.parse().ok()) { app.wheel_prefs.editing = Some((s, None)); }
        #[cfg(debug_assertions)]
        if let Some(s) = std::env::var("GDRA_DEMO_SEASON").ok().and_then(|s| s.parse().ok()) { app.wheel_prefs.season = s; app.wheel_prefs.apply(); }
        #[cfg(debug_assertions)]
        if let Ok(p) = std::env::var("GDRA_DEMO_EDIT") && let Some(d) = crate::domain::registry::all().into_iter().find(|d| matches!(d.op, crate::domain::registry::Op::Edit(_))) {
            app.editor = Some(crate::ui::editor_window::EditorWindow::new(d, crate::domain::context::FileContext::new([std::path::PathBuf::from(p)])));
        }
        #[cfg(debug_assertions)]
        if let Ok(p) = std::env::var("GDRA_DEMO_JOB") && let Some(d) = crate::domain::registry::all().into_iter().find(|d| d.id == "tool.image.grayscale") {
            app.jobs.submit(d, &crate::domain::context::FileContext::new([std::path::PathBuf::from(p)]), None, "demo".into());
        }
        #[cfg(debug_assertions)]
        if let Ok(p) = std::env::var("GDRA_DEMO_AUDIOJOB") && let Some(d) = crate::domain::registry::all().into_iter().find(|d| d.id == "convert.audio.mp3") {
            app.jobs.submit(d, &crate::domain::context::FileContext::new([std::path::PathBuf::from(p)]), None, "demo".into());
        }
        #[cfg(debug_assertions)]
        if let Ok(s) = std::env::var("GDRA_DEMO_PROMPT") { app.ffmpeg.demo(&s); }
        // Screenshot other languages and themes without touching the saved settings (isolated runs never save).
        #[cfg(debug_assertions)]
        if let Ok(s) = std::env::var("GDRA_DEMO_LANG") { app.lang = i18n::Choice::from_key(&s); i18n::set(app.lang.resolve()); }
        #[cfg(debug_assertions)]
        if let Ok(s) = std::env::var("GDRA_DEMO_THEME") { app.theme_mode = theme::Mode::from_key(&s); }
        app
    }

    /// Once, after the window exists: shrink it to fit the usable screen area if needed and centre it there.
    /// eframe's own `centered` ignores the title bar and taskbar, so it sits low.
    fn place_window(&mut self, ctx: &egui::Context) {
        let (outer, inner, ppp, monitor) = ctx.input(|i| { let v = i.viewport(); (v.outer_rect, v.inner_rect, v.native_pixels_per_point, v.monitor_size) });
        let (Some(outer), Some(inner), Some(ppp)) = (outer, inner, ppp) else { return; };
        let Some(work) = utils::os::work_area(ppp).or_else(|| monitor.map(|m| egui::Rect::from_min_size(egui::Pos2::ZERO, m))) else { return; };
        let chrome = outer.size() - inner.size();
        let target = outer.size().min(work.size() - egui::vec2(24.0, 24.0));
        if target != outer.size() { ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target - chrome)); }
        // Windows counts an invisible resize border (same width as the side one) below the frame; centre the visible part.
        let border = (inner.left() - outer.left()).max(0.0);
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(work.center() - egui::vec2(target.x, target.y - border) / 2.0));
        self.placed = true;
    }

    fn preview_key(&self) -> Option<PreviewKey> {
        let f = self.state.selected()?;
        let s = self.state.effective_settings();
        Some((f.path.clone(), s.format, s.quality, s.avif_speed, s.max_width, s.max_height, s.compression))
    }

    /// Re-renders the selected image (only that one) when the selection or a setting changes.
    /// Waits while the mouse is held so dragging the quality slider doesn't queue dozens of encodes.
    fn update_preview(&mut self, ctx: &egui::Context) {
        while let Ok((generation, key, result)) = self.rx.try_recv() {
            if generation != self.generation { continue; }
            match result {
                Ok(out) => {
                    let tex = |name: &str, img: &image::RgbaImage| ctx.load_texture(name,
                        ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()), TextureOptions::LINEAR);
                    let format = if key.1 == OutputFormat::Same { OutputFormat::of_path(&key.0) } else { key.1 };
                    self.preview = Some(PreviewData {
                        path: key.0, format,
                        original: tex("preview-original", &out.original),
                        compressed: out.compressed.as_ref().map(|c| tex("preview-compressed", c)),
                        input_bytes: out.input_bytes, output_bytes: out.output_bytes,
                        original_size: out.original_size, output_size: out.output_size,
                    });
                    self.preview_error = None;
                }
                Err(e) => self.preview_error = Some(e),
            }
            self.generation_done = generation;
        }

        let key = self.preview_key();
        if self.preview.as_ref().map(|p| &p.path) != key.as_ref().map(|k| &k.0) { self.preview = None; }
        if key == self.requested || ctx.input(|i| i.pointer.any_down()) { return; }
        self.requested = key.clone();
        self.generation += 1;
        self.preview_error = None;
        let Some(key) = key else { self.generation_done = self.generation; return; };
        let (tx, generation, settings) = (self.tx.clone(), self.generation, self.state.effective_settings());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let scratch = std::env::temp_dir().join(format!("pixelforge-preview-{}-{generation}", std::process::id()));
            let result = preview::render(&key.0, &settings, &scratch).map_err(|e| format!("{e:#}"));
            let _ = tx.send((generation, key, result));
            ctx.request_repaint();
        });
    }

}

impl eframe::App for ImageConverterApp {
    /// Only transparent viewports (the wheel) show this; keeps the area around the ring see-through.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] { [0.0; 4] }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if crate::platform::isolated() { return; } // never overwrite the real instance's settings
        storage.set_string("theme_mode", self.theme_mode.key().into());
        storage.set_string("lang", self.lang.key().into());
        storage.set_string("tab", self.nav.to_string());
        storage.set_string("onboarded", if self.guide { "0" } else { "1" }.into());
        storage.set_string("convert_format", self.state.convert_format.extension().into());
        let flag = |b: bool| if b { "1" } else { "0" }.to_string();
        storage.set_string("auto_scan", flag(self.state.auto_scan));
        storage.set_string("presets", crate::state::presets::save(&self.state.presets));
        storage.set_string("defender", flag(self.state.scan_opts.defender));
        storage.set_string("clamav", flag(self.state.scan_opts.clamav));
        storage.set_string("deep_scan", flag(self.state.scan_opts.deep));
        storage.set_string("wheel_motion_off", flag(self.reduced_motion));
        self.wheel_prefs.save(storage);
        self.general.save(storage);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.hide_on_start) { ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false)); }
        if !self.placed { self.place_window(&ctx); }
        self.trim(&ctx);
        self.update_theme(&ctx);
        self.update_backdrop(&ctx, frame);
        self.state.poll();
        crate::ui::wheel::REDUCED_MOTION.store(self.reduced_motion, std::sync::atomic::Ordering::Relaxed);
        self.resident(&ctx);

        let (dropped, dragging) = ctx.input(|i| (i.raw.dropped_files.clone(), !i.raw.hovered_files.is_empty()));
        if !dropped.is_empty() { self.state.add_paths(dropped.iter().map(|f| f.path().to_path_buf())); }
        self.update_preview(&ctx);

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, theme::window_bg());
        let side = egui::Rect::from_min_size(full.min, egui::vec2(196.0, full.height()));
        ui.painter().rect_filled(side, 0, theme::sidebar_bg());
        ui.painter().vline(side.right(), side.y_range(), egui::Stroke::new(1.0, theme::border()));
        let nav = ui.scope_builder(egui::UiBuilder::new().max_rect(side.shrink2(egui::vec2(10.0, 12.0))), |ui| sidebar::show(ui, self.nav, &mut self.theme_mode, &mut self.lang)).inner;
        i18n::set(self.lang.resolve());
        if let Some(i) = nav { self.apply_nav(i); }

        // The page starts under the drawn title bar; the sidebar runs to the top, its logo sits in the bar.
        let main = egui::Rect::from_min_max(egui::pos2(side.right() + 1.0, full.top() + title_bar::HEIGHT), full.max);
        let mut action = file_table::Action::None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(main), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 18, right: 18, top: 2, bottom: 12 }).show(ui, |ui| {
                    if self.nav == 2 { pages::security::show(ui, &mut self.state, &mut self.quarantine); return; }
                    if self.nav == 4 {
                        pages::settings::show(ui, pages::settings::Args { tab: &mut self.settings_tab, general: &mut self.general, theme_mode: &mut self.theme_mode,
                            lang: &mut self.lang, reduced_motion: &mut self.reduced_motion, paused: &self.paused, wheel: &mut self.wheel_prefs, jobs: &mut self.jobs, ffmpeg: &mut self.ffmpeg });
                        return;
                    }
                    if self.nav == 3 {
                        let mut notice = None;
                        pages::jobs::show(ui, &mut self.jobs, &mut notice);
                        if let Some(n) = notice { self.toast = Some(pages::jobs::Toast::Text(n, std::time::Instant::now())); }
                        return;
                    }
                    action = pages::converter::show(ui, &mut self.state, pages::converter::PageArgs {
                        preview: self.preview.as_ref(),
                        preview_loading: self.generation != self.generation_done,
                        preview_error: self.preview_error.as_deref(),
                        view: &mut self.view,
                        dragging,
                    });
                });
            });
        });
        title_bar::show(ui, full);
        if let file_table::Action::Details(i) = action { self.details = Some(i); }
        if let Some(i) = self.details { if !details_modal::show(&ctx, &mut self.state, i) { self.details = None; } }
        if self.state.quarantine_prompt.len() != self.prompt_seen {
            self.prompt_seen = self.state.quarantine_prompt.len();
            self.quarantine = security::quarantine::list(&self.state.quarantine_dir);
        }
        pages::security::prompt(&ctx, &mut self.state, &mut self.quarantine);
        if self.guide && pages::guide::show(&ctx, self.wheel_prefs.keys[0]) { self.guide = false; }

        if dragging {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-overlay")));
            let screen = ctx.content_rect();
            painter.rect_filled(screen, 0, egui::Color32::from_rgba_unmultiplied(10, 10, 12, 170));
            painter.rect_stroke(screen.shrink(12.0), 16, egui::Stroke::new(2.0, theme::accent()), egui::StrokeKind::Inside);
            painter.text(screen.center(), egui::Align2::CENTER_CENTER, tr("Drop images or folders to add them", "Thả ảnh hoặc thư mục để thêm"),
                theme::bold_font(24.0), theme::fg());
        }
        if self.state.is_running || self.state.is_scanning() || self.generation != self.generation_done {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

impl ImageConverterApp {
    /// Sidebar tabs: 0 = Compress (keep each file's format), 1 = Convert (one chosen format).
    /// Sidebar tabs: 0 = Compress (keep each file's format), 1 = Convert (one chosen format), 2 = Security.
    fn apply_nav(&mut self, i: usize) {
        self.nav = i.min(4);
        match self.nav {
            0 => self.state.set_format(OutputFormat::Same),
            1 => { let f = self.state.convert_format; self.state.set_format(f); }
            2 => self.quarantine = security::quarantine::list(&self.state.quarantine_dir),
            _ => {}
        }
    }
}

impl ImageConverterApp {
    /// Follows the chosen mode (or the OS theme) and fades between charcoal and ice-cream.
    /// Windows 11 Acrylic behind the main window while it is active; solid colour when inactive, so the effect
    /// costs nothing while Gdra sits in the background. Only calls DWM when something changed.
    /// Trims memory `ms` from now (a later request moves it; the earliest pending one wins).
    fn schedule_trim(&mut self, ms: u64) {
        let at = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        self.trim_at = Some(self.trim_at.map_or(at, |t| t.min(at)));
    }

    /// Start-up, hiding and finished work leave pages that are never touched again: give them back once things are quiet.
    fn trim(&mut self, ctx: &egui::Context) {
        let busy = self.state.is_running || self.wheel.open || self.jobs.list.iter().any(|j| j.status.active());
        if self.busy && !busy { self.schedule_trim(1500); } // work done or wheel closed
        self.busy = busy;
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        if minimized && !self.was_minimized { self.schedule_trim(500); }
        self.was_minimized = minimized;
        if let Some(at) = self.trim_at {
            let now = std::time::Instant::now();
            if now >= at { crate::platform::trim_memory(); self.trim_at = None; } else { ctx.request_repaint_after(at - now); }
        }
    }

    fn update_backdrop(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        crate::platform::snap_layouts(frame, ctx);
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        let want = self.general.acrylic && focused && self.backdrop_ok;
        let key = (want, theme::is_light(), self.general.glass_tint);
        if self.backdrop == Some(key) { return; }
        self.backdrop = Some(key);
        let ok = crate::platform::set_backdrop(frame, want, !theme::is_light());
        if want && !ok { self.backdrop_ok = false; } // Windows 10 or an older Windows 11: keep the solid colour
        theme::set_glass(if want && ok { (self.general.glass_tint as u32 * 255 / 100) as u8 } else { 255 });
    }

    fn update_theme(&mut self, ctx: &egui::Context) {
        let light = match self.theme_mode {
            theme::Mode::Light => true,
            theme::Mode::Dark => false,
            theme::Mode::System => ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Light),
        };
        let t = ctx.animate_value_with_time(egui::Id::unique("theme-lightness"), if light { 1.0 } else { 0.0 }, 0.3);
        if t != self.lightness {
            self.lightness = t;
            theme::set_lightness(t);
            theme::apply(ctx);
        }
    }
}

/// Resident-app behaviour: tray/hook signals, the wheel, jobs and the result toast.
impl ImageConverterApp {
    fn signal(&mut self, ctx: &egui::Context, s: crate::platform::Signal) {
        use crate::platform::Signal;
        use std::sync::atomic::Ordering;
            match s {
                Signal::Open { x, y, drag, files } => self.wheel.open(x, y, drag, files),
                Signal::Cycle => self.wheel.cycle(),
                Signal::Cancel => self.wheel.close(),
                Signal::DragEnded => self.wheel.drag_ended(),
                Signal::ShowWorkspace => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                Signal::ShowPage(i) => { self.apply_nav(i); self.signal(ctx, Signal::ShowWorkspace); }
                Signal::TogglePause => {
                    let now = !self.paused.fetch_xor(true, Ordering::Relaxed);
                    self.toast = Some(pages::jobs::Toast::Text(if now { tr("Wheel paused", "Đã tạm dừng vòng thao tác") } else { tr("Wheel on", "Đã bật vòng thao tác") }.into(), std::time::Instant::now()));
                }
                Signal::Exit => { self.exiting = true; ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                Signal::Menu { x, y } => self.tray_menu.toggle(x, y),
                Signal::PasteClipboard(folder) => self.paste_clipboard(folder),
            }
    }

    fn resident(&mut self, ctx: &egui::Context) {
        use crate::{platform::Signal, ui::tray_menu::Choice};
        while let Ok(s) = self.signals.try_recv() { self.signal(ctx, s); }
        let paused = self.paused.load(std::sync::atomic::Ordering::Relaxed);
        if let Some(c) = self.tray_menu.show(ctx, paused) {
            if c == Choice::Guide { self.guide = true; }
            self.signal(ctx, match c { Choice::Open => Signal::ShowWorkspace, Choice::Settings => Signal::ShowPage(4), Choice::Jobs => Signal::ShowPage(3), Choice::Guide => Signal::ShowWorkspace, Choice::TogglePause => Signal::TogglePause, Choice::Exit => Signal::Exit });
        }
        // Closing the window hides it; the app stays in the tray until "Exit".
        if ctx.input(|i| i.viewport().close_requested()) && !self.exiting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.schedule_trim(500);
        }
        if let Some(pick) = self.wheel.show(ctx) { self.run_pick(ctx, pick); }
        let ended = self.jobs.poll();
        // FFmpeg vanished after the check in `run_pick`: offer the download, then retry the failed items.
        let needs = |j: &crate::domain::jobs::Job| j.items.iter().any(|i| i.output.as_ref().is_err_and(|e| e == crate::domain::registry::NEEDS_FFMPEG));
        if let Some(&id) = ended.iter().find(|&&id| self.jobs.list.iter().any(|j| j.id == id && needs(j))) { self.ask_ffmpeg(ctx, Pending::Retry(id)); }
        if let Some(&id) = ended.last() && self.general.notifications { self.toast = Some(pages::jobs::Toast::Job(id, std::time::Instant::now())); }
        match self.ffmpeg.show(ctx) {
            Some(crate::ui::ffmpeg_prompt::Reply::Installed) => match self.pending.take() {
                Some(Pending::Submit(d, files, suffix)) => { self.jobs.submit(d, &files, None, suffix); }
                Some(Pending::Retry(id)) => { self.jobs.retry(id); }
                None => {}
            },
            Some(crate::ui::ffmpeg_prompt::Reply::Dismissed) => self.pending = None,
            None => {}
        }
        if !self.general.notifications { self.toast = None; } // Settings › General › Notifications turns every toast off
        pages::jobs::toast(ctx, &mut self.jobs, &mut self.toast);
        let edit = self.editor.as_mut().map(|w| w.show(ctx));
        match edit {
            Some(crate::ui::editor_window::Reply::Cancel) => self.editor = None,
            Some(crate::ui::editor_window::Reply::Run(d, files)) => {
                self.editor = None;
                let s = crate::domain::registry::suffix(d.op);
                self.jobs.submit(d, &files, None, if self.general.english_suffix { s.0 } else { crate::ui::i18n::pick(s.0, s.1) }.to_string());
            }
            _ => {}
        }
        let reply = self.info.as_mut().map(|w| w.show(ctx));
        match reply {
            Some(crate::ui::info_window::Reply::Close) => self.info = None,
            Some(crate::ui::info_window::Reply::StripMetadata(p)) => {
                self.info = None;
                if let Some(d) = crate::domain::registry::all().into_iter().find(|d| d.op == crate::domain::registry::Op::StripMetadata) {
                    let s = crate::domain::registry::suffix(d.op);
                    self.jobs.submit(d, &crate::domain::context::FileContext::new([p]), None, if self.general.english_suffix { s.0 } else { crate::ui::i18n::pick(s.0, s.1) }.to_string());
                }
            }
            _ => {}
        }
        if self.jobs.list.iter().any(|j| j.status.active()) { ctx.request_repaint_after(std::time::Duration::from_millis(100)); }
    }

    fn run_pick(&mut self, ctx: &egui::Context, pick: crate::ui::wheel::Pick) {
        use crate::domain::registry::{can_apply, Op};
        let note = |s: String| Some(pages::jobs::Toast::Text(s, std::time::Instant::now()));
        if let Err(why) = can_apply(&pick.op, &pick.files) { self.toast = note(format!("{}: {why}", tr("Not run", "Không chạy"))); return; }
        let items = &pick.files.items;
        let lines = |f: fn(&crate::domain::context::Item) -> String| items.iter().map(f).collect::<Vec<_>>().join("\r\n");
        match pick.op.op {
            Op::Reveal => utils::os::reveal(&items[0].path),
            Op::Info => self.info = Some(crate::ui::info_window::InfoWindow::new(items[0].path.clone())),
            Op::Edit(_) => self.editor = Some(crate::ui::editor_window::EditorWindow::new(pick.op, pick.files.clone())),
            Op::CopyPath => { ctx.copy_text(lines(|i| i.path.display().to_string())); self.toast = note(tr("Path copied", "Đã copy đường dẫn").into()); }
            Op::CopyName => { ctx.copy_text(lines(|i| i.name.clone())); self.toast = note(tr("Name copied", "Đã copy tên").into()); }
            Op::Terminal => {
                let dir = if items[0].path.is_dir() { items[0].path.clone() } else { items[0].path.parent().map(|p| p.to_path_buf()).unwrap_or_default() };
                // Arguments are passed as separate argv values, never a concatenated shell string (SPEC SEC-007).
                if std::process::Command::new("wt").arg("-d").arg(&dir).spawn().is_err() {
                    #[cfg(windows)] { use std::os::windows::process::CommandExt; let _ = std::process::Command::new("cmd").current_dir(&dir).creation_flags(0x10).spawn(); }
                }
            }
            Op::CopyTo | Op::MoveTo => {
                let Some(dest) = rfd::FileDialog::new().set_title(pick_title(pick.op.op)).pick_folder() else { return };
                if pick.op.op == Op::MoveTo {
                    let text = format!("{} {} → {}", tr("Move", "Chuyển"), items.len(), dest.display());
                    let ok = rfd::MessageDialog::new().set_title("Gdra").set_description(text).set_buttons(rfd::MessageButtons::OkCancel).show();
                    if ok != rfd::MessageDialogResult::Ok { return; }
                }
                self.jobs.submit(pick.op, &pick.files, Some(dest), String::new());
            }
            _ => {
                let s = crate::domain::registry::suffix(pick.op.op);
                let suffix = if self.general.english_suffix { s.0 } else { crate::ui::i18n::pick(s.0, s.1) }.to_string();
                // A fresh search, so a PATH install made while Gdra runs is found.
                if matches!(pick.op.op, Op::Audio(_)) && { crate::media::ffmpeg::forget(); crate::media::ffmpeg::cached().is_none() } {
                    self.ask_ffmpeg(ctx, Pending::Submit(pick.op, pick.files.clone(), suffix));
                    return;
                }
                self.jobs.submit(pick.op, &pick.files, None, suffix);
            }
        }
    }
}

impl ImageConverterApp {
    /// Opens the download prompt in the main window; it may be hidden, since the wheel works from Explorer.
    fn ask_ffmpeg(&mut self, ctx: &egui::Context, then: Pending) {
        self.pending = Some(then);
        self.ffmpeg.open = true;
        self.signal(ctx, crate::platform::Signal::ShowWorkspace);
    }
}

fn pick_title(op: crate::domain::registry::Op) -> &'static str {
    if op == crate::domain::registry::Op::MoveTo { tr("Move to folder", "Chuyển tới thư mục") } else { tr("Copy to folder", "Copy tới thư mục") }
}

impl ImageConverterApp {
    /// S18: the clipboard image or text becomes a file in the Explorer folder in front (desktop otherwise).
    fn paste_clipboard(&mut self, folder: Option<std::path::PathBuf>) {
        use crate::domain::exec;
        let note = |s: String| Some(pages::jobs::Toast::Text(s, std::time::Instant::now()));
        let Some(dir) = folder else { self.toast = note(tr("Open a folder in Explorer first", "Hãy mở một thư mục trong Explorer trước").into()); return };
        let saved = match crate::platform::clipboard_content() {
            Some(crate::platform::Clip::Image(img)) => exec::save_clipboard_image(&img, &dir),
            Some(crate::platform::Clip::Text(t)) => exec::save_clipboard_text(&t, &dir),
            None => { self.toast = note(tr("Nothing to save: copy an image or text", "Không có gì để lưu: hãy copy ảnh hoặc chữ").into()); return }
        };
        self.toast = note(match saved {
            Ok((p, _)) => format!("{} {}", tr("Saved", "Đã lưu"), p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            Err(e) => format!("{}: {e}", tr("Not saved", "Không lưu được")),
        });
    }
}
