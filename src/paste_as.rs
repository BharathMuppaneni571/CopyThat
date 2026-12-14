//! "Paste as": paste a text entry or note changed on the way out, without
//! changing what is stored.

/// How to change the text before it goes on the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteAs {
    /// A note without its formatting (history entries are always plain).
    PlainText,
    /// Without spaces at the ends of lines or blank lines around the text.
    Trimmed,
    /// Every run of spaces and line breaks becomes one space.
    OneLine,
    Upper,
    Lower,
}

impl PasteAs {
    /// The choices for a copied text entry.
    pub const FOR_TEXT: [PasteAs; 4] = [Self::Trimmed, Self::OneLine, Self::Upper, Self::Lower];
    /// The choices for a note.
    pub const FOR_NOTES: [PasteAs; 5] = [
        Self::PlainText,
        Self::Trimmed,
        Self::OneLine,
        Self::Upper,
        Self::Lower,
    ];

    /// UI label (an i18n key).
    pub fn name(self) -> &'static str {
        match self {
            Self::PlainText => "Plain text",
            Self::Trimmed => "Trimmed",
            Self::OneLine => "One line",
            Self::Upper => "UPPERCASE",
            Self::Lower => "lowercase",
        }
    }

    pub fn apply(self, text: &str) -> String {
        match self {
            Self::PlainText => text.to_string(),
            Self::Trimmed => {
                // Keep the text's own line breaks (\r\n on Windows).
                let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
                text.lines()
                    .map(str::trim_end)
                    .collect::<Vec<_>>()
                    .join(newline)
                    .trim()
                    .to_string()
            }
            Self::OneLine => text.split_whitespace().collect::<Vec<_>>().join(" "),
            Self::Upper => text.to_uppercase(),
            Self::Lower => text.to_lowercase(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PasteAs;

    #[test]
    fn each_choice_changes_only_what_it_says() {
        let text = "\n  Hello  World  \n\n  second line\t\n\n";
        assert_eq!(
            PasteAs::Trimmed.apply(text),
            "Hello  World\n\n  second line"
        );
        assert_eq!(PasteAs::OneLine.apply(text), "Hello World second line");
        assert_eq!(PasteAs::Upper.apply("Straße 1"), "STRASSE 1");
        assert_eq!(PasteAs::Lower.apply("ÀB c"), "àb c");
        assert_eq!(PasteAs::PlainText.apply(text), text);
        // Windows line breaks stay Windows line breaks.
        assert_eq!(PasteAs::Trimmed.apply(" a \r\nb \r\n"), "a\r\nb");
        assert_eq!(PasteAs::OneLine.apply("   "), "");
    }
}
