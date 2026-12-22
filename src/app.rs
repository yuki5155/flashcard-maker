//! 画面。左: カードの一覧と編集、中央: A4 のプレビュー、下: MCP サーバーの状態。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use egui::{Color32, FontFamily, FontId, Pos2, Rect, RichText, Stroke, Vec2};

use crate::fonts::FontSet;
use crate::images::{self, ImageStore};
use crate::layout::{self, Grid, MAX_COLS, MAX_ROWS, Op, PAGE_H, PAGE_W, Res, Side};
use crate::model::{Card, SharedDeck};
use crate::{pdf, print, store};

const MM_PER_PT: f32 = 25.4 / 72.0;

pub struct App {
    state: SharedDeck,
    fonts: Option<FontSet>,
    font_error: Option<String>,
    images: Arc<ImageStore>,
    /// プレビュー用の画像 (ファイルの更新時刻が変わったら作り直す)
    textures: HashMap<PathBuf, (Option<SystemTime>, egui::TextureHandle)>,
    mcp: Result<String, String>,
    selected: Option<usize>,
    page: usize,
    side: Side,
    saved_rev: u64,
    status: String,
    print: Option<PrintFlow>,
    preview_cache: Option<((u64, usize, Side), Vec<Op>)>,
    screenshot: Option<(PathBuf, u32)>,
}

/// 手動両面印刷の進み具合。`sheets` (表 1, 裏 1, 表 2, …) の `pos` 番目を次に刷る。
struct PrintFlow {
    printers: Vec<String>,
    printer: String,
    mono: bool,
    rotate_back: bool,
    sheets: Vec<(usize, Side)>,
    pos: usize,
    message: String,
}

impl App {
    pub fn new(
        state: SharedDeck,
        fonts: Result<FontSet, String>,
        images: Arc<ImageStore>,
        mcp: Result<String, String>,
    ) -> Self {
        let (fonts, font_error) = match fonts {
            Ok(f) => (Some(f), None),
            Err(e) => (None, Some(e)),
        };
        let saved_rev = state.lock().expect("lock").rev;
        let selected = (!state.lock().expect("lock").deck.cards.is_empty()).then_some(0);
        Self {
            state,
            fonts,
            font_error,
            images,
            textures: HashMap::new(),
            mcp,
            selected,
            page: 0,
            side: Side::Front,
            saved_rev,
            status: String::new(),
            print: None,
            preview_cache: None,
            screenshot: std::env::var_os("FLASHCARD_SCREENSHOT").map(|p| (p.into(), 0)),
        }
    }

    // ------------------------------------------------------------ 上のバー

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("タイトル");
            {
                let mut s = self.state.lock().expect("lock");
                let mut title = s.deck.title.clone();
                if ui
                    .add(egui::TextEdit::singleline(&mut title).desired_width(200.0))
                    .changed()
                {
                    s.deck.title = title;
                    s.rev += 1;
                }
            }
            ui.separator();
            if ui.button("開く…").clicked() {
                self.open_json();
            }
            if ui.button("別名で保存…").clicked() {
                self.save_json();
            }
            ui.separator();
            let has_fonts = self.fonts.is_some();
            if ui
                .add_enabled(has_fonts, egui::Button::new("PDF を書き出す…"))
                .clicked()
            {
                self.export_pdf();
            }
            if ui
                .add_enabled(has_fonts, egui::Button::new("🖨 印刷…"))
                .clicked()
            {
                self.open_print();
            }
            ui.separator();
            self.layout_picker(ui);
        });
    }

    fn layout_picker(&mut self, ui: &mut egui::Ui) {
        let mut s = self.state.lock().expect("lock");
        let n = s.deck.cards.len();
        let current = s.deck.grid;
        let label = |g: Grid| {
            let (w, h) = g.card_size();
            format!(
                "{}列×{}行 ({}枚/ページ・約{:.0}×{:.0}mm)",
                g.cols,
                g.rows,
                g.per_page(),
                w * MM_PER_PT,
                h * MM_PER_PT
            )
        };
        let auto = layout::auto_grid(n);
        let text = match current {
            None => format!("自動: {}", label(auto)),
            Some(g) => label(g),
        };
        let mut chosen = current;
        ui.label("並べ方");
        egui::ComboBox::from_id_salt("grid")
            .selected_text(text)
            .width(300.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut chosen,
                    None,
                    format!("自動 (問題数に合わせる): {}", label(auto)),
                );
                for g in choices() {
                    ui.selectable_value(&mut chosen, Some(g), label(g));
                }
            });
        if chosen != current {
            s.deck.grid = chosen;
            s.rev += 1;
        }
    }

    // ------------------------------------------------------------ 左: 一覧と編集

    fn card_panel(&mut self, ui: &mut egui::Ui) {
        let mut s = self.state.lock().expect("lock");
        let before = s.deck.cards.clone();
        let per_page = s.deck.effective_grid().per_page();
        let cards = &mut s.deck.cards;
        if self.selected.is_some_and(|i| i >= cards.len()) {
            self.selected = cards.len().checked_sub(1);
        }

        ui.horizontal(|ui| {
            ui.heading(format!("カード {} 問", cards.len()));
        });
        ui.horizontal(|ui| {
            if ui.button("＋ 追加").clicked() {
                let category = self
                    .selected
                    .and_then(|i| cards.get(i))
                    .map(|c| c.category.clone())
                    .unwrap_or_default();
                let at = self.selected.map_or(cards.len(), |i| i + 1);
                cards.insert(
                    at,
                    Card {
                        category,
                        ..Default::default()
                    },
                );
                self.selected = Some(at);
            }
            let sel = self.selected;
            if ui
                .add_enabled(sel.is_some(), egui::Button::new("削除"))
                .clicked()
                && let Some(i) = sel
            {
                cards.remove(i);
                self.selected = if cards.is_empty() {
                    None
                } else {
                    Some(i.min(cards.len() - 1))
                };
            }
            if ui
                .add_enabled(sel.is_some_and(|i| i > 0), egui::Button::new("↑"))
                .clicked()
                && let Some(i) = sel
            {
                cards.swap(i, i - 1);
                self.selected = Some(i - 1);
            }
            if ui
                .add_enabled(
                    sel.is_some_and(|i| i + 1 < cards.len()),
                    egui::Button::new("↓"),
                )
                .clicked()
                && let Some(i) = sel
            {
                cards.swap(i, i + 1);
                self.selected = Some(i + 1);
            }
        });
        ui.add_space(4.0);

        let list_h = (ui.available_height() * 0.45).max(120.0);
        egui::ScrollArea::vertical()
            .id_salt("cards")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, c) in cards.iter().enumerate() {
                    let first = c.question.lines().next().unwrap_or("");
                    let mut q: String = first.chars().take(20).collect();
                    if first.chars().count() > 20 {
                        q.push('…');
                    }
                    let q = if q.is_empty() {
                        "(問題が空です)".to_string()
                    } else {
                        q
                    };
                    // 「この記号は？」のように問題文が同じカードを見分けられるよう、画像の名前も出す
                    let image = Path::new(&c.image)
                        .file_stem()
                        .map(|n| format!("  🖼 {}", n.to_string_lossy()))
                        .unwrap_or_default();
                    let text = format!("{:>3}. {q}{image}", i + 1);
                    if ui
                        .selectable_label(self.selected == Some(i), text)
                        .clicked()
                    {
                        self.selected = Some(i);
                        // そのカードのあるページを表示する
                        self.page = i / per_page;
                    }
                }
            });
        ui.separator();

        if let Some(card) = self.selected.and_then(|i| cards.get_mut(i)) {
            let width = ui.available_width();
            egui::ScrollArea::vertical()
                .id_salt("editor")
                .show(ui, |ui| {
                    ui.label(RichText::new("ラベル (任意)").small().weak());
                    ui.add(egui::TextEdit::singleline(&mut card.category).desired_width(width));
                    ui.label(RichText::new("問題 (表)").small().weak());
                    ui.add(
                        egui::TextEdit::multiline(&mut card.question)
                            .desired_rows(3)
                            .desired_width(width),
                    );
                    ui.label(RichText::new("答え (裏・大きく表示)").small().weak());
                    ui.add(
                        egui::TextEdit::multiline(&mut card.answer)
                            .desired_rows(2)
                            .desired_width(width),
                    );
                    ui.label(RichText::new("補足 (裏・小さく表示、任意)").small().weak());
                    ui.add(
                        egui::TextEdit::multiline(&mut card.note)
                            .desired_rows(2)
                            .desired_width(width),
                    );
                    ui.add_space(4.0);
                    image_picker(ui, "画像 (表・問題文の下)", &mut card.image);
                    image_picker(ui, "画像 (裏・答えの下)", &mut card.answer_image);
                });
        } else {
            ui.label(RichText::new("カードを選ぶとここで編集できます").weak());
        }

        if s.deck.cards != before {
            s.rev += 1;
        }
    }

    // ------------------------------------------------------------ 中央: プレビュー

    fn preview(&mut self, ui: &mut egui::Ui) {
        let (rev, deck) = {
            let s = self.state.lock().expect("lock");
            (s.rev, s.deck.clone())
        };
        let grid = deck.effective_grid();
        let pages = grid.pages(deck.cards.len());
        self.page = self.page.min(pages - 1);

        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.side, Side::Front, "表 (問題)");
            ui.selectable_value(&mut self.side, Side::Back, "裏 (答え)");
            ui.separator();
            if ui
                .add_enabled(self.page > 0, egui::Button::new("◀"))
                .clicked()
            {
                self.page -= 1;
            }
            ui.label(format!("{} / {} 枚目", self.page + 1, pages));
            if ui
                .add_enabled(self.page + 1 < pages, egui::Button::new("▶"))
                .clicked()
            {
                self.page += 1;
            }
            ui.separator();
            let (w, h) = grid.card_size();
            ui.label(
                RichText::new(format!(
                    "{}列×{}行・1枚 約{:.0}×{:.0}mm{}",
                    grid.cols,
                    grid.rows,
                    w * MM_PER_PT,
                    h * MM_PER_PT,
                    if self.side == Side::Back {
                        "・裏は列が左右反転"
                    } else {
                        ""
                    }
                ))
                .weak(),
            );
        });

        let Some(fonts) = &self.fonts else {
            ui.colored_label(Color32::RED, self.font_error.clone().unwrap_or_default());
            return;
        };
        let key = (rev, self.page, self.side);
        if self.preview_cache.as_ref().map(|c| c.0) != Some(key) {
            let res = Res {
                fonts,
                images: &self.images,
            };
            self.preview_cache = Some((key, layout::sheet_ops(&deck, self.page, self.side, &res)));
        }
        let ops = self.preview_cache.as_ref().expect("直前に入れた").1.clone();
        let ops = &ops;

        let avail = ui.available_rect_before_wrap().shrink(12.0);
        let scale = (avail.width() / PAGE_W)
            .min(avail.height() / PAGE_H)
            .max(0.1);
        let size = Vec2::new(PAGE_W, PAGE_H) * scale;
        let page = Rect::from_center_size(avail.center(), size);
        let painter = ui.painter_at(page.expand(6.0));
        painter.rect_filled(
            page.translate(Vec2::splat(3.0)),
            2.0,
            Color32::from_black_alpha(40),
        );
        painter.rect_filled(page, 0.0, Color32::WHITE);
        let to = |x: f32, y: f32| page.min + Vec2::new(x, y) * scale;
        for op in ops {
            match op {
                Op::Text {
                    x,
                    y,
                    size,
                    bold,
                    gray,
                    text,
                } => {
                    let family = if *bold {
                        FontFamily::Name("bold".into())
                    } else {
                        FontFamily::Proportional
                    };
                    painter.text(
                        to(*x, *y + size * 0.2),
                        egui::Align2::LEFT_TOP,
                        text,
                        FontId::new(size * scale, family),
                        Color32::from_gray(*gray),
                    );
                }
                Op::Rect { x, y, w, h, gray } => {
                    painter.rect_filled(
                        Rect::from_min_size(to(*x, *y), Vec2::new(*w, *h) * scale),
                        1.0,
                        Color32::from_gray(*gray),
                    );
                }
                Op::Image { x, y, w, h, path } => {
                    if let Some(tex) = self.texture(ui.ctx(), path) {
                        painter.image(
                            tex,
                            Rect::from_min_size(to(*x, *y), Vec2::new(*w, *h) * scale),
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                }
                Op::CutLine { x1, y1, x2, y2 } => {
                    painter.extend(egui::Shape::dashed_line(
                        &[to(*x1, *y1), to(*x2, *y2)],
                        Stroke::new(1.0, Color32::from_gray(0xAA)),
                        4.0,
                        3.0,
                    ));
                }
            }
        }
        // 選択中のカードを枠で示す
        if let Some(i) = self.selected {
            let per = grid.per_page();
            if i / per == self.page {
                let slot = i % per;
                let mut col = slot % grid.cols;
                if self.side == Side::Back {
                    col = grid.cols - 1 - col;
                }
                let (w, h) = grid.card_size();
                let r = Rect::from_min_size(
                    to(col as f32 * w, (slot / grid.cols) as f32 * h),
                    Vec2::new(w, h) * scale,
                );
                painter.rect_stroke(
                    r.shrink(1.5),
                    2.0,
                    Stroke::new(2.0, Color32::from_rgb(0x3b, 0x82, 0xf6)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        let resp = ui.allocate_rect(page, egui::Sense::click());
        if let Some(p) = resp.interact_pointer_pos()
            && resp.clicked()
        {
            self.select_at(p, page, grid, deck.cards.len());
        }
    }

    fn select_at(&mut self, p: Pos2, page: Rect, grid: Grid, len: usize) {
        let rel = (p - page.min) / page.size();
        let mut col = ((rel.x * grid.cols as f32) as usize).min(grid.cols - 1);
        if self.side == Side::Back {
            col = grid.cols - 1 - col;
        }
        let row = ((rel.y * grid.rows as f32) as usize).min(grid.rows - 1);
        let i = self.page * grid.per_page() + row * grid.cols + col;
        if i < len {
            self.selected = Some(i);
        }
    }

    // ------------------------------------------------------------ 下のバー

    fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            match &self.mcp {
                Ok(url) => {
                    ui.label(RichText::new("● MCP").color(Color32::from_rgb(0x16, 0xa3, 0x4a)));
                    ui.label(RichText::new(url).monospace());
                    if ui
                        .button("Claude Code 登録コマンドをコピー")
                        .on_hover_text("claude mcp add --transport http flashcard-maker <URL>")
                        .clicked()
                    {
                        ui.ctx().copy_text(format!(
                            "claude mcp add --transport http flashcard-maker {url}"
                        ));
                        self.status =
                            "コピーしました。ターミナルに貼り付けて実行してください".into();
                    }
                }
                Err(e) => {
                    ui.label(RichText::new(format!("● MCP 停止中: {e}")).color(Color32::RED));
                }
            }
            ui.separator();
            ui.label(RichText::new(&self.status).weak());
        });
    }

    // ------------------------------------------------------------ ファイル

    fn open_json(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        match store::read_json(&path) {
            Ok(mut deck) => {
                deck.resolve_images(&path);
                let mut s = self.state.lock().expect("lock");
                s.deck = deck;
                s.rev += 1;
                self.selected = (!s.deck.cards.is_empty()).then_some(0);
                self.page = 0;
                self.status = format!("開きました: {}", path.display());
            }
            Err(e) => self.status = format!("開けませんでした: {e}"),
        }
    }

    fn save_json(&mut self) {
        let deck = self.state.lock().expect("lock").deck.clone();
        let name = file_stem(&deck.title, "json");
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .set_file_name(name)
            .save_file()
        else {
            return;
        };
        self.status = match store::write_json(&path, &deck) {
            Ok(()) => format!("保存しました: {}", path.display()),
            Err(e) => format!("保存できませんでした: {e}"),
        };
    }

    fn export_pdf(&mut self) {
        let Some(fonts) = &self.fonts else { return };
        let deck = self.state.lock().expect("lock").deck.clone();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name(file_stem(&deck.title, "pdf"))
            .save_file()
        else {
            return;
        };
        let sheets = pdf::all_sheets(&deck);
        let res = Res {
            fonts,
            images: &self.images,
        };
        self.status = match pdf::render(&deck, &sheets, &res, false)
            .and_then(|b| Ok(std::fs::write(&path, b)?))
        {
            Ok(()) => format!(
                "PDF を書き出しました ({} ページ): {}",
                sheets.len(),
                path.display()
            ),
            Err(e) => format!("PDF を書き出せませんでした: {e}"),
        };
    }

    // ------------------------------------------------------------ 印刷 (手動両面)

    fn open_print(&mut self) {
        let (printers, default) = print::printers();
        let printer = default
            .or_else(|| printers.first().cloned())
            .unwrap_or_default();
        let deck = self.state.lock().expect("lock").deck.clone();
        self.print = Some(PrintFlow {
            printers,
            printer,
            mono: true,
            rotate_back: false,
            sheets: pdf::all_sheets(&deck),
            pos: 0,
            message: String::new(),
        });
    }

    fn print_window(&mut self, ctx: &egui::Context) {
        let Some(flow) = &mut self.print else { return };
        let mut open = true;
        let mut do_print = false;
        egui::Window::new("印刷 (手動両面)")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .show(ctx, |ui| {
                if flow.printers.is_empty() {
                    ui.colored_label(
                        Color32::RED,
                        "プリンターが見つかりません (lpstat -e で確認できます)",
                    );
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label("プリンター");
                    egui::ComboBox::from_id_salt("printer")
                        .selected_text(flow.printer.clone())
                        .show_ui(ui, |ui| {
                            for p in &flow.printers {
                                ui.selectable_value(&mut flow.printer, p.clone(), p);
                            }
                        });
                });
                ui.checkbox(&mut flow.mono, "白黒で印刷");
                ui.checkbox(
                    &mut flow.rotate_back,
                    "裏面を 180° 回す (裏が上下逆さに出るプリンター用)",
                );
                ui.separator();

                let total = flow.sheets.len() / 2;
                if flow.pos >= flow.sheets.len() {
                    ui.heading("✔ すべて印刷しました");
                    ui.label("点線で切ればカードの完成です。");
                } else {
                    let (sheet, side) = flow.sheets[flow.pos];
                    ui.label(RichText::new(format!("{} / {} 枚目", sheet + 1, total)).strong());
                    match side {
                        Side::Front => {
                            ui.label("1. 紙 (厚紙) をトレイに 1 枚だけセットします。");
                            ui.label("2. 「表を印刷」を押します。");
                        }
                        Side::Back => {
                            ui.label("1. インクが乾くまで 1〜2 分置きます。");
                            ui.label("2. トレイに残っている紙を取り出します。");
                            ui.label(
                                RichText::new(
                                    "3. 出てきた紙をそのまま裏返して、トレイに 1 枚だけ入れます。",
                                )
                                .strong(),
                            );
                            ui.label("   (印刷した面が上・1 行目のカードが手前)");
                            ui.label("4. 「裏を印刷」を押します。");
                        }
                    }
                    ui.add_space(6.0);
                    let label = if side == Side::Front {
                        "表を印刷"
                    } else {
                        "裏を印刷"
                    };
                    if ui
                        .add_enabled(!flow.printer.is_empty(), egui::Button::new(label))
                        .clicked()
                    {
                        do_print = true;
                    }
                }
                if !flow.message.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(&flow.message).weak());
                }

                // 紙詰まりの誤検知などで刷れなかった面を、もう一度刷れるようにする
                ui.add_space(6.0);
                egui::CollapsingHeader::new("刷り直す (紙詰まりのときなど)")
                    .default_open(flow.pos >= flow.sheets.len())
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("刷り直したい面を選ぶと、そこから続けられます。")
                                .small()
                                .weak(),
                        );
                        let mut jump = None;
                        for (i, &(sheet, side)) in flow.sheets.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let mark = match i.cmp(&flow.pos) {
                                    std::cmp::Ordering::Less => "✔",
                                    std::cmp::Ordering::Equal => "▶",
                                    std::cmp::Ordering::Greater => "  ",
                                };
                                ui.label(format!("{mark} {}", step_label(sheet, side)));
                                if i != flow.pos && ui.small_button("ここから刷る").clicked()
                                {
                                    jump = Some(i);
                                }
                            });
                        }
                        if let Some(i) = jump {
                            flow.pos = i;
                            let (sheet, side) = flow.sheets[i];
                            flow.message = format!("{}から刷り直します", step_label(sheet, side));
                        }
                    });
            });
        if do_print {
            self.print_current();
        }
        if !open {
            self.print = None;
        }
    }

    fn print_current(&mut self) {
        let Some(fonts) = &self.fonts else { return };
        let deck = self.state.lock().expect("lock").deck.clone();
        let Some(flow) = &mut self.print else { return };
        let sheet = flow.sheets[flow.pos];
        let path = std::env::temp_dir().join(format!("flashcard-maker-print-{}.pdf", flow.pos));
        let res = Res {
            fonts,
            images: &self.images,
        };
        let result = pdf::render(&deck, &[sheet], &res, flow.rotate_back)
            .and_then(|b| Ok(std::fs::write(&path, b)?))
            .and_then(|()| print::print_pdf(&flow.printer, &path, flow.mono));
        match result {
            Ok(job) => {
                flow.message = format!("プリンターに送りました ({job})");
                flow.pos += 1;
            }
            Err(e) => flow.message = format!("印刷できませんでした: {e}"),
        }
    }

    /// プレビュー用のテクスチャ。読めない画像は None
    fn texture(&mut self, ctx: &egui::Context, path: &Path) -> Option<egui::TextureId> {
        let img = self.images.get(path)?;
        if let Some((modified, tex)) = self.textures.get(path)
            && *modified == img.modified
        {
            return Some(tex.id());
        }
        let pixels = images::rasterize(&img, 1024)?;
        let tex = ctx.load_texture(
            path.display().to_string(),
            pixels,
            egui::TextureOptions::LINEAR,
        );
        let id = tex.id();
        self.textures
            .insert(path.to_path_buf(), (img.modified, tex));
        Some(id)
    }

    fn autosave(&mut self) {
        let (rev, deck) = {
            let s = self.state.lock().expect("lock");
            (s.rev, s.deck.clone())
        };
        if rev != self.saved_rev {
            self.saved_rev = rev;
            if let Err(e) = store::save(&deck) {
                self.status = format!("自動保存に失敗しました: {e}");
            }
        }
    }

    /// FLASHCARD_SCREENSHOT=<png> で起動すると、画面を保存して終了する (README 用)
    fn run_screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, frame)) = &mut self.screenshot else {
            return;
        };
        *frame += 1;
        // FLASHCARD_SCREENSHOT_PRINT を付けると、印刷の画面を開いた状態で撮る
        let open_print = *frame == 2 && std::env::var_os("FLASHCARD_SCREENSHOT_PRINT").is_some();
        if *frame == 10 {
            crate::shot::request(ctx, path.clone());
        }
        // 保存し終わってから閉じる
        let written = std::fs::metadata(&*path).is_ok_and(|m| m.len() > 0);
        if (*frame > 10 && written) || *frame > 600 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
        if open_print {
            self.open_print();
            if let Some(flow) = &mut self.print {
                // 表を刷り終えたところ (次は裏) を再現する
                flow.pos = 1;
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.run_screenshot(&ctx);
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(2.0);
        });
        egui::Panel::bottom("bottom").show(ui, |ui| self.bottom_bar(ui));
        egui::Panel::left("cards")
            .default_size(380.0)
            .size_range(280.0..=640.0)
            .show(ui, |ui| self.card_panel(ui));
        egui::CentralPanel::default().show(ui, |ui| self.preview(ui));
        self.print_window(&ctx);
        self.autosave();
    }
}

/// 画像の選択欄: ファイル名・「選ぶ…」・「外す」
fn image_picker(ui: &mut egui::Ui, label: &str, path: &mut String) {
    ui.label(RichText::new(label).small().weak());
    ui.horizontal(|ui| {
        if ui.button("選ぶ…").clicked()
            && let Some(p) = rfd::FileDialog::new()
                .add_filter("画像 (PNG / JPEG / SVG)", images::EXTENSIONS)
                .pick_file()
        {
            *path = p.display().to_string();
        }
        if path.is_empty() {
            ui.label(RichText::new("なし").weak());
        } else {
            if ui.button("外す").clicked() {
                path.clear();
                return;
            }
            let name = Path::new(path.as_str())
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            let exists = Path::new(path.as_str()).exists();
            let text = RichText::new(name);
            ui.label(if exists {
                text
            } else {
                text.color(Color32::RED)
            })
            .on_hover_text(path.as_str());
        }
    });
}

/// 印刷の手順の名前 (例: 「1 枚目の裏 (答え)」)
fn step_label(sheet: usize, side: Side) -> String {
    let side = match side {
        Side::Front => "表 (問題)",
        Side::Back => "裏 (答え)",
    };
    format!("{} 枚目の{side}", sheet + 1)
}

/// 並べ方の選択肢 (横長になるもの、枚数の少ない順)
fn choices() -> Vec<Grid> {
    let mut v: Vec<Grid> = (1..=MAX_COLS)
        .flat_map(|c| (1..=MAX_ROWS).filter_map(move |r| Grid::new(c, r)))
        .filter(|g| {
            let (w, h) = g.card_size();
            (0.95..=2.0).contains(&(w / h))
        })
        .collect();
    v.sort_by_key(|g| (g.per_page(), g.cols));
    v
}

fn file_stem(title: &str, ext: &str) -> String {
    let t: String = title
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let t = t.trim();
    format!("{}.{ext}", if t.is_empty() { "flashcards" } else { t })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_include_common_layouts() {
        let c = choices();
        for g in [Grid::new(2, 4), Grid::new(3, 6), Grid::new(4, 8)] {
            assert!(c.contains(&g.unwrap()));
        }
        assert!(c.windows(2).all(|w| w[0].per_page() <= w[1].per_page()));
    }

    #[test]
    fn step_labels() {
        assert_eq!(step_label(0, Side::Back), "1 枚目の裏 (答え)");
        assert_eq!(step_label(1, Side::Front), "2 枚目の表 (問題)");
    }

    #[test]
    fn file_stem_strips_bad_chars() {
        assert_eq!(file_stem("宅建/一問一答", "pdf"), "宅建一問一答.pdf");
        assert_eq!(file_stem("  ", "json"), "flashcards.json");
    }
}
