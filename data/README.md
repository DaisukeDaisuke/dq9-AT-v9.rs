# 配布データの由来

- `map-entry-at.json` は v6 `a6e39b7` の同名の JPN 地図台帳（原文）。読込の候補幅、地図名、出口領域など。`src/atlas.rs` が評価する。実走ごとの総消費数ではない。
- `prism-counts.json` は v6 の `validation/prism/run.py:train_frames` と `observer.py:dictionary` の間の**未ラベルの色の度数**だけ。各録画ごとに長さ 32768 の整数配列で、添字は `(B>>3)*1024+(G>>3)*32+(R>>3)`。画素の場所・時系列・種族ラベル・軌跡・乱数・AT 候補は入らない。画像バンクでも ROM テクスチャでもない。

## PRISM 校正

[v6 の手順](https://github.com/DaisukeDaisuke/dq9-AT-v6/tree/a6e39b742a0bd5fde513f21379e461888cd0a05811e74cf4413f4bdd8b8666da/dq9-at-engine/validation/prism) にある開発用の区間。秒数は **校正時だけ** 使用し、通過区間検索には渡さない。

|キー|録画 ID|東 17 秒の開始|西 22 秒の開始|
|---|---|---:|---:|
|SaCQ|SaCQBpX6PDA|5320|5337|
|Qi6|Qi6UnPUTap8|5871|5888|
|D-uw|D-uw5B9n3_8|9027|9044|
|xFM|_xFMGe-sMAA|5152|5169|

各 1920×1080 動画の右上の下画面を 256×192、30 Hz BGR24 にして、各区間の `[35:-40:10]`、計 103 枚（5,062,656 画素）を集計。検査する録画のファイル名の末尾が `[ID]`（拡張子を除く）に一致したら、**その録画を除く** 3 本を合計。不明な ID やライブは 4 本。ファイル名から ID を消した場合は同じ録画を除外できない。`src/vision/prism.rs` で合計後に平滑化して参照頻度とする。種別の色は毎回ユーザーの ROM の texel から読み、参照頻度に対するスコアを作る。詳しくは [色の検査](../docs/40-prism-test.md)。

ブラウザ利用・通常ビルドに原動画も Python も不要。再生成する場合だけ、ローカルの原動画4本（`… [ID].mp4`）と ffmpeg、Python / NumPy を使う。録画ファイルは配信・Git 対象に入れない。

```sh
python3 -B tests/calibration.py /path/to/movies --movies > /tmp/prism-counts.json
# または v6 で抽出済みの east-KEY.bin と KEY.bin 計8本から
python3 -B tests/calibration.py /path/to/dev > /tmp/prism-from-dev.json
cmp data/prism-counts.json /tmp/prism-counts.json
cmp data/prism-counts.json /tmp/prism-from-dev.json
```

同梱版 SHA-256: `ac17aea9ac266a9246cd3be88fc38b2e20caa82c6ee08b8fd3541e7315c522ec`。デコーダ、縮小、色変換の違いは度数にも影響する。
