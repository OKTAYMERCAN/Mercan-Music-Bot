//! The letter in front of the "!" that starts a command (`m!play`, `c!play`, ...).
//! Every server has its own letter, saved in `prefixes.json` next to the program.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::RwLock;

use serenity::all::GuildId;

use crate::Error;

pub const DEFAULT_LETTER: char = 'm';

pub struct Prefixes {
    file: PathBuf,
    letters: RwLock<HashMap<u64, char>>,
}

impl Prefixes {
    /// Loads the saved letters. A missing or broken file just means "all default".
    pub fn load(dir: &std::path::Path) -> Self {
        let file = dir.join("prefixes.json");
        let letters = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<HashMap<String, String>>(&text).ok())
            .map(|saved| {
                saved
                    .into_iter()
                    .filter_map(|(guild, letter)| {
                        Some((guild.parse().ok()?, parse_letter(&letter)?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            file,
            letters: RwLock::new(letters),
        }
    }

    pub fn get(&self, guild: Option<GuildId>) -> char {
        guild
            .and_then(|g| self.letters.read().ok()?.get(&g.get()).copied())
            .unwrap_or(DEFAULT_LETTER)
    }

    /// Sets and saves the letter for one server.
    pub fn set(&self, guild: GuildId, letter: char) -> Result<(), Error> {
        let text = {
            let mut letters = self.letters.write().map_err(|_| "prefix list is locked")?;
            letters.insert(guild.get(), letter);
            let saved: HashMap<String, String> = letters
                .iter()
                .map(|(g, l)| (g.to_string(), l.to_string()))
                .collect();
            serde_json::to_string_pretty(&saved)?
        };
        // Write to a side file first so a crash cannot leave a half-written list.
        let temp = self.file.with_extension("json.tmp");
        std::fs::write(&temp, text)?;
        std::fs::rename(&temp, &self.file)?;
        Ok(())
    }
}

/// Accepts one letter, optionally followed by "!" (so both `c` and `c!` work).
/// The result is always lower case, because commands are matched exactly.
pub fn parse_letter(input: &str) -> Option<char> {
    let input = input.trim();
    let input = input.strip_suffix('!').unwrap_or(input);
    let mut chars = input.chars();
    let letter = chars.next()?;
    if chars.next().is_some() || !letter.is_alphabetic() {
        return None;
    }
    let mut lower = letter.to_lowercase();
    let only = lower.next()?;
    lower.next().is_none().then_some(only)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters() {
        assert_eq!(parse_letter("c"), Some('c'));
        assert_eq!(parse_letter(" C! "), Some('c'));
        assert_eq!(parse_letter("ş"), Some('ş'));
        assert_eq!(parse_letter(""), None);
        assert_eq!(parse_letter("cc"), None);
        assert_eq!(parse_letter("5"), None);
        assert_eq!(parse_letter("!"), None);
        assert_eq!(parse_letter("@"), None);
    }

    #[test]
    fn saved_letters_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!(
            "mercan-music-bot-prefix-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let guild = GuildId::new(42);
        let first = Prefixes::load(&dir);
        assert_eq!(first.get(Some(guild)), 'm');
        first.set(guild, 'c').unwrap();
        let second = Prefixes::load(&dir);
        assert_eq!(second.get(Some(guild)), 'c');
        assert_eq!(second.get(Some(GuildId::new(7))), 'm');
        assert_eq!(second.get(None), 'm');
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
