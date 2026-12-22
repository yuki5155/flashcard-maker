# Flashcard Maker

両面印刷のフラッシュカード (単語カード) を A4 で作るデスクトップアプリです (Rust / egui、macOS・Linux)。
Double-sided A4 flashcard maker with auto-sized layout, PDF export, guided manual duplex printing and a built-in MCP server.

![screenshot](docs/screenshot.png)

## できること

- **問題数に合わせて大きさを自動調整**: 問題数から列×行を自動で決めます (8 問 → 2×4、18 問 → 3×6、32 問 → 4×8)。文字もカードに収まる大きさまで自動で縮めます。33 問以上は、各ページの枚数がそろうように複数枚に分けます。並べ方は手動でも選べます
- **両面がずれない配置**: 裏面 (答え) は列を左右反転して置くので、印刷して裏返すと問題の真裏に答えが来ます。裁断用の点線は内側だけに引きます
- **画像付きの問題**: 表 (問題) と裏 (答え) にそれぞれ画像を 1 枚付けられます (PNG / JPEG / SVG)。回路図や図形の問題に便利です。SVG は拡大しても線がぼけません。画像は縦横比を保ったまま、文字の下の空いたところに収めます
- **PDF 書き出し**: 表 1、裏 1、表 2、… の順の A4 PDF を作ります
- **手動両面印刷の案内**: 厚紙など、自動両面で通らない紙のために「表を印刷 → 裏返して入れ直す → 裏を印刷」を 1 枚ずつ案内します。白黒印刷、裏面の 180° 回転 (裏が逆さに出るプリンター用) も選べます
- **MCP サーバーを内蔵**: アプリを起動すると `http://127.0.0.1:47615/mcp` で MCP サーバーも立ち上がります。Claude などから問題を追加・編集すると、画面にすぐ反映されます
- **自動保存**: 作業中のデッキは自動で保存し、次に起動したときに開きます。JSON での保存・読み込みもできます

## 必要なもの

- Rust 1.92 以降
- 日本語フォント: macOS はヒラギノ角ゴシック (OS に入っています)、Linux は Noto Sans CJK (`fonts-noto-cjk`) など。`FLASHCARD_FONT` / `FLASHCARD_FONT_BOLD` でフォントファイルを指定できます
- 印刷: CUPS (`lp` / `lpstat`)。macOS には最初から入っています
- Linux では GUI 用に `libxkbcommon-dev libwayland-dev libx11-dev libgtk-3-dev` が要ります

## 使い方

```sh
cargo run --release
```

macOS では、ダブルクリックで起動できるアプリも作れます。

```sh
scripts/make-app.sh ~/Desktop   # ~/Desktop/Flashcard Maker.app ができる
```

初めて起動したときは、サンプルとして宅建の一問一答が 18 問入っています。

画面を出さずに PDF だけ作ることもできます。

```sh
flashcard-maker --export-pdf examples/takken.json cards.pdf
```

### 手動両面で印刷する

1. 「🖨 印刷…」でプリンターを選びます
2. 紙を 1 枚だけセットして「表を印刷」を押します
3. 出てきた紙を**そのまま裏返して** (印刷した面が上・1 行目のカードが手前) トレイに入れ、「裏を印刷」を押します
4. 裏が上下逆さに出たときは「裏面を 180° 回す」にチェックを入れます
5. 紙詰まり (誤検知を含む) などで刷れなかったときは、印刷の画面の「刷り直す」を開き、刷り直したい面の「ここから刷る」を押します (例: 表は刷れたので、裏だけもう一度)

紙の通り方はプリンターによって違います。手順 3 は Brother DCP-J529N で確かめた入れ方です。初めて使うプリンターでは、まず 1 枚試してください。

## MCP サーバー

アプリを起動している間、Streamable HTTP の MCP サーバーが `127.0.0.1` だけで待ち受けます (外のマシンからは繋がりません)。ポートは `FLASHCARD_MCP_PORT` で変えられます。

Claude Code に登録するには、画面下の「Claude Code 登録コマンドをコピー」を押して、ターミナルで実行します。

```sh
claude mcp add --transport http flashcard-maker http://127.0.0.1:47615/mcp
```

| ツール | 内容 |
|---|---|
| `get_deck` | タイトル、全カード (番号付き)、今の並べ方を返す |
| `add_cards` | カードを末尾に追加する (複数可)。`image` / `answer_image` に画像の絶対パスを渡せる |
| `update_card` | 番号を指定してカードの一部を書き換える (画像は空文字で外せる) |
| `delete_cards` | 番号を指定してカードを削除する |
| `clear_cards` | すべてのカードを削除する |
| `set_title` | デッキのタイトルを変える |
| `set_layout` | 並べ方を自動にする、または列×行を指定する |
| `export_pdf` | 両面用の PDF を指定したパスに書き出す |

印刷は紙を使うので、MCP からはできないようにしています。印刷はアプリの画面から行ってください。

## データの形式

```json
{
  "title": "宅建 一問一答",
  "cards": [
    { "category": "宅建業法", "question": "宅建業の免許の有効期間は何年？", "answer": "5年", "note": "更新は満了日の90日前から30日前までに申請" }
  ]
}
```

`category` (左上のラベル) と `note` (答えの下の補足) は省略できます。`"grid": {"cols": 3, "rows": 6}` を入れると並べ方を固定できます。

画像を付けるときは `image` (表) / `answer_image` (裏) にパスを書きます。相対パスは JSON ファイルのある場所が基準です。

```json
{ "category": "回路図記号", "question": "この記号の部品は？", "answer": "ヒューズ", "image": "images/fuse.svg" }
```

macOS では、デスクトップや書類フォルダの画像を初めて読むときに、フォルダへのアクセスを許可するか聞かれます。「許可」を押してください。

自動保存の場所: macOS は `~/Library/Application Support/flashcard-maker/deck.json`、Linux は `~/.local/share/flashcard-maker/deck.json` です (`FLASHCARD_DATA_DIR` で変えられます)。

## 開発

```sh
cargo test
cargo clippy --all-targets -- -D warnings
FLASHCARD_SCREENSHOT=docs/screenshot.png cargo run   # 画面を保存して終了する
```

サンプルの問題 (`examples/takken.json`) は動作確認用です。法改正などで内容が古くなっている場合があるので、学習には必ず最新のテキストで確かめてください。

## License

MIT
