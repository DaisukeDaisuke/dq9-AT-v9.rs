# dq9-AT-v9.rs

[DQ9 AT v6 / research/at-video-constraints](https://github.com/DaisukeDaisuke/dq9-AT-v6/tree/a6e39b742a0bd5fde513f21379e461888cd0a05811e74cf4413f4bdd8b8666da/dq9-at-engine) の AT 推論・ROM 読み取り・映像照合を Rust で実装し、同じコードを WebAssembly とネイティブで実行します。ROM、録画、生成した画像バンクは同梱していません。実行時に Python、OpenCV、npm、API サーバーは不要です。

**条件付きの研究用ツールです。** 目的は「ふういんのほこら」のメタルスライム最速スポーンです。`UNIQUE_IN_MODEL` は入力した仮説内の一意性、`conditional_hit` は指定範囲・操作集合に限った初回出生の結果で、実走の正解や最速を証明しません。最終観測から広間までの消費が不明なら操作は返しません。

- [移植範囲・差分・検証方法](PORT.md) / [入出力仕様](API.md)
- 原文：[第36章 目的と時間制約](docs/36-metal-slime-window.md) / [第34章 直前区間の推論](docs/34-at-identification-first.md) / [第40章 広間の継続観測](docs/40-hall-continuous.md)
- [docs/](docs/) に第32〜44章 **全48ファイル**（同じ章番号の別稿を含む）をバイト単位で変更せず収録しました。章中のパス・コマンド・他章へのリンクは執筆時点の v6 用です。

## [ブラウザで開く](https://daisukedaisuke.github.io/dq9-AT-v9.rs/)

デスクトップ版 Chrome / Edge を推奨。初回ビルド・変換・JSON 編集は不要です。日本版 ROM を選びます。

- **録画**：上部に上画面・下画面が左右に並ぶ MP4 を選択 →「録画を解析」。長い録画は同期フレームの地名から区間を自動抽出します。解析後、区間を選び、スライダーで敵の観測位置と種族候補を見返せます。
  - 縮小は従来の Canvas が既定です。GPU で縮小する場合は「WebGPU（面積平均）」を選んでください。利用できない時は自動で Canvas に戻り、実際の方式をボタンの下に表示します。色変換・縮小フィルターで認識結果が変わるため、過去の結果との比較には同じ方式を使ってください。
- **ライブ**：町を出る前、またはルーラの行き先選択前に「画面共有」または「カメラ」を押して対象を選びます。西への進入から18秒分を観測して屋外の候補を表示します。広間の結果を見るにはそのまま広間を出るまで映してください。幅512px以上の横並び2画面、30/60 fps。カメラは取り込み機器の映像を想定しています。
- **初期 seed**：録画名の拡張子直前が `[6oVqqZwrR-s]` または `[Qi6UnPUTap8]` なら `0x3276c`、`[SaCQBpX6PDA]`、`[_xFMGe-sMAA]`、`[9v5T9xkQM48]` のいずれかなら `0x32741` を自動で使います。ライブなどは分かれば入力（十進数または `0x…`）。空欄・不明なら観測だけ。正解 AT の入力は不要です。

- **戦闘復帰後**：総消費の仮定を 0〜64（既定）・0〜256・0〜1024 から選べます。戦闘前の最後の観測から復帰後の最初のピンまでの差で、実測した上限ではありません。広間に戻り、区間内で初めての種族を連続して認識すると、戦闘前とは別の「戦闘復帰後の AT 候補」欄に照合時刻・その時点の候補・復帰時に遡って残る件数を表示します。新しい観測が届くとその時点までの映像で再計算します。録画とライブ共通です。

西の照合中もほこらの映像を読み続けます。広間の地図が戦闘などで消えても、再表示されれば自動でピンと敵の観測に戻ります。初期 seed 不明・屋外の候補なしでも観測は続きます。別の地名への退出、次の通過区間、または入力の終了までが対象です。

既定の範囲は東の進入 AT 0〜59999。初戦前の10 Hz追跡（成立しない場合は参考の逐次照合）で得た候補から接続します。次の戦闘では再度接触まで照合し、成立した場合だけ引き継ぎます。欠測などで保留したときに、以前の候補を現在 AT として表示しません。結果欄で毎秒10枚と30枚の追跡を切り替え、種族の横の時刻を選ぶと該当する場面に戻れます。位置や種族を保留した参考結果は別に表示します。候補は仮定の範囲内での結果であり、移動中の連続 AT 特定ではありません。毎回、選択した映像を読み直します。保存した観測記録や過去の候補を推論に使いません。ブラウザの色変換・縮小や映像の欠測で、元動画を ffmpeg で正規化した場合と結果が変わることがあります。[比較結果と制約](PASSAGE.md) / [同梱データ](data/README.md)。

## 自分でビルドする

初回は Rust のツールチェーンと依存を準備します。確認した環境は Rust 1.101.0、wasm-bindgen-cli 0.2.131、Node.js 26。Node.js は検証時だけ使います。

```sh
rustup target add wasm32-unknown-unknown
cargo fetch --locked
cargo install wasm-bindgen-cli --version 0.2.131 --locked
./build-web.sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory public
```

[http://127.0.0.1:8080/](http://127.0.0.1:8080/) を開きます。初回ビルドでは `checkout-coi.sh` が [coi-serviceworker](https://github.com/gzuidhof/coi-serviceworker) を取得します。親が SHA-256、上流が SHA-1 なので、通常の再帰チェックアウトではなく上流の指定コミットを `git fast-export` / `fast-import` で親の形式に変換し、サブモジュールの gitlink と照合します。配信するのは圧縮 JS とライセンスのみです。配信対象は `public/` のみ。ROM と録画はこの外に置きます。GitHub Pages では `.github/workflows/pages.yml` がビルド・テスト・成果物アップロードを行い、別のクリーンな GitHub ホストランナーで `actions/deploy-pages` だけを実行します。オフライン用にはビルド後に `node build-offline.mjs` で `pkg/dq9-at.html` を生成して直接開けます（自動解析画面のみ）。

### [個別検証画面](https://daisukedaisuke.github.io/dq9-AT-v9.rs/lab.html)（任意）

1. **ROM なし**：「マイクロスライド（合成例）」で「実行」。初期24候補から2回目の観測で7候補、次の観測で `A=28`。`feedback` で以前の候補、`explain` で同一履歴上の `B=25,28` を確認できます。
2. **JPN ROM あり**：自分の `.nds` を選び「初期化」。「条件付き初回出現」で `examples/conditional.json` を計算できます。進入差18と seed 1 は合成例の仮定です。実走用の既定値ではありません。
3. **映像**：「生フレームを調べる」は 512×192 RGBA の生フレーム列を入力します。まず観測だけを確認できます。AT も同時に計算する場合は、先に `online` を実行してください。録画や設定を切り替える際は再初期化してください。

```sh
# 元動画が上部に左右2画面を並べた60 fpsの16:9映像の場合。音声は読み込まない。
ffmpeg -ss 5305 -i input.mp4 -t 5 -an -vf 'crop=iw:iw*3/8:0:0,scale=512:192:flags=area' \
  -fps_mode passthrough -pix_fmt rgba -f rawvideo clip.rgba
```

例では先頭 PTS に `5305`、fps に `60` を入力します。固定 fps の短い区間用です。可変 fps ではフレームごとの実際の PTS を `Engine.frame()` に渡してください。再生速度をゲーム更新数として扱いません。この検証用の `vision → online` とトップ画面の `survey → passage_solve` は別の経路です。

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
