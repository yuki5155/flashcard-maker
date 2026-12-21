//! A4 1 枚にカードをどう並べるか、カードの中の文字をどう組むかを決める。
//! 結果は描画命令 (`Op`) の列で、PDF 出力と画面のプレビューの両方がこれを描く。
//! 単位はすべて pt (1/72 インチ)、原点は用紙の左上。

use serde::{Deserialize, Serialize};

use std::path::{Path, PathBuf};

use crate::fonts::FontSet;
use crate::images::ImageStore;
use crate::model::{Card, Deck};

pub const PAGE_W: f32 = 595.2756;
pub const PAGE_H: f32 = 841.8898;
pub const MAX_COLS: usize = 4;
pub const MAX_ROWS: usize = 8;

/// 行の高さ (文字サイズに対する比)
const LINE_HEIGHT: f32 = 1.4;
/// 行の上端からベースラインまで (CJK フォントの字面の目安)
const BASELINE: f32 = (LINE_HEIGHT - 1.0) / 2.0 + 0.88;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Option<Self> {
        ((1..=MAX_COLS).contains(&cols) && (1..=MAX_ROWS).contains(&rows))
            .then_some(Self { cols, rows })
    }

    pub fn per_page(self) -> usize {
        self.cols * self.rows
    }

    /// カード 1 枚の大きさ (pt)
    pub fn card_size(self) -> (f32, f32) {
        (PAGE_W / self.cols as f32, PAGE_H / self.rows as f32)
    }

    pub fn pages(self, cards: usize) -> usize {
        cards.div_ceil(self.per_page()).max(1)
    }
}

/// 問題数から並べ方を決める。
/// カードが横長 (縦横比 0.95〜2.0) になる並べ方のうち、1 枚がいちばん大きくなるものを選ぶ。
/// 1 枚に収まらない (32 問超) ときは、各ページの枚数がそろうように割ってから選ぶ。
pub fn auto_grid(cards: usize) -> Grid {
    let max = MAX_COLS * MAX_ROWS;
    let mut n = cards.max(1);
    if n > max {
        let pages = n.div_ceil(max);
        n = n.div_ceil(pages);
    }
    let mut best: Option<(Grid, f32, usize, f32)> = None;
    for cols in 1..=MAX_COLS {
        for rows in 1..=MAX_ROWS {
            let g = Grid { cols, rows };
            if g.per_page() < n {
                continue;
            }
            let (w, h) = g.card_size();
            let aspect = w / h;
            if !(0.95..=2.0).contains(&aspect) {
                continue;
            }
            let area = (w * h).round();
            let empty = g.per_page() - n;
            let off = (aspect - std::f32::consts::SQRT_2).abs();
            let better = match best {
                None => true,
                Some((_, a, e, o)) => {
                    area > a || (area == a && (empty < e || (empty == e && off < o)))
                }
            };
            if better {
                best = Some((g, area, empty, off));
            }
        }
    }
    best.map(|b| b.0).unwrap_or(Grid {
        cols: MAX_COLS,
        rows: MAX_ROWS,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Back,
}

/// 描画命令。色は白黒印刷を前提にグレーの濃さ (0 = 黒, 255 = 白) で持つ。
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// `y` は行の上端
    Text {
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        gray: u8,
        text: String,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        gray: u8,
    },
    /// 裁断用の点線
    CutLine { x1: f32, y1: f32, x2: f32, y2: f32 },
    /// 画像 (縦横比を保って収めた位置と大きさ)
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        path: PathBuf,
    },
}

/// レイアウトに使うフォントと画像
pub struct Res<'a> {
    pub fonts: &'a FontSet,
    pub images: &'a ImageStore,
}

impl Op {
    /// テキストのベースラインの y
    pub fn baseline(y: f32, size: f32) -> f32 {
        y + BASELINE * size
    }
}

/// 1 ページ分 (表 or 裏) の描画命令。
/// 裏は長辺とじの両面印刷に合わせて列を左右反転する (表の真裏に同じカードの答えが来る)。
pub fn sheet_ops(deck: &Deck, page: usize, side: Side, res: &Res) -> Vec<Op> {
    let grid = deck.effective_grid();
    let (w, h) = grid.card_size();
    let mut ops = Vec::new();
    for slot in 0..grid.per_page() {
        let index = page * grid.per_page() + slot;
        let Some(card) = deck.cards.get(index) else {
            break;
        };
        let col = slot % grid.cols;
        let col = match side {
            Side::Front => col,
            Side::Back => grid.cols - 1 - col,
        };
        let row = slot / grid.cols;
        let x = col as f32 * w;
        let y = row as f32 * h;
        card_ops(card, index + 1, (x, y, w, h), side, res, &mut ops);
    }
    // 外周はプリンターの余白で欠けるので、内側の線だけ引く
    for c in 1..grid.cols {
        let x = c as f32 * w;
        ops.push(Op::CutLine {
            x1: x,
            y1: 0.0,
            x2: x,
            y2: PAGE_H,
        });
    }
    for r in 1..grid.rows {
        let y = r as f32 * h;
        ops.push(Op::CutLine {
            x1: 0.0,
            y1: y,
            x2: PAGE_W,
            y2: y,
        });
    }
    ops
}

fn card_ops(
    card: &Card,
    number: usize,
    (x, y, w, h): (f32, f32, f32, f32),
    side: Side,
    res: &Res,
    ops: &mut Vec<Op>,
) {
    let fonts = res.fonts;
    let pad = (w.min(h) * 0.1).clamp(12.0, 28.0);
    let head = (h * 0.075).clamp(5.5, 9.0);
    // 外側のカードはプリンターの余白 (約 3mm) にかからないよう、端から 3.5mm 以上あける
    let head_top = y + pad * 0.85;
    let tag_h = head * 1.6;

    let (tag, label) = match side {
        Side::Front => (card.category.trim(), format!("Q{number}")),
        Side::Back => ("答え", format!("A{number}")),
    };
    if !tag.is_empty() {
        let tw = fonts.width(tag, true, head);
        ops.push(Op::Rect {
            x: x + pad,
            y: head_top,
            w: tw + head * 0.9,
            h: tag_h,
            gray: if side == Side::Front { 0x33 } else { 0x77 },
        });
        ops.push(Op::Text {
            x: x + pad + head * 0.45,
            y: head_top + (tag_h - head * LINE_HEIGHT) / 2.0,
            size: head,
            bold: true,
            gray: 0xFF,
            text: tag.to_string(),
        });
    }
    let lw = fonts.width(&label, false, head);
    ops.push(Op::Text {
        x: x + w - pad - lw,
        y: head_top + (tag_h - head * LINE_HEIGHT) / 2.0,
        size: head,
        bold: false,
        gray: 0x88,
        text: label,
    });

    let left = x + pad;
    let cw = w - pad * 2.0;
    let top = head_top + tag_h + head * 0.6;
    let ch = y + h - pad * 0.7 - top;

    let image = match side {
        Side::Front => card.image.trim(),
        Side::Back => card.answer_image.trim(),
    };
    if !image.is_empty() {
        card_with_image(
            card,
            side,
            Path::new(image),
            (left, top, cw, ch),
            h,
            res,
            ops,
        );
        return;
    }

    match side {
        Side::Front => {
            let block = fit(
                fonts,
                &card.question,
                true,
                cw,
                ch,
                (h * 0.13).clamp(7.0, 22.0),
                5.0,
                false,
            );
            let y0 = top + (ch - block.height()) / 2.0;
            block.push(ops, fonts, left, cw, y0, false, 0x11);
        }
        Side::Back => {
            let note = card.note.trim();
            let note_block = (!note.is_empty()).then(|| {
                fit(
                    fonts,
                    note,
                    false,
                    cw,
                    ch * 0.4,
                    (h * 0.075).clamp(5.0, 10.5),
                    4.5,
                    false,
                )
            });
            let gap = note_block.as_ref().map_or(0.0, |b| b.size * 0.5);
            let note_h = note_block.as_ref().map_or(0.0, |b| b.height());
            let answer = fit(
                fonts,
                &card.answer,
                true,
                cw,
                ch - note_h - gap,
                (h * 0.18).clamp(8.0, 26.0),
                5.0,
                true,
            );
            let answer_h = answer.height();
            let y0 = top + (ch - answer_h - gap - note_h) / 2.0;
            answer.push(ops, fonts, left, cw, y0, true, 0x00);
            if let Some(b) = note_block {
                b.push(ops, fonts, left, cw, y0 + answer_h + gap, true, 0x44);
            }
        }
    }
}

/// 画像付きのカード。上から 文字 → 画像 (裏は 答え → 画像 → 補足) の順に積み、残りを画像に使う
fn card_with_image(
    card: &Card,
    side: Side,
    image: &Path,
    (left, top, cw, ch): (f32, f32, f32, f32),
    h: f32,
    res: &Res,
    ops: &mut Vec<Op>,
) {
    let fonts = res.fonts;
    match side {
        Side::Front => {
            let question = card.question.trim();
            let block = (!question.is_empty()).then(|| {
                fit(
                    fonts,
                    question,
                    true,
                    cw,
                    ch * 0.38,
                    (h * 0.1).clamp(6.0, 15.0),
                    5.0,
                    false,
                )
            });
            let text_h = block.as_ref().map_or(0.0, |b| b.height());
            let gap = block.as_ref().map_or(0.0, |b| b.size * 0.4);
            if let Some(b) = block {
                b.push(ops, fonts, left, cw, top, false, 0x11);
            }
            image_ops(
                res,
                image,
                (left, top + text_h + gap, cw, ch - text_h - gap),
                ops,
            );
        }
        Side::Back => {
            let answer = card.answer.trim();
            let answer_block = (!answer.is_empty()).then(|| {
                fit(
                    fonts,
                    answer,
                    true,
                    cw,
                    ch * 0.3,
                    (h * 0.14).clamp(7.0, 20.0),
                    5.0,
                    true,
                )
            });
            let note = card.note.trim();
            let note_block = (!note.is_empty()).then(|| {
                fit(
                    fonts,
                    note,
                    false,
                    cw,
                    ch * 0.22,
                    (h * 0.07).clamp(5.0, 10.0),
                    4.5,
                    false,
                )
            });
            let answer_h = answer_block.as_ref().map_or(0.0, |b| b.height());
            let note_h = note_block.as_ref().map_or(0.0, |b| b.height());
            let gap1 = answer_block.as_ref().map_or(0.0, |b| b.size * 0.4);
            let gap2 = note_block.as_ref().map_or(0.0, |b| b.size * 0.5);
            if let Some(b) = answer_block {
                b.push(ops, fonts, left, cw, top, true, 0x00);
            }
            let img_top = top + answer_h + gap1;
            let img_h = ch - answer_h - gap1 - note_h - gap2;
            image_ops(res, image, (left, img_top, cw, img_h), ops);
            if let Some(b) = note_block {
                b.push(ops, fonts, left, cw, top + ch - note_h, true, 0x44);
            }
        }
    }
}

/// 枠 (ax, ay, aw, ah) の中央に、縦横比を保って画像を置く。読めなければ灰色の枠と注意書き
fn image_ops(res: &Res, path: &Path, (ax, ay, aw, ah): (f32, f32, f32, f32), ops: &mut Vec<Op>) {
    if aw < 4.0 || ah < 4.0 {
        return;
    }
    match res.images.get(path) {
        Some(img) => {
            let scale = (aw / img.width).min(ah / img.height);
            let (w, h) = (img.width * scale, img.height * scale);
            ops.push(Op::Image {
                x: ax + (aw - w) / 2.0,
                y: ay + (ah - h) / 2.0,
                w,
                h,
                path: path.to_path_buf(),
            });
        }
        None => {
            ops.push(Op::Rect {
                x: ax,
                y: ay,
                w: aw,
                h: ah,
                gray: 0xEE,
            });
            let size = (ah * 0.15).clamp(4.5, 8.0);
            let text = "画像が見つかりません";
            let tw = res.fonts.width(text, false, size);
            ops.push(Op::Text {
                x: ax + (aw - tw).max(0.0) / 2.0,
                y: ay + (ah - size * LINE_HEIGHT) / 2.0,
                size,
                bold: false,
                gray: 0x66,
                text: text.into(),
            });
        }
    }
}

/// 枠に収まるよう文字サイズを決めて折り返したテキスト
struct Block {
    size: f32,
    bold: bool,
    lines: Vec<String>,
}

impl Block {
    fn height(&self) -> f32 {
        self.lines.len() as f32 * self.size * LINE_HEIGHT
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        self,
        ops: &mut Vec<Op>,
        fonts: &FontSet,
        left: f32,
        width: f32,
        top: f32,
        center: bool,
        gray: u8,
    ) {
        for (i, line) in self.lines.into_iter().enumerate() {
            let x = if center {
                left + (width - fonts.width(&line, self.bold, self.size)) / 2.0
            } else {
                left
            };
            ops.push(Op::Text {
                x,
                y: top + i as f32 * self.size * LINE_HEIGHT,
                size: self.size,
                bold: self.bold,
                gray,
                text: line,
            });
        }
    }
}

/// `start` から 0.5pt ずつ小さくして、幅 `max_w`・高さ `max_h` に収まる大きさを探す。
/// `min` まで縮めても入らなければ、入る行数で切って末尾を「…」にする。
#[allow(clippy::too_many_arguments)]
fn fit(
    fonts: &FontSet,
    text: &str,
    bold: bool,
    max_w: f32,
    max_h: f32,
    start: f32,
    min: f32,
    one_line_first: bool,
) -> Block {
    let text = text.trim();
    // 短い答えは、6 割の大きさまでなら折り返すより 1 行に収める (「円」だけが次の行に残るのを防ぐ)
    if one_line_first && !text.contains('\n') {
        let mut size = start;
        while size >= (start * 0.6).max(min) {
            if fonts.width(text, bold, size) <= max_w && size * LINE_HEIGHT <= max_h {
                return Block {
                    size,
                    bold,
                    lines: vec![text.to_string()],
                };
            }
            size -= 0.5;
        }
    }
    let mut size = start.max(min);
    loop {
        let lines = wrap(fonts, text, bold, size, max_w);
        let h = lines.len() as f32 * size * LINE_HEIGHT;
        if h <= max_h || size <= min {
            let mut block = Block { size, bold, lines };
            let max_lines = ((max_h / (size * LINE_HEIGHT)).floor() as usize).max(1);
            if block.lines.len() > max_lines {
                block.lines.truncate(max_lines);
                let last = block.lines.last_mut().expect("1 行以上ある");
                while !last.is_empty() && fonts.width(&format!("{last}…"), bold, size) > max_w {
                    last.pop();
                }
                last.push('…');
            }
            return block;
        }
        size -= 0.5;
    }
}

/// 行末に来てはいけない文字 (次の行へ送る)
const NO_LINE_END: &str = "（(「『【〔［[";

/// 行頭に来てはいけない文字 (前の行にぶら下げる)
const NO_LINE_START: &str =
    "、。，．,.)）」』】〕！？!?ーぁぃぅぇぉっゃゅょァィゥェォッャュョ…・：:；;％%";

/// 折り返し。英数字の連続は 1 語として扱い、それ以外は 1 文字ずつ折り返せる。
pub fn wrap(fonts: &FontSet, text: &str, bold: bool, size: f32, max_w: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.trim().split('\n') {
        let mut line = String::new();
        for token in tokens(para) {
            let candidate = format!("{line}{token}");
            if line.is_empty() || fonts.width(&candidate, bold, size) <= max_w {
                line = candidate;
                continue;
            }
            let mut next = token.trim_start().to_string();
            // 行頭禁則: 句読点などは、前の行の最後の 1 文字と一緒に次の行へ送る (はみ出さない)
            if next.starts_with(|c| NO_LINE_START.contains(c)) {
                move_last_char(&mut line, &mut next);
            }
            // 行末禁則: 開き括弧で行を終わらせない
            while line.ends_with(|c| NO_LINE_END.contains(c))
                && move_last_char(&mut line, &mut next)
            {}
            out.push(line.trim_end().to_string());
            line = next;
        }
        out.push(line.trim_end().to_string());
    }
    // 1 語が長すぎて幅を超える行は文字単位で割る
    out.into_iter()
        .flat_map(|l| split_long(fonts, &l, bold, size, max_w))
        .collect()
}

/// `line` の最後の 1 文字を `next` の先頭へ移す。英単語の途中や、行が空になる場合は移さない。
fn move_last_char(line: &mut String, next: &mut String) -> bool {
    let mut chars = line.chars();
    let (Some(last), Some(_)) = (chars.next_back(), chars.next_back()) else {
        return false;
    };
    if last.is_ascii_alphanumeric() {
        return false;
    }
    line.pop();
    next.insert(0, last);
    true
}

fn tokens(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            word.push(c);
        } else {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            out.push(c.to_string());
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

fn split_long(fonts: &FontSet, line: &str, bold: bool, size: f32, max_w: f32) -> Vec<String> {
    if fonts.width(line, bold, size) <= max_w {
        return vec![line.to_string()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in line.chars() {
        let candidate = format!("{cur}{c}");
        if !cur.is_empty()
            && fonts.width(&candidate, bold, size) > max_w
            && !NO_LINE_START.contains(c)
        {
            out.push(std::mem::take(&mut cur));
            cur.push(c);
        } else {
            cur = candidate;
        }
    }
    out.push(cur);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_grid_matches_hand_made_layouts() {
        // 手で作ったサンプルと同じになる
        assert_eq!(auto_grid(8), Grid { cols: 2, rows: 4 });
        assert_eq!(auto_grid(18), Grid { cols: 3, rows: 6 });
        assert_eq!(auto_grid(32), Grid { cols: 4, rows: 8 });
    }

    #[test]
    fn auto_grid_fits_all_cards_and_shrinks_as_cards_increase() {
        let mut last_area = f32::MAX;
        for n in 1..=32 {
            let g = auto_grid(n);
            assert!(g.per_page() >= n, "{n} 問が {g:?} に入らない");
            let (w, h) = g.card_size();
            assert!(w * h <= last_area + 0.5, "{n} 問でカードが大きくなった");
            last_area = w * h;
        }
    }

    #[test]
    fn auto_grid_spreads_evenly_over_pages() {
        // 40 問 → 2 ページ × 20 問ぶんの並べ方 (32 + 8 ではなく)
        let g = auto_grid(40);
        assert!(g.per_page() >= 20 && g.per_page() < 32, "{g:?}");
        assert_eq!(g.pages(40), 2);
    }

    #[test]
    fn grid_new_rejects_out_of_range() {
        assert!(Grid::new(0, 3).is_none());
        assert!(Grid::new(5, 3).is_none());
        assert!(Grid::new(4, 9).is_none());
        assert!(Grid::new(4, 8).is_some());
    }

    fn fonts() -> Option<FontSet> {
        FontSet::load().ok()
    }

    fn res(fonts: &FontSet) -> Res<'_> {
        static IMAGES: std::sync::OnceLock<ImageStore> = std::sync::OnceLock::new();
        Res {
            fonts,
            images: IMAGES.get_or_init(ImageStore::default),
        }
    }

    #[test]
    fn image_keeps_aspect_ratio_inside_card() {
        let Some(f) = fonts() else { return };
        let dir = std::env::temp_dir().join(format!("flashcard-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("wide.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100"/>"#,
        )
        .unwrap();
        let mut deck = Deck::sample();
        deck.cards[0].image = svg.display().to_string();
        deck.cards[1].image = "/nonexistent/missing.svg".into();
        let ops = sheet_ops(&deck, 0, Side::Front, &res(&f));
        let (cw, ch) = deck.effective_grid().card_size();
        let img = ops
            .iter()
            .find_map(|op| match op {
                Op::Image { x, y, w, h, .. } => Some((*x, *y, *w, *h)),
                _ => None,
            })
            .expect("画像の命令がある");
        assert!((img.2 / img.3 - 4.0).abs() < 0.01, "縦横比 4:1 のまま");
        assert!(img.0 >= 0.0 && img.0 + img.2 <= cw && img.1 + img.3 <= ch);
        // 見つからない画像は注意書きになる
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Text { text, .. } if text == "画像が見つかりません"))
        );
        // 問題文も画像の上に残っている
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Text { y, .. } if *y < img.1))
        );
    }

    #[test]
    fn wrap_respects_width_and_kinsoku() {
        let Some(f) = fonts() else { return };
        let lines = wrap(&f, "宅建業の免許の有効期間は何年？", false, 10.0, 60.0);
        assert!(lines.len() > 1);
        for l in &lines {
            assert!(!l.starts_with('？'), "行頭に？: {lines:?}");
        }
        assert_eq!(lines.concat(), "宅建業の免許の有効期間は何年？");
    }

    #[test]
    fn wrap_never_overflows_or_ends_with_open_bracket() {
        let Some(f) = fonts() else { return };
        let text = "営業保証金の額は？（主たる事務所／従たる事務所）定期建物賃貸借（定期借家）を結ぶための要件は？";
        for w in [50.0, 60.0, 70.0, 80.0, 90.0, 100.0, 120.0] {
            let lines = wrap(&f, text, true, 10.0, w);
            assert_eq!(lines.concat(), text);
            for l in &lines {
                assert!(
                    f.width(l, true, 10.0) <= w + 0.01,
                    "{w}: はみ出し {lines:?}"
                );
                assert!(!l.ends_with('（'), "{w}: 行末に（ {lines:?}");
                assert!(
                    !l.starts_with(['？', '、', '）']),
                    "{w}: 行頭禁則 {lines:?}"
                );
            }
        }
    }

    #[test]
    fn wrap_keeps_ascii_words_together() {
        let Some(f) = fonts() else { return };
        let lines = wrap(&f, "答えは Rust です", false, 10.0, 40.0);
        assert!(lines.iter().any(|l| l.contains("Rust")), "{lines:?}");
    }

    #[test]
    fn back_mirrors_columns() {
        let Some(f) = fonts() else { return };
        let deck = Deck::sample();
        let first_x = |side| {
            sheet_ops(&deck, 0, side, &res(&f))
                .into_iter()
                .find_map(|op| match op {
                    Op::Text { x, text, .. } if text == "Q1" || text == "A1" => Some(x),
                    _ => None,
                })
                .unwrap()
        };
        let (w, _) = deck.effective_grid().card_size();
        assert!(first_x(Side::Front) < w);
        assert!(first_x(Side::Back) > PAGE_W - w);
    }

    #[test]
    fn long_text_is_truncated_inside_card() {
        let Some(f) = fonts() else { return };
        let mut deck = Deck::sample();
        deck.cards[0].question = "とても長い問題文".repeat(40);
        deck.grid = Grid::new(4, 8);
        let (_, h) = deck.effective_grid().card_size();
        for op in sheet_ops(&deck, 0, Side::Front, &res(&f)) {
            if let Op::Text { y, size, .. } = op {
                assert!(y + size <= PAGE_H);
                // 1 枚目のカードの文字は 1 行目のカードの中に収まる
                if y < h {
                    assert!(y + size * LINE_HEIGHT <= h + 0.5);
                }
            }
        }
    }
}
