/-
B. ダウンロードの制御とリトライ

対象（Rust）:
- `src/components/download.rs` の `ControlState` / `DownloadControl::{pause, resume, cancel}`
- 同 `retry_backoff_delay`、`run_task` のリトライループ
- `src/components/api.rs` の `send_with_retry` の試行回数

モデル化の方針:
- `Duration` はナノ秒の自然数で表す。`saturating_mul` は `Duration::MAX` で頭打ちにする。
- HTTP の結果やキャンセルの時機は、試行番号から結果を返す関数（オラクル）として外から与える。
  どんなオラクルに対しても成り立つ性質を示す。
- 並行動作（複数のワーカー、キュー、`stop_downloads`）は対象外。
-/

namespace ZvmSpec.Control

/-! ## 制御状態 -/

/-- Rust の `ControlState` -/
inductive ControlState where
  | running
  | paused
  | cancelled
deriving DecidableEq, Repr

/-- 制御ハンドルへの操作 -/
inductive Op where
  | pause
  | resume
  | cancel
deriving DecidableEq, Repr

/-- `DownloadControl::{pause, resume, cancel}` -/
def applyOp : ControlState → Op → ControlState
  | .running, .pause => .paused
  | s, .pause => s
  | .paused, .resume => .running
  | s, .resume => s
  | _, .cancel => .cancelled

/-- 操作列を順に適用する -/
def run (s : ControlState) (ops : List Op) : ControlState := ops.foldl applyOp s

/-- Cancelled にどの操作を適用しても Cancelled のまま -/
theorem applyOp_cancelled (op : Op) : applyOp .cancelled op = .cancelled := by
  cases op <;> rfl

/-- `cancel` はどの状態からでも Cancelled にする -/
theorem applyOp_cancel (s : ControlState) : applyOp s .cancel = .cancelled := by
  cases s <;> rfl

/-- Cancelled でない状態に `cancel` 以外を適用しても Cancelled にならない -/
theorem applyOp_ne_cancelled (s : ControlState) (op : Op)
    (hs : s ≠ .cancelled) (hop : op ≠ .cancel) : applyOp s op ≠ .cancelled := by
  revert hs hop
  cases s <;> cases op <;> decide

/-- 不変条件（download.rs:51-52）: Cancelled は終端状態。どんな操作列でも変わらない -/
theorem cancelled_absorbing (ops : List Op) : run .cancelled ops = .cancelled := by
  unfold run
  induction ops with
  | nil => rfl
  | cons op ops ih => simp only [List.foldl, applyOp_cancelled]; exact ih

/-- `cancel` の事後条件: どの状態からでも Cancelled になり、以降変化しない -/
theorem cancel_is_final (s : ControlState) (ops : List Op) :
    run s (.cancel :: ops) = .cancelled := by
  show List.foldl applyOp (applyOp s .cancel) ops = .cancelled
  rw [applyOp_cancel]
  exact cancelled_absorbing ops

/-- `cancel` を含まない操作列では、Cancelled にならない -/
theorem not_cancelled_without_cancel (s : ControlState) (ops : List Op)
    (hs : s ≠ .cancelled) (hops : Op.cancel ∉ ops) : run s ops ≠ .cancelled := by
  unfold run
  induction ops generalizing s with
  | nil => exact hs
  | cons op ops ih =>
    simp only [List.mem_cons, not_or] at hops
    exact ih (applyOp s op) (applyOp_ne_cancelled s op hs (Ne.symm hops.1)) hops.2

/-- `pause` の事後条件: Running だった場合のみ Paused になる -/
theorem pause_spec (s : ControlState) :
    applyOp s .pause = if s = .running then .paused else s := by
  cases s <;> rfl

/-- `resume` の事後条件: Paused だった場合のみ Running になる -/
theorem resume_spec (s : ControlState) :
    applyOp s .resume = if s = .paused then .running else s := by
  cases s <;> rfl

/-! ## リトライの待機時間 -/

/-- `Duration::MAX`（ナノ秒）: u64::MAX 秒 + 999,999,999 ナノ秒 -/
def durationMaxNanos : Nat := 18446744073709551615 * 1000000000 + 999999999

/-- `Duration::saturating_mul` -/
def satMul (d k : Nat) : Nat := min (d * k) durationMaxNanos

/-- `RETRY_MAX_DELAY` = 60 秒 -/
def retryMaxDelay : Nat := 60 * 1000000000

/-- `RETRY_BASE_DELAY` = 2 秒 -/
def retryBaseDelay : Nat := 2 * 1000000000

/-- Rust の `retry_backoff_delay(base_delay, failed_attempts)` -/
def retryBackoffDelay (base failedAttempts : Nat) : Nat :=
  min (satMul base (2 ^ min (failedAttempts - 1) 16)) retryMaxDelay

/-- 待機時間は上限（60 秒）以下 -/
theorem retryBackoffDelay_le_max (base n : Nat) : retryBackoffDelay base n ≤ retryMaxDelay := by
  unfold retryBackoffDelay
  exact Nat.min_le_right _ _

/-- 待機時間は、失敗回数について単調（減らない） -/
theorem retryBackoffDelay_mono (base m n : Nat) (h : m ≤ n) :
    retryBackoffDelay base m ≤ retryBackoffDelay base n := by
  have h1 : min (m - 1) 16 ≤ min (n - 1) 16 := by omega
  have h2 := Nat.mul_le_mul_left base (Nat.pow_le_pow_right (by decide : 2 > 0) h1)
  unfold retryBackoffDelay satMul
  generalize base * 2 ^ min (m - 1) 16 = a at *
  generalize base * 2 ^ min (n - 1) 16 = b at *
  omega

/--
doc コメントの事後条件「base * 2^(failed − 1) を上限で頭打ちにした値」は、
`base * 2^16` が上限以上なら（base が約 0.92 ミリ秒以上なら）成り立つ。
-/
theorem retryBackoffDelay_spec (base n : Nat)
    (hbase : retryMaxDelay ≤ base * 2 ^ 16) :
    retryBackoffDelay base n = min (base * 2 ^ (n - 1)) retryMaxDelay := by
  have hlt : retryMaxDelay < durationMaxNanos := by decide
  unfold retryBackoffDelay satMul
  by_cases hle : n - 1 ≤ 16
  · rw [Nat.min_eq_left hle]
    generalize base * 2 ^ (n - 1) = x
    omega
  · rw [Nat.min_eq_right (show 16 ≤ n - 1 by omega)]
    have h2 := Nat.mul_le_mul_left base
      (Nat.pow_le_pow_right (by decide : 2 > 0) (by omega : 16 ≤ n - 1))
    generalize base * 2 ^ 16 = a at *
    generalize base * 2 ^ (n - 1) = b at *
    omega

/-- 既定の基準値（2 秒）での待機時間: 2, 4, 8, 16, 32, 60, 60 秒 -/
theorem retryBackoffDelay_default :
    (List.range 8).map (fun n => retryBackoffDelay retryBaseDelay n / 1000000000) =
      [2, 2, 4, 8, 16, 32, 60, 60] := by
  decide

/-! ## `run_task` のリトライループ -/

/-- 1 回の試行（`download_file`）の結果 -/
inductive Attempt where
  | ok
  | cancelled
  /-- 再試行できる失敗 -/
  | retryable
  /-- 再試行しない失敗（401 / 403 / 404、認証エラー） -/
  | fatal
deriving DecidableEq, Repr

/-- タスクの終端状態（終端イベントに対応する） -/
inductive Terminal where
  | completed
  | cancelled
  | failed
deriving DecidableEq, Repr

/--
`run_task` の `loop`。
- `attempt k`: それまでの失敗が k 回のときの試行の結果
- `sleepCancelled k`: 失敗が k 回になった後の待機中にキャンセルされたか
- 戻り値: 終端状態と、試行した回数
-/
def runTaskLoop (maxRetries : Nat) (attempt : Nat → Attempt) (sleepCancelled : Nat → Bool)
    (retryCount : Nat) : Terminal × Nat :=
  match attempt retryCount with
  | .ok => (.completed, retryCount + 1)
  | .cancelled => (.cancelled, retryCount + 1)
  | .fatal => (.failed, retryCount + 1)
  | .retryable =>
    if maxRetries ≤ retryCount + 1 then (.failed, retryCount + 1)
    else if sleepCancelled (retryCount + 1) then (.cancelled, retryCount + 1)
    else runTaskLoop maxRetries attempt sleepCancelled (retryCount + 1)
termination_by maxRetries - retryCount
decreasing_by omega

/-- `run_task`: 失敗 0 回から始める -/
def runTask (maxRetries : Nat) (attempt : Nat → Attempt) (sleepCancelled : Nat → Bool) :
    Terminal × Nat :=
  runTaskLoop maxRetries attempt sleepCancelled 0

/-- ループの試行回数は、失敗 `r` 回から始めると `r + 1` 回以上、`max(1, max_retries)` 回以下 -/
theorem runTaskLoop_bound (maxRetries : Nat) (attempt : Nat → Attempt)
    (sleepCancelled : Nat → Bool) (r : Nat) (hr : r + 1 ≤ max 1 maxRetries) :
    r + 1 ≤ (runTaskLoop maxRetries attempt sleepCancelled r).2 ∧
      (runTaskLoop maxRetries attempt sleepCancelled r).2 ≤ max 1 maxRetries := by
  fun_induction runTaskLoop maxRetries attempt sleepCancelled r with
  | case6 r _ _ _ ih =>
    have := ih (by omega)
    omega
  | _ => simp only; omega

/-- 試行回数は 1 回以上、`max(1, max_retries)` 回以下（ループは必ず止まる） -/
theorem runTask_attempts_bound (maxRetries : Nat) (attempt : Nat → Attempt)
    (sleepCancelled : Nat → Bool) :
    1 ≤ (runTask maxRetries attempt sleepCancelled).2 ∧
      (runTask maxRetries attempt sleepCancelled).2 ≤ max 1 maxRetries := by
  exact runTaskLoop_bound maxRetries attempt sleepCancelled 0 (by omega)

/-- 毎回「再試行できる失敗」でキャンセルもなければ、失敗 `r` 回からのループは `max(1, max_retries)` 回目で失敗で終わる -/
theorem runTaskLoop_all_retryable (maxRetries r : Nat) (hr : r + 1 ≤ max 1 maxRetries) :
    runTaskLoop maxRetries (fun _ => .retryable) (fun _ => false) r =
      (.failed, max 1 maxRetries) := by
  fun_induction runTaskLoop maxRetries (fun _ => Attempt.retryable) (fun _ => false) r with
  | case4 r _ h => simp only [Prod.mk.injEq, true_and]; omega
  | case6 r _ h _ ih => exact ih (by omega)
  | _ => simp_all

/-- 毎回「再試行できる失敗」でキャンセルもなければ、ちょうど `max(1, max_retries)` 回試行して失敗で終わる -/
theorem runTask_all_retryable (maxRetries : Nat) :
    runTask maxRetries (fun _ => .retryable) (fun _ => false) = (.failed, max 1 maxRetries) := by
  exact runTaskLoop_all_retryable maxRetries 0 (by omega)

/-- ループが完了で終わるのは、最後の試行が成功したときだけ -/
theorem runTaskLoop_completed (maxRetries : Nat) (attempt : Nat → Attempt)
    (sleepCancelled : Nat → Bool) (r n : Nat)
    (h : runTaskLoop maxRetries attempt sleepCancelled r = (.completed, n)) :
    1 ≤ n ∧ attempt (n - 1) = .ok := by
  fun_induction runTaskLoop maxRetries attempt sleepCancelled r with
  | case1 r hok =>
    simp only [Prod.mk.injEq, true_and] at h
    subst h
    exact ⟨by omega, by simpa using hok⟩
  | case6 r _ _ _ ih => exact ih h
  | _ => simp at h

/-- 完了で終わるのは、最後の試行が成功したときだけ -/
theorem runTask_completed (maxRetries : Nat) (attempt : Nat → Attempt)
    (sleepCancelled : Nat → Bool) (n : Nat)
    (h : runTask maxRetries attempt sleepCancelled = (.completed, n)) :
    1 ≤ n ∧ attempt (n - 1) = .ok := by
  exact runTaskLoop_completed maxRetries attempt sleepCancelled 0 n h

/-! ## `send_with_retry` の試行回数 -/

/-- 1 回のリクエストの結果 -/
inductive Resp where
  /-- 再試行しない応答（2xx、401 以外の 4xx など） -/
  | final
  | networkError
  | unauthorized
  | rateLimited
  | serverError
deriving DecidableEq, Repr

/--
`send_with_retry` の `loop` が送るリクエストの数。
- `resp k`: k 番目（0 始まり）のリクエストの結果
- `hasProvider`: トークンの更新手段があるか
- `sent`: それまでに送った数
トークンの取得や更新の失敗（その場で終わる）は省く。上限には影響しない。
-/
def sendLoop (maxRetries : Nat) (resp : Nat → Resp) (hasProvider : Bool)
    (attempt : Nat) (authRefreshed : Bool) (sent : Nat) : Nat :=
  match resp sent with
  | .final => sent + 1
  | .unauthorized =>
    if !authRefreshed && hasProvider then
      sendLoop maxRetries resp hasProvider attempt true (sent + 1)
    else sent + 1
  | .networkError | .rateLimited | .serverError =>
    if attempt < maxRetries then
      sendLoop maxRetries resp hasProvider (attempt + 1) authRefreshed (sent + 1)
    else sent + 1
termination_by (maxRetries - attempt) + (if authRefreshed then 0 else 1)
decreasing_by
  all_goals cases authRefreshed <;> simp_all <;> omega

/-- `send_with_retry` が送るリクエストの数 -/
def sendWithRetry (maxRetries : Nat) (resp : Nat → Resp) (hasProvider : Bool) : Nat :=
  sendLoop maxRetries resp hasProvider 0 false 0

/-- ループが送る数の上限: `attempt ≤ max_retries` かつ `sent ≤ attempt + (更新済みなら 1)` から始めると `max_retries + 2` 以下 -/
theorem sendLoop_bound (maxRetries : Nat) (resp : Nat → Resp) (hasProvider : Bool)
    (attempt : Nat) (authRefreshed : Bool) (sent : Nat) (ha : attempt ≤ maxRetries)
    (hs : sent ≤ attempt + (if authRefreshed then 1 else 0)) :
    sendLoop maxRetries resp hasProvider attempt authRefreshed sent ≤ maxRetries + 2 := by
  fun_induction sendLoop maxRetries resp hasProvider attempt authRefreshed sent with
  | case2 a ar s _ h ih =>
    have har : ar = false := by cases ar <;> simp_all
    subst har
    exact ih ha (by simp at hs ⊢; omega)
  | case4 a ar s _ _ ih | case6 a ar s _ _ ih | case8 a ar s _ _ ih =>
    exact ih (by omega) (by cases ar <;> simp at hs ⊢ <;> omega)
  | _ => split at hs <;> omega

/-- 401 が返らなければ、`attempt ≤ max_retries` かつ `sent ≤ attempt` から始めると `max_retries + 1` 以下 -/
theorem sendLoop_bound_no_401 (maxRetries : Nat) (resp : Nat → Resp) (hasProvider : Bool)
    (h : ∀ k, resp k ≠ .unauthorized)
    (attempt : Nat) (authRefreshed : Bool) (sent : Nat) (ha : attempt ≤ maxRetries)
    (hs : sent ≤ attempt) :
    sendLoop maxRetries resp hasProvider attempt authRefreshed sent ≤ maxRetries + 1 := by
  fun_induction sendLoop maxRetries resp hasProvider attempt authRefreshed sent with
  | case2 _ _ s hu _ _ | case3 _ _ s hu _ => exact absurd hu (h s)
  | case4 _ _ _ _ _ ih | case6 _ _ _ _ _ ih | case8 _ _ _ _ _ ih => exact ih (by omega) (by omega)
  | _ => omega

/-- ループは、それまでに送った数より多くを返す -/
theorem sendLoop_pos (maxRetries : Nat) (resp : Nat → Resp) (hasProvider : Bool)
    (attempt : Nat) (authRefreshed : Bool) (sent : Nat) :
    sent + 1 ≤ sendLoop maxRetries resp hasProvider attempt authRefreshed sent := by
  fun_induction sendLoop maxRetries resp hasProvider attempt authRefreshed sent <;> omega

/-- 常に 5xx なら、`sent = attempt ≤ max_retries` から始めると合計 `max_retries + 1` 回送る -/
theorem sendLoop_all_serverError (maxRetries attempt : Nat) (authRefreshed : Bool) (sent : Nat)
    (ha : attempt ≤ maxRetries) (hs : sent = attempt) :
    sendLoop maxRetries (fun _ => .serverError) false attempt authRefreshed sent =
      maxRetries + 1 := by
  fun_induction sendLoop maxRetries (fun _ => Resp.serverError) false attempt authRefreshed sent with
  | case8 _ _ _ _ _ ih => exact ih (by omega) (by omega)
  | case9 _ _ _ _ _ => omega
  | _ => simp_all

/-- リクエストは最大 `2 + max_retries` 回（401 による更新の 1 回を含む） -/
theorem sendWithRetry_bound (maxRetries : Nat) (resp : Nat → Resp) (hasProvider : Bool) :
    1 ≤ sendWithRetry maxRetries resp hasProvider ∧
      sendWithRetry maxRetries resp hasProvider ≤ maxRetries + 2 := by
  refine ⟨?_, sendLoop_bound maxRetries resp hasProvider 0 false 0 (by omega) (by simp)⟩
  exact sendLoop_pos maxRetries resp hasProvider 0 false 0

/-- 401 が返らなければ、doc コメントのとおり最大 `1 + max_retries` 回 -/
theorem sendWithRetry_bound_no_401 (maxRetries : Nat) (resp : Nat → Resp) (hasProvider : Bool)
    (h : ∀ k, resp k ≠ .unauthorized) :
    sendWithRetry maxRetries resp hasProvider ≤ maxRetries + 1 := by
  exact sendLoop_bound_no_401 maxRetries resp hasProvider h 0 false 0 (by omega) (by omega)

/--
記録: 同じ `max_retries = n`（n ≥ 1）でも、失敗し続けたときの試行回数は、
ダウンロード側が n 回、API 側が n + 1 回で、1 回違う。
-/
theorem retry_count_differs (n : Nat) (hn : 1 ≤ n) :
    (runTask n (fun _ => .retryable) (fun _ => false)).2 + 1 =
      sendWithRetry n (fun _ => .serverError) false := by
  unfold runTask sendWithRetry
  rw [runTaskLoop_all_retryable n 0 (by omega), sendLoop_all_serverError n 0 false 0 (by omega) rfl]
  simp only
  omega

end ZvmSpec.Control
