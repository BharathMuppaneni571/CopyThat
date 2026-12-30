//! What is behind a glass window, blurred and live (Windows; elsewhere the
//! system blurs, or nothing does).

use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32};

use crate::platform::{self, BehindFeed, WindowHandle};
use crate::theme;

pub struct Behind {
    shown: Option<egui::TextureHandle>,
    /// The newest picture, until `take` shows it.
    next: Arc<Mutex<Option<egui::ColorImage>>>,
    feed: Option<BehindFeed>,
    /// The picture's colour along its top edge.
    top: Color32,
}

impl Behind {
    /// Follow what is behind `window`; each new picture repaints `ctx`.
    pub fn watch(ctx: &egui::Context, window: WindowHandle) -> Self {
        let next = Arc::<Mutex<Option<egui::ColorImage>>>::default();
        let (slot, repaint) = (next.clone(), ctx.clone());
        let feed = platform::watch_behind(window, move |img| {
            let img = theme::frost(&img, theme::is_dark());
            let size = [img.width() as usize, img.height() as usize];
            let img = egui::ColorImage::from_rgb(size, &img);
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(img);
            repaint.request_repaint();
        });
        let mut behind = Self {
            shown: None,
            next,
            feed,
            top: Color32::BLACK,
        };
        behind.take(ctx);
        behind
    }

    /// Show the newest picture.
    pub fn take(&mut self, ctx: &egui::Context) {
        let next = self.next.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(img) = next else { return };
        self.top = theme::average(img.pixels.iter().take(img.size[0]).copied());
        match &mut self.shown {
            Some(shown) => shown.set(img, egui::TextureOptions::LINEAR),
            None => {
                let options = egui::TextureOptions::LINEAR;
                self.shown = Some(ctx.load_texture("behind-glass", img, options));
            }
        }
    }

    /// Keep the last picture but stop following.
    pub fn stop(&mut self) {
        self.feed = None;
    }

    /// The window is hidden: take no pictures until [`Self::resume`].
    pub fn pause(&self) {
        if let Some(feed) = &self.feed {
            feed.pause();
        }
    }

    /// The window is about to show again: a new picture now, then follow.
    /// False if there is nothing to resume (stopped, or never followed).
    pub fn resume(&mut self, ctx: &egui::Context) -> bool {
        let Some(feed) = &self.feed else {
            return false;
        };
        feed.resume();
        self.take(ctx);
        true
    }

    /// Follow at full pace while the window has focus, slowly otherwise.
    pub fn set_active(&self, active: bool) {
        if let Some(feed) = &self.feed {
            feed.set_active(active);
        }
    }

    pub fn picture(&self) -> Option<egui::TextureId> {
        self.shown.as_ref().map(egui::TextureHandle::id)
    }

    /// The pane's colour along its top edge, once there is a picture.
    pub fn top(&self) -> Option<Color32> {
        self.shown
            .as_ref()
            .map(|_| theme::pane_color(self.top, 0.0))
    }
}
