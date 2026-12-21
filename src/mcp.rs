//! アプリと一緒に立ち上がる MCP サーバー (Streamable HTTP, `http://127.0.0.1:<port>/mcp`)。
//! Claude などの MCP クライアントから、アプリで開いているデッキを読んだり編集したりできる。
//! 編集はすぐに画面へ反映され、自動保存される。
//!
//! 必要な分だけを実装した最小構成: POST された JSON-RPC 1 件に JSON で 1 件返す
//! (SSE のストリームやサーバーからの通知は使わない)。

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use tiny_http::{Header, Method, Response, Server};

use crate::fonts::FontSet;
use crate::images::{self, ImageStore};
use crate::layout::{Grid, Res};
use crate::model::{Card, SharedDeck};
use crate::pdf;

pub const DEFAULT_PORT: u16 = 47615;
const SUPPORTED_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

/// サーバーが変更を伝える先 (GUI の再描画)
pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Ctx {
    pub state: SharedDeck,
    pub fonts: Option<FontSet>,
    pub images: Arc<ImageStore>,
    pub notify: Notify,
}

/// `FLASHCARD_MCP_PORT` (なければ 47615) で待ち受けを始め、URL を返す。
pub fn start(ctx: Ctx) -> anyhow::Result<String> {
    let port = std::env::var("FLASHCARD_MCP_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_PORT);
    // 外から繋がれないよう 127.0.0.1 だけで待つ
    let server = Server::http(("127.0.0.1", port))
        .map_err(|e| anyhow::anyhow!("ポート {port} を使えません: {e}"))?;
    let url = format!(
        "http://127.0.0.1:{}/mcp",
        server.server_addr().to_ip().map_or(port, |a| a.port())
    );
    std::thread::Builder::new()
        .name("mcp".into())
        .spawn(move || {
            for mut req in server.incoming_requests() {
                let response = respond(&ctx, &mut req);
                let _ = req.respond(response);
            }
        })?;
    Ok(url)
}

fn respond(ctx: &Ctx, req: &mut tiny_http::Request) -> Response<std::io::Cursor<Vec<u8>>> {
    let text = |code: u16, body: &str| Response::from_string(body).with_status_code(code);
    // ブラウザ経由の DNS リバインディング対策: よそのページからの呼び出しを断る
    let origin = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Origin"))
        .map(|h| h.value.as_str().to_string());
    if let Some(o) = origin
        && !is_local_origin(&o)
    {
        return text(403, "forbidden origin");
    }
    if req.url().split('?').next() != Some("/mcp") {
        return text(404, "not found");
    }
    if *req.method() != Method::Post {
        return text(405, "method not allowed").with_header(header("Allow", "POST"));
    }
    let mut body = String::new();
    if req.as_reader().read_to_string(&mut body).is_err() {
        return text(400, "bad body");
    }
    let msg: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            return json_response(&rpc_error(
                Value::Null,
                -32700,
                &format!("parse error: {e}"),
            ));
        }
    };
    match handle(ctx, &msg) {
        Some(reply) => json_response(&reply),
        // 通知・レスポンスには何も返さない
        None => text(202, ""),
    }
}

fn is_local_origin(o: &str) -> bool {
    let rest = o
        .strip_prefix("http://")
        .or_else(|| o.strip_prefix("https://"))
        .unwrap_or("");
    let host = rest.split([':', '/']).next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).expect("ASCII のヘッダー")
}

fn json_response(v: &Value) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(v.to_string()).with_header(header("Content-Type", "application/json"))
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// JSON-RPC のメッセージ 1 件を処理する。返事が要らないもの (通知) は None。
pub fn handle(ctx: &Ctx, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str);
    let (Some(id), Some(method)) = (id, method) else {
        return None;
    };
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| SUPPORTED_VERSIONS.contains(v))
                .unwrap_or(SUPPORTED_VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "flashcard-maker", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Flashcard Maker アプリで開いているフラッシュカードのデッキを編集します。\
                    カードは 1 から始まる番号で指定します。編集はアプリの画面にすぐ反映され、自動保存されます。\
                    印刷は用紙を使うため、アプリの画面からユーザーが行います。"
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tool_defs()}),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call_tool(ctx, name, &args) {
                Ok(v) => {
                    json!({"content": [{"type": "text", "text": v.to_string()}], "isError": false})
                }
                Err(e) => {
                    json!({"content": [{"type": "text", "text": e.to_string()}], "isError": true})
                }
            }
        }
        _ => {
            return Some(rpc_error(
                id,
                -32601,
                &format!("method not found: {method}"),
            ));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn tool_defs() -> Value {
    let card_props = json!({
        "question": {"type": "string", "description": "問題文 (表面)"},
        "answer": {"type": "string", "description": "答え (裏面に大きく出す。短く)"},
        "note": {"type": "string", "description": "答えの下に小さく出す補足 (任意)"},
        "category": {"type": "string", "description": "表面左上のラベル。例: 宅建業法 (任意)"},
        "image": {"type": "string", "description": "表面 (問題) に出す画像の絶対パス。PNG / JPEG / SVG。回路図などは SVG がきれい。問題文の下に表示される (任意。空文字で削除)"},
        "answer_image": {"type": "string", "description": "裏面 (答え) に出す画像の絶対パス。答えと補足の間に表示される (任意。空文字で削除)"}
    });
    json!([
        {
            "name": "get_deck",
            "description": "デッキのタイトル、全カード (番号付き)、現在の並べ方 (列×行・ページ数) を返す",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "add_cards",
            "description": "カードを末尾に追加する (複数可)",
            "inputSchema": {
                "type": "object",
                "properties": {"cards": {"type": "array", "items": {
                    "type": "object", "properties": card_props, "required": ["question", "answer"]
                }}},
                "required": ["cards"]
            }
        },
        {
            "name": "update_card",
            "description": "番号で指定したカードの一部の項目を書き換える",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "number": {"type": "integer", "minimum": 1},
                    "question": card_props["question"], "answer": card_props["answer"],
                    "note": card_props["note"], "category": card_props["category"],
                    "image": card_props["image"], "answer_image": card_props["answer_image"]
                },
                "required": ["number"]
            }
        },
        {
            "name": "delete_cards",
            "description": "番号で指定したカードを削除する",
            "inputSchema": {
                "type": "object",
                "properties": {"numbers": {"type": "array", "items": {"type": "integer", "minimum": 1}}},
                "required": ["numbers"]
            }
        },
        {
            "name": "clear_cards",
            "description": "すべてのカードを削除する",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "set_title",
            "description": "デッキのタイトルを変える",
            "inputSchema": {"type": "object", "properties": {"title": {"type": "string"}}, "required": ["title"]}
        },
        {
            "name": "set_layout",
            "description": "並べ方を指定する。auto=true なら問題数から自動 (既定)。手動なら cols (1〜4) × rows (1〜8)",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "auto": {"type": "boolean"},
                    "cols": {"type": "integer", "minimum": 1, "maximum": 4},
                    "rows": {"type": "integer", "minimum": 1, "maximum": 8}
                }
            }
        },
        {
            "name": "export_pdf",
            "description": "両面用の PDF (表 1, 裏 1, 表 2, …) を書き出す。path は .pdf で終わる絶対パス",
            "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}
        }
    ])
}

fn call_tool(ctx: &Ctx, name: &str, args: &Value) -> anyhow::Result<Value> {
    let str_arg = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    // 画像ファイルの確認はロックの前に済ませる。ファイルを開くのに時間がかかっても
    // (macOS のフォルダへのアクセス許可の確認など)、その間に画面が固まらないように
    match name {
        "add_cards" => {
            for c in args
                .get("cards")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                check_image_args(c)?;
            }
        }
        "update_card" => check_image_args(args)?,
        _ => {}
    }
    let mut guard = ctx.state.lock().expect("lock");
    let mut changed = true;
    let result = match name {
        "get_deck" => {
            changed = false;
            let d = &guard.deck;
            let g = d.effective_grid();
            let cards: Vec<Value> = d
                .cards
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    json!({"number": i + 1, "category": c.category, "question": c.question,
                           "answer": c.answer, "note": c.note, "image": c.image,
                           "answer_image": c.answer_image})
                })
                .collect();
            json!({
                "title": d.title,
                "layout": {"auto": d.grid.is_none(), "cols": g.cols, "rows": g.rows,
                           "pages": g.pages(d.cards.len())},
                "cards": cards
            })
        }
        "add_cards" => {
            let list = args
                .get("cards")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow::anyhow!("cards (配列) が必要です"))?;
            let mut new = Vec::new();
            for c in list {
                let question = str_arg(c, "question").unwrap_or_default();
                let answer = str_arg(c, "answer").unwrap_or_default();
                if question.trim().is_empty() || answer.trim().is_empty() {
                    anyhow::bail!("question と answer は必須です");
                }
                let card = Card {
                    category: str_arg(c, "category").unwrap_or_default(),
                    question,
                    answer,
                    note: str_arg(c, "note").unwrap_or_default(),
                    image: str_arg(c, "image").unwrap_or_default(),
                    answer_image: str_arg(c, "answer_image").unwrap_or_default(),
                };
                new.push(card);
            }
            let first = guard.deck.cards.len() + 1;
            let added = new.len();
            guard.deck.cards.extend(new);
            json!({"added": added, "numbers": (first..first + added).collect::<Vec<_>>(),
                   "total": guard.deck.cards.len()})
        }
        "update_card" => {
            let n = args.get("number").and_then(Value::as_u64).unwrap_or(0) as usize;
            let len = guard.deck.cards.len();
            let card = guard
                .deck
                .cards
                .get_mut(n.wrapping_sub(1))
                .ok_or_else(|| anyhow::anyhow!("{n} 番のカードはありません (1〜{len})"))?;
            let mut edited = card.clone();
            for (key, field) in [
                ("question", &mut edited.question),
                ("answer", &mut edited.answer),
                ("note", &mut edited.note),
                ("category", &mut edited.category),
                ("image", &mut edited.image),
                ("answer_image", &mut edited.answer_image),
            ] {
                if let Some(v) = str_arg(args, key) {
                    *field = v;
                }
            }
            *card = edited;
            json!({"updated": n})
        }
        "delete_cards" => {
            let mut nums: Vec<usize> = args
                .get("numbers")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_u64)
                        .map(|n| n as usize)
                        .collect()
                })
                .unwrap_or_default();
            let len = guard.deck.cards.len();
            if let Some(bad) = nums.iter().find(|&&n| n == 0 || n > len) {
                anyhow::bail!("{bad} 番のカードはありません (1〜{len})");
            }
            nums.sort_unstable();
            nums.dedup();
            for n in nums.iter().rev() {
                guard.deck.cards.remove(n - 1);
            }
            json!({"deleted": nums, "total": guard.deck.cards.len()})
        }
        "clear_cards" => {
            guard.deck.cards.clear();
            json!({"total": 0})
        }
        "set_title" => {
            guard.deck.title = str_arg(args, "title").unwrap_or_default();
            json!({"title": guard.deck.title})
        }
        "set_layout" => {
            if args.get("auto").and_then(Value::as_bool) == Some(true) || args.get("cols").is_none()
            {
                guard.deck.grid = None;
            } else {
                let get = |k| args.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
                guard.deck.grid = Some(Grid::new(get("cols"), get("rows")).ok_or_else(|| {
                    anyhow::anyhow!("cols は 1〜4、rows は 1〜8 で指定してください")
                })?);
            }
            let g = guard.deck.effective_grid();
            json!({"auto": guard.deck.grid.is_none(), "cols": g.cols, "rows": g.rows,
                   "pages": g.pages(guard.deck.cards.len())})
        }
        "export_pdf" => {
            let path = PathBuf::from(str_arg(args, "path").unwrap_or_default());
            if !path.is_absolute() || path.extension().and_then(|e| e.to_str()) != Some("pdf") {
                anyhow::bail!("path は .pdf で終わる絶対パスにしてください");
            }
            let fonts = ctx
                .fonts
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("日本語フォントがないため PDF を作れません"))?;
            let deck = guard.deck.clone();
            drop(guard);
            let res = Res {
                fonts,
                images: &ctx.images,
            };
            let bytes = pdf::render(&deck, &pdf::all_sheets(&deck), &res, false)?;
            std::fs::write(&path, bytes)?;
            return Ok(json!({"path": path, "pages": pdf::all_sheets(&deck).len()}));
        }
        _ => anyhow::bail!("unknown tool: {name}"),
    };
    if changed {
        guard.rev += 1;
        drop(guard);
        (ctx.notify)();
    }
    Ok(result)
}

/// 画像は絶対パスで、読める PNG / JPEG / SVG であること (空文字は「画像なし」)
fn check_image_args(args: &Value) -> anyhow::Result<()> {
    for key in ["image", "answer_image"] {
        let Some(p) = args
            .get(key)
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
        else {
            continue;
        };
        let path = std::path::Path::new(p);
        if !path.is_absolute() {
            anyhow::bail!("{key} は絶対パスにしてください: {p}");
        }
        images::check(path).map_err(|e| anyhow::anyhow!("{key} を読めません: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Deck, shared};
    use std::io::Read;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ctx(deck: Deck) -> (Ctx, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let ctx = Ctx {
            state: shared(deck),
            fonts: None,
            images: Arc::new(ImageStore::default()),
            notify: Arc::new(move || {
                c.fetch_add(1, Ordering::SeqCst);
            }),
        };
        (ctx, count)
    }

    fn call(ctx: &Ctx, name: &str, args: Value) -> Value {
        let reply = handle(
            ctx,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": name, "arguments": args}}),
        )
        .unwrap();
        reply["result"].clone()
    }

    fn text(result: &Value) -> Value {
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap_or(Value::Null)
    }

    #[test]
    fn initialize_negotiates_version() {
        let (c, _) = ctx(Deck::default());
        let r = handle(&c, &json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}))
        .unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        let r = handle(
            &c,
            &json!({"jsonrpc":"2.0","id":2,"method":"initialize",
            "params":{"protocolVersion":"1999-01-01"}}),
        )
        .unwrap();
        assert_eq!(r["result"]["protocolVersion"], SUPPORTED_VERSIONS[0]);
    }

    #[test]
    fn notifications_get_no_reply() {
        let (c, _) = ctx(Deck::default());
        assert!(
            handle(
                &c,
                &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
            )
            .is_none()
        );
    }

    #[test]
    fn unknown_method_is_error() {
        let (c, _) = ctx(Deck::default());
        let r = handle(&c, &json!({"jsonrpc":"2.0","id":1,"method":"nope"})).unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }

    #[test]
    fn tools_list_has_all_tools() {
        let (c, _) = ctx(Deck::default());
        let r = handle(&c, &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).unwrap();
        let names: Vec<&str> = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for n in [
            "get_deck",
            "add_cards",
            "update_card",
            "delete_cards",
            "set_layout",
            "export_pdf",
        ] {
            assert!(names.contains(&n), "{n}");
        }
    }

    #[test]
    fn add_update_delete_cards() {
        let (c, count) = ctx(Deck::default());
        let r = call(
            &c,
            "add_cards",
            json!({"cards": [
                {"question": "Q1", "answer": "A1"},
                {"question": "Q2", "answer": "A2", "category": "法令"}
            ]}),
        );
        assert_eq!(r["isError"], false);
        assert_eq!(text(&r)["numbers"], json!([1, 2]));
        call(&c, "update_card", json!({"number": 2, "note": "補足"}));
        call(&c, "delete_cards", json!({"numbers": [1]}));
        let deck = c.state.lock().unwrap().deck.clone();
        assert_eq!(deck.cards.len(), 1);
        assert_eq!(deck.cards[0].note, "補足");
        assert_eq!(deck.cards[0].category, "法令");
        assert_eq!(count.load(Ordering::SeqCst), 3);
        assert_eq!(c.state.lock().unwrap().rev, 3);
    }

    #[test]
    fn cards_can_have_images() {
        let dir = std::env::temp_dir().join(format!("flashcard-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("r.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="5"/>"#,
        )
        .unwrap();
        let svg = svg.display().to_string();
        let (c, _) = ctx(Deck::default());
        let r = call(
            &c,
            "add_cards",
            json!({"cards": [{"question": "この記号は？", "answer": "抵抗", "image": svg}]}),
        );
        assert_eq!(r["isError"], false, "{r}");
        assert_eq!(
            text(&call(&c, "get_deck", json!({})))["cards"][0]["image"],
            svg
        );
        // 相対パス・存在しないファイル・対応していない形式は断る
        for bad in ["r.svg", "/nonexistent/r.svg", "/etc/hosts"] {
            let r = call(&c, "update_card", json!({"number": 1, "answer_image": bad}));
            assert_eq!(r["isError"], true, "{bad}");
        }
        assert_eq!(
            c.state.lock().unwrap().deck.cards[0].answer_image,
            "",
            "失敗した編集は反映しない"
        );
        // 空文字で画像を外せる
        call(&c, "update_card", json!({"number": 1, "image": ""}));
        assert_eq!(c.state.lock().unwrap().deck.cards[0].image, "");
    }

    #[test]
    fn get_deck_reports_auto_layout() {
        let (c, count) = ctx(Deck::sample());
        let d = text(&call(&c, "get_deck", json!({})));
        assert_eq!(d["cards"].as_array().unwrap().len(), 18);
        assert_eq!(
            d["layout"],
            json!({"auto": true, "cols": 3, "rows": 6, "pages": 1})
        );
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "読むだけでは変更扱いにしない"
        );
    }

    #[test]
    fn bad_arguments_are_tool_errors() {
        let (c, _) = ctx(Deck::sample());
        assert_eq!(
            call(&c, "update_card", json!({"number": 99}))["isError"],
            true
        );
        assert_eq!(
            call(&c, "delete_cards", json!({"numbers": [0]}))["isError"],
            true
        );
        assert_eq!(
            call(&c, "add_cards", json!({"cards": [{"question": "Q"}]}))["isError"],
            true
        );
        assert_eq!(
            call(&c, "set_layout", json!({"cols": 9, "rows": 1}))["isError"],
            true
        );
        assert_eq!(
            call(&c, "export_pdf", json!({"path": "rel.pdf"}))["isError"],
            true
        );
        assert_eq!(c.state.lock().unwrap().deck.cards.len(), 18);
    }

    #[test]
    fn set_layout_manual_and_back_to_auto() {
        let (c, _) = ctx(Deck::sample());
        let r = text(&call(&c, "set_layout", json!({"cols": 2, "rows": 4})));
        assert_eq!(r["pages"], 3);
        let r = text(&call(&c, "set_layout", json!({"auto": true})));
        assert_eq!(r["cols"], 3);
    }

    #[test]
    fn local_origins_only() {
        assert!(is_local_origin("http://localhost:3000"));
        assert!(is_local_origin("http://127.0.0.1"));
        assert!(!is_local_origin("https://evil.example"));
        assert!(!is_local_origin("http://localhost.evil.example"));
    }

    #[test]
    fn serves_over_http() {
        let (c, _) = ctx(Deck::sample());
        // 空いているポートを使う
        let server = Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            for mut req in server.incoming_requests() {
                let r = respond(&c, &mut req);
                let _ = req.respond(r);
            }
        });
        let post = |body: &str, origin: Option<&str>| -> (u16, String) {
            use std::io::Write;
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            let origin = origin
                .map(|o| format!("Origin: {o}\r\n"))
                .unwrap_or_default();
            write!(
                s,
                "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n{origin}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            let code = out[9..12].parse().unwrap();
            let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            (code, body)
        };
        let (code, body) = post(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#, None);
        assert_eq!(code, 200);
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["id"], 7);
        let (code, _) = post(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            None,
        );
        assert_eq!(code, 202);
        let (code, _) = post(
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
            Some("https://evil.example"),
        );
        assert_eq!(code, 403);
    }
}
