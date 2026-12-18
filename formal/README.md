# 形式モデル（Lean 4）

このフォルダには、実装のうち入出力を伴わない計算と状態遷移を Lean 4 で書き直した**モデル**と、その性質の**証明**がある。

モデルが計算した入出力の表（`vectors/*.tsv`）をリポジトリに置き、Rust のテストが「実装も同じ結果を返すこと」を 1 行ずつ確かめる（照合テスト）。

- モデルと証明: `ZvmSpec/*.lean`
- 表を書き出すプログラム: `Vectors.lean`（`lake exe vectors`）
- 照合テスト（Rust）: `tests/lean_conformance.rs`、`tests/gui_tests/app_trace_tests.rs`、各モジュールの `#[cfg(test)]`
- 直した反例の回帰テスト（Rust）: `tests/lean_findings.rs` ほか

`cargo test` は表を読むだけなので、Lean を導入していなくても実行できる。Lean が必要なのは、このフォルダの中身を変えるときだけ。

## 確かめられること・確かめられないこと

### 確かめられること

- モデルについての定理は、Lean が検査した証明。未完成の証明（`sorry`）、コンパイラの計算結果を信頼する証明（`native_decide`）、独自の公理は使っていない（「公理の監査」を参照）。
- モデルと実装の一致は、照合テストが調べた入力（11 表、計 65,038 行）の範囲で確かめている。
- 実装が満たしていなかった性質（反例 11 件）は、すべて直した。直した後に成り立つ性質の Lean の定理と、直す前の反例の入力で挙動を確かめる Rust の回帰テストを、「見つかった反例」に記録している。

### 確かめられないこと（限界）

- Lean が証明するのは**モデル**の性質。モデルは Rust のコードを読んで手で書き写したもので、表にない入力での一致は保証されない。E（GUI の状態機械）だけは向きが逆で、モデルが仕様で、実装をモデルに合わせて作ってある。一致を確かめる方法は同じ（表との照合）で、限界も同じ。
- 定理の文が意図どおりか（仮定が強すぎないか、対象を取り違えていないか）は、機械では確かめられない。下の対応表で人が確認する。
- 対象外: HTTP 通信、ファイルの読み書き、暗号（DPAPI・AES-GCM）、描画、tokio の並行動作（複数のワーカー、キュー、`stop_downloads`）。
- 表のないモデル（コードを読んで写しただけで、表との照合はしていないもの。モデルを書き換えても、失敗するテストはない）:
  - `run_task` のリトライループ（`Control.runTask`）と、`send_with_retry` の試行回数（`Control.sendWithRetry`）
  - `get_valid_token` の更新判定（`Auth.shouldRefresh`）。実装の側では、期限切れのトークンを更新することと、残りが十分にあるトークンを更新しないことを、単体テスト（`src/components/auth.rs` の `test_expired_token_triggers_exactly_one_refresh_and_rotates_refresh_token`）が確かめている。境目（残り 300 秒）を確かめるテストはない
  - `exchange_code_for_token` の state の扱い（`Auth.exchange`）。実装の側では、モデルの 3 つの枝を、単体テストが 1 つずつ確かめている。交換の失敗ではフローを残す（項目 5 の回帰テスト。「交換の失敗 → 同じフローでやり直し → 成功 → もう一度は失敗」）。state の不一致ではフローを残す（`src/components/auth.rs` の `test_exchange_rejects_state_mismatch`）。期限切れのフローは取り除く（同 `test_exchange_removes_expired_flow`）
- 時刻: 実装（`AuthToken::is_valid` など）は現在時刻を内部で読む。そのため `auth_time.tsv` の入力は、結果が変わる境目から 500 ミリ秒離した値と、時間が経っても結果が変わらない側の境目（トークンの残り秒数が同じになる区間の右端と、その 1 ミリ秒手前。0 と -1 を含む）だけにしてある。境目のすぐ上（1・1001 ミリ秒など）は表では確かめられない。時刻の単位は、モデルがミリ秒、実装がナノ秒で、1 ミリ秒未満の差はモデルにない。
- 浮動小数点: 進捗率は、Lean では (分子, 分母) の整数の組で表す。照合テストは、表の分子 ÷ 分母を f64 で計算して f32 にした値と、実装の戻り値を比べる。
- 数の範囲: u64 / usize の溢れ（D）と、chrono が表せる日付の範囲の端（C）は扱わない。
- 文字: 大文字化・小文字化は ASCII の範囲だけをモデルにしている（F）。予約名の判定は、実装も ASCII の範囲だけ（`eq_ignore_ascii_case`）で比べるので、モデルと同じ。パスの衝突の判定は、実装が Rust の `to_lowercase`（Unicode 全体を扱う）で比べるので、ASCII 以外で大文字・小文字だけが違うパスは、実装では衝突し、モデルでは別のパスになる。表には、そういう入力を入れていない。
- GUI: 照合の対象は、モデルにある出来事（利用者の操作と、バックグラウンド処理から届くメッセージ。引数の違いを含めて 36 通り）。モデルにないボタン（設定を保存、コピー、ブラウザで開く、ログ出力）と、ステータス行・ログの内容は対象外。モデルは文字列の中身を持たない（認証 URL・認可コード・エラーの内容は「あるか、ないか」だけ）ので、どの URL を表示しているか、などは照合できない。
- `Vectors.lean`（表を書き出すプログラム）は、証明を含まないので公理の監査の対象外。

## 実行手順

前提は [elan](https://github.com/leanprover/elan) が導入されていること。Lean の版は `lean-toolchain`（`leanprover/lean4:v4.36.0`）で固定していて、`lake` を最初に実行したときに elan がその版を取得する。Mathlib などの外部パッケージは使っていない。

```bash
cd formal
lake build --wfail                 # モデルと証明をビルドする（公理の監査を含む）。警告も失敗にする
lake env lean ZvmSpec/Audit.lean   # 公理の監査だけをやり直す
lake exe vectors                   # 照合用の表（vectors/*.tsv）を書き出す
git status --short -- vectors      # 何も出なければ、コミット済みの表は最新
cd ..
cargo test --all-features          # 表と実装の照合（Lean は不要）
```

何もビルドされていない状態からの `lake build` は、手元では 2 分弱かかる。

## 構成

```
formal/
├── lean-toolchain        # Lean の版（leanprover/lean4:v4.36.0）
├── lakefile.toml         # Lake の設定（外部パッケージなし）
├── lake-manifest.json
├── ZvmSpec.lean          # ルート（下の各モジュールを import する）
├── ZvmSpec/
│   ├── Geometry.lean     # A   ウィンドウの配置
│   ├── Control.lean      # B   ダウンロードの制御とリトライ
│   ├── Chunks.lean       # C   日付範囲の月分割
│   ├── Progress.lean     # D   進捗表示
│   ├── AppState.lean     # E-1 GUI の状態機械: 観測する項目、出来事、出来事が起こり得る条件
│   ├── AppDesign.lean    # E-2 GUI の状態機械: 状態の型（依存型による設計）と遷移、その性質
│   ├── AppTrace.lean     # E-3 GUI の照合用の表（出来事の列）を作る計算
│   ├── Paths.lean        # F   ファイル名とパス
│   ├── Auth.lean         # G   トークンの有効性と認証フロー
│   ├── Selection.lean    # H   選択の解決とタスク ID
│   └── Audit.lean        # 公理の監査（ビルドのときに実行される）
├── Vectors.lean          # 表を書き出す実行ファイル（lake exe vectors）
└── vectors/*.tsv         # 書き出した表（コミットする。改行は LF 固定。手で編集しない）
```

## 対応表（モデル ↔ 実装 ↔ 定理 ↔ 仮定）

「仮定」が「なし」の定理は、モデルのすべての入力について成り立つ。定理の名前は、各ファイルの名前空間（`ZvmSpec.Geometry` など）の中のもの。

### A. ウィンドウの配置（`Geometry.lean`）

- 実装: `src/window_placement.rs` の `fit_axis`、`fit_rect`
- モデル: `fitAxis`、`fitRect`。Rust は i32 を i64 に広げて計算するので、Lean では `Int` で計算する。最後の `i32::try_from` は「i32 の範囲にあれば `some`」として写す
- 表と照合テスト: `fit_rect.tsv` ↔ `tests/lean_conformance.rs` の `fit_rect_matches_lean_model`

| 定理 | 内容 | 仮定 |
|---|---|---|
| `fitRect_some` | `some r` を返したなら、`r` は作業領域の中にあり、i32 の範囲にあり、幅と高さは正で、元のウィンドウとは異なる。幅と高さは、元のウィンドウと作業領域の小さいほう | なし |
| `fitRect_idempotent` | `some r` を返したなら、`r` をもう一度収めると `none`（冪等） | なし |
| `fitRect_none_iff_contains` | `none` を返す ⇔ ウィンドウが作業領域に収まっている | ウィンドウと作業領域の幅と高さが正。作業領域が i32 の範囲 |
| `fitRect_none_of_degenerate` | ウィンドウか作業領域の幅または高さが 0 以下なら `none` | なし |
| `fitRect_keeps_fitting_x`、`fitRect_keeps_fitting_y` | 収まっている軸は動かない | なし |
| `fitAxis_spec` | 必ず `some` を返す（i32 への変換は失敗しない） | 作業領域の両端が i32 の範囲。ウィンドウと作業領域の長さが正 |
| `fitAxis_clamp_pre` | `clamp` の前提（下限 ≤ 上限）は必ず成り立つ（Rust の `clamp` はパニックしない） | ウィンドウと作業領域の長さが正 |

### B. ダウンロードの制御とリトライ（`Control.lean`）

- 実装: `src/components/download.rs` の `DownloadControl::{pause, resume, cancel}`、`retry_backoff_delay`、`run_task` のリトライループ。`src/components/api.rs` の `send_with_retry`
- モデル: `applyOp`（操作列への適用は `run`）、`retryBackoffDelay`、`runTask`、`sendWithRetry`。`Duration` はナノ秒の自然数で表す。HTTP の結果やキャンセルの時機は、試行番号から結果を返す関数として外から与え、どんな関数に対しても成り立つ性質を示す
- 表と照合テスト: `control_ops.tsv` ↔ `tests/lean_conformance.rs` の `download_control_ops_match_lean_model`、`retry_backoff.tsv` ↔ `src/components/download.rs` の `retry_backoff_delay_matches_lean_model`。`runTask` と `sendWithRetry` には表がない

| 定理 | 内容 | 仮定 |
|---|---|---|
| `cancelled_absorbing` | Cancelled は終端状態。どんな操作列でも変わらない | なし |
| `cancel_is_final` | `cancel` の後は、どんな操作が続いても Cancelled | なし |
| `not_cancelled_without_cancel` | `cancel` を含まない操作列では Cancelled にならない | 始めの状態が Cancelled でない |
| `pause_spec`、`resume_spec` | `pause` は Running のときだけ Paused にし、`resume` は Paused のときだけ Running にする | なし |
| `retryBackoffDelay_le_max` | 待機時間は上限（60 秒）以下 | なし |
| `retryBackoffDelay_mono` | 待機時間は、失敗回数について単調（減らない） | なし |
| `retryBackoffDelay_spec` | 待機時間は `base * 2^(失敗回数 − 1)` を上限で頭打ちにした値（doc コメントの事後条件） | `base * 2^16` が上限以上（base が約 0.92 ミリ秒以上） |
| `runTask_attempts_bound` | ダウンロードの試行回数は 1 回以上、`max(1, max_retries)` 回以下（ループは止まる） | なし |
| `runTask_completed` | 完了で終わるのは、最後の試行が成功したときだけ | なし |
| `sendWithRetry_bound` | API のリクエストは 1 回以上、`max_retries + 2` 回以下（401 によるトークン更新の後の 1 回を含む） | なし |
| `sendWithRetry_bound_no_401` | リクエストは `max_retries + 1` 回以下 | 401 が返らない |
| `retry_count_differs` | 同じ `max_retries = n` でも、失敗し続けたときの試行回数は、ダウンロード側が n 回、API 側が n + 1 回（食い違いの記録） | n ≥ 1 |

### C. 日付範囲の月分割（`Chunks.lean`）

- 実装: `src/services_impl.rs` の `split_into_monthly_chunks`
- モデル: `split`。日付は順序を保つ整数（キー）で表す。暦は「翌月 1 日は当日より後」「翌日は当日より後」だけを仮定した抽象（`Calendar`）の上で証明する。表の生成には具体的な暦（`civil`）を使い、それが `Calendar` の仮定を満たすことを証明している
- 仮定: chrono が表せる日付の範囲の端（`NaiveDate::MAX` の付近）は扱わない
- 表と照合テスト: `monthly_chunks.tsv` ↔ `src/services_impl.rs` の `split_into_monthly_chunks_matches_lean_model`

| 定理 | 内容 | 仮定 |
|---|---|---|
| `split_eq_nil_iff` | 結果が空 ⇔ `from > to` | なし |
| `split_head` | 先頭のチャンクは `from` から始まる | `from ≤ to` |
| `split_last` | 末尾のチャンクは `to` の翌日で終わる | `from ≤ to` |
| `split_adjacent` | 隣り合うチャンクは端を共有する（すき間も重なりもない） | なし |
| `split_chunk` | 各チャンクは空でなく、範囲の中にあり、翌月 1 日を越えない（1 か月以内） | なし |
| `split_covers` | 範囲内のどの日付も、どれかのチャンク（半開区間）に入る | なし |
| `split_length_le` | チャンクの数は、範囲の日数以下（ループは止まる） | なし |
| `split_chunk_civil` | 具体的な暦でも `split_chunk` の結論が成り立つ | なし |

### D. 進捗表示（`Progress.lean`）

- 実装: `src/gui/state.rs` の `DownloadView::{apply, update_file, current_entry}`、`src/messages.rs` の `OverallProgressSnapshot::{finished_files, fraction}`
- モデル: `apply`、`updateFile`、`currentEntry`、`Overall.fraction`。バイト数や件数は自然数で表す。進捗率は (分子, 分母) の組で表す
- 表と照合テスト: `download_view.tsv` ↔ `src/gui/state.rs` の `download_view_apply_matches_lean_model`、`overall_fraction.tsv` ↔ `tests/lean_conformance.rs` の `overall_fraction_matches_lean_model`

| 定理 | 内容 | 仮定 |
|---|---|---|
| `foldl_apply_wf` | 空の状態からどんなイベント列を適用しても、不変条件（ファイル名は重複せず、現在ファイルは進行中の一覧にある）が成り立つ | なし |
| `currentEntry_isSome` | 現在ファイルがあれば、`current_entry` は必ず値を返す | 不変条件が成り立つ |
| `updateFile_spec` | `update_file` の後、そのファイルが現在ファイルになり、(受信, 総バイト) が記録されている | なし |
| `finished_removes` | 終了したファイルは一覧から外れる | なし |
| `fraction_bounds` | 進捗率は 0〜1（分母は正で、分子は分母以下） | なし |
| `fraction_by_bytes` | 進捗率はバイト数基準で、受信バイト数は総バイト数で頭打ちになる | 総バイト数が分かっていて正 |
| `clamp_is_needed` | 頭打ちが実際に必要になる値（終了数 > 総数）を、型は排除していない（記録） | なし |

### E. GUI の状態機械（`AppState.lean`、`AppDesign.lean`、`AppTrace.lean`）

E だけは、モデルが実装の写しではなく、**実装の仕様**になっている。Rust の GUI の状態は、Lean の設計（`AppDesign.lean` の `DApp`）と同じ形の和型で持ち、`dstep` のとおりに遷移する。2026-12-15 に、この設計を Rust に反映した。それまでは、bool のフラグを並べた実装をそのまま写したモデルと、そのモデルが破る性質の反例、設計との差の定理があった（Git の履歴にある）。

- 実装: `src/gui/view.rs` の `View`・`Screen`・`SignedInScreen`・`ErrorView`・`DownloadPhase`、`src/gui/mod.rs` の `ZoomDownloaderApp` と `visible_tabs`（タブの表示の条件）、`src/gui/state.rs` の `apply_message`・`handle_error`・`finish_download`、`src/gui/actions.rs` の各操作、`src/gui/config_io.rs` の `load_config_from`、`src/gui/screens/*.rs` のボタンの表示と有効の条件
- モデル:
  - 状態（`AppDesign.lean`）: `DownloadPhase`（ダウンロードの状態）、`AuthPhase`（認証の状態）、`ScreenD`（認証の状態で添字づけた画面）、`DApp`（アプリ）、`DSys`（アプリと、アプリが数えていない処理の数。保存済みセッションの復元だけ）
  - 遷移（`AppDesign.lean`）: `dstep`
  - 観測（`AppState.lean`）: `App`（外から読む 17 項目。文字列や一覧は「空か、そうでないか」だけを残す）と `Env`（バックグラウンドで動いていて、まだ結果のメッセージが処理されていない処理の数）。状態から観測への写像は `AppDesign.flat`
  - 出来事（`AppState.lean`）: `Event`（利用者の操作と、届くメッセージ）と `enabled`（利用者の操作は、そのボタンが画面に表示されていて押せるか。メッセージは、対応する処理が動いているか）
  - 到達可能な状態（`AppDesign.lean`）: `Reachable`（起動直後から、起こり得る出来事だけで到達できる状態）
- 表と照合テスト: `app_trace.tsv` ↔ `tests/gui_tests/app_trace_tests.rs` の `app_trace_matches_model`。起動直後から始まる出来事の列 242 本（16,791 歩）を、実物の画面のボタンのクリックと実物のバックグラウンド処理で再生し、1 歩ごとに「観測 17 項目」「動いている処理の数」「押せる操作の集合」を比べる

#### 状態の型（矛盾した組合せを、値として書けない）

| Lean | Rust | 書けなくなる組合せ |
|---|---|---|
| `DownloadPhase`（`idle` / `running` / `paused` / `cancelling`） | `DownloadPhase`（`Idle` のほかは、制御のハンドルを持つ） | ダウンロード中なのに制御のハンドルがない。一時停止中かつキャンセル中。ダウンロード中でないのに一時停止中 |
| `AuthPhase`（`signedOut` / `awaitingCode` / `signedIn`） | `View` の 3 つの枝（`SignedOut` / `AwaitingCode` / `SignedIn`） | 認証中かつ認証済み。認証 URL がないのに認証中 |
| `ScreenD`（認証の状態で添字づけた画面。録画リストの画面は `signedIn` にしかない） | `Screen` と `SignedInScreen`（録画リストの画面は `SignedInScreen` にしかない） | 認証していないのに録画リストの画面 |
| `ScreenD.error`（リトライの操作を持つ） | `Screen::Error(ErrorView)`（エラーの内容とリトライの操作を持つ） | エラー画面なのにエラーの内容がない。エラー画面でないのにリトライの操作が残っている |
| `DApp.credsFilled`（「設定を読み込んだか」は持たない） | `client_id` と `client_secret` から計算する（`has_credentials`） | 資格情報が揃っていないのに「設定を読み込み済み」 |
| `DApp.authUrlRequested`・`exchanging`・`searching`（処理中の印） | `auth_url_requested`・`exchanging`・`is_searching` | 認証 URL の生成・認可コードの交換・検索が、同時に 2 つ動く（ダウンロードは `DownloadPhase` が 1 つなので、同時に 1 つ） |

Rust には依存型がないので、Lean の「認証の状態で添字づけた画面」は、認証の状態と画面を 1 つの和型（`View`）にまとめて表す。

#### 遷移の要点（`dstep`）

- 処理中の印は、その処理を始めるときに立ち、その処理の結果の出来事でだけ下りる。印が立っている間は、同じ処理を始める操作は押せず（`enabled`）、関数の入口でも無視する
- エラーは、どの操作のエラーかで扱いを分ける（`onError`）。ダウンロードを終わらせるのはダウンロードのエラーだけ、検索中を解くのは検索のエラーだけ。コード待ちは、どの操作のエラーでも解ける（認証 URL と認可コードは残る）
- 認証 URL が届いても、認証済みなら使わない
- 録画リストの画面へ行く遷移（タブ、リトライ、ダウンロードの終了）は、認証済みでなければ認証画面にする（`ScreenD.recordingsOrAuth`）
- 「認証」タブは、資格情報が揃っているときだけ出る
- 保存済みセッションの復元だけは、同時にいくつでも動く（未認証で「設定を読込」を押すたびに 1 つ）。結果は、未認証のときだけ使う

遷移の定義と、Rust の関数の対応:

| Lean（`AppDesign.lean`） | Rust（`src/gui/`） |
|---|---|
| `dstep` の、届くメッセージの枝 | `state.rs` の `apply_message` |
| `onError` | `state.rs` の `handle_error` |
| `finishBatch` | `state.rs` の `finish_download` |
| `DApp.requestAuthUrl`（`.startAuth`） | `actions.rs` の `start_authentication` |
| `DApp.startExchange`（`.completeAuth`） | `actions.rs` の `complete_authentication`（始められるかどうかは `can_start_exchange`） |
| `fetchRecordingsD`（`.search`） | `actions.rs` の `fetch_recordings` |
| `startDownloadD`（`.startDownload`） | `actions.rs` の `start_download` |
| `retryD`（`.retry`） | `actions.rs` の `retry_last_operation` |
| `.pause`・`.resume`・`.cancel`・`.signOut` の枝 | `actions.rs` の `pause_download`・`resume_download`・`cancel_download`・`sign_out` |
| `.loadConfig` の枝 | `config_io.rs` の `load_config_from` と、`actions.rs` の `restore_session` |
| `DApp.setAuth`（`ScreenD.cast`）、`DApp.setScreen`、`ScreenD.recordingsOrAuth` | `view.rs` の `View::set_auth`、`View::set_screen`、`View::show_recordings_or_auth` |
| `enabled` の `.clickTab` | `mod.rs` の `visible_tabs` |

| 定理 | 内容 | 仮定 |
|---|---|---|
| `flat_authExclusive` | 認証中と認証済みは、同時に成り立たない | なし（型の作りから従う。到達可能性によらない。以下 `flat_injective` まで同じ） |
| `flat_recordingsNeedsSession` | 録画リストの画面なら認証済み | なし |
| `flat_authTab_iff_credsFilled` | 「認証」タブが出るのは、資格情報が揃っているとき、かつそのときに限る | なし |
| `flat_noOrphan`、`flat_singleBatch` | ダウンロードが動いている ⇔ 制御のハンドルを持っている ⇔ ダウンロード中の表示。動いているバッチは 1 つまで（見失ったバッチがない） | なし |
| `flat_singleAuthUrlRequest`、`flat_singleExchange`、`flat_singleSearch`、`flat_pending_iff_flag` | 認証 URL の生成・認可コードの交換・検索は、それぞれ同時に 1 つまで。処理が動いている ⇔ 処理中の印が立っている | なし |
| `flat_flags_consistent` | フラグどうしの関係 7 項目（下） | なし |
| `flat_unused_values_absent` | 認証済みなら、認証 URL と認可コードはない。エラー画面でなければ、リトライの操作はない | なし |
| `downloadPhase_exact` | ダウンロードの 3 つの bool と制御のハンドルの組合せ 32 通りのうち、`DownloadPhase` が表すのは 4 通りだけで、それはフラグどうしの関係を満たす組合せとちょうど一致する | なし |
| `flat_injective` | 観測がすべて同じなら、状態も同じ（表で観測をすべて比べることは、状態を比べることと同じ） | なし |
| `onError_download`、`onError_searching`、`other_errors_keep_download`、`other_errors_keep_searching` | ダウンロード（検索）のエラーでなければ、ダウンロードの状態（検索中の印）は変わらない | なし |
| `failure_shows_retry` | 4 つの失敗の出来事は、それぞれ、その操作のリトライを持つエラー画面にする | なし |
| `startAuth_noop_while_requested`、`completeAuth_noop_while_exchanging`、`search_noop_while_searching`、`startDownload_noop_while_downloading` | 処理が動いている間に、同じ処理を始める操作をしても、何も変わらない（関数の入口の確認） | その処理が動いている |
| `startAuth_idempotent`、`completeAuth_idempotent`、`search_idempotent`、`startDownload_idempotent` | 始める操作を 2 回続けても、1 回と同じ | なし |
| `AppState.enabled_single_flight` | 処理が動いている間は、その処理を始める操作は押せない | なし |
| `starts_only_by_request`、`starts_only_when_allowed`、`restore_starts_only_by_loadConfig` | 処理が始まるのは、始める操作かリトライのときだけ。交換が始まるのはコード待ちで認可コードがあるとき、検索は認証済みのとき、ダウンロードは認証済みで録画リストがあるときだけ。復元が始まるのは、未認証での資格情報が揃った設定の読込だけ | なし |
| `pending_drops_only_by_result`、`flags_cleared_only_by_result` | 動いている処理の数は、その処理の結果でない出来事では減らない。処理中の印が下りるのは、その処理の結果の出来事だけ | なし |
| `result_finishes_one`、`result_needs_pending` | 結果の出来事は、その処理をちょうど 1 つ終わらせる。結果の出来事が起こり得るのは、その処理が動いているときだけ | その出来事が起こり得る（`enabled`） |
| `authUrlGenerated_keeps_signedIn`、`authUrlGenerated_keeps_awaitingCode` | 認証済み・コード待ちのときに認証 URL が届いても、認証の状態は変わらない（生成中の印だけが下りる） | なし |
| `retry_without_session`、`finish_on_progress_without_session` | 未認証では、検索・ダウンロードのリトライでも、進捗の画面でのダウンロードの終了でも、録画リストの画面にならず、認証画面になる（リトライでは、検索もダウンロードも始まらない） | 未認証。リトライは、エラー画面が検索かダウンロードのリトライを持つとき。終了は、進捗の画面にいるとき |
| `control_follows_op`、`finish_leaves_log` | 一時停止・再開・キャンセルの後の制御状態は `Control.applyOp` のとおり。完了・キャンセルで終わるとログが残る | なし |
| `selection_needs_recordings` | 到達可能なすべての状態で、選択があるなら録画リストがある | なし |
| `error_screen_has_retry` | 到達可能なすべての状態で、エラー画面ならリトライの操作がある（「リトライ」は必ず押せる） | なし |
| `progress_screen_has_download_or_log` | 到達可能なすべての状態で、進捗の画面なら、ダウンロード中か、ログがある | なし |

`flat_flags_consistent` の 7 項目:

1. 一時停止中ならダウンロード中
2. キャンセル中ならダウンロード中
3. 一時停止中とキャンセル中は同時に成り立たない
4. ダウンロード中 ⇔ 制御のハンドルを持っている
5. ハンドルの制御状態は、一時停止・キャンセルのフラグと一致する
6. 認証中なら認証 URL がある
7. 検索中の表示なら、検索の処理が動いている

以前の実装で反例になっていた操作の列（「見つかった反例」の 6〜9 と、2 回押し）が、直した挙動になることも、定理にしてある（`orphanTrace_keeps_control`、`twoBatchesTrace_cannot_start_second`、`authOverlapTrace_stays_signedIn`、`emptyConfigTrace_hides_auth_tab`、`recordingsWithoutSessionTrace_goes_to_auth`、`recordingsWithoutSessionTrace2_goes_to_auth`、`doubleAuthUrlTrace_cannot_start_second`、`doubleExchangeTrace_cannot_start_second`）。同じ列は、表の先頭の 7 本（`AppTrace.fixedWalks`）にも入っている。

#### 設計どおりだが、注意が要る挙動

設計（`dstep`）のとおりで、直す対象にはしていない。利用者から見て不自然に感じられる可能性があるもの。

- 古い結果をはじく仕組みはない。サインアウトの後に届いた認可コードの交換の成功やセッションの復元で、また認証済みになる。サインアウトの後に届いた検索の結果は、録画リストに入る
- コード待ちの間に届いたセッションの復元は使わない（認証の状態は変わらない）
- 検索・ダウンロードのエラーでも、コード待ちが解ける（認証 URL と認可コードは残るので、エラー画面の後で認証をやり直せる）
- 録画リストと選択は、サインアウトしても残る
- エラー画面の「リトライ」は、資格情報や選択が今どうなっているかを見ない。認証 URL の生成のリトライは資格情報が空でも生成を始め、ダウンロードのリトライは選択が空でも始める（どちらも、サービスの側の結果に任せる）
- コード待ちの間に新しい認証 URL が届いた場合、モデルの上では状態は変わらない（モデルは URL の中身を持たない）。実装は、表示中の URL を届いたものに置き換える（認証サービスは、最後に生成したフローだけを待つため）

### F. ファイル名とパス（`Paths.lean`）

- 実装: `src/lib.rs` の `truncate_at_char_boundary`、`sanitize_filename`、`sanitize_component`、`file_path_parts`、`assemble_file_path`、`generate_file_path`、`generate_unique_file_paths`。`src/components/api.rs` の `RecordingFileType`（表示名・拡張子）と `RecordingFile::stable_id`
- モデル: `truncate`、`sanitize`、`sanitizeComponent`、`pathStem`、`pathExt`、`assemble`、`generateFilePath`、`generateUniqueFilePaths`。文字列は文字のリストで表し、バイト長は UTF-8 の長さ。制御文字と空白の分類は、Rust に合わせて明示的に定義する
- `sanitize` の手順は実装と同じ 8 つ: 制御文字を取り除く → 禁止文字を `_` にする → 連続する ASCII の空白をすべて 1 個に詰める → 先頭の空白を取り除く → 末尾の空白と `.` を取り除く → 200 バイトを超えるなら切り詰めて、末尾をもう一度取り除く → 空なら `unnamed` → 予約名なら先頭に `_` を付ける
- `generateUniqueFilePaths` の手順も実装と同じ。名前付けに使う情報は、各ファイルのキー（ステム, 拡張子, `stable_id`）だけ
  1. 基本パスが他と衝突しないファイルは基本パスに決め、そのパスを先に「使用済み」に入れる
  2. 衝突するファイルを、(キー, 入力の位置) の辞書式順に 1 つずつ処理する。`_<ID の先頭 8 文字>`（空なら `_dup`）を付けたパスが使用済みでなければ、それに決める
  3. 使用済みなら、連番（2 から）を付けたパスのうち、最初に使用済みでないものに決める
- 処理の順序: モデルは自前の挿入ソート（`sortBy`）、実装は `sort_by` で並べる。(キー, 入力の位置) は互いに異なり、順序は全順序（`entryLe_totalOrder`）なので、並べた結果は 1 通りに決まる。文字列の順序はコードポイントの辞書式順（`strLe`。Rust の `String` の順序と同じ）
- 仮定: 大文字化・小文字化は ASCII の範囲だけ（「確かめられないこと」を参照）
- 表と照合テスト: `sanitize_filename.tsv` ↔ `tests/lean_conformance.rs` の `sanitize_filename_matches_lean_model`、`unique_file_paths.tsv` ↔ 同じファイルの `generate_unique_file_paths_matches_lean_model`

| 定理 | 内容 | 仮定 |
|---|---|---|
| `truncate_prefix`、`truncate_byteLen_le`、`truncate_of_le` | 切り詰めの結果は入力の先頭部分で、`max_bytes` 以下。収まっていれば全体を返す | なし |
| `sanitize_ne_nil` | 結果は空でない | なし |
| `sanitize_byteLen_le` | 結果は 200 バイト以下 | なし |
| `sanitize_no_forbidden` | 結果は、置き換える対象の文字（`/ \ : * ? " < >` と縦棒）を含まない | なし |
| `sanitize_no_control` | 結果は制御文字を含まない | なし |
| `sanitize_noDoubleSpace` | 結果には、ASCII の空白が 2 つ続く箇所がない | なし |
| `sanitize_head` | 結果の先頭は空白（`char::is_whitespace`）でない | なし |
| `sanitize_last` | 結果の末尾は空白（`char::is_whitespace`）でも `.` でもない | なし |
| `sanitize_not_reserved` | 結果は Windows の予約名と一致しない（ASCII の大文字・小文字を区別しない）。入力の長さによらない | なし |
| `sanitize_idempotent` | 冪等: 結果をもう一度 `sanitize` に通しても変わらない | なし |
| `clean_sanitize`、`sanitize_of_clean` | 結果は、上の性質をまとめた述語 `Clean` を満たす。`Clean` を満たす文字列は `sanitize` で変わらない（冪等性はこの 2 つから従う） | なし |
| `generateUniqueFilePaths_length` | 返り値の長さは入力と同じ | なし |
| `generateUniqueFilePaths_nodup` | 返り値のパスは、ASCII の大文字・小文字を区別せずに比べて、互いに異なる | なし |
| `generateUniqueFilePaths_base` | 基本パスが他と衝突しないファイル（小文字化した基本パスが、入力の中に 1 つしかないファイル）は、基本パスのまま | なし |
| `generateUniqueFilePaths_perm` | どのファイルがどのパスになるかは、入力の順序によらない（入力を並べ替えても、(キー, パス) の対の集まりは変わらない） | なし。キーがまったく同じファイルどうしは区別できないので、その中での割り当ては入力の位置で決まる |
| `choose_not_mem` | 衝突したファイルに決めたパスは、使用済みのどれとも重ならない（連番のループは、必ず空きを見つけて止まる） | なし（連番の候補が互いに異なることは `tagged_numbered_inj` で証明済み） |

「見つかった反例」の 1〜3 は直した。反例の定理は削除し、上の `sanitize_not_reserved`（「入力が 200 バイト以下」という仮定を外した）・`sanitize_idempotent`・`generateUniqueFilePaths_base`・`generateUniqueFilePaths_perm` と、直す前の反例の入力での値を示す定理（`sanitize_exReserved`、`sanitize_three_spaces`、`exXYZ_paths`）に置き換えた。

### G. トークンの有効性と認証フロー（`Auth.lean`）

- 実装: `src/components/auth.rs` の `AuthToken::{is_valid, remaining_seconds}`、`AuthFlowState::is_valid`、`get_valid_token` の更新判定、`exchange_code_for_token` の state の扱い
- モデル: `isValid`、`remainingSeconds`、`flowValid`、`shouldRefresh`、`exchange`。時刻はミリ秒の整数で表し、現在時刻は引数で渡す（Rust は `Utc::now()` を読む）。トークンエンドポイントとの通信の成否は、引数で外から与える
- 表と照合テスト: `auth_time.tsv` ↔ `tests/lean_conformance.rs` の `auth_time_checks_match_lean_model`（`isValid`、`remainingSeconds`、`flowValid` だけ。`shouldRefresh` と `exchange` には表がない。実装の側の単体テストは、「確かめられないこと」の「表のないモデル」に挙げた）

| 定理 | 内容 | 仮定 |
|---|---|---|
| `remainingSeconds_nonneg` | 残り時間は 0 以上 | なし |
| `lt_of_remaining_pos` | 残り時間が正なら、期限内 | なし |
| `remaining_pos_iff` | 残り時間が正になるのは、期限内のとき、かつそのときに限る | なし |
| `valid_iff_remaining_pos` | 有効（空でないトークン）なのは、残り時間が正のとき、かつそのときに限る | なし |
| `shouldRefresh_iff` | 自動更新できるとき、更新を試みるのは、期限まで 299,000 ミリ秒以下のとき、かつそのときに限る | なし |
| `no_refresh_when_fresh` | 更新は試みない | 期限まで 5 分以上ある |
| `expired_needs_refresh` | 期限切れのトークンは無効で、更新の対象になる | なし |
| `mismatch_keeps_flows` | state が一致しない場合は、フローを消費しない（正しい URL でやり直せる） | なし |
| `failed_exchange_keeps_flows` | トークンの交換が失敗した場合は、フローを消費しない（同じフローでやり直せる） | なし |
| `flow_removed_iff` | 呼び出しの後にフローがなくなるのは、成功したとき、期限切れのとき、もともとなかったときに限る | なし |
| `exchange_ok_iff` | 成功するのは、フローがあり、期限内で、（state が渡されたなら）一致し、交換が成功したときだけ | なし |
| `retry_after_failed_exchange_succeeds` | 交換が失敗した後、同じフローでやり直すと成功する | やり直しの時点で、フローが期限内で、（state が渡されたなら）一致し、交換が成功する |

「見つかった反例」の 4・5 は直した。反例の定理は削除し、上の `valid_iff_remaining_pos`・`retry_after_failed_exchange_succeeds` などに置き換えた。

### H. 選択の解決とタスク ID（`Selection.lean`）

- 実装: `src/services.rs` の `Selection`（録画リストの画面での選択 1 件。会議全体か、会議の中の 1 ファイル）、`src/services_impl.rs` の `resolve_selected_files` と `task_id`（`format!("{index}:{}-{}", meeting.uuid, file.stable_id())`）
- モデル: `Sel`、`resolve`、`taskId`、`taskIds`。会議は、UUID と、ファイルの識別子の列で表す。手順は実装と同じ（会議の順・ファイルの順に見て、選ばれているものを集め、すでに出た (UUID, 識別子) を捨てる）
- 表と照合テスト: `selection_resolve.tsv` ↔ `src/services_impl.rs` の `resolve_selected_files_matches_lean_model`（対象の列と、タスク ID の列）

| 定理 | 内容 | 仮定 |
|---|---|---|
| `resolve_nodup` | 結果に同じ (UUID, 識別子) は 2 回現れない | なし |
| `resolve_exact` | ダウンロードの対象は、画面で選んだものとちょうど一致する（(UUID `u`, 識別子 `f`) が対象になるのは、`u` の会議にファイル `f` があり、選択のどれかがそれを意図しているとき、かつそのときに限る） | なし |
| `resolve_congr` | 対象は、選択の並び順や重複によらない（選択のリストが要素として同じなら、結果は順序を含めて同じ） | なし |
| `resolve_sublist` | 対象の順序は録画リストの順（全ファイルを会議の順・ファイルの順に並べた列の部分列） | なし |
| `resolve_all_meetings` | すべての会議を選べば、対象は全ファイル | リストに同じ (UUID, 識別子) が 2 回ない |
| `taskId_index_inj` | タスク ID が等しければ、通し番号も等しい（UUID や識別子の中身によらない） | なし |
| `taskIds_nodup` | 対象のファイルのタスク ID は互いに異なる（`add_download_task` の事前条件「task_id は一意」） | なし |

「見つかった反例」の 11 は直した。反例の定理は削除し、同じ入力で直った結果を示す定理（`ex_file_only`、`ex_meeting_only`、`ex_taskIds_differ`）に置き換えた。

## 照合用の表と照合テスト

表は `formal/vectors/` にある。各表の先頭の `#` で始まる行に、生成元と列の意味が書いてある。行数は、その行を除いたもの。

| 表 | 行数 | 入力の作り方 | 照合テスト |
|---|---|---|---|
| `fit_rect.tsv` | 9,591 | 1 軸 9 値の全組合せ（6,561 通り）、固定の種の擬似乱数、単体テストの代表的な入力 | `tests/lean_conformance.rs` の `fit_rect_matches_lean_model` |
| `control_ops.tsv` | 1,093 | pause / resume / cancel の、長さ 0〜6 の全列 | `tests/lean_conformance.rs` の `download_control_ops_match_lean_model` |
| `retry_backoff.tsv` | 688 | 基準の待機時間 16 通り（境界を含む）× 失敗回数 43 通り（0〜40 と u32 の上端付近） | `src/components/download.rs` の `retry_backoff_delay_matches_lean_model` |
| `monthly_chunks.tsv` | 2,719 | 年末年始とうるう日をまたぐ期間の毎日、月末・月初・2 月末の全組（1900・2000・2023・2024・2100 年）、1 年を超える範囲、`from > to` | `src/services_impl.rs` の `split_into_monthly_chunks_matches_lean_model` |
| `overall_fraction.tsv` | 3,365 | ファイル数 4 欄の全 625 組と、(受信, 総バイト) の 48 組の組合せ | `tests/lean_conformance.rs` の `overall_fraction_matches_lean_model` |
| `download_view.tsv` | 7,220 | 17 種類のイベントの、長さ 3 までの全列（5,220 通り）と、擬似乱数 2,000 列 | `src/gui/state.rs` の `download_view_apply_matches_lean_model` |
| `app_trace.tsv` | 17,033 | 起動直後から始まる出来事の列 242 本（16,791 歩と、各列の起動直後の 1 行）。先頭の 7 本は、以前の実装で反例になっていた操作の列（`AppTrace.fixedWalks`。直した挙動を通る）。続く 225 本は、7 つの場面ごとに列挙した状態から出る遷移をすべて 1 回以上通る。末尾の 10 本は、場面の範囲の外にある遷移を通るために手で足した列（`AppTrace.extraWalks`） | `tests/gui_tests/app_trace_tests.rs` の `app_trace_matches_model` |
| `sanitize_filename.tsv` | 18,241 | 短い文字列の全列挙、予約名とその変形、200 バイトの境界付近、直した性質が効く入力 38 件（3 個以上続く空白、末尾の `.` と Unicode の空白、切り詰めの後に予約名になるもの、先頭の空白と予約名）、擬似乱数（禁止文字・Unicode の空白と制御文字・アクセント付き文字を含む） | `tests/lean_conformance.rs` の `sanitize_filename_matches_lean_model` |
| `unique_file_paths.tsv` | 1,964 | 直す前の反例の入力の全順列、同じ基本パスになる組、大文字・小文字だけが違う組、ファイル種別と拡張子の全種類、`start_time` の変形（秒のない時刻など、`Z`・`+` の手前で切るかどうかで結果が変わるものを含む）、擬似乱数、ID を付けた名前が別のファイルの基本パスや別の名前と重なる 6 ファイルから選んだ 2〜4 件の全順列（510 件）、連番を振る順序が効く 4 ファイル（ステムの順と ID の順が逆になる組を含む）から選んだ 2〜4 件の全順列（60 件） | `tests/lean_conformance.rs` の `generate_unique_file_paths_matches_lean_model` |
| `auth_time.tsv` | 58 | 期限・作成時刻と現在時刻の差（境目から 500 ミリ秒離した値と、トークンの残り秒数が同じになる区間の右端・その 1 ミリ秒手前） | `tests/lean_conformance.rs` の `auth_time_checks_match_lean_model` |
| `selection_resolve.tsv` | 3,066 | 手で選んだ 66 件（直す前の反例の入力、選択の重複と順序だけが違う組、同じ会議が 2 回出るリスト、空の UUID・識別子、`-` を含む UUID と識別子、存在しない会議・ファイルを指す選択）と、擬似乱数 3,000 件。対象の列と、タスク ID の列を持つ | `src/services_impl.rs` の `resolve_selected_files_matches_lean_model` |

`tests/gui_tests/` のテストは `test-support` フィーチャが必要なので、`--all-features` を付けて実行する。

### 照合が効いていることの確認

表と照合テストが、モデルと実装の食い違いを実際に見つけられるかを、次の方法で確かめた（2026-12-15〜19。反例を直した後のモデルと表でやり直したもの）。

- モデルの定義を 1 か所だけわざと書き換えて表を作り直し、その表で照合テストを実行する。テストが失敗すれば「検出」。書き換えは 107 通り（A 4、B 4、C 3、D 5、E 54、F 22、G 9、H 6）。直した箇所を、直す前の挙動に戻す書き換えを含む。
- 結果: 表が変わった 93 通りは、すべて検出した。残りの 14 通りは次のとおり。
  - 表を作れない（8 通り。すべて E）: 書き換えたモデルでは、手で書いた出来事の列が起こり得なくなるので、`lake exe vectors` が表を書き出さずに失敗する（表を書き出すプログラムの自己検査）。実験では、この自己検査を外して表を作り、照合テストにかけた。8 通りとも検出した。
    - うち 6 通りは、実際のプロジェクトでは、その前に証明が通らなくなる（実験は証明を読み飛ばしている。同じ書き換えを当てて `lake build` が失敗することを確かめた）: `onError` がどの操作のエラーでもダウンロードを終わらせる（反例 6 の直す前の挙動）、`recordingsLoaded` で検索中の表示を解除しない、キャンセル中の制御状態を一時停止とする、録画リストのタブで進捗の画面へ切り替える、サインアウトでダウンロードを終わらせる、「認証完了」を押した時点で認証済みにする。
    - 残りの 2 通りは、証明は通り、自己検査と照合テストだけが見つける: `onError` でコード待ちを解かない、「設定に戻る」で認証画面へ切り替える。
  - 表が変わらない（6 通り）:
    - 表のない定義（5 通り。G）: `Auth.exchange` の 3 つの枝（交換の失敗・state の不一致でフローを取り除く、期限切れのフローを残す）と、`Auth.shouldRefresh` の境目（余裕を 301 秒にする、ちょうど 300 秒でも更新する）。「確かめられないこと」の「表のないモデル」に書いたとおり、モデルと実装を比べるテストがない。`Control.runTask`・`Control.sendWithRetry` も同じだが、書き換えの一覧には入れていない。
    - `enabled` の `.retry` から「リトライの操作がある」を外す（1 通り。E）。到達可能な状態では結果が変わらない（`AppDesign.error_screen_has_retry` で証明）。
- 最初の実行では、F の 2 通り（時刻の `+` 以降を取り除かない、連番を振る順序のキーを変える）でも表が変わらなかった。表の入力が足りなかったので、`unique_file_paths.tsv` に入力を足した（時刻の変形 3 件と、連番を振る順序が効く 4 ファイルの全順列 60 件）。上の数は、足した後の状態で 107 通りをやり直した結果。
- 前回（反例を直す前）に表が変わらなかった「`Auth.isValid` の `<` を `≤` にする」は、`auth_time.tsv` に境目の値を足したので、今回は検出する。

この実験の道具（書き換えの一覧と、実行するスクリプト）は、リポジトリに入れていない。

## 公理の監査

- `ZvmSpec/Audit.lean` は、`ZvmSpec` のモジュールで宣言されたすべての定数（定義、定理、自動生成された補助の定数、private なものを含む）について、依存している公理が Lean の標準の 3 つ（`propext`、`Classical.choice`、`Quot.sound`）だけであることを確かめる。1 つでも外れていれば、ビルドが失敗する。
- 対象の数（モジュール、定数、そのうちの定理。自動生成されたものを含む）は、実行すると出力される。
- これで分かること: 証明が未完成のまま残っていない、コンパイラの計算結果を信頼する証明を使っていない、独自の公理を足していない。
- あわせて確かめていること: `ZvmSpec/` の `.lean` がすべてルート（`ZvmSpec.lean`）から import されていること（import されていないファイルは監査の対象から外れるため）。対象が少なすぎないこと（モジュールが 11 個未満、または定理が 300 個未満なら失敗）。
- 注意: Lake は変更のないファイルを作り直さない。ファイルを足しただけでは `lake build` は監査をやり直さないので、`lake env lean ZvmSpec/Audit.lean` でじかに実行する（CI は毎回これを実行する）。
- `Vectors.lean` は対象外。CI では、`Vectors.lean` を含むすべての `.lean` と `lakefile.toml` に、禁止語がないことも検査している（文字列の一致で調べるので、コメントの中の語でも失敗する）。
  - `sorry`、`native_decide`、`axiom`、`unsafe`、`partial`
  - `implemented_by`、`extern`: 公理を足さずに、表を作る実行ファイルの計算だけを、証明した定義とは別のものに差し替えられる（監査では見つからない）
  - `skipKernelTC`: カーネルによる証明の検査を飛ばすオプション（監査では見つからない）

## 見つかった反例

実装が満たしていなかった性質の一覧。11 件すべてを直した（2026-12-15）。

- 「内容」の欄: 直す前の挙動と、直し方
- 「Lean の定理」の欄: 直した後に成り立つ性質の定理。直す前の反例の定理（`Findings.lean` など）は、成り立たなくなるので削除した（Git の履歴にある）
- 「Rust の回帰テスト」の欄: 直す前の反例の入力で、直した後の挙動を確かめるテスト（`fixed_*`）

| # | 内容 | Lean の定理 | Rust の回帰テスト |
|---|---|---|---|
| 1 | `sanitize_filename` が、Windows の予約名を返すことがある（200 バイトを超える入力。切り詰めと末尾の `.` の除去の後は、予約名を確認し直さない）。直し方: 予約名の確認を、切り詰めの後（最後）に行う。比較は ASCII の大文字・小文字を無視する（`eq_ignore_ascii_case`） | `Paths.sanitize_not_reserved`（仮定なし）、`Paths.sanitize_exReserved` | `tests/lean_findings.rs` の `fixed_sanitize_reserved_name_after_truncation` |
| 2 | `sanitize_filename` は冪等でない（連続する空白が 3 つ以上あると、1 回では詰め切れない。例: `"a   b"`。末尾が全角空白と `.` の入力でも、同じことが起きた）。直し方: 連続する ASCII の空白をすべて 1 個に詰め、末尾の「空白または `.`」をまとめて取り除く | `Paths.sanitize_idempotent`、`Paths.sanitize_three_spaces` | `tests/lean_findings.rs` の `fixed_sanitize_idempotent`。`tests/property_tests_extended.rs` の冪等性のプロパティも、結果をもう一度通す形に直した |
| 3 | `generate_unique_file_paths` の結果は入力の順序に依存する。基本パスが他と衝突しないファイルにも、連番が付くことがある（doc コメントの事後条件と食い違う）。直し方: 衝突しないファイルの基本パスを先に使用済みに入れ、衝突するファイルを入力順ではなく (ステム, 拡張子, `stable_id`, 入力の位置) の順に処理する | `Paths.generateUniqueFilePaths_base`、`Paths.generateUniqueFilePaths_perm`、`Paths.generateUniqueFilePaths_nodup`、`Paths.exXYZ_paths` | `tests/lean_findings.rs` の `fixed_unique_paths_order_independent` |
| 4 | 有効なトークンなのに `remaining_seconds() == 0`（期限まで 1 秒未満のとき）。直し方: 残り秒数を切り上げる（期限内なら 1 以上） | `Auth.valid_iff_remaining_pos`、`Auth.remaining_pos_iff` | `tests/lean_findings.rs` の `fixed_valid_token_has_positive_remaining` |
| 5 | トークンの交換が失敗した後、同じフローでやり直すと、正しいコードを入れても必ず失敗する（フローが消費されている）。直し方: フローを取り除くのは、成功したときと期限切れのときだけにする | `Auth.retry_after_failed_exchange_succeeds`、`Auth.failed_exchange_keeps_flows`、`Auth.flow_removed_iff` | `tests/lean_findings.rs` の `fixed_retry_after_failed_exchange_succeeds_component`、`fixed_retry_after_failed_exchange_succeeds_service`。期限切れのフローが取り除かれることは `src/components/auth.rs` の `test_exchange_removes_expired_flow` |
| 6 | ダウンロード中に別の操作（検索など）のエラーが届くと、ダウンロードは終わっていないのに「ダウンロード中でない」状態になり、キャンセルできなかった。その後、2 つ目のダウンロードを始められた。直し方: エラーを、どの操作のエラーかで扱い分ける（`handle_error`）。ダウンロードを終わらせるのは、ダウンロードのエラーだけ。ダウンロードの状態は `DownloadPhase` で持つ（ダウンロード中なら、制御のハンドルを必ず持つ） | `AppDesign.other_errors_keep_download`、`AppDesign.flat_noOrphan`、`AppDesign.flat_singleBatch`、`AppDesign.orphanTrace_keeps_control`、`AppDesign.twoBatchesTrace_cannot_start_second` | `tests/lean_findings.rs` の `fixed_error_during_download_keeps_batch` |
| 7 | 認証済みなのに認証中になった（セッションの復元の後に、認証 URL が届く）。直し方: 認証済みのときに届いた認証 URL は使わない。認証の状態は `View` の枝で持つ（認証中かつ認証済み、は書けない） | `AppDesign.authUrlGenerated_keeps_signedIn`、`AppDesign.flat_authExclusive`、`AppDesign.authOverlapTrace_stays_signedIn` | `tests/lean_findings.rs` の `fixed_auth_url_after_session_restored_keeps_signed_in` |
| 8 | Client Secret が空の設定を読み込むと、資格情報が揃っていないのに「設定を読み込み済み」のフラグが真になり、「認証」タブが出た。直し方: このフラグをなくし、「認証」タブは、Client ID と Client Secret がともに空でないときだけ出す（読込でも編集でも同じ条件） | `AppDesign.flat_authTab_iff_credsFilled`、`AppDesign.emptyConfigTrace_hides_auth_tab` | `src/gui/config_io.rs` の `fixed_auth_tab_needs_credentials_after_load` |
| 9 | 認証していないのに、リトライ（または、進捗の画面でのダウンロードの終了）で録画リストの画面になった。直し方: 録画リストの画面は、認証済みの枝（`SignedInScreen`）にしか置かない。録画リストの画面へ行く遷移は、認証済みでなければ認証画面にする（`View::show_recordings_or_auth`） | `AppDesign.flat_recordingsNeedsSession`、`AppDesign.retry_without_session`、`AppDesign.finish_on_progress_without_session`、`AppDesign.recordingsWithoutSessionTrace_goes_to_auth`、`AppDesign.recordingsWithoutSessionTrace2_goes_to_auth` | `tests/lean_findings.rs` の `fixed_retry_fetch_without_session_shows_auth` |
| 10 | 設定値の前提の欠落: (a) `requests_per_second = 0` でパニックする、(b) `concurrent_downloads = 0` でワーカーが 0 になり、何も処理されない。どちらも、設定の作り方の上では到達しなかった。直し方: `requests_per_second`・`burst_size` を `NonZeroU32`、`concurrent_downloads` を `NonZeroUsize` にする（0 を値として作れない） | なし（コードを読んで見つけたもの） | なし（0 を入れる再現テスト 2 件は、コンパイルできなくなるので削除した） |
| 11 | 選択キー `UUID-識別子` があいまい。会議の UUID に `-` が含まれると、選んでいない会議のファイルが対象に入り、タスク ID も衝突する。Zoom の UUID が `-` を含まないかどうかは未確認。直し方: 選択を型（`Selection`）で持ち、録画リストの順に走査して選ばれているものを残す。タスク ID に通し番号を含める | `Selection.resolve_exact`、`Selection.taskIds_nodup`（どちらも仮定なし）、`Selection.ex_file_only`、`Selection.ex_meeting_only`、`Selection.ex_taskIds_differ` | `src/services_impl.rs` の `fixed_selection_key_unambiguous` |

このほかに、「認証開始」と「認証完了」は、結果が届くまで何度でも押せて、認証 URL の生成（認可コードの交換）が同時に 2 つ動いた。これも直した。

- 直し方: 処理中の印（`auth_url_requested`・`exchanging`）を持ち、印が立っている間はボタンを押せない表示にして、関数の入口でも無視する。検索（`is_searching`）も、関数の入口で同じ確認をする
- Lean の定理: `AppState.enabled_single_flight`、`AppDesign.startAuth_noop_while_requested`、`AppDesign.completeAuth_noop_while_exchanging`、`AppDesign.search_noop_while_searching`、`AppDesign.doubleAuthUrlTrace_cannot_start_second`、`AppDesign.doubleExchangeTrace_cannot_start_second`
- Rust のテスト: `tests/gui_tests/app_trace_tests.rs` の `app_trace_reads_buttons_disabled_while_in_flight`（ボタンの表示）、`src/gui/actions.rs` の `test_auth_operations_are_single_flight_at_entry`・`test_search_is_single_flight_at_entry`（関数の入口）

6〜9 と 2 回押しの操作の列は、`app_trace.tsv` の先頭の 7 本（`AppTrace.fixedWalks`）に入っていて、照合テストが実物のボタンのクリックで再生している。

## モデルや実装を変えたとき

1. モデルが写している Rust の関数（対応表の「実装」）を変えたら、モデルも合わせて変える。E（GUI の状態機械）は、モデルが仕様なので、先にモデル（`dstep`・`enabled`）を変え、実装をそれに合わせる。
2. `cd formal && lake build --wfail` で証明が通ることを確かめ、`lake env lean ZvmSpec/Audit.lean` で監査をやり直す。
3. `lake exe vectors` で表を作り直し、`cargo test --all-features` で照合する。作り直した表はコミットする（CI が、作り直した表とコミット済みの表の差を検査する）。表は手で編集しない。

判断の基準:

- 証明が通らないとき: `sorry` は残さない。定理に仮定を足して弱めるか、反例を探す。弱めたら、対応表の「仮定」に書く。
- 照合テストが失敗したとき（A〜D、F〜H）: モデルは実装を写すものなので、まずモデルの誤りとして調べて直す。実装が doc コメントの契約に反している場合は、モデルは実装どおりにし、契約のほうを反例として記録して、再現テスト（`finding_*_reproduces`）を足す。
- 照合テストが失敗したとき（E）: モデルが仕様なので、まず実装の誤りとして調べて直す。モデルのほうが不自然だと分かった場合は、モデルを変えて、定理と表を作り直す。
- 反例の挙動を直したとき: 再現テストを「期待する挙動」の assert に書き換えて名前を `fixed_*` にし、モデルも直す。反例の定理は成り立たなくなるので、成り立つ性質の証明に置き換える。
- `lake exe vectors` が「歩行 N に、起こり得ない出来事が含まれています」で止まったとき: 手で書いた出来事の列が、変えた後のモデルでは起こり得なくなっている（番号が 0〜6 なら `AppTrace.fixedWalks`、末尾の 10 本なら `AppTrace.extraWalks`）。モデルの変更が意図どおりなら、その列を直す。

## CI

`.github/workflows/ci.yml` の `lean` ジョブが、`lake build --wfail`、公理の監査、禁止語の検査、表の作り直しとコミット済みの表との比較を実行する。Rust 側の照合テストと回帰テストは、`windows` ジョブの `cargo test --locked --all-features` に含まれる。
