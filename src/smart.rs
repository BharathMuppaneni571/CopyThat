//! Small text checks used by search filters and by clearing sensitive
//! copies. Pure functions, no UI, so they are easy to test.

use chrono::{DateTime, Local, NaiveDate, Utc};

/// What a filter word in the search box asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    /// Text with a web address in it.
    Link,
    /// Image entries.
    Image,
    /// Text that looks like code or a command.
    Code,
}

/// Which day a `today:` or `yesterday:` filter asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayFilter {
    Today,
    Yesterday,
}

/// The search box split into filter words and the words to look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// What is left after the filter words, trimmed and lowercased.
    pub text: String,
    pub kind: Option<KindFilter>,
    pub day: Option<DayFilter>,
}

/// The filter words, as typed in the search box. They stay in English in
/// every language, like the key names in the footer.
pub const FILTER_WORDS: [&str; 5] = ["link:", "image:", "code:", "today:", "yesterday:"];

impl Query {
    /// Split `link:`, `image:`, `code:`, `today:` and `yesterday:` (any
    /// case, anywhere in the box) from the rest of the search.
    pub fn parse(raw: &str) -> Self {
        let mut q = Query::default();
        let mut rest: Vec<&str> = Vec::new();
        for word in raw.split_whitespace() {
            match word.to_lowercase().as_str() {
                "link:" | "links:" => q.kind = Some(KindFilter::Link),
                "image:" | "images:" => q.kind = Some(KindFilter::Image),
                "code:" => q.kind = Some(KindFilter::Code),
                "today:" => q.day = Some(DayFilter::Today),
                "yesterday:" => q.day = Some(DayFilter::Yesterday),
                _ => rest.push(word),
            }
        }
        q.text = rest.join(" ").to_lowercase();
        q
    }

    pub fn has_filter(&self) -> bool {
        self.kind.is_some() || self.day.is_some()
    }

    /// True when `at` falls on the asked day (local time), or there is no
    /// day filter.
    pub fn day_matches(&self, at: DateTime<Utc>, today: NaiveDate) -> bool {
        let day = at.with_timezone(&Local).date_naive();
        match self.day {
            None => true,
            Some(DayFilter::Today) => day == today,
            Some(DayFilter::Yesterday) => today.pred_opt() == Some(day),
        }
    }
}

/// True when the text holds a web address.
pub fn has_link(text: &str) -> bool {
    text.split_whitespace().any(|w| {
        let w = w.trim_start_matches(['(', '<', '"', '\'']).to_lowercase();
        w.starts_with("http://") || w.starts_with("https://") || w.starts_with("www.")
    })
}

/// A rough guess that the text is code, a command or markup rather than
/// prose. Errs on the side of "no".
pub fn looks_like_code(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || (has_link(t) && !t.contains('\n') && !t.contains(' ')) {
        return false;
    }
    // Case matters: prose starts with a capital ("Let me know…").
    const STARTS: [&str; 17] = [
        "SELECT ",
        "INSERT INTO",
        "UPDATE ",
        "DELETE FROM",
        "CREATE ",
        "WITH ",
        "#include",
        "<?php",
        "git ",
        "cargo ",
        "npm ",
        "pip ",
        "sudo ",
        "$ ",
        "fn ",
        "def ",
        "function ",
    ];
    // These need a code sign as well, since they also start sentences.
    const WEAK_STARTS: [&str; 7] = [
        "let ", "const ", "var ", "use ", "class ", "import ", "pub ",
    ];
    let weak =
        WEAK_STARTS.iter().any(|s| t.starts_with(s)) && t.contains(['=', ';', '{', '(', ':']);
    let markup = t.starts_with('<') && t.ends_with('>');
    let lower = t.to_lowercase();
    let sql = lower.starts_with("select ") && lower.contains(" from ");
    if markup || weak || sql || STARTS.iter().any(|s| t.starts_with(s)) {
        return true;
    }
    const SIGNS: [&str; 9] = ["=>", "->", "::", "();", "){", ") {", "</", "/>", "!="];
    let signs = SIGNS.iter().filter(|s| t.contains(*s)).count();
    let braces = t.contains('{') && t.contains('}');
    let lines_end_in_code = t
        .lines()
        .filter(|l| {
            let l = l.trim_end();
            l.ends_with(';') || l.ends_with('{') || l.ends_with('}')
        })
        .count();
    signs >= 2 || (braces && signs >= 1) || lines_end_in_code >= 2
}

/// Why a copy looks like something that should not stay in history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sensitive {
    /// A one-time code: 6 to 8 digits (shorter numbers are too often a
    /// year, a PIN code area or a count).
    Code,
    /// A payment card number (13 to 19 digits that pass the Luhn check).
    Card,
    /// An API key or access token with a well-known prefix.
    Key,
    /// One word of 10 to 64 characters with lower and upper case letters,
    /// digits and symbols, like a generated password.
    Password,
}

/// Whether a copied text looks like a one-time code, a card number, a key
/// or a password. Only short, single-item copies count, so normal text is
/// never matched.
pub fn looks_sensitive(text: &str) -> Option<Sensitive> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 80 || t.contains('\n') {
        return None;
    }
    // Digits with optional single spaces or dashes between groups.
    let grouped_digits = t
        .chars()
        .all(|c| c.is_ascii_digit() || c == ' ' || c == '-')
        && !t.contains("  ");
    if grouped_digits {
        let digits: String = t.chars().filter(char::is_ascii_digit).collect();
        let n = digits.len();
        if (6..=8).contains(&n) && t.split([' ', '-']).count() <= 2 {
            return Some(Sensitive::Code);
        }
        if (13..=19).contains(&n) && luhn(&digits) {
            return Some(Sensitive::Card);
        }
        return None;
    }
    if t.contains(char::is_whitespace) {
        return None;
    }
    const KEY_PREFIXES: [&str; 10] = [
        "sk-",
        "sk_live_",
        "rk_live_",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "AIza",
    ];
    if t.len() >= 20 && KEY_PREFIXES.iter().any(|p| t.starts_with(p)) {
        return Some(Sensitive::Key);
    }
    let n = t.chars().count();
    if (10..=64).contains(&n) && !has_link(t) && !t.contains('/') && !t.contains('\\') {
        let lower = t.chars().any(|c| c.is_lowercase());
        let upper = t.chars().any(|c| c.is_uppercase());
        let digit = t.chars().any(|c| c.is_ascii_digit());
        let symbol = t.chars().any(|c| !c.is_alphanumeric());
        // Not an email address or a dotted name like a file or package.
        let plain_name = t.contains('@')
            || t.chars()
                .all(|c| c.is_alphanumeric() || c == '.' || c == '_' || c == '-');
        if lower && upper && digit && symbol && !plain_name {
            return Some(Sensitive::Password);
        }
    }
    None
}

/// The Luhn check used by payment card numbers.
fn luhn(digits: &str) -> bool {
    let mut sum = 0;
    for (i, c) in digits.chars().rev().enumerate() {
        let Some(mut d) = c.to_digit(10) else {
            return false;
        };
        if i % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum % 10 == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    #[test]
    fn parses_filter_words() {
        let q = Query::parse("  Link: github  TODAY: ");
        assert_eq!(q.kind, Some(KindFilter::Link));
        assert_eq!(q.day, Some(DayFilter::Today));
        assert_eq!(q.text, "github");
        let q = Query::parse("image:");
        assert_eq!(q.kind, Some(KindFilter::Image));
        assert!(q.text.is_empty());
        // Without the colon it is a normal search word.
        let q = Query::parse("today code");
        assert!(!q.has_filter());
        assert_eq!(q.text, "today code");
    }

    #[test]
    fn day_filter() {
        let today = Local::now().date_naive();
        let now = Utc::now();
        let q = Query::parse("today:");
        assert!(q.day_matches(now, today));
        assert!(!q.day_matches(now - Duration::days(2), today));
        let q = Query::parse("yesterday:");
        let noon_yesterday = Local
            .from_local_datetime(&today.pred_opt().unwrap().and_hms_opt(12, 0, 0).unwrap())
            .unwrap()
            .with_timezone(&Utc);
        assert!(q.day_matches(noon_yesterday, today));
        assert!(!q.day_matches(now, today));
    }

    #[test]
    fn links_and_code() {
        assert!(has_link("see https://breysonlabs.in for more"));
        assert!(has_link("www.example.com"));
        assert!(!has_link("no link here"));
        assert!(looks_like_code("SELECT * FROM vendors WHERE status = 'A';"));
        assert!(looks_like_code("fn main() {\n    println!(\"hi\");\n}"));
        assert!(looks_like_code("select id from notes"));
        assert!(looks_like_code("git commit -m \"fix tray icon\""));
        assert!(looks_like_code("<div class=\"a\"></div>"));
        assert!(!looks_like_code("Milk, eggs, coffee beans"));
        assert!(!looks_like_code("https://breysonlabs.in"));
        assert!(!looks_like_code("Let me know when you're free."));
    }

    #[test]
    fn sensitive_copies() {
        assert_eq!(looks_sensitive("482913"), Some(Sensitive::Code));
        assert_eq!(looks_sensitive(" 482 913 "), Some(Sensitive::Code));
        assert_eq!(
            looks_sensitive("4111 1111 1111 1111"),
            Some(Sensitive::Card)
        );
        assert_eq!(
            looks_sensitive("4111-1111-1111-1111"),
            Some(Sensitive::Card)
        );
        assert_eq!(looks_sensitive("4111 1111 1111 1112"), None); // fails Luhn
        assert_eq!(
            looks_sensitive("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
            Some(Sensitive::Key)
        );
        assert_eq!(looks_sensitive("Tr0ub4dor&3xQ"), Some(Sensitive::Password));
        // Ordinary copies stay.
        for text in [
            "2026",
            "1371",
            "123",
            "Call the bank tomorrow",
            "+91 98765 43210",
            "muppani@example.com",
            "README.md",
            "https://breysonlabs.in/Apps?id=4",
            "C:\\Users\\Bh571\\Documents",
            "copythat-0.0.9-x86_64.AppImage",
            "SELECT * FROM vendors;",
            "12 34 56",
        ] {
            assert_eq!(looks_sensitive(text), None, "{text}");
        }
    }
}
