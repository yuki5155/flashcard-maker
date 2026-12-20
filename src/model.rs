//! カードとデッキ (カードの束) のデータ。JSON でそのまま保存・読み込みできる。

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::layout::Grid;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// 左上のラベル (例: 宅建業法)。空ならラベルを出さない
    #[serde(default)]
    pub category: String,
    pub question: String,
    pub answer: String,
    /// 答えの下に小さく出す補足
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    #[serde(default)]
    pub title: String,
    /// 並べ方の手動指定。None なら問題数から自動で決める
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<Grid>,
    #[serde(default)]
    pub cards: Vec<Card>,
}

impl Deck {
    pub fn sample() -> Self {
        serde_json::from_str(include_str!("../examples/takken.json"))
            .expect("サンプルの JSON が壊れています")
    }

    /// 実際に使う並べ方 (手動指定がなければ自動)
    pub fn effective_grid(&self) -> Grid {
        self.grid
            .unwrap_or_else(|| crate::layout::auto_grid(self.cards.len()))
    }
}

/// GUI と MCP サーバーで共有するデッキ。`rev` は変更のたびに増やす (保存・再描画の目印)。
#[derive(Default)]
pub struct Shared {
    pub deck: Deck,
    pub rev: u64,
}

pub type SharedDeck = Arc<Mutex<Shared>>;

pub fn shared(deck: Deck) -> SharedDeck {
    Arc::new(Mutex::new(Shared { deck, rev: 0 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_loads() {
        let d = Deck::sample();
        assert_eq!(d.cards.len(), 18);
        assert!(d.grid.is_none());
    }

    #[test]
    fn missing_optional_fields_default() {
        let d: Deck = serde_json::from_str(r#"{"cards":[{"question":"Q","answer":"A"}]}"#).unwrap();
        assert_eq!(d.cards[0].note, "");
        assert_eq!(d.title, "");
    }
}
