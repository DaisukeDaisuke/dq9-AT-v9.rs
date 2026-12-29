# API

`Engine` は入力 ROM、マイクロスライド、屋外セッション、映像の追跡状態を保持します。`query(string)` は JSON オブジェクトを1つ受け、JSON 文字列を返します。JS では入力不正は例外です。デモの入力欄は配列も受け付け、要素順に `query` を呼びます。ROM 不要の処理では `new Engine(new Uint8Array())` を使用できます。

AT は**消費後の番号**です。ビット0は進入候補にはなりますが抽選ではありません。`Z` は当該フィールド進入、`A` は現在、`B` は種族を読んだ番号、`Y=A-Z`、`d=A-B`。座標は指定がない限り Q12 `[x,y,z]`、向きは Q12 のベクトルです。`seed` は u32、十進文字列または `0x...`。観測区間と seed の出所は呼び出し側で確認してください。`passage_index` と `survey` のみ、[既知の録画 ID](README.md) の完全一致で初期 seed を補います。指定値と矛盾した場合はエラーです。

## 自動通過解析

[public/web/auto.js](public/web/auto.js) はトップページ、画面共有・カメラ、録画で共用する呼出し例。`Engine.scan` と `Engine.passage_frame` は JSON に画像を埋め込まず `Uint8Array` を受け取ります。

1. `survey`：ROM 読込後に 1 回。`video`（拡張子付きの録画名）、`seed` は任意。`touch_origin:[128,107]`、索引の固定 `fps` を省略すると同期フレームの間隔を想定。分析対象ごとに初期化。`passage_index` は ROM 不要で `visits:[{first,last,keys},…]` から同じ通過窓と `shrine_visit` を返す単体版。
2. 長時間録画のみ：`engine.scan(pts,rgba)` を実 PTS 昇順で呼ぶ。左画面上部の 256×18 または横並び 512×192。`scan_result` で `visits` と `passages:[{window:[start,stop,anchor],shrine_visit},…]`。地名だけでは進入としない。
3. 区間ごとに `passage_start`（`start` は秒、任意の `anchor,shrine_visit`）。横並び 512×192、30 Hz の各実画像を `JSON.parse(engine.passage_frame(pts,rgba))` に渡す。`null` または `f,map,title,cue,pin_screen,spots,entry,ready,reason`。最初の `ready:true` で屋外を照合する。`passage_start` は前の通過の履歴・画像・観測を破棄する。カット番号 `f` は各区間の先頭を0とする映像標本番号。ゲーム内更新番号ではない。
4. `passage_finish` は測定結果、`passage_solve` は加えて屋外 DAG を実行。`measurements:true` で両区間の `cues,spots`、`save_support:true` で各カットの十六進マスク。`entry_window:[0,59999]` は両端を含む（実装上 `hi<100000`）、`requery:false` は v6 `--no-requery` 比較用。`SUPPORTED` なら `current` が西終端の AT 候補、`retrospective.F05` は東出口側の事後支持。`CONTRADICTION` と `UNRESOLVED` を区別し、東の位置の一部を外した `axis_retry` は別の条件付き診断。ここで得た `current` だけを新しい屋内セッションの初期値にしない。
5. `passage_solve` に `continue_hall:true` を指定し、応答にも `continue_hall:true` があれば、西の結果を表示したまま **次の1枚** から同じ `passage_frame` を続ける。西の最終画像の再送、`passage_start` や `start` の再発行はしない。`shrine_visit` は手順3で指定：`auto` は先行するほこらの記録のない最初の町歩行のみ初訪問と仮定、`unknown`（省略時）は進行不明、`first` は明示的な初訪問仮説。録画全体では手順2の値を使う。`hall_horizon` は手順4で任意指定する広間進入からの30 Hz標本数（正の3の倍数）。このセッションの AT 照合は最初の戦闘・退出まで。戦闘復帰後は下記 `hall_resume` で再開する。転送探索35秒・広間1800枚の打ち切りは廃止。色の立ち上がり診断だけは原画像の保持が256 MiBを超えた場合 `pulse.reason:image_memory_budget` として保留する。欠測や指定終端未達は矛盾ではない。
6. `stage:"hall"` の返値の `between` は直前の確認から今回までの中間2枚の敵検出。2回目の `ready:true` または入力終了で `hall_solve` を1回実行。結果は `route,contacts,loads,entry` と種別初見の対照、`tracked`（10 Hz）・`dense`（30 Hz）の独立した追跡。`images_through` は最終画像、`cuts[].retrospective` の `F05,west_cut,F06` は東出口・西18秒時点・西出口の事後支持。単一種族保留 `label_probe` と画像の出現窓 `pulse` は条件付きの別試行。Worker はこの応答を対応する `hall` または `axis_retry.hall` に格納し、西の判定と混ぜない。`hall_solve` はこの実行の履歴を消費する。再試行は映像を読み直す。

ブラウザの並列観測は上記の AT セッションとは独立。`survey` 後、時刻順に `Engine.watch_title(pts,rgba)` で地名を読み、別 Worker で `survey → prepare_hall` 後に `Engine.watch(titleJSON,rgba)` で同じフレームを照合する。地名は地名欄の変化時または前回の読取から1秒後に更新。広間の10 Hz の観測 `stage:shrine` は映像順。AT 用の中間画像は非同期で届くため保存記録を時系列表示するときは区間内の `pts` 順にする。最終応答の `observation.rooms` は各連続区間の `first,last`（秒）、`samples`（枚）、`detections`（検出枠の延べ数）。`exit` は退出先の地名と時刻、未確認なら `null`。地図の再表示だけで新規進入とはみなさない。

### 戦闘復帰後の照合

`auto.js` が `watch` の10 Hzの測定を映像順に `hall_floor` に渡す。小部屋→広間→戦闘 HUD→地図消失→広間復帰で新しい区間を開始。新しい種族の連続認識時と、次の戦闘確認時に AT 用 Worker へ `hall_resume` を送る。前の `hall_solve` が未完なら、その完了を待つのは AT 用のキューだけ。

- 入力：`contact_f`（直前の HUD、初回は `hall_solve.stop.f` と一致必須）、`gap`（総消費 0〜この値、64・256・1024 のいずれか）、`frames`（前回送信後の新規標本だけ。復帰から3フレーム刻みの `{f,map,pin,spots,check}`、`check` は新種の確認時）、任意の `next_f`（次の戦闘 HUD のフレーム番号）。`f` は `passage_start.start` 基準の30 Hz番号。`null` 地図は進行停止仮説、標本番号の飛びは保留。親 AT は外部から受け取らない。`passage_start` は前区間の状態を破棄する。
- `returns[]` は戦闘復帰ごとに `contact,returned`（秒）、`source`（初戦前 `tracked` 優先、代替は `online`）、`parents,entry`（直前と復帰時の候補数）、`through`（照合した映像秒）、`status,count,current`（その時点での条件付き現在 AT）、`return_count`（復帰時まで遡って残る件数）、`delta_count,deltas`（残る総消費の種類数・値）、`cuts`（それぞれの観測時点までで再計算した結果）を保持。`lastSupported` は後の照合が保留・矛盾した場合の過去の成立結果で、現在 AT としては使わない。`next_f` 指定時は接触までの照合が成立した場合だけ次の親候補を残す。
- `gap` は戦闘処理、不規則な増加（途中停止を含む）、移行時の消費を合わせた仮定。復帰後は占有を空、生成時計を 0〜999 ms とし、最初の地図ピンのセル中央・初速0・最初の変化方向から推定。1標本を超える初期ピン欠測は保留。各照合は当該時点までの映像から軌跡を選び直すため、推定値は単調には減らない。計算が映像時刻に追いついていることやモデル外の候補の排除は保証しない。

## 単発クエリ

| `op` | 入力・意味 |
|---|---|
| `solve`（省略可） | [conditional.json](examples/conditional.json) と同じ形式。`warp_search` 以外に `plans:[{name,updates:[[反復数,実ms,位置,向き],…]}]` も可。`blocked_updates` の有無による更新順の違いを維持。 |
| `route_floor` | [route-evidence.json](examples/route-evidence.json) に `op` を追加。`loads:true` で容器の登録成功、`atlas_loads:true` で台帳の通常読込成功を仮定。併用不可。`lower` と `minimum_gain` は別表現で、加算禁止。 |
| `entry_floor` | `origin,lower,episodes`。時刻が重ならない同一 `origin` の各区間に `reason,start,end,distinct_births,empty_start,other_required` を指定。 |
| `map_load` | `key`（地図キーまたはID）、任意の `story:[章,段階,枝], night, flags, inactive_quests, spring, uncollected, mode`。`mode` は `normal`, `no_markers`, `npc_only`。共有条件ごとに NPC とスプライトの組を集計。単独の台帳評価は ROM 不要。 |
| `load_route` | `steps` に [shrine-loads.json](examples/shrine-loads.json) のような `map_load` 条件の配列。初訪問の例の `load_draws:[32]` は **読込部分のみ**。 |
| `pickup_timer` | [pickup-timer.json](examples/pickup-timer.json) に `op` を追加。任意の `spring`（0〜7）。時計境界で機会を否定できなければ `pickup_clock_unresolved`。 |
| `pickup_schedule` | `spring,initial,calls`。`initial` に `seconds,index,sweep,window_start`、各呼出しに `pts,effective_ms` と必要に応じ `full,special`。通常の満杯不明は再抽選機会だけ `[0,2]`。 |
| `clock_cells` | `zone,increments`。生成時計の更新量列（0〜50 ms）から、空進入時計の比較結果が同じ整数閉区間を返す。 |
| `pin_paths` | `map` は `F05`,`F06`,`D04M02`。F05 は `entry:"walk"` で町からの通常進入、`entry:"zoom"`（従来の省略時）で移動呪文等の固定進入。`cues:[{f,pin,angle},…]` は連続したフレーム、ROM 原点相対の符号付き地図ピクセル `[x,z]` とタッチ角（1周 `0x6488`）。欠測は `null`。`biases,width,beam,exit,cadence,pad_preview,party_size` を指定可。単体リクエストの上限は3600標本、`beam` 1024、補正候補256個。フレーム番号は絶対値2^53未満、ピン・角度・補正は符号付き32ビット以内。保留中の候補と接触済みの姿勢・操作列が1ブロックで256 MiBを超える場合は `pin_search_budget` を返し、枝を勝手に間引かない。戻り値の `ticks` は下記の `segments` 等で使用可能。`exit` の既定は F05 のみ真。範囲を切った事後の軌跡候補で、網羅性は保証しない。 |

## 永続マイクロスライド

完全な呼出し例は [tests/wasm.mjs](tests/wasm.mjs)。

1. `start`: [micro.json](examples/micro.json) を参照。`zone` は ROM の地図番号（`20005`, `20006`, `7402` など）または `{nodes,groups}`。自前の `nodes` は ROM 同様に整数ワールド座標、`adj` は配列添字。`rules` は種族番号から `[mode,speed,detection,high,low]`。`motion` は ROM があれば既定で真。各 `origins` は `entry_window:[lo,hi]` または `entries:[…]` と空の初期 `clock`（0〜999 ms）。`cap` はテープ末尾、`branch_budget` と `graph_budget` は計算予算であって観測上限ではない。
2. `update`: `pts` と全生存レーンの `segments:{名前:{xyz,ticks,marker_ok}}`、同時観測の選択肢 `frames` を渡します。`frames:[[]]` は観測なしであり、空フィールドではありません。各観測は `{track,species:[候補ID,…],relative:[xmin,xmax,zmin,zmax],span?:[left,right]}`。同じフレームでの対応は単射。`span` は同じ履歴の平面カメラ制約です。`marker_ok` の既定は真。
3. 各 `tick` は `pts,xyz,facing,home,tod` が必須。`home` はプレイヤーの保持ノードの添字。既定は `true_ms:33,effective_ms:33,ticks:2,pickup:[0],party:[],generate:true,move:true,register:true`。生成だけ移動前なら `before:{xyz,facing,home,party}`。任意で `zone,retainers,wall_slots`。更新順は生成→共有採取→スロット順の移動・消滅。前回の時点を再利用せず、今回時点を超える更新も渡さないでください。
4. `transfer`: 新規進入・戦闘復帰を確認した場合のみ。`pts,zone,entries:{レーン:{xyz,clock,gaps:[…]}}`。`gaps` は全体にも指定可能。親別なら各レーンの `by_parent` に `Field` 昇順の消費数配列を渡します。`null` は未解決、`[0]` は0と判明した場合。暗転を追加の生成機会にしません。
5. `decision`: 最終判定。`feedback` は進入から各観測時点までのレーン別の支持 AT 配列です。任意の `current:[…]` で終点の条件を絞れます。`explain` は `a` を指定し、同じ履歴に沿った進入・出生・消滅・観測境界の一例を返します。`UNRESOLVED` の場合は更新途中の候補を公開せず、`feedback` は最後に成立した時点までです。
6. `hall_tracks`: 現セッションの支持を入口とする**非破壊・オフライン**診断。`ticks:{レーン:[…]}` の `pts` は絶対フレーム番号、`samples:{フレーム:[{foot:[u,v],species:IDまたはnull},…]}`、`checkpoints:[…]`、任意の `start`（動画秒）、`dense`（別標本列）、`windows:{track:[lo,hi]}`。フレーム番号は非負の安全整数。足元は下画面内（縁を含む）、未確定の種族は `null`。終端までのフレームと検出件数の合計は入力列ごとに `graph_budget` 以下。`tracked` を厳密結果として残し、単独ラベルで矛盾した場合に限り、そのラベルだけを抜いた `label_probe` を別に返します。位置は捨てず後続の目撃も照合します。`retrospective` は転送直前への支持を転送カット番号で表示します。ライブ判定には戻しません。

## 屋外観測と映像

```js
const load = async name => (await fetch(`./examples/${name}.json`)).json();
const config = await load('clocked');
config.clocked.sweep.timer = await load('pickup-timer'); // 仮の値。実測と区別する
run({op:'online',config});
run({op:'vision',hz:15,right_edge:[242,250]});
// 正規化済みの全フレームに対して1回ずつ。PTS は秒。
const row = JSON.parse(engine.frame(pts,rgba));
```

- `vision` は ROM から地名、地図と敵姿勢バンクを作成し追跡を開始します。`right_edge` は任意、`threshold` の既定は 0.65。`online` なしなら観測のみです。`frame` は 512×192、左が上画面、右が下画面の RGBA。検出間引き時には JSON の `null` を返し、方向手がかりはその前に処理します。地名・敵画像の照合に AT は使いません。
- 既存の認識器から渡す場合は `cue` に `pts,target`（角度または `null`）、`observe` に `pts,map,player_xz,objects`。`player_xz` は `[[xmin,xmax],[zmin,zmax]]` または `null`。各物体は `track,samples,species,foot`、任意の `new_configuration,xywh` を持ちます。`observe` の `cues:[[pts,target],…]` でまとめても構いません。同じ手がかりを二重に渡さないでください。
- `online` は `clocked` 専用です。時計なしの [clocked.json](examples/clocked.json) だけでは再抽選を除外できません。外部時計と `sweep.phases` の併用は禁止。`clocked.walk_proof` に [walk-proof.json](examples/walk-proof.json) を渡す場合は `gaps` / `to_shrine` を削除してください。操作候補を使うときは `warp_search.blocked_updates` を明記します。
- `arrival` は F06 の最後の観測から広間までを判定します。`frame` 経由では D04M01 検出時に1回だけ実行します。`to_shrine` は総差の配列または `{loaded_rank_sizes:[…],other:[…]}`。総差とその内訳を二重加算しません。`D04M02` の後発の目撃を進入前の判定に使いません。
