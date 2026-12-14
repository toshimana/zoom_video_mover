/-
C. 日付範囲の月分割

対象（Rust）: `src/services_impl.rs` の `split_into_monthly_chunks`

モデル化の方針:
- 日付は、順序を保つ整数（キー）で表す。
- 暦については「翌月 1 日は当日より後」「翌日は当日より後」だけを仮定した抽象（`Calendar`）の上で証明する。
- 表の生成には具体的な暦（`civil`）を使い、それが `Calendar` の仮定を満たすことを証明する。

仮定（README に記載）:
- chrono の表せる範囲の端は扱わない。Rust では `to` が `NaiveDate::MAX` のとき `to + 1 日` がパニックし、
  翌月 1 日が範囲外のとき `from_ymd_opt` が `None` を返す。GUI から来る日付は `%Y-%m-%d` で読んだ値。
-/

namespace ZvmSpec.Chunks

/-- 暦の抽象。日付は順序を保つ整数で表す -/
structure Calendar where
  /-- その日付の翌月 1 日 -/
  nextMonthFirst : Int → Int
  /-- その日付の翌日 -/
  nextDay : Int → Int
  nextMonthFirst_gt : ∀ d, d < nextMonthFirst d
  nextDay_gt : ∀ d, d < nextDay d
  /-- 月の途中の日の翌日は、その月の翌月 1 日を越えない -/
  nextDay_le : ∀ a d, a ≤ d → d < nextMonthFirst a → nextDay d ≤ nextMonthFirst a

/-- Rust の `split_into_monthly_chunks(from, to)` -/
def split (cal : Calendar) (lo hi : Int) : List (Int × Int) :=
  if lo ≤ hi then
    let chunkEnd :=
      if cal.nextMonthFirst lo ≤ hi then cal.nextMonthFirst lo else cal.nextDay hi
    (lo, chunkEnd) :: split cal chunkEnd hi
  else []
termination_by (hi + 1 - lo).toNat
decreasing_by
  have h1 := cal.nextMonthFirst_gt lo
  have h2 := cal.nextDay_gt hi
  split <;> omega

/-- 1 段だけ展開した形 -/
theorem split_unfold (cal : Calendar) (lo hi : Int) :
    split cal lo hi =
      if lo ≤ hi then
        (lo, if cal.nextMonthFirst lo ≤ hi then cal.nextMonthFirst lo else cal.nextDay hi) ::
          split cal (if cal.nextMonthFirst lo ≤ hi then cal.nextMonthFirst lo else cal.nextDay hi) hi
      else [] := by
  rw [split]

/-- 隣り合う要素が端を共有する -/
def Adjacent : List (Int × Int) → Prop
  | [] => True
  | [_] => True
  | a :: b :: rest => a.2 = b.1 ∧ Adjacent (b :: rest)

/-- `from > to` ⇔ 空 -/
theorem split_eq_nil_iff (cal : Calendar) (lo hi : Int) : split cal lo hi = [] ↔ hi < lo := by
  rw [split_unfold]
  split <;> simp <;> omega

/-- 先頭のチャンクは `from` から始まる -/
theorem split_head (cal : Calendar) (lo hi : Int) (h : lo ≤ hi) :
    ∃ e rest, split cal lo hi = (lo, e) :: rest := by
  rw [split_unfold]
  simp only [h, ↓reduceIte, List.cons.injEq, Prod.mk.injEq, true_and]
  exact ⟨_, _, rfl, rfl⟩

/-- 末尾のチャンクは `to` の翌日で終わる -/
theorem split_last (cal : Calendar) (lo hi : Int) (h : lo ≤ hi) :
    ((split cal lo hi).getLast?).map Prod.snd = some (cal.nextDay hi) := by
  fun_induction split cal lo hi with
  | case1 lo hle e ih =>
    by_cases hn : cal.nextMonthFirst lo ≤ hi
    · have hle' : e ≤ hi := by simp only [e, hn, dite_true]
      obtain ⟨e', rest, hr⟩ := split_head cal e hi hle'
      rw [hr] at ih ⊢
      rw [List.getLast?_cons_cons]
      exact ih hle'
    · have he : e = cal.nextDay hi := by simp only [e, hn, dite_false]
      have hgt := cal.nextDay_gt hi
      have hnil : split cal e hi = [] := (split_eq_nil_iff cal e hi).2 (by omega)
      rw [hnil]; simp [he]
  | case2 lo hn => exact absurd h hn

/-- 隣り合うチャンクは端を共有する（`chunks[i].1 = chunks[i+1].0`） -/
theorem split_adjacent (cal : Calendar) (lo hi : Int) : Adjacent (split cal lo hi) := by
  fun_induction split cal lo hi with
  | case1 lo hle e ih =>
    by_cases hle' : e ≤ hi
    · obtain ⟨e', rest, hr⟩ := split_head cal e hi hle'
      rw [hr] at ih ⊢
      exact ⟨rfl, ih⟩
    · rw [(split_eq_nil_iff cal e hi).2 (by omega)]
      trivial
  | case2 => trivial

/-- `split_chunk` の本体（暦の仮定 `nextDay_le` を引数で受け取る形） -/
theorem split_chunk_of (cal : Calendar)
    (hcal : ∀ a d, a ≤ d → d < cal.nextMonthFirst a → cal.nextDay d ≤ cal.nextMonthFirst a)
    (lo hi : Int) (c : Int × Int) (hc : c ∈ split cal lo hi) :
    c.1 < c.2 ∧ lo ≤ c.1 ∧ c.1 ≤ hi ∧ c.2 ≤ cal.nextDay hi ∧ c.2 ≤ cal.nextMonthFirst c.1 := by
  fun_induction split cal lo hi with
  | case1 lo hle e ih =>
    have h1 := cal.nextMonthFirst_gt lo
    have h2 := cal.nextDay_gt hi
    have he : lo < e := by simp only [e]; split <;> omega
    rcases List.mem_cons.1 hc with rfl | hc
    · by_cases hn : cal.nextMonthFirst lo ≤ hi
      · have : e = cal.nextMonthFirst lo := by simp only [e, hn, dite_true]
        simp only; omega
      · have : e = cal.nextDay hi := by simp only [e, hn, dite_false]
        have := hcal lo hi hle (by omega)
        simp only; omega
    · have := ih hc
      omega
  | case2 => simp at hc

/--
各チャンク `(a, b)` について:
空でない（`a < b`）、`from` 以降、開始は `to` 以前、終了は `to` の翌日以前、翌月 1 日を越えない（1 か月以内）。
-/
theorem split_chunk (cal : Calendar) (lo hi : Int) (c : Int × Int) (hc : c ∈ split cal lo hi) :
    c.1 < c.2 ∧ lo ≤ c.1 ∧ c.1 ≤ hi ∧ c.2 ≤ cal.nextDay hi ∧ c.2 ≤ cal.nextMonthFirst c.1 :=
  split_chunk_of cal cal.nextDay_le lo hi c hc

/-- 被覆: 範囲内のどの日付も、どれかのチャンクの半開区間 `[a, b)` に入る -/
theorem split_covers (cal : Calendar) (lo hi d : Int) (hlo : lo ≤ d) (hhi : d ≤ hi) :
    ∃ c ∈ split cal lo hi, c.1 ≤ d ∧ d < c.2 := by
  fun_induction split cal lo hi with
  | case1 lo hle e ih =>
    have he : lo < e := by
      have h1 := cal.nextMonthFirst_gt lo
      have h2 := cal.nextDay_gt hi
      simp only [e]; split <;> omega
    by_cases hd : d < e
    · exact ⟨(lo, e), List.mem_cons_self, hlo, hd⟩
    · obtain ⟨c, hc, h1, h2⟩ := ih (by omega)
      exact ⟨c, List.mem_cons_of_mem _ hc, h1, h2⟩
  | case2 lo hn => omega

/-- チャンクの数は、範囲の長さ（キーの差 + 1）以下（ループは止まる） -/
theorem split_length_le (cal : Calendar) (lo hi : Int) :
    ((split cal lo hi).length : Int) ≤ max 0 (hi + 1 - lo) := by
  fun_induction split cal lo hi with
  | case1 lo hle e ih =>
    have he : lo < e := by
      have h1 := cal.nextMonthFirst_gt lo
      have h2 := cal.nextDay_gt hi
      simp only [e]; split <;> omega
    simp only [List.length_cons]
    omega
  | case2 => simp only [List.length_nil]; omega

/-! ## 具体的な暦（表の生成に使う） -/

/-- 年月日（グレゴリオ暦） -/
structure Date where
  year : Int
  month : Nat
  day : Nat
deriving DecidableEq, Repr

/-- うるう年 -/
def isLeap (y : Int) : Bool := (y % 4 == 0 && y % 100 != 0) || y % 400 == 0

/-- その月の日数 -/
def daysInMonth (y : Int) (m : Nat) : Nat :=
  if m == 2 then (if isLeap y then 29 else 28)
  else if m == 4 || m == 6 || m == 9 || m == 11 then 30
  else 31

/-- 順序を保つキー（1 か月を 31、1 年を 372 として並べる。連続ではない） -/
def Date.key (d : Date) : Int := d.year * 372 + ((d.month : Int) - 1) * 31 + ((d.day : Int) - 1)

/-- キーから年月日に戻す -/
def Date.ofKey (k : Int) : Date :=
  { year := k / 372, month := ((k % 372) / 31).toNat + 1, day := ((k % 372) % 31).toNat + 1 }

/-- キーの上での「翌月 1 日」 -/
def civilNextMonthFirst (k : Int) : Int :=
  let d := Date.ofKey k
  if d.month == 12 then (d.year + 1) * 372 else d.year * 372 + (d.month : Int) * 31

/-- キーの上での「翌日」 -/
def civilNextDay (k : Int) : Int :=
  let d := Date.ofKey k
  if d.day < daysInMonth d.year d.month then k + 1 else civilNextMonthFirst k

theorem civilNextMonthFirst_gt (k : Int) : k < civilNextMonthFirst k := by
  simp only [civilNextMonthFirst, Date.ofKey]
  have h0 : 0 ≤ (k % 372) / 31 := Int.ediv_nonneg (Int.emod_nonneg _ (by decide)) (by decide)
  have ht : ((k % 372 / 31).toNat : Int) = k % 372 / 31 := Int.toNat_of_nonneg h0
  by_cases hm : ((k % 372 / 31).toNat + 1 == 12) = true <;>
    simp only [hm, ↓reduceIte, Bool.false_eq_true]
  · omega
  · push_cast; omega

theorem civilNextDay_gt (k : Int) : k < civilNextDay k := by
  have := civilNextMonthFirst_gt k
  simp only [civilNextDay]
  split <;> omega

/-- キーの上での翌月 1 日は、31 の倍数への切り上げ（次の倍数） -/
theorem civilNextMonthFirst_eq (k : Int) : civilNextMonthFirst k = (k / 31 + 1) * 31 := by
  simp only [civilNextMonthFirst, Date.ofKey]
  have h0 : 0 ≤ (k % 372) / 31 := Int.ediv_nonneg (Int.emod_nonneg _ (by decide)) (by decide)
  have ht : ((k % 372 / 31).toNat : Int) = k % 372 / 31 := Int.toNat_of_nonneg h0
  by_cases hm : ((k % 372 / 31).toNat + 1 == 12) = true <;>
    simp only [hm, ↓reduceIte, Bool.false_eq_true]
  · simp only [beq_iff_eq] at hm
    omega
  · push_cast; omega

/-- 具体的な暦は `split_chunk_of` の仮定を満たす -/
theorem civilNextDay_le (a d : Int) (had : a ≤ d) (hd : d < civilNextMonthFirst a) :
    civilNextDay d ≤ civilNextMonthFirst a := by
  have ha := civilNextMonthFirst_eq a
  have hd' := civilNextMonthFirst_eq d
  simp only [civilNextDay]
  split <;> omega

/-- 具体的な暦は `Calendar` の仮定を満たす -/
def civil : Calendar where
  nextMonthFirst := civilNextMonthFirst
  nextDay := civilNextDay
  nextMonthFirst_gt := civilNextMonthFirst_gt
  nextDay_gt := civilNextDay_gt
  nextDay_le := civilNextDay_le

/-- 具体的な暦では `split_chunk` の結論が成り立つ -/
theorem split_chunk_civil (lo hi : Int) (c : Int × Int) (hc : c ∈ split civil lo hi) :
    c.1 < c.2 ∧ lo ≤ c.1 ∧ c.1 ≤ hi ∧ c.2 ≤ civil.nextDay hi ∧ c.2 ≤ civil.nextMonthFirst c.1 :=
  split_chunk_of civil civilNextDay_le lo hi c hc

/-- 年月日で受け取り、年月日で返す版（表の生成用） -/
def splitDates (lo hi : Date) : List (Date × Date) :=
  (split civil lo.key hi.key).map fun (a, b) => (Date.ofKey a, Date.ofKey b)

/-- 実在する日付か -/
def Date.Valid (d : Date) : Prop :=
  1 ≤ d.month ∧ d.month ≤ 12 ∧ 1 ≤ d.day ∧ d.day ≤ daysInMonth d.year d.month

/-- 月の日数は 31 以下 -/
theorem daysInMonth_le (y : Int) (m : Nat) : daysInMonth y m ≤ 31 := by
  unfold daysInMonth
  split
  · split <;> decide
  · split <;> decide

/-- 実在する日付は、キーにして戻すと元に戻る -/
theorem Date.ofKey_key (d : Date) (h : d.Valid) : Date.ofKey d.key = d := by
  obtain ⟨y, m, dd⟩ := d
  obtain ⟨h1, h2, h3, h4⟩ := h
  have h5 := daysInMonth_le y m
  simp only at h1 h2 h3 h4
  simp only [Date.ofKey, Date.key, Date.mk.injEq]
  refine ⟨by omega, by omega, by omega⟩

end ZvmSpec.Chunks
