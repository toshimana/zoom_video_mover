/-
H. 選択キーの解決

対象（Rust）:
- `src/services_impl.rs` の `resolve_selected_files`
- `src/gui/screens/recordings.rs` の選択キーの作り方
  （会議全体 = `meeting.uuid`、個別ファイル = `format!("{}-{}", meeting.uuid, file.stable_id())`）

モデル化の方針:
- 文字列は文字のリスト（`List Char`）で表す。
- 会議は、UUID と、ファイルの識別子（`RecordingFile::stable_id()` の結果）の列で表す。
- 結果は (UUID, 識別子) の列で表す。Rust は (会議, ファイル) の参照の組を返すが、重複除去のキーが
  この組なので、Rust の結果を 1 件ずつ (UUID, 識別子) に写した列と、モデルの結果が一致する。

分かったこと:
- 会議の UUID に `-` が含まれなければ、ダウンロードの対象は、画面で選んだものとちょうど一致する（`resolve_exact`）。
- UUID に `-` が含まれると、選んでいない会議のファイルが対象に入ることがある（`fileKey_ambiguous`、`meetingKey_ambiguous`）。
  区切りの `-` が UUID の中にも現れ得るので、キーから (会議, ファイル) が一意に決まらない。
-/

namespace ZvmSpec.Selection

/-- 文字列（文字のリスト） -/
abbrev Str := List Char

/-- 会議: UUID と、録画ファイルの識別子（`stable_id()`）の列 -/
structure Meeting where
  uuid : Str
  files : List Str
  deriving Repr, DecidableEq, Inhabited

/-! ## 選択キー（GUI が作るもの） -/

/-- 会議全体の選択キー（`meeting.uuid.clone()`） -/
def meetingKey (uuid : Str) : Str := uuid

/-- 個別ファイルの選択キー（`format!("{}-{}", meeting.uuid, file.stable_id())`） -/
def fileKey (uuid fileId : Str) : Str := uuid ++ '-' :: fileId

/-! ## 解決（`resolve_selected_files`） -/

/-- `str::strip_prefix`: `s` が `p` で始まれば、残りを返す -/
def stripPrefix? : Str → Str → Option Str
  | s, [] => some s
  | [], _ :: _ => none
  | c :: s, p :: ps => if c = p then stripPrefix? s ps else none

/--
1 つの選択が、1 つの会議から選ぶファイル（`resolve_selected_files` の内側のループの本体）。
選択が UUID と等しければ全ファイル、そうでなく `UUID-` で始まれば、残りが識別子と等しいファイル。
-/
def matchesOf (sel : Str) (m : Meeting) : List (Str × Str) :=
  if sel = m.uuid then
    m.files.map fun f => (m.uuid, f)
  else
    match stripPrefix? sel (m.uuid ++ ['-']) with
    | some rest => (m.files.filter fun f => f == rest).map fun f => (m.uuid, f)
    | none => []

/-- 重複除去の前の結果: 選択ごと、会議ごとに、順に集める -/
def resolveRaw (ms : List Meeting) (sels : List Str) : List (Str × Str) :=
  sels.flatMap fun sel => ms.flatMap fun m => matchesOf sel m

/--
重複除去（`result.retain(|x| seen.insert(key(x)))`）: すでに見たキーを捨て、初めてのキーを残す。
`seen` はそれまでに見たキー。
-/
def dedupFrom (seen : List (Str × Str)) : List (Str × Str) → List (Str × Str)
  | [] => []
  | x :: xs => if seen.contains x then dedupFrom seen xs else x :: dedupFrom (x :: seen) xs

/-- `resolve_selected_files`: 対象のファイルを、(UUID, 識別子) の列で返す -/
def resolve (ms : List Meeting) (sels : List Str) : List (Str × Str) :=
  dedupFrom [] (resolveRaw ms sels)

/-- 1 つの選択が、会議 `uuid` のファイル `fileId` を選ぶ条件 -/
def selects (sel uuid fileId : Str) : Prop := sel = meetingKey uuid ∨ sel = fileKey uuid fileId

/-! ## 解決の結果の特徴づけ（前提なし） -/

theorem stripPrefix?_eq_some {s p r : Str} : stripPrefix? s p = some r ↔ s = p ++ r := by
  induction p generalizing s with
  | nil => simp [stripPrefix?]
  | cons q ps ih =>
    cases s with
    | nil => simp [stripPrefix?]
    | cons c s =>
      simp only [stripPrefix?]
      by_cases hc : c = q
      · simp [hc, ih]
      · simp [hc]

/-- 1 つの選択と 1 つの会議について: 選ばれるのは、その会議のファイルのうち `selects` を満たすもの -/
theorem mem_matchesOf {sel : Str} {m : Meeting} {u f : Str} :
    (u, f) ∈ matchesOf sel m ↔ u = m.uuid ∧ f ∈ m.files ∧ selects sel m.uuid f := by
  unfold matchesOf selects meetingKey fileKey
  by_cases h : sel = m.uuid
  · simp only [h, ↓reduceIte, List.mem_map, Prod.mk.injEq, true_or, and_true]
    constructor
    · rintro ⟨f', hf', hu, rfl⟩
      exact ⟨hu.symm, hf'⟩
    · rintro ⟨hu, hf⟩
      exact ⟨f, hf, hu.symm, rfl⟩
  · simp only [h, ↓reduceIte, false_or]
    cases hs : stripPrefix? sel (m.uuid ++ ['-']) with
    | none =>
      simp only [List.not_mem_nil, false_iff]
      rintro ⟨_, _, hsel⟩
      have : stripPrefix? sel (m.uuid ++ ['-']) = some f := by
        rw [stripPrefix?_eq_some, hsel]; simp
      simp [hs] at this
    | some rest =>
      have hrest : sel = m.uuid ++ '-' :: rest := by
        have := stripPrefix?_eq_some.mp hs
        simpa using this
      simp only [List.mem_map, List.mem_filter, beq_iff_eq, Prod.mk.injEq]
      constructor
      · rintro ⟨f', ⟨hf', rfl⟩, hu, rfl⟩
        exact ⟨hu.symm, hf', hrest⟩
      · rintro ⟨hu, hf, hsel⟩
        have : f = rest := by
          have := hrest.symm.trans hsel
          simpa using this.symm
        exact ⟨f, ⟨hf, this⟩, hu.symm, rfl⟩

theorem mem_resolveRaw {ms : List Meeting} {sels : List Str} {u f : Str} :
    (u, f) ∈ resolveRaw ms sels ↔
      ∃ sel ∈ sels, ∃ m ∈ ms, m.uuid = u ∧ f ∈ m.files ∧ selects sel u f := by
  simp only [resolveRaw, List.mem_flatMap, mem_matchesOf]
  constructor
  · rintro ⟨sel, hsel, m, hm, rfl, hf, hs⟩
    exact ⟨sel, hsel, m, hm, rfl, hf, hs⟩
  · rintro ⟨sel, hsel, m, hm, rfl, hf, hs⟩
    exact ⟨sel, hsel, m, hm, rfl, hf, hs⟩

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

/-- 結果に同じ (UUID, 識別子) は 2 回現れない -/
theorem resolve_nodup (ms : List Meeting) (sels : List Str) : (resolve ms sels).Nodup :=
  dedupFrom_nodup [] _

/--
結果の特徴づけ（前提なし）: (UUID `u`, 識別子 `f`) が対象になるのは、`u` の会議にファイル `f` があり、
どれかの選択が `u` と等しいか、`u-f` と等しいとき。
-/
theorem mem_resolve {ms : List Meeting} {sels : List Str} {u f : Str} :
    (u, f) ∈ resolve ms sels ↔
      ∃ sel ∈ sels, ∃ m ∈ ms, m.uuid = u ∧ f ∈ m.files ∧ selects sel u f := by
  simp [resolve, mem_dedupFrom, mem_resolveRaw]

/-! ## UUID に `-` がなければ、選んだものだけが対象になる -/

/-- `-` を含まない 2 つの文字列の後ろに `-` と続きをつないだものが等しければ、前も後ろも等しい -/
theorem split_unique {a a' b b' : Str} (ha : '-' ∉ a) (ha' : '-' ∉ a')
    (h : a ++ '-' :: b = a' ++ '-' :: b') : a = a' ∧ b = b' := by
  induction a generalizing a' with
  | nil =>
    cases a' with
    | nil => simpa using h
    | cons c t =>
      simp only [List.nil_append, List.cons_append, List.cons.injEq] at h
      exact absurd (by simp [← h.1]) ha'
  | cons c t ih =>
    cases a' with
    | nil =>
      simp only [List.nil_append, List.cons_append, List.cons.injEq] at h
      exact absurd (by simp [h.1]) ha
    | cons c' t' =>
      simp only [List.cons_append, List.cons.injEq] at h
      simp only [List.mem_cons, not_or] at ha ha'
      obtain ⟨rfl, hb⟩ := ih ha.2 ha'.2 h.2
      exact ⟨by rw [h.1], hb⟩

/-- 個別ファイルのキーは、UUID に `-` がなければ、そのファイルだけを選ぶ -/
theorem fileKey_selects_iff {u f u' f' : Str} (hu : '-' ∉ u) (hu' : '-' ∉ u') :
    selects (fileKey u f) u' f' ↔ u' = u ∧ f' = f := by
  unfold selects meetingKey fileKey
  constructor
  · rintro (h | h)
    · exact absurd (by simp [← h]) hu'
    · obtain ⟨h1, h2⟩ := split_unique hu hu' h
      exact ⟨h1.symm, h2.symm⟩
  · rintro ⟨rfl, rfl⟩
    exact Or.inr rfl

/-- 会議全体のキーは、UUID に `-` がなければ、その会議のファイルだけを選ぶ -/
theorem meetingKey_selects_iff {u u' f' : Str} (hu : '-' ∉ u) :
    selects (meetingKey u) u' f' ↔ u' = u := by
  unfold selects meetingKey fileKey
  constructor
  · rintro (h | h)
    · exact h.symm
    · exact absurd (by simp [h]) hu
  · rintro rfl
    exact Or.inl rfl

/-- 画面での選択 1 件: 会議全体のチェックか、個別ファイルのチェック -/
inductive Intent where
  | meeting (uuid : Str)
  | file (uuid fileId : Str)
  deriving Repr, DecidableEq

/-- 選択が指す会議の UUID -/
def Intent.uuid : Intent → Str
  | .meeting u => u
  | .file u _ => u

/-- 選択から作るキー -/
def Intent.key : Intent → Str
  | .meeting u => meetingKey u
  | .file u f => fileKey u f

/-- 選択が意図している対象: 会議全体ならその会議の全ファイル、個別ファイルならそのファイル -/
def Intent.wants : Intent → Str → Str → Prop
  | .meeting u', u, _ => u = u'
  | .file u' f', u, f => u = u' ∧ f = f'

theorem key_selects_iff {i : Intent} {u f : Str} (hi : '-' ∉ i.uuid) (hu : '-' ∉ u) :
    selects i.key u f ↔ i.wants u f := by
  cases i with
  | meeting u' => exact meetingKey_selects_iff hi
  | file u' f' => exact fileKey_selects_iff hi hu

/--
会議の UUID がどれも `-` を含まなければ、ダウンロードの対象は、画面で選んだものとちょうど一致する:
(UUID `u`, 識別子 `f`) が対象になるのは、`u` の会議にファイル `f` があり、選択のどれかがそれを意図しているとき。
-/
theorem resolve_exact (ms : List Meeting) (intents : List Intent)
    (hms : ∀ m ∈ ms, '-' ∉ m.uuid) (hin : ∀ i ∈ intents, '-' ∉ i.uuid) (u f : Str) :
    (u, f) ∈ resolve ms (intents.map Intent.key) ↔
      (∃ m ∈ ms, m.uuid = u ∧ f ∈ m.files) ∧ ∃ i ∈ intents, i.wants u f := by
  rw [mem_resolve]
  constructor
  · rintro ⟨sel, hsel, m, hm, rfl, hf, hs⟩
    obtain ⟨i, hi, rfl⟩ := List.mem_map.mp hsel
    exact ⟨⟨m, hm, rfl, hf⟩, i, hi, (key_selects_iff (hin i hi) (hms m hm)).mp hs⟩
  · rintro ⟨⟨m, hm, rfl, hf⟩, i, hi, hw⟩
    exact ⟨i.key, List.mem_map.mpr ⟨i, hi, rfl⟩, m, hm, rfl, hf,
      (key_selects_iff (hin i hi) (hms m hm)).mpr hw⟩

/-! ## タスク ID の一意性 -/

/--
ダウンロードのタスク ID（`download_files` の `format!("{}-{}", meeting.uuid, file.stable_id())`）。
個別ファイルの選択キーと同じ形。
-/
def taskId (p : Str × Str) : Str := fileKey p.1 p.2

/--
会議の UUID がどれも `-` を含まなければ、対象のファイルのタスク ID は互いに異なる。
`DownloadComponent::add_download_task` の事前条件「task_id は一意である」と、
`BatchTracker` がタスク ID をキーにして集計することの前提にあたる。選択の中身には依らない。
-/
theorem taskIds_nodup (ms : List Meeting) (sels : List Str) (hms : ∀ m ∈ ms, '-' ∉ m.uuid) :
    ((resolve ms sels).map taskId).Nodup := by
  have hdash : ∀ p ∈ resolve ms sels, '-' ∉ p.1 := by
    rintro ⟨u, f⟩ hp
    obtain ⟨_, _, m, hm, rfl, _, _⟩ := mem_resolve.mp hp
    exact hms m hm
  rw [List.Nodup, List.pairwise_map]
  refine List.Pairwise.imp_of_mem ?_ (resolve_nodup ms sels)
  rintro ⟨u, f⟩ ⟨u', f'⟩ hp hp' hne heq
  obtain ⟨rfl, rfl⟩ := split_unique (hdash _ hp) (hdash _ hp') heq
  exact hne rfl

/-! ## 反例: UUID に `-` が含まれる場合 -/

/-- 会議 A（UUID `a`、ファイル `b-c` と `b`）と、会議 B（UUID `a-b`、ファイル `c`） -/
def exMeetings : List Meeting :=
  [ { uuid := ['a'], files := [['b', '-', 'c'], ['b']] },
    { uuid := ['a', '-', 'b'], files := [['c']] } ]

/-- 会議 B のファイル `c` だけを選ぶと（キーは `a-b-c`）、会議 A のファイル `b-c` も対象になる -/
theorem fileKey_ambiguous :
    resolve exMeetings [(Intent.file ['a', '-', 'b'] ['c']).key] =
      [(['a'], ['b', '-', 'c']), (['a', '-', 'b'], ['c'])] := by
  decide

/-- 会議 B 全体を選ぶと（キーは `a-b`）、会議 A のファイル `b` も対象になる -/
theorem meetingKey_ambiguous :
    resolve exMeetings [(Intent.meeting ['a', '-', 'b']).key] =
      [(['a'], ['b']), (['a', '-', 'b'], ['c'])] := by
  decide

/-- したがって、`resolve_exact` の前提（UUID に `-` がない）は外せない -/
theorem resolve_not_exact :
    ∃ (ms : List Meeting) (intents : List Intent) (u f : Str),
      (u, f) ∈ resolve ms (intents.map Intent.key) ∧ ¬ ∃ i ∈ intents, i.wants u f := by
  refine ⟨exMeetings, [.file ['a', '-', 'b'] ['c']], ['a'], ['b', '-', 'c'], by decide, ?_⟩
  simp [Intent.wants]

/-- 同じ入力で、対象の 2 つのファイルのタスク ID が同じ（`a-b-c`）になる。`taskIds_nodup` の前提も外せない -/
theorem taskIds_collide :
    (resolve exMeetings [(Intent.file ['a', '-', 'b'] ['c']).key]).map taskId =
      [['a', '-', 'b', '-', 'c'], ['a', '-', 'b', '-', 'c']] := by
  decide

end ZvmSpec.Selection
