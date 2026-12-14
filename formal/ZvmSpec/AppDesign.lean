/-
E-2. 依存型による設計

`AppState.lean` の現状モデルは、bool と Option を並べた直積型で、矛盾した組合せも値として書ける。
ここでは、矛盾した組合せを**値として書けない**型を定義し、次を示す。

1. 設計の型のどの値も、現状モデルに写す（`flat`）と、`Findings.lean` で破れていた性質を満たす。
   証明は到達可能性によらない（型の作りから従う）。
2. 現状の実装と設計の遷移は、列挙した場合（`differs`）を除いて一致する（`step_agrees`）。
   列挙した場合には、実際に食い違う（`step_differs`）。つまり `differs` は過不足がない（`step_agrees_iff`）。
   `differs` の各場合が、現状の実装に固有の振る舞いで、設計が直している箇所に当たる。

設計の要点:
- ダウンロードの状態は 1 つの和型（`DownloadPhase`）。3 つの bool と制御のハンドルは、そこから決まる。
- 認証の状態も 1 つの和型（`AuthPhase`）。「認証中かつ認証済み」は書けない。
- 画面は認証の状態で添字づけた型（`ScreenD`）。録画リストの画面は、認証済みのときにしか作れない。
  エラーの内容とリトライは、エラー画面の値が持つ。
- `config_loaded` は持たない（資格情報が揃っているかどうかから決まる）。
- エラーは、どの操作のエラーかで扱いを分ける（ダウンロードを終わらせるのは、ダウンロードのエラーだけ）。
- 認証 URL の生成と検索は、同時に 1 つまで（数ではなく、あるかないかで持つ）。

この設計に合わせて Rust を作り替えることは、この作業の範囲外。
-/

import ZvmSpec.AppState

namespace ZvmSpec.AppDesign

open ZvmSpec.Control (ControlState)
open ZvmSpec.AppState

/-! ## 部品の型 -/

/-- ダウンロードの状態 -/
inductive DownloadPhase where
  | idle
  | running
  | paused
  | cancelling
deriving DecidableEq, Repr

namespace DownloadPhase

def isDownloading : DownloadPhase → Bool
  | .idle => false
  | _ => true

def isPaused : DownloadPhase → Bool
  | .paused => true
  | _ => false

def isCancelling : DownloadPhase → Bool
  | .cancelling => true
  | _ => false

/-- 制御のハンドルと、その状態 -/
def control : DownloadPhase → Option ControlState
  | .idle => none
  | .running => some .running
  | .paused => some .paused
  | .cancelling => some .cancelled

def pause : DownloadPhase → DownloadPhase
  | .running => .paused
  | p => p

def resume : DownloadPhase → DownloadPhase
  | .paused => .running
  | p => p

def cancel : DownloadPhase → DownloadPhase
  | .idle => .idle
  | _ => .cancelling

end DownloadPhase

/-- 認証の状態 -/
inductive AuthPhase where
  /-- 未認証。`url` は前に生成した認証 URL が残っているか、`code` は認可コードの欄が空でないか -/
  | signedOut (url code : Bool)
  /-- 認証 URL を表示して、認可コードの入力を待っている -/
  | awaitingCode (code : Bool)
  | signedIn
deriving DecidableEq, Repr

namespace AuthPhase

def authSession : AuthPhase → Bool
  | .signedIn => true
  | _ => false

def isAuthenticating : AuthPhase → Bool
  | .awaitingCode _ => true
  | _ => false

def authUrl : AuthPhase → Bool
  | .signedOut url _ => url
  | .awaitingCode _ => true
  | .signedIn => false

def hasAuthCode : AuthPhase → Bool
  | .signedOut _ code => code
  | .awaitingCode code => code
  | .signedIn => false

end AuthPhase

/-- 画面。認証の状態で添字づける。録画リストは認証済みのときにしか作れない -/
inductive ScreenD : AuthPhase → Type where
  | config {a : AuthPhase} : ScreenD a
  | auth {a : AuthPhase} : ScreenD a
  | progress {a : AuthPhase} : ScreenD a
  /-- エラー画面。リトライできる操作を値として持つ -/
  | error {a : AuthPhase} (retry : Option Retry) : ScreenD a
  | recordings : ScreenD .signedIn

namespace ScreenD

def toScreen : {a : AuthPhase} → ScreenD a → Screen
  | _, .config => .config
  | _, .auth => .auth
  | _, .progress => .progress
  | _, .error _ => .error
  | _, .recordings => .recordings

def retry : {a : AuthPhase} → ScreenD a → Option Retry
  | _, .error r => r
  | _, _ => none

/-- 認証の状態が変わるときの画面の移し替え。録画リストは、認証済みでなくなるなら認証画面にする -/
def cast : {a : AuthPhase} → (b : AuthPhase) → ScreenD a → ScreenD b
  | _, _, .config => .config
  | _, _, .auth => .auth
  | _, _, .progress => .progress
  | _, _, .error r => .error r
  | _, .signedIn, .recordings => .recordings
  | _, .signedOut _ _, .recordings => .auth
  | _, .awaitingCode _, .recordings => .auth

/-- 録画リストの画面。認証済みでなければ認証画面 -/
def recordingsOrAuth : (a : AuthPhase) → ScreenD a
  | .signedIn => .recordings
  | .signedOut _ _ => .auth
  | .awaitingCode _ => .auth

end ScreenD

/-- 設計でのアプリの状態 -/
structure DApp where
  auth : AuthPhase
  screen : ScreenD auth
  credsFilled : Bool
  download : DownloadPhase
  /-- 検索中か（検索の処理が動いていることと同じ） -/
  searching : Bool
  recordings : Bool
  hasSelection : Bool
  hasDownloadLog : Bool

/-- 設計でのバックグラウンドの処理 -/
structure DEnv where
  /-- 認証 URL の生成が動いているか（同時に 1 つまで） -/
  authUrlRequest : Bool
  pendingExchange : Nat
  pendingRestore : Nat

structure DSys where
  app : DApp
  env : DEnv

/-- 認証の状態を変える（画面は移し替える） -/
def DApp.setAuth (d : DApp) (b : AuthPhase) : DApp :=
  { d with auth := b, screen := d.screen.cast b }

/-- 画面だけを変える -/
def DApp.setScreen (d : DApp) (s : ScreenD d.auth) : DApp := { d with screen := s }

/-! ## 現状モデルへの写像 -/

/-- 設計の状態を、現状モデルの状態に写す -/
def flat (d : DSys) : Sys where
  app :=
    { screen := d.app.screen.toScreen
      credsFilled := d.app.credsFilled
      configLoaded := d.app.credsFilled
      authUrl := d.app.auth.authUrl
      hasAuthCode := d.app.auth.hasAuthCode
      isAuthenticating := d.app.auth.isAuthenticating
      isDownloading := d.app.download.isDownloading
      isSearching := d.app.searching
      isPaused := d.app.download.isPaused
      isCancelling := d.app.download.isCancelling
      control := d.app.download.control
      authSession := d.app.auth.authSession
      recordings := d.app.recordings
      hasSelection := d.app.hasSelection
      hasDownloadLog := d.app.hasDownloadLog
      errorRetry := d.app.screen.retry
      hasErrorMessage := d.app.screen.toScreen == .error }
  env :=
    { pendingAuthUrl := if d.env.authUrlRequest then 1 else 0
      pendingExchange := d.env.pendingExchange
      pendingSearch := if d.app.searching then 1 else 0
      pendingRestore := d.env.pendingRestore
      orphans := 0 }

/-! ## 型の作りから従う性質（到達可能性によらない） -/

/-- 放置されたダウンロードのバッチはない -/
theorem flat_noOrphan (d : DSys) : NoOrphan (flat d) := rfl

/-- 同時に動くダウンロードのバッチは 1 つまで -/
theorem flat_singleBatch (d : DSys) : SingleBatch (flat d) := by
  cases h : d.app.download.control.isSome <;> simp [SingleBatch, Sys.inFlight, flat, h]

/-- 認証中と認証済みは同時に成り立たない -/
theorem flat_authExclusive (d : DSys) : AuthExclusive (flat d) := by
  obtain ⟨⟨auth, _, _, _, _, _, _, _⟩, _⟩ := d
  cases auth <;> simp [AuthExclusive, flat, AuthPhase.isAuthenticating, AuthPhase.authSession]

/-- `config_loaded` は資格情報が揃っていることと一致する -/
theorem flat_configLoaded (d : DSys) : ConfigLoadedMeansFilled (flat d) := rfl

/-- 録画リストの画面は、認証済みのときだけ -/
theorem flat_recordingsNeedsSession (d : DSys) : RecordingsNeedsSession (flat d) := by
  obtain ⟨⟨auth, screen, _, _, _, _, _, _⟩, _⟩ := d
  cases screen <;> simp [RecordingsNeedsSession, flat, ScreenD.toScreen, AuthPhase.authSession]

/-- 認証 URL の生成は、同時に 1 つまで -/
theorem flat_singleAuthUrlRequest (d : DSys) : SingleAuthUrlRequest (flat d) := by
  simp only [SingleAuthUrlRequest, flat]
  split <;> omega

/-- 現状モデルの不変条件のうち、フラグどうしの関係は、設計のどの値でも成り立つ -/
theorem flat_flags_consistent (d : DSys) :
    let s := flat d
    (s.app.isPaused = true → s.app.isDownloading = true) ∧
    (s.app.isCancelling = true → s.app.isDownloading = true) ∧
    ¬ (s.app.isPaused = true ∧ s.app.isCancelling = true) ∧
    (s.app.isDownloading = true ↔ s.app.control.isSome = true) ∧
    (∀ c, s.app.control = some c → c = expectedControl s.app) ∧
    (s.app.isAuthenticating = true → s.app.authUrl = true) ∧
    (s.app.isSearching = true → 0 < s.env.pendingSearch) ∧
    (s.app.screen = .error → s.app.hasErrorMessage = true) := by
  obtain ⟨⟨auth, screen, _, download, searching, _, _, _⟩, _⟩ := d
  cases auth <;> cases download <;> cases searching <;>
    simp [flat, DownloadPhase.isDownloading, DownloadPhase.isPaused, DownloadPhase.isCancelling,
      DownloadPhase.control, AuthPhase.isAuthenticating, AuthPhase.authUrl, expectedControl]

/--
ダウンロードの 3 つの bool と制御のハンドルの組合せ（2 × 2 × 2 × 4 = 32 通り）のうち、
設計の型が表すのは 4 通りだけで、それは現状モデルの不変条件を満たす組合せとちょうど一致する。
-/
theorem downloadPhase_exact (dl paused cancelling : Bool) (control : Option ControlState) :
    (∃ p : DownloadPhase,
        p.isDownloading = dl ∧ p.isPaused = paused ∧ p.isCancelling = cancelling ∧
          p.control = control) ↔
      ((paused = true → dl = true) ∧ (cancelling = true → dl = true) ∧
        ¬ (paused = true ∧ cancelling = true) ∧ (dl = true ↔ control.isSome = true) ∧
        (∀ c, control = some c →
          c = if cancelling then ControlState.cancelled
              else if paused then ControlState.paused else ControlState.running)) := by
  constructor
  · rintro ⟨p, rfl, rfl, rfl, rfl⟩
    cases p <;> simp [DownloadPhase.isDownloading, DownloadPhase.isPaused,
      DownloadPhase.isCancelling, DownloadPhase.control]
  · rintro ⟨h1, h2, h3, h4, h5⟩
    rcases control with _ | c
    · clear h5
      cases dl <;> cases paused <;> cases cancelling <;>
        first
        | exact ⟨.idle, by decide⟩
        | (exfalso; revert h1 h2 h3 h4; decide)
    · have h5' := h5 c rfl
      clear h5
      cases c <;> cases dl <;> cases paused <;> cases cancelling <;>
        first
        | exact ⟨.running, by decide⟩
        | exact ⟨.paused, by decide⟩
        | exact ⟨.cancelling, by decide⟩
        | (exfalso; revert h1 h2 h3 h4 h5'; decide)

/-! ## 設計での遷移 -/

/-- 設計でのエラーの処理。どの操作のエラーかで扱いを分ける -/
def onError (d : DSys) (source : Retry) : DSys :=
  let auth' : AuthPhase :=
    match d.app.auth with
    | .awaitingCode code => .signedOut true code
    | a => a
  { d with
    app :=
      { auth := auth'
        screen := .error (some source)
        credsFilled := d.app.credsFilled
        -- ダウンロードを終わらせるのは、ダウンロードのエラーだけ
        download := if source = .download then .idle else d.app.download
        -- 検索中を解除するのは、検索のエラーだけ
        searching := if source = .fetchRecordings then false else d.app.searching
        recordings := d.app.recordings
        hasSelection := d.app.hasSelection
        hasDownloadLog := d.app.hasDownloadLog } }

/-- 検索を始める（認証済みで、検索中でないときだけ） -/
def fetchRecordingsD (d : DSys) (datesOk : Bool) : DSys :=
  if datesOk && d.app.auth.authSession && !d.app.searching then
    { d with app := { d.app with searching := true } }
  else d

/-- ダウンロードを始める（認証済みで、録画があり、ダウンロード中でないときだけ） -/
def startDownloadD (d : DSys) : DSys :=
  if d.app.download = .idle && d.app.auth.authSession && d.app.recordings then
    { d with
      app :=
        { auth := d.app.auth
          screen := .progress
          credsFilled := d.app.credsFilled
          download := .running
          searching := d.app.searching
          recordings := d.app.recordings
          hasSelection := d.app.hasSelection
          hasDownloadLog := false } }
  else d

/-- ダウンロードのバッチが終わった（完了・キャンセル） -/
def finishBatch (d : DSys) : DSys :=
  { d with
    app :=
      { auth := d.app.auth
        screen :=
          match d.app.screen with
          | .progress => ScreenD.recordingsOrAuth d.app.auth
          | s => s
        credsFilled := d.app.credsFilled
        download := .idle
        searching := d.app.searching
        recordings := d.app.recordings
        hasSelection := d.app.hasSelection
        hasDownloadLog := true } }

/-- 認証 URL の生成を始める（動いていなければ） -/
def requestAuthUrl (d : DSys) : DSys := { d with env := { d.env with authUrlRequest := true } }

/-- エラー画面の「リトライ」 -/
def retryD (d : DSys) (datesOk : Bool) : DSys :=
  match d.app.screen.retry with
  | none => d
  | some .generateAuthUrl => requestAuthUrl { d with app := d.app.setScreen .auth }
  | some .exchangeToken =>
    match d.app.auth with
    | .signedOut true code =>
      let d1 : DSys := { d with app := (d.app.setScreen .auth).setAuth (.awaitingCode code) }
      if code then { d1 with env := { d1.env with pendingExchange := d1.env.pendingExchange + 1 } }
      else d1
    | .awaitingCode code =>
      let d1 : DSys := { d with app := d.app.setScreen .auth }
      if code then { d1 with env := { d1.env with pendingExchange := d1.env.pendingExchange + 1 } }
      else d1
    | _ => { d with app := d.app.setScreen .auth }
  | some .fetchRecordings =>
    fetchRecordingsD { d with app := d.app.setScreen (ScreenD.recordingsOrAuth d.app.auth) } datesOk
  | some .download =>
    startDownloadD { d with app := d.app.setScreen (ScreenD.recordingsOrAuth d.app.auth) }

/-- 設計での遷移 -/
def dstep (d : DSys) : Event → DSys
  | .clickTab .config => { d with app := d.app.setScreen .config }
  | .clickTab .auth => { d with app := d.app.setScreen .auth }
  | .clickTab .progress => { d with app := d.app.setScreen .progress }
  | .clickTab .recordings =>
    { d with app := d.app.setScreen (ScreenD.recordingsOrAuth d.app.auth) }
  | .clickTab .error => d
  | .editCredentials filled => { d with app := { d.app with credsFilled := filled } }
  | .loadConfig filled =>
    let d1 : DSys := { d with app := { d.app with credsFilled := filled } }
    match d.app.auth with
    | .signedOut _ _ =>
      if filled then { d1 with env := { d1.env with pendingRestore := d1.env.pendingRestore + 1 } }
      else d1
    | _ => d1
  | .startAuth => requestAuthUrl d
  | .editAuthCode nonEmpty =>
    match d.app.auth with
    | .awaitingCode _ => { d with app := d.app.setAuth (.awaitingCode nonEmpty) }
    | _ => d
  | .completeAuth => { d with env := { d.env with pendingExchange := d.env.pendingExchange + 1 } }
  | .signOut => { d with app := d.app.setAuth (.signedOut false false) }
  | .search datesOk => fetchRecordingsD d datesOk
  | .setSelection nonEmpty => { d with app := { d.app with hasSelection := nonEmpty } }
  | .startDownload => startDownloadD d
  | .pause =>
    if d.app.download = .running then
      { d with app := { d.app with download := .paused, hasDownloadLog := true } }
    else d
  | .resume =>
    if d.app.download = .paused then
      { d with app := { d.app with download := .running, hasDownloadLog := true } }
    else d
  | .cancel =>
    if d.app.download = .running ∨ d.app.download = .paused then
      { d with app := { d.app with download := .cancelling, hasDownloadLog := true } }
    else d
  | .retry datesOk => retryD d datesOk
  | .backToConfig => { d with app := d.app.setScreen .config }
  | .authUrlGenerated =>
    let d1 : DSys := { d with env := { d.env with authUrlRequest := false } }
    match d.app.auth with
    | .signedOut _ code => { d1 with app := d1.app.setAuth (.awaitingCode code) }
    -- 認証済みなら、届いた URL は使わない
    | _ => d1
  | .authUrlFailed =>
    onError { d with env := { d.env with authUrlRequest := false } } .generateAuthUrl
  | .authComplete =>
    let d1 : DSys := { d with env := { d.env with pendingExchange := d.env.pendingExchange - 1 } }
    { d1 with app := (d1.app.setAuth .signedIn).setScreen .recordings }
  | .exchangeFailed =>
    onError { d with env := { d.env with pendingExchange := d.env.pendingExchange - 1 } }
      .exchangeToken
  | .sessionRestored =>
    let d1 : DSys := { d with env := { d.env with pendingRestore := d.env.pendingRestore - 1 } }
    match d.app.auth with
    | .signedOut _ _ => { d1 with app := d1.app.setAuth .signedIn }
    | _ => d1
  | .restoreNothing => { d with env := { d.env with pendingRestore := d.env.pendingRestore - 1 } }
  | .recordingsLoaded => { d with app := { d.app with recordings := true, searching := false } }
  | .searchFailed => onError d .fetchRecordings
  | .downloadProgress => { d with app := { d.app with hasDownloadLog := true } }
  | .downloadComplete _ => finishBatch d
  | .downloadCancelled _ => finishBatch d
  | .downloadFailed _ => onError d .download

/-! ## 現状の実装との対応 -/

/--
現状モデルの状態から、表示にも動作にも使われない値を消す。
- 認証済みのときの認証 URL と認可コード（認証済みの間は使われない）
- エラー画面でないときのリトライ（エラー画面に入るたびに設定し直される）
- エラーの内容の有無（エラー画面でだけ意味を持つ）
-/
def norm (s : Sys) : Sys :=
  { s with
    app :=
      { s.app with
        authUrl := if s.app.authSession then false else s.app.authUrl
        hasAuthCode := if s.app.authSession then false else s.app.hasAuthCode
        errorRetry := if s.app.screen = .error then s.app.errorRetry else none
        hasErrorMessage := s.app.screen == .error } }

/--
現状の実装と設計で、遷移の結果が異なる場合。
それぞれが、現状の実装に固有の振る舞い（設計が直している箇所）に当たる。
-/
def differs (d : DSys) : Event → Bool
  -- 資格情報が揃っていない設定を読み込む（現状は `config_loaded = true` にする）
  | .loadConfig filled => !filled
  -- 認証 URL の生成中に、もう一度「認証開始」（現状は 2 つ目を起動する）
  | .startAuth => d.env.authUrlRequest
  -- 認証済みのときに認証 URL が届く（現状は認証中にする）
  | .authUrlGenerated => d.app.auth.authSession
  -- ダウンロード中・検索中に、別の操作のエラーが届く（現状はどちらも解除する）
  | .authUrlFailed => d.app.download.isDownloading || d.app.searching
  | .exchangeFailed => d.app.download.isDownloading || d.app.searching
  | .searchFailed => d.app.download.isDownloading
  | .downloadFailed _ => d.app.searching
  -- 認証していないときに、進捗画面でダウンロードが終わる（現状は録画リストの画面にする）
  | .downloadComplete _ => d.app.screen.toScreen == .progress && !d.app.auth.authSession
  | .downloadCancelled _ => d.app.screen.toScreen == .progress && !d.app.auth.authSession
  | .retry datesOk =>
    match d.app.screen.retry with
    -- 認証 URL の生成中のリトライ（現状は 2 つ目を起動する）
    | some .generateAuthUrl => d.env.authUrlRequest
    -- 認証していないときのリトライ（現状は録画リストの画面にする）。検索中の検索のリトライ（現状は 2 つ目を起動する）
    | some .fetchRecordings => !d.app.auth.authSession || (datesOk && d.app.searching)
    | some .download => !d.app.auth.authSession
    | _ => false
  | _ => false

/-- 定義を展開して単純化する（対応の証明用） -/
local macro "agree_simp" : tactic => `(tactic|
  (simp_all [step, dstep, enabled, differs, flat, norm, onError, fetchRecordingsD, startDownloadD,
      finishBatch, requestAuthUrl, retryD, DApp.setAuth, DApp.setScreen, ScreenD.cast,
      ScreenD.recordingsOrAuth, ScreenD.toScreen, ScreenD.retry, DownloadPhase.isDownloading,
      DownloadPhase.isPaused, DownloadPhase.isCancelling, DownloadPhase.control,
      AuthPhase.authSession, AuthPhase.isAuthenticating, AuthPhase.authUrl, AuthPhase.hasAuthCode,
      App.finishDownload, App.onError, App.errorDropsHandle, startAuthentication,
      completeAuthentication, restoreSession, fetchRecordings, startDownload, App.pause,
      App.resume, App.cancel, retryLastOperation, orphansAfterBatchEnd,
      ZvmSpec.Control.applyOp]))

/-- 単純化して閉じる（閉じなければ失敗する） -/
local macro "agree_close" : tactic => `(tactic|
  first
  | done
  | (agree_simp; done)
  | (agree_simp; omega)
  | (agree_simp; grind))

/-! 出来事ごとの対応（`step_agrees` の部品。証明が大きくなりすぎないよう、出来事ごとに分ける） -/

set_option maxHeartbeats 4000000

theorem agree_clickTab_config (d : DSys) (he : enabled (flat d) (.clickTab .config) = true)
    (hd : differs d (.clickTab .config) = false) :
    norm (step (flat d) (.clickTab .config)) = flat (dstep d (.clickTab .config)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_clickTab_auth (d : DSys) (he : enabled (flat d) (.clickTab .auth) = true)
    (hd : differs d (.clickTab .auth) = false) :
    norm (step (flat d) (.clickTab .auth)) = flat (dstep d (.clickTab .auth)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_clickTab_recordings (d : DSys) (he : enabled (flat d) (.clickTab .recordings) = true)
    (hd : differs d (.clickTab .recordings) = false) :
    norm (step (flat d) (.clickTab .recordings)) = flat (dstep d (.clickTab .recordings)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_clickTab_progress (d : DSys) (he : enabled (flat d) (.clickTab .progress) = true)
    (hd : differs d (.clickTab .progress) = false) :
    norm (step (flat d) (.clickTab .progress)) = flat (dstep d (.clickTab .progress)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_clickTab_error (d : DSys) (he : enabled (flat d) (.clickTab .error) = true)
    (hd : differs d (.clickTab .error) = false) :
    norm (step (flat d) (.clickTab .error)) = flat (dstep d (.clickTab .error)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_startAuth (d : DSys) (he : enabled (flat d) (.startAuth) = true)
    (hd : differs d (.startAuth) = false) :
    norm (step (flat d) (.startAuth)) = flat (dstep d (.startAuth)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_completeAuth (d : DSys) (he : enabled (flat d) (.completeAuth) = true)
    (hd : differs d (.completeAuth) = false) :
    norm (step (flat d) (.completeAuth)) = flat (dstep d (.completeAuth)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_signOut (d : DSys) (he : enabled (flat d) (.signOut) = true)
    (hd : differs d (.signOut) = false) :
    norm (step (flat d) (.signOut)) = flat (dstep d (.signOut)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_startDownload (d : DSys) (he : enabled (flat d) (.startDownload) = true)
    (hd : differs d (.startDownload) = false) :
    norm (step (flat d) (.startDownload)) = flat (dstep d (.startDownload)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_pause (d : DSys) (he : enabled (flat d) (.pause) = true)
    (hd : differs d (.pause) = false) :
    norm (step (flat d) (.pause)) = flat (dstep d (.pause)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_resume (d : DSys) (he : enabled (flat d) (.resume) = true)
    (hd : differs d (.resume) = false) :
    norm (step (flat d) (.resume)) = flat (dstep d (.resume)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_cancel (d : DSys) (he : enabled (flat d) (.cancel) = true)
    (hd : differs d (.cancel) = false) :
    norm (step (flat d) (.cancel)) = flat (dstep d (.cancel)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_backToConfig (d : DSys) (he : enabled (flat d) (.backToConfig) = true)
    (hd : differs d (.backToConfig) = false) :
    norm (step (flat d) (.backToConfig)) = flat (dstep d (.backToConfig)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_authUrlGenerated (d : DSys) (he : enabled (flat d) (.authUrlGenerated) = true)
    (hd : differs d (.authUrlGenerated) = false) :
    norm (step (flat d) (.authUrlGenerated)) = flat (dstep d (.authUrlGenerated)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_authUrlFailed (d : DSys) (he : enabled (flat d) (.authUrlFailed) = true)
    (hd : differs d (.authUrlFailed) = false) :
    norm (step (flat d) (.authUrlFailed)) = flat (dstep d (.authUrlFailed)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_authComplete (d : DSys) (he : enabled (flat d) (.authComplete) = true)
    (hd : differs d (.authComplete) = false) :
    norm (step (flat d) (.authComplete)) = flat (dstep d (.authComplete)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_exchangeFailed (d : DSys) (he : enabled (flat d) (.exchangeFailed) = true)
    (hd : differs d (.exchangeFailed) = false) :
    norm (step (flat d) (.exchangeFailed)) = flat (dstep d (.exchangeFailed)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_sessionRestored (d : DSys) (he : enabled (flat d) (.sessionRestored) = true)
    (hd : differs d (.sessionRestored) = false) :
    norm (step (flat d) (.sessionRestored)) = flat (dstep d (.sessionRestored)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_restoreNothing (d : DSys) (he : enabled (flat d) (.restoreNothing) = true)
    (hd : differs d (.restoreNothing) = false) :
    norm (step (flat d) (.restoreNothing)) = flat (dstep d (.restoreNothing)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_recordingsLoaded (d : DSys) (he : enabled (flat d) (.recordingsLoaded) = true)
    (hd : differs d (.recordingsLoaded) = false) :
    norm (step (flat d) (.recordingsLoaded)) = flat (dstep d (.recordingsLoaded)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_searchFailed (d : DSys) (he : enabled (flat d) (.searchFailed) = true)
    (hd : differs d (.searchFailed) = false) :
    norm (step (flat d) (.searchFailed)) = flat (dstep d (.searchFailed)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_downloadProgress (d : DSys) (he : enabled (flat d) (.downloadProgress) = true)
    (hd : differs d (.downloadProgress) = false) :
    norm (step (flat d) (.downloadProgress)) = flat (dstep d (.downloadProgress)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_editCredentials_false (d : DSys) (he : enabled (flat d) (.editCredentials false) = true)
    (hd : differs d (.editCredentials false) = false) :
    norm (step (flat d) (.editCredentials false)) = flat (dstep d (.editCredentials false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_editCredentials_true (d : DSys) (he : enabled (flat d) (.editCredentials true) = true)
    (hd : differs d (.editCredentials true) = false) :
    norm (step (flat d) (.editCredentials true)) = flat (dstep d (.editCredentials true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_loadConfig_false (d : DSys) (he : enabled (flat d) (.loadConfig false) = true)
    (hd : differs d (.loadConfig false) = false) :
    norm (step (flat d) (.loadConfig false)) = flat (dstep d (.loadConfig false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_loadConfig_true (d : DSys) (he : enabled (flat d) (.loadConfig true) = true)
    (hd : differs d (.loadConfig true) = false) :
    norm (step (flat d) (.loadConfig true)) = flat (dstep d (.loadConfig true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_editAuthCode_false (d : DSys) (he : enabled (flat d) (.editAuthCode false) = true)
    (hd : differs d (.editAuthCode false) = false) :
    norm (step (flat d) (.editAuthCode false)) = flat (dstep d (.editAuthCode false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_editAuthCode_true (d : DSys) (he : enabled (flat d) (.editAuthCode true) = true)
    (hd : differs d (.editAuthCode true) = false) :
    norm (step (flat d) (.editAuthCode true)) = flat (dstep d (.editAuthCode true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_search_false (d : DSys) (he : enabled (flat d) (.search false) = true)
    (hd : differs d (.search false) = false) :
    norm (step (flat d) (.search false)) = flat (dstep d (.search false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_search_true (d : DSys) (he : enabled (flat d) (.search true) = true)
    (hd : differs d (.search true) = false) :
    norm (step (flat d) (.search true)) = flat (dstep d (.search true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_setSelection_false (d : DSys) (he : enabled (flat d) (.setSelection false) = true)
    (hd : differs d (.setSelection false) = false) :
    norm (step (flat d) (.setSelection false)) = flat (dstep d (.setSelection false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_setSelection_true (d : DSys) (he : enabled (flat d) (.setSelection true) = true)
    (hd : differs d (.setSelection true) = false) :
    norm (step (flat d) (.setSelection true)) = flat (dstep d (.setSelection true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_retry_false (d : DSys) (he : enabled (flat d) (.retry false) = true)
    (hd : differs d (.retry false) = false) :
    norm (step (flat d) (.retry false)) = flat (dstep d (.retry false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  rcases auth with ⟨_ | _, _ | _⟩ | ⟨_ | _⟩ | _ <;>
    (cases screen with
      | error r =>
        rcases r with _ | (_ | _ | _ | _) <;> cases dl <;> cases sr <;> cases req <;>
          first
          | agree_close
          | (cases rec <;> agree_close)
      | _ => simp [enabled, flat, ScreenD.toScreen] at he)

theorem agree_retry_true (d : DSys) (he : enabled (flat d) (.retry true) = true)
    (hd : differs d (.retry true) = false) :
    norm (step (flat d) (.retry true)) = flat (dstep d (.retry true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  rcases auth with ⟨_ | _, _ | _⟩ | ⟨_ | _⟩ | _ <;>
    (cases screen with
      | error r =>
        rcases r with _ | (_ | _ | _ | _) <;> cases dl <;> cases sr <;> cases req <;>
          first
          | agree_close
          | (cases rec <;> agree_close)
      | _ => simp [enabled, flat, ScreenD.toScreen] at he)

theorem agree_downloadComplete_false (d : DSys) (he : enabled (flat d) (.downloadComplete false) = true)
    (hd : differs d (.downloadComplete false) = false) :
    norm (step (flat d) (.downloadComplete false)) = flat (dstep d (.downloadComplete false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_downloadComplete_true (d : DSys) (he : enabled (flat d) (.downloadComplete true) = true)
    (hd : differs d (.downloadComplete true) = false) :
    norm (step (flat d) (.downloadComplete true)) = flat (dstep d (.downloadComplete true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_downloadCancelled_false (d : DSys) (he : enabled (flat d) (.downloadCancelled false) = true)
    (hd : differs d (.downloadCancelled false) = false) :
    norm (step (flat d) (.downloadCancelled false)) = flat (dstep d (.downloadCancelled false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_downloadCancelled_true (d : DSys) (he : enabled (flat d) (.downloadCancelled true) = true)
    (hd : differs d (.downloadCancelled true) = false) :
    norm (step (flat d) (.downloadCancelled true)) = flat (dstep d (.downloadCancelled true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_downloadFailed_false (d : DSys) (he : enabled (flat d) (.downloadFailed false) = true)
    (hd : differs d (.downloadFailed false) = false) :
    norm (step (flat d) (.downloadFailed false)) = flat (dstep d (.downloadFailed false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem agree_downloadFailed_true (d : DSys) (he : enabled (flat d) (.downloadFailed true) = true)
    (hd : differs d (.downloadFailed true) = false) :
    norm (step (flat d) (.downloadFailed true)) = flat (dstep d (.downloadFailed true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

/--
対応: 設計のどの状態からでも、起こり得る出来事について、`differs` の場合を除き、
現状の実装の遷移（使われない値を消したもの）と設計の遷移は一致する。
-/
theorem step_agrees (d : DSys) (e : Event) (he : enabled (flat d) e = true)
    (hd : differs d e = false) : norm (step (flat d) e) = flat (dstep d e) := by
  cases e <;> (try (rename_i p; cases p)) <;>
    first
    | exact agree_clickTab_config d he hd
    | exact agree_clickTab_auth d he hd
    | exact agree_clickTab_recordings d he hd
    | exact agree_clickTab_progress d he hd
    | exact agree_clickTab_error d he hd
    | exact agree_startAuth d he hd
    | exact agree_completeAuth d he hd
    | exact agree_signOut d he hd
    | exact agree_startDownload d he hd
    | exact agree_pause d he hd
    | exact agree_resume d he hd
    | exact agree_cancel d he hd
    | exact agree_backToConfig d he hd
    | exact agree_authUrlGenerated d he hd
    | exact agree_authUrlFailed d he hd
    | exact agree_authComplete d he hd
    | exact agree_exchangeFailed d he hd
    | exact agree_sessionRestored d he hd
    | exact agree_restoreNothing d he hd
    | exact agree_recordingsLoaded d he hd
    | exact agree_searchFailed d he hd
    | exact agree_downloadProgress d he hd
    | exact agree_editCredentials_false d he hd
    | exact agree_editCredentials_true d he hd
    | exact agree_loadConfig_false d he hd
    | exact agree_loadConfig_true d he hd
    | exact agree_editAuthCode_false d he hd
    | exact agree_editAuthCode_true d he hd
    | exact agree_search_false d he hd
    | exact agree_search_true d he hd
    | exact agree_setSelection_false d he hd
    | exact agree_setSelection_true d he hd
    | exact agree_retry_false d he hd
    | exact agree_retry_true d he hd
    | exact agree_downloadComplete_false d he hd
    | exact agree_downloadComplete_true d he hd
    | exact agree_downloadCancelled_false d he hd
    | exact agree_downloadCancelled_true d he hd
    | exact agree_downloadFailed_false d he hd
    | exact agree_downloadFailed_true d he hd

/-! `differs` の各場合に、実際に食い違うこと（出来事ごと。`step_differs` の部品） -/

theorem differ_loadConfig_false (d : DSys) (he : enabled (flat d) (.loadConfig false) = true)
    (hd : differs d (.loadConfig false) = true) :
    norm (step (flat d) (.loadConfig false)) ≠ flat (dstep d (.loadConfig false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_startAuth (d : DSys) (he : enabled (flat d) (.startAuth) = true)
    (hd : differs d (.startAuth) = true) :
    norm (step (flat d) (.startAuth)) ≠ flat (dstep d (.startAuth)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_authUrlGenerated (d : DSys) (he : enabled (flat d) (.authUrlGenerated) = true)
    (hd : differs d (.authUrlGenerated) = true) :
    norm (step (flat d) (.authUrlGenerated)) ≠ flat (dstep d (.authUrlGenerated)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_authUrlFailed (d : DSys) (he : enabled (flat d) (.authUrlFailed) = true)
    (hd : differs d (.authUrlFailed) = true) :
    norm (step (flat d) (.authUrlFailed)) ≠ flat (dstep d (.authUrlFailed)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_exchangeFailed (d : DSys) (he : enabled (flat d) (.exchangeFailed) = true)
    (hd : differs d (.exchangeFailed) = true) :
    norm (step (flat d) (.exchangeFailed)) ≠ flat (dstep d (.exchangeFailed)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_searchFailed (d : DSys) (he : enabled (flat d) (.searchFailed) = true)
    (hd : differs d (.searchFailed) = true) :
    norm (step (flat d) (.searchFailed)) ≠ flat (dstep d (.searchFailed)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_downloadFailed_false (d : DSys) (he : enabled (flat d) (.downloadFailed false) = true)
    (hd : differs d (.downloadFailed false) = true) :
    norm (step (flat d) (.downloadFailed false)) ≠ flat (dstep d (.downloadFailed false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_downloadFailed_true (d : DSys) (he : enabled (flat d) (.downloadFailed true) = true)
    (hd : differs d (.downloadFailed true) = true) :
    norm (step (flat d) (.downloadFailed true)) ≠ flat (dstep d (.downloadFailed true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_downloadComplete_false (d : DSys) (he : enabled (flat d) (.downloadComplete false) = true)
    (hd : differs d (.downloadComplete false) = true) :
    norm (step (flat d) (.downloadComplete false)) ≠ flat (dstep d (.downloadComplete false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_downloadComplete_true (d : DSys) (he : enabled (flat d) (.downloadComplete true) = true)
    (hd : differs d (.downloadComplete true) = true) :
    norm (step (flat d) (.downloadComplete true)) ≠ flat (dstep d (.downloadComplete true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_downloadCancelled_false (d : DSys) (he : enabled (flat d) (.downloadCancelled false) = true)
    (hd : differs d (.downloadCancelled false) = true) :
    norm (step (flat d) (.downloadCancelled false)) ≠ flat (dstep d (.downloadCancelled false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_downloadCancelled_true (d : DSys) (he : enabled (flat d) (.downloadCancelled true) = true)
    (hd : differs d (.downloadCancelled true) = true) :
    norm (step (flat d) (.downloadCancelled true)) ≠ flat (dstep d (.downloadCancelled true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  cases auth <;> cases screen <;> cases dl <;>
    first
    | agree_close
    | (cases sr <;> cases req <;> agree_close)
    | (cases sr <;> cases req <;> cases rec <;> agree_close)

theorem differ_retry_false (d : DSys) (he : enabled (flat d) (.retry false) = true)
    (hd : differs d (.retry false) = true) :
    norm (step (flat d) (.retry false)) ≠ flat (dstep d (.retry false)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  rcases auth with ⟨_ | _, _ | _⟩ | ⟨_ | _⟩ | _ <;>
    (cases screen with
      | error r =>
        rcases r with _ | (_ | _ | _ | _) <;> cases dl <;> cases sr <;> cases req <;>
          first
          | agree_close
          | (cases rec <;> agree_close)
      | _ => simp [enabled, flat, ScreenD.toScreen] at he)

theorem differ_retry_true (d : DSys) (he : enabled (flat d) (.retry true) = true)
    (hd : differs d (.retry true) = true) :
    norm (step (flat d) (.retry true)) ≠ flat (dstep d (.retry true)) := by
  obtain ⟨⟨auth, screen, cf, dl, sr, rec, sel, hl⟩, ⟨req, pe, pr⟩⟩ := d
  rcases auth with ⟨_ | _, _ | _⟩ | ⟨_ | _⟩ | _ <;>
    (cases screen with
      | error r =>
        rcases r with _ | (_ | _ | _ | _) <;> cases dl <;> cases sr <;> cases req <;>
          first
          | agree_close
          | (cases rec <;> agree_close)
      | _ => simp [enabled, flat, ScreenD.toScreen] at he)

/--
`differs` の場合、現状の実装の遷移（使われない値を消したもの）と設計の遷移は、実際に食い違う。
つまり `differs` は、食い違う場合を過不足なく挙げている。
-/
theorem step_differs (d : DSys) (e : Event) (he : enabled (flat d) e = true)
    (hd : differs d e = true) : norm (step (flat d) e) ≠ flat (dstep d e) := by
  cases e <;> (try (rename_i p; cases p)) <;>
    first
    | exact differ_loadConfig_false d he hd
    | exact differ_startAuth d he hd
    | exact differ_authUrlGenerated d he hd
    | exact differ_authUrlFailed d he hd
    | exact differ_exchangeFailed d he hd
    | exact differ_searchFailed d he hd
    | exact differ_downloadFailed_false d he hd
    | exact differ_downloadFailed_true d he hd
    | exact differ_downloadComplete_false d he hd
    | exact differ_downloadComplete_true d he hd
    | exact differ_downloadCancelled_false d he hd
    | exact differ_downloadCancelled_true d he hd
    | exact differ_retry_false d he hd
    | exact differ_retry_true d he hd
    | simp [differs] at hd

/-- 対応（必要十分）: 起こり得る出来事について、現状の実装と設計の遷移が一致するのは、`differs` でないとき、かつそのときに限る -/
theorem step_agrees_iff (d : DSys) (e : Event) (he : enabled (flat d) e = true) :
    norm (step (flat d) e) = flat (dstep d e) ↔ differs d e = false := by
  constructor
  · intro h
    cases hd : differs d e with
    | false => rfl
    | true => exact absurd h (step_differs d e he hd)
  · exact step_agrees d e he

end ZvmSpec.AppDesign
