//! 描画命令 (`layout::Op`) を PDF にする。

use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect, Transform};
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke, StrokeDash};
use krilla::text::{Font, TextDirection};

use crate::fonts::FontSet;
use crate::layout::{self, Op, PAGE_H, PAGE_W, Side};
use crate::model::Deck;

/// 両面用の全ページ (表 1, 裏 1, 表 2, 裏 2, …)
pub fn all_sheets(deck: &Deck) -> Vec<(usize, Side)> {
    let pages = deck.effective_grid().pages(deck.cards.len());
    (0..pages)
        .flat_map(|p| [(p, Side::Front), (p, Side::Back)])
        .collect()
}

/// 指定したページを順に並べた PDF を作る。
/// `rotate_back` は裏面を 180° 回す (紙の入れ方で裏が上下逆になるプリンター用)。
pub fn render(
    deck: &Deck,
    sheets: &[(usize, Side)],
    fonts: &FontSet,
    rotate_back: bool,
) -> anyhow::Result<Vec<u8>> {
    let regular = Font::new(fonts.regular.clone().into(), 0)
        .ok_or_else(|| anyhow::anyhow!("フォントを PDF に埋め込めません"))?;
    let bold = Font::new(fonts.bold.clone().into(), 0)
        .ok_or_else(|| anyhow::anyhow!("太字フォントを PDF に埋め込めません"))?;

    let mut document = Document::new();
    for &(page, side) in sheets {
        let mut p = document.start_page_with(PageSettings::from_wh(PAGE_W, PAGE_H).expect("A4"));
        let mut surface = p.surface();
        let rotate = rotate_back && side == Side::Back;
        if rotate {
            surface.push_transform(&Transform::from_row(-1.0, 0.0, 0.0, -1.0, PAGE_W, PAGE_H));
        }
        for op in layout::sheet_ops(deck, page, side, fonts) {
            match op {
                Op::Text {
                    x,
                    y,
                    size,
                    bold: is_bold,
                    gray,
                    text,
                } => {
                    surface.set_stroke(None);
                    surface.set_fill(Some(fill(gray)));
                    let font = if is_bold {
                        bold.clone()
                    } else {
                        regular.clone()
                    };
                    surface.draw_text(
                        Point::from_xy(x, Op::baseline(y, size)),
                        font,
                        size,
                        &text,
                        false,
                        TextDirection::Auto,
                    );
                }
                Op::Rect { x, y, w, h, gray } => {
                    let mut pb = PathBuilder::new();
                    pb.push_rect(Rect::from_xywh(x, y, w, h).expect("正の大きさ"));
                    if let Some(path) = pb.finish() {
                        surface.set_stroke(None);
                        surface.set_fill(Some(fill(gray)));
                        surface.draw_path(&path);
                    }
                }
                Op::CutLine { x1, y1, x2, y2 } => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(x1, y1);
                    pb.line_to(x2, y2);
                    if let Some(path) = pb.finish() {
                        surface.set_fill(None);
                        surface.set_stroke(Some(Stroke {
                            paint: rgb::Color::new(0xAA, 0xAA, 0xAA).into(),
                            width: 0.6,
                            dash: Some(StrokeDash {
                                array: vec![3.0, 2.0],
                                offset: 0.0,
                            }),
                            ..Default::default()
                        }));
                        surface.draw_path(&path);
                    }
                }
            }
        }
        if rotate {
            surface.pop();
        }
        surface.finish();
        p.finish();
    }
    document
        .finish()
        .map_err(|e| anyhow::anyhow!("PDF を作れませんでした: {e:?}"))
}

fn fill(gray: u8) -> Fill {
    Fill {
        paint: rgb::Color::new(gray, gray, gray).into(),
        opacity: NormalizedF32::ONE,
        rule: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_front_and_back_pages() {
        let Ok(fonts) = FontSet::load() else { return };
        let deck = Deck::sample();
        let sheets = all_sheets(&deck);
        assert_eq!(sheets, vec![(0, Side::Front), (0, Side::Back)]);
        let pdf = render(&deck, &sheets, &fonts, false).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        let rotated = render(&deck, &sheets, &fonts, true).unwrap();
        assert!(rotated.starts_with(b"%PDF"));
    }

    #[test]
    fn many_cards_make_multiple_sheets() {
        let deck = Deck {
            cards: vec![Default::default(); 40],
            ..Default::default()
        };
        assert_eq!(all_sheets(&deck).len(), 4);
    }
}
