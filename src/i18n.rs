//! Small, dependency-free application localization.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Language {
    #[default]
    English,
    Turkish,
}

impl Language {
    /// Returns the Turkish or English literal selected at application startup.
    #[inline]
    pub const fn text(self, english: &'static str, turkish: &'static str) -> &'static str {
        match self {
            Self::English => english,
            Self::Turkish => turkish,
        }
    }

    pub fn from_input(input: &str) -> Self {
        let normalized = input.trim().to_lowercase();
        match normalized.as_str() {
            "2" | "tr" | "turkce" | "türkçe" | "turkish" => Self::Turkish,
            _ => Self::English,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn enter_and_unknown_input_default_to_english() {
        assert_eq!(Language::from_input(""), Language::English);
        assert_eq!(Language::from_input("x"), Language::English);
    }

    #[test]
    fn turkish_can_be_selected() {
        assert_eq!(Language::from_input("2"), Language::Turkish);
        assert_eq!(Language::from_input("tr"), Language::Turkish);
    }
}
