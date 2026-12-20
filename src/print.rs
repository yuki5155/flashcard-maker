//! CUPS (`lpstat` / `lp`) でプリンターの一覧を取り、PDF を印刷する。macOS と Linux で使える。

use std::path::Path;
use std::process::Command;

/// (プリンター名の一覧, 既定のプリンター)
pub fn printers() -> (Vec<String>, Option<String>) {
    let run = |args: &[&str]| {
        Command::new("lpstat")
            .args(args)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    let names = run(&["-e"])
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    (names, parse_default(&run(&["-d"])))
}

fn parse_default(out: &str) -> Option<String> {
    out.lines()
        .find_map(|l| l.split_once(": ").map(|(_, name)| name.trim().to_string()))
        .filter(|n| !n.is_empty())
}

/// `lp` の引数。手動で裏返すので、プリンターの初期設定が両面でも必ず片面で刷る。
pub fn lp_args(printer: &str, path: &Path, mono: bool) -> Vec<String> {
    let mut args = vec![
        "-d".into(),
        printer.into(),
        "-o".into(),
        "sides=one-sided".into(),
        "-o".into(),
        "media=A4".into(),
        "-o".into(),
        "print-scaling=none".into(),
    ];
    if mono {
        // IPP 標準の指定と、AirPrint / 多くの PPD での指定の両方を付ける
        for opt in ["print-color-mode=monochrome", "ColorModel=Gray"] {
            args.push("-o".into());
            args.push(opt.into());
        }
    }
    args.push(path.display().to_string());
    args
}

/// 印刷を依頼して、`lp` の出力 (ジョブ番号) を返す
pub fn print_pdf(printer: &str, path: &Path, mono: bool) -> anyhow::Result<String> {
    let out = Command::new("lp")
        .args(lp_args(printer, path, mono))
        .output()?;
    if !out.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_destination() {
        assert_eq!(
            parse_default("system default destination: Brother_DCP_J529N\n"),
            Some("Brother_DCP_J529N".into())
        );
        assert_eq!(parse_default("no system default destination\n"), None);
    }

    #[test]
    fn lp_args_force_one_sided_and_mono() {
        let a = lp_args("P", Path::new("/tmp/x.pdf"), true).join(" ");
        assert!(a.starts_with("-d P "));
        assert!(a.contains("sides=one-sided"));
        assert!(a.contains("print-color-mode=monochrome"));
        assert!(a.ends_with("/tmp/x.pdf"));
        let color = lp_args("P", Path::new("/tmp/x.pdf"), false).join(" ");
        assert!(!color.contains("monochrome"));
    }
}
