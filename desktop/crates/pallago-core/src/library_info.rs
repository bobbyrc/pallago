//! What the Library says about a game besides its name: a display title and a short description.
//! Archipelago's own text (the world's docstring, sent by the helper) is used unless
//! `data/library-info.json` overrides it, for games whose docstring is missing or not fit to show.

use serde::Deserialize;
use std::collections::BTreeMap;

const INFO: &str = include_str!("../data/library-info.json");

/// One game's override; each part is optional.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Override {
    pub title: Option<String>,
    pub description: Option<String>,
}

/// Archipelago game name -> its override.
pub fn overrides() -> BTreeMap<String, Override> {
    serde_json::from_str(INFO).expect("library-info.json parses")
}

/// The title to show and the description, for a game whose helper text is `helper_text`.
pub fn resolve(
    overrides: &BTreeMap<String, Override>,
    game: &str,
    helper_text: &str,
) -> (String, String) {
    let over = overrides.get(game);
    let title = over.and_then(|o| o.title.clone());
    let description = over.and_then(|o| o.description.clone());
    (
        title.unwrap_or_else(|| game.to_string()),
        description.unwrap_or_else(|| helper_text.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_override_wins_and_other_games_keep_the_helper_text() {
        let over: BTreeMap<String, Override> = serde_json::from_str(
            r#"{"SMZ3": {"title": "Crossover", "description": "Both."}, "Only Title": {"title": "T"}}"#,
        )
        .unwrap();
        assert_eq!(
            resolve(&over, "SMZ3", "dev note"),
            ("Crossover".into(), "Both.".into())
        );
        assert_eq!(
            resolve(&over, "Only Title", "text"),
            ("T".into(), "text".into())
        );
        assert_eq!(
            resolve(&over, "Other", "text"),
            ("Other".into(), "text".into())
        );
        assert_eq!(
            resolve(&over, "Unknown", ""),
            ("Unknown".into(), String::new())
        );
    }

    #[test]
    fn the_bundled_file_parses_and_has_no_empty_parts() {
        for (game, o) in overrides() {
            assert!(
                o.title.is_some() || o.description.is_some(),
                "{game} overrides nothing"
            );
            assert!(
                o.description.as_deref().is_none_or(|d| !d.is_empty()),
                "{game}"
            );
        }
    }
}
