//! About dialog and branding (F9): a centred white card with the logo,
//! name, version, tagline and website link.

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};

use crate::i18n::t;
use crate::theme;

pub const APP_NAME: &str = "CopyThat";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Must appear exactly like this (F9.2).
pub const TAGLINE: &str = "A product of BreysonLabs";
pub const WEBSITE: &str = "https://breysonlabs.in";

/// Holds the logo texture once it has been uploaded.
#[derive(Default)]
pub struct About {
    pub open: bool,
    logo: Option<(bool, egui::TextureHandle)>,
    error: Option<String>,
}

impl About {
    /// Show the dialog as a modal over the popup while `open` is true.
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let logo = self.logo(ctx);
        let mut close = false;
        let c = theme::p();
        let frame = egui::Frame::new()
            .fill(c.surface)
            .stroke(Stroke::new(1.0, c.border))
            .corner_radius(CornerRadius::same(theme::RADIUS_LG))
            .inner_margin(Margin::symmetric(28, 26))
            .shadow(theme::shadow(&c));
        let resp = egui::Modal::new(egui::Id::unique("copythat-about"))
            .frame(frame)
            .backdrop_color(egui::Color32::from_black_alpha(if c.dark {
                140
            } else {
                70
            }))
            .show(ctx, |ui| {
                ui.set_width(260.0);
                ui.vertical_centered(|ui| {
                    if let Some(tex) = &logo {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(egui::vec2(72.0, 72.0)));
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(APP_NAME)
                            .font(theme::semibold(22.0))
                            .color(c.text),
                    );
                    ui.label(
                        RichText::new(format!("v{VERSION}"))
                            .font(theme::regular(13.5))
                            .color(c.text_muted),
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(t(TAGLINE))
                            .font(theme::regular(14.0))
                            .color(c.text_muted),
                    );
                    let link = ui
                        .link(
                            RichText::new(WEBSITE)
                                .font(theme::regular(14.0))
                                .color(c.accent_text)
                                .underline(),
                        )
                        .on_hover_text(t("Open in your browser"));
                    if link.clicked() {
                        self.error = crate::win32::shell_open(WEBSITE).err();
                    }
                    if let Some(e) = &self.error {
                        ui.colored_label(c.err, e);
                    }
                    ui.add_space(14.0);
                    let close_btn = theme::primary_button(t("Close"))
                        .min_size(egui::vec2(ui.available_width(), 36.0));
                    if ui.add(close_btn).clicked() {
                        close = true;
                    }
                });
            });
        if close || resp.should_close() {
            self.open = false;
            self.error = None;
        }
    }

    fn logo(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let dark = theme::is_dark();
        if self.logo.as_ref().map(|(d, _)| *d) != Some(dark)
            && let Ok(img) = crate::icon::decode(crate::icon::logo_png(dark))
        {
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.pixels,
            );
            let tex = ctx.load_texture("copythat-logo", color, Default::default());
            self.logo = Some((dark, tex));
        }
        self.logo.as_ref().map(|(_, t)| t.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branding_text_is_exact() {
        assert_eq!(TAGLINE, "A product of BreysonLabs");
        assert_eq!(WEBSITE, "https://breysonlabs.in");
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
    }
}
