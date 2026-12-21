//! カードに付ける画像 (PNG / JPEG / SVG) の読み込み。
//! レイアウト (縦横比)・PDF・プレビューで共有し、ファイルが更新されたら読み直す。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

pub const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "svg"];

pub enum Kind {
    Svg(Arc<resvg::usvg::Tree>),
    Png(Arc<Vec<u8>>),
    Jpeg(Arc<Vec<u8>>),
}

pub struct Loaded {
    pub kind: Kind,
    pub width: f32,
    pub height: f32,
    pub modified: Option<SystemTime>,
}

#[derive(Default)]
pub struct ImageStore {
    cache: Mutex<HashMap<PathBuf, Option<Arc<Loaded>>>>,
}

impl ImageStore {
    /// 読み込めない (ない・壊れている・対応していない形式) ときは None
    pub fn get(&self, path: &Path) -> Option<Arc<Loaded>> {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let mut cache = self.cache.lock().expect("lock");
        if let Some(entry) = cache.get(path) {
            let fresh = match entry {
                Some(img) => img.modified == modified,
                // 前回なかったファイルは、まだないなら読み直さない
                None => modified.is_none(),
            };
            if fresh {
                return entry.clone();
            }
        }
        let loaded = load(path, modified).ok().map(Arc::new);
        cache.insert(path.to_path_buf(), loaded.clone());
        loaded
    }
}

/// 画像として使えるファイルか (拡張子と中身を確かめる)
pub fn check(path: &Path) -> anyhow::Result<()> {
    load(path, None).map(|_| ())
}

fn load(path: &Path, modified: Option<SystemTime>) -> anyhow::Result<Loaded> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let data = std::fs::read(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let (kind, width, height) = match ext.as_str() {
        "svg" => {
            let opt = resvg::usvg::Options {
                resources_dir: path.parent().map(Path::to_path_buf),
                fontdb: fontdb(),
                ..Default::default()
            };
            let tree = resvg::usvg::Tree::from_data(&data, &opt)?;
            let size = tree.size();
            (Kind::Svg(Arc::new(tree)), size.width(), size.height())
        }
        "png" | "jpg" | "jpeg" => {
            let format = if ext == "png" {
                image::ImageFormat::Png
            } else {
                image::ImageFormat::Jpeg
            };
            let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(&data), format)
                .into_dimensions()?;
            let data = Arc::new(data);
            let kind = if ext == "png" {
                Kind::Png(data)
            } else {
                Kind::Jpeg(data)
            };
            (kind, w as f32, h as f32)
        }
        _ => anyhow::bail!(
            "対応していない画像の形式です (PNG / JPEG / SVG): {}",
            path.display()
        ),
    };
    if width <= 0.0 || height <= 0.0 {
        anyhow::bail!("画像の大きさが 0 です: {}", path.display());
    }
    Ok(Loaded {
        kind,
        width,
        height,
        modified,
    })
}

/// SVG の中の文字 (回路図の「100Ω」など) に使う OS のフォント。最初に必要になったときに読む
fn fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    static DB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        if cfg!(target_os = "macos") {
            db.set_sans_serif_family("Hiragino Sans");
        }
        Arc::new(db)
    })
    .clone()
}

/// プレビュー用に RGBA の画素へ描く (長い辺を `max_px` 以下にする)
pub fn rasterize(img: &Loaded, max_px: u32) -> Option<egui::ColorImage> {
    match &img.kind {
        Kind::Svg(tree) => {
            let scale = max_px as f32 / img.width.max(img.height);
            let w = (img.width * scale).ceil() as u32;
            let h = (img.height * scale).ceil() as u32;
            let mut pixmap = resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
            resvg::render(
                tree,
                resvg::tiny_skia::Transform::from_scale(scale, scale),
                &mut pixmap.as_mut(),
            );
            Some(egui::ColorImage::from_rgba_premultiplied(
                [pixmap.width() as usize, pixmap.height() as usize],
                pixmap.data(),
            ))
        }
        Kind::Png(data) | Kind::Jpeg(data) => {
            let mut decoded = image::load_from_memory(data).ok()?;
            if decoded.width().max(decoded.height()) > max_px {
                decoded = decoded.thumbnail(max_px, max_px);
            }
            let rgba = decoded.to_rgba8();
            Some(egui::ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str, data: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flashcard-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        p
    }

    #[test]
    fn loads_svg_size_and_rasterizes() {
        let p = tmp(
            "r.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="80"><rect x="10" y="10" width="180" height="60" fill="none" stroke="black"/></svg>"#,
        );
        let store = ImageStore::default();
        let img = store.get(&p).unwrap();
        assert_eq!((img.width, img.height), (200.0, 80.0));
        let px = rasterize(&img, 100).unwrap();
        assert_eq!(px.resolution(), [100, 40]);
    }

    #[test]
    fn missing_and_unsupported_files() {
        let store = ImageStore::default();
        assert!(store.get(Path::new("/nonexistent/x.png")).is_none());
        let p = tmp("x.gif", b"GIF89a");
        assert!(check(&p).is_err());
    }

    #[test]
    fn reloads_when_file_changes() {
        let p = tmp(
            "c.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#,
        );
        let store = ImageStore::default();
        assert_eq!(store.get(&p).unwrap().width, 10.0);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(
            &p,
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"/>"#,
        )
        .unwrap();
        // 更新時刻の分解能が粗いファイルシステムでも変わるよう、明示的に進める
        let later = SystemTime::now() + std::time::Duration::from_secs(2);
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(store.get(&p).unwrap().width, 30.0);
    }
}
