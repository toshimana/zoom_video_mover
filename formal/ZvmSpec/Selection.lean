/-
H. 選択の解決とタスク ID

対象（Rust）:
- `src/services.rs` の `Selection`（録画リストの画面での選択 1 件。会議全体か、会議の中の 1 ファイル）
- `src/services_impl.rs` の `resolve_selected_files`（選択から、ダウンロードの対象のファイルを決める）
- `src/services_impl.rs` の `task_id`（`format!("{index}:{}-{}", meeting.uuid, file.stable_id())`）

モデル化の方針:
- 文字列は文字のリスト（`List Char`）で表す。
- 会議は、UUID と、ファイルの識別子（`RecordingFile::stable_id()` の結果）の列で表す。
- 選択は `Sel`（Rust の `Selection` と同じ 2 通り）で表し、そのまま `resolve` の入力にする。
  Rust は `HashSet` に入れて引くが、引いた結果は「選択のどれかが、そのファイルを選んでいるか」なので、
  モデルでは選択のリストに対する `any` で表す。
- 結果は (UUID, 識別子) の列で表す。Rust は (会議, ファイル) の参照の組を返すが、重複除去のキーが
  この組なので、Rust の結果を 1 件ずつ (UUID, 識別子) に写した列と、モデルの結果が一致する。
- 手順は Rust と同じ: 会議の順・ファイルの順に見て、選ばれているものを集め、すでに出た (UUID, 識別子) を捨てる。
- タスク ID は、対象の列の i 番目（0 始まり）について、`i` の 10 進表記、`:`、UUID、`-`、識別子をつないだ文字列。

分かったこと（どれも UUID や識別子についての仮定なし）:
- ダウンロードの対象は、画面で選んだものとちょうど一致する（`resolve_exact`）。
- 対象に同じ (UUID, 識別子) は 2 回現れない（`resolve_nodup`）。
- 対象は、選択の並び順や重複によらない（`resolve_congr`）。
- 対象の順序は、録画リストの順（会議の順・ファイルの順）（`resolve_sublist`）。
- タスク ID は互いに異なる（`taskIds_nodup`）。

直す前は、選択を文字列のキー（会議全体は UUID、個別ファイルは `UUID-識別子`）で持っていて、
区切りの `-` が UUID の中にも現れ得るので、選んでいない会議のファイルが対象に入り、タスク ID も衝突した。
同じ入力（`exMeetings`）で直った結果を、末尾の定理で確かめている。
-/

namespace ZvmSpec.Selection

/-- 文字列（文字のリスト） -/
abbrev Str := List Char

/-- 会議: UUID と、録画ファイルの識別子（`stable_id()`）の列 -/
structure Meeting where
  uuid : Str
  files : List Str
  deriving Repr, DecidableEq, Inhabited

/-! ## 選択（Rust の `Selection`） -/

/-- 画面での選択 1 件: 会議全体のチェックか、個別ファイルのチェック -/
inductive Sel where
  /-- 会議全体（`Selection::Meeting { uuid }`） -/
  | meeting (uuid : Str)
  /-- 会議の中の 1 ファイル（`Selection::File { meeting_uuid, file_id }`） -/
  | file (uuid fileId : Str)
  deriving Repr, DecidableEq

/-- 1 つの選択が、会議 `u` のファイル `f` を選んでいるか（計算する版） -/
def Sel.picks : Sel → Str → Str → Bool
  | .meeting u', u, _ => u == u'
  | .file u' f', u, f => u == u' && f == f'

/-- 選択が意図している対象: 会議全体ならその会議の全ファイル、個別ファイルならそのファイル -/
def Sel.wants : Sel → Str → Str → Prop
  | .meeting u', u, _ => u = u'
  | .file u' f', u, f => u = u' ∧ f = f'

theorem Sel.picks_iff {s : Sel} {u f : Str} : s.picks u f = true ↔ s.wants u f := by
  cases s <;> simp [Sel.picks, Sel.wants]

/-! ## 解決（`resolve_selected_files`） -/

/-- 録画リストの全ファイルを、会議の順・ファイルの順に並べた列 -/
def allFiles (ms : List Meeting) : List (Str × Str) :=
  ms.flatMap fun m => m.files.map fun f => (m.uuid, f)

/-- 選択のどれかが、会議 `u` のファイル `f` を選んでいるか（会議全体の選択か、(u, f) の個別の選択がある） -/
def selected (sels : List Sel) (u f : Str) : Bool :=
  sels.any fun s => s.picks u f

/--
重複除去: すでに見たキーを捨て、初めてのキーを残す（Rust の `seen.insert(...)` が false なら飛ばす）。
`seen` はそれまでに見たキー。
-/
def dedupFrom (seen : List (Str × Str)) : List (Str × Str) → List (Str × Str)
  | [] => []
  | x :: xs => if seen.contains x then dedupFrom seen xs else x :: dedupFrom (x :: seen) xs

/--
`resolve_selected_files`: 会議の順・ファイルの順に見て、選ばれているものを集め、すでに出たものを捨てる。
対象のファイルを (UUID, 識別子) の列で返す。
-/
def resolve (ms : List Meeting) (sels : List Sel) : List (Str × Str) :=
  dedupFrom [] ((allFiles ms).filter fun p => selected sels p.1 p.2)

/-! ## 解決の結果の性質 -/

theorem mem_allFiles {ms : List Meeting} {u f : Str} :
    (u, f) ∈ allFiles ms ↔ ∃ m ∈ ms, m.uuid = u ∧ f ∈ m.files := by
  simp only [allFiles, List.mem_flatMap, List.mem_map, Prod.mk.injEq]
  constructor
  · rintro ⟨m, hm, f', hf', hu, rfl⟩
    exact ⟨m, hm, hu, hf'⟩
  · rintro ⟨m, hm, hu, hf⟩
    exact ⟨m, hm, f, hf, hu, rfl⟩

theorem selected_iff {sels : List Sel} {u f : Str} :
    selected sels u f = true ↔ ∃ s ∈ sels, s.wants u f := by
  simp only [selected, List.any_eq_true, Sel.picks_iff]

theorem mem_dedupFrom {seen xs : List (Str × Str)} {x : Str × Str} :
    x ∈ dedupFrom seen xs ↔ x ∈ xs ∧ x ∉ seen := by
  induction xs generalizing seen with
  | nil => simp [dedupFrom]
  | cons y ys ih =>
    simp only [dedupFrom, List.contains_eq_mem, decide_eq_true_eq]
    by_cases hy : y ∈ seen
    · simp only [hy, ↓reduceIte, ih, List.mem_cons]
      constructor
      · rintro ⟨h1, h2⟩
        exact ⟨Or.inr h1, h2⟩
      · rintro ⟨h1 | h1, h2⟩
        · exact absurd (h1 ▸ hy) h2
        · exact ⟨h1, h2⟩
    · simp only [hy, ↓reduceIte, List.mem_cons, ih, not_or]
      constructor
      · rintro (h | ⟨h1, h2, h3⟩)
        · exact ⟨Or.inl h, h ▸ hy⟩
        · exact ⟨Or.inr h1, h3⟩
      · rintro ⟨h1 | h1, h2⟩
        · exact Or.inl h1
        · by_cases hxy : x = y
          · exact Or.inl hxy
          · exact Or.inr ⟨h1, hxy, h2⟩

theorem dedupFrom_nodup (seen xs : List (Str × Str)) : (dedupFrom seen xs).Nodup := by
  induction xs generalizing seen with
  | nil => simp [dedupFrom]
  | cons y ys ih =>
    simp only [dedupFrom, List.contains_eq_mem, decide_eq_true_eq]
    by_cases hy : y ∈ seen
    · simpa [hy] using ih seen
    · simp only [hy, ↓reduceIte, List.nodup_cons]
      exact ⟨by simp [mem_dedupFrom], ih (y :: seen)⟩

theorem dedupFrom_sublist (seen xs : List (Str × Str)) : (dedupFrom seen xs).Sublist xs := by
  induction xs generalizing seen with
  | nil => simp [dedupFrom]
  | cons y ys ih =>
    simp only [dedupFrom]
    split
    · exact (ih seen).cons y
    · exact (ih (y :: seen)).cons_cons y

/-- 結果に同じ (UUID, 識別子) は 2 回現れない（仮定なし） -/
theorem resolve_nodup (ms : List Meeting) (sels : List Sel) : (resolve ms sels).Nodup :=
  dedupFrom_nodup [] _

/-- 結果の特徴づけ: (u, f) が対象になるのは、リストにあって、選ばれているとき -/
theorem mem_resolve {ms : List Meeting} {sels : List Sel} {u f : Str} :
    (u, f) ∈ resolve ms sels ↔ (u, f) ∈ allFiles ms ∧ selected sels u f = true := by
  simp [resolve, mem_dedupFrom, List.mem_filter]

/--
ダウンロードの対象は、画面で選んだものとちょうど一致する（UUID や識別子についての仮定なし）:
(UUID `u`, 識別子 `f`) が対象になるのは、`u` の会議にファイル `f` があり、選択のどれかがそれを意図しているとき。
-/
theorem resolve_exact (ms : List Meeting) (sels : List Sel) (u f : Str) :
    (u, f) ∈ resolve ms sels ↔
      (∃ m ∈ ms, m.uuid = u ∧ f ∈ m.files) ∧ ∃ s ∈ sels, s.wants u f := by
  rw [mem_resolve, mem_allFiles, selected_iff]

/-- `selected` は、選択のリストの要素だけで決まる -/
theorem selected_congr {sels sels' : List Sel} (h : ∀ s, s ∈ sels ↔ s ∈ sels') (u f : Str) :
    selected sels u f = selected sels' u f := by
  apply Bool.eq_iff_iff.mpr
  simp only [selected_iff, h]

/--
対象は、選択の並び順や重複によらない: 選択のリストが要素として同じなら、結果（順序を含む）は同じ。
Rust では、`HashSet` から作った選択の並び順が実行ごとに変わっても、対象とその順序は変わらない。
-/
theorem resolve_congr (ms : List Meeting) {sels sels' : List Sel}
    (h : ∀ s, s ∈ sels ↔ s ∈ sels') : resolve ms sels = resolve ms sels' := by
  unfold resolve
  congr 1
  apply List.filter_congr
  intro p _
  exact selected_congr h p.1 p.2

/-- 対象の順序は録画リストの順: 結果は、全ファイルを会議の順・ファイルの順に並べた列の部分列 -/
theorem resolve_sublist (ms : List Meeting) (sels : List Sel) :
    (resolve ms sels).Sublist (allFiles ms) :=
  (dedupFrom_sublist [] _).trans List.filter_sublist

/-- すべての会議を選べば、同じ (UUID, 識別子) が 2 回ない限り、対象は全ファイル（全選択） -/
theorem resolve_all_meetings (ms : List Meeting) (h : (allFiles ms).Nodup) :
    resolve ms (ms.map fun m => .meeting m.uuid) = allFiles ms := by
  have hsel : ∀ p ∈ allFiles ms, selected (ms.map fun m => .meeting m.uuid) p.1 p.2 = true := by
    rintro ⟨u, f⟩ hp
    obtain ⟨m, hm, rfl, _⟩ := mem_allFiles.mp hp
    exact selected_iff.mpr ⟨.meeting m.uuid, List.mem_map.mpr ⟨m, hm, rfl⟩, rfl⟩
  unfold resolve
  rw [List.filter_eq_self.mpr hsel]
  exact dedupFrom_of_nodup h (by simp)
where
  /-- 重複がなく、見たキーと交わらなければ、重複除去は何もしない -/
  dedupFrom_of_nodup {seen xs : List (Str × Str)} (h : xs.Nodup) (hs : ∀ x ∈ xs, x ∉ seen) :
      dedupFrom seen xs = xs := by
    induction xs generalizing seen with
    | nil => rfl
    | cons y ys ih =>
      rw [List.nodup_cons] at h
      have hy : ¬ seen.contains y = true := by
        simpa using hs y List.mem_cons_self
      simp only [dedupFrom, hy, Bool.false_eq_true, ↓reduceIte]
      congr 1
      apply ih h.2
      intro x hx hx'
      rcases List.mem_cons.mp hx' with rfl | hx'
      · exact h.1 hx
      · exact hs x (List.mem_cons_of_mem _ hx) hx'

/-! ## タスク ID -/

/--
タスク ID（`task_id(index, meeting, file)` = `format!("{index}:{}-{}", meeting.uuid, file.stable_id())`）。
対象の列の `i` 番目（0 始まり）のファイル `p` = (UUID, 識別子) について作る。
-/
def taskId (i : Nat) (p : Str × Str) : Str :=
  Nat.toDigits 10 i ++ ':' :: (p.1 ++ '-' :: p.2)

/-- 列の先頭を `i` 番目として、順にタスク ID を作る（Rust の `enumerate()` で番号を付けるのと同じ） -/
def taskIdsFrom : Nat → List (Str × Str) → List Str
  | _, [] => []
  | i, p :: ps => taskId i p :: taskIdsFrom (i + 1) ps

/-- 対象の列のタスク ID（番号は 0 から） -/
def taskIds (ps : List (Str × Str)) : List Str := taskIdsFrom 0 ps

/-- 区切り文字 `c` を含まない 2 つの文字列の後ろに `c` と続きをつないだものが等しければ、前も後ろも等しい -/
theorem split_unique {c : Char} {a a' b b' : Str} (ha : c ∉ a) (ha' : c ∉ a')
    (h : a ++ c :: b = a' ++ c :: b') : a = a' ∧ b = b' := by
  induction a generalizing a' with
  | nil =>
    cases a' with
    | nil => simpa using h
    | cons d t =>
      simp only [List.nil_append, List.cons_append, List.cons.injEq] at h
      exact absurd (by simp [← h.1]) ha'
  | cons d t ih =>
    cases a' with
    | nil =>
      simp only [List.nil_append, List.cons_append, List.cons.injEq] at h
      exact absurd (by simp [h.1]) ha
    | cons d' t' =>
      simp only [List.cons_append, List.cons.injEq] at h
      simp only [List.mem_cons, not_or] at ha ha'
      obtain ⟨rfl, hb⟩ := ih ha.2 ha'.2 h.2
      exact ⟨by rw [h.1], hb⟩

/-- 10 進表記は `:` を含まない（数字だけからなる） -/
theorem colon_not_mem_toDigits (n : Nat) : ':' ∉ Nat.toDigits 10 n := by
  intro h
  have := Nat.isDigit_of_mem_toDigits (by decide) (by decide) h
  revert this
  decide

/-- 番号が異なれば、タスク ID は異なる（UUID や識別子の中身によらない） -/
theorem taskId_index_inj {i j : Nat} {p q : Str × Str} (h : taskId i p = taskId j q) : i = j := by
  unfold taskId at h
  obtain ⟨hd, _⟩ := split_unique (colon_not_mem_toDigits i) (colon_not_mem_toDigits j) h
  have := congrArg (fun l => Nat.ofDigitChars 10 l 0) hd
  simpa [Nat.ofDigitChars_ten_toDigits] using this

/-- `taskIdsFrom i ps` の要素は、どれも `i` 以上の番号で作ったもの -/
theorem mem_taskIdsFrom {i : Nat} {ps : List (Str × Str)} {x : Str} (hx : x ∈ taskIdsFrom i ps) :
    ∃ j p, i ≤ j ∧ x = taskId j p := by
  induction ps generalizing i with
  | nil => simp [taskIdsFrom] at hx
  | cons q qs ih =>
    simp only [taskIdsFrom, List.mem_cons] at hx
    rcases hx with rfl | hx
    · exact ⟨i, q, Nat.le_refl i, rfl⟩
    · obtain ⟨j, p, hj, rfl⟩ := ih hx
      exact ⟨j, p, Nat.le_of_succ_le hj, rfl⟩

theorem taskIdsFrom_nodup (i : Nat) (ps : List (Str × Str)) : (taskIdsFrom i ps).Nodup := by
  induction ps generalizing i with
  | nil => simp [taskIdsFrom]
  | cons q qs ih =>
    simp only [taskIdsFrom, List.nodup_cons]
    refine ⟨fun hmem => ?_, ih (i + 1)⟩
    obtain ⟨j, p, hj, heq⟩ := mem_taskIdsFrom hmem
    have := taskId_index_inj heq
    omega

theorem length_taskIdsFrom (i : Nat) (ps : List (Str × Str)) :
    (taskIdsFrom i ps).length = ps.length := by
  induction ps generalizing i with
  | nil => rfl
  | cons q qs ih => simp [taskIdsFrom, ih]

/--
対象のファイルのタスク ID は互いに異なる（UUID や識別子についての仮定なし）。
`DownloadComponent::add_download_task` の事前条件「task_id は一意である」と、
`BatchTracker` がタスク ID をキーにして集計することの前提にあたる。
-/
theorem taskIds_nodup (ms : List Meeting) (sels : List Sel) : (taskIds (resolve ms sels)).Nodup :=
  taskIdsFrom_nodup 0 _

/-- タスク ID は、対象のファイル 1 件に 1 つ -/
theorem length_taskIds (ps : List (Str × Str)) : (taskIds ps).length = ps.length :=
  length_taskIdsFrom 0 ps

/-! ## 直す前の反例の入力で、直った結果 -/

/-- 会議 A（UUID `a`、ファイル `b-c` と `b`）と、会議 B（UUID `a-b`、ファイル `c`） -/
def exMeetings : List Meeting :=
  [ { uuid := ['a'], files := [['b', '-', 'c'], ['b']] },
    { uuid := ['a', '-', 'b'], files := [['c']] } ]

/-- 会議 B のファイル `c` だけを選ぶと、対象はそのファイルだけ（直す前は、会議 A の `b-c` も入った） -/
theorem ex_file_only :
    resolve exMeetings [.file ['a', '-', 'b'] ['c']] = [(['a', '-', 'b'], ['c'])] := by
  decide

/-- 会議 B 全体を選ぶと、対象は会議 B のファイルだけ（直す前は、会議 A の `b` も入った） -/
theorem ex_meeting_only :
    resolve exMeetings [.meeting ['a', '-', 'b']] = [(['a', '-', 'b'], ['c'])] := by
  decide

/-- 会議 A の `b-c` と会議 B の `c` を両方選ぶと、2 つのタスク ID は異なる（直す前は、どちらも `a-b-c` だった） -/
theorem ex_taskIds_differ :
    taskIds (resolve exMeetings [.file ['a', '-', 'b'] ['c'], .file ['a'] ['b', '-', 'c']]) =
      [['0', ':', 'a', '-', 'b', '-', 'c'], ['1', ':', 'a', '-', 'b', '-', 'c']] := by
  decide

end ZvmSpec.Selection
