/-
A. ウィンドウの配置

対象（Rust）: `src/window_placement.rs` の `fit_axis` / `fit_rect`

モデル化の方針:
- Rust は i32 を i64 に広げて計算する。i64 の範囲では溢れないので、Lean では `Int` で計算する。
- 最後の `i32::try_from(..).ok()?` は、「i32 の範囲にあれば `some`、なければ `none`」として写す。
- 入力が i32 の範囲にあることは、定理の仮定（`InI32`）として明示する。
-/

namespace ZvmSpec.Geometry

/-- i32 の最小値 -/
def i32Min : Int := -2147483648

/-- i32 の最大値 -/
def i32Max : Int := 2147483647

/-- 値が i32 の範囲にある -/
abbrev InI32 (x : Int) : Prop := i32Min ≤ x ∧ x ≤ i32Max

/-- Rust の `PixelRect`（不変条件なし。幅や高さが 0 以下の値も表せる） -/
structure Rect where
  left : Int
  top : Int
  right : Int
  bottom : Int
deriving DecidableEq, Repr

/-- 4 辺がすべて i32 の範囲にある -/
abbrev Rect.InI32 (r : Rect) : Prop :=
  Geometry.InI32 r.left ∧ Geometry.InI32 r.top ∧ Geometry.InI32 r.right ∧ Geometry.InI32 r.bottom

/-- 幅と高さが正 -/
abbrev Rect.Positive (r : Rect) : Prop := r.left < r.right ∧ r.top < r.bottom

/-- `inner` が `outer` の中にある -/
abbrev Rect.Contains (outer inner : Rect) : Prop :=
  outer.left ≤ inner.left ∧ outer.top ≤ inner.top ∧
  inner.right ≤ outer.right ∧ inner.bottom ≤ outer.bottom

/-- Rust の `i64::min` -/
def imin (a b : Int) : Int := if a ≤ b then a else b

/--
Rust の `i64::clamp(self, min, max)`。
Rust は `min > max` のときパニックする。呼び出しがこの前提を満たすことは `fitAxis_clamp_pre` で示す。
-/
def clamp (x lo hi : Int) : Int := if x < lo then lo else if hi < x then hi else x

/-- Rust の `fit_axis`: 区間 `[s, e)` を `[ws, we)` に収める -/
def fitAxis (s e ws we : Int) : Option (Int × Int) :=
  if e - s ≤ 0 ∨ we - ws ≤ 0 then none
  else
    let newLen := imin (e - s) (we - ws)
    let newStart := clamp s ws (we - newLen)
    let newEnd := newStart + newLen
    if InI32 newStart ∧ InI32 newEnd then some (newStart, newEnd) else none

/-- Rust の `fit_rect`: ウィンドウの矩形を作業領域に収めた矩形（変わらなければ `none`） -/
def fitRect (window work : Rect) : Option Rect :=
  match fitAxis window.left window.right work.left work.right with
  | none => none
  | some (l, r) =>
    match fitAxis window.top window.bottom work.top work.bottom with
    | none => none
    | some (t, b) =>
      let fitted : Rect := { left := l, top := t, right := r, bottom := b }
      if fitted = window then none else some fitted

/-! ## 1 つの軸についての定理 -/

/-- `clamp` の前提（下限 ≤ 上限）は、長さが正なら必ず成り立つ（Rust の `clamp` はパニックしない） -/
theorem fitAxis_clamp_pre (s e ws we : Int) (_hlen : 0 < e - s) (hwork : 0 < we - ws) :
    ws ≤ we - imin (e - s) (we - ws) := by
  have _ := hwork
  unfold imin
  split <;> omega

/-- どちらかの長さが 0 以下なら `none` -/
theorem fitAxis_none_of_degenerate (s e ws we : Int) (h : e - s ≤ 0 ∨ we - ws ≤ 0) :
    fitAxis s e ws we = none := by
  unfold fitAxis
  simp [h]

/--
入力が i32 の範囲にあり、どちらの長さも正なら、必ず `some` を返す（i32 への変換は失敗しない）。
結果は作業領域の中にあり、長さは `min`、収まっている軸は動かない。
-/
theorem fitAxis_spec (s e ws we : Int)
    (hws : InI32 ws) (hwe : InI32 we) (hlen : 0 < e - s) (hwork : 0 < we - ws) :
    ∃ ns ne, fitAxis s e ws we = some (ns, ne) ∧
      ws ≤ ns ∧ ne ≤ we ∧
      ne - ns = imin (e - s) (we - ws) ∧
      (ws ≤ s ∧ e ≤ we → ns = s ∧ ne = e) := by
  unfold fitAxis imin clamp InI32 i32Min i32Max at *
  have hd : ¬(e - s ≤ 0 ∨ we - ws ≤ 0) := by omega
  simp only [hd, ite_false]
  repeat' split
  all_goals first | omega | (refine ⟨_, _, rfl, ?_⟩; omega)

/-- `imin` は 2 つの値以下で、どちらかに等しい -/
theorem imin_spec (a b : Int) : imin a b ≤ a ∧ imin a b ≤ b ∧ (imin a b = a ∨ imin a b = b) := by
  unfold imin
  split <;> omega

/-- `lo ≤ hi` なら `clamp` の結果は `[lo, hi]` にあり、`x` が既に `[lo, hi]` にあれば `x` のまま -/
theorem clamp_spec (x lo hi : Int) (h : lo ≤ hi) :
    lo ≤ clamp x lo hi ∧ clamp x lo hi ≤ hi ∧ (lo ≤ x → x ≤ hi → clamp x lo hi = x) := by
  unfold clamp
  split
  · omega
  · split <;> omega

/-- `fitAxis` が `some` を返したときの中身を、定義の各段階の値で表す -/
theorem fitAxis_eq_some (s e ws we ns ne : Int) (h : fitAxis s e ws we = some (ns, ne)) :
    ¬(e - s ≤ 0 ∨ we - ws ≤ 0) ∧
      ns = clamp s ws (we - imin (e - s) (we - ws)) ∧
      ne = ns + imin (e - s) (we - ws) ∧ InI32 ns ∧ InI32 ne := by
  unfold fitAxis at h
  split at h
  · cases h
  · rename_i hd
    dsimp only at h
    split at h
    · rename_i hi
      cases h
      exact ⟨hd, rfl, rfl, hi⟩
    · cases h

/-- `some` を返したなら、結果は作業領域の中にあり、i32 の範囲にあり、長さは `min`（入力への仮定なし） -/
theorem fitAxis_some (s e ws we ns ne : Int) (h : fitAxis s e ws we = some (ns, ne)) :
    0 < e - s ∧ 0 < we - ws ∧ ws ≤ ns ∧ ne ≤ we ∧ InI32 ns ∧ InI32 ne ∧
      ne - ns = imin (e - s) (we - ws) ∧
      (ws ≤ s ∧ e ≤ we → ns = s ∧ ne = e) := by
  obtain ⟨hd, hns, hne, hi1, hi2⟩ := fitAxis_eq_some s e ws we ns ne h
  have hm := imin_spec (e - s) (we - ws)
  have hc := clamp_spec s ws (we - imin (e - s) (we - ws)) (by omega)
  rw [← hns] at hc
  refine ⟨by omega, by omega, by omega, by omega, hi1, hi2, by omega, fun hin => ?_⟩
  have := hc.2.2 hin.1 (by omega)
  omega

/-- 収まっている区間をもう一度収めても変わらない -/
theorem fitAxis_fixed (s e ws we : Int)
    (hs : InI32 s) (he : InI32 e) (hlen : 0 < e - s) (hin : ws ≤ s ∧ e ≤ we) :
    fitAxis s e ws we = some (s, e) := by
  have hd : ¬(e - s ≤ 0 ∨ we - ws ≤ 0) := by omega
  have hl : imin (e - s) (we - ws) = e - s := by
    have := imin_spec (e - s) (we - ws)
    omega
  have hc : clamp s ws (we - (e - s)) = s :=
    (clamp_spec s ws (we - (e - s)) (by omega)).2.2 hin.1 (by omega)
  have hse : s + (e - s) = e := by omega
  unfold fitAxis
  simp only [hd, ite_false, hl, hc, hse]
  split
  · rfl
  · rename_i hn
    exact absurd ⟨hs, he⟩ hn

/-! ## 矩形についての定理（`fit_rect` の doc コメントの事後条件） -/

/-- `fitRect` が `some r` を返すことを、2 つの軸の `fitAxis` の結果に分解する -/
theorem fitRect_eq_some (window work r : Rect) (h : fitRect window work = some r) :
    fitAxis window.left window.right work.left work.right = some (r.left, r.right) ∧
      fitAxis window.top window.bottom work.top work.bottom = some (r.top, r.bottom) ∧
      r ≠ window := by
  unfold fitRect at h
  split at h
  · cases h
  · rename_i l rr hx
    split at h
    · cases h
    · rename_i t b hy
      dsimp only at h
      split at h
      · cases h
      · rename_i hne
        cases h
        exact ⟨hx, hy, hne⟩

/-- 2 つの軸の `fitAxis` が入力をそのまま返すなら `fitRect` は `none` -/
theorem fitRect_none_of_axes_fixed (window work : Rect)
    (hx : fitAxis window.left window.right work.left work.right = some (window.left, window.right))
    (hy : fitAxis window.top window.bottom work.top work.bottom = some (window.top, window.bottom)) :
    fitRect window work = none := by
  unfold fitRect
  simp only [hx, hy, ite_true]

/-- 事後条件 1: `work` または `window` の幅か高さが 0 以下なら `none` -/
theorem fitRect_none_of_degenerate (window work : Rect)
    (h : ¬ window.Positive ∨ ¬ work.Positive) : fitRect window work = none := by
  cases hr : fitRect window work with
  | none => rfl
  | some r =>
    obtain ⟨hx, hy, _⟩ := fitRect_eq_some window work r hr
    have ax := fitAxis_some _ _ _ _ _ _ hx
    have ay := fitAxis_some _ _ _ _ _ _ hy
    simp only [Rect.Positive] at h
    omega

/-- 事後条件 2: `window` が `work` の中に収まっていれば `none` -/
theorem fitRect_none_of_contains (window work : Rect) (h : work.Contains window) :
    fitRect window work = none := by
  cases hr : fitRect window work with
  | none => rfl
  | some r =>
    obtain ⟨hx, hy, hne⟩ := fitRect_eq_some window work r hr
    have ax := fitAxis_some _ _ _ _ _ _ hx
    have ay := fitAxis_some _ _ _ _ _ _ hy
    simp only [Rect.Contains] at h
    exfalso
    apply hne
    cases r
    cases window
    simp only [Rect.mk.injEq] at *
    omega

/--
事後条件 3: `some r` なら、`r` は `work` の中にあり、i32 の範囲にあり、
幅と高さは `min`、`window` とは異なる。
-/
theorem fitRect_some (window work r : Rect) (h : fitRect window work = some r) :
    work.Contains r ∧ r.InI32 ∧ r.Positive ∧ r ≠ window ∧
      r.right - r.left = imin (window.right - window.left) (work.right - work.left) ∧
      r.bottom - r.top = imin (window.bottom - window.top) (work.bottom - work.top) := by
  obtain ⟨hx, hy, hne⟩ := fitRect_eq_some window work r h
  have ax := fitAxis_some _ _ _ _ _ _ hx
  have ay := fitAxis_some _ _ _ _ _ _ hy
  unfold imin at *
  refine ⟨?_, ?_, ?_, hne, ?_, ?_⟩
  all_goals simp only [Rect.Contains, Rect.InI32, Rect.Positive, InI32] at *
  all_goals (try split at ax) <;> (try split at ay) <;> (try split) <;> omega

/-- 事後条件 3（続き）: 冪等。`some r` なら `fitRect r work = none` -/
theorem fitRect_idempotent (window work r : Rect) (h : fitRect window work = some r) :
    fitRect r work = none := by
  have hs := fitRect_some window work r h
  exact fitRect_none_of_contains r work hs.1

/--
`none` ⇔ 収まっている（どちらも幅と高さが正で、作業領域が i32 の範囲にあるとき）。
既存の proptest `prop_result_fits_in_work_area` の最後の性質に当たる。
-/
theorem fitRect_none_iff_contains (window work : Rect)
    (hw : window.Positive) (hk : work.Positive) (hki : work.InI32) :
    fitRect window work = none ↔ work.Contains window := by
  refine ⟨fun h => ?_, fitRect_none_of_contains window work⟩
  obtain ⟨hki1, hki2, hki3, hki4⟩ := hki
  obtain ⟨ns, ne, hx, hx1, hx2, -, -⟩ :=
    fitAxis_spec window.left window.right work.left work.right hki1 hki3 (by omega) (by omega)
  obtain ⟨nt, nb, hy, hy1, hy2, -, -⟩ :=
    fitAxis_spec window.top window.bottom work.top work.bottom hki2 hki4 (by omega) (by omega)
  unfold fitRect at h
  simp only [hx, hy] at h
  split at h
  · rename_i heq
    cases window
    simp only [Rect.mk.injEq] at heq
    simp only [Rect.Contains]
    omega
  · cases h

/-- 収まっている軸は動かない（横） -/
theorem fitRect_keeps_fitting_x (window work r : Rect) (h : fitRect window work = some r)
    (hx : work.left ≤ window.left ∧ window.right ≤ work.right) :
    r.left = window.left ∧ r.right = window.right := by
  obtain ⟨hax, -, -⟩ := fitRect_eq_some window work r h
  exact (fitAxis_some _ _ _ _ _ _ hax).2.2.2.2.2.2.2 hx

/-- 収まっている軸は動かない（縦） -/
theorem fitRect_keeps_fitting_y (window work r : Rect) (h : fitRect window work = some r)
    (hy : work.top ≤ window.top ∧ window.bottom ≤ work.bottom) :
    r.top = window.top ∧ r.bottom = window.bottom := by
  obtain ⟨-, hay, -⟩ := fitRect_eq_some window work r h
  exact (fitAxis_some _ _ _ _ _ _ hay).2.2.2.2.2.2.2 hy

end ZvmSpec.Geometry
