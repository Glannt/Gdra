//! Spike: does eframe keep calling update() (and drawing child viewports) while the root window is hidden?
use eframe::egui;
use std::time::{Duration, Instant};

struct App { start: Instant, frames_hidden: u32, child_frames: u32, hid: bool }

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let t = self.start.elapsed();
        if t > Duration::from_millis(800) && !self.hid { ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false)); self.hid = true; }
        if self.hid { self.frames_hidden += 1; }
        if self.hid && t < Duration::from_millis(2500) {
            let child = &mut self.child_frames;
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("wheel"),
                egui::ViewportBuilder::default().with_inner_size([200.0, 200.0]).with_position([50.0, 50.0]).with_decorations(false)
                    .with_transparent(true).with_always_on_top().with_taskbar(false).with_active(false),
                |ctx, _| { *child += 1; egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| { ui.painter().circle_filled(egui::pos2(100.0, 100.0), 90.0, egui::Color32::from_rgba_unmultiplied(30, 160, 90, 200)); }); });
        }
        if t > Duration::from_millis(3000) {
            println!("hidden-root frames: {}, child frames: {}", self.frames_hidden, self.child_frames);
            std::process::exit(0);
        }
    }
}

fn main() -> eframe::Result {
    eframe::run_native("spike", eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([300.0, 200.0]), ..Default::default() },
        Box::new(|cc| {
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || loop { std::thread::sleep(Duration::from_millis(50)); ctx.request_repaint(); }); // stands in for the hook thread
            Ok(Box::new(App { start: Instant::now(), frames_hidden: 0, child_frames: 0, hid: false }))
        }))
}
