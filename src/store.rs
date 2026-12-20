//! 作業中のデッキの自動保存先。
//! macOS: ~/Library/Application Support/flashcard-maker/deck.json
//! Linux: $XDG_DATA_HOME/flashcard-maker/deck.json (なければ ~/.local/share/…)
//! `FLASHCARD_DATA_DIR` で場所を変えられる (テストやお試し用)。

use std::path::{Path, PathBuf};

use crate::model::Deck;

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FLASHCARD_DATA_DIR") {
        return dir.into();
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"))
    };
    base.join("flashcard-maker")
}

pub fn deck_path() -> PathBuf {
    data_dir().join("deck.json")
}

/// 前回のデッキ。初めて起動したとき (ファイルがないとき) はサンプルを返す。
pub fn load_or_sample() -> anyhow::Result<Deck> {
    match std::fs::read_to_string(deck_path()) {
        Ok(s) => Ok(serde_json::from_str(&s)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Deck::sample()),
        Err(e) => Err(e.into()),
    }
}

pub fn save(deck: &Deck) -> anyhow::Result<()> {
    write_json(&deck_path(), deck)
}

pub fn read_json(path: &Path) -> anyhow::Result<Deck> {
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}

/// 書きかけで壊れないよう、一時ファイルに書いてから置き換える
pub fn write_json(path: &Path, deck: &Deck) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(deck)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip() {
        let dir = std::env::temp_dir().join(format!("flashcard-store-{}", std::process::id()));
        let path = dir.join("d.json");
        let deck = Deck::sample();
        write_json(&path, &deck).unwrap();
        assert_eq!(read_json(&path).unwrap(), deck);
        std::fs::remove_dir_all(dir).ok();
    }
}
