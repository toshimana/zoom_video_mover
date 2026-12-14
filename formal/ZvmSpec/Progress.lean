/-
D. 進捗表示

対象（Rust）:
- `src/gui/state.rs` の `DownloadView::{apply, update_file, current_entry}`
- `src/messages.rs` の `OverallProgressSnapshot::{finished_files, fraction}`

モデル化の方針:
- バイト数や件数は自然数で表す（u64 / usize の溢れは扱わない）。
- 進捗率は浮動小数点なので、Lean では「分子と分母の組」で表し、0 ≤ 分子 ≤ 分母、分母 > 0 を示す。
  Rust の値は、この分子 ÷ 分母を f64 で計算して f32 にしたもの。
-/

namespace ZvmSpec.Progress

/-! ## 進行中のファイルの一覧 -/

/-- 進行中のファイル: (ファイル名, 受信バイト, 総バイト) -/
structure Entry where
  name : String
  bytes : Nat
  total : Option Nat
deriving DecidableEq, Repr

/-- Rust の `DownloadView`（`overall` は別に扱う） -/
structure View where
  active : List Entry
  current : Option String
deriving DecidableEq, Repr

/-- 初期値（`DownloadView::default()`） -/
def View.empty : View := { active := [], current := none }

/-- 進捗イベント（表示の状態に関わる部分） -/
inductive Event where
  | started (name : String) (total : Option Nat)
  | progress (name : String) (bytes : Nat) (total : Option Nat)
  | retrying (name : String)
  /-- 完了・スキップ・失敗（どれも同じ処理） -/
  | finished (name : String)
  /-- `Overall` と `Notice`（一覧と現在ファイルは変えない） -/
  | other
deriving DecidableEq, Repr

/-- 名前が一致する最初の要素を書き換える（`iter_mut().find(..)` で見つけた要素の更新） -/
def setFirst (name : String) (bytes : Nat) (total : Option Nat) : List Entry → List Entry
  | [] => []
  | e :: rest =>
    if e.name = name then { e with bytes := bytes, total := total } :: rest
    else e :: setFirst name bytes total rest

/-- Rust の `update_file` -/
def updateFile (v : View) (name : String) (bytes : Nat) (total : Option Nat) : View :=
  { active :=
      if v.active.any (fun e => e.name = name) then setFirst name bytes total v.active
      else v.active ++ [{ name := name, bytes := bytes, total := total }]
    current := some name }

/-- Rust の `DownloadView::apply` -/
def apply (v : View) : Event → View
  | .started name total => updateFile v name 0 total
  | .progress name bytes total => updateFile v name bytes total
  | .retrying name =>
    let total := (v.active.find? (fun e => e.name = name)).bind (·.total)
    updateFile v name 0 total
  | .finished name =>
    let rest := v.active.filter (fun e => e.name ≠ name)
    { active := rest
      current := if v.current = some name then rest.getLast?.map (·.name) else v.current }
  | .other => v

/-- Rust の `current_entry` -/
def currentEntry (v : View) : Option (Nat × Option Nat) :=
  match v.current with
  | none => none
  | some cur => (v.active.find? (fun e => e.name = cur)).map fun e => (e.bytes, e.total)

/-- 一覧の名前 -/
def View.names (v : View) : List String := v.active.map (·.name)

/-- 不変条件: 名前は重複せず、現在ファイルは一覧にある -/
def View.WF (v : View) : Prop :=
  v.names.Nodup ∧ ∀ n, v.current = some n → n ∈ v.names

/-- `setFirst` は名前の並びを変えない -/
theorem setFirst_names (name : String) (bytes : Nat) (total : Option Nat) (l : List Entry) :
    (setFirst name bytes total l).map (·.name) = l.map (·.name) := by
  induction l with
  | nil => rfl
  | cons e rest ih =>
    simp only [setFirst]
    split <;> simp_all

/-- 名前が一覧にあれば、`setFirst` の後の最初の一致は (bytes, total) を持つ -/
theorem find?_setFirst (name : String) (bytes : Nat) (total : Option Nat) (l : List Entry)
    (h : l.any (fun e => e.name = name) = true) :
    ((setFirst name bytes total l).find? (fun e => e.name = name)).map
      (fun e => (e.bytes, e.total)) = some (bytes, total) := by
  induction l with
  | nil => simp at h
  | cons e rest ih =>
    simp only [setFirst]
    by_cases he : e.name = name
    · simp [he]
    · simp only [he, ite_false, List.find?_cons, decide_false]
      simp only [List.any_cons, he, decide_false, Bool.false_or] at h
      exact ih h

/-- `updateFile` の後の名前の一覧 -/
theorem updateFile_names (v : View) (name : String) (bytes : Nat) (total : Option Nat) :
    (updateFile v name bytes total).names =
      if v.active.any (fun e => e.name = name) then v.names else v.names ++ [name] := by
  simp only [updateFile, View.names]
  split <;> simp [setFirst_names]

/-- `updateFile` は不変条件を保つ -/
theorem updateFile_wf (v : View) (h : v.WF) (name : String) (bytes : Nat) (total : Option Nat) :
    (updateFile v name bytes total).WF := by
  obtain ⟨hnd, _⟩ := h
  have hmem : name ∈ (updateFile v name bytes total).names := by
    rw [updateFile_names]
    split
    · rename_i ha
      simp only [List.any_eq_true, decide_eq_true_eq] at ha
      obtain ⟨e, he, rfl⟩ := ha
      exact List.mem_map_of_mem he
    · simp
  refine ⟨?_, ?_⟩
  · rw [updateFile_names]
    split
    · exact hnd
    · rename_i ha
      rw [List.nodup_append]
      refine ⟨hnd, by simp, ?_⟩
      intro a ha' b hb
      simp only [List.mem_singleton] at hb
      subst hb
      rintro rfl
      apply ha
      simp only [View.names, List.mem_map] at ha'
      obtain ⟨e, he, hen⟩ := ha'
      simp only [List.any_eq_true, decide_eq_true_eq]
      exact ⟨e, he, hen⟩
  · intro n hn
    simp only [updateFile, Option.some.injEq] at hn
    subst hn
    exact hmem

theorem empty_wf : View.empty.WF := by
  simp [View.WF, View.empty, View.names]

/-- どのイベントも不変条件を保つ -/
theorem apply_wf (v : View) (e : Event) (h : v.WF) : (apply v e).WF := by
  cases e with
  | started name total => exact updateFile_wf v h name 0 total
  | progress name bytes total => exact updateFile_wf v h name bytes total
  | retrying name => exact updateFile_wf v h name 0 _
  | other => exact h
  | finished name =>
    obtain ⟨hnd, hcur⟩ := h
    have hnames : (apply v (.finished name)).names =
        v.names.filter (fun n => n ≠ name) := by
      simp [apply, View.names, List.filter_map, Function.comp_def]
    refine ⟨?_, ?_⟩
    · rw [hnames]
      exact hnd.filter _
    · intro n hn
      simp only [apply] at hn
      split at hn
      · rename_i hc
        simp only [Option.map_eq_some_iff] at hn
        obtain ⟨e, he, rfl⟩ := hn
        simp only [View.names, apply]
        exact List.mem_map_of_mem (List.mem_of_getLast? he)
      · rename_i hc
        rw [hnames]
        have hne : n ≠ name := by
          rintro rfl
          exact hc hn
        simp [hne, hcur n hn]

/-- 初期値からどんなイベント列を適用しても不変条件が成り立つ -/
theorem foldl_apply_wf (events : List Event) : (events.foldl apply View.empty).WF := by
  suffices ∀ v : View, v.WF → (events.foldl apply v).WF from this _ empty_wf
  induction events with
  | nil => intro v h; exact h
  | cons e rest ih => intro v h; exact ih _ (apply_wf v e h)

/-- 不変条件のもとでは、現在ファイルがあれば `current_entry` は必ず値を返す -/
theorem currentEntry_isSome (v : View) (h : v.WF) (hc : v.current.isSome) :
    (currentEntry v).isSome := by
  obtain ⟨_, hcur⟩ := h
  unfold currentEntry
  match hv : v.current, hc with
  | some cur, _ =>
    have hm := hcur cur hv
    simp only [View.names, List.mem_map] at hm
    obtain ⟨e, he, hen⟩ := hm
    simp only [Option.isSome_map]
    rw [List.find?_isSome]
    exact ⟨e, he, by simp [hen]⟩

/-- `update_file` の事後条件: そのファイルのエントリが (bytes, total) になり、現在ファイルになる -/
theorem updateFile_spec (v : View) (name : String) (bytes : Nat) (total : Option Nat) :
    (updateFile v name bytes total).current = some name ∧
      currentEntry (updateFile v name bytes total) = some (bytes, total) := by
  refine ⟨rfl, ?_⟩
  simp only [currentEntry, updateFile]
  split
  · rename_i ha
    exact find?_setFirst name bytes total v.active ha
  · rename_i ha
    have hnone : v.active.find? (fun e => e.name = name) = none := by
      rw [List.find?_eq_none]
      intro x hx hxn
      apply ha
      simp only [List.any_eq_true]
      exact ⟨x, hx, hxn⟩
    simp [List.find?_append, hnone]

/-- 終了したファイルは一覧から外れる -/
theorem finished_removes (v : View) (name : String) :
    name ∉ (apply v (.finished name)).names := by
  simp [apply, View.names]

/-! ## 全体の進捗率 -/

/-- Rust の `OverallProgressSnapshot` -/
structure Overall where
  totalFiles : Nat
  completedFiles : Nat
  skippedFiles : Nat
  failedFiles : Nat
  bytesReceived : Nat
  totalBytes : Option Nat
deriving DecidableEq, Repr

/-- Rust の `finished_files` -/
def Overall.finishedFiles (o : Overall) : Nat := o.completedFiles + o.skippedFiles + o.failedFiles

/-- ファイル数を基準にした進捗率（分子, 分母） -/
def Overall.byFiles (o : Overall) : Nat × Nat :=
  if 0 < o.totalFiles then (min o.finishedFiles o.totalFiles, o.totalFiles) else (0, 1)

/--
Rust の `fraction` を (分子, 分母) で表したもの。
`clamp(0.0, 1.0)` は、分子を分母で頭打ちにすることに当たる。
-/
def Overall.fraction (o : Overall) : Nat × Nat :=
  match o.totalBytes with
  | some total => if 0 < total then (min o.bytesReceived total, total) else o.byFiles
  | none => o.byFiles

/-- 事後条件「戻り値は常に 0.0〜1.0」: 分母は正で、分子は分母以下 -/
theorem fraction_bounds (o : Overall) : 0 < o.fraction.2 ∧ o.fraction.1 ≤ o.fraction.2 := by
  simp only [Overall.fraction, Overall.byFiles]
  split <;> (try split) <;> (try split) <;> simp_all <;> omega

/-- 総バイト数が既知（> 0）ならバイト数基準 -/
theorem fraction_by_bytes (o : Overall) (total : Nat) (h : o.totalBytes = some total)
    (hpos : 0 < total) : o.fraction = (min o.bytesReceived total, total) := by
  simp [Overall.fraction, h, hpos]

/--
頭打ちが実際に必要になる値を、型は排除していない（終了数 > 総数、受信 > 総バイト）。
`BatchTracker` の「完了 + スキップ + 失敗 + キャンセル ≤ 総数」（services_impl.rs:649）は検査されていない。
-/
theorem clamp_is_needed :
    ∃ o : Overall, o.totalFiles < o.finishedFiles ∧ o.fraction = (o.totalFiles, o.totalFiles) := by
  refine ⟨{ totalFiles := 1, completedFiles := 2, skippedFiles := 0, failedFiles := 0,
            bytesReceived := 0, totalBytes := none }, ?_, ?_⟩ <;> decide

end ZvmSpec.Progress
