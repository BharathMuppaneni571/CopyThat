//! Notes to and from Markdown files.
//!
//! Export writes one `.md` file per note: a small front matter block with
//! the note's dates, pin, colour, labels and archive state, the title as a
//! `# ` heading, and the body. A rich note's HTML (the tags the note editor
//! keeps) becomes Markdown; its images are copied next to the files.
//! Import reads such a file back, or any other Markdown file: the front
//! matter is optional, the title comes from it, a first `# ` heading or the
//! file name, and the body is kept as plain text.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::notes::{self, Note, NoteColor};

/// Files larger than this are not imported.
pub const MAX_IMPORT_BYTES: u64 = 5 * 1024 * 1024;

/// The folder, inside the export folder, that holds the notes' images.
const IMAGES_DIR: &str = "images";

// ------------------------------------------------------------------ export

/// One note as a Markdown file's text. `image` maps a note image's file
/// name to the path written in the file (None leaves the image out).
pub fn note_to_markdown(note: &Note, image: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::from("---\n");
    out.push_str(&format!("created: {}\n", stamp(note.created_at)));
    out.push_str(&format!("updated: {}\n", stamp(note.updated_at)));
    if note.pinned {
        out.push_str("pinned: true\n");
    }
    if note.archived {
        out.push_str("archived: true\n");
    }
    if let Some(color) = note.color {
        out.push_str(&format!("color: {}\n", color_id(color)));
    }
    if !note.labels.is_empty() {
        let labels: Vec<String> = note.labels.iter().map(|l| yaml_quote(l)).collect();
        out.push_str(&format!("labels: [{}]\n", labels.join(", ")));
    }
    out.push_str("---\n\n");
    let title = note.title.trim();
    if !title.is_empty() {
        out.push_str(&format!("# {}\n\n", title.replace('\n', " ")));
    }
    let body = match note.html.as_deref().filter(|h| !h.trim().is_empty()) {
        Some(html) => html_to_markdown(html, image),
        None => note.text.trim_end().to_string(),
    };
    out.push_str(body.trim_end());
    out.push('\n');
    out
}

/// What [`export_notes`] wrote.
#[derive(Debug, PartialEq, Eq)]
pub struct Exported {
    pub notes: usize,
    pub images: usize,
}

/// Write every note to `dir` (created if needed) as `<title>.md`, with
/// their images in `dir/images`. Existing files are never overwritten:
/// a name already taken gets " (2)", " (3)" and so on.
pub fn export_notes(notes: &[Note], images_src: &Path, dir: &Path) -> io::Result<Exported> {
    fs::create_dir_all(dir)?;
    let mut taken: HashSet<String> = HashSet::new();
    let mut images: HashSet<String> = HashSet::new();
    let mut written = 0;
    for note in notes {
        let image = |name: &str| -> Option<String> {
            notes::is_valid_note_image(name)
                .then(|| images_src.join(name))
                .filter(|p| p.is_file())
                .map(|_| format!("{IMAGES_DIR}/{name}"))
        };
        let text = note_to_markdown(note, &image);
        if let Some(html) = &note.html {
            for name in notes::note_image_refs(html) {
                if image(&name).is_some() {
                    images.insert(name);
                }
            }
        }
        let base = file_stem(note.display_title().unwrap_or("Untitled note"));
        let name = unique_name(dir, &base, &mut taken);
        fs::write(dir.join(name), text)?;
        written += 1;
    }
    if !images.is_empty() {
        let img_dir = dir.join(IMAGES_DIR);
        fs::create_dir_all(&img_dir)?;
        for name in &images {
            let target = img_dir.join(name);
            if !target.exists() {
                fs::copy(images_src.join(name), target)?;
            }
        }
    }
    Ok(Exported {
        notes: written,
        images: images.len(),
    })
}

/// A new folder name for an export made at `now` (local time).
pub fn export_folder_name(now: DateTime<chrono::Local>) -> String {
    format!("CopyThat notes {}", now.format("%Y-%m-%d %H%M"))
}

/// Where exports go: the Documents folder, else the home folder.
pub fn default_export_parent() -> Option<PathBuf> {
    let dirs = directories::UserDirs::new()?;
    Some(
        dirs.document_dir()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dirs.home_dir().to_path_buf()),
    )
}

/// A date and time to the second, in UTC (`2026-12-01T10:00:00Z`).
fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn color_id(color: NoteColor) -> &'static str {
    match color {
        NoteColor::Red => "red",
        NoteColor::Orange => "orange",
        NoteColor::Yellow => "yellow",
        NoteColor::Green => "green",
        NoteColor::Blue => "blue",
        NoteColor::Purple => "purple",
    }
}

fn yaml_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A file name stem that is safe on Windows, macOS and Linux.
fn file_stem(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let mut stem: String = words.join(" ").chars().take(80).collect();
    stem = stem
        .trim_matches(|c: char| c == '.' || c == ' ')
        .to_string();
    if stem.is_empty() {
        stem = "Untitled note".into();
    }
    let upper = stem.to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&upper.as_str())
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit());
    if reserved {
        stem.push('_');
    }
    stem
}

fn unique_name(dir: &Path, stem: &str, taken: &mut HashSet<String>) -> String {
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{stem}.md")
        } else {
            format!("{stem} ({n}).md")
        };
        if !taken.contains(&name.to_lowercase()) && !dir.join(&name).exists() {
            taken.insert(name.to_lowercase());
            return name;
        }
        n += 1;
    }
}

// ------------------------------------------------------------ HTML to Markdown

#[derive(Debug)]
enum Node {
    Text(String),
    Element {
        tag: String,
        attrs: Vec<(String, String)>,
        children: Vec<Node>,
    },
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        match self {
            Node::Element { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str()),
            Node::Text(_) => None,
        }
    }
}

/// An element still being parsed: tag, attributes, children so far.
type OpenTag = (String, Vec<(String, String)>, Vec<Node>);

const VOID: [&str; 3] = ["br", "hr", "img"];

/// Parse the HTML the note editor writes (sanitized, well formed). Unknown
/// or stray tags are tolerated: a closing tag closes up to its match.
fn parse_html(html: &str) -> Vec<Node> {
    // Each open element: (tag, attrs, children).
    let mut stack: Vec<OpenTag> = vec![(String::new(), Vec::new(), Vec::new())];
    let mut rest = html;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            push_text(&mut stack, rest);
            break;
        };
        if lt > 0 {
            push_text(&mut stack, &rest[..lt]);
        }
        rest = &rest[lt..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        let Some(gt) = rest.find('>') else {
            push_text(&mut stack, rest);
            break;
        };
        let inner = &rest[1..gt];
        rest = &rest[gt + 1..];
        if let Some(name) = inner.strip_prefix('/') {
            let name = name.trim().to_ascii_lowercase();
            if let Some(pos) = stack.iter().rposition(|(t, _, _)| *t == name)
                && pos > 0
            {
                while stack.len() > pos {
                    close_top(&mut stack);
                }
            }
            continue;
        }
        if inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        let self_closing = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let (name, attrs) = parse_tag(inner);
        if name.is_empty() {
            continue;
        }
        if self_closing || VOID.contains(&name.as_str()) {
            stack.last_mut().expect("root").2.push(Node::Element {
                tag: name,
                attrs,
                children: Vec::new(),
            });
        } else {
            stack.push((name, attrs, Vec::new()));
        }
    }
    while stack.len() > 1 {
        close_top(&mut stack);
    }
    stack.pop().map(|(_, _, c)| c).unwrap_or_default()
}

fn push_text(stack: &mut [OpenTag], raw: &str) {
    if let Some(top) = stack.last_mut() {
        top.2.push(Node::Text(decode_entities(raw)));
    }
}

fn close_top(stack: &mut Vec<OpenTag>) {
    if let Some((tag, attrs, children)) = stack.pop()
        && let Some(parent) = stack.last_mut()
    {
        parent.2.push(Node::Element {
            tag,
            attrs,
            children,
        });
    }
}

fn parse_tag(inner: &str) -> (String, Vec<(String, String)>) {
    let inner = inner.trim();
    let name_end = inner
        .find(|c: char| c.is_whitespace())
        .unwrap_or(inner.len());
    let name = inner[..name_end].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut rest = inner[name_end..].trim_start();
    while !rest.is_empty() {
        let key_end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let key = rest[..key_end].to_ascii_lowercase();
        rest = rest[key_end..].trim_start();
        let mut value = String::new();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            let (v, after) = match r.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let body = &r[1..];
                    let end = body.find(q).unwrap_or(body.len());
                    (&body[..end], body.get(end + 1..).unwrap_or(""))
                }
                _ => {
                    let end = r.find(char::is_whitespace).unwrap_or(r.len());
                    (&r[..end], &r[end..])
                }
            };
            value = decode_entities(v);
            rest = after.trim_start();
        }
        if !key.is_empty() {
            attrs.push((key, value));
        }
    }
    (name, attrs)
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let end = rest.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let ent = &rest[1..e];
            let c = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some(' '),
                _ => ent
                    .strip_prefix("#x")
                    .or_else(|| ent.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Markdown for the note editor's HTML.
pub fn html_to_markdown(html: &str, image: &dyn Fn(&str) -> Option<String>) -> String {
    let nodes = parse_html(html);
    let mut out = String::new();
    blocks(&nodes, image, &mut out);
    // At most one blank line between blocks.
    let mut tidy = String::with_capacity(out.len());
    let mut blank = 0;
    for line in out.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        tidy.push_str(line.trim_end_matches('\t'));
        tidy.push('\n');
    }
    tidy.trim().to_string()
}

fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div" | "h1" | "h2" | "h3" | "blockquote" | "pre" | "ul" | "ol" | "table" | "hr"
    )
}

/// Block-level nodes. Inline runs between blocks become paragraphs.
fn blocks(nodes: &[Node], image: &dyn Fn(&str) -> Option<String>, out: &mut String) {
    let mut run: Vec<&Node> = Vec::new();
    let flush = |run: &mut Vec<&Node>, out: &mut String| {
        let text = inline_nodes(run, image);
        if !text.trim().is_empty() {
            out.push_str(text.trim());
            out.push_str("\n\n");
        }
        run.clear();
    };
    for node in nodes {
        let Node::Element { tag, children, .. } = node else {
            run.push(node);
            continue;
        };
        if !is_block(tag) {
            run.push(node);
            continue;
        }
        flush(&mut run, out);
        match tag.as_str() {
            "p" => {
                let text = inline(children, image);
                if !text.trim().is_empty() {
                    out.push_str(text.trim());
                    out.push_str("\n\n");
                }
            }
            "div" => blocks(children, image, out),
            "h1" | "h2" | "h3" => {
                let level = &tag[1..];
                let hashes = "#".repeat(level.parse().unwrap_or(1));
                let text = inline(children, image).replace('\n', " ");
                out.push_str(&format!("{hashes} {}\n\n", text.trim()));
            }
            "blockquote" => {
                let mut inner = String::new();
                blocks(children, image, &mut inner);
                for line in inner.trim().lines() {
                    if line.is_empty() {
                        out.push_str(">\n");
                    } else {
                        out.push_str(&format!("> {line}\n"));
                    }
                }
                out.push('\n');
            }
            "pre" => {
                let code = plain_text(children);
                let fence = if code.contains("```") { "~~~" } else { "```" };
                out.push_str(&format!("{fence}\n{}\n{fence}\n\n", code.trim_end()));
            }
            "ul" | "ol" => {
                list(node, image, 0, out);
                out.push('\n');
            }
            "table" => {
                table(children, image, out);
                out.push('\n');
            }
            "hr" => out.push_str("---\n\n"),
            _ => {}
        }
    }
    flush(&mut run, out);
}

fn list(node: &Node, image: &dyn Fn(&str) -> Option<String>, depth: usize, out: &mut String) {
    let Node::Element { tag, children, .. } = node else {
        return;
    };
    let checklist = node.attr("data-type") == Some("checklist");
    let indent = "  ".repeat(depth) + if tag == "ol" && depth > 0 { " " } else { "" };
    let mut number = 1;
    for item in children {
        let Node::Element {
            tag: item_tag,
            children: item_children,
            ..
        } = item
        else {
            continue;
        };
        if item_tag != "li" {
            if item_tag == "ul" || item_tag == "ol" {
                list(item, image, depth + 1, out);
            }
            continue;
        }
        let marker = if checklist {
            if item.attr("data-checked") == Some("true") {
                "- [x] ".to_string()
            } else {
                "- [ ] ".to_string()
            }
        } else if tag == "ol" {
            let m = format!("{number}. ");
            number += 1;
            m
        } else {
            "- ".to_string()
        };
        // The item's own text, then any nested lists under it.
        let own: Vec<&Node> = item_children
            .iter()
            .filter(|c| !matches!(c, Node::Element { tag, .. } if tag == "ul" || tag == "ol"))
            .collect();
        let text = inline_nodes(&own, image);
        let text = text.trim().replace('\n', &format!("\n{indent}  "));
        out.push_str(&format!("{indent}{marker}{text}\n"));
        for c in item_children {
            if matches!(c, Node::Element { tag, .. } if tag == "ul" || tag == "ol") {
                list(c, image, depth + 1, out);
            }
        }
    }
}

fn table(children: &[Node], image: &dyn Fn(&str) -> Option<String>, out: &mut String) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let collect = |rows: &mut Vec<Vec<String>>, tr: &Node| {
        if let Node::Element { children, .. } = tr {
            let cells: Vec<String> = children
                .iter()
                .filter_map(|c| match c {
                    Node::Element { tag, children, .. } if tag == "td" || tag == "th" => Some(
                        inline(children, image)
                            .replace('\n', " ")
                            .replace('|', "\\|")
                            .trim()
                            .to_string(),
                    ),
                    _ => None,
                })
                .collect();
            rows.push(cells);
        }
    };
    for child in children {
        match child {
            Node::Element { tag, .. } if tag == "tr" => collect(&mut rows, child),
            Node::Element { tag, children, .. } if tag == "thead" || tag == "tbody" => {
                for tr in children {
                    if matches!(tr, Node::Element { tag, .. } if tag == "tr") {
                        collect(&mut rows, tr);
                    }
                }
            }
            _ => {}
        }
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let line = |cells: &[String]| {
        let mut l = String::from("|");
        for i in 0..cols {
            l.push(' ');
            l.push_str(cells.get(i).map_or("", String::as_str));
            l.push_str(" |");
        }
        l.push('\n');
        l
    };
    // Markdown tables need a header row: the first row is it.
    out.push_str(&line(&rows[0]));
    out.push('|');
    out.push_str(&" --- |".repeat(cols));
    out.push('\n');
    for row in &rows[1..] {
        out.push_str(&line(row));
    }
}

fn inline(nodes: &[Node], image: &dyn Fn(&str) -> Option<String>) -> String {
    let refs: Vec<&Node> = nodes.iter().collect();
    inline_nodes(&refs, image)
}

fn inline_nodes(nodes: &[&Node], image: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            Node::Text(t) => out.push_str(&escape(&collapse(t))),
            Node::Element { tag, children, .. } => {
                let inner = || inline(children, image);
                // Emphasis markers must hug the text: spaces go outside.
                let wrap = |mark: &str, text: String| {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        return text;
                    }
                    let lead = &text[..text.len() - text.trim_start().len()];
                    let trail = &text[text.trim_end().len()..];
                    format!("{lead}{mark}{trimmed}{mark}{trail}")
                };
                match tag.as_str() {
                    "b" | "strong" => out.push_str(&wrap("**", inner())),
                    "i" | "em" => out.push_str(&wrap("*", inner())),
                    "s" | "strike" | "del" => out.push_str(&wrap("~~", inner())),
                    "code" => {
                        let code = plain_text(children);
                        let tick = if code.contains('`') { "``" } else { "`" };
                        out.push_str(&format!("{tick}{code}{tick}"));
                    }
                    "a" => {
                        let text = inner();
                        match node.attr("href").filter(|h| !h.is_empty()) {
                            Some(href) => out.push_str(&format!(
                                "[{}]({})",
                                text.trim(),
                                href.replace(' ', "%20").replace(')', "%29")
                            )),
                            None => out.push_str(&text),
                        }
                    }
                    "br" => out.push_str("  \n"),
                    "img" => {
                        let name = node
                            .attr("src")
                            .and_then(|s| s.strip_prefix(notes::NOTE_IMAGE_URL_PREFIX));
                        if let Some(path) = name.and_then(image) {
                            out.push_str(&format!("![]({path})"));
                        }
                    }
                    // Blocks inside inline runs (rare): keep their text.
                    _ if is_block(tag) => {
                        let mut inner_md = String::new();
                        blocks(children, image, &mut inner_md);
                        out.push_str(inner_md.trim());
                    }
                    _ => out.push_str(&inner()),
                }
            }
        }
    }
    out
}

/// HTML collapses runs of whitespace (including line breaks) to a space.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() && c != '\u{a0}' {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(if c == '\u{a0}' { ' ' } else { c });
            space = false;
        }
    }
    out
}

/// Escape the characters Markdown would read as formatting.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn plain_text(nodes: &[Node]) -> String {
    let mut out = String::new();
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Element { tag, children, .. } => {
                if tag == "br" {
                    out.push('\n');
                } else {
                    out.push_str(&plain_text(children));
                }
            }
        }
    }
    out
}

// ------------------------------------------------------------------ import

/// A note read from a Markdown file.
#[derive(Debug, Default, PartialEq)]
pub struct ImportedNote {
    pub title: String,
    pub text: String,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub pinned: bool,
    pub archived: bool,
    pub color: Option<NoteColor>,
    pub labels: Vec<String>,
}

/// Read a Markdown file's text as a note. `file_stem` is the title when the
/// file has none of its own.
pub fn parse_markdown_note(content: &str, file_stem: &str) -> ImportedNote {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let content = content.replace("\r\n", "\n");
    let mut note = ImportedNote::default();
    let mut body = content.as_str();
    if let Some(rest) = body.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n").or_else(|| {
            rest.strip_suffix("\n---")
                .map(|r| r.len())
                .or_else(|| rest.starts_with("---\n").then_some(0))
        })
    {
        let front = &rest[..end];
        body = rest.get(end + 5..).unwrap_or("");
        for line in front.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "title" => note.title = yaml_unquote(value),
                "created" | "date" => note.created_at = parse_date(value),
                "updated" | "modified" => note.updated_at = parse_date(value),
                "pinned" => note.pinned = value.eq_ignore_ascii_case("true"),
                "archived" => note.archived = value.eq_ignore_ascii_case("true"),
                "color" | "colour" => {
                    note.color = NoteColor::ALL
                        .into_iter()
                        .find(|c| color_id(*c).eq_ignore_ascii_case(&yaml_unquote(value)));
                }
                "labels" | "tags" => {
                    let list = value.trim_start_matches('[').trim_end_matches(']');
                    let labels: Vec<String> = split_flow_list(list)
                        .into_iter()
                        .map(|l| yaml_unquote(&l))
                        .collect();
                    note.labels = notes::clean_labels(&labels);
                }
                _ => {}
            }
        }
    }
    let body = body.trim_start_matches('\n');
    let (heading, rest) = match body.split_once('\n') {
        Some((first, rest)) => (first, rest),
        None => (body, ""),
    };
    let heading_title = heading
        .strip_prefix("# ")
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());
    let text = if let Some(h) = heading_title {
        if note.title.is_empty() {
            note.title = h;
        }
        rest
    } else {
        body
    };
    if note.title.is_empty() {
        note.title = file_stem.trim().to_string();
    }
    note.text = text.trim().to_string();
    note
}

fn parse_date(value: &str) -> Option<DateTime<Utc>> {
    let v = yaml_unquote(value);
    DateTime::parse_from_rfc3339(&v)
        .ok()
        .map(|d| d.with_timezone(&Utc))
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(&v, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map(|d| d.and_utc())
        })
}

fn yaml_unquote(value: &str) -> String {
    let v = value.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let mut out = String::new();
        let mut chars = v[1..v.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        v[1..v.len() - 1].replace("''", "'")
    } else {
        v.to_string()
    }
}

/// Split `a, "b, c", 'd'` on commas outside quotes.
fn split_flow_list(list: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in list.chars() {
        match quote {
            Some(q) => {
                cur.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            None if c == ',' => {
                items.push(std::mem::take(&mut cur).trim().to_string());
            }
            None => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        items.push(cur.trim().to_string());
    }
    items.retain(|i| !i.is_empty());
    items
}

/// Whether a dropped file looks like one to import.
pub fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "txt"))
}

/// Read one file to import. Err for unreadable, too large or not UTF-8.
pub fn read_markdown_file(path: &Path) -> Result<ImportedNote, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err("larger than 5 MB".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_string())?;
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(parse_markdown_note(&text, &stem))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn note(title: &str, text: &str, html: Option<&str>) -> Note {
        let at = DateTime::parse_from_rfc3339("2026-12-01T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        Note {
            id: Uuid::new_v4(),
            title: title.into(),
            text: text.into(),
            html: html.map(Into::into),
            created_at: at,
            updated_at: at,
            pinned: false,
            remind_at: None,
            color: None,
            labels: Vec::new(),
            repeat: None,
            archived: false,
        }
    }

    #[test]
    fn editor_html_becomes_markdown() {
        let html = concat!(
            "<h1>Plan</h1><p>Some <b>bold</b>, <i>italic </i>and <a href=\"https://example.com/a b\">a link</a>.</p>",
            "<ul><li>one</li><li>two<ul><li>inner</li></ul></li></ul>",
            "<ol><li>first</li><li>second</li></ol>",
            "<ul data-type=\"checklist\"><li data-checked=\"true\">done</li><li>todo</li></ul>",
            "<blockquote><p>quoted</p></blockquote>",
            "<pre>let x = 1;\nlet y = 2;</pre>",
            "<table><tbody><tr><th>A</th><th>B</th></tr><tr><td>1 | 2</td><td>3</td></tr></tbody></table>",
            "<p>5 * 3 &amp; a_b &lt;tag&gt;<br>next</p><hr><p><code>x`y</code></p>",
            "<p><img src=\"note-images/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png\"></p>"
        );
        let md = html_to_markdown(html, &|name| Some(format!("images/{name}")));
        let expected = "# Plan\n\n\
            Some **bold**, *italic* and [a link](https://example.com/a%20b).\n\n\
            - one\n- two\n  - inner\n\n\
            1. first\n2. second\n\n\
            - [x] done\n- [ ] todo\n\n\
            > quoted\n\n\
            ```\nlet x = 1;\nlet y = 2;\n```\n\n\
            | A | B |\n| --- | --- |\n| 1 \\| 2 | 3 |\n\n\
            5 \\* 3 & a\\_b \\<tag>  \nnext\n\n---\n\n``x`y``\n\n\
            ![](images/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png)";
        assert_eq!(md, expected);
    }

    #[test]
    fn export_then_import_keeps_the_note() {
        let mut n = note("Trip: Goa / Kerala", "Pack\nsunscreen", None);
        n.pinned = true;
        n.archived = true;
        n.color = Some(NoteColor::Green);
        n.labels = vec!["Travel".into(), "say \"hi\", ok".into()];
        let md = note_to_markdown(&n, &|_| None);
        assert!(md.starts_with("---\ncreated: 2026-12-01T10:00:00Z\n"));
        assert!(md.contains("\n# Trip: Goa / Kerala\n\nPack\nsunscreen\n"));
        let back = parse_markdown_note(&md, "ignored");
        assert_eq!(back.title, "Trip: Goa / Kerala");
        assert_eq!(back.text, "Pack\nsunscreen");
        assert!(back.pinned && back.archived);
        assert_eq!(back.color, Some(NoteColor::Green));
        assert_eq!(back.labels, ["Travel", "say \"hi\", ok"]);
        assert_eq!(back.created_at, Some(n.created_at));
    }

    #[test]
    fn plain_markdown_files_import() {
        let a = parse_markdown_note("\u{feff}# Shopping\r\n\r\n- milk\r\n- eggs\r\n", "file");
        assert_eq!(a.title, "Shopping");
        assert_eq!(a.text, "- milk\n- eggs");
        let b = parse_markdown_note("just text\n", "Ideas");
        assert_eq!((b.title.as_str(), b.text.as_str()), ("Ideas", "just text"));
        let c = parse_markdown_note("---\ntags: [a, b]\ndate: 2026-01-05\n---\nbody", "C");
        assert_eq!(c.labels, ["a", "b"]);
        assert_eq!(c.title, "C");
        assert_eq!(c.text, "body");
        assert!(c.created_at.is_some());
    }

    #[test]
    fn exported_file_names_are_safe_and_unique() {
        assert_eq!(file_stem("a/b:c*?"), "a b c");
        assert_eq!(file_stem("  ..  "), "Untitled note");
        assert_eq!(file_stem("con"), "con_");
        let dir = tempfile::tempdir().unwrap();
        let images = tempfile::tempdir().unwrap();
        let pic = format!("{}.png", "a".repeat(64));
        fs::write(images.path().join(&pic), b"png").unwrap();
        let notes = [
            note("Same", "1", None),
            note("same", "2", None),
            note(
                "",
                "pic",
                Some(&format!("<p>pic</p><img src=\"note-images/{pic}\">")),
            ),
        ];
        let done = export_notes(&notes, images.path(), dir.path()).unwrap();
        assert_eq!(
            done,
            Exported {
                notes: 3,
                images: 1
            }
        );
        assert!(dir.path().join("Same.md").is_file());
        assert!(dir.path().join("same (2).md").is_file());
        let md = fs::read_to_string(dir.path().join("pic.md")).unwrap();
        assert!(md.contains(&format!("![](images/{pic})")));
        assert!(dir.path().join("images").join(&pic).is_file());
        // A second export into the same folder overwrites nothing.
        export_notes(&notes[..1], images.path(), dir.path()).unwrap();
        assert!(dir.path().join("Same (2).md").is_file());
    }
}
