//! 画面のスクリーンショットを PNG で保存する (README の画像づくり・動作確認用)。

use std::path::PathBuf;
use std::sync::Arc;

pub fn request(ctx: &egui::Context, path: PathBuf) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
        egui::ScreenshotCallback::new(move |img: Arc<egui::ColorImage>| {
            if let Err(e) = save_png(&img, &path) {
                eprintln!("スクリーンショットの保存に失敗: {e}");
            }
        }),
    ));
}

fn save_png(img: &egui::ColorImage, path: &PathBuf) -> anyhow::Result<()> {
    // 書きかけのファイルを見て終了しないよう、一時ファイルに書いてから置き換える
    let tmp = path.with_extension("png.tmp");
    let file = std::fs::File::create(&tmp)?;
    let [w, h] = img.resolution();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    let data: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
    writer.write_image_data(&data)?;
    writer.finish()?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
