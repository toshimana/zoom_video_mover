/-
E-1. GUI の状態機械（現状モデル）

対象（Rust）:
- `src/gui/mod.rs` の `ZoomDownloaderApp`（フィールド）と `render_tabs`
- `src/gui/state.rs` の `apply_message` / `finish_download` / `on_credentials_edited`
- `src/gui/actions.rs` の `pause_download` / `resume_download` / `cancel_download` /
  `retry_last_operation` / `fetch_recordings` / `start_authentication` / `restore_session` /
  `sign_out` / `complete_authentication` / `start_download`
- `src/gui/config_io.rs` の `load_config_from`
- `src/gui/screens/*.rs` のボタンの表示・有効の条件

モデル化の方針:
- `App` は `ZoomDownloaderApp` の抽象。文字列や一覧は「空か、そうでないか」だけを残す。
  ステータス行とログの内容は対象外。
- `Env` は実装にない補助の状態（ゴースト）。バックグラウンドで動いていて、まだ結果のメッセージが
  処理されていない処理の数を数える。メッセージは、対応する処理が動いているときだけ届く。
- `download_control` は、保持しているハンドルが指す共有の制御状態（`ControlState`）で表す。
  アプリがハンドルを手放したのに終わっていないダウンロードのバッチは `Env.orphans` で数える。
- 利用者の操作は、その操作のボタンが画面に表示されていて押せるときだけ起きる（`enabled`）。
- 遷移 `step` は、関数の中の条件分岐（ガード）も含めて実装どおりに写す。
-/

import ZvmSpec.Control

namespace ZvmSpec.AppState

open ZvmSpec.Control (ControlState Op applyOp)

/-- Rust の `AppScreen` -/
inductive Screen where
  | config
  | auth
  | recordings
  | progress
  | error
deriving DecidableEq, Repr

/-- Rust の `RetryAction` -/
inductive Retry where
  | generateAuthUrl
  | exchangeToken
  | fetchRecordings
  | download
deriving DecidableEq, Repr

/-- `ZoomDownloaderApp` の抽象 -/
structure App where
  /-- `current_screen` -/
  screen : Screen
  /-- `client_id` と `client_secret` がともに空でない -/
  credsFilled : Bool
  /-- `config_loaded` -/
  configLoaded : Bool
  /-- `auth_url.is_some()` -/
  authUrl : Bool
  /-- `!auth_code.is_empty()` -/
  hasAuthCode : Bool
  /-- `is_authenticating` -/
  isAuthenticating : Bool
  /-- `is_downloading` -/
  isDownloading : Bool
  /-- `is_searching` -/
  isSearching : Bool
  /-- `is_download_paused` -/
  isPaused : Bool
  /-- `is_cancelling` -/
  isCancelling : Bool
  /-- `download_control`（保持しているハンドルが指す制御状態） -/
  control : Option ControlState
  /-- `auth_session.is_some()` -/
  authSession : Bool
  /-- `recordings.is_some()` -/
  recordings : Bool
  /-- `!selected_recordings.is_empty()` -/
  hasSelection : Bool
  /-- `!download_log.is_empty()` -/
  hasDownloadLog : Bool
  /-- `error_retry` -/
  errorRetry : Option Retry
  /-- `!error_message.is_empty()` -/
  hasErrorMessage : Bool
deriving DecidableEq, Repr

/-- バックグラウンドの処理（ゴースト）。結果のメッセージがまだ処理されていない処理の数 -/
structure Env where
  /-- 認証 URL の生成 -/
  pendingAuthUrl : Nat
  /-- 認可コードの交換 -/
  pendingExchange : Nat
  /-- 録画の検索 -/
  pendingSearch : Nat
  /-- 保存済みセッションの復元 -/
  pendingRestore : Nat
  /-- アプリがハンドルを持っていない、終わっていないダウンロードのバッチ -/
  orphans : Nat
deriving DecidableEq, Repr

/-- システム全体の状態 -/
structure Sys where
  app : App
  env : Env
deriving DecidableEq, Repr

/-- 起動直後（`new_with_services`） -/
def App.init : App where
  screen := .config
  credsFilled := false
  configLoaded := false
  authUrl := false
  hasAuthCode := false
  isAuthenticating := false
  isDownloading := false
  isSearching := false
  isPaused := false
  isCancelling := false
  control := none
  authSession := false
  recordings := false
  hasSelection := false
  hasDownloadLog := false
  errorRetry := none
  hasErrorMessage := false

def Env.init : Env where
  pendingAuthUrl := 0
  pendingExchange := 0
  pendingSearch := 0
  pendingRestore := 0
  orphans := 0

def Sys.init : Sys := { app := App.init, env := Env.init }

/-- 終わっていないダウンロードのバッチの数 -/
abbrev Sys.inFlight (s : Sys) : Nat := (if s.app.control.isSome then 1 else 0) + s.env.orphans

/-- 出来事: 利用者の操作と、メッセージの到着 -/
inductive Event where
  /-- タブのクリック -/
  | clickTab (target : Screen)
  /-- Client ID / Secret の欄の編集。`filled` は編集後に両方が空でないか -/
  | editCredentials (filled : Bool)
  /-- 「設定を読込」が成功した。`filled` は読み込んだ ID と Secret がともに空でないか -/
  | loadConfig (filled : Bool)
  /-- 「認証開始」 -/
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
  /-- `DownloadComplete`。`fromCurrent` はアプリがハンドルを持つバッチからか -/
  | downloadComplete (fromCurrent : Bool)
  /-- `DownloadCancelled` -/
  | downloadCancelled (fromCurrent : Bool)
  /-- `Error`（ダウンロードから） -/
  | downloadFailed (fromCurrent : Bool)
deriving DecidableEq, Repr

/-- その出来事が起こり得るか（ボタンが表示されていて押せる／対応する処理が動いている） -/
def enabled (s : Sys) : Event → Bool
  | .clickTab .config => true
  | .clickTab .auth => s.app.configLoaded
  | .clickTab .recordings => s.app.authSession
  | .clickTab .progress => s.app.isDownloading || s.app.hasDownloadLog
  | .clickTab .error => false
  | .editCredentials _ => s.app.screen == .config
  | .loadConfig _ => s.app.screen == .config
  | .startAuth => s.app.screen == .auth && !s.app.authSession && !s.app.isAuthenticating
  | .editAuthCode _ =>
    s.app.screen == .auth && !s.app.authSession && s.app.isAuthenticating && s.app.authUrl
  | .completeAuth =>
    s.app.screen == .auth && !s.app.authSession && s.app.isAuthenticating && s.app.authUrl &&
      s.app.hasAuthCode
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
  | .authUrlGenerated => 0 < s.env.pendingAuthUrl
  | .authUrlFailed => 0 < s.env.pendingAuthUrl
  | .authComplete => 0 < s.env.pendingExchange
  | .exchangeFailed => 0 < s.env.pendingExchange
  | .sessionRestored => 0 < s.env.pendingRestore
  | .restoreNothing => 0 < s.env.pendingRestore
  | .recordingsLoaded => 0 < s.env.pendingSearch
  | .searchFailed => 0 < s.env.pendingSearch
  | .downloadProgress => s.app.control.isSome || 0 < s.env.orphans
  | .downloadComplete true => s.app.control.isSome
  | .downloadComplete false => 0 < s.env.orphans
  -- キャンセルとして終わるのは、制御状態が Cancelled のときだけ
  | .downloadCancelled true => s.app.control == some .cancelled
  | .downloadCancelled false => 0 < s.env.orphans
  | .downloadFailed true => s.app.control.isSome
  | .downloadFailed false => 0 < s.env.orphans

/-! ## 実装の関数を写した部品 -/

/-- `finish_download` -/
def App.finishDownload (a : App) : App :=
  { a with
    isDownloading := false
    isPaused := false
    isCancelling := false
    control := none
    screen := if a.screen = .progress then .recordings else a.screen }

/-- `apply_message` の `AppMessage::Error` の枝 -/
def App.onError (a : App) (retry : Retry) : App :=
  let a1 := { a with isAuthenticating := false }
  let a2 := if a1.isDownloading then a1.finishDownload else a1
  { a2 with
    isSearching := false
    errorRetry := some retry
    hasErrorMessage := true
    screen := .error }

/-- `Error` の処理で、アプリがハンドルを手放すか -/
def App.errorDropsHandle (a : App) : Bool := a.isDownloading && a.control.isSome

/-- `start_authentication`（状態は変えず、処理を 1 つ起動する） -/
def startAuthentication (s : Sys) : Sys :=
  { s with env := { s.env with pendingAuthUrl := s.env.pendingAuthUrl + 1 } }

/-- `complete_authentication` -/
def completeAuthentication (s : Sys) : Sys :=
  { s with env := { s.env with pendingExchange := s.env.pendingExchange + 1 } }

/-- `restore_session` -/
def restoreSession (s : Sys) : Sys :=
  if s.app.authSession || s.app.isAuthenticating || !s.app.credsFilled then s
  else { s with env := { s.env with pendingRestore := s.env.pendingRestore + 1 } }

/-- `fetch_recordings`（`is_searching` と `is_downloading` は確認しない） -/
def fetchRecordings (s : Sys) (datesOk : Bool) : Sys :=
  if datesOk && s.app.authSession then
    { app := { s.app with isSearching := true }
      env := { s.env with pendingSearch := s.env.pendingSearch + 1 } }
  else s

/-- `start_download` -/
def startDownload (s : Sys) : Sys :=
  if s.app.isDownloading then s
  else if s.app.authSession && s.app.recordings then
    { app :=
        { s.app with
          isDownloading := true
          isPaused := false
          isCancelling := false
          control := some .running
          hasDownloadLog := false
          screen := .progress }
      -- 古いハンドルを持っていれば、置き換えで手放す
      env := { s.env with orphans := s.env.orphans + (if s.app.control.isSome then 1 else 0) } }
  else s

/-- `pause_download` -/
def App.pause (a : App) : App :=
  if a.isDownloading && !a.isPaused && !a.isCancelling then
    { a with control := a.control.map (applyOp · .pause), isPaused := true, hasDownloadLog := true }
  else a

/-- `resume_download` -/
def App.resume (a : App) : App :=
  if a.isDownloading && a.isPaused && !a.isCancelling then
    { a with
      control := a.control.map (applyOp · .resume), isPaused := false, hasDownloadLog := true }
  else a

/-- `cancel_download` -/
def App.cancel (a : App) : App :=
  if a.isDownloading && !a.isCancelling then
    { a with
      control := a.control.map (applyOp · .cancel)
      isCancelling := true
      isPaused := false
      hasDownloadLog := true }
  else a

/-- `retry_last_operation` -/
def retryLastOperation (s : Sys) (datesOk : Bool) : Sys :=
  match s.app.errorRetry with
  | none => s
  | some action =>
    let s1 : Sys := { s with app := { s.app with errorRetry := none, hasErrorMessage := false } }
    match action with
    | .generateAuthUrl =>
      startAuthentication { s1 with app := { s1.app with screen := .auth } }
    | .exchangeToken =>
      let s2 : Sys :=
        { s1 with app := { s1.app with screen := .auth, isAuthenticating := s1.app.authUrl } }
      if s2.app.isAuthenticating && s2.app.hasAuthCode then completeAuthentication s2 else s2
    | .fetchRecordings =>
      fetchRecordings { s1 with app := { s1.app with screen := .recordings } } datesOk
    | .download =>
      startDownload { s1 with app := { s1.app with screen := .recordings } }

/-- ダウンロードのバッチが終わってメッセージが処理されたときの、`orphans` の更新 -/
def orphansAfterBatchEnd (s : Sys) (fromCurrent dropsHandle : Bool) : Nat :=
  if fromCurrent then s.env.orphans
  else s.env.orphans - 1 + (if dropsHandle then 1 else 0)

/-! ## 遷移 -/

/-- 出来事 1 つによる遷移 -/
def step (s : Sys) : Event → Sys
  | .clickTab target => { s with app := { s.app with screen := target } }
  | .editCredentials filled =>
    { s with app := { s.app with credsFilled := filled, configLoaded := filled } }
  | .loadConfig filled =>
    restoreSession { s with app := { s.app with credsFilled := filled, configLoaded := true } }
  | .startAuth => startAuthentication s
  | .editAuthCode nonEmpty => { s with app := { s.app with hasAuthCode := nonEmpty } }
  | .completeAuth => completeAuthentication s
  | .signOut =>
    { s with
      app :=
        { s.app with
          authSession := false, authUrl := false, hasAuthCode := false, isAuthenticating := false } }
  | .search datesOk => fetchRecordings s datesOk
  | .setSelection nonEmpty => { s with app := { s.app with hasSelection := nonEmpty } }
  | .startDownload => startDownload s
  | .pause => { s with app := s.app.pause }
  | .resume => { s with app := s.app.resume }
  | .cancel => { s with app := s.app.cancel }
  | .retry datesOk => retryLastOperation s datesOk
  | .backToConfig => { s with app := { s.app with hasErrorMessage := false, screen := .config } }
  | .authUrlGenerated =>
    { app := { s.app with authUrl := true, isAuthenticating := true }
      env := { s.env with pendingAuthUrl := s.env.pendingAuthUrl - 1 } }
  | .authUrlFailed =>
    { app := s.app.onError .generateAuthUrl
      env :=
        { s.env with
          pendingAuthUrl := s.env.pendingAuthUrl - 1
          orphans := s.env.orphans + (if s.app.errorDropsHandle then 1 else 0) } }
  | .authComplete =>
    { app :=
        { s.app with
          authSession := true, isAuthenticating := false, hasAuthCode := false
          screen := .recordings }
      env := { s.env with pendingExchange := s.env.pendingExchange - 1 } }
  | .exchangeFailed =>
    { app := s.app.onError .exchangeToken
      env :=
        { s.env with
          pendingExchange := s.env.pendingExchange - 1
          orphans := s.env.orphans + (if s.app.errorDropsHandle then 1 else 0) } }
  | .sessionRestored =>
    { app :=
        if !s.app.authSession && !s.app.isAuthenticating then { s.app with authSession := true }
        else s.app
      env := { s.env with pendingRestore := s.env.pendingRestore - 1 } }
  | .restoreNothing => { s with env := { s.env with pendingRestore := s.env.pendingRestore - 1 } }
  | .recordingsLoaded =>
    { app := { s.app with recordings := true, isSearching := false }
      env := { s.env with pendingSearch := s.env.pendingSearch - 1 } }
  | .searchFailed =>
    { app := s.app.onError .fetchRecordings
      env :=
        { s.env with
          pendingSearch := s.env.pendingSearch - 1
          orphans := s.env.orphans + (if s.app.errorDropsHandle then 1 else 0) } }
  | .downloadProgress => { s with app := { s.app with hasDownloadLog := true } }
  | .downloadComplete fromCurrent =>
    { app := { s.app.finishDownload with hasDownloadLog := true }
      env := { s.env with orphans := orphansAfterBatchEnd s fromCurrent s.app.control.isSome } }
  | .downloadCancelled fromCurrent =>
    { app := { s.app.finishDownload with hasDownloadLog := true }
      env := { s.env with orphans := orphansAfterBatchEnd s fromCurrent s.app.control.isSome } }
  | .downloadFailed fromCurrent =>
    { app :=
        -- 自分のバッチが終わった場合、`is_downloading` が偽ならハンドルは残る（実装どおり）
        s.app.onError .download
      env := { s.env with orphans := orphansAfterBatchEnd s fromCurrent s.app.errorDropsHandle } }

/-- 出来事の列を、起こり得るものだけ順に適用する（起こり得ない出来事があれば `none`） -/
def runFrom (s : Sys) : List Event → Option Sys
  | [] => some s
  | e :: rest => if enabled s e then runFrom (step s e) rest else none

/-- 起動直後から出来事の列を適用する -/
def run (events : List Event) : Option Sys := runFrom Sys.init events

/-- 到達可能な状態 -/
inductive Reachable : Sys → Prop where
  | init : Reachable Sys.init
  | step {s : Sys} (e : Event) : Reachable s → enabled s e = true → Reachable (step s e)

/-- 到達可能な状態から `runFrom` で進んだ先も到達可能 -/
theorem reachable_of_runFrom (events : List Event) (s t : Sys) (hs : Reachable s)
    (h : runFrom s events = some t) : Reachable t := by
  induction events generalizing s with
  | nil =>
    simp only [runFrom, Option.some.injEq] at h
    exact h ▸ hs
  | cons e rest ih =>
    simp only [runFrom] at h
    split at h
    · rename_i he
      exact ih (step s e) (Reachable.step e hs he) h
    · exact absurd h (by simp)

/-- `run` が返す状態は到達可能 -/
theorem reachable_of_run (events : List Event) (s : Sys) (h : run events = some s) :
    Reachable s :=
  reachable_of_runFrom events Sys.init s Reachable.init h

/-! ## 不変条件（到達可能なすべての状態で成り立つもの） -/

/-- フラグから決まる、ハンドルの制御状態 -/
def expectedControl (a : App) : ControlState :=
  if a.isCancelling then .cancelled else if a.isPaused then .paused else .running

/-- 現状の実装が保っている不変条件 -/
structure Inv (s : Sys) : Prop where
  /-- 一時停止中ならダウンロード中 -/
  paused_downloading : s.app.isPaused = true → s.app.isDownloading = true
  /-- キャンセル中ならダウンロード中 -/
  cancelling_downloading : s.app.isCancelling = true → s.app.isDownloading = true
  /-- 一時停止中とキャンセル中は同時に成り立たない -/
  not_paused_and_cancelling : ¬ (s.app.isPaused = true ∧ s.app.isCancelling = true)
  /-- ダウンロード中 ⇔ ハンドルを持っている -/
  downloading_iff_control : s.app.isDownloading = true ↔ s.app.control.isSome = true
  /-- ハンドルの制御状態は、フラグと一致する -/
  control_matches : ∀ c, s.app.control = some c → c = expectedControl s.app
  /-- 認証中なら認証 URL がある -/
  authenticating_url : s.app.isAuthenticating = true → s.app.authUrl = true
  /-- 検索中の表示なら、検索の処理が動いている -/
  searching_pending : s.app.isSearching = true → 0 < s.env.pendingSearch
  /-- 進捗画面なら、ダウンロード中か、ログがある -/
  progress_screen :
    s.app.screen = .progress → s.app.isDownloading = true ∨ s.app.hasDownloadLog = true
  /-- エラー画面なら、エラーの内容がある -/
  error_screen : s.app.screen = .error → s.app.hasErrorMessage = true

theorem inv_init : Inv Sys.init := by
  constructor <;> simp [Sys.init, App.init, Env.init]

set_option maxHeartbeats 1000000 in
/-- 起こり得る出来事は、不変条件を保つ -/
theorem inv_step (s : Sys) (e : Event) (h : Inv s) (he : enabled s e = true) : Inv (step s e) := by
  obtain ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9⟩ := h
  obtain ⟨a, env⟩ := s
  obtain ⟨scr, cf, cl, au, hc, ia, idl, isr, ip, ic, ctl, ses, rec, sel, hl, er, hem⟩ := a
  have hctl : ∀ c, ctl = some c →
      c = if ic = true then ControlState.cancelled
          else if ip = true then ControlState.paused else ControlState.running := by
    simpa [expectedControl] using h5
  have her : er = none ∨ er = some .generateAuthUrl ∨ er = some .exchangeToken ∨
      er = some .fetchRecordings ∨ er = some .download := by
    cases er with
    | none => simp
    | some r => cases r <;> simp
  have hcases : ctl = none ∨ ctl = some .running ∨ ctl = some .paused ∨ ctl = some .cancelled := by
    cases ctl with
    | none => simp
    | some c => cases c <;> simp
  rcases hcases with rfl | rfl | rfl | rfl <;>
    cases e with
    | retry datesOk =>
      rcases her with rfl | rfl | rfl | rfl | rfl <;>
        constructor <;>
        simp only [step, enabled, startAuthentication, completeAuthentication, fetchRecordings,
          startDownload, retryLastOperation, expectedControl] at * <;>
        grind
    | _ =>
      constructor <;>
        simp only [step, enabled, App.finishDownload, App.onError, App.errorDropsHandle,
          startAuthentication, completeAuthentication, restoreSession, fetchRecordings,
          startDownload, App.pause, App.resume, App.cancel, orphansAfterBatchEnd,
          expectedControl] at * <;>
        grind [applyOp]

/-- 到達可能なすべての状態で、不変条件が成り立つ -/
theorem inv_of_reachable (s : Sys) (h : Reachable s) : Inv s := by
  induction h with
  | init => exact inv_init
  | step e _ he ih => exact inv_step _ e ih he

/-- 起こり得る出来事は、「選択があるなら、録画リストがある」を保つ -/
theorem selection_needs_recordings_step (s : Sys) (e : Event)
    (h : s.app.hasSelection = true → s.app.recordings = true) (he : enabled s e = true) :
    (step s e).app.hasSelection = true → (step s e).app.recordings = true := by
  obtain ⟨a, env⟩ := s
  obtain ⟨scr, cf, cl, au, hc, ia, idl, isr, ip, ic, ctl, ses, rec, sel, hl, er, hem⟩ := a
  cases e with
  | retry datesOk =>
    cases er with
    | none => simpa [step, retryLastOperation] using h
    | some r =>
      cases r <;>
        simp only [step, enabled, startAuthentication, completeAuthentication, fetchRecordings,
          startDownload, retryLastOperation] at * <;>
        grind
  | _ =>
    simp only [step, enabled, App.finishDownload, App.onError, startAuthentication,
      completeAuthentication, restoreSession, fetchRecordings, startDownload, App.pause,
      App.resume, App.cancel] at * <;>
    grind

/--
到達可能なすべての状態で、選択があるなら、録画リストがある
（選択は表示された一覧からしか作れず、一覧は一度届くと消えない）。
このため、`enabled` の `.startDownload` にある「録画リストがある」は、到達可能な状態では「選択がある」から従う。
-/
theorem selection_needs_recordings (s : Sys) (h : Reachable s) :
    s.app.hasSelection = true → s.app.recordings = true := by
  induction h with
  | init => simp [Sys.init, App.init]
  | step e _ he ih => exact selection_needs_recordings_step _ e ih he

/-- 起こり得る出来事は、「エラー画面なら、リトライの操作が残っている」を保つ -/
theorem error_screen_has_retry_step (s : Sys) (e : Event)
    (h : s.app.screen = .error → s.app.errorRetry.isSome = true) (he : enabled s e = true) :
    (step s e).app.screen = .error → (step s e).app.errorRetry.isSome = true := by
  obtain ⟨a, env⟩ := s
  obtain ⟨scr, cf, cl, au, hc, ia, idl, isr, ip, ic, ctl, ses, rec, sel, hl, er, hem⟩ := a
  cases e with
  | clickTab target => cases target <;> simp_all [step, enabled]
  | retry datesOk =>
    cases er with
    | none => simpa [step, retryLastOperation] using h
    | some r =>
      cases r <;>
        simp only [step, enabled, startAuthentication, completeAuthentication, fetchRecordings,
          startDownload, retryLastOperation] at * <;>
        grind
  | _ =>
    simp only [step, enabled, App.finishDownload, App.onError, startAuthentication,
      completeAuthentication, restoreSession, fetchRecordings, startDownload, App.pause,
      App.resume, App.cancel] at * <;>
    grind

/--
到達可能なすべての状態で、エラー画面なら、リトライの操作が残っている
（エラー画面に入るのは `Error` を処理したときだけで、そのとき必ずリトライの操作が記録される。
リトライの操作を取り出す「リトライ」は、エラー画面から出る）。
このため、`enabled` の `.retry` にある「リトライの操作がある」は、到達可能な状態では「エラー画面である」から従う。
-/
theorem error_screen_has_retry (s : Sys) (h : Reachable s) :
    s.app.screen = .error → s.app.errorRetry.isSome = true := by
  induction h with
  | init => simp [Sys.init, App.init]
  | step e _ he ih => exact error_screen_has_retry_step _ e ih he

/-! ## 成り立ってほしいが、現状の実装では破れる性質 -/

/-- 終わっていないダウンロードには、必ずアプリから制御する手段がある（放置されたバッチがない） -/
abbrev NoOrphan (s : Sys) : Prop := s.env.orphans = 0

/-- 同時に動くダウンロードのバッチは 1 つまで -/
abbrev SingleBatch (s : Sys) : Prop := s.inFlight ≤ 1

/-- 認証中と認証済みは同時に成り立たない -/
abbrev AuthExclusive (s : Sys) : Prop :=
  ¬ (s.app.isAuthenticating = true ∧ s.app.authSession = true)

/-- `config_loaded` は「ID と Secret がともに空でない」と一致する（`on_credentials_edited` の事後条件） -/
abbrev ConfigLoadedMeansFilled (s : Sys) : Prop := s.app.configLoaded = s.app.credsFilled

/-- 録画リストの画面は、認証済みのときだけ表示される -/
abbrev RecordingsNeedsSession (s : Sys) : Prop :=
  s.app.screen = .recordings → s.app.authSession = true

/-- 認証 URL の生成は、同時に 1 つまで -/
abbrev SingleAuthUrlRequest (s : Sys) : Prop := s.env.pendingAuthUrl ≤ 1

end ZvmSpec.AppState
