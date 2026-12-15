/-
E-3. GUI の状態機械の照合用の表

`AppDesign.lean` のモデル（状態 `DSys`、遷移 `dstep`、観測への写像 `flat`）と、`AppState.lean` の `enabled` で、
起動直後から始まる出来事の列（歩行）をいくつも作り、1 歩ごとの観測を書き出す。
Rust のテストは、同じ出来事の列を実際の `ZoomDownloaderApp` に、実物の画面の操作と実物のバックグラウンド処理で適用し、
1 歩ごとに次の 3 つが一致することを確かめる。

- アプリの状態（`App` の 17 項目）
- 動いていて、まだ結果が処理されていない処理の数（`Env` の 5 項目）
- その状態で押せる操作の集合（`enabled`）

歩行の作り方:
- 場面（`Scenario`）ごとに、種の列で到達した状態から、その場面の出来事だけを使って幅優先で状態を列挙する。
- 列挙した状態から出る、起こり得る遷移（状態 × 出来事）を、すべて 1 回以上通るように歩行を作る。
- 以前の実装で反例になっていた操作の列（`AppDesign.lean` の 4 節）は、歩行として加える（`fixedWalks`）。
- 場面の探索の範囲の外にある遷移を通るための列を、手で足す（`extraWalks`）。

ここにあるのは表を作るための計算だけで、定理はない。
-/

import Std.Data.HashMap
import ZvmSpec.AppDesign

namespace ZvmSpec.AppTrace

open ZvmSpec.Control (ControlState)
open ZvmSpec.AppState
open ZvmSpec.AppDesign (DSys dstep flat)

deriving instance Hashable for ControlState
deriving instance Hashable for Screen
deriving instance Hashable for Retry
deriving instance Hashable for App
deriving instance Hashable for Env
deriving instance Hashable for Sys

/-! ## 表記 -/

def screenToken : Screen → String
  | .config => "config"
  | .auth => "auth"
  | .recordings => "recordings"
  | .progress => "progress"
  | .error => "error"

def boolToken (b : Bool) : String := if b then "1" else "0"

/-- 出来事の表記（Rust のテストが読む） -/
def eventToken : Event → String
  | .clickTab t => s!"clickTab:{screenToken t}"
  | .editCredentials b => s!"editCredentials:{boolToken b}"
  | .loadConfig b => s!"loadConfig:{boolToken b}"
  | .startAuth => "startAuth"
  | .editAuthCode b => s!"editAuthCode:{boolToken b}"
  | .completeAuth => "completeAuth"
  | .signOut => "signOut"
  | .search b => s!"search:{boolToken b}"
  | .setSelection b => s!"setSelection:{boolToken b}"
  | .startDownload => "startDownload"
  | .pause => "pause"
  | .resume => "resume"
  | .cancel => "cancel"
  | .retry b => s!"retry:{boolToken b}"
  | .backToConfig => "backToConfig"
  | .authUrlGenerated => "authUrlGenerated"
  | .authUrlFailed => "authUrlFailed"
  | .authComplete => "authComplete"
  | .exchangeFailed => "exchangeFailed"
  | .sessionRestored => "sessionRestored"
  | .restoreNothing => "restoreNothing"
  | .recordingsLoaded => "recordingsLoaded"
  | .searchFailed => "searchFailed"
  | .downloadProgress => "downloadProgress"
  | .downloadComplete => "downloadComplete"
  | .downloadCancelled => "downloadCancelled"
  | .downloadFailed => "downloadFailed"

def controlToken : Option ControlState → String
  | none => "none"
  | some .running => "running"
  | some .paused => "paused"
  | some .cancelled => "cancelled"

def retryToken : Option Retry → String
  | none => "none"
  | some .generateAuthUrl => "generateAuthUrl"
  | some .exchangeToken => "exchangeToken"
  | some .fetchRecordings => "fetchRecordings"
  | some .download => "download"

/-- アプリの状態の列の見出し（`appColumns` と同じ順） -/
def appHeader : List String :=
  ["screen", "credsFilled", "authUrl", "hasAuthCode", "isAuthenticating", "isDownloading",
   "isSearching", "isPaused", "isCancelling", "control", "authSession", "authUrlRequested",
   "exchanging", "recordings", "hasSelection", "hasDownloadLog", "errorRetry"]

/-- アプリの状態を列に並べる -/
def appColumns (a : App) : List String :=
  [screenToken a.screen, boolToken a.credsFilled, boolToken a.authUrl, boolToken a.hasAuthCode,
   boolToken a.isAuthenticating, boolToken a.isDownloading, boolToken a.isSearching,
   boolToken a.isPaused, boolToken a.isCancelling, controlToken a.control,
   boolToken a.authSession, boolToken a.authUrlRequested, boolToken a.exchanging,
   boolToken a.recordings, boolToken a.hasSelection, boolToken a.hasDownloadLog,
   retryToken a.errorRetry]

/-- 動いている処理の数の列の見出し（`envColumns` と同じ順） -/
def envHeader : List String :=
  ["pendingAuthUrl", "pendingExchange", "pendingSearch", "pendingRestore", "pendingDownload"]

/-- 動いている処理の数を列に並べる -/
def envColumns (e : Env) : List String :=
  [toString e.pendingAuthUrl, toString e.pendingExchange, toString e.pendingSearch,
   toString e.pendingRestore, toString e.pendingDownload]

/--
利用者の操作の名前と、その代表の出来事。
引数つきの操作が押せるかどうかは、引数によらない（`AppState.enabled_ignores_args`）。
-/
def userActions : List (String × Event) :=
  [("clickTab:config", .clickTab .config), ("clickTab:auth", .clickTab .auth),
   ("clickTab:recordings", .clickTab .recordings), ("clickTab:progress", .clickTab .progress),
   ("editCredentials", .editCredentials true), ("loadConfig", .loadConfig true),
   ("startAuth", .startAuth), ("editAuthCode", .editAuthCode true),
   ("completeAuth", .completeAuth), ("signOut", .signOut), ("search", .search true),
   ("setSelection", .setSelection true), ("startDownload", .startDownload), ("pause", .pause),
   ("resume", .resume), ("cancel", .cancel), ("retry", .retry true),
   ("backToConfig", .backToConfig)]

/-- その状態で押せる操作の名前を `,` でつないだもの（`clickTab:config` は常に押せるので、空にはならない） -/
def enabledToken (s : Sys) : String :=
  ",".intercalate ((userActions.filter fun (_, e) => enabled s e).map (·.1))

/-! ## 場面ごとの状態の列挙 -/

/-- すべての出来事（引数つきのものは、すべての値。エラー画面のタブはないので、`clickTab .error` は入れない） -/
def allEvents : List Event :=
  [.clickTab .config, .clickTab .auth, .clickTab .recordings, .clickTab .progress,
   .editCredentials false, .editCredentials true, .loadConfig false, .loadConfig true,
   .startAuth, .editAuthCode false, .editAuthCode true, .completeAuth, .signOut,
   .search false, .search true, .setSelection false, .setSelection true, .startDownload,
   .pause, .resume, .cancel, .retry false, .retry true, .backToConfig,
   .authUrlGenerated, .authUrlFailed, .authComplete, .exchangeFailed, .sessionRestored,
   .restoreNothing, .recordingsLoaded, .searchFailed, .downloadProgress,
   .downloadComplete, .downloadCancelled, .downloadFailed]

/-- 場面: 種の列で到達した状態から、`alphabet` の出来事だけを使って列挙する -/
structure Scenario where
  name : String
  /-- 起動直後からこの列を適用した状態を、列挙の出発点にする（すべて起こり得る出来事であること） -/
  seed : List Event
  alphabet : List Event
  /--
  同時に動く保存済みセッションの復元の数の上限（「設定を読込」の連打で状態が増え続けるのを抑える）。
  ほかの処理は、モデルの側で同時に 1 つまで。
  -/
  maxRestore : Nat
  /-- 列挙する状態の数の上限 -/
  maxStates : Nat

/-- 場面の範囲に入る状態か -/
def Scenario.inRange (sc : Scenario) (d : DSys) : Bool := d.pendingRestore ≤ sc.maxRestore

/-- 出来事の列を順に適用する（起こり得るかどうかは確かめない） -/
def applyAll (d : DSys) (events : List Event) : DSys := events.foldl dstep d

/--
幅優先で、出発点から到達できる状態を `maxStates` 個まで列挙する。見つけた順の配列と、状態から番号への対応。
状態は、観測（`flat`）で見分ける。`flat` は単射（`AppDesign.flat_injective`）なので、観測が同じなら状態も同じ。
-/
def explore (sc : Scenario) (start : DSys) : Array DSys × Std.HashMap Sys Nat := Id.run do
  let mut states : Array DSys := #[start]
  let mut index : Std.HashMap Sys Nat := (∅ : Std.HashMap Sys Nat).insert (flat start) 0
  for i in [0:sc.maxStates] do
    if i ≥ states.size then break
    let d := states.getD i start
    for e in sc.alphabet do
      if enabled (flat d) e && states.size < sc.maxStates then
        let t := dstep d e
        if sc.inRange t && !index.contains (flat t) then
          index := index.insert (flat t) states.size
          states := states.push t
  return (states, index)

/-- 列挙した状態から出る遷移の行き先 -/
inductive Edge where
  /-- 起こり得ない、または行き先が場面の範囲の外（通らない） -/
  | off
  /-- 列挙した状態（番号）へ -/
  | inside (target : Nat)
  /-- 列挙していない状態へ -/
  | outside

/-- 状態ごと・出来事ごとの行き先 -/
def edges (sc : Scenario) (states : Array DSys) (index : Std.HashMap Sys Nat) : Array (Array Edge) :=
  states.map fun d =>
    sc.alphabet.toArray.map fun e =>
      if enabled (flat d) e then
        let t := dstep d e
        if sc.inRange t then
          match index[flat t]? with
          | some i => .inside i
          | none => .outside
        else .off
      else .off

/-- 状態 `i` から出る、まだ通っていない遷移の番号（なければ `none`） -/
def firstUncovered (g : Array (Array Edge)) (covered : Array (Array Bool)) (i : Nat) : Option Nat :=
  let row := g.getD i #[]
  let cov := covered.getD i #[]
  (List.range row.size).find? fun j =>
    match row.getD j .off with
    | .off => false
    | _ => !(cov.getD j true)

/--
状態 `i` から次に通る、まだ通っていない遷移の番号（なければ `none`）。
歩数を減らすため、その場に留まる遷移、行き先にまだ通っていない遷移があるもの、
列挙した状態へ行くもの、列挙していない状態へ行くもの、の順に選ぶ。
-/
def pickUncovered (g : Array (Array Edge)) (covered : Array (Array Bool)) (i : Nat) : Option Nat :=
  let row := g.getD i #[]
  let cov := covered.getD i #[]
  let candidates := (List.range row.size).filter fun j =>
    match row.getD j .off with
    | .off => false
    | _ => !(cov.getD j true)
  let stays (j : Nat) : Bool :=
    match row.getD j .off with
    | .inside t => t == i
    | _ => false
  let productive (j : Nat) : Bool :=
    match row.getD j .off with
    | .inside t => (firstUncovered g covered t).isSome
    | _ => false
  let inside (j : Nat) : Bool :=
    match row.getD j .off with
    | .inside _ => true
    | _ => false
  (candidates.find? stays).orElse fun _ =>
    (candidates.find? productive).orElse fun _ =>
      (candidates.find? inside).orElse fun _ => candidates.head?

/--
状態 `cur` から、列挙した状態だけを通って、まだ通っていない遷移を持つ最も近い状態へ行く道。
戻り値は（出来事の番号の列, 行き先の状態の番号）。
-/
def pathToUncovered (g : Array (Array Edge)) (covered : Array (Array Bool)) (cur : Nat) :
    Option (List Nat × Nat) := Id.run do
  let n := g.size
  let mut prev : Array (Option (Nat × Nat)) := Array.replicate n none
  let mut seen : Array Bool := (Array.replicate n false).set! cur true
  let mut queue : Array Nat := #[cur]
  let mut found : Option Nat := none
  for head in [0:n] do
    if found.isSome || head ≥ queue.size then break
    let i := queue.getD head 0
    if (firstUncovered g covered i).isSome then
      found := some i
    else
      let row := g.getD i #[]
      for j in [0:row.size] do
        match row.getD j .off with
        | .inside t =>
          if !(seen.getD t true) then
            seen := seen.set! t true
            prev := prev.set! t (some (i, j))
            queue := queue.push t
        | _ => pure ()
  match found with
  | none => return none
  | some target =>
    let mut path : List Nat := []
    let mut node := target
    for _ in [0:n] do
      match prev.getD node none with
      | none => break
      | some (parent, j) =>
        path := j :: path
        node := parent
    return some (path, target)

/-- 列挙していない状態 `t` から、2 手以内で列挙した状態に戻る道（出来事の列, 戻った先の番号） -/
def returnPath (sc : Scenario) (index : Std.HashMap Sys Nat) (t : DSys) : Option (List Event × Nat) :=
  let next (d : DSys) : List (Event × DSys) :=
    sc.alphabet.filterMap fun e =>
      if enabled (flat d) e && sc.inRange (dstep d e) then some (e, dstep d e) else none
  let first := next t
  match first.findSome? fun (e, u) => (index[flat u]?).map fun i => ([e], i) with
  | some r => some r
  | none =>
    first.findSome? fun (e1, u) =>
      (next u).findSome? fun (e2, v) => (index[flat v]?).map fun i => ([e1, e2], i)

/--
場面の歩行: 列挙した状態から出る遷移（`Edge.off` 以外）を、すべて 1 回以上通る。
各歩行は種の列から始まり、長さは `maxLen` 程度まで。
-/
def coverWalks (sc : Scenario) (maxLen maxWalks : Nat) : List (List Event) := Id.run do
  let start := applyAll DSys.init sc.seed
  let (states, index) := explore sc start
  let alphabet := sc.alphabet.toArray
  let g := edges sc states index
  let mut covered : Array (Array Bool) := g.map fun row => row.map fun _ => false
  let mut walks : Array (List Event) := #[]
  for _ in [0:maxWalks] do
    let mut walk : Array Event := sc.seed.toArray
    let mut cur := 0
    let mut alive := true
    for _ in [0:maxLen] do
      if !alive || walk.size ≥ maxLen then break
      match pickUncovered g covered cur with
      | some j =>
        covered := covered.set! cur ((covered.getD cur #[]).set! j true)
        let e := alphabet.getD j (.clickTab .config)
        walk := walk.push e
        match (g.getD cur #[]).getD j .off with
        | .inside t => cur := t
        | _ =>
          -- 列挙していない状態に出た。2 手以内で戻れるなら戻って続ける
          match returnPath sc index (dstep (states.getD cur start) e) with
          | some (back, i) =>
            walk := walk ++ back.toArray
            cur := i
          | none => alive := false
      | none =>
        match pathToUncovered g covered cur with
        | some (js, target) =>
          walk := walk ++ (js.map fun j => alphabet.getD j (.clickTab .config)).toArray
          cur := target
        | none => alive := false
    -- 種の列から 1 歩も進めなければ、通っていない遷移はもうない
    if walk.size ≤ sc.seed.length then break
    walks := walks.push walk.toList
  return walks.toList

/-! ## 場面 -/

/-- 設定を読み込み、保存済みのセッションで認証され、録画リストを開く -/
def signedInSeed : List Event := [.loadConfig true, .sessionRestored, .clickTab .recordings]

/-- 続けて検索し、録画を 1 件選ぶ -/
def selectedSeed : List Event := signedInSeed ++ [.search true, .recordingsLoaded, .setSelection true]

/-- 場面の一覧 -/
def scenarios : List Scenario :=
  [ -- 起動直後から、すべての出来事で浅く
    { name := "shallow"
      seed := []
      alphabet := allEvents
      maxRestore := 1
      maxStates := 150 },
    -- 認証（認証 URL の生成、認可コードの交換、保存済みセッションの復元、サインアウト、リトライ）
    { name := "auth"
      seed := [.loadConfig true, .clickTab .auth]
      alphabet :=
        [.clickTab .config, .clickTab .auth, .clickTab .recordings, .loadConfig true, .startAuth,
         .editAuthCode false, .editAuthCode true, .completeAuth, .signOut, .retry true,
         .backToConfig, .authUrlGenerated, .authUrlFailed, .authComplete, .exchangeFailed,
         .sessionRestored, .restoreNothing]
      maxRestore := 1
      maxStates := 250 },
    -- 検索と選択（日付の不正、検索中のサインアウト、リトライ）
    { name := "search"
      seed := signedInSeed
      alphabet :=
        [.clickTab .config, .clickTab .auth, .clickTab .recordings, .signOut, .search false,
         .search true, .setSelection false, .setSelection true, .retry false, .retry true,
         .backToConfig, .recordingsLoaded, .searchFailed]
      maxRestore := 0
      maxStates := 300 },
    -- ダウンロード（一時停止・再開・キャンセル、終わり方、ダウンロード中の検索の失敗、リトライ）
    { name := "download"
      seed := selectedSeed
      alphabet :=
        [.clickTab .recordings, .clickTab .progress, .search true, .setSelection false,
         .setSelection true, .startDownload, .pause, .resume, .cancel, .retry true, .backToConfig,
         .recordingsLoaded, .searchFailed, .downloadProgress, .downloadComplete,
         .downloadCancelled, .downloadFailed]
      maxRestore := 0
      maxStates := 350 },
    -- ダウンロード中から、すべての出来事で浅く（ダウンロード中の認証・設定の操作）
    { name := "downloading"
      seed := selectedSeed ++ [.startDownload]
      alphabet := allEvents
      maxRestore := 1
      maxStates := 100 },
    -- 検索中にサインアウトして、認証をやり直す
    -- （認証の途中で届く検索の結果、検索中に届く認証のエラー、未認証での検索のリトライ）
    { name := "reauthSearch"
      seed := signedInSeed ++ [.search true, .clickTab .auth, .signOut]
      alphabet :=
        [.clickTab .auth, .clickTab .recordings, .startAuth, .editAuthCode false,
         .editAuthCode true, .completeAuth, .signOut, .search true, .retry false, .retry true,
         .backToConfig, .authUrlGenerated, .authUrlFailed, .authComplete, .exchangeFailed,
         .recordingsLoaded, .searchFailed]
      maxRestore := 0
      maxStates := 300 },
    -- ダウンロード中にサインアウトして、認証をやり直す
    -- （認証の途中で届くダウンロードの結果、ダウンロード中に届く認証のエラー、未認証でのダウンロードのリトライ）
    { name := "reauthDownload"
      seed := selectedSeed ++ [.startDownload, .clickTab .auth, .signOut]
      alphabet :=
        [.clickTab .auth, .clickTab .recordings, .clickTab .progress, .startAuth,
         .editAuthCode true, .completeAuth, .signOut, .startDownload, .pause, .cancel,
         .retry true, .backToConfig, .authUrlGenerated, .authUrlFailed, .authComplete,
         .exchangeFailed, .downloadComplete, .downloadCancelled, .downloadFailed]
      maxRestore := 0
      maxStates := 300 } ]

/--
以前の実装で反例になっていた操作の列（`AppDesign.lean` の 4 節）。直した挙動を通る。
起こり得なくなった操作（ダウンロード中の「ダウンロード」、2 回目の「認証開始」・「認証完了」）は歩行に入れられないので、
その手前の行の「押せる操作」の列に、その操作がないことで確かめる。
その先は、動いていた処理が 1 つだけだったことが分かるところまで続ける。
-/
def fixedWalks : List (List Event) :=
  [ -- ダウンロード中に検索が失敗しても、バッチを見失わない。「ダウンロード」は押せず、進捗の画面からキャンセルできる
    AppDesign.twoBatchesTrace ++ [.clickTab .progress, .cancel, .downloadCancelled],
    -- 認証済みになった後で認証 URL が届いても、認証済みのまま
    AppDesign.authOverlapTrace,
    -- 認証 URL の生成中は「認証開始」を押せない。届く認証 URL は 1 つ
    AppDesign.doubleAuthUrlTrace ++ [.authUrlGenerated],
    -- 認可コードの交換中は「認証完了」を押せない。届く結果は 1 つ
    AppDesign.doubleExchangeTrace ++ [.authComplete],
    -- 資格情報が空の設定を読み込んでも、「認証」タブは出ない
    AppDesign.emptyConfigTrace,
    -- 未認証で検索の「リトライ」を押すと、認証画面になる
    AppDesign.recordingsWithoutSessionTrace,
    -- 未認証で、進捗の画面でダウンロードが完了すると、認証画面になる
    AppDesign.recordingsWithoutSessionTrace2 ]

/--
検索中にサインアウトして認証をやり直し、認可コードの交換が動いている間に、検索の失敗でコード待ちが解け、
「設定を読込」で起動した保存済みセッションの復元で認証済みになる（交換は動いたまま。設定画面にいる）
-/
def restoredWhileExchangingSeed : List Event :=
  signedInSeed ++
    [.search true, .clickTab .auth, .signOut, .startAuth, .authUrlGenerated, .editAuthCode true,
     .completeAuth, .searchFailed, .backToConfig, .loadConfig true, .sessionRestored]

/-- ダウンロードと検索が動いている間にサインアウトして、「認証開始」を押す -/
def startAuthWhileBusySeed : List Event :=
  [.clickTab .recordings, .search true, .clickTab .auth, .signOut, .startAuth]

/--
場面の探索の範囲の外にある遷移を通るために、手で足す歩行。
場面はどれも、認可コードの交換の結果が、認証の状態が別の理由で変わった後に届く場合と、
コード待ちのまま設定画面・エラー画面にいる間にダウンロードが終わる場合を通らない。
-/
def extraWalks : List (List Event) :=
  [ -- 認証済みで録画リストの画面にいるときに、交換の成功が届く
    restoredWhileExchangingSeed ++ [.clickTab .recordings, .authComplete],
    -- サインアウトの後で、交換の成功が届く（認証済みになり、録画リストの画面になる）
    restoredWhileExchangingSeed ++ [.clickTab .auth, .signOut, .authComplete],
    -- サインアウトの後で、交換の失敗が届く。認証 URL はもうないので、リトライしてもコード待ちにならない
    restoredWhileExchangingSeed ++ [.clickTab .auth, .signOut, .exchangeFailed, .retry true],
    -- 認証済みのときに、交換の失敗が届く。リトライしても、認証済みのまま
    restoredWhileExchangingSeed ++ [.exchangeFailed, .retry true],
    -- コード待ちで設定画面にいるときに、ダウンロードが完了する・キャンセルで終わる（画面は変わらない）
    selectedSeed ++
      [.startDownload, .clickTab .auth, .signOut, .startAuth, .authUrlGenerated, .clickTab .config,
       .downloadComplete],
    selectedSeed ++
      [.startDownload, .cancel, .clickTab .auth, .signOut, .startAuth, .authUrlGenerated,
       .clickTab .config, .downloadCancelled],
    -- エラー画面にいるときに認証 URL が届いてコード待ちになり、その後でダウンロードが完了する・キャンセルで終わる
    selectedSeed ++ [.startDownload] ++ startAuthWhileBusySeed ++
      [.searchFailed, .authUrlGenerated, .downloadComplete],
    selectedSeed ++ [.startDownload, .cancel] ++ startAuthWhileBusySeed ++
      [.searchFailed, .authUrlGenerated, .downloadCancelled],
    -- コード待ちが検索の失敗で解けた後（認証 URL は残り、認可コードは空）で、ダウンロードが失敗する
    selectedSeed ++ [.startDownload] ++ startAuthWhileBusySeed ++
      [.authUrlGenerated, .searchFailed, .downloadFailed],
    -- 進捗の画面にいるときに、保存済みセッションの復元で認証済みになる（画面は変わらない）
    selectedSeed ++
      [.startDownload, .clickTab .auth, .signOut, .clickTab .config, .loadConfig true,
       .clickTab .progress, .sessionRestored] ]

/-- 1 つの歩行の長さの目安 -/
def maxWalkLen : Nat := 120

/-- 表に載せるすべての歩行（手で足した歩行は末尾。場面の歩行の番号を変えないため） -/
def walks : List (List Event) :=
  fixedWalks ++ (scenarios.flatMap fun sc => coverWalks sc maxWalkLen 2000) ++ extraWalks

/-- 歩行の出来事が、すべて起こり得るか（表の作り方の誤りを見つけるための確認） -/
def walkValid (events : List Event) : Bool := (AppDesign.run events).isSome

/-! ## 表の行 -/

/-- 1 行: 歩行の番号, 何歩目か, 出来事, 適用後のアプリの状態, 動いている処理の数, 押せる操作 -/
def row (walk stepNo : Nat) (event : String) (s : Sys) : String :=
  "\t".intercalate
    ([toString walk, toString stepNo, event] ++ appColumns s.app ++ envColumns s.env ++
      [enabledToken s])

/-- 1 つの歩行の行。0 歩目は起動直後の状態（出来事は `-`） -/
def walkLines (walk : Nat) (events : List Event) : List String := Id.run do
  let mut d := DSys.init
  let mut out : Array String := #[row walk 0 "-" (flat d)]
  let mut stepNo := 1
  for e in events do
    d := dstep d e
    out := out.push (row walk stepNo (eventToken e) (flat d))
    stepNo := stepNo + 1
  return out.toList

/-- 表のすべての行 -/
def lines : List String :=
  (walks.zipIdx).flatMap fun (events, i) => walkLines i events

/-- 場面ごとの規模（表の見出しに書く）: 名前, 列挙した状態の数, 通る遷移の数, 歩行の数, 歩数の合計 -/
def scenarioStats : List String :=
  scenarios.map fun sc =>
    let start := applyAll DSys.init sc.seed
    let (states, index) := explore sc start
    let g := edges sc states index
    let transitions :=
      (g.toList.map fun r => (r.toList.filter fun e => match e with | .off => false | _ => true).length).sum
    let ws := coverWalks sc maxWalkLen 2000
    s!"{sc.name}: 状態 {states.size}, 遷移 {transitions}, 歩行 {ws.length}, 歩数 {(ws.map List.length).sum}"

end ZvmSpec.AppTrace
