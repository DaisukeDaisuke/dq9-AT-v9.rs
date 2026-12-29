# dq9-AT-v9.rs

[DQ9 AT v6 / research/at-video-constraints](https://github.com/DaisukeDaisuke/dq9-AT-v6/tree/a6e39b742a0bd5fde513f21379e461888cd0a05811e74cf4413f4bdd8b8666da/dq9-at-engine) の AT 推論・ROM 読み取り・映像照合を Rust で実装し、同じコードを WebAssembly とネイティブで実行します。ROM、録画、生成した画像バンクは同梱していません。実行時に Python、OpenCV、npm、API サーバーは不要です。

**条件付きの研究用ツールです。** 目的は「ふういんのほこら」のメタルスライム最速スポーンです。`UNIQUE_IN_MODEL` は入力した仮説内の一意性、`conditional_hit` は指定範囲・操作集合に限った初回出生の結果で、実走の正解や最速を証明しません。最終観測から広間までの消費が不明なら操作は返しません。

- [移植範囲・差分・検証方法](PORT.md) / [入出力仕様](API.md)
- 原文：[第36章 目的と時間制約](docs/36-metal-slime-window.md) / [第34章 直前区間の推論](docs/34-at-identification-first.md) / [第40章 広間の継続観測](docs/40-hall-continuous.md)
- [docs/](docs/) に第32〜44章 **全48ファイル**（同じ章番号の別稿を含む）をバイト単位で変更せず収録しました。章中のパス・コマンド・他章へのリンクは執筆時点の v6 用です。

## ブラウザで試す

初回は Rust のツールチェーンと依存を準備します。確認した環境は Rust 1.101.0、wasm-bindgen-cli 0.2.131、Node.js 26。Node.js は検証時だけ使います。

```sh
rustup target add wasm32-unknown-unknown
cargo fetch --locked
cargo install wasm-bindgen-cli --version 0.2.131 --locked
./build-web.sh
python3 -m http.server 8080 --bind 127.0.0.1
```

[http://127.0.0.1:8080/](http://127.0.0.1:8080/) を開きます。最後のコマンドは静的配信の一例です。別の静的 HTTP サーバーでも `index.html`、`web/`、`pkg/`、`examples/` を同じ位置に置けば動作します。ROM と録画は配信ディレクトリの外に置き、ファイル選択から読み込みます。解析は Web Worker 内で行います。

1. **ROM なし**：「マイクロスライド（合成例）」で「実行」。初期24候補から2回目の観測で7候補、次の観測で `A=28`。`feedback` で以前の候補、`explain` で同一履歴上の `B=25,28` を確認できます。
2. **JPN ROM あり**：自分の `.nds` を選び「読み込み / 初期化」。「条件付き初回出現」で `examples/conditional.json` を計算できます。進入差18と seed 1 は合成例の仮定です。実走用の既定値ではありません。
3. **映像**：「録画の逐次解析」は 512×192 RGBA の生フレーム列を入力します。まず観測だけを確認できます。AT も同時に計算する場合は、先に `online` を実行してください。録画や設定を切り替える際は再初期化してください。

```sh
# 元動画が上部に左右2画面を並べた60 fpsの16:9映像の場合。音声は読み込まない。
ffmpeg -ss 5305 -i input.mp4 -t 5 -an -vf 'crop=iw:iw*3/8:0:0,scale=512:192:flags=area' \
  -fps_mode passthrough -pix_fmt rgba -f rawvideo clip.rgba
```

例では先頭 PTS に `5305`、fps に `60` を入力します。固定 fps の短い区間用です。可変 fps ではフレームごとの実際の PTS を `Engine.frame()` に渡してください。再生速度をゲーム更新数として扱いません。ブラウザでの実時間処理や録画全体の自動解決は保証していません。

## JS から呼び出す

```js
import init, {Engine} from './pkg/dq9_at.js';
await init();
const engine = new Engine(new Uint8Array(await romFile.arrayBuffer()));
try {
  const run = request => JSON.parse(engine.query(JSON.stringify(request)));
  const q = await (await fetch('./examples/conditional.json')).json();
  console.log(run(q));
} finally {
  engine.free();
}
```

## ネイティブ版とテスト

```sh
cargo run --release --frozen -- /path/to/jpn.nds examples/conditional.json
# ROM なし。ファイルを省略した場合は標準入力から1行1リクエスト。
printf '%s\n' '{"op":"map_load","key":"D04M02"}' | cargo run --frozen -- -
cargo test --frozen
./build-web.sh
node tests/wasm.mjs
node tests/wasm.mjs /path/to/jpn.nds
```

実行時の ROM 読み出し・地図照合・テンプレート生成・推論は Rust 内で完結します。`Cargo.lock` をコミットし、ビルドスクリプトは `--frozen` でネットワーク接続とロック更新を禁止しています。許可された直接依存のうち `serde`、`serde_json`、`ordered-float`、Wasm 限定の `wasm-bindgen` を使用します。`cargo tree --frozen --target wasm32-unknown-unknown` で実際の依存を確認できます。
