/-
F. ファイル名とパス

対象（Rust）: `src/lib.rs` の `truncate_at_char_boundary` / `sanitize_filename` / `sanitize_component` /
`build_file_path` / `generate_file_path` / `generate_unique_file_paths`、
`src/components/api.rs` の `RecordingFileType`（表示名・拡張子）と `RecordingFile::stable_id`

モデル化の方針:
- 文字列は文字のリスト（`List Char`）で表す。バイト長は UTF-8 の長さ（`Char.utf8Size` の和）。
- 文字の分類は Rust に合わせて明示的に定義する（制御文字、空白）。

仮定（README に記載）:
- 大文字化・小文字化は ASCII の範囲だけを変えるものとして写す（Lean の `Char.toUpper` / `Char.toLower`）。
  Rust の `to_uppercase` / `to_lowercase` は Unicode 全体を扱う。
  - 予約名の判定: 予約名に含まれる文字（C O N P R A U X L M T と数字）に大文字化される非 ASCII の文字は
    ないので、結果は一致する見込み（表に ı・ſ などを入れて確かめる）。
  - 衝突の判定（小文字化）: ASCII 以外の大文字・小文字だけが違うパスは、モデルでは別のパスになる。
-/

namespace ZvmSpec.Paths

/-- 文字列（文字のリスト） -/
abbrev Str := List Char

/-- UTF-8 でのバイト長（Rust の `str::len`） -/
def byteLen (s : Str) : Nat := (s.map Char.utf8Size).sum

/-- Rust の `char::is_control`（一般カテゴリ Cc: U+0000–001F, U+007F–009F） -/
def isControl (c : Char) : Bool := c.val ≤ 0x1F || (0x7F ≤ c.val && c.val ≤ 0x9F)

/-- Rust の `char::is_whitespace`（Unicode の White_Space） -/
def isWhitespace (c : Char) : Bool :=
  (0x09 ≤ c.val && c.val ≤ 0x0D) || c.val == 0x20 || c.val == 0x85 || c.val == 0xA0 ||
  c.val == 0x1680 || (0x2000 ≤ c.val && c.val ≤ 0x200A) || c.val == 0x2028 || c.val == 0x2029 ||
  c.val == 0x202F || c.val == 0x205F || c.val == 0x3000

/-- `sanitize_filename` が `_` に置き換える文字 -/
def isForbidden (c : Char) : Bool :=
  c == '/' || c == '\\' || c == ':' || c == '*' || c == '?' || c == '"' || c == '<' || c == '>' ||
  c == '|'

/-- 末尾から、条件を満たす文字を取り除く（`trim_end_matches`） -/
def dropEndWhile (p : Char → Bool) (s : Str) : Str := (s.reverse.dropWhile p).reverse

/-- Rust の `str::trim`（両端の空白を取り除く） -/
def trim (s : Str) : Str := dropEndWhile isWhitespace (s.dropWhile isWhitespace)

/-- `.trim_end_matches(['.', ' '])` -/
def trimDotSpace (s : Str) : Str := dropEndWhile (fun c => c == '.' || c == ' ') s

/-- `.replace("  ", " ")`（左から重ならないように 1 回だけ置き換える） -/
def collapseSpaces : Str → Str
  | ' ' :: ' ' :: rest => ' ' :: collapseSpaces rest
  | c :: rest => c :: collapseSpaces rest
  | [] => []

/-- Rust の `truncate_at_char_boundary`: `maxBytes` バイト以下に収まる、文字単位の最長の先頭部分 -/
def truncate (s : Str) (maxBytes : Nat) : Str :=
  match s with
  | [] => []
  | c :: rest =>
    if c.utf8Size ≤ maxBytes then c :: truncate rest (maxBytes - c.utf8Size) else []

/-- Windows の予約名 -/
def reservedNames : List Str :=
  ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
   "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"].map String.toList

/-- 大文字化（ASCII） -/
def upper (s : Str) : Str := s.map Char.toUpper

/-- 小文字化（ASCII） -/
def lower (s : Str) : Str := s.map Char.toLower

def unnamed : Str := "unnamed".toList

/-- 空なら `"unnamed"` -/
def orUnnamed (s : Str) : Str := if s.isEmpty then unnamed else s

/-- Rust の `sanitize_filename` -/
def sanitize (input : Str) : Str :=
  if input.isEmpty then unnamed
  else
    let withoutControl := input.filter (fun c => !isControl c)
    let replaced := withoutControl.map (fun c => if isForbidden c then '_' else c)
    let trimmed := trimDotSpace (trim (collapseSpaces replaced))
    let guarded := if reservedNames.contains (upper trimmed) then '_' :: trimmed else trimmed
    let nonEmpty := orUnnamed guarded
    if 200 < byteLen nonEmpty then
      orUnnamed (trimDotSpace (dropEndWhile isWhitespace (truncate nonEmpty 200)))
    else nonEmpty

/-! ## 補助補題（バイト長・先頭部分） -/

/-- 空リストのバイト長は 0 -/
@[simp] theorem byteLen_nil : byteLen [] = 0 := rfl

/-- 先頭に 1 文字足したときのバイト長 -/
@[simp] theorem byteLen_cons (c : Char) (s : Str) : byteLen (c :: s) = c.utf8Size + byteLen s := by
  simp [byteLen]

/-- 連結のバイト長は和 -/
theorem byteLen_append (s t : Str) : byteLen (s ++ t) = byteLen s + byteLen t := by
  simp [byteLen]

/-- 先頭部分のバイト長は元以下 -/
theorem byteLen_le_of_prefix {s t : Str} (h : s <+: t) : byteLen s ≤ byteLen t := by
  obtain ⟨u, rfl⟩ := h
  rw [byteLen_append]; omega

/-- `dropEndWhile` の結果は元の先頭部分 -/
theorem dropEndWhile_prefix (p : Char → Bool) (s : Str) : dropEndWhile p s <+: s := by
  have := (List.reverse_prefix (l₁ := s.reverse.dropWhile p) (l₂ := s.reverse)).2
    (List.dropWhile_suffix p)
  simpa [dropEndWhile] using this

/-- `dropEndWhile` の結果の末尾の文字は条件を満たさない -/
theorem dropEndWhile_getLast (p : Char → Bool) (s : Str) (c : Char)
    (h : (dropEndWhile p s).getLast? = some c) : p c = false := by
  have := List.head?_dropWhile_not p s.reverse
  simp only [dropEndWhile, List.getLast?_reverse] at h
  rw [h] at this
  exact this

/-- `collapseSpaces` は新しい文字を持ち込まない -/
theorem mem_collapseSpaces {s : Str} {c : Char} (h : c ∈ collapseSpaces s) : c ∈ s := by
  fun_induction collapseSpaces s <;> simp only [List.mem_cons, List.not_mem_nil] at * <;> grind

/-! ## `truncate_at_char_boundary` の事後条件 -/

/-- 返り値は入力の先頭部分 -/
theorem truncate_prefix (s : Str) (n : Nat) : truncate s n <+: s := by
  induction s generalizing n with
  | nil => simp [truncate]
  | cons c rest ih =>
    simp only [truncate]
    split
    · exact (List.prefix_cons_inj c).2 (ih _)
    · exact List.nil_prefix

/-- バイト長は `max_bytes` 以下 -/
theorem truncate_byteLen_le (s : Str) (n : Nat) : byteLen (truncate s n) ≤ n := by
  induction s generalizing n with
  | nil => simp [truncate]
  | cons c rest ih =>
    simp only [truncate]
    split
    · have := ih (n - c.utf8Size)
      simp only [byteLen_cons]; omega
    · simp

/-- `s.len() <= max_bytes` なら全体を返す -/
theorem truncate_of_le (s : Str) (n : Nat) (h : byteLen s ≤ n) : truncate s n = s := by
  induction s generalizing n with
  | nil => simp [truncate]
  | cons c rest ih =>
    simp only [byteLen_cons] at h
    have hc : c.utf8Size ≤ n := by omega
    simp [truncate, hc, ih (n - c.utf8Size) (by omega)]

/-! ## `sanitize_filename` の補助補題 -/

/-- `"unnamed"` の文字は置き換えの対象でも制御文字でもない -/
theorem unnamed_chars : ∀ x ∈ unnamed, isForbidden x = false ∧ isControl x = false := by
  decide

/-- `"unnamed"` の末尾は `.` でも空白でもない -/
theorem unnamed_getLast : unnamed.getLast? = some 'd' := by decide

/-- `orUnnamed` の結果の文字は、元の文字か `"unnamed"` の文字 -/
theorem mem_orUnnamed {s : Str} {c : Char} (h : c ∈ orUnnamed s) : c ∈ s ∨ c ∈ unnamed := by
  unfold orUnnamed at h
  split at h <;> simp_all

/-- `orUnnamed` の結果は空でない -/
theorem orUnnamed_ne_nil (s : Str) : orUnnamed s ≠ [] := by
  unfold orUnnamed
  split
  · decide
  · simp_all

/-- `orUnnamed` は 200 バイト以下を保つ -/
theorem byteLen_orUnnamed_le {s : Str} (h : byteLen s ≤ 200) : byteLen (orUnnamed s) ≤ 200 := by
  unfold orUnnamed
  split
  · decide
  · exact h

/-- `orUnnamed` の結果の末尾は、元の末尾か `d` -/
theorem orUnnamed_getLast {s : Str} {c : Char} (h : (orUnnamed s).getLast? = some c) :
    s.getLast? = some c ∨ c = 'd' := by
  unfold orUnnamed at h
  split at h
  · rw [unnamed_getLast] at h; exact Or.inr (Option.some.inj h).symm
  · exact Or.inl h

/-- `sanitize` の最後の段（長さの確認と切り詰め）の結果の文字は、元の文字か `"unnamed"` の文字 -/
theorem mem_finish {g : Str} {c : Char}
    (h : c ∈ (if 200 < byteLen (orUnnamed g) then
      orUnnamed (trimDotSpace (dropEndWhile isWhitespace (truncate (orUnnamed g) 200)))
      else orUnnamed g)) : c ∈ g ∨ c ∈ unnamed := by
  split at h
  · rcases mem_orUnnamed h with h | h
    · have h1 := (dropEndWhile_prefix _ _).subset h
      have h2 := (dropEndWhile_prefix _ _).subset h1
      exact mem_orUnnamed ((truncate_prefix _ _).subset h2)
    · exact Or.inr h
  · exact mem_orUnnamed h

/-- `sanitize` の最後の段の結果は空でない -/
theorem finish_ne_nil (g : Str) :
    (if 200 < byteLen (orUnnamed g) then
      orUnnamed (trimDotSpace (dropEndWhile isWhitespace (truncate (orUnnamed g) 200)))
      else orUnnamed g) ≠ [] := by
  split <;> exact orUnnamed_ne_nil _

/-- `sanitize` の最後の段の結果は 200 バイト以下 -/
theorem finish_byteLen_le (g : Str) :
    byteLen (if 200 < byteLen (orUnnamed g) then
      orUnnamed (trimDotSpace (dropEndWhile isWhitespace (truncate (orUnnamed g) 200)))
      else orUnnamed g) ≤ 200 := by
  split
  · apply byteLen_orUnnamed_le
    unfold trimDotSpace
    refine Nat.le_trans (byteLen_le_of_prefix (dropEndWhile_prefix _ _)) ?_
    refine Nat.le_trans (byteLen_le_of_prefix (dropEndWhile_prefix _ _)) ?_
    exact truncate_byteLen_le _ _
  · omega

/-- `trimDotSpace (trim (collapseSpaces m))` の文字は `m` の文字 -/
theorem mem_trimmed {m : Str} {c : Char}
    (h : c ∈ trimDotSpace (trim (collapseSpaces m))) : c ∈ m := by
  unfold trimDotSpace trim at h
  have h1 := (dropEndWhile_prefix _ _).subset h
  have h2 := (dropEndWhile_prefix _ _).subset h1
  have h3 := (List.dropWhile_sublist _).subset h2
  exact mem_collapseSpaces h3

/-- `sanitize` の結果の文字は、`"unnamed"` の文字か `_` か、入力の制御文字でない文字を置き換えたもの -/
theorem mem_sanitize {input : Str} {c : Char} (h : c ∈ sanitize input) :
    c ∈ unnamed ∨ c = '_' ∨
      ∃ d ∈ input, isControl d = false ∧ c = (if isForbidden d then '_' else d) := by
  unfold sanitize at h
  split at h
  · exact Or.inl h
  · rcases mem_finish h with h | h
    · have hT : ∀ x, x ∈ trimDotSpace (trim (collapseSpaces ((input.filter
          (fun c => !isControl c)).map (fun c => if isForbidden c then '_' else c)))) →
          x ∈ unnamed ∨ x = '_' ∨
            ∃ d ∈ input, isControl d = false ∧ x = (if isForbidden d then '_' else d) := by
        intro x hx
        have := mem_trimmed hx
        simp only [List.mem_map, List.mem_filter, Bool.not_eq_eq_eq_not, Bool.not_true] at this
        obtain ⟨d, ⟨hd, hc⟩, rfl⟩ := this
        exact Or.inr (Or.inr ⟨d, hd, hc, rfl⟩)
      split at h
      · rcases List.mem_cons.1 h with h | h
        · exact Or.inr (Or.inl h)
        · exact hT _ h
      · exact hT _ h
    · exact Or.inl h

/-! ## `sanitize_filename` の性質 -/

/-- 結果は空でない -/
theorem sanitize_ne_nil (input : Str) : sanitize input ≠ [] := by
  unfold sanitize
  split
  · decide
  · exact finish_ne_nil _

/-- 結果は 200 バイト以下 -/
theorem sanitize_byteLen_le (input : Str) : byteLen (sanitize input) ≤ 200 := by
  unfold sanitize
  split
  · decide
  · exact finish_byteLen_le _

/-- 結果は、置き換える対象の文字（`/ \ : * ? " < > |`）を含まない -/
theorem sanitize_no_forbidden (input : Str) (c : Char) (hc : c ∈ sanitize input) :
    isForbidden c = false := by
  rcases mem_sanitize hc with h | rfl | ⟨d, _, _, rfl⟩
  · exact (unnamed_chars _ h).1
  · decide
  · split
    · decide
    · simp_all

/-- 結果は制御文字を含まない -/
theorem sanitize_no_control (input : Str) (c : Char) (hc : c ∈ sanitize input) :
    isControl c = false := by
  rcases mem_sanitize hc with h | rfl | ⟨d, _, hd, rfl⟩
  · exact (unnamed_chars _ h).2
  · decide
  · split
    · decide
    · exact hd

/-- `trimDotSpace` の結果の末尾は `.` でも空白でもない -/
theorem trimDotSpace_getLast {s : Str} {c : Char} (h : (trimDotSpace s).getLast? = some c) :
    c ≠ '.' ∧ c ≠ ' ' := by
  have := dropEndWhile_getLast _ _ _ h
  simp only [Bool.or_eq_false_iff, beq_eq_false_iff_ne] at this
  exact this

/-- `sanitize` の最後の段は、末尾が `.` でも空白でもないことを保つ -/
theorem finish_getLast {g : Str} (hg : ∀ c, g.getLast? = some c → c ≠ '.' ∧ c ≠ ' ') (c : Char)
    (h : (if 200 < byteLen (orUnnamed g) then
      orUnnamed (trimDotSpace (dropEndWhile isWhitespace (truncate (orUnnamed g) 200)))
      else orUnnamed g).getLast? = some c) : c ≠ '.' ∧ c ≠ ' ' := by
  split at h
  · rcases orUnnamed_getLast h with h | rfl
    · exact trimDotSpace_getLast h
    · decide
  · rcases orUnnamed_getLast h with h | rfl
    · exact hg _ h
    · decide

/-- 結果の末尾は `.` でも空白（U+0020）でもない -/
theorem sanitize_last (input : Str) (c : Char) (hc : (sanitize input).getLast? = some c) :
    c ≠ '.' ∧ c ≠ ' ' := by
  unfold sanitize at hc
  split at hc
  · rw [unnamed_getLast] at hc
    cases hc; decide
  · refine finish_getLast ?_ c hc
    intro x hx
    split at hx
    · rw [List.getLast?_cons] at hx
      cases hT : (trimDotSpace (trim (collapseSpaces ((List.filter (fun c => !isControl c)
          input).map (fun c => if isForbidden c = true then '_' else c))))).getLast? with
      | none => rw [hT] at hx; cases hx; decide
      | some y => rw [hT] at hx; cases hx; exact trimDotSpace_getLast hT
    · exact trimDotSpace_getLast hx

/-- 後ろの部分のバイト長は元以下 -/
theorem byteLen_le_of_suffix {s t : Str} (h : s <:+ t) : byteLen s ≤ byteLen t := by
  obtain ⟨u, rfl⟩ := h
  rw [byteLen_append]; omega

/-- バイト長は文字数の 4 倍以下 -/
theorem byteLen_le_four_mul_length (s : Str) : byteLen s ≤ 4 * s.length := by
  induction s with
  | nil => simp
  | cons c rest ih =>
    have := Char.utf8Size_le_four c
    simp only [byteLen_cons, List.length_cons]; omega

/-- 取り除くだけの `filter` はバイト長を増やさない -/
theorem byteLen_filter_le (p : Char → Bool) (s : Str) : byteLen (s.filter p) ≤ byteLen s := by
  induction s with
  | nil => simp
  | cons c rest ih =>
    simp only [List.filter_cons]
    split <;> simp only [byteLen_cons] <;> omega

/-- 置き換える対象の文字は 1 バイト -/
theorem forbidden_utf8Size {c : Char} (h : isForbidden c = true) : c.utf8Size = 1 := by
  simp only [isForbidden, Bool.or_eq_true, beq_iff_eq, or_assoc] at h
  rcases h with rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl <;> rfl

/-- 置き換える対象の文字を `_` にしてもバイト長は変わらない -/
theorem byteLen_replace (s : Str) :
    byteLen (s.map (fun c => if isForbidden c then '_' else c)) = byteLen s := by
  induction s with
  | nil => simp
  | cons c rest ih =>
    simp only [List.map_cons, byteLen_cons, ih]
    split
    · rename_i h; rw [forbidden_utf8Size h]; rfl
    · rfl

/-- `collapseSpaces` はバイト長を増やさない -/
theorem byteLen_collapseSpaces_le (s : Str) : byteLen (collapseSpaces s) ≤ byteLen s := by
  fun_induction collapseSpaces s <;> simp only [byteLen_cons, byteLen_nil] at * <;> omega

/-- 予約名の確認の直前の文字列のバイト長は、入力のバイト長以下 -/
theorem byteLen_trimmed_le (input : Str) :
    byteLen (trimDotSpace (trim (collapseSpaces ((input.filter (fun c => !isControl c)).map
      (fun c => if isForbidden c then '_' else c))))) ≤ byteLen input := by
  unfold trimDotSpace trim
  refine Nat.le_trans (byteLen_le_of_prefix (dropEndWhile_prefix _ _)) ?_
  refine Nat.le_trans (byteLen_le_of_prefix (dropEndWhile_prefix _ _)) ?_
  refine Nat.le_trans (byteLen_le_of_suffix (List.dropWhile_suffix _)) ?_
  refine Nat.le_trans (byteLen_collapseSpaces_le _) ?_
  rw [byteLen_replace]
  exact byteLen_filter_le _ _

/-- 予約名は 4 文字以下で、`_` で始まらない -/
theorem reservedNames_shape : ∀ r ∈ reservedNames, r.length ≤ 4 ∧ r.head? ≠ some '_' := by
  decide

/-- `"unnamed"` は予約名ではない -/
theorem unnamed_not_reserved : reservedNames.contains (upper unnamed) = false := by decide

/-- `sanitize` の最後の段は、200 バイト以下なら切り詰めない -/
theorem finish_of_le (g : Str) (h : byteLen (orUnnamed g) ≤ 200) :
    (if 200 < byteLen (orUnnamed g) then
      orUnnamed (trimDotSpace (dropEndWhile isWhitespace (truncate (orUnnamed g) 200)))
      else orUnnamed g) = orUnnamed g := by
  split
  · omega
  · rfl

/-- 予約名を避けた後の文字列は、200 バイト以下で、予約名と一致しない（元が 200 バイト以下のとき） -/
theorem guarded_ok (t : Str) (ht : byteLen t ≤ 200) :
    byteLen (orUnnamed (if reservedNames.contains (upper t) then '_' :: t else t)) ≤ 200 ∧
      reservedNames.contains
        (upper (orUnnamed (if reservedNames.contains (upper t) then '_' :: t else t))) = false := by
  split
  · rename_i hR
    have hmem : upper t ∈ reservedNames := by simpa using hR
    have hlen : t.length ≤ 4 := by
      have := (reservedNames_shape _ hmem).1
      simpa [upper] using this
    have hb := byteLen_le_four_mul_length t
    have hu : Char.toUpper '_' = '_' := by decide
    simp only [orUnnamed, List.isEmpty_cons, Bool.false_eq_true, ite_false, byteLen_cons, upper,
      List.map_cons, hu]
    refine ⟨by have : ('_' : Char).utf8Size = 1 := rfl; omega, ?_⟩
    cases hc : reservedNames.contains ('_' :: t.map Char.toUpper) with
    | false => rfl
    | true =>
      have hm : '_' :: t.map Char.toUpper ∈ reservedNames := by simpa using hc
      exact absurd rfl (reservedNames_shape _ hm).2
  · rename_i hR
    unfold orUnnamed
    split
    · exact ⟨by decide, unnamed_not_reserved⟩
    · exact ⟨ht, by simpa using hR⟩

/--
入力が 200 バイト以下なら（切り詰めが起きないので）、結果は（ASCII の大文字・小文字を区別せず）
予約名と一致しない
-/
theorem sanitize_not_reserved (input : Str) (h : byteLen input ≤ 200) :
    reservedNames.contains (upper (sanitize input)) = false := by
  unfold sanitize
  split
  · exact unnamed_not_reserved
  · have hok := guarded_ok _ (Nat.le_trans (byteLen_trimmed_le input) h)
    dsimp only
    rw [finish_of_le _ hok.1]
    exact hok.2

/--
`sanitize_not_reserved` の反例に使う入力: `CON` の後ろに `.` が 197 個と `x`（201 バイト）
-/
def exReserved : Str := "CON".toList ++ List.replicate 197 '.' ++ "x".toList

/--
切り詰めの後は予約名を確認し直さないので、200 バイトを超える入力では予約名がそのまま返ることがある:
`exReserved` は切り詰めと末尾の `.` の除去で `CON` になる（Rust の `sanitize_filename` も同じ処理順）。
-/
theorem sanitize_reserved_counterexample :
    sanitize exReserved = "CON".toList ∧
      reservedNames.contains (upper (sanitize exReserved)) = true := by
  decide +kernel

/-! ## 短い識別子 -/

/-- `sanitize_component` が残す文字 -/
def isComponentChar (c : Char) : Bool := c.isAlphanum || c == '_' || c == '-'

/-- Rust の `sanitize_component(input, max_len)` -/
def sanitizeComponent (input : Str) (maxLen : Nat) : Str :=
  lower ((input.filter isComponentChar).take maxLen)

/-- 結果は `max_len` 文字以下 -/
theorem sanitizeComponent_length (input : Str) (maxLen : Nat) :
    (sanitizeComponent input maxLen).length ≤ maxLen := by
  simp only [sanitizeComponent, lower, List.length_map, List.length_take]
  omega


/-! ## パスの組み立て -/

/-- Rust の `RecordingFileType` -/
inductive FileType where
  | mp4
  | m4a
  | transcript
  | chat
  | closedCaption
  | timeline
  | summary
  | unknown
deriving DecidableEq, Repr

/-- `file_type.to_string().to_lowercase()` -/
def FileType.label : FileType → Str
  | .mp4 => "mp4".toList
  | .m4a => "m4a".toList
  | .transcript => "transcript".toList
  | .chat => "chat".toList
  | .closedCaption => "cc".toList
  | .timeline => "timeline".toList
  | .summary => "summary".toList
  | .unknown => "unknown".toList

/-- `RecordingFileType::extension` -/
def FileType.extension : FileType → Str
  | .mp4 => "mp4".toList
  | .m4a => "m4a".toList
  | .transcript => "vtt".toList
  | .chat => "txt".toList
  | .closedCaption => "vtt".toList
  | .timeline => "json".toList
  | .summary => "json".toList
  | .unknown => "dat".toList

/-- パスの組み立てに使う入力（`MeetingRecording` と `RecordingFile` から必要な欄だけ） -/
structure Item where
  /-- `meeting.start_time` -/
  startTime : Str
  /-- `meeting.topic` -/
  topic : Str
  /-- `recording_file.id` -/
  fileId : Str
  fileType : FileType
  /-- `recording_file.file_extension` -/
  fileExtension : Str
  /-- `recording_file.recording_type` -/
  recordingType : Str
deriving DecidableEq, Repr

/-- `RecordingFile::stable_id` -/
def Item.stableId (it : Item) : Str :=
  if it.fileId.isEmpty then "auto_".toList ++ it.fileType.label else it.fileId

/-- 区切り文字の手前まで（`split(sep).next()`） -/
def before (sep : Char) (s : Str) : Str := s.takeWhile (· != sep)

/-- 区切り文字の後ろ（区切り文字がなければ `none`） -/
def after (sep : Char) (s : Str) : Option Str :=
  match s.dropWhile (· != sep) with
  | [] => none
  | _ :: rest => some rest

/-- 数字だけを残し、空なら `"00"` -/
def digitsOr00 (s : Str) : Str :=
  let digits := s.filter Char.isDigit
  if digits.isEmpty then "00".toList else digits

/-- Rust の `build_file_path(meeting, recording_file, disambiguator)` -/
def buildFilePath (it : Item) (tag : Option Str) : Str :=
  let dateFiltered := (before 'T' it.startTime).filter (fun c => c.isDigit || c == '-')
  let date := if dateFiltered.isEmpty then "unknown-date".toList else dateFiltered
  let ext0 := sanitizeComponent it.fileExtension 16
  let ext := if ext0.isEmpty then it.fileType.extension else ext0
  -- `split('T').nth(1)`: 最初の 'T' と次の 'T' の間。'T' がなければ "00:00:00"
  let timeStr :=
    match after 'T' it.startTime with
    | some rest => before 'T' rest
    | none => "00:00:00".toList
  let timeClean := before '+' (before 'Z' timeStr)
  let hh := digitsOr00 (before ':' timeClean)
  let mm :=
    match after ':' timeClean with
    | some rest => digitsOr00 (before ':' rest)
    | none => "00".toList
  let recordingType := sanitizeComponent it.recordingType 64
  let name :=
    date ++ '_' :: hh ++ '-' :: mm ++ '_' :: sanitize it.topic ++ '_' :: it.fileType.label ++
      (if recordingType.isEmpty then [] else '_' :: recordingType) ++
      (match tag with
       | some t => '_' :: t
       | none => [])
  date ++ '/' :: name ++ '.' :: ext

/-- Rust の `generate_file_path` -/
def generateFilePath (it : Item) : Str := buildFilePath it none

/-! ## 互いに衝突しないパスの生成（`generate_unique_file_paths`） -/

section Unique

variable {α : Type}

/-- 連番つきのタグ: `format!("{}_{}", short_id, n).trim_start_matches('_')` -/
def numberedTag (shortId : Str) (n : Nat) : Str :=
  (shortId ++ '_' :: (Nat.toDigits 10 n)).dropWhile (· == '_')

/--
連番を `n` から順に試し、`used` にないキーの候補を返す。
`fuel` 回試して見つからなければ `none`（Rust のループは回数の上限を持たない。
`fuel` が `used` の長さより大きければ必ず見つかることは `findFree_isSome` で示す）。
-/
def findFree (candidate : Nat → Str) (used : List Str) (n : Nat) : Nat → Option Str
  | 0 => none
  | fuel + 1 =>
    if used.contains (lower (candidate n)) then findFree candidate used (n + 1) fuel
    else some (candidate n)

/-- ループの本体: 入力を順に処理し、使ったキー（小文字化したパス）を覚える -/
def assignPaths (build : α → Option Str → Str) (shortId : α → Str) (baseKeys : List Str) :
    List α → List Str → List Str
  | [], _ => []
  | it :: rest, used =>
    let base := build it none
    let first :=
      if 1 < baseKeys.count (lower base) then
        let sid := shortId it
        build it (some (if sid.isEmpty then "dup".toList else sid))
      else base
    let path :=
      if used.contains (lower first) then
        (findFree (fun n => build it (some (numberedTag (shortId it) n))) used 2
          (used.length + 1)).getD first
      else first
    path :: assignPaths build shortId baseKeys rest (lower path :: used)

/-- `generate_unique_file_paths` を、パスの組み立て方について一般化したもの -/
def uniquePathsWith (build : α → Option Str → Str) (shortId : α → Str) (items : List α) :
    List Str :=
  assignPaths build shortId (items.map (fun it => lower (build it none))) items []

/-- `assignPaths` は入力 1 つにつきパスを 1 つ返す -/
theorem assignPaths_length (build : α → Option Str → Str) (shortId : α → Str) (baseKeys : List Str)
    (items : List α) (used : List Str) :
    (assignPaths build shortId baseKeys items used).length = items.length := by
  induction items generalizing used with
  | nil => simp [assignPaths]
  | cons it rest ih => simp [assignPaths, ih]

/-- 事後条件: 返り値の長さは入力と同じ -/
theorem uniquePathsWith_length (build : α → Option Str → Str) (shortId : α → Str)
    (items : List α) : (uniquePathsWith build shortId items).length = items.length := by
  exact assignPaths_length _ _ _ _ _

/-- `findFree` が見つけられなければ、試した候補のキーはすべて `used` に入っている -/
theorem findFree_none {candidate : Nat → Str} {used : List Str} {n fuel : Nat}
    (h : findFree candidate used n fuel = none) :
    ∀ k < fuel, lower (candidate (n + k)) ∈ used := by
  induction fuel generalizing n with
  | zero => intro k hk; omega
  | succ f ih =>
    simp only [findFree] at h
    split at h
    · rename_i hc
      intro k hk
      cases k with
      | zero => simpa using hc
      | succ k =>
        rw [show n + (k + 1) = n + 1 + k by omega]
        exact ih h k (by omega)
    · cases h

/-- `findFree` が返す候補のキーは `used` に入っていない -/
theorem findFree_some {candidate : Nat → Str} {used : List Str} {n fuel : Nat} {x : Str}
    (h : findFree candidate used n fuel = some x) : lower x ∉ used := by
  induction fuel generalizing n with
  | zero => cases h
  | succ f ih =>
    simp only [findFree] at h
    split at h
    · exact ih h
    · rename_i hc
      cases h
      simpa using hc

/--
連番の候補のキーが互いに異なるなら、`used` の長さより多く試せば必ず空きが見つかる
（Rust の連番のループは止まる）。
-/
theorem findFree_isSome (candidate : Nat → Str) (used : List Str) (n : Nat)
    (hinj : ∀ i j, lower (candidate i) = lower (candidate j) → i = j) :
    (findFree candidate used n (used.length + 1)).isSome = true := by
  cases hf : findFree candidate used n (used.length + 1) with
  | some _ => rfl
  | none =>
    exfalso
    have hall := findFree_none hf
    have hnd : ((List.range (used.length + 1)).map (fun k => lower (candidate (n + k)))).Nodup := by
      exact List.Pairwise.map _
        (fun a b hab heq => hab (by have := hinj _ _ heq; omega)) List.nodup_range
    have hsub : (List.range (used.length + 1)).map (fun k => lower (candidate (n + k))) ⊆ used := by
      intro x hx
      simp only [List.mem_map, List.mem_range] at hx
      obtain ⟨k, hk, rfl⟩ := hx
      exact hall k hk
    have := hnd.length_le_of_subset hsub
    simp only [List.length_map, List.length_range] at this
    omega

/-- 衝突したときに選び直したパスのキーは `used` に入っていない -/
theorem chosen_not_mem (candidate : Nat → Str)
    (hinj : ∀ i j, lower (candidate i) = lower (candidate j) → i = j) (first : Str)
    (used : List Str) :
    lower (if used.contains (lower first) then
      (findFree candidate used 2 (used.length + 1)).getD first else first) ∉ used := by
  split
  · obtain ⟨x, hx⟩ := Option.isSome_iff_exists.1 (findFree_isSome candidate used 2 hinj)
    rw [hx]
    exact findFree_some hx
  · rename_i h
    simpa using h

/-- 帰納法の 1 段: 新しいパスのキーが `used` になく、残りが条件を満たせば、全体も満たす -/
theorem nodup_step (used : List Str) (path : Str) (rest : List Str) (hp : lower path ∉ used)
    (hr : (rest.map lower).Nodup ∧ ∀ p ∈ rest, lower p ∉ lower path :: used) :
    ((path :: rest).map lower).Nodup ∧ ∀ p ∈ path :: rest, lower p ∉ used := by
  obtain ⟨hnd, hnot⟩ := hr
  refine ⟨?_, ?_⟩
  · rw [List.map_cons, List.nodup_cons]
    refine ⟨?_, hnd⟩
    intro hm
    obtain ⟨q, hq, hq'⟩ := List.mem_map.1 hm
    exact hnot q hq (hq' ▸ List.mem_cons_self)
  · intro p hp'
    rcases List.mem_cons.1 hp' with rfl | hp'
    · exact hp
    · exact fun h => hnot p hp' (List.mem_cons_of_mem _ h)

/-- `assignPaths` の返すパスのキーは互いに異なり、`used` にも入っていない -/
theorem assignPaths_nodup (build : α → Option Str → Str) (shortId : α → Str)
    (baseKeys : List Str)
    (hinj : ∀ it i j,
      lower (build it (some (numberedTag (shortId it) i))) =
        lower (build it (some (numberedTag (shortId it) j))) → i = j)
    (items : List α) (used : List Str) :
    ((assignPaths build shortId baseKeys items used).map lower).Nodup ∧
      ∀ p ∈ assignPaths build shortId baseKeys items used, lower p ∉ used := by
  induction items generalizing used with
  | nil => simp [assignPaths]
  | cons it rest ih =>
    rw [assignPaths]
    exact nodup_step _ _ _ (chosen_not_mem _ (hinj it) _ used) (ih _)

/--
事後条件: 連番の候補のキーが互いに異なるなら、返り値のパスは
（ASCII の大文字・小文字を区別せず）互いに異なる。
-/
theorem uniquePathsWith_nodup (build : α → Option Str → Str) (shortId : α → Str)
    (items : List α)
    (hinj : ∀ it i j,
      lower (build it (some (numberedTag (shortId it) i))) =
        lower (build it (some (numberedTag (shortId it) j))) → i = j) :
    ((uniquePathsWith build shortId items).map lower).Nodup := by
  exact (assignPaths_nodup build shortId _ hinj items []).1

end Unique

/-- Rust の `generate_unique_file_paths` -/
def generateUniqueFilePaths (items : List Item) : List Str :=
  uniquePathsWith buildFilePath (fun it => sanitizeComponent it.stableId 8) items

/-- 数字は ASCII の小文字化で変わらない -/
theorem toLower_of_isDigit {c : Char} (h : c.isDigit = true) : c.toLower = c := by
  unfold Char.toLower
  split
  · rename_i hc
    exfalso
    simp only [Char.isDigit, Bool.and_eq_true, decide_eq_true_eq] at h
    have h1 := hc.1
    have h2 := h.2
    simp only [UInt32.le_iff_toNat_le] at h1 h2
    have : ('A'.val).toNat = 65 := rfl
    have : ('9'.val).toNat = 57 := rfl
    omega
  · rfl

/-- 10 進表記は小文字化で変わらない -/
theorem lower_toDigits (n : Nat) : lower (Nat.toDigits 10 n) = Nat.toDigits 10 n := by
  unfold lower
  conv => rhs; rw [← List.map_id (Nat.toDigits 10 n)]
  exact List.map_congr_left (fun c hc =>
    toLower_of_isDigit (Nat.isDigit_of_mem_toDigits (by decide) (by decide) hc))

/-- 10 進表記の先頭の `_` を取り除いても変わらない -/
theorem dropWhile_toDigits (n : Nat) :
    (Nat.toDigits 10 n).dropWhile (· == '_') = Nat.toDigits 10 n := by
  have h := @Nat.underscore_not_in_toDigits n
  cases hd : Nat.toDigits 10 n with
  | nil => rfl
  | cons c rest =>
    rw [hd] at h
    have : c ≠ '_' := fun e => h (e ▸ List.mem_cons_self)
    simp [this]

/-- 連番つきのタグは、連番によらない先頭部分と、連番の 10 進表記をつないだもの -/
theorem numberedTag_eq (sid : Str) (n : Nat) :
    numberedTag sid n =
      (if (sid.dropWhile (· == '_')).isEmpty then [] else sid.dropWhile (· == '_') ++ ['_']) ++
        Nat.toDigits 10 n := by
  unfold numberedTag
  rw [List.dropWhile_append]
  split
  · simp [dropWhile_toDigits]
  · simp

/-- 実際のパスの組み立てでは、連番の候補のキーは互いに異なる -/
theorem buildFilePath_numbered_inj (it : Item) (i j : Nat)
    (h : lower (buildFilePath it (some (numberedTag (sanitizeComponent it.stableId 8) i))) =
      lower (buildFilePath it (some (numberedTag (sanitizeComponent it.stableId 8) j)))) :
    i = j := by
  rw [numberedTag_eq, numberedTag_eq] at h
  have h' : lower (Nat.toDigits 10 i) = lower (Nat.toDigits 10 j) := by
    simpa [buildFilePath, lower, List.append_assoc] using h
  rw [lower_toDigits, lower_toDigits] at h'
  have := congrArg (fun l => Nat.ofDigitChars 10 l 0) h'
  simpa [Nat.ofDigitChars_ten_toDigits] using this

/-- 事後条件「返り値の全パスは互いに異なる（大文字小文字を区別せず比較）」 -/
theorem generateUniqueFilePaths_nodup (items : List Item) :
    ((generateUniqueFilePaths items).map lower).Nodup :=
  uniquePathsWith_nodup _ _ items buildFilePath_numbered_inj

/-- 事後条件「返り値の長さは `files` と同じ」 -/
theorem generateUniqueFilePaths_length (items : List Item) :
    (generateUniqueFilePaths items).length = items.length :=
  uniquePathsWith_length _ _ items

/-! ## 反例 -/

/-- `sanitize_filename` は冪等でない: 連続する空白が 3 つ以上あると、1 回では詰め切れない -/
theorem sanitize_not_idempotent :
    sanitize (sanitize "a   b".toList) ≠ sanitize "a   b".toList := by
  decide

/-- 上の例の値: 1 回目は空白 2 つ、2 回目は空白 1 つ -/
theorem sanitize_three_spaces :
    sanitize "a   b".toList = "a  b".toList ∧ sanitize "a  b".toList = "a b".toList := by
  decide

/-- 反例に使う入力: `x` と `y` は基本パスが同じ。`z` の基本パスは、`x` に ID を付けた後のパスと同じ -/
def exX : Item :=
  { startTime := "2024-01-01T10:00:00Z".toList, topic := "t".toList, fileId := "aaaaaaaa".toList
    fileType := .mp4, fileExtension := "mp4".toList, recordingType := "x".toList }

def exY : Item := { exX with fileId := "bbbbbbbb".toList }

def exZ : Item := { exX with fileId := "cccc".toList, recordingType := "x_aaaaaaaa".toList }

/--
doc コメントの事後条件「基本パスが他と衝突しないファイルは基本パスのまま」の反例:
`z` の基本パスは他の基本パスと衝突しないが、先に処理された `x` の付加後のパスと同じなので、連番が付く。
-/
theorem base_path_not_kept :
    (generateUniqueFilePaths [exX, exY, exZ])[2]? ≠ some (generateFilePath exZ) ∧
      (generateUniqueFilePaths [exZ])[0]? = some (generateFilePath exZ) := by
  decide

/--
doc コメントの事後条件「入力順に依存せず同じファイルは同じ名前になる」の反例:
`x` のパスは、`z` が前にあるか後ろにあるかで変わる。
-/
theorem order_dependent :
    (generateUniqueFilePaths [exX, exY, exZ])[0]? ≠ (generateUniqueFilePaths [exZ, exX, exY])[1]? := by
  decide

end ZvmSpec.Paths
