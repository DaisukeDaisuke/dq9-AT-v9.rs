# 移植記録

基点は `DaisukeDaisuke/dq9-AT-v6` の `research/at-video-constraints`、`a6e39b742a0bd5fde513f21379e461888cd0a05811e74cf4413f4bdd8b8666da`。対象は `dq9-at-engine` です。[第32〜44章の原文](docs/)と `data/map-entry-at.json`、旧版の入力例はコピー、`examples/micro.json` は v6 のテストに基づく移植先の例です。各章はその時点の研究記録です。

## 対応

| v6 | Rust |
|---|---|
| `rom/rom_assets.py`, `rom/gp2.js`, `player/node_domains.py`, `rta_birth_relation.py` の実行経路 | `src/rom.rs`, `src/rom/maps.rs`, `src/tape.rs`, `src/geo.rs`。NitroFS、NARC、GP2、LZ/BLZ、スクリプト、ROM 順のノードと抽選表、移動 LUT、固定進入位置。 |
| `run.py`, `shrine.py` | `src/shrine.rs`。静止敵の有限窓を配置から逆算し、移動案ごとに最初の成功出生で打ち切る。 |
| `field.py`, `reaction.py`, `foot_domain.py`, `inverse_field.py`, `field_slide.py`, `micro_slide.py` | `src/field.rs`, `src/inverse.rs`, `src/slide.rs`, `src/projection.rs`, `src/micro.rs`。クロック、選択と拒否、移動・反応・消滅、同じカメラの制約、逆向きの要求、永続 DAG、観測更新、マップ間転送。 |
| `route_floor.py`, `consumers.py`, `pickup_timer.py`, `map_load.Atlas` | `src/ledger.rs`, `src/atlas.rs`。別個体の抽選対の順序不明 DP、読込の共有条件、通常・特殊の採取走査、外部時計による除外。 |
| `live.py` の clocked 経路、`approach.py`, `player/approach.py`, `lag_retry.py`, `walk_proof.py` | `src/live.rs`, `src/walk.rs`, `src/live/arrival.rs`。同じ移動・採取位相と前回の支持から観測を追加。全体矛盾時のみ局所ラグを試す。暗転中の出生は追加しない。 |
| `rom/renderer/`, `vision/titles.py`, `vision/rom_match.py`, `rta_node_input.py`, `live.Route/Tracks/Configurations` | `src/rom/renderer.rs`, `src/vision.rs`, `src/vision/matcher.rs`。ROM 姿勢・材質と CPU ラスタ、地名・地図照合、候補矩形、色・輪郭・テクスチャ採点と追跡。 |
| `player/pin_motion.py`, `player/follow_trail.py`, `relative_field.clock_cells`, `validation/prism/pin_passage.ticks` | `src/pin.rs`。タッチと十字キーの提案、同行者の履歴、生成前後の姿勢、入口時計セル。 |
| `validation/prism/hall_tracks.py`, `route_chain.compare_tracks` | `src/micro/hall.rs`。同時の足元を共通のカメラ角で照合。位置で拘束してから消費ゼロの再照会で種を確定。矛盾した単独ラベルの保留は独立の診断。 |
| `auto_passage`, `map_index`, `first_walk`, `east_entry`, `map_cues` | `src/vision/{passage,cues}.rs`。地名系列、地図照合、歩行・移動呪文等の進入、ピンとタッチ観測。 |
| `palettes`, `observer`, `confirm`, `binding`, `edge_axes`, `pin_passage`, `dag_edge`, `axis_retry`, `seeded_passage`, `requery`, `occupancy_edge` の屋外既定経路 | `src/rom/renderer.rs`, `src/vision/prism.rs`, `src/passage.rs`, `src/passage/requery.rs`。東から西への転送・西終端での画像再照会と東への支持の投影。[比較条件と残件](PASSAGE.md)。 |

**広間までの自動経路**：`pin_hall.tail`, `route_chain`, `hall_tracks`, `hall_pulse.measure` は `src/pin.rs`, `src/passage/route.rs`, `src/vision/passage/hall.rs`, `src/micro/hall.rs`, `src/vision/pulse.rs`。東西から同じ履歴で広間へ継続し、毎回映像から10/30 Hz標本と出現窓を測定します。`hall_tracks` 単体の既存 API も維持します。

**移植対象外・未接続**：過去の `retired/`、旧 `--legacy` の粗い観測間隔モデル、旧 SQLite/CSV の研究用経路、台帳の再生成、全 `validation/` コマンドの互換 CLI は含みません。`vision` → `online` は別の逐次経路です。`live-hypothesis.json` と `templates.json` は原資料であり現 API の実行例ではありません。

## 互換性のための扱い

- Python の無制限整数ビット演算を `Vec<u64>` に移植。AT ごとにフィールドを再生しない。無条件マスク `-1` は到達し得る範囲を覆う全ビットで表現し、テープ末尾を超えた場合は未解決にする。AT 上限 8,000,000、単一の操作列 100,000 更新、下限 DP の同一区間20体等は入力・資源制限であってゲームの保証値ではない。
- 右端の観測から必要な出生を逆算し、前回境界と**同じ履歴**で成立する辺だけを使う。種族観測はその個体の元の抽選 `B` を拘束する。複数の未確定の消費数を周辺集合にして掛け合わせない。Wasm のメモリ管理のため辺はインデックスで参照し、観測確定後に到達不能な履歴だけを解放する。
- 更新は秒・有効 ms・生成用 ms・移動 tick を区別する。JSON 小数の往復で `1.9333333333333333` が `1.9333333333333331` になる差を検出したため `serde_json/float_roundtrip` を有効化した。複数の成立履歴のうち1件を返す `witnesses` は Python の辞書と Rust の順序付きマップで列挙順が異なる場合がある。候補・抽選の支持と、提示した証人が元の関係上にあることを別々に比較する。
- ブラウザから Python、Node の GP2 ブリッジや OpenCV を呼ばず、入力は RGBA と PTS にした。正規化相関はチャンネル別平均を引く。広間の余白を含めた全画素積が Wasm で約1.6秒/標本になったため、区画ごとの平均成分の内積と残差ノルム積による上界を使って勝てないシフトだけを除外。残る位置では画素単位で同じ相関を計算する。`src/vision/tests.rs` は全シフト計算と比較する。OpenCV の浮動小数点・補間・同点順の全入力での一致は保証しない。
- 実走の最速操作、フレーム認識の完全性、実機ラグ、1分以内の特定は未検証。Wasm の検証は Node.js 上で Web 用出力を直接実行したもので、ブラウザ実機やカメラでの計測ではない。

## 検証の再現

通常のテストは [README](README.md) を参照。追加で比較するときだけ、基点の v6 とその Python 環境（NumPy、OpenCV、Node.js）が必要です。検証コードは正解 AT やエミュレータの内部値を推論へ渡しません。

```sh
export V6=/path/to/dq9-AT-v6/dq9-at-engine ROM=/path/to/jpn.nds
cargo build --release --frozen
cargo clippy --frozen --all-targets -- -D warnings
DQ9_ROM="$ROM" cargo test --release --lib --frozen -- --include-ignored
./build-web.sh
node tests/wasm.mjs "$ROM"
python3 -B tests/compare_v6.py "$V6" "$ROM"

# 任意：SaCQBpX6PDA の元録画から6枚を同じ処理で取り出し Web 用 Wasm と比較
# BANK はリポジトリ外に指定。比較専用で、Rust 版が使用するバンクではありません。
python3 -B "$V6/rom/renderer/bank.py" "$ROM" "$BANK"
python3 -B tests/compare_v6.py "$V6" "$ROM" "$VIDEO" "$BANK"
```

実行結果：

- 第32〜44章のファイル名と全バイトが一致。条件付き検索は通常の例と入力禁止 `0/4` 更新の3条件で全 JSON が一致。通常例は観測後 `16`、広間進入 `34`、共通の最短候補2案 `3003 ms`。
- 経路の絶対下限 / 最小増分は、読込を加算しない条件で `180/131`、容器で `218/169`、台帳で `295/266`。各条件で証拠行・区間を含めて一致。初訪問の読込 `32`、採取除外例の残時間 `689399 ms`。
- 屋外 DAG の48合成ケースの判定・全観測境界へのフィードバック、2体の広間でのラベル保留・再矛盾、十字キーとタッチを混ぜた同行者3人構成の更新列を比較。F05→F06 の合成900標本で4回の条件付き判定と同一履歴の抽選支持を確認。2万候補の合成ケースでは `Z=1234` → `A=1254`。
- JPN ROM から地名208種類、12種2,304姿勢を作成。SaCQBpX6PDA の `5331.567, 5350, 5368, 5380.1, 5382.7, 5390` 秒の6枚で、同名の小部屋と広間の区別を含む地図・マーカー・方向・敵照合結果を比較し一致。これは6標本の比較であり、通しのAT特定成功ではない。
