//! 日本語フォントの読み込みと文字幅の計測。
//! PDF・プレビューとも同じフォントで組むので、ここで測った幅で折り返しを決める。

use std::sync::Arc;

#[cfg(target_os = "macos")]
const REGULAR: &[&str] = &["/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc"];
#[cfg(target_os = "macos")]
const BOLD: &[&str] = &["/System/Library/Fonts/ヒラギノ角ゴシック W6.ttc"];

#[cfg(not(target_os = "macos"))]
const REGULAR: &[&str] = &[
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf",
];
#[cfg(not(target_os = "macos"))]
const BOLD: &[&str] = &[
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Bold.ttc",
];

#[derive(Clone)]
pub struct FontSet {
    pub regular: Arc<Vec<u8>>,
    pub bold: Arc<Vec<u8>>,
}

impl FontSet {
    /// OS の日本語フォントを探す。`FLASHCARD_FONT` / `FLASHCARD_FONT_BOLD` で上書きできる。
    pub fn load() -> anyhow::Result<Self> {
        let read = |env: &str, candidates: &[&str]| -> Option<Vec<u8>> {
            if let Some(p) = std::env::var_os(env) {
                return std::fs::read(p).ok();
            }
            candidates.iter().find_map(|p| std::fs::read(p).ok())
        };
        let regular = read("FLASHCARD_FONT", REGULAR).ok_or_else(|| {
            anyhow::anyhow!(
                "日本語フォントが見つかりません (FLASHCARD_FONT でフォントファイルを指定できます)"
            )
        })?;
        let bold = read("FLASHCARD_FONT_BOLD", BOLD).unwrap_or_else(|| regular.clone());
        for data in [&regular, &bold] {
            ttf_parser::Face::parse(data, 0)?;
        }
        Ok(Self {
            regular: Arc::new(regular),
            bold: Arc::new(bold),
        })
    }

    pub fn data(&self, bold: bool) -> &Arc<Vec<u8>> {
        if bold { &self.bold } else { &self.regular }
    }

    fn face(&self, bold: bool) -> ttf_parser::Face<'_> {
        ttf_parser::Face::parse(self.data(bold), 0).expect("load() で確認済み")
    }

    /// 文字列の幅 (pt)
    pub fn width(&self, text: &str, bold: bool, size: f32) -> f32 {
        let face = self.face(bold);
        let upem = face.units_per_em() as f32;
        let units: u32 = text
            .chars()
            .map(|c| {
                face.glyph_index(c)
                    .and_then(|g| face.glyph_hor_advance(g))
                    .map(u32::from)
                    // フォントにない文字は全角幅とみなす
                    .unwrap_or(upem as u32)
            })
            .sum();
        units as f32 / upem * size
    }
}
