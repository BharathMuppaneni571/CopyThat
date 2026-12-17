//! About dialog and branding (F9): a centred white card with the logo,
//! name, version and tagline, whose brand name links to the website.

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};

use crate::i18n::{t, tf};
use crate::theme;
use crate::updater;

pub const APP_NAME: &str = "CopyThat";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Must appear exactly like this (F9.2).
pub const TAGLINE: &str = "A product of BreysonLabs";
pub const WEBSITE: &str = "https://breysonlabs.in";
/// The part of the tagline that links to the website.
const BRAND: &str = "BreysonLabs";

/// Holds the logo texture once it has been uploaded.
pub struct About {
    pub open: bool,
    pub update_state: updater::SharedState,
    logo: Option<(bool, egui::TextureHandle)>,
    error: Option<String>,
    /// "Update now" sent the user to the download page (no self-update here).
    manual_update: bool,
    /// "Restart now" was clicked; the app restarts into the new version.
    pub restart_requested: bool,
}

impl Default for About {
    fn default() -> Self {
        Self {
            open: false,
            update_state: updater::new_state(),
            logo: None,
            error: None,
            manual_update: false,
            restart_requested: false,
        }
    }
}

impl About {
    /// Show an error in the dialog (e.g. the restart failed).
    pub fn set_error(&mut self, e: String) {
        self.error = Some(e);
    }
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
            .corner_radius(CornerRadius::same(theme::window_radius()))
            .inner_margin(Margin::symmetric(28, 26))
            .shadow(theme::shadow(&c));
        // egui's modal backdrop is a square: it would tint the transparent
        // window corners. Dim the rounded card ourselves instead.
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::unique("copythat-about-dim"),
        ))
        .rect_filled(
            ctx.content_rect(),
            CornerRadius::same(theme::window_radius()),
            egui::Color32::from_black_alpha(if c.dark { 140 } else { 70 }),
        );
        let resp = egui::Modal::new(egui::Id::unique("copythat-about"))
            .frame(frame)
            .backdrop_color(egui::Color32::TRANSPARENT)
            .show(ctx, |ui| {
                ui.set_width(260.0);
                ui.vertical_centered(|ui| {
                    if let Some(tex) = &logo {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(egui::vec2(72.0, 72.0)));
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(APP_NAME)
                            .font(theme::semibold(theme::size::LARGE))
                            .color(c.text),
                    );
                    ui.label(
                        RichText::new(format!("v{VERSION}"))
                            .font(theme::regular(theme::size::CALLOUT))
                            .color(c.text_muted),
                    );
                    ui.add_space(10.0);
                    // "A product of BreysonLabs" with the brand name as the
                    // website link; every translation keeps the name as is.
                    let tagline = t(TAGLINE);
                    let (before, after) = tagline.split_once(BRAND).unwrap_or((tagline, ""));
                    let font = theme::regular(theme::size::BODY);
                    let width: f32 = [before, BRAND, after]
                        .iter()
                        .map(|s| {
                            ui.painter()
                                .layout_no_wrap(s.to_string(), font.clone(), c.text)
                                .size()
                                .x
                        })
                        .sum();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                        let muted =
                            |s: &str| RichText::new(s).font(font.clone()).color(c.text_muted);
                        ui.label(muted(before));
                        let link = ui
                            .link(
                                RichText::new(BRAND)
                                    .font(font.clone())
                                    .color(c.accent_text)
                                    .underline(),
                            )
                            .on_hover_text(t("Open in your browser"));
                        if link.clicked() {
                            self.error = crate::platform::shell_open(WEBSITE).err();
                        }
                        ui.label(muted(after));
                    });
                    if let Some(e) = &self.error {
                        ui.colored_label(c.err, e);
                    }

                    // Update section
                    ui.add_space(8.0);
                    let us = self.update_state.lock().unwrap().clone();
                    if us.done {
                        ui.colored_label(
                            c.accent_text,
                            t("Update installed. Restart CopyThat to use the new version."),
                        );
                        let restart = theme::primary_button(t("Restart now"))
                            .min_size(egui::vec2(ui.available_width(), 36.0));
                        if ui.add(restart).clicked() {
                            self.restart_requested = true;
                        }
                    } else if us.downloading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(t("Downloading update…"));
                        });
                    } else if let Some(ref info) = us.available {
                        ui.colored_label(
                            c.accent_text,
                            tf("New version available: v{0}", &[&info.version]),
                        );
                        let update_btn = theme::primary_button(t("Update now"))
                            .min_size(egui::vec2(ui.available_width(), 36.0));
                        if ui.add(update_btn).clicked() {
                            if updater::SELF_UPDATE {
                                updater::download_and_replace(
                                    self.update_state.clone(),
                                    ui.ctx().clone(),
                                );
                            } else {
                                self.error =
                                    crate::platform::shell_open(&updater::releases_page()).err();
                                self.manual_update = true;
                            }
                        }
                        if self.manual_update {
                            ui.label(t(
                                "Automatic updates are not available on Linux yet. The download page has been opened in your browser.",
                            ));
                        }
                    } else if us.checking {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(t("Checking for updates…"));
                        });
                    } else if us.up_to_date {
                        ui.colored_label(c.accent_text, t("You are on the latest version."));
                        let check_btn = theme::secondary_button(t("Check for updates"))
                            .min_size(egui::vec2(ui.available_width(), 36.0));
                        if ui.add(check_btn).clicked() {
                            updater::check_in_background(
                                self.update_state.clone(),
                                ui.ctx().clone(),
                            );
                        }
                    } else {
                        let check_btn = theme::secondary_button(t("Check for updates"))
                            .min_size(egui::vec2(ui.available_width(), 36.0));
                        if ui.add(check_btn).clicked() {
                            updater::check_in_background(
                                self.update_state.clone(),
                                ui.ctx().clone(),
                            );
                        }
                    }
                    if let Some(ref e) = us.error {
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
