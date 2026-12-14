/-
反例: 成り立ってほしいが、現状の実装（のモデル）では破れる性質

それぞれ、起動直後から始めて、画面で実際にできる操作と、実際に届き得るメッセージだけで
その状態に到達できることを示す（`run` は、起こり得ない出来事を含む列に対して `none` を返す）。

ここにあるのはモデルの上での事実。Rust での再現は `tests/` の再現テストで確かめる。
-/

import ZvmSpec.AppState

namespace ZvmSpec.Findings

open ZvmSpec.AppState

/-- 出来事の列で到達した状態が条件を満たすなら、その条件を満たす到達可能な状態がある -/
theorem exists_of_run (events : List Event) (p : Sys → Bool)
    (h : (run events).any p = true) : ∃ s, Reachable s ∧ p s = true := by
  cases hr : run events with
  | none => simp [hr] at h
  | some s => exact ⟨s, reachable_of_run events s hr, by simpa [hr] using h⟩

/-! ## E-F1: ダウンロード中に、別の操作のエラーが届く -/

/-- 設定を読み込み、保存済みのセッションで認証され、検索して 1 件選び、ダウンロードを始める -/
def startDownloadTrace : List Event :=
  [.loadConfig true, .sessionRestored, .clickTab .recordings, .search true, .recordingsLoaded,
   .setSelection true, .startDownload]

/-- ダウンロード中に録画リストへ戻って検索し、その検索が失敗する -/
def orphanTrace : List Event :=
  startDownloadTrace ++ [.clickTab .recordings, .search true, .searchFailed]

/--
ダウンロード中に検索のエラーが届くと、ダウンロードのバッチは終わっていないのに、
アプリは「ダウンロード中でない」状態になり、制御のハンドルも手放す（キャンセルできない）。
原因: `AppMessage::Error` はどの操作のエラーかを区別せず、ダウンロード中なら必ず `finish_download` を呼ぶ。
-/
theorem orphan_reachable :
    ∃ s, Reachable s ∧ ¬ NoOrphan s ∧ s.app.isDownloading = false ∧ s.app.control = none := by
  obtain ⟨s, hr, hp⟩ := exists_of_run orphanTrace
    (fun s => decide (¬ NoOrphan s ∧ s.app.isDownloading = false ∧ s.app.control = none))
    (by decide)
  exact ⟨s, hr, by simpa using hp⟩

/-- 続けてエラー画面から設定に戻り、録画リストでもう一度ダウンロードを始める -/
def twoBatchesTrace : List Event :=
  orphanTrace ++ [.backToConfig, .clickTab .recordings, .startDownload]

/-- その後、2 つ目のダウンロードを始められる（同時に 2 つのバッチが動く） -/
theorem two_batches_reachable : ∃ s, Reachable s ∧ ¬ SingleBatch s := by
  obtain ⟨s, hr, hp⟩ := exists_of_run twoBatchesTrace (fun s => decide (¬ SingleBatch s))
    (by decide)
  exact ⟨s, hr, by simpa using hp⟩

/-! ## E-F2: 認証中と認証済みが同時に成り立つ -/

/-- 「認証開始」を押した後に、起動時の復元が先に届き、その後で認証 URL が届く -/
def authOverlapTrace : List Event :=
  [.loadConfig true, .clickTab .auth, .startAuth, .sessionRestored, .authUrlGenerated]

/--
`SessionRestored` の後に `AuthUrlGenerated` が届くと、認証済みなのに認証中になる。
原因: `start_authentication` は `is_authenticating` を立てず、`AuthUrlGenerated` は `auth_session` を確認しない。
-/
theorem auth_overlap_reachable : ∃ s, Reachable s ∧ ¬ AuthExclusive s := by
  obtain ⟨s, hr, hp⟩ := exists_of_run authOverlapTrace (fun s => decide (¬ AuthExclusive s))
    (by decide)
  exact ⟨s, hr, by simpa using hp⟩

/-- 「認証開始」は、結果が届くまで何度でも押せる（認証 URL の生成が同時に 2 つ動く） -/
theorem double_auth_url_reachable : ∃ s, Reachable s ∧ ¬ SingleAuthUrlRequest s := by
  obtain ⟨s, hr, hp⟩ := exists_of_run [.loadConfig true, .clickTab .auth, .startAuth, .startAuth]
    (fun s => decide (¬ SingleAuthUrlRequest s)) (by decide)
  exact ⟨s, hr, by simpa using hp⟩

/-! ## E-F3: `config_loaded` と資格情報の食い違い -/

/--
Secret が空の設定（復号に失敗した場合を含む）を読み込むと、`config_loaded = true` なのに
資格情報は揃っていない。`on_credentials_edited` の事後条件と食い違い、認証タブが表示される。
-/
theorem config_loaded_without_credentials :
    ∃ s, Reachable s ∧ ¬ ConfigLoadedMeansFilled s := by
  obtain ⟨s, hr, hp⟩ := exists_of_run [.loadConfig false]
    (fun s => decide (¬ ConfigLoadedMeansFilled s)) (by decide)
  exact ⟨s, hr, by simpa using hp⟩

/-! ## E-F4: 認証していないのに録画リストの画面になる -/

/-- 検索中に認証タブでサインアウトし、その後で検索のエラーが届き、「リトライ」を押す -/
def recordingsWithoutSessionTrace : List Event :=
  [.loadConfig true, .sessionRestored, .clickTab .recordings, .search true, .clickTab .auth,
   .signOut, .searchFailed, .retry true]

/-- リトライは、認証済みかを確かめずに録画リストの画面へ切り替える -/
theorem recordings_without_session_reachable :
    ∃ s, Reachable s ∧ ¬ RecordingsNeedsSession s := by
  obtain ⟨s, hr, hp⟩ := exists_of_run recordingsWithoutSessionTrace
    (fun s => decide (¬ RecordingsNeedsSession s)) (by decide)
  exact ⟨s, hr, by simpa using hp⟩

/-- ダウンロード中にサインアウトし、進捗画面に戻ってから完了が届く場合も同じ（`finish_download` の画面遷移） -/
def recordingsWithoutSessionTrace2 : List Event :=
  startDownloadTrace ++ [.clickTab .auth, .signOut, .clickTab .progress, .downloadComplete true]

theorem recordings_without_session_reachable' :
    (run recordingsWithoutSessionTrace2).any
      (fun s => decide (¬ RecordingsNeedsSession s)) = true := by
  decide

end ZvmSpec.Findings
