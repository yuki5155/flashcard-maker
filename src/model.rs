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
    /// 表 (問題) に出す画像 (PNG / JPEG / SVG) のパス。空なら画像なし
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// 裏 (答え) に出す画像のパス
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub answer_image: String,
}

impl Card {
    /// 相対パスの画像を `base` (デッキの JSON があるフォルダ) からの絶対パスにする
    pub fn resolve_images(&mut self, base: &std::path::Path) {
        for p in [&mut self.image, &mut self.answer_image] {
            if !p.is_empty() && std::path::Path::new(p.as_str()).is_relative() {
                *p = base.join(p.as_str()).display().to_string();
            }
        }
    }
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

    /// 画像のパスを、JSON ファイルのあるフォルダ基準の絶対パスにする
    pub fn resolve_images(&mut self, json_path: &std::path::Path) {
        let base = json_path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let base = std::path::absolute(&base).unwrap_or(base);
        for c in &mut self.cards {
            c.resolve_images(&base);
        }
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
        assert_eq!(d.cards[0].image, "");
        // 画像なしのカードの JSON には image を書かない
        assert!(!serde_json::to_string(&d).unwrap().contains("image"));
    }

    #[test]
    fn relative_images_resolve_against_json_dir() {
        let mut d: Deck = serde_json::from_str(
            r#"{"cards":[{"question":"Q","answer":"A","image":"img/r.svg","answer_image":"/abs/a.png"}]}"#,
        )
        .unwrap();
        d.resolve_images(std::path::Path::new("/repo/decks/02.json"));
        assert_eq!(d.cards[0].image, "/repo/decks/img/r.svg");
        assert_eq!(d.cards[0].answer_image, "/abs/a.png");
    }
}
