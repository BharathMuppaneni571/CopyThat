//! About dialog and branding (F9): a centred white card with the logo,
//! name, version, tagline and website link.

use eframe::egui::{self, CornerRadius, Margin, RichText, Shadow, Stroke};

use crate::theme;

pub const APP_NAME: &str = "ClipSnip";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Must appear exactly like this (F9.2).
pub const TAGLINE: &str = "A product of BreysonLabs";
pub const WEBSITE: &str = "https://breysonlabs.in";

/// Holds the logo texture once it has been uploaded.
#[derive(Default)]
pub struct About {
    pub open: bool,
    logo: Option<egui::TextureHandle>,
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
        let frame = egui::Frame::new()
            .fill(theme::WHITE)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::symmetric(24, 22))
            .shadow(Shadow {
                offset: [0, 8],
                blur: 28,
                spread: 0,
                color: egui::Color32::from_black_alpha(45),
            });
        let resp = egui::Modal::new(egui::Id::unique("clipsnip-about"))
            .frame(frame)
            .backdrop_color(egui::Color32::from_black_alpha(70))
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
                            .color(theme::TEXT),
                    );
                    ui.label(
                        RichText::new(format!("v{VERSION}"))
                            .font(theme::regular(13.5))
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(TAGLINE)
                            .font(theme::regular(14.0))
                            .color(theme::TEXT_MUTED),
                    );
                    let link = ui
                        .link(
                            RichText::new(WEBSITE)
                                .font(theme::regular(14.0))
                                .color(theme::TEAL_DARK)
                                .underline(),
                        )
                        .on_hover_text("Open in your browser");
                    if link.clicked() {
                        self.error = crate::win32::shell_open(WEBSITE).err();
                    }
                    if let Some(e) = &self.error {
                        ui.colored_label(theme::ERR, e);
                    }
                    ui.add_space(14.0);
                    let close_btn =
                        egui::Button::new(RichText::new("Close").font(theme::semibold(14.0)))
                            .fill(theme::SLATE_SOFT)
                            .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                            .corner_radius(CornerRadius::same(8))
                            .min_size(egui::vec2(ui.available_width(), 34.0));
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
        if self.logo.is_none()
            && let Ok(img) = crate::icon::decode(crate::icon::LOGO_PNG)
        {
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.pixels,
            );
            self.logo = Some(ctx.load_texture("clipsnip-logo", color, Default::default()));
        }
        self.logo.clone()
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
