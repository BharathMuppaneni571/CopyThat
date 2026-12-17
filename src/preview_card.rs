//! The card that previews a copied text or a note: on hover, when the row
//! is cut off, and larger as Quick Look (Ctrl+Y, ⌘Y on macOS). It fits the
//! kind of copy: a link shows its site, code shows in a code font with line
//! numbers, a note shows its color, labels and reminder.

use chrono::{DateTime, Utc};
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, vec2};

use crate::i18n::{t, tf};
use crate::notes::{Note, NoteColor};
use crate::smart;
use crate::store::{self, Entry};
use crate::theme;

/// Most characters a card lays out; the rest is cut with "…".
const MAX_CHARS: usize = 20_000;

/// What the card shows its content as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Link,
    Code,
    Note,
}

/// Everything a card shows, taken from an entry or a note.
pub struct Content<'a> {
    pub kind: Kind,
    /// The app the copy came from, when known.
    pub source: Option<&'a str>,
    pub when: DateTime<Utc>,
    /// A note's title.
    pub title: Option<String>,
    pub color: Option<NoteColor>,
    pub labels: &'a [String],
    pub remind_at: Option<DateTime<Utc>>,
    /// The text below the title.
    pub text: String,
}

impl<'a> Content<'a> {
    pub fn of_entry(entry: &'a Entry) -> Self {
        Content {
            kind: kind_of(&entry.text),
            source: entry.source_app.as_deref(),
            when: entry.updated_at,
            title: None,
            color: None,
            labels: &[],
            remind_at: None,
            text: entry.text.clone(),
        }
    }

    pub fn of_note(note: &'a Note) -> Self {
        let title = note.display_title().map(str::to_string);
        // Without a title of its own, the first line is the title: leave it
        // out of the body once.
        let mut skipped = !note.title.trim().is_empty();
        let body: Vec<&str> = note
            .text
            .lines()
            .filter(|l| {
                if !skipped && Some(l.trim()) == title.as_deref() {
                    skipped = true;
                    return false;
                }
                true
            })
            .collect();
        Content {
            kind: Kind::Note,
            source: None,
            when: note.updated_at,
            title,
            color: note.color,
            labels: &note.labels,
            remind_at: note.remind_at,
            text: body.join("\n").trim().to_string(),
        }
    }
}

/// A single web address is a link; text that reads like code is code.
pub fn kind_of(text: &str) -> Kind {
    let t = text.trim();
    if !t.contains(char::is_whitespace) && smart::has_link(t) {
        Kind::Link
    } else if smart::looks_like_code(t) {
        Kind::Code
    } else {
        Kind::Text
    }
}

/// "github.com" and "/BharathMuppaneni571/CopyThat" from a web address.
pub fn link_parts(url: &str) -> (String, String) {
    let u = url.trim();
    let rest = ["https://", "http://"]
        .iter()
        .find_map(|s| {
            u.get(..s.len())
                .filter(|p| p.eq_ignore_ascii_case(s))
                .map(|_| &u[s.len()..])
        })
        .unwrap_or(u);
    let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..split].trim_start_matches("www.").to_string();
    let path = rest[split..].trim_end_matches('/').to_string();
    (host, path)
}

/// "132 characters · 2 lines".
pub fn stats(text: &str) -> String {
    let chars = text.chars().count();
    let lines = text.trim_end().lines().count().max(1);
    let lines = if lines == 1 {
        t("1 line").to_string()
    } else {
        tf("{0} lines", &[&lines])
    };
    format!("{} · {}", tf("{0} characters", &[&chars]), lines)
}

/// "firefox" → "Firefox".
fn app_label(app: &str) -> String {
    let mut c = app.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The card's inside: header, body (scrolling past `body_max_h`) and
/// footer, `width` wide. `hint` is the shortcut shown at the footer's right.
pub fn show(
    ui: &mut egui::Ui,
    content: &Content<'_>,
    width: f32,
    body_max_h: f32,
    hint: (&str, &str),
    id_salt: egui::IdSalt,
) {
    let c = theme::p();
    ui.set_width(width);
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);

    // Header: what it is and where it came from, and when.
    ui.horizontal(|ui| {
        let (icon, kind_label): (theme::IconPainter, &str) = match content.kind {
            Kind::Link => (theme::icon_link, t("Link")),
            Kind::Code => (theme::icon_code, t("Code")),
            Kind::Note => (theme::icon_note, t("Note")),
            Kind::Text => (theme::icon_copy, t("Text")),
        };
        let (r, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
        icon(ui, r, c.text_muted);
        let label = content
            .source
            .map(app_label)
            .unwrap_or_else(|| kind_label.to_string());
        ui.label(muted(label, theme::size::SECONDARY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(muted(
                store::clock_time(content.when),
                theme::size::SECONDARY,
            ));
        });
    });
    hairline(ui, c.border);

    // Code keeps its lines whole and scrolls sideways instead.
    let scroll = if content.kind == Kind::Code {
        egui::ScrollArea::both()
    } else {
        egui::ScrollArea::vertical()
    };
    scroll
        .id_salt(id_salt)
        .max_height(body_max_h)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(width);
            body(ui, content, width);
        });

    hairline(ui, c.border);
    ui.horizontal(|ui| {
        ui.label(muted(stats(&content.text), theme::size::CAPTION));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(muted(hint.1.to_string(), theme::size::CAPTION));
            ui.label(
                RichText::new(hint.0)
                    .font(theme::semibold(theme::size::CAPTION))
                    .color(c.text_muted.lerp_to_gamma(c.text, 0.35)),
            );
        });
    });
}

fn body(ui: &mut egui::Ui, content: &Content<'_>, width: f32) {
    let c = theme::p();
    let text = store::truncate_chars(&content.text, MAX_CHARS);
    match content.kind {
        Kind::Link => {
            let (host, path) = link_parts(&text);
            ui.label(
                RichText::new(host)
                    .font(theme::semibold(theme::size::BODY))
                    .extra_letter_spacing(theme::tracking(theme::size::BODY))
                    .color(c.text),
            );
            if !path.is_empty() {
                ui.add(egui::Label::new(muted(path, theme::size::SECONDARY)).wrap());
            }
        }
        Kind::Code => code_block(ui, &text, width),
        Kind::Note => {
            ui.horizontal(|ui| {
                if let Some(color) = content.color {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter()
                        .circle_filled(r.center(), 4.0, theme::note_color(color));
                }
                let title = content.title.clone().unwrap_or_default();
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .font(theme::semibold(theme::size::BODY))
                            .extra_letter_spacing(theme::tracking(theme::size::BODY))
                            .color(c.text),
                    )
                    .wrap(),
                );
                if let Some(at) = content.remind_at {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        reminder_chip(ui, at);
                    });
                }
            });
            if !content.labels.is_empty() {
                let labels: Vec<String> = content.labels.iter().map(|l| format!("#{l}")).collect();
                ui.label(muted(labels.join("  "), theme::size::CAPTION));
            }
            if !text.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(theme::regular(theme::size::CALLOUT))
                            .color(c.text),
                    )
                    .wrap(),
                );
            }
        }
        Kind::Text => {
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .font(theme::regular(theme::size::CALLOUT))
                        .color(c.text),
                )
                .wrap(),
            );
        }
    }
}

/// Code in a monospace font on a soft well, with muted line numbers.
fn code_block(ui: &mut egui::Ui, text: &str, width: f32) {
    let c = theme::p();
    let font = egui::FontId::monospace(12.0);
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let digits = lines.len().max(1).to_string().len();
    let mut job = egui::text::LayoutJob::default();
    for (i, line) in lines.iter().enumerate() {
        job.append(
            &format!("{:>digits$}  ", i + 1),
            0.0,
            egui::TextFormat::simple(font.clone(), c.text_muted.gamma_multiply(0.8)),
        );
        let end = if i + 1 < lines.len() { "\n" } else { "" };
        job.append(
            &format!("{}{end}", line.replace('\t', "    ")),
            0.0,
            egui::TextFormat::simple(font.clone(), c.text),
        );
    }
    let well = if c.dark { c.surface } else { c.card };
    egui::Frame::new()
        .fill(well)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_min_width(width - 16.0);
            ui.add(egui::Label::new(job).extend());
        });
}

/// A note's reminder time on a soft accent chip.
fn reminder_chip(ui: &mut egui::Ui, at: DateTime<Utc>) {
    let c = theme::p();
    let g = ui.painter().layout_no_wrap(
        store::clock_time(at),
        theme::regular(theme::size::CAPTION),
        c.accent_text,
    );
    let size = vec2(g.size().x + 26.0, 18.0);
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(r, CornerRadius::same((size.y / 2.0) as u8), c.accent_soft);
    let icon =
        egui::Rect::from_center_size(egui::pos2(r.left() + 11.0, r.center().y), vec2(11.0, 11.0));
    theme::icon_bell(ui, icon, c.accent_text);
    ui.painter().galley(
        egui::pos2(r.left() + 19.0, r.center().y - g.size().y / 2.0),
        g,
        c.accent_text,
    );
}

fn muted(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text.into())
        .font(theme::regular(size))
        .color(theme::p().text_muted)
}

fn hairline(ui: &mut egui::Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of("https://github.com/x/y"), Kind::Link);
        assert_eq!(kind_of("  www.example.com/page  "), Kind::Link);
        assert_eq!(kind_of("See https://example.com for more"), Kind::Text);
        assert_eq!(kind_of("fn main() {\n    println!(\"hi\");\n}"), Kind::Code);
        assert_eq!(kind_of("Dentist on Thursday at 4 PM"), Kind::Text);
    }

    #[test]
    fn links_split_into_site_and_path() {
        assert_eq!(
            link_parts("https://www.github.com/BharathMuppaneni571/CopyThat/"),
            ("github.com".into(), "/BharathMuppaneni571/CopyThat".into())
        );
        assert_eq!(
            link_parts("HTTP://docs.rs?q=egui"),
            ("docs.rs".into(), "?q=egui".into())
        );
        assert_eq!(link_parts("example.com"), ("example.com".into(), "".into()));
    }

    #[test]
    fn stats_count_characters_and_lines() {
        assert_eq!(stats("hello"), "5 characters · 1 line");
        assert_eq!(stats("a\nb\n"), "4 characters · 2 lines");
    }

    #[test]
    fn app_names_start_with_a_capital() {
        assert_eq!(app_label("firefox"), "Firefox");
        assert_eq!(app_label("1Password"), "1Password");
    }
}
