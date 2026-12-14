/-
G. トークンの有効性と認証フロー

対象（Rust）: `src/components/auth.rs` の
`AuthToken::{is_valid, remaining_seconds}`、`AuthFlowState::is_valid`、`get_valid_token` の更新判定、
`exchange_code_for_token` の state の扱い

モデル化の方針:
- 時刻はミリ秒の整数で表し、現在時刻は引数で渡す（Rust は `Utc::now()` を読む。精度はナノ秒）。
- 認証フローの保存先（`pending_flows`）は、state ID から (CSRF トークン, 作成時刻) への連想リストで表す。
- トークンエンドポイントとの通信の成否は、引数（`exchangeOk`）で外から与える。
-/

namespace ZvmSpec.Auth

/-! ## トークンの有効性 -/

/-- `AuthToken::is_valid`: `Utc::now() < expires_at && !access_token.is_empty()` -/
def isValid (now expiresAt : Int) (tokenNonEmpty : Bool) : Bool :=
  decide (now < expiresAt) && tokenNonEmpty

/--
`AuthToken::remaining_seconds`: `(expires_at - now).num_seconds().max(0)`（秒未満は切り捨て）。
負の値の丸め方（0 方向か、負の無限大方向か）は、`max(0)` で 0 になるので結果に影響しない。
-/
def remainingSeconds (now expiresAt : Int) : Int := max ((expiresAt - now) / 1000) 0

/-- `REFRESH_MARGIN_SECONDS` -/
def refreshMarginSeconds : Int := 300

/-- `get_valid_token` が更新を試みる条件 -/
def shouldRefresh (now expiresAt : Int) (canAutoRefresh : Bool) : Bool :=
  decide (remainingSeconds now expiresAt < refreshMarginSeconds) && canAutoRefresh

theorem remainingSeconds_nonneg (now expiresAt : Int) : 0 ≤ remainingSeconds now expiresAt := by
  unfold remainingSeconds
  omega

/-- 残り時間が正なら、期限内 -/
theorem lt_of_remaining_pos (now expiresAt : Int) (h : 0 < remainingSeconds now expiresAt) :
    now < expiresAt := by
  unfold remainingSeconds at h
  omega

/-- 有効（空でないトークン）で残り 0 秒になるのは、期限まで 1 秒未満のときに限る -/
theorem valid_and_zero_remaining_iff (now expiresAt : Int) :
    (isValid now expiresAt true = true ∧ remainingSeconds now expiresAt = 0) ↔
      (0 < expiresAt - now ∧ expiresAt - now < 1000) := by
  unfold isValid remainingSeconds
  simp only [Bool.and_true, decide_eq_true_eq]
  omega

/--
反例: 「有効なら残り時間は正」（`tests/property_tests_extended.rs` の Property 6）は、
期限まで 1 秒未満のとき成り立たない。既存のテストは、1 時間以上先の期限しか生成しないので通っている。
-/
theorem valid_with_zero_remaining :
    ∃ now expiresAt, isValid now expiresAt true = true ∧ remainingSeconds now expiresAt = 0 :=
  ⟨0, 999, by decide⟩

/-- 期限まで 5 分以上あれば、更新は試みない -/
theorem no_refresh_when_fresh (now expiresAt : Int) (canAutoRefresh : Bool)
    (h : 300000 ≤ expiresAt - now) : shouldRefresh now expiresAt canAutoRefresh = false := by
  unfold shouldRefresh remainingSeconds refreshMarginSeconds
  simp only [Bool.and_eq_false_imp, decide_eq_true_eq]
  omega

/-- 期限切れのトークンは、残り 0 秒で、更新の対象になる -/
theorem expired_needs_refresh (now expiresAt : Int) (h : expiresAt ≤ now) :
    isValid now expiresAt true = false ∧ shouldRefresh now expiresAt true = true := by
  unfold isValid shouldRefresh remainingSeconds refreshMarginSeconds
  simp only [Bool.and_true, decide_eq_false_iff_not, decide_eq_true_eq]
  omega

/-! ## 認証フロー -/

/-- 保存されている認証フロー -/
structure Flow where
  csrf : Nat
  createdAt : Int
deriving DecidableEq, Repr

/-- `pending_flows`（state ID → フロー） -/
abbrev Flows := List (Nat × Flow)

/-- `AuthFlowState::is_valid`: 作成から 10 分未満 -/
def flowValid (now : Int) (f : Flow) : Bool := decide (now < f.createdAt + 600000)

/-- `pending_flows.get(state_id)` -/
def Flows.get (flows : Flows) (stateId : Nat) : Option Flow := flows.lookup stateId

/-- `pending_flows.remove(state_id)` の後の内容 -/
def Flows.remove (flows : Flows) (stateId : Nat) : Flows := flows.filter (fun p => p.1 != stateId)

/-- `exchange_code_for_token` の結果 -/
inductive ExchangeResult where
  | ok
  /-- "OAuth state mismatch" -/
  | stateMismatch
  /-- "Invalid or expired state" -/
  | invalidState
  /-- "Authentication flow expired" -/
  | flowExpired
  /-- "Token exchange failed" -/
  | exchangeFailed
deriving DecidableEq, Repr

/-- CSRF の検証: リダイレクト URL から state が得られていて、保存した値と一致しない -/
def isMismatch (flows : Flows) (stateId : Nat) : Option Nat → Bool
  | some r => (flows.get stateId).map (·.csrf) != some r
  | none => false

/-- `exchange_code_for_token`（state の扱いの部分）。結果と、呼び出し後の `pending_flows` を返す -/
def exchange (flows : Flows) (stateId : Nat) (returnedState : Option Nat) (now : Int)
    (exchangeOk : Bool) : ExchangeResult × Flows :=
  if isMismatch flows stateId returnedState then (.stateMismatch, flows)
  else
    match flows.get stateId with
    | none => (.invalidState, flows.remove stateId)
    | some f =>
      if !flowValid now f then (.flowExpired, flows.remove stateId)
      else if exchangeOk then (.ok, flows.remove stateId)
      else (.exchangeFailed, flows.remove stateId)

theorem get_remove (flows : Flows) (stateId : Nat) : (flows.remove stateId).get stateId = none := by
  induction flows with
  | nil => rfl
  | cons p rest ih =>
    simp only [Flows.remove, Flows.get, List.filter] at *
    split
    · rename_i h
      simp only [List.lookup]
      have : (stateId == p.1) = false := by
        simp only [bne_iff_ne, ne_eq] at h
        simp only [beq_eq_false_iff_ne, ne_eq]
        exact fun e => h e.symm
      simp [this, ih]
    · exact ih

/-- state が一致しない場合は、フローを消費しない（正しい URL でやり直せる） -/
theorem mismatch_keeps_flows (flows : Flows) (stateId : Nat) (returned : Option Nat) (now : Int)
    (ok : Bool) (h : (exchange flows stateId returned now ok).1 = .stateMismatch) :
    (exchange flows stateId returned now ok).2 = flows := by
  unfold exchange at *
  cases hm : isMismatch flows stateId returned
  · cases hg : flows.get stateId with
    | none => simp [hm, hg] at h
    | some f => cases hv : flowValid now f <;> cases ok <;> simp [hm, hg, hv] at h
  · simp

/-- state の不一致以外の結果では、フローは必ず消費される -/
theorem flow_consumed (flows : Flows) (stateId : Nat) (returned : Option Nat) (now : Int)
    (ok : Bool) (h : (exchange flows stateId returned now ok).1 ≠ .stateMismatch) :
    (exchange flows stateId returned now ok).2.get stateId = none := by
  unfold exchange at *
  cases hm : isMismatch flows stateId returned
  · cases hg : flows.get stateId with
    | none => simpa [hg] using get_remove flows stateId
    | some f =>
      cases hv : flowValid now f <;> cases ok <;> simpa [hg, hv] using get_remove flows stateId
  · simp [hm] at h

/--
トークンの交換が失敗した後（認可コードの入力ミスなど）、同じフローでやり直すと、
正しいコードを入れても必ず "Invalid or expired state" または "OAuth state mismatch" になる。
`RealAuthService` は「入力ミスの再試行に備えて」保留中の認証を戻す（services_impl.rs:262-268）が、
フローは最初の試行で消費されているので、その再試行は成功しない。
-/
theorem retry_after_failed_exchange_fails (flows : Flows) (stateId : Nat)
    (returned returned' : Option Nat) (now now' : Int) (ok' : Bool)
    (h : (exchange flows stateId returned now false).1 = .exchangeFailed) :
    let flows' := (exchange flows stateId returned now false).2
    (exchange flows' stateId returned' now' ok').1 = .invalidState ∨
      (exchange flows' stateId returned' now' ok').1 = .stateMismatch := by
  intro flows'
  have hgone : flows'.get stateId = none :=
    flow_consumed flows stateId returned now false (by rw [h]; decide)
  unfold exchange
  cases hm : isMismatch flows' stateId returned' <;> simp [hgone]

/-- 成功するのは、フローがあり、期限内で、（state が渡されたなら）一致し、交換が成功したときだけ -/
theorem exchange_ok_iff (flows : Flows) (stateId : Nat) (returned : Option Nat) (now : Int)
    (ok : Bool) :
    (exchange flows stateId returned now ok).1 = .ok ↔
      ∃ f, flows.get stateId = some f ∧ flowValid now f = true ∧ ok = true ∧
        (∀ r, returned = some r → f.csrf = r) := by
  unfold exchange
  cases hget : flows.get stateId with
  | none => cases returned <;> simp [isMismatch, hget]
  | some f =>
    cases returned with
    | none => cases hv : flowValid now f <;> cases ok <;> simp [isMismatch, hv]
    | some r =>
      by_cases hr : f.csrf = r
      · cases hv : flowValid now f <;> cases ok <;> simp [isMismatch, hget, hv, hr]
      · simp [isMismatch, hget, hr]

end ZvmSpec.Auth
