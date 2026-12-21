mod app;
mod fonts;
mod images;
mod layout;
mod mcp;
mod model;
mod pdf;
mod print;
mod shot;
mod store;

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

use fonts::FontSet;

fn main() -> eframe::Result {
    // 画面を出さずに PDF だけ作る: flashcard-maker --export-pdf <deck.json> <out.pdf>
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, input, output] = args.as_slice()
        && flag == "--export-pdf"
    {
        if let Err(e) = export_pdf(input.as_ref(), output.as_ref()) {
            eprintln!("エラー: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let deck = store::load_or_sample().unwrap_or_else(|e| {
        eprintln!("前回のデッキを読めなかったため、サンプルで始めます: {e}");
        model::Deck::sample()
    });
    let state = model::shared(deck);
    let fonts = FontSet::load().map_err(|e| e.to_string());
    let images = Arc::new(images::ImageStore::default());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Flashcard Maker")
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([800.0, 560.0])
            // 指定しないと eframe 標準 (egui) のアイコンになり、ほかの egui アプリと区別がつかない
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Flashcard Maker",
        options,
        Box::new(move |cc| {
            if let Ok(f) = &fonts {
                setup_fonts(&cc.egui_ctx, f);
            }
            // 用紙のプレビューが見やすいよう、常にライトで表示する
            cc.egui_ctx.set_theme(egui::Theme::Light);

            // アプリと一緒に MCP サーバーを立ち上げる。編集が来たら画面を描き直す
            let ctx = cc.egui_ctx.clone();
            let mcp = mcp::start(mcp::Ctx {
                state: state.clone(),
                fonts: fonts.as_ref().ok().cloned(),
                images: images.clone(),
                notify: Arc::new(move || ctx.request_repaint()),
            })
            .map_err(|e| e.to_string());
            Ok(Box::new(app::App::new(state, fonts, images, mcp)))
        }),
    )
}

/// 画面の文字もカードと同じ日本語フォントにする。太字は "bold" という名前で使う。
fn setup_fonts(ctx: &egui::Context, f: &FontSet) {
    let mut defs = FontDefinitions::default();
    for (name, data) in [("cjk", &f.regular), ("cjk-bold", &f.bold)] {
        defs.font_data.insert(
            name.into(),
            Arc::new(FontData::from_owned(data.as_ref().clone())),
        );
    }
    defs.families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "cjk".into());
    defs.families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("cjk".into());
    let mut bold = vec!["cjk-bold".to_string()];
    bold.extend(defs.families[&FontFamily::Proportional].iter().cloned());
    defs.families.insert(FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(defs);
}

fn export_pdf(input: &std::path::Path, output: &std::path::Path) -> anyhow::Result<()> {
    let mut deck = store::read_json(input)?;
    deck.resolve_images(input);
    let fonts = FontSet::load()?;
    let images = images::ImageStore::default();
    let res = layout::Res {
        fonts: &fonts,
        images: &images,
    };
    let sheets = pdf::all_sheets(&deck);
    std::fs::write(output, pdf::render(&deck, &sheets, &res, false)?)?;
    let g = deck.effective_grid();
    println!(
        "{} 問 → {}列×{}行, {} ページ: {}",
        deck.cards.len(),
        g.cols,
        g.rows,
        sheets.len(),
        output.display()
    );
    Ok(())
}

/// Dock・ウィンドウのアイコン (assets/icon.png は scripts/icon.swift で描いたもの)
fn app_icon() -> egui::IconData {
    let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!("../assets/icon.png")));
    let mut reader = decoder.read_info().expect("アイコンの PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("アイコンの大きさ")];
    let info = reader.next_frame(&mut rgba).expect("アイコンの PNG");
    rgba.truncate(info.buffer_size());
    egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_icon_is_rgba() {
        let icon = super::app_icon();
        assert_eq!((icon.width, icon.height), (1024, 1024));
        assert_eq!(icon.rgba.len(), 1024 * 1024 * 4);
    }
}
