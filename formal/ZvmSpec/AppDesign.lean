/-
E-2. GUI の状態機械: 状態と遷移（モデルの本体）

位置づけ:
- GUI の状態機械のモデル。Rust の `ZoomDownloaderApp` は、ここの `DApp` と同じ形の和型で状態を持ち、
  `dstep` のとおりに遷移する（Rust の GUI の状態の、仕様に当たる）。
- 外から読む項目（`AppState.App`・`AppState.Env`）への対応は `flat`。出来事が起こり得る条件は `AppState.enabled`。
- 照合用の表（`vectors/app_trace.tsv`）は、`AppTrace.lean` が `dstep`・`flat`・`enabled` から作る。

対象（Rust）:
- `src/gui/mod.rs` の `ZoomDownloaderApp`（状態の型）
- `src/gui/state.rs` の `apply_message`（メッセージによる遷移。ダウンロードの終了とエラーの処理を含む）と
  `on_credentials_edited`
- `src/gui/actions.rs` の `start_authentication` / `complete_authentication` / `sign_out` / `restore_session` /
  `fetch_recordings` / `start_download` / `pause_download` / `resume_download` / `cancel_download` /
  `retry_last_operation`
- `src/gui/config_io.rs` の `load_config_from`

状態の型（矛盾した組合せを、値として書けない）:
- ダウンロードの状態は 1 つの和型（`DownloadPhase`）。3 つの bool と制御のハンドルは、そこから決まる。
- 認証の状態も 1 つの和型（`AuthPhase`）。「認証中かつ認証済み」は書けない。
  認証 URL と認可コードを持つのは、コード待ちのときだけ。
- 画面は認証の状態で添字づけた型（`ScreenD`）。録画リストの画面は、認証済みのときにしか作れない。
  リトライできる操作は、エラー画面の値が持つ。
- 「設定を読み込んだか」は持たない（「認証」タブを出すかどうかは、資格情報が揃っているかどうかで決まる）。
- 認証 URL の生成・認可コードの交換・検索は、動いているかどうかの印で持つ（それぞれ同時に 1 つまで）。
  ダウンロードも同時に 1 つまで（`DownloadPhase` は 1 つ）。印は、ボタンの有効・無効と、関数の入口の確認に使う。
  保存済みセッションの復元だけは、同時にいくつでも動く（数で持つ）。

遷移の要点:
- 処理中の印は、その処理の結果の出来事でだけ下りる。
- エラーは、どの操作のエラーかで扱いを分ける（ダウンロードを終わらせるのはダウンロードのエラーだけ、
  検索中を解くのは検索のエラーだけ）。認証の状態は、どの操作のエラーでも変わらない（コード待ちは解けない）。
- 認証 URL の生成は、認証済みでなければ始められる（コード待ちの画面からは、認証 URL を作り直せる）。
  認証済みなら、始まらない。
- 認証 URL が届いたら、認証済みなら使わない。それ以外は、届いた URL のコード待ちになり、認可コードの欄は空から始まる
  （前の URL で得た認可コードは、新しい URL のフローでは使えない）。
- 録画リストの画面へ行く遷移は、認証済みでなければ認証画面にする。

定理の構成:
1. 型の作りから従う性質（`flat d` について。到達可能性によらない）
2. 遷移（`dstep`）そのものの性質
3. 到達可能な状態（起動直後から、起こり得る出来事だけで到達できる状態）についての性質
4. 以前の実装で反例になっていた操作の列での確認
5. 差分のレビューで見つかった操作の列での確認
-/

import ZvmSpec.AppState

namespace ZvmSpec.AppDesign

open ZvmSpec.Control (ControlState applyOp)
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

end DownloadPhase

/-- 認証の状態 -/
inductive AuthPhase where
  /-- 未認証（認証 URL も認可コードも持たない） -/
  | signedOut
  /-- 認証 URL を表示して、認可コードの入力を待っている。`code` は認可コードの欄が空でないか -/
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

def hasAuthCode : AuthPhase → Bool
  | .awaitingCode code => code
  | _ => false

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
  | _, .signedOut, .recordings => .auth
  | _, .awaitingCode _, .recordings => .auth

/-- 録画リストの画面。認証済みでなければ認証画面 -/
def recordingsOrAuth : (a : AuthPhase) → ScreenD a
  | .signedIn => .recordings
  | .signedOut => .auth
  | .awaitingCode _ => .auth

end ScreenD

/-! ## 状態 -/

/-- アプリの状態 -/
structure DApp where
  auth : AuthPhase
  screen : ScreenD auth
  credsFilled : Bool
  download : DownloadPhase
  /-- 認証 URL の生成が動いている -/
  authUrlRequested : Bool
  /-- 認可コードの交換が動いている -/
  exchanging : Bool
  /-- 検索が動いている -/
  searching : Bool
  recordings : Bool
  hasSelection : Bool
  hasDownloadLog : Bool

/-- アプリと、アプリが数えていないバックグラウンドの処理 -/
structure DSys where
  app : DApp
  /-- 保存済みセッションの復元（結果がまだ処理されていないものの数。単一実行ではない） -/
  pendingRestore : Nat

/-- 起動直後のアプリ -/
def DApp.init : DApp where
  auth := .signedOut
  screen := .config
  credsFilled := false
  download := .idle
  authUrlRequested := false
  exchanging := false
  searching := false
  recordings := false
  hasSelection := false
  hasDownloadLog := false

/-- 起動直後 -/
def DSys.init : DSys := { app := DApp.init, pendingRestore := 0 }

/-- 認証の状態を変える（画面は移し替える） -/
def DApp.setAuth (a : DApp) (b : AuthPhase) : DApp :=
  { a with auth := b, screen := a.screen.cast b }

/-- 画面だけを変える -/
def DApp.setScreen (a : DApp) (s : ScreenD a.auth) : DApp := { a with screen := s }

/-! ## 外から読む項目への写像 -/

/-- 状態を、外から読む項目（`AppState.Sys`）に写す -/
def flat (d : DSys) : Sys where
  app :=
    { screen := d.app.screen.toScreen
      credsFilled := d.app.credsFilled
      hasAuthCode := d.app.auth.hasAuthCode
      isAuthenticating := d.app.auth.isAuthenticating
      isDownloading := d.app.download.isDownloading
      isSearching := d.app.searching
      isPaused := d.app.download.isPaused
      isCancelling := d.app.download.isCancelling
      control := d.app.download.control
      authSession := d.app.auth.authSession
      authUrlRequested := d.app.authUrlRequested
      exchanging := d.app.exchanging
      recordings := d.app.recordings
      hasSelection := d.app.hasSelection
      hasDownloadLog := d.app.hasDownloadLog
      errorRetry := d.app.screen.retry }
  env :=
    -- 復元のほかは、アプリの印から決まる（アプリが知らない処理は動いていない）
    { pendingAuthUrl := if d.app.authUrlRequested then 1 else 0
      pendingExchange := if d.app.exchanging then 1 else 0
      pendingSearch := if d.app.searching then 1 else 0
      pendingRestore := d.pendingRestore
      pendingDownload := if d.app.download.isDownloading then 1 else 0 }

/-! ## 1. 型の作りから従う性質（到達可能性によらない） -/

/-- 認証中と認証済みは同時に成り立たない -/
theorem flat_authExclusive (d : DSys) :
    ¬ ((flat d).app.isAuthenticating = true ∧ (flat d).app.authSession = true) := by
  obtain ⟨⟨auth, _, _, _, _, _, _, _, _, _⟩, _⟩ := d
  cases auth <;> simp [flat, AuthPhase.isAuthenticating, AuthPhase.authSession]

/-- 録画リストの画面は、認証済みのときだけ -/
theorem flat_recordingsNeedsSession (d : DSys) :
    (flat d).app.screen = .recordings → (flat d).app.authSession = true := by
  obtain ⟨⟨auth, screen, _, _, _, _, _, _, _, _⟩, _⟩ := d
  cases screen <;> simp [flat, ScreenD.toScreen, AuthPhase.authSession]

/-- 「認証」タブが出る ⇔ 資格情報が揃っている -/
theorem flat_authTab_iff_credsFilled (d : DSys) :
    enabled (flat d) (.clickTab .auth) = true ↔ d.app.credsFilled = true :=
  Iff.rfl

/--
見失ったダウンロードのバッチはない:
ダウンロードのバッチが動いている ⇔ アプリが制御のハンドルを持っている ⇔ ダウンロード中である
-/
theorem flat_noOrphan (d : DSys) :
    (0 < (flat d).env.pendingDownload ↔ (flat d).app.control.isSome = true) ∧
    ((flat d).app.control.isSome = true ↔ (flat d).app.isDownloading = true) := by
  obtain ⟨⟨_, _, _, download, _, _, _, _, _, _⟩, _⟩ := d
  cases download <;> simp [flat, DownloadPhase.isDownloading, DownloadPhase.control]

/-- 同時に動くダウンロードのバッチは 1 つまで -/
theorem flat_singleBatch (d : DSys) : (flat d).env.pendingDownload ≤ 1 := by
  simp only [flat]
  split <;> omega

/-- 認証 URL の生成は、同時に 1 つまで -/
theorem flat_singleAuthUrlRequest (d : DSys) : (flat d).env.pendingAuthUrl ≤ 1 := by
  simp only [flat]
  split <;> omega

/-- 認可コードの交換は、同時に 1 つまで -/
theorem flat_singleExchange (d : DSys) : (flat d).env.pendingExchange ≤ 1 := by
  simp only [flat]
  split <;> omega

/-- 検索は、同時に 1 つまで -/
theorem flat_singleSearch (d : DSys) : (flat d).env.pendingSearch ≤ 1 := by
  simp only [flat]
  split <;> omega

/-- 処理が動いている ⇔ アプリの印が立っている（アプリが知らないまま動いている処理はない） -/
theorem flat_pending_iff_flag (d : DSys) :
    (0 < (flat d).env.pendingAuthUrl ↔ (flat d).app.authUrlRequested = true) ∧
    (0 < (flat d).env.pendingExchange ↔ (flat d).app.exchanging = true) ∧
    (0 < (flat d).env.pendingSearch ↔ (flat d).app.isSearching = true) ∧
    (0 < (flat d).env.pendingDownload ↔ (flat d).app.isDownloading = true) := by
  obtain ⟨⟨_, _, _, download, req, exch, sr, _, _, _⟩, _⟩ := d
  cases download <;> cases req <;> cases exch <;> cases sr <;>
    simp [flat, DownloadPhase.isDownloading]

/-- フラグどうしの関係は、どの状態でも成り立つ -/
theorem flat_flags_consistent (d : DSys) :
    let s := flat d
    (s.app.isPaused = true → s.app.isDownloading = true) ∧
    (s.app.isCancelling = true → s.app.isDownloading = true) ∧
    ¬ (s.app.isPaused = true ∧ s.app.isCancelling = true) ∧
    (s.app.isDownloading = true ↔ s.app.control.isSome = true) ∧
    (∀ c, s.app.control = some c → c = expectedControl s.app) ∧
    (s.app.isSearching = true → 0 < s.env.pendingSearch) := by
  obtain ⟨⟨auth, screen, _, download, _, _, searching, _, _, _⟩, _⟩ := d
  cases auth <;> cases download <;> cases searching <;>
    simp [flat, DownloadPhase.isDownloading, DownloadPhase.isPaused, DownloadPhase.isCancelling,
      DownloadPhase.control, expectedControl]

/--
使われない値は持たない:
コード待ちでなければ、認可コードはない（認可コードを持つのは、コード待ちのときだけ。認証 URL も同じ）。
エラー画面でなければ、リトライの操作はない。
-/
theorem flat_unused_values_absent (d : DSys) :
    ((flat d).app.isAuthenticating = false → (flat d).app.hasAuthCode = false) ∧
    ((flat d).app.screen ≠ .error → (flat d).app.errorRetry = none) := by
  obtain ⟨⟨auth, screen, _, _, _, _, _, _, _, _⟩, _⟩ := d
  cases auth <;> cases screen <;>
    simp [flat, AuthPhase.isAuthenticating, AuthPhase.hasAuthCode, ScreenD.toScreen,
      ScreenD.retry]

/--
ダウンロードの 3 つの bool と制御のハンドルの組合せ（2 × 2 × 2 × 4 = 32 通り）のうち、
型が表すのは 4 通りだけで、それはフラグどうしの関係を満たす組合せとちょうど一致する。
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

/--
外から読む項目は、状態を過不足なく決める（`flat` は単射）。
照合テストが項目をすべて比べることは、状態そのものを比べることと同じ。
-/
theorem flat_injective (d₁ d₂ : DSys) (h : flat d₁ = flat d₂) : d₁ = d₂ := by
  obtain ⟨⟨auth₁, screen₁, cf₁, dl₁, req₁, exch₁, sr₁, rec₁, sel₁, hl₁⟩, pr₁⟩ := d₁
  obtain ⟨⟨auth₂, screen₂, cf₂, dl₂, req₂, exch₂, sr₂, rec₂, sel₂, hl₂⟩, pr₂⟩ := d₂
  simp only [flat, Sys.mk.injEq, App.mk.injEq, Env.mk.injEq] at h
  obtain ⟨⟨hscreen, hcf, hcode, hauthing, -, hsr, -, -, hctl, hses, hreq, hexch, hrec, hsel,
    hhl, hretry⟩, -, -, -, hpr, -⟩ := h
  have hauth : auth₁ = auth₂ := by
    cases auth₁ <;> cases auth₂ <;>
      simp_all [AuthPhase.hasAuthCode, AuthPhase.isAuthenticating, AuthPhase.authSession]
  subst hauth
  have hscr : screen₁ = screen₂ := by
    cases screen₁ <;> cases screen₂ <;> simp_all [ScreenD.toScreen, ScreenD.retry]
  have hdl : dl₁ = dl₂ := by
    cases dl₁ <;> cases dl₂ <;> simp_all [DownloadPhase.control]
  subst hscr hdl hcf hsr hreq hexch hrec hsel hhl hpr
  rfl

/-! ## 遷移 -/

/--
認証 URL の生成を始める（同時に 1 つまで。動いていれば、何も変わらない）。
認証済みなら、始めない（届いた URL を使うところがない）。未認証でも、コード待ちでも始められる。
-/
def DApp.requestAuthUrl (a : DApp) : DApp :=
  match a.auth with
  | .signedIn => a
  | _ => { a with authUrlRequested := true }

/--
認可コードの交換を始める（同時に 1 つまで。動いていれば、何も変わらない）。
始めるのは、コード待ちで、認可コードが入っているときだけ。
-/
def DApp.startExchange (a : DApp) : DApp :=
  match a.auth with
  | .awaitingCode true => { a with exchanging := true }
  | _ => a

/--
エラーの処理。どの操作のエラーかで扱いを分ける。認証 URL の生成と交換の印は、呼び出す側が下ろす。
認証の状態は変えない（コード待ちは、どの操作のエラーでも解けない。認証 URL と認可コードは、そのまま使える）。
-/
def onError (d : DSys) (source : Retry) : DSys :=
  { d with
    app :=
      { auth := d.app.auth
        screen := .error (some source)
        credsFilled := d.app.credsFilled
        -- ダウンロードを終わらせるのは、ダウンロードのエラーだけ
        download := if source = .download then .idle else d.app.download
        authUrlRequested := d.app.authUrlRequested
        exchanging := d.app.exchanging
        -- 検索中を解くのは、検索のエラーだけ
        searching := if source = .fetchRecordings then false else d.app.searching
        recordings := d.app.recordings
        hasSelection := d.app.hasSelection
        hasDownloadLog := d.app.hasDownloadLog } }

/-- 検索を始める（日付が妥当で、認証済みで、検索中でないときだけ） -/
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
          authUrlRequested := d.app.authUrlRequested
          exchanging := d.app.exchanging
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
        authUrlRequested := d.app.authUrlRequested
        exchanging := d.app.exchanging
        searching := d.app.searching
        recordings := d.app.recordings
        hasSelection := d.app.hasSelection
        hasDownloadLog := true } }

/-- エラー画面の「リトライ」 -/
def retryD (d : DSys) (datesOk : Bool) : DSys :=
  match d.app.screen.retry with
  | none => d
  -- 認証画面にして、認証 URL の生成をやり直す（認証済みなら、画面が変わるだけ）
  | some .generateAuthUrl => { d with app := (d.app.setScreen .auth).requestAuthUrl }
  -- 認証画面にして、入力済みの認可コードで交換をやり直す（コード待ちで、認可コードが入っているときだけ始まる）
  | some .exchangeToken => { d with app := (d.app.setScreen .auth).startExchange }
  | some .fetchRecordings =>
    fetchRecordingsD { d with app := d.app.setScreen (ScreenD.recordingsOrAuth d.app.auth) } datesOk
  | some .download =>
    startDownloadD { d with app := d.app.setScreen (ScreenD.recordingsOrAuth d.app.auth) }

/-- 出来事 1 つによる遷移 -/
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
    -- 未認証で、資格情報が揃っているときだけ、保存済みセッションの復元を 1 つ起動する
    | .signedOut => if filled then { d1 with pendingRestore := d1.pendingRestore + 1 } else d1
    | _ => d1
  | .startAuth => { d with app := d.app.requestAuthUrl }
  | .editAuthCode nonEmpty =>
    match d.app.auth with
    | .awaitingCode _ => { d with app := d.app.setAuth (.awaitingCode nonEmpty) }
    | _ => d
  | .completeAuth => { d with app := d.app.startExchange }
  | .signOut => { d with app := d.app.setAuth .signedOut }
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
    let app : DApp := { d.app with authUrlRequested := false }
    match d.app.auth with
    -- 認証済みなら、届いた URL は使わない
    | .signedIn => { d with app := app }
    -- それ以外は、届いた URL のコード待ちにする。前の URL で得た認可コードは、新しい URL のフローでは使えないので、
    -- 認可コードの欄は空から始める（コード待ちのときに届いた場合も同じ。URL の中身はモデルにない。
    -- 実装は、表示中の URL を届いたものに置き換える）
    | _ => { d with app := app.setAuth (.awaitingCode false) }
  | .authUrlFailed =>
    onError { d with app := { d.app with authUrlRequested := false } } .generateAuthUrl
  | .authComplete =>
    let app : DApp := { d.app with exchanging := false }
    { d with app := (app.setAuth .signedIn).setScreen .recordings }
  | .exchangeFailed => onError { d with app := { d.app with exchanging := false } } .exchangeToken
  | .sessionRestored =>
    let d1 : DSys := { d with pendingRestore := d.pendingRestore - 1 }
    match d.app.auth with
    | .signedOut => { d1 with app := d1.app.setAuth .signedIn }
    | _ => d1
  | .restoreNothing => { d with pendingRestore := d.pendingRestore - 1 }
  | .recordingsLoaded => { d with app := { d.app with recordings := true, searching := false } }
  | .searchFailed => onError d .fetchRecordings
  | .downloadProgress => { d with app := { d.app with hasDownloadLog := true } }
  | .downloadComplete => finishBatch d
  | .downloadCancelled => finishBatch d
  | .downloadFailed => onError d .download

/-! ## 到達可能な状態 -/

/-- 出来事の列を、起こり得るものだけ順に適用する（起こり得ない出来事があれば `none`） -/
def runFrom (d : DSys) : List Event → Option DSys
  | [] => some d
  | e :: rest => if enabled (flat d) e then runFrom (dstep d e) rest else none

/-- 起動直後から出来事の列を適用する -/
def run (events : List Event) : Option DSys := runFrom DSys.init events

/-- 到達可能な状態: 起動直後から、起こり得る出来事だけで到達できる状態 -/
inductive Reachable : DSys → Prop where
  | init : Reachable DSys.init
  | step {d : DSys} (e : Event) :
    Reachable d → enabled (flat d) e = true → Reachable (dstep d e)

/-- 到達可能な状態から `runFrom` で進んだ先も到達可能 -/
theorem reachable_of_runFrom (events : List Event) (d t : DSys) (hd : Reachable d)
    (h : runFrom d events = some t) : Reachable t := by
  induction events generalizing d with
  | nil =>
    simp only [runFrom, Option.some.injEq] at h
    exact h ▸ hd
  | cons e rest ih =>
    simp only [runFrom] at h
    split at h
    · rename_i he
      exact ih (dstep d e) (Reachable.step e hd he) h
    · exact absurd h (by simp)

/-- `run` が返す状態は到達可能 -/
theorem reachable_of_run (events : List Event) (d : DSys) (h : run events = some d) :
    Reachable d :=
  reachable_of_runFrom events DSys.init d Reachable.init h

/-! ## 2. 遷移（`dstep`）そのものの性質 -/

/-! ### 証明用の道具 -/

/-- 遷移の定義を展開する -/
local macro "dstep_simp" : tactic => `(tactic|
  simp_all [dstep, enabled, flat, onError, fetchRecordingsD, startDownloadD, finishBatch, retryD,
    DApp.requestAuthUrl, DApp.startExchange, DApp.setAuth, DApp.setScreen, ScreenD.cast,
    ScreenD.recordingsOrAuth, ScreenD.toScreen, ScreenD.retry, DownloadPhase.isDownloading,
    DownloadPhase.isPaused, DownloadPhase.isCancelling, DownloadPhase.control,
    AuthPhase.authSession, AuthPhase.isAuthenticating, AuthPhase.hasAuthCode,
    Env.pending, Event.finishes])

/--
状態を必要なところまで場合分けして、`c` で閉じる（場合分けは、`c` で閉じなかったときだけ進める）。
引数は、認証の状態、画面、ダウンロードの状態、検索中の印、録画リストの有無。
-/
local macro "split_state " a:ident s:ident dl:ident sr:ident rec:ident " => " c:tacticSeq : tactic =>
  `(tactic|
    first
    | ($c)
    | (rcases $a:ident with _ | ⟨_ | _⟩ | _ <;> cases $s:ident <;>
        first
        | ($c)
        | (cases $dl:ident <;> cases $sr:ident <;> cases $rec:ident <;> ($c))))

/--
「リトライ」の場合分け。エラー画面なら、リトライの操作と状態を場合分けして、`c` で閉じる。
ほかの画面では何も変わらないので、そのまま `c` で閉じる。
引数は `split_state` のものと、日付の検証の結果 `b`。
-/
local macro "split_retry " a:ident s:ident dl:ident sr:ident rec:ident b:ident " => "
    c:tacticSeq : tactic =>
  `(tactic|
    cases $s:ident with
    | error r =>
      rcases r with _ | (_ | _ | _ | _) <;> rcases $a:ident with _ | ⟨_ | _⟩ | _ <;>
        first
        | ($c)
        | (cases $b:ident <;> cases $dl:ident <;> cases $sr:ident <;> cases $rec:ident <;> ($c))
    | _ => ($c))

/-- 印が変わっていないなら、「偽だった印が真になった」は起こらない -/
local macro "flag_same" : tactic =>
  `(tactic| (intro h0 h1; exact absurd (h0.symm.trans h1) Bool.false_ne_true))

/-! ### エラーは、どの操作のものかで扱いを分ける -/

/-- ダウンロードのエラーでなければ、ダウンロードの状態は変わらない -/
theorem onError_download (d : DSys) (source : Retry) (h : source ≠ .download) :
    (onError d source).app.download = d.app.download := by
  simp [onError, h]

/-- 検索のエラーでなければ、検索中の印は変わらない -/
theorem onError_searching (d : DSys) (source : Retry) (h : source ≠ .fetchRecordings) :
    (onError d source).app.searching = d.app.searching := by
  simp [onError, h]

/-- エラーの処理は、認証の状態を変えない -/
theorem onError_keeps_auth (d : DSys) (source : Retry) :
    (onError d source).app.auth = d.app.auth :=
  rfl

/--
処理の失敗は、どの操作のものでも、認証の状態を変えない
（コード待ちは解けない。認可コードの交換が失敗した後も、同じ認証 URL のフローで、認可コードを直して送り直せる）。
-/
theorem failures_keep_auth (d : DSys) :
    (dstep d .authUrlFailed).app.auth = d.app.auth ∧
    (dstep d .exchangeFailed).app.auth = d.app.auth ∧
    (dstep d .searchFailed).app.auth = d.app.auth ∧
    (dstep d .downloadFailed).app.auth = d.app.auth :=
  ⟨rfl, rfl, rfl, rfl⟩

/-- 認証 URL の生成・認可コードの交換・検索の失敗は、ダウンロードの状態を変えない -/
theorem other_errors_keep_download (d : DSys) :
    (dstep d .authUrlFailed).app.download = d.app.download ∧
    (dstep d .exchangeFailed).app.download = d.app.download ∧
    (dstep d .searchFailed).app.download = d.app.download :=
  ⟨rfl, rfl, rfl⟩

/-- 認証 URL の生成・認可コードの交換・ダウンロードの失敗は、検索中の印を変えない -/
theorem other_errors_keep_searching (d : DSys) :
    (dstep d .authUrlFailed).app.searching = d.app.searching ∧
    (dstep d .exchangeFailed).app.searching = d.app.searching ∧
    (dstep d .downloadFailed).app.searching = d.app.searching :=
  ⟨rfl, rfl, rfl⟩

/-- 処理の失敗が届くと、その処理の「リトライ」を持つエラー画面になる -/
theorem failure_shows_retry (d : DSys) :
    ((flat (dstep d .authUrlFailed)).app.screen = .error ∧
      (flat (dstep d .authUrlFailed)).app.errorRetry = some .generateAuthUrl) ∧
    ((flat (dstep d .exchangeFailed)).app.screen = .error ∧
      (flat (dstep d .exchangeFailed)).app.errorRetry = some .exchangeToken) ∧
    ((flat (dstep d .searchFailed)).app.screen = .error ∧
      (flat (dstep d .searchFailed)).app.errorRetry = some .fetchRecordings) ∧
    ((flat (dstep d .downloadFailed)).app.screen = .error ∧
      (flat (dstep d .downloadFailed)).app.errorRetry = some .download) :=
  ⟨⟨rfl, rfl⟩, ⟨rfl, rfl⟩, ⟨rfl, rfl⟩, ⟨rfl, rfl⟩⟩

/-! ### 同時に 1 つまで（関数の入口での確認） -/

/-- 認証 URL の生成中の「認証開始」は、何も変えない -/
theorem startAuth_noop_while_requested (d : DSys) (h : d.app.authUrlRequested = true) :
    dstep d .startAuth = d := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases h
  rcases auth with _ | ⟨_ | _⟩ | _ <;> rfl

/-- 認証済みの「認証開始」は、何も変えない（認証済みでは、認証 URL の生成は始まらない） -/
theorem startAuth_noop_when_signedIn (d : DSys) (h : d.app.auth = .signedIn) :
    dstep d .startAuth = d := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases h
  rfl

/-- 認可コードの交換中の「認証完了」は、何も変えない -/
theorem completeAuth_noop_while_exchanging (d : DSys) (h : d.app.exchanging = true) :
    dstep d .completeAuth = d := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases h
  rcases auth with _ | ⟨_ | _⟩ | _ <;> rfl

/-- 検索中の「検索実行」は、何も変えない -/
theorem search_noop_while_searching (d : DSys) (datesOk : Bool) (h : d.app.searching = true) :
    dstep d (.search datesOk) = d := by
  simp [dstep, fetchRecordingsD, h]

/-- ダウンロード中の「ダウンロード」は、何も変えない（2 つ目のバッチは始まらない） -/
theorem startDownload_noop_while_downloading (d : DSys) (h : d.app.download ≠ .idle) :
    dstep d .startDownload = d := by
  simp [dstep, startDownloadD, h]

/-- 「認証開始」を 2 回続けても、1 回と同じ -/
theorem startAuth_idempotent (d : DSys) :
    dstep (dstep d .startAuth) .startAuth = dstep d .startAuth := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  rcases auth with _ | ⟨_ | _⟩ | _ <;> rfl

/-- 「認証完了」を 2 回続けても、1 回と同じ -/
theorem completeAuth_idempotent (d : DSys) :
    dstep (dstep d .completeAuth) .completeAuth = dstep d .completeAuth := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  rcases auth with _ | ⟨_ | _⟩ | _ <;> rfl

/-- 「検索実行」を 2 回続けても、1 回と同じ -/
theorem search_idempotent (d : DSys) (datesOk : Bool) :
    dstep (dstep d (.search datesOk)) (.search datesOk) = dstep d (.search datesOk) := by
  simp only [dstep, fetchRecordingsD]
  split <;> simp_all

/-- 「ダウンロード」を 2 回続けても、1 回と同じ -/
theorem startDownload_idempotent (d : DSys) :
    dstep (dstep d .startDownload) .startDownload = dstep d .startDownload := by
  simp only [dstep, startDownloadD]
  split <;> simp_all

/-! ### 処理が始まるのは、始める操作で、条件を満たすときだけ -/

set_option maxHeartbeats 1000000 in
/--
処理中の印が立つ（動いていなかった処理が始まる）のは、その処理を始める操作のときだけ
（出来事が起こり得るかどうかによらない）。
検索は、日付の検証に通ったときだけ始まる。
-/
theorem starts_only_by_request (d : DSys) (e : Event) :
    ((flat d).app.authUrlRequested = false → (flat (dstep d e)).app.authUrlRequested = true →
      e = .startAuth ∨ ∃ b, e = .retry b) ∧
    ((flat d).app.exchanging = false → (flat (dstep d e)).app.exchanging = true →
      e = .completeAuth ∨ ∃ b, e = .retry b) ∧
    ((flat d).app.isSearching = false → (flat (dstep d e)).app.isSearching = true →
      e = .search true ∨ e = .retry true) ∧
    ((flat d).app.isDownloading = false → (flat (dstep d e)).app.isDownloading = true →
      e = .startDownload ∨ ∃ b, e = .retry b) := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  refine ⟨?_, ?_, ?_, ?_⟩ <;>
    cases e with
    | retry datesOk =>
      first
      | (intro _ _; exact Or.inr ⟨_, rfl⟩)
      | (split_retry auth screen dl sr rec datesOk =>
          first
          | flag_same
          | (intro _ _; exact Or.inr rfl)
          | (intro _ h1; cases h1; done)
          | (intro h0 _; cases h0; done))
    | _ =>
      (try (rename_i arg; cases arg)) <;>
        first
        | (intro _ _; exact Or.inl rfl)
        | (split_state auth screen dl sr rec =>
            first
            | flag_same
            | (intro _ h1; cases h1; done)
            | (intro h0 _; cases h0; done))

set_option maxHeartbeats 1000000 in
/--
処理が始まるのは、条件を満たすときだけ（「リトライ」から始まる場合も同じ）:
- 認証 URL の生成: 認証済みでない
- 認可コードの交換: コード待ちで、認可コードが入っている
- 検索: 認証済み
- ダウンロード: 認証済みで、録画リストがある
-/
theorem starts_only_when_allowed (d : DSys) (e : Event) :
    ((flat d).app.authUrlRequested = false → (flat (dstep d e)).app.authUrlRequested = true →
      (flat (dstep d e)).app.authSession = false) ∧
    ((flat d).app.exchanging = false → (flat (dstep d e)).app.exchanging = true →
      (flat (dstep d e)).app.isAuthenticating = true ∧ (flat (dstep d e)).app.hasAuthCode = true) ∧
    ((flat d).app.isSearching = false → (flat (dstep d e)).app.isSearching = true →
      (flat (dstep d e)).app.authSession = true) ∧
    ((flat d).app.isDownloading = false → (flat (dstep d e)).app.isDownloading = true →
      (flat (dstep d e)).app.authSession = true ∧ (flat (dstep d e)).app.recordings = true) := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  refine ⟨?_, ?_, ?_, ?_⟩ <;>
    cases e with
    | retry datesOk =>
      split_retry auth screen dl sr rec datesOk =>
        first
        | flag_same
        | (intro _ _; exact ⟨rfl, rfl⟩)
        | (intro _ _; rfl)
        | (intro _ h1; cases h1; done)
        | (intro h0 _; cases h0; done)
    | _ =>
      (try (rename_i arg; cases arg)) <;>
        split_state auth screen dl sr rec =>
          first
          | flag_same
          | (intro _ _; exact ⟨rfl, rfl⟩)
          | (intro _ _; rfl)
          | (intro _ h1; cases h1; done)
          | (intro h0 _; cases h0; done)

set_option maxHeartbeats 1000000 in
/--
保存済みセッションの復元が始まる（動いている数が増える）のは、未認証（コード待ちでもない）のときに、
資格情報が揃った設定を読み込んだときだけ。
-/
theorem restore_starts_only_by_loadConfig (d : DSys) (e : Event)
    (h : (flat d).env.pendingRestore < (flat (dstep d e)).env.pendingRestore) :
    e = .loadConfig true ∧ (flat d).app.authSession = false ∧
      (flat d).app.isAuthenticating = false := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases e with
  | retry datesOk =>
    split_retry auth screen dl sr rec datesOk =>
      exact absurd h (Nat.lt_irrefl _)
  | _ =>
    (try (rename_i arg; cases arg)) <;>
      split_state auth screen dl sr rec =>
        first
        | exact absurd h (Nat.lt_irrefl _)
        | exact absurd h (Nat.not_lt.mpr (Nat.sub_le _ _))
        | exact ⟨rfl, rfl, rfl⟩

/-! ### 処理の数は、その処理の結果の出来事でだけ減る -/

/--
動いている処理の数は、その処理の結果でない出来事では減らない
（処理中の印が下りるのは、その処理の結果の出来事だけ。出来事が起こり得るかどうかによらない）。
-/
theorem pending_drops_only_by_result (d : DSys) (e : Event) (j : Job) (h : e.finishes ≠ some j) :
    (flat d).env.pending j ≤ (flat (dstep d e)).env.pending j := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases e <;> (try (rename_i arg; cases arg)) <;> cases j <;>
    first
    | exact Nat.le_refl _
    | exact absurd rfl h
    | (rcases auth with _ | ⟨_ | _⟩ | _ <;> exact Nat.le_refl _)
    | grind [dstep, flat, Env.pending, onError, fetchRecordingsD, startDownloadD, finishBatch, retryD,
        DApp.requestAuthUrl, DApp.startExchange, DApp.setAuth, DApp.setScreen, ScreenD.retry,
        DownloadPhase.isDownloading, AuthPhase.authSession]

/-- 処理の結果の出来事は、その処理をちょうど 1 つ終わらせる -/
theorem result_finishes_one (d : DSys) (e : Event) (j : Job) (h : e.finishes = some j)
    (he : enabled (flat d) e = true) :
    (flat (dstep d e)).env.pending j + 1 = (flat d).env.pending j := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases e <;> simp only [Event.finishes, Option.some.injEq, reduceCtorEq] at h <;> subst h <;>
    cases auth <;> cases dl <;> first | (dstep_simp; done) | (dstep_simp; omega)

/-- 処理の結果の出来事が起こり得るのは、その処理が動いているときだけ -/
theorem result_needs_pending (d : DSys) (e : Event) (j : Job) (h : e.finishes = some j)
    (he : enabled (flat d) e = true) : 0 < (flat d).env.pending j := by
  have := result_finishes_one d e j h he
  omega

/-- 処理中の印が下りるのは、その処理の結果の出来事だけ -/
theorem flags_cleared_only_by_result (d : DSys) (e : Event) :
    ((flat d).app.authUrlRequested = true → (flat (dstep d e)).app.authUrlRequested = false →
      e.finishes = some .authUrl) ∧
    ((flat d).app.exchanging = true → (flat (dstep d e)).app.exchanging = false →
      e.finishes = some .exchange) ∧
    ((flat d).app.isSearching = true → (flat (dstep d e)).app.isSearching = false →
      e.finishes = some .search) ∧
    ((flat d).app.isDownloading = true → (flat (dstep d e)).app.isDownloading = false →
      e.finishes = some .download) := by
  refine ⟨?_, ?_, ?_, ?_⟩ <;> intro h1 h2 <;> refine Decidable.byContradiction fun hne => ?_
  · have := pending_drops_only_by_result d e .authUrl hne
    simp only [flat, Env.pending] at this h1 h2
    simp [h1, h2] at this
  · have := pending_drops_only_by_result d e .exchange hne
    simp only [flat, Env.pending] at this h1 h2
    simp [h1, h2] at this
  · have := pending_drops_only_by_result d e .search hne
    simp only [flat, Env.pending] at this h1 h2
    simp [h1, h2] at this
  · have := pending_drops_only_by_result d e .download hne
    simp only [flat, Env.pending] at this h1 h2
    simp [h1, h2] at this

/-! ### 認証 -/

/-- 認証済みのときに認証 URL が届いても、認証の状態は変わらない（生成中の印だけが下りる） -/
theorem authUrlGenerated_keeps_signedIn (d : DSys) (h : d.app.auth = .signedIn) :
    dstep d .authUrlGenerated = { d with app := { d.app with authUrlRequested := false } } := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases h
  rfl

/--
認証済みでないときに認証 URL が届くと、その URL のコード待ちになり、認可コードの欄は空になる
（コード待ちのときに届いた場合も同じ。前の URL で得た認可コードは、新しい URL のフローでは使えない）。
生成中の印は下りる。画面は変わらない。
-/
theorem authUrlGenerated_awaits_with_empty_code (d : DSys) (h : d.app.auth ≠ .signedIn) :
    (dstep d .authUrlGenerated).app.auth = .awaitingCode false ∧
    (dstep d .authUrlGenerated).app.authUrlRequested = false ∧
    (flat (dstep d .authUrlGenerated)).app.screen = (flat d).app.screen := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  rcases auth with _ | ⟨_ | _⟩ | _
  · cases screen <;> exact ⟨rfl, rfl, rfl⟩
  · cases screen <;> exact ⟨rfl, rfl, rfl⟩
  · cases screen <;> exact ⟨rfl, rfl, rfl⟩
  · exact absurd rfl h

/-! ### 録画リストの画面へ行く遷移 -/

/--
未認証で、検索またはダウンロードの「リトライ」を押すと、認証画面になる。検索もダウンロードも始まらない。
-/
theorem retry_without_session (d : DSys) (datesOk : Bool)
    (hr : d.app.screen.retry = some .fetchRecordings ∨ d.app.screen.retry = some .download)
    (hs : d.app.auth.authSession = false) :
    (flat (dstep d (.retry datesOk))).app.screen = .auth ∧
    (dstep d (.retry datesOk)).app.searching = d.app.searching ∧
    (dstep d (.retry datesOk)).app.download = d.app.download := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases auth <;> cases screen <;> simp [ScreenD.retry, AuthPhase.authSession] at hr hs <;>
    rcases hr with rfl | rfl <;> cases datesOk <;> cases dl <;> exact ⟨rfl, rfl, rfl⟩

/-- 未認証で、進捗の画面でダウンロードが終わると、認証画面になる -/
theorem finish_on_progress_without_session (d : DSys)
    (hp : (flat d).app.screen = .progress) (hs : d.app.auth.authSession = false) :
    (flat (dstep d .downloadComplete)).app.screen = .auth ∧
    (flat (dstep d .downloadCancelled)).app.screen = .auth := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases auth <;> cases screen <;> dstep_simp

/-! ### ダウンロードの制御と終わり方 -/

/--
一時停止・再開・キャンセルの後のハンドルの制御状態は、`Control.applyOp` のとおり
（ハンドルを持っていなければ、持たないまま）。
-/
theorem control_follows_op (d : DSys) :
    (flat (dstep d .pause)).app.control = (flat d).app.control.map (applyOp · .pause) ∧
    (flat (dstep d .resume)).app.control = (flat d).app.control.map (applyOp · .resume) ∧
    (flat (dstep d .cancel)).app.control = (flat d).app.control.map (applyOp · .cancel) := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases dl <;> simp [dstep, flat, DownloadPhase.control, applyOp]

/--
ダウンロードが完了・キャンセルで終わると、ダウンロードのログが残る（「進捗」タブは出たまま）。
失敗で終わったときは、ログは変わらない。
-/
theorem finish_leaves_log (d : DSys) :
    (flat (dstep d .downloadComplete)).app.hasDownloadLog = true ∧
    (flat (dstep d .downloadCancelled)).app.hasDownloadLog = true ∧
    (flat (dstep d .downloadFailed)).app.hasDownloadLog = (flat d).app.hasDownloadLog :=
  ⟨rfl, rfl, rfl⟩

/-! ## 3. 到達可能な状態についての性質 -/

set_option maxHeartbeats 1000000 in
/-- 起こり得る出来事は、「選択があるなら、録画リストがある」を保つ -/
theorem selection_needs_recordings_step (d : DSys) (e : Event)
    (h : (flat d).app.hasSelection = true → (flat d).app.recordings = true)
    (he : enabled (flat d) e = true) :
    (flat (dstep d e)).app.hasSelection = true → (flat (dstep d e)).app.recordings = true := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases e <;> (try (rename_i arg; cases arg)) <;>
    first
    | exact h
    | (rcases auth with _ | ⟨_ | _⟩ | _ <;> exact h)
    | (cases auth <;> cases screen <;> first | exact h | (dstep_simp; done) | (dstep_simp; grind))

/--
到達可能なすべての状態で、選択があるなら、録画リストがある
（選択は表示された一覧からしか作れず、一覧は一度届くと消えない）。
このため、`enabled` の `.startDownload` にある「録画リストがある」は、到達可能な状態では「選択がある」から従う。
-/
theorem selection_needs_recordings (d : DSys) (h : Reachable d) :
    (flat d).app.hasSelection = true → (flat d).app.recordings = true := by
  induction h with
  | init => decide
  | step e _ he ih => exact selection_needs_recordings_step _ e ih he

set_option maxHeartbeats 1000000 in
/-- どの出来事も（起こり得るかどうかによらず）、「エラー画面なら、リトライの操作がある」を保つ -/
theorem error_screen_has_retry_step (d : DSys) (e : Event)
    (h : (flat d).app.screen = .error → (flat d).app.errorRetry.isSome = true) :
    (flat (dstep d e)).app.screen = .error → (flat (dstep d e)).app.errorRetry.isSome = true := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases e with
  | retry datesOk =>
    split_retry auth screen dl sr rec datesOk =>
      first
      | exact h
      | (intro hc; cases hc; done)
  | _ =>
    (try (rename_i arg; cases arg)) <;>
      split_state auth screen dl sr rec =>
        first
        | exact h
        | (intro hc; cases hc; done)
        | (intro _; rfl)
        | (dstep_simp; done)

/--
到達可能なすべての状態で、エラー画面なら、リトライの操作がある
（エラー画面に入るのは、エラーを処理したときだけで、そのとき必ずリトライの操作を持たせる）。
このため、`enabled` の `.retry` にある「リトライの操作がある」は、到達可能な状態では「エラー画面である」から従う。
-/
theorem error_screen_has_retry (d : DSys) (h : Reachable d) :
    (flat d).app.screen = .error → (flat d).app.errorRetry.isSome = true := by
  induction h with
  | init => decide
  | step e _ _ ih => exact error_screen_has_retry_step _ e ih

set_option maxHeartbeats 1000000 in
/-- 起こり得る出来事は、「進捗の画面なら、ダウンロード中か、ログがある」を保つ -/
theorem progress_screen_has_download_or_log_step (d : DSys) (e : Event)
    (h : (flat d).app.screen = .progress →
      (flat d).app.isDownloading = true ∨ (flat d).app.hasDownloadLog = true)
    (he : enabled (flat d) e = true) :
    (flat (dstep d e)).app.screen = .progress →
      (flat (dstep d e)).app.isDownloading = true ∨ (flat (dstep d e)).app.hasDownloadLog = true := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases e with
  | retry datesOk =>
    split_retry auth screen dl sr rec datesOk =>
      first
      | exact h
      | (intro hc; cases hc; done)
      | (intro _; exact Or.inl rfl)
  | _ =>
    (try (rename_i arg; cases arg)) <;>
      split_state auth screen dl sr rec =>
        first
        | exact h
        | (intro hc; cases hc; done)
        | (intro _; exact Or.inl rfl)
        | (intro _; exact Or.inr rfl)
        | (dstep_simp; done)

/--
到達可能なすべての状態で、進捗の画面なら、ダウンロード中か、ダウンロードのログがある
（「進捗」タブが出る条件と同じ。進捗の画面に、タブが出ていないまま居ることはない）。
-/
theorem progress_screen_has_download_or_log (d : DSys) (h : Reachable d) :
    (flat d).app.screen = .progress →
      (flat d).app.isDownloading = true ∨ (flat d).app.hasDownloadLog = true := by
  induction h with
  | init => decide
  | step e _ he ih => exact progress_screen_has_download_or_log_step _ e ih he

set_option maxHeartbeats 1000000 in
/-- 起こり得る出来事は、「認可コードの交換が動いているなら、コード待ち」を保つ -/
theorem exchanging_needs_awaitingCode_step (d : DSys) (e : Event)
    (h : (flat d).app.exchanging = true → (flat d).app.isAuthenticating = true)
    (he : enabled (flat d) e = true) :
    (flat (dstep d e)).app.exchanging = true → (flat (dstep d e)).app.isAuthenticating = true := by
  obtain ⟨⟨auth, screen, cf, dl, req, exch, sr, rec, sel, hl⟩, pr⟩ := d
  cases e with
  | retry datesOk =>
    split_retry auth screen dl sr rec datesOk =>
      first
      | exact h
      | (intro hc; cases hc; done)
      | (intro _; rfl)
      | (dstep_simp; done)
  | _ =>
    (try (rename_i arg; cases arg)) <;>
      split_state auth screen dl sr rec =>
        first
        | exact h
        | (intro hc; cases hc; done)
        | (intro _; rfl)
        | (dstep_simp; done)

/--
到達可能なすべての状態で、認可コードの交換が動いているなら、コード待ちである
（交換を始められるのはコード待ちのときだけ。交換が動いている間に、コード待ちでなくなる出来事は起こり得ない:
エラーではコード待ちが解けず、サインアウトは認証済みのときにしか押せず、セッションの復元はコード待ちの間は使わない）。
このため、交換の結果（成功・失敗）が届くのは、コード待ちのときだけ。
-/
theorem exchanging_needs_awaitingCode (d : DSys) (h : Reachable d) :
    (flat d).app.exchanging = true → (flat d).app.isAuthenticating = true := by
  induction h with
  | init => decide
  | step e _ he ih => exact exchanging_needs_awaitingCode_step _ e ih he

/-! ## 4. 以前の実装で反例になっていた操作の列

以前の実装のモデルでは、次の操作の列で、成り立ってほしい性質が破れた。
同じ操作の列を `dstep` に適用して、直した挙動になることを確かめる
（性質そのものは、上の 1〜3 がすべての状態・すべての到達可能な状態について示している）。
起こり得なくなった操作は、列から外して、「押せない」ことを確かめる。
照合用の表には、ここの列を歩行として載せる（`AppTrace.fixedWalks`）。
-/

/-- 録画を 1 件選んで、ダウンロードを始める -/
def startDownloadTrace : List Event :=
  [.loadConfig true, .sessionRestored, .clickTab .recordings, .search true, .recordingsLoaded,
   .setSelection true, .startDownload]

/--
ダウンロード中に、録画リストの画面で検索して、その検索が失敗する。
以前は、ここでアプリが制御のハンドルを手放して、動いているバッチを見失った。
-/
def orphanTrace : List Event :=
  startDownloadTrace ++ [.clickTab .recordings, .search true, .searchFailed]

/-- 検索が失敗しても、ダウンロードは続いていて、アプリは制御のハンドルを持っている -/
theorem orphanTrace_keeps_control :
    ∃ d, run orphanTrace = some d ∧ (flat d).app.errorRetry = some .fetchRecordings ∧
      (flat d).app.control = some .running ∧ (flat d).env.pendingDownload = 1 :=
  ⟨_, rfl, rfl, rfl, rfl⟩

/--
続けて、エラー画面から設定に戻り、録画リストの画面を開く。
以前は、ここで「ダウンロード」を押せて、2 つ目のバッチが始まった。
-/
def twoBatchesTrace : List Event := orphanTrace ++ [.backToConfig, .clickTab .recordings]

/-- 「ダウンロード」は押せない。押せたとしても、何も変わらない -/
theorem twoBatchesTrace_cannot_start_second :
    ∃ d, run twoBatchesTrace = some d ∧ (flat d).app.screen = .recordings ∧
      enabled (flat d) .startDownload = false ∧ dstep d .startDownload = d :=
  ⟨_, rfl, rfl, rfl, rfl⟩

/--
認証 URL の生成中に、保存済みセッションの復元で認証済みになり、その後で認証 URL が届く。
以前は、ここで「認証中かつ認証済み」になった。
-/
def authOverlapTrace : List Event :=
  [.loadConfig true, .clickTab .auth, .startAuth, .sessionRestored, .authUrlGenerated]

/-- 認証済みのまま。届いた認証 URL は使わない -/
theorem authOverlapTrace_stays_signedIn :
    ∃ d, run authOverlapTrace = some d ∧ (flat d).app.authSession = true ∧
      (flat d).app.isAuthenticating = false ∧ (flat d).app.authUrlRequested = false :=
  ⟨_, rfl, rfl, rfl, rfl⟩

/--
「認証開始」を押した直後。
以前は、ここでもう一度「認証開始」を押せて、認証 URL の生成が 2 つ動いた。
-/
def doubleAuthUrlTrace : List Event := [.loadConfig true, .clickTab .auth, .startAuth]

/-- 「認証開始」は押せない。押せたとしても、何も変わらない -/
theorem doubleAuthUrlTrace_cannot_start_second :
    ∃ d, run doubleAuthUrlTrace = some d ∧ (flat d).env.pendingAuthUrl = 1 ∧
      enabled (flat d) .startAuth = false ∧ dstep d .startAuth = d :=
  ⟨_, rfl, rfl, rfl, rfl⟩

/--
認可コードを入れて「認証完了」を押した直後。
以前は、ここでもう一度「認証完了」を押せて、認可コードの交換が 2 つ動いた。
-/
def doubleExchangeTrace : List Event :=
  [.loadConfig true, .restoreNothing, .clickTab .auth, .startAuth, .authUrlGenerated,
   .editAuthCode true, .completeAuth]

/-- 「認証完了」は押せない。押せたとしても、何も変わらない -/
theorem doubleExchangeTrace_cannot_start_second :
    ∃ d, run doubleExchangeTrace = some d ∧ (flat d).env.pendingExchange = 1 ∧
      enabled (flat d) .completeAuth = false ∧ dstep d .completeAuth = d :=
  ⟨_, rfl, rfl, rfl, rfl⟩

/-- 資格情報が空の設定を読み込む。以前は、ここで「認証」タブが出た -/
def emptyConfigTrace : List Event := [.loadConfig false]

/-- 「認証」タブは出ない -/
theorem emptyConfigTrace_hides_auth_tab :
    ∃ d, run emptyConfigTrace = some d ∧ enabled (flat d) (.clickTab .auth) = false :=
  ⟨_, rfl, rfl⟩

/--
検索中にサインアウトし、その検索が失敗して、エラー画面で「リトライ」を押す。
以前は、ここで未認証のまま録画リストの画面になった。
-/
def recordingsWithoutSessionTrace : List Event :=
  [.loadConfig true, .sessionRestored, .clickTab .recordings, .search true, .clickTab .auth,
   .signOut, .searchFailed, .retry true]

/-- 認証画面になる。検索は始まらない -/
theorem recordingsWithoutSessionTrace_goes_to_auth :
    ∃ d, run recordingsWithoutSessionTrace = some d ∧ (flat d).app.screen = .auth ∧
      (flat d).app.authSession = false ∧ (flat d).env.pendingSearch = 0 :=
  ⟨_, rfl, rfl, rfl, rfl⟩

/--
ダウンロード中にサインアウトし、進捗の画面でダウンロードが完了する。
以前は、ここで未認証のまま録画リストの画面になった。
-/
def recordingsWithoutSessionTrace2 : List Event :=
  startDownloadTrace ++ [.clickTab .auth, .signOut, .clickTab .progress, .downloadComplete]

/-- 認証画面になる -/
theorem recordingsWithoutSessionTrace2_goes_to_auth :
    ∃ d, run recordingsWithoutSessionTrace2 = some d ∧ (flat d).app.screen = .auth ∧
      (flat d).app.authSession = false :=
  ⟨_, rfl, rfl, rfl⟩

/-! ## 5. 差分のレビューで見つかった操作の列

反例を直した後の差分のレビュー（2026-12-19）で見つかった、認証のやり直しに関わる操作の列。
設計（`dstep`・`enabled`）を変えて直した。同じ操作の列で、直した挙動になることを確かめる
（性質そのものは、上の `failures_keep_auth`・`authUrlGenerated_awaits_with_empty_code`・
`startAuth_noop_when_signedIn`・`starts_only_when_allowed` が、すべての状態について示している）。
照合用の表には、ここの列を歩行として載せる（`AppTrace.reviewWalks`）。
-/

/--
認可コードを入れて「認証完了」を押し、交換が失敗して、エラー画面から「認証」タブを開く
（認可コードを打ち間違えた場合）。
以前は、交換の失敗でコード待ちが解けて、認証画面には「認証開始」しか出なかった
（認可コードを直して、同じ認証 URL のフローで送り直すことができなかった）。
-/
def wrongCodeTrace : List Event := doubleExchangeTrace ++ [.exchangeFailed, .clickTab .auth]

/--
コード待ちのまま。認可コードの欄を編集でき、「認証完了」を押せる（同じフローで送り直せる）。
「URL を再生成」も押せる（フローが期限切れになっていても、認証をやり直せる）。
-/
theorem wrongCodeTrace_can_fix_code :
    ∃ d, run wrongCodeTrace = some d ∧ (flat d).app.screen = .auth ∧
      (flat d).app.isAuthenticating = true ∧ (flat d).app.hasAuthCode = true ∧
      (flat d).env.pendingExchange = 0 ∧
      enabled (flat d) (.editAuthCode true) = true ∧ enabled (flat d) .completeAuth = true ∧
      enabled (flat d) .startAuth = true :=
  ⟨_, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

/--
コード待ちで認可コードを入れた後、「URL を再生成」を押して、新しい認証 URL が届く。
以前は、コード待ちの画面からは認証 URL を作り直せなかった。エラーでコード待ちが解けた後に「認証開始」を押すと、
新しい認証 URL が届いても、前の URL で得た認可コードが欄に残った。
-/
def regenerateTrace : List Event :=
  [.loadConfig true, .restoreNothing, .clickTab .auth, .startAuth, .authUrlGenerated,
   .editAuthCode true, .startAuth, .authUrlGenerated]

/-- コード待ちのまま、認可コードの欄は空になる。「認証完了」は、認可コードを入れ直すまで押せない -/
theorem regenerateTrace_clears_code :
    ∃ d, run regenerateTrace = some d ∧ (flat d).app.isAuthenticating = true ∧
      (flat d).app.hasAuthCode = false ∧ (flat d).env.pendingAuthUrl = 0 ∧
      enabled (flat d) .completeAuth = false ∧ enabled (flat d) (.editAuthCode true) = true :=
  ⟨_, rfl, rfl, rfl, rfl, rfl, rfl⟩

/--
認証 URL の生成中に、保存済みセッションの復元で認証済みになり、その後で生成が失敗して、
エラー画面で「リトライ」を押す。
以前は、ここで認証 URL の生成が始まった（認証済みなので、届いた URL は使われない）。
-/
def retryAuthUrlSignedInTrace : List Event :=
  [.loadConfig true, .clickTab .auth, .startAuth, .sessionRestored, .authUrlFailed, .retry true]

/-- 認証画面になる。認証済みのまま。認証 URL の生成は始まらない -/
theorem retryAuthUrlSignedInTrace_requests_nothing :
    ∃ d, run retryAuthUrlSignedInTrace = some d ∧ (flat d).app.screen = .auth ∧
      (flat d).app.authSession = true ∧ (flat d).app.authUrlRequested = false ∧
      (flat d).env.pendingAuthUrl = 0 :=
  ⟨_, rfl, rfl, rfl, rfl, rfl⟩

end ZvmSpec.AppDesign
