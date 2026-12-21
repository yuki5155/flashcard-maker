//! 描画命令 (`layout::Op`) を PDF にする。

use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke, StrokeDash};
use krilla::text::{Font, TextDirection};

use krilla_svg::{SurfaceExt, SvgSettings};

use crate::images::Kind;
use crate::layout::{self, Op, PAGE_H, PAGE_W, Res, Side};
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
    res: &Res,
    rotate_back: bool,
) -> anyhow::Result<Vec<u8>> {
    let fonts = res.fonts;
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
        for op in layout::sheet_ops(deck, page, side, res) {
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
                Op::Image { x, y, w, h, path } => {
                    // レイアウトの時点で読めた画像だけが来る
                    let Some(img) = res.images.get(&path) else {
                        continue;
                    };
                    let Some(size) = Size::from_wh(w, h) else {
                        continue;
                    };
                    surface.push_transform(&Transform::from_translate(x, y));
                    match &img.kind {
                        Kind::Svg(tree) => {
                            surface.draw_svg(tree, size, SvgSettings::default());
                        }
                        Kind::Png(data) | Kind::Jpeg(data) => {
                            let data = data.clone().into();
                            let image = if matches!(img.kind, Kind::Png(_)) {
                                Image::from_png(data, true)
                            } else {
                                Image::from_jpeg(data, true)
                            };
                            match image {
                                Ok(image) => surface.draw_image(image, size),
                                Err(e) => eprintln!(
                                    "画像を PDF に入れられません ({}): {e}",
                                    path.display()
                                ),
                            }
                        }
                    }
                    surface.pop();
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
    use crate::fonts::FontSet;
    use crate::images::ImageStore;

    #[test]
    fn renders_front_and_back_pages() {
        let Ok(fonts) = FontSet::load() else { return };
        let images = ImageStore::default();
        let res = Res {
            fonts: &fonts,
            images: &images,
        };
        let deck = Deck::sample();
        let sheets = all_sheets(&deck);
        assert_eq!(sheets, vec![(0, Side::Front), (0, Side::Back)]);
        let pdf = render(&deck, &sheets, &res, false).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        let rotated = render(&deck, &sheets, &res, true).unwrap();
        assert!(rotated.starts_with(b"%PDF"));
    }

    #[test]
    fn embeds_svg_and_png_images() {
        let Ok(fonts) = FontSet::load() else { return };
        let dir = std::env::temp_dir().join(format!("flashcard-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("r.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect x="20" y="10" width="80" height="20" fill="none" stroke="black" stroke-width="3"/><text x="2" y="38" font-size="10">R1 100Ω</text></svg>"#,
        )
        .unwrap();
        let png = dir.join("p.png");
        image::RgbaImage::from_pixel(4, 2, image::Rgba([255, 0, 0, 255]))
            .save(&png)
            .unwrap();
        let mut deck = Deck::sample();
        deck.cards[0].image = svg.display().to_string();
        deck.cards[0].answer_image = png.display().to_string();
        let images = ImageStore::default();
        let res = Res {
            fonts: &fonts,
            images: &images,
        };
        let plain = render(&Deck::sample(), &all_sheets(&deck), &res, false).unwrap();
        let with_images = render(&deck, &all_sheets(&deck), &res, false).unwrap();
        assert!(with_images.len() > plain.len());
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
