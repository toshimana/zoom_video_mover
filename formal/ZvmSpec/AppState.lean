/-
E-1. GUI の状態機械: 観測する項目、出来事、出来事が起こり得る条件

位置づけ:
- GUI の状態機械のモデルは、`AppDesign.lean` の `DSys`（状態）と `dstep`（遷移）。
  Rust の `ZoomDownloaderApp` は、`AppDesign.DApp` と同じ形の和型で状態を持つ。
- このファイルは、その状態を外から読むときの項目（`App`・`Env`）、出来事（`Event`）、
  出来事が起こり得る条件（`enabled`）を定義する。設計の状態は、`AppDesign.flat` でここの項目に写す。
- Rust の照合テスト（`tests/gui_tests/app_trace_tests.rs`）は、出来事を 1 つ適用するたびに、次の 3 つを
  表（`AppTrace.lean` が作る `vectors/app_trace.tsv`）と比べる。
  - `App`: アプリのテスト用アクセサで読む値
  - `Env`: バックグラウンドで動いていて、まだ結果のメッセージが処理されていない処理の数
  - `enabled`: 描画したフレームで、押せる操作の集合

対象（Rust）:
- `src/gui/mod.rs` の `ZoomDownloaderApp`（状態）と `render_tabs`（タブの表示の条件）
- `src/gui/screens/*.rs` のボタンの表示・有効の条件
- `src/gui/state.rs` の `apply_message` が受け取る `AppMessage`（`Event` のうち、処理の結果）
- `src/gui/actions.rs` と `src/gui/config_io.rs` の各操作（`Event` のうち、利用者の操作）

モデル化の方針:
- 文字列や一覧は「空か、そうでないか」だけを残す。ステータス行とログの内容は対象外。
- 利用者の操作は、その操作のボタンが画面に表示されていて押せるときだけ起きる。
  処理の結果（メッセージ）は、対応する処理が動いているときだけ届く。
- `enabled` は、観測（`Sys`）だけから決まる。Rust の画面は、この条件に合わせて作る。
-/

import ZvmSpec.Control

namespace ZvmSpec.AppState

open ZvmSpec.Control (ControlState)

/-- Rust の `AppScreen` -/
inductive Screen where
  | config
  | auth
  | recordings
  | progress
  | error
deriving DecidableEq, Repr

/-- Rust の `RetryAction`。エラーがどの操作のものかも、これで表す -/
inductive Retry where
  | generateAuthUrl
  | exchangeToken
  | fetchRecordings
  | download
deriving DecidableEq, Repr

/-- アプリの状態のうち、外から読む項目（表の列と同じ順） -/
structure App where
  /-- 表示中の画面 -/
  screen : Screen
  /-- Client ID と Client Secret がともに空でない -/
  credsFilled : Bool
  /-- 認可コードの欄が空でない（コード待ちでなければ偽） -/
  hasAuthCode : Bool
  /-- 認証 URL を表示して、認可コードの入力を待っている（認証 URL を持つのは、このときだけ） -/
  isAuthenticating : Bool
  /-- ダウンロード中 -/
  isDownloading : Bool
  /-- 検索中 -/
  isSearching : Bool
  /-- 一時停止中 -/
  isPaused : Bool
  /-- キャンセルを頼んで、終わるのを待っている -/
  isCancelling : Bool
  /-- ダウンロードの制御のハンドルが指す制御状態（ハンドルを持っていなければ `none`） -/
  control : Option ControlState
  /-- 認証済み -/
  authSession : Bool
  /-- 認証 URL の生成が動いている -/
  authUrlRequested : Bool
  /-- 認可コードの交換が動いている -/
  exchanging : Bool
  /-- 録画リストがある -/
  recordings : Bool
  /-- 録画を 1 件以上選んでいる -/
  hasSelection : Bool
  /-- ダウンロードのログが空でない -/
  hasDownloadLog : Bool
  /-- エラー画面の「リトライ」でやり直す操作（エラー画面でなければ `none`） -/
  errorRetry : Option Retry
deriving DecidableEq, Repr

/-- バックグラウンドの処理。動いていて、結果のメッセージがまだ処理されていないものの数 -/
structure Env where
  /-- 認証 URL の生成 -/
  pendingAuthUrl : Nat
  /-- 認可コードの交換 -/
  pendingExchange : Nat
  /-- 録画の検索 -/
  pendingSearch : Nat
  /-- 保存済みセッションの復元 -/
  pendingRestore : Nat
  /-- ダウンロードのバッチ -/
  pendingDownload : Nat
deriving DecidableEq, Repr

/-- 観測の全体 -/
structure Sys where
  app : App
  env : Env
deriving DecidableEq, Repr

/-- フラグから決まる、ハンドルの制御状態 -/
def expectedControl (a : App) : ControlState :=
  if a.isCancelling then .cancelled else if a.isPaused then .paused else .running

/-- 出来事: 利用者の操作と、メッセージの到着 -/
inductive Event where
  /-- タブのクリック -/
  | clickTab (target : Screen)
  /-- Client ID / Secret の欄の編集。`filled` は編集後に両方が空でないか -/
  | editCredentials (filled : Bool)
  /-- 「設定を読込」が成功した。`filled` は読み込んだ ID と Secret がともに空でないか -/
  | loadConfig (filled : Bool)
  /-- 「認証開始」（未認証の画面）と「URL を再生成」（コード待ちの画面）。どちらも認証 URL の生成を始める -/
  | startAuth
  /-- 認可コードの欄の編集 -/
  | editAuthCode (nonEmpty : Bool)
  /-- 「認証完了」 -/
  | completeAuth
  /-- 「Reset Authentication」 -/
  | signOut
  /-- 「検索実行」。`datesOk` は日付の検証に通るか -/
  | search (datesOk : Bool)
  /-- 録画の選択の変更 -/
  | setSelection (nonEmpty : Bool)
  /-- 「ダウンロード」 -/
  | startDownload
  | pause
  | resume
  | cancel
  /-- エラー画面の「リトライ」。`datesOk` は検索をやり直す場合の日付の検証 -/
  | retry (datesOk : Bool)
  /-- エラー画面の「設定に戻る」 -/
  | backToConfig
  /-- `AuthUrlGenerated` -/
  | authUrlGenerated
  /-- `Error`（認証 URL の生成から） -/
  | authUrlFailed
  /-- `AuthComplete` -/
  | authComplete
  /-- `Error`（認可コードの交換から） -/
  | exchangeFailed
  /-- `SessionRestored` -/
  | sessionRestored
  /-- 復元の処理が、何も送らずに終わった -/
  | restoreNothing
  /-- `RecordingsLoaded` -/
  | recordingsLoaded
  /-- `Error`（検索から） -/
  | searchFailed
  /-- `DownloadProgress`（ログに 1 行足すもの） -/
  | downloadProgress
  /-- `DownloadComplete` -/
  | downloadComplete
  /-- `DownloadCancelled` -/
  | downloadCancelled
  /-- `Error`（ダウンロードから） -/
  | downloadFailed
deriving DecidableEq, Repr

/--
その出来事が起こり得るか。
利用者の操作は、ボタン（または入力欄）が表示されていて押せること。処理の結果は、対応する処理が動いていること。
-/
def enabled (s : Sys) : Event → Bool
  | .clickTab .config => true
  -- 「認証」タブは、資格情報が揃っているときだけ出る
  | .clickTab .auth => s.app.credsFilled
  | .clickTab .recordings => s.app.authSession
  | .clickTab .progress => s.app.isDownloading || s.app.hasDownloadLog
  -- エラー画面のタブはない
  | .clickTab .error => false
  | .editCredentials _ => s.app.screen == .config
  | .loadConfig _ => s.app.screen == .config
  -- 認証済みでなければ押せる（未認証なら「認証開始」、コード待ちなら「URL を再生成」）。
  -- 認証 URL の生成中は、押せない表示にする
  | .startAuth => s.app.screen == .auth && !s.app.authSession && !s.app.authUrlRequested
  | .editAuthCode _ => s.app.screen == .auth && s.app.isAuthenticating
  -- 認可コードの交換中は、「認証完了」を押せない表示にする
  | .completeAuth =>
    s.app.screen == .auth && s.app.isAuthenticating && s.app.hasAuthCode && !s.app.exchanging
  | .signOut => s.app.screen == .auth && s.app.authSession
  | .search _ => s.app.screen == .recordings && !s.app.isSearching
  | .setSelection _ => s.app.screen == .recordings && s.app.recordings
  -- 「ダウンロード」の行は録画リストがあるときだけ描かれ、選択が空でなく、ダウンロード中でなければ押せる
  | .startDownload =>
    s.app.screen == .recordings && s.app.recordings && s.app.hasSelection && !s.app.isDownloading
  | .pause =>
    s.app.screen == .progress && s.app.isDownloading && !s.app.isCancelling && !s.app.isPaused
  | .resume =>
    s.app.screen == .progress && s.app.isDownloading && !s.app.isCancelling && s.app.isPaused
  | .cancel => s.app.screen == .progress && s.app.isDownloading && !s.app.isCancelling
  | .retry _ => s.app.screen == .error && s.app.errorRetry.isSome
  | .backToConfig => s.app.screen == .error
  | .authUrlGenerated => s.app.authUrlRequested
  | .authUrlFailed => s.app.authUrlRequested
  | .authComplete => s.app.exchanging
  | .exchangeFailed => s.app.exchanging
  | .sessionRestored => 0 < s.env.pendingRestore
  | .restoreNothing => 0 < s.env.pendingRestore
  | .recordingsLoaded => s.app.isSearching
  | .searchFailed => s.app.isSearching
  | .downloadProgress => s.app.isDownloading
  | .downloadComplete => s.app.isDownloading
  -- キャンセルとして終わるのは、制御状態が Cancelled のときだけ
  | .downloadCancelled => s.app.control == some .cancelled
  | .downloadFailed => s.app.isDownloading

/-- 「設定」タブは、どの状態でも押せる（表の「押せる操作」の列は、空にならない） -/
theorem enabled_clickTab_config (s : Sys) : enabled s (.clickTab .config) = true := rfl

/--
引数つきの操作が起こり得るかどうかは、引数によらない
（表の「押せる操作」の列は、操作の名前だけを並べる。`AppTrace.userActions`）。
-/
theorem enabled_ignores_args (s : Sys) (b : Bool) :
    enabled s (.editCredentials b) = enabled s (.editCredentials true) ∧
    enabled s (.loadConfig b) = enabled s (.loadConfig true) ∧
    enabled s (.editAuthCode b) = enabled s (.editAuthCode true) ∧
    enabled s (.search b) = enabled s (.search true) ∧
    enabled s (.setSelection b) = enabled s (.setSelection true) ∧
    enabled s (.retry b) = enabled s (.retry true) :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

/--
処理が動いている間は、同じ処理を始める操作は押せない（同時に 1 つまで、の画面の側）。
関数の入口でも同じことを確かめる（`AppDesign.lean` の「2 回続けても、1 回と同じ」）。
-/
theorem enabled_single_flight (s : Sys) :
    (s.app.authUrlRequested = true → enabled s .startAuth = false) ∧
    (s.app.exchanging = true → enabled s .completeAuth = false) ∧
    (s.app.isSearching = true → ∀ datesOk, enabled s (.search datesOk) = false) ∧
    (s.app.isDownloading = true → enabled s .startDownload = false) := by
  refine ⟨?_, ?_, ?_, ?_⟩ <;> intro h <;> simp [enabled, h]

/-! ## バックグラウンドの処理と、その結果の出来事 -/

/-- バックグラウンドの処理の種類（`Env` の項目と 1 対 1） -/
inductive Job where
  | authUrl
  | exchange
  | search
  | restore
  | download
deriving DecidableEq, Repr

/-- その種類の処理のうち、動いているものの数 -/
def Env.pending (e : Env) : Job → Nat
  | .authUrl => e.pendingAuthUrl
  | .exchange => e.pendingExchange
  | .search => e.pendingSearch
  | .restore => e.pendingRestore
  | .download => e.pendingDownload

/--
その出来事が、どの処理の結果か（処理の結果でなければ `none`）。
`downloadProgress` はダウンロードの途中で届くもので、ダウンロードを終わらせない。
-/
def Event.finishes : Event → Option Job
  | .authUrlGenerated => some .authUrl
  | .authUrlFailed => some .authUrl
  | .authComplete => some .exchange
  | .exchangeFailed => some .exchange
  | .sessionRestored => some .restore
  | .restoreNothing => some .restore
  | .recordingsLoaded => some .search
  | .searchFailed => some .search
  | .downloadComplete => some .download
  | .downloadCancelled => some .download
  | .downloadFailed => some .download
  | _ => none

end ZvmSpec.AppState
