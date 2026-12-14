/-
E-3. GUI の状態機械の照合用の表

`AppState.lean` のモデルで、起動直後から到達できる状態を幅優先で列挙し、
各状態で起こり得る出来事を 1 つ適用した結果を、1 行ずつ書き出す。
Rust のテストは、同じ出来事の列を実際の `ZoomDownloaderApp` に適用し、状態が一致することを確かめる。

ここにあるのは表を作るための計算だけで、定理はない。
-/

import ZvmSpec.AppState

namespace ZvmSpec.AppTrace

open ZvmSpec.Control (ControlState)
open ZvmSpec.AppState

/-- 列挙に使う出来事（引数つきのものは、すべての値） -/
def allEvents : List Event :=
  [.clickTab .config, .clickTab .auth, .clickTab .recordings, .clickTab .progress,
   .editCredentials false, .editCredentials true, .loadConfig false, .loadConfig true,
   .startAuth, .editAuthCode false, .editAuthCode true, .completeAuth, .signOut,
   .search false, .search true, .setSelection false, .setSelection true, .startDownload,
   .pause, .resume, .cancel, .retry false, .retry true, .backToConfig,
   .authUrlGenerated, .authUrlFailed, .authComplete, .exchangeFailed, .sessionRestored,
   .restoreNothing, .recordingsLoaded, .searchFailed, .downloadProgress,
   .downloadComplete true, .downloadComplete false, .downloadCancelled true,
   .downloadCancelled false, .downloadFailed true, .downloadFailed false]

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
  | .downloadComplete b => s!"downloadComplete:{boolToken b}"
  | .downloadCancelled b => s!"downloadCancelled:{boolToken b}"
  | .downloadFailed b => s!"downloadFailed:{boolToken b}"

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

/-- 状態の列の見出し（`appColumns` と同じ順） -/
def appHeader : List String :=
  ["screen", "credsFilled", "configLoaded", "authUrl", "hasAuthCode", "isAuthenticating",
   "isDownloading", "isSearching", "isPaused", "isCancelling", "control", "authSession",
   "recordings", "hasSelection", "hasDownloadLog", "errorRetry", "hasErrorMessage"]

/-- アプリの状態を列に並べる -/
def appColumns (a : App) : List String :=
  [screenToken a.screen, boolToken a.credsFilled, boolToken a.configLoaded, boolToken a.authUrl,
   boolToken a.hasAuthCode, boolToken a.isAuthenticating, boolToken a.isDownloading,
   boolToken a.isSearching, boolToken a.isPaused, boolToken a.isCancelling,
   controlToken a.control, boolToken a.authSession, boolToken a.recordings,
   boolToken a.hasSelection, boolToken a.hasDownloadLog, retryToken a.errorRetry,
   boolToken a.hasErrorMessage]

/-- 動いている処理の数がどれも 2 以下（同じボタンの連打で状態が増え続けるのを抑える） -/
def small (s : Sys) : Bool :=
  s.env.pendingAuthUrl ≤ 2 && s.env.pendingExchange ≤ 2 && s.env.pendingSearch ≤ 2 &&
    s.env.pendingRestore ≤ 2 && s.env.orphans ≤ 2

/--
幅優先で、到達できる状態を `maxStates` 個まで列挙する。
戻り値は、各状態と、そこへ至る最短の出来事の列（見つけた順）。
-/
def explore (maxStates : Nat) : Array (List Event × Sys) := Id.run do
  let mut found : Array (List Event × Sys) := #[([], Sys.init)]
  let mut i := 0
  while i < found.size && found.size < maxStates do
    let (path, s) := found.getD i ([], Sys.init)
    for e in allEvents do
      if enabled s e && found.size < maxStates then
        let t := step s e
        if small t && !(found.any (fun p => p.2 == t)) then
          found := found.push (path ++ [e], t)
    i := i + 1
  return found

/--
表の行。1 行は「出来事の列（`,` 区切り）」と、それを起動直後から適用した後のアプリの状態。
列挙した各状態について、そこで起こり得るすべての出来事を 1 つずつ足した列を出す。
-/
def lines (maxStates : Nat) : List String := Id.run do
  let mut out : Array String := #[]
  for (path, s) in explore maxStates do
    for e in allEvents do
      if enabled s e then
        let events := ",".intercalate ((path ++ [e]).map eventToken)
        out := out.push ("\t".intercalate (events :: appColumns (step s e).app))
  return out.toList

end ZvmSpec.AppTrace
