/-
F. ファイル名とパス

対象（Rust）: `src/lib.rs` の `truncate_at_char_boundary` / `sanitize_filename` / `sanitize_component` /
`file_path_parts` / `assemble_file_path` / `generate_file_path` / `generate_unique_file_paths`、
`src/components/api.rs` の `RecordingFileType`（表示名・拡張子）と `RecordingFile::stable_id`

モデル化の方針:
- 文字列は文字のリスト（`List Char`）で表す。バイト長は UTF-8 の長さ（`Char.utf8Size` の和）。
- 文字の分類は Rust に合わせて明示的に定義する（制御文字、空白）。

仮定（README に記載）:
- 大文字化・小文字化は ASCII の範囲だけを変えるものとして写す（Lean の `Char.toUpper` / `Char.toLower`）。
  Rust の `to_lowercase` は Unicode 全体を扱う。
  - 予約名の判定: Rust は `eq_ignore_ascii_case` で比べるので、ASCII の大文字化での比較と一致する。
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

/-- 末尾から取り除く文字: 空白（`char::is_whitespace`）または `.` -/
def isTrailTrim (c : Char) : Bool := isWhitespace c || c == '.'

/-- 末尾から、条件を満たす文字を取り除く（`trim_end_matches`） -/
def dropEndWhile (p : Char → Bool) (s : Str) : Str := (s.reverse.dropWhile p).reverse

/-- 連続する ASCII の空白（U+0020）を、すべて 1 個に詰める -/
def collapseSpaces : Str → Str
  | [] => []
  | c :: rest =>
    let r := collapseSpaces rest
    if c = ' ' ∧ r.head? = some ' ' then r else c :: r

/-- ASCII の空白（U+0020）が 2 つ以上続く箇所がない -/
def noDoubleSpace : Str → Bool
  | [] => true
  | c :: rest => (c != ' ' || rest.head? != some ' ') && noDoubleSpace rest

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

/-- 手順 1・2: 制御文字を取り除き、禁止文字を `_` に置き換える -/
def replaceChars (s : Str) : Str :=
  (s.filter (fun c => !isControl c)).map (fun c => if isForbidden c then '_' else c)

/-- 手順 3〜5: 空白を詰め、先頭の空白と、末尾の空白・`.` を取り除く -/
def trimAll (s : Str) : Str := dropEndWhile isTrailTrim ((collapseSpaces s).dropWhile isWhitespace)

/-- 手順 6: 200 バイトを超えるなら切り詰め、末尾の空白・`.` をもう一度取り除く -/
def shorten (s : Str) : Str :=
  if 200 < byteLen s then dropEndWhile isTrailTrim (truncate s 200) else s

/-- 手順 8: 予約名なら先頭に `_` を付ける -/
def guardReserved (s : Str) : Str :=
  if reservedNames.contains (upper s) then '_' :: s else s

/-- Rust の `sanitize_filename`（手順 1〜8） -/
def sanitize (input : Str) : Str :=
  guardReserved (orUnnamed (shorten (trimAll (replaceChars input))))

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

/-- 先頭の文字が条件を満たさなければ、`dropWhile` は何もしない -/
theorem dropWhile_of_head {p : Char → Bool} {s : Str} (h : ∀ c, s.head? = some c → p c = false) :
    s.dropWhile p = s := by
  cases s with
  | nil => rfl
  | cons c rest => simp [h c rfl]

/-- 末尾の文字が条件を満たさなければ、`dropEndWhile` は何もしない -/
theorem dropEndWhile_of_getLast {p : Char → Bool} {s : Str}
    (h : ∀ c, s.getLast? = some c → p c = false) : dropEndWhile p s = s := by
  unfold dropEndWhile
  rw [dropWhile_of_head (by simpa using h), List.reverse_reverse]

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

/-! ## 空白を詰める処理 -/

/-- `collapseSpaces` は文字を取り除くだけ -/
theorem collapseSpaces_sublist (s : Str) : List.Sublist (collapseSpaces s) s := by
  induction s with
  | nil => exact List.Sublist.slnil
  | cons c rest ih =>
    simp only [collapseSpaces]
    split
    · exact ih.cons c
    · exact ih.cons_cons c

/-- `collapseSpaces` の結果には、空白が 2 つ続く箇所がない -/
theorem collapseSpaces_noDouble (s : Str) : noDoubleSpace (collapseSpaces s) = true := by
  induction s with
  | nil => rfl
  | cons c rest ih =>
    simp only [collapseSpaces]
    split
    · exact ih
    · rename_i h
      simp only [noDoubleSpace, ih, Bool.and_true, Bool.or_eq_true, bne_iff_ne, ne_eq]
      by_cases hc : c = ' '
      · exact Or.inr (fun e => h ⟨hc, e⟩)
      · exact Or.inl hc

/-- 空白が 2 つ続く箇所がなければ、`collapseSpaces` は何もしない -/
theorem collapseSpaces_of_noDouble {s : Str} (h : noDoubleSpace s = true) : collapseSpaces s = s := by
  induction s with
  | nil => rfl
  | cons c rest ih =>
    simp only [noDoubleSpace, Bool.and_eq_true, Bool.or_eq_true, bne_iff_ne, ne_eq] at h
    simp only [collapseSpaces, ih h.2]
    have : ¬(c = ' ' ∧ rest.head? = some ' ') := fun ⟨h1, h2⟩ => h.1.elim (· h1) (· h2)
    simp [this]

/-- 連結の前の部分も、空白が 2 つ続く箇所がない -/
theorem noDouble_append_left {s t : Str} (h : noDoubleSpace (s ++ t) = true) :
    noDoubleSpace s = true := by
  induction s with
  | nil => rfl
  | cons c rest ih =>
    simp only [List.cons_append, noDoubleSpace, Bool.and_eq_true] at h
    simp only [noDoubleSpace, ih h.2, Bool.and_true]
    cases rest with
    | nil => simp
    | cons d r => simpa using h.1

/-- 連結の後ろの部分も、空白が 2 つ続く箇所がない -/
theorem noDouble_append_right {s t : Str} (h : noDoubleSpace (s ++ t) = true) :
    noDoubleSpace t = true := by
  induction s with
  | nil => simpa using h
  | cons c rest ih =>
    simp only [List.cons_append, noDoubleSpace, Bool.and_eq_true] at h
    exact ih h.2

/-! ## `sanitize_filename` の結果の形 -/

/-- 切り詰めの前の文字列が満たす性質（先頭部分を取っても保たれる） -/
structure Body (s : Str) : Prop where
  no_forbidden : ∀ c ∈ s, isForbidden c = false
  no_control : ∀ c ∈ s, isControl c = false
  noDouble : noDoubleSpace s = true
  head : ∀ c, s.head? = some c → isWhitespace c = false

/-- `Body` は先頭部分に受け継がれる -/
theorem Body.prefix {p s : Str} (h : p <+: s) (hs : Body s) : Body p where
  no_forbidden c hc := hs.no_forbidden c (h.subset hc)
  no_control c hc := hs.no_control c (h.subset hc)
  noDouble := by
    obtain ⟨u, rfl⟩ := h
    exact noDouble_append_left hs.noDouble
  head c hc := by
    obtain ⟨u, rfl⟩ := h
    cases p with
    | nil => cases hc
    | cons d r => exact hs.head c (by simpa using hc)

/-- 結果が満たす性質: `Body` に加えて、200 バイト以下で、末尾が空白でも `.` でもない -/
structure Pre (s : Str) : Prop extends Body s where
  byteLen_le : byteLen s ≤ 200
  last : ∀ c, s.getLast? = some c → isTrailTrim c = false

/-- `sanitize` の結果が満たす性質（これを満たす文字列は `sanitize` で変わらない） -/
structure Clean (s : Str) : Prop extends Pre s where
  ne_nil : s ≠ []
  not_reserved : reservedNames.contains (upper s) = false

/-- 手順 5 の後: 末尾の空白・`.` を取り除くと、`Body` を保ち、末尾の条件が成り立つ -/
theorem body_dropEnd {s : Str} (hs : Body s) :
    Body (dropEndWhile isTrailTrim s) ∧
      ∀ c, (dropEndWhile isTrailTrim s).getLast? = some c → isTrailTrim c = false :=
  ⟨hs.prefix (dropEndWhile_prefix _ _), dropEndWhile_getLast _ _⟩

/-- 手順 1〜4 の後の文字列は `Body` を満たす -/
theorem body_trimStart (input : Str) :
    Body ((collapseSpaces (replaceChars input)).dropWhile isWhitespace) := by
  have hsuf := List.dropWhile_suffix isWhitespace (l := collapseSpaces (replaceChars input))
  have hmem : ∀ c ∈ (collapseSpaces (replaceChars input)).dropWhile isWhitespace,
      ∃ d ∈ input, isControl d = false ∧ c = (if isForbidden d then '_' else d) := by
    intro c hc
    have := (collapseSpaces_sublist _).subset (hsuf.subset hc)
    simp only [replaceChars, List.mem_map, List.mem_filter, Bool.not_eq_eq_eq_not,
      Bool.not_true] at this
    obtain ⟨d, ⟨hd, hcd⟩, rfl⟩ := this
    exact ⟨d, hd, hcd, rfl⟩
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro c hc
    obtain ⟨d, _, _, rfl⟩ := hmem c hc
    split
    · decide
    · simp_all
  · intro c hc
    obtain ⟨d, _, hd, rfl⟩ := hmem c hc
    split
    · decide
    · exact hd
  · obtain ⟨u, hu⟩ := hsuf
    have := collapseSpaces_noDouble (replaceChars input)
    rw [← hu] at this
    exact noDouble_append_right this
  · intro c hc
    have := List.head?_dropWhile_not isWhitespace (collapseSpaces (replaceChars input))
    rw [hc] at this
    exact this

/-- 手順 6 の後の文字列は `Pre` を満たす -/
theorem pre_shorten (input : Str) : Pre (shorten (trimAll (replaceChars input))) := by
  obtain ⟨hb, hl⟩ := body_dropEnd (body_trimStart input)
  unfold shorten
  split
  · obtain ⟨hb', hl'⟩ := body_dropEnd (hb.prefix (truncate_prefix _ 200))
    refine ⟨hb', ?_, hl'⟩
    exact Nat.le_trans (byteLen_le_of_prefix (dropEndWhile_prefix _ _)) (truncate_byteLen_le _ _)
  · exact ⟨hb, by omega, hl⟩

/-- `"unnamed"` は `Pre` を満たす -/
theorem pre_unnamed : Pre unnamed :=
  ⟨⟨by decide, by decide, by decide, by decide⟩, by decide, by decide⟩

/-- `"unnamed"` の文字は置き換えの対象でも制御文字でもない -/
theorem unnamed_chars : ∀ x ∈ unnamed, isForbidden x = false ∧ isControl x = false := by
  decide

/-- 手順 7 の後の文字列は `Pre` を満たし、空でない -/
theorem pre_orUnnamed {s : Str} (hs : Pre s) : Pre (orUnnamed s) ∧ orUnnamed s ≠ [] := by
  unfold orUnnamed
  split
  · exact ⟨pre_unnamed, by decide⟩
  · rename_i h
    exact ⟨hs, by simpa using h⟩

/-- 予約名は 4 文字以下で、`_` で始まらない -/
theorem reservedNames_shape : ∀ r ∈ reservedNames, r.length ≤ 4 ∧ r.head? ≠ some '_' := by
  decide

/-- バイト長は文字数の 4 倍以下 -/
theorem byteLen_le_four_mul_length (s : Str) : byteLen s ≤ 4 * s.length := by
  induction s with
  | nil => simp
  | cons c rest ih =>
    have := Char.utf8Size_le_four c
    simp only [byteLen_cons, List.length_cons]; omega

/-- 手順 8 の後の文字列は `Clean` を満たす -/
theorem clean_guardReserved {s : Str} (hs : Pre s) (hne : s ≠ []) : Clean (guardReserved s) := by
  unfold guardReserved
  split
  · rename_i hR
    have hmem : upper s ∈ reservedNames := by simpa using hR
    have hlen : s.length ≤ 4 := by
      have := (reservedNames_shape _ hmem).1
      simpa [upper] using this
    have hb := byteLen_le_four_mul_length s
    have hu : Char.toUpper '_' = '_' := by decide
    refine ⟨⟨⟨?_, ?_, ?_, ?_⟩, ?_, ?_⟩, ?_, ?_⟩
    · intro c hc
      rcases List.mem_cons.1 hc with rfl | hc
      · decide
      · exact hs.no_forbidden c hc
    · intro c hc
      rcases List.mem_cons.1 hc with rfl | hc
      · decide
      · exact hs.no_control c hc
    · have : ('_' != ' ') = true := by decide
      simp [noDoubleSpace, hs.noDouble, this]
    · intro c hc
      cases hc
      decide
    · simp only [byteLen_cons]
      have : ('_' : Char).utf8Size = 1 := rfl
      omega
    · intro c hc
      rw [List.getLast?_cons] at hc
      cases hl : s.getLast? with
      | none => simp_all
      | some d =>
        rw [hl] at hc
        cases hc
        exact hs.last _ hl
    · simp
    · simp only [upper, List.map_cons, hu]
      cases hc : reservedNames.contains ('_' :: s.map Char.toUpper) with
      | false => rfl
      | true =>
        have hm : '_' :: s.map Char.toUpper ∈ reservedNames := by simpa using hc
        exact absurd rfl (reservedNames_shape _ hm).2
  · rename_i hR
    exact ⟨hs, hne, by simpa using hR⟩

/-- `sanitize` の結果は `Clean` を満たす -/
theorem clean_sanitize (input : Str) : Clean (sanitize input) := by
  obtain ⟨hp, hne⟩ := pre_orUnnamed (pre_shorten input)
  exact clean_guardReserved hp hne

/-- `Clean` を満たす文字列は、`sanitize` で変わらない -/
theorem sanitize_of_clean {s : Str} (h : Clean s) : sanitize s = s := by
  have h1 : replaceChars s = s := by
    unfold replaceChars
    rw [List.filter_eq_self.2 (by intro c hc; simp [h.no_control c hc])]
    conv => rhs; rw [← List.map_id s]
    exact List.map_congr_left (fun c hc => by simp [h.no_forbidden c hc])
  have h2 : trimAll s = s := by
    unfold trimAll
    rw [collapseSpaces_of_noDouble h.noDouble, dropWhile_of_head h.head,
      dropEndWhile_of_getLast h.last]
  have h3 : shorten s = s := by
    unfold shorten
    have := h.byteLen_le
    split
    · omega
    · rfl
  have h4 : orUnnamed s = s := by
    unfold orUnnamed
    have : s.isEmpty = false := by
      cases s with
      | nil => exact absurd rfl h.ne_nil
      | cons _ _ => rfl
    simp [this]
  unfold sanitize
  rw [h1, h2, h3, h4]
  unfold guardReserved
  rw [h.not_reserved]
  rfl

/-! ## `sanitize_filename` の性質 -/

/-- 結果は空でない -/
theorem sanitize_ne_nil (input : Str) : sanitize input ≠ [] := (clean_sanitize input).ne_nil

/-- 結果は 200 バイト以下 -/
theorem sanitize_byteLen_le (input : Str) : byteLen (sanitize input) ≤ 200 :=
  (clean_sanitize input).byteLen_le

/-- 結果は、置き換える対象の文字（`/ \ : * ? " < > |`）を含まない -/
theorem sanitize_no_forbidden (input : Str) (c : Char) (hc : c ∈ sanitize input) :
    isForbidden c = false :=
  (clean_sanitize input).no_forbidden c hc

/-- 結果は制御文字を含まない -/
theorem sanitize_no_control (input : Str) (c : Char) (hc : c ∈ sanitize input) :
    isControl c = false :=
  (clean_sanitize input).no_control c hc

/-- 結果には、ASCII の空白が 2 つ続く箇所がない -/
theorem sanitize_noDoubleSpace (input : Str) : noDoubleSpace (sanitize input) = true :=
  (clean_sanitize input).noDouble

/-- 結果の先頭は空白（`char::is_whitespace`）でない -/
theorem sanitize_head (input : Str) (c : Char) (hc : (sanitize input).head? = some c) :
    isWhitespace c = false :=
  (clean_sanitize input).head c hc

/-- 結果の末尾は空白（`char::is_whitespace`）でも `.` でもない -/
theorem sanitize_last (input : Str) (c : Char) (hc : (sanitize input).getLast? = some c) :
    isWhitespace c = false ∧ c ≠ '.' := by
  have := (clean_sanitize input).last c hc
  simp only [isTrailTrim, Bool.or_eq_false_iff, beq_eq_false_iff_ne] at this
  exact this

/-- 結果は（ASCII の大文字・小文字を区別せず）予約名と一致しない。入力の長さによらない -/
theorem sanitize_not_reserved (input : Str) :
    reservedNames.contains (upper (sanitize input)) = false :=
  (clean_sanitize input).not_reserved

/-- 冪等: もう一度 `sanitize` を通しても変わらない -/
theorem sanitize_idempotent (input : Str) : sanitize (sanitize input) = sanitize input :=
  sanitize_of_clean (clean_sanitize input)

/-- 直す前の反例 1 の入力: `CON` の後ろに `.` が 197 個と `x`（201 バイト） -/
def exReserved : Str := "CON".toList ++ List.replicate 197 '.' ++ "x".toList

/-- 直す前は `CON` を返した入力が、直した後は `_CON` になる（予約名の確認を切り詰めの後に行う） -/
theorem sanitize_exReserved : sanitize exReserved = "_CON".toList := by
  decide +kernel

/-- 直す前は 1 回で `a  b`（空白 2 つ）になった入力が、直した後は 1 回で `a b` になる -/
theorem sanitize_three_spaces : sanitize "a   b".toList = "a b".toList := by
  decide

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

/-- `start_time` の日付部分（日付フォルダ） -/
def dateOf (it : Item) : Str :=
  let dateFiltered := (before 'T' it.startTime).filter (fun c => c.isDigit || c == '-')
  if dateFiltered.isEmpty then "unknown-date".toList else dateFiltered

/-- Rust の `file_path_parts` の 1 つ目: ステム（`日付/日付_HH-MM_topic_filetype[_recordingtype]`） -/
def pathStem (it : Item) : Str :=
  let date := dateOf it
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
  date ++ '/' :: (date ++ '_' :: hh ++ '-' :: mm ++ '_' :: sanitize it.topic ++ '_' ::
    it.fileType.label ++ (if recordingType.isEmpty then [] else '_' :: recordingType))

/-- Rust の `file_path_parts` の 2 つ目: 拡張子 -/
def pathExt (it : Item) : Str :=
  let ext0 := sanitizeComponent it.fileExtension 16
  if ext0.isEmpty then it.fileType.extension else ext0

/-- Rust の `assemble_file_path(stem, extension, disambiguator)` -/
def assemble (stem ext : Str) : Option Str → Str
  | some t => stem ++ '_' :: t ++ '.' :: ext
  | none => stem ++ '.' :: ext

/-- 直す前の `build_file_path(meeting, recording_file, disambiguator)` と同じ文字列 -/
def buildFilePath (it : Item) (tag : Option Str) : Str := assemble (pathStem it) (pathExt it) tag

/-- Rust の `generate_file_path` -/
def generateFilePath (it : Item) : Str := buildFilePath it none

/-! ## 互いに衝突しないパスの生成（`generate_unique_file_paths`） -/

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

/-- 名前付けに使う情報: (ステム, 拡張子, `stable_id`) -/
abbrev PathKey := Str × Str × Str

/-- ファイルのキー -/
def pathKey (it : Item) : PathKey := (pathStem it, pathExt it, it.stableId)

/-- 基本パス `stem.ext` -/
def PathKey.base (k : PathKey) : Str := assemble k.1 k.2.1 none

/-- タグつきのパス `stem_tag.ext` -/
def PathKey.tagged (k : PathKey) (t : Str) : Str := assemble k.1 k.2.1 (some t)

/-- `sanitize_component(stable_id, 8)` -/
def PathKey.sid (k : PathKey) : Str := sanitizeComponent k.2.2 8

/-- 基本パスのキーが、`keys` の中に 2 つ以上ある -/
def collides (keys : List PathKey) (k : PathKey) : Bool :=
  1 < (keys.map fun k => lower k.base).count (lower k.base)

/-- 衝突するファイルのパスを決める（②: ID を付ける。③: 使用済みなら連番） -/
def choose (k : PathKey) (used : List Str) : Str :=
  let first := k.tagged (if k.sid.isEmpty then "dup".toList else k.sid)
  if used.contains (lower first) then
    (findFree (fun n => k.tagged (numberedTag k.sid n)) used 2 (used.length + 1)).getD first
  else first

/-- キーを与えられた順に処理する。衝突しないファイルは基本パス、衝突するファイルは `choose` -/
def assign (coll : PathKey → Bool) : List PathKey → List Str → List Str
  | [], _ => []
  | k :: rest, used =>
    if coll k then
      let p := choose k used
      p :: assign coll rest (lower p :: used)
    else k.base :: assign coll rest used

/-- ①: 衝突しないファイルの基本パスのキー（最初から使用済みにする） -/
def seedKeys (keys : List PathKey) : List Str :=
  (keys.filter fun k => !collides keys k).map fun k => lower k.base

/-- アルゴリズムの本体: キーのリストを、与えられた順に処理する -/
def core (keys : List PathKey) : List Str := assign (collides keys) keys (seedKeys keys)

/-! ### 処理の順序 -/

/-- 文字列の順序（Rust の `str` の `<=`。コードポイントの辞書式順） -/
def strLe : Str → Str → Bool
  | [], _ => true
  | _ :: _, [] => false
  | a :: s, b :: t => if a = b then strLe s t else decide (a.toNat < b.toNat)

/-- 組の辞書式順 -/
def lexLe {α β : Type} [DecidableEq α] (leA : α → α → Bool) (leB : β → β → Bool) (x y : α × β) :
    Bool :=
  if x.1 = y.1 then leB x.2 y.2 else leA x.1 y.1

/-- 自然数の `≤` -/
def natLe (a b : Nat) : Bool := decide (a ≤ b)

/-- キーの順序（Rust の `(String, String, String)` の `<=`） -/
def keyLe : PathKey → PathKey → Bool := lexLe strLe (lexLe strLe strLe)

/-- (キー, 入力の位置) の順序 -/
def entryLe : PathKey × Nat → PathKey × Nat → Bool := lexLe keyLe natLe

/-- 全順序（全域・推移的・反対称） -/
structure TotalOrder {α : Type} (le : α → α → Bool) : Prop where
  total : ∀ a b, (le a b || le b a) = true
  trans : ∀ a b c, le a b = true → le b c = true → le a c = true
  antisymm : ∀ a b, le a b = true → le b a = true → a = b

theorem strLe_total : ∀ s t : Str, (strLe s t || strLe t s) = true
  | [], _ => by simp [strLe]
  | _ :: _, [] => by simp [strLe]
  | a :: s, b :: t => by
    by_cases h : a = b
    · subst h
      simpa [strLe] using strLe_total s t
    · have hne : a.toNat ≠ b.toNat := fun e => h (Char.toNat_inj.1 e)
      have h' : b ≠ a := Ne.symm h
      simp only [strLe, h, h', ite_false, Bool.or_eq_true, decide_eq_true_eq]
      omega

theorem strLe_trans : ∀ s t u : Str, strLe s t = true → strLe t u = true → strLe s u = true
  | [], _, _, _, _ => by simp [strLe]
  | _ :: _, [], _, h, _ => by simp [strLe] at h
  | _ :: _, _ :: _, [], _, h => by simp [strLe] at h
  | a :: s, b :: t, c :: u, h1, h2 => by
    by_cases hab : a = b <;> by_cases hbc : b = c
    · subst hab; subst hbc
      simp only [strLe, ite_true] at h1 h2 ⊢
      exact strLe_trans s t u h1 h2
    · subst hab
      simpa [strLe, hbc] using h2
    · subst hbc
      simpa [strLe, hab] using h1
    · simp only [strLe, hab, hbc, ite_false, decide_eq_true_eq] at h1 h2
      have hac : a ≠ c := fun e => by subst e; omega
      simp only [strLe, hac, ite_false, decide_eq_true_eq]
      omega

theorem strLe_antisymm : ∀ s t : Str, strLe s t = true → strLe t s = true → s = t
  | [], [], _, _ => rfl
  | [], _ :: _, _, h => by simp [strLe] at h
  | _ :: _, [], h, _ => by simp [strLe] at h
  | a :: s, b :: t, h1, h2 => by
    by_cases hab : a = b
    · subst hab
      simp only [strLe, ite_true] at h1 h2
      rw [strLe_antisymm s t h1 h2]
    · have hba : b ≠ a := Ne.symm hab
      simp only [strLe, hab, hba, ite_false, decide_eq_true_eq] at h1 h2
      omega

theorem strLe_totalOrder : TotalOrder strLe := ⟨strLe_total, strLe_trans, strLe_antisymm⟩

theorem natLe_totalOrder : TotalOrder natLe :=
  ⟨fun a b => by simp [natLe]; omega, fun a b c => by simp [natLe]; omega,
   fun a b => by simp [natLe]; omega⟩

theorem lexLe_totalOrder {α β : Type} [DecidableEq α] {leA : α → α → Bool} {leB : β → β → Bool}
    (hA : TotalOrder leA) (hB : TotalOrder leB) : TotalOrder (lexLe leA leB) where
  total := by
    intro ⟨a1, a2⟩ ⟨b1, b2⟩
    by_cases h : a1 = b1
    · subst h
      simpa [lexLe] using hB.total a2 b2
    · have h' : b1 ≠ a1 := Ne.symm h
      simpa [lexLe, h, h'] using hA.total a1 b1
  trans := by
    intro ⟨a1, a2⟩ ⟨b1, b2⟩ ⟨c1, c2⟩ h1 h2
    by_cases hab : a1 = b1 <;> by_cases hbc : b1 = c1
    · subst hab; subst hbc
      simp only [lexLe, ite_true] at h1 h2 ⊢
      exact hB.trans _ _ _ h1 h2
    · subst hab
      simpa [lexLe, hbc] using h2
    · subst hbc
      simpa [lexLe, hab] using h1
    · simp only [lexLe, hab, hbc, ite_false] at h1 h2
      have hac : a1 ≠ c1 := fun e => by subst e; exact hab (hA.antisymm _ _ h1 h2)
      simp only [lexLe, hac, ite_false]
      exact hA.trans _ _ _ h1 h2
  antisymm := by
    intro ⟨a1, a2⟩ ⟨b1, b2⟩ h1 h2
    by_cases h : a1 = b1
    · subst h
      simp only [lexLe, ite_true] at h1 h2
      rw [hB.antisymm _ _ h1 h2]
    · have h' : b1 ≠ a1 := Ne.symm h
      simp only [lexLe, h, h', ite_false] at h1 h2
      exact absurd (hA.antisymm _ _ h1 h2) h

theorem keyLe_totalOrder : TotalOrder keyLe :=
  lexLe_totalOrder strLe_totalOrder (lexLe_totalOrder strLe_totalOrder strLe_totalOrder)

theorem entryLe_totalOrder : TotalOrder entryLe := lexLe_totalOrder keyLe_totalOrder natLe_totalOrder

/-! ### 整列（挿入ソート） -/

section Sorting

variable {α : Type}

/-- 整列済みのリストに 1 つ挿入する -/
def insertBy (le : α → α → Bool) (x : α) : List α → List α
  | [] => [x]
  | y :: ys => if le x y then x :: y :: ys else y :: insertBy le x ys

/-- 挿入ソート -/
def sortBy (le : α → α → Bool) : List α → List α
  | [] => []
  | x :: xs => insertBy le x (sortBy le xs)

theorem insertBy_perm (le : α → α → Bool) (x : α) (l : List α) : (insertBy le x l).Perm (x :: l) := by
  induction l with
  | nil => exact List.Perm.refl _
  | cons y ys ih =>
    simp only [insertBy]
    split
    · exact List.Perm.refl _
    · exact (ih.cons y).trans (List.Perm.swap x y ys)

theorem sortBy_perm (le : α → α → Bool) (l : List α) : (sortBy le l).Perm l := by
  induction l with
  | nil => exact List.Perm.refl _
  | cons x xs ih => exact (insertBy_perm le x _).trans (ih.cons x)

theorem insertBy_pairwise {le : α → α → Bool} (h : TotalOrder le) (x : α) {l : List α}
    (hl : l.Pairwise (fun a b => le a b = true)) :
    (insertBy le x l).Pairwise (fun a b => le a b = true) := by
  induction l with
  | nil => simp [insertBy]
  | cons y ys ih =>
    rw [List.pairwise_cons] at hl
    simp only [insertBy]
    split
    · rename_i hxy
      refine List.pairwise_cons.2 ⟨?_, List.pairwise_cons.2 hl⟩
      intro z hz
      rcases List.mem_cons.1 hz with rfl | hz
      · exact hxy
      · exact h.trans _ _ _ hxy (hl.1 z hz)
    · rename_i hxy
      have hyx : le y x = true := by
        have := h.total x y
        simp_all
      refine List.pairwise_cons.2 ⟨?_, ih hl.2⟩
      intro z hz
      rcases List.mem_cons.1 ((insertBy_perm le x ys).subset hz) with rfl | hz
      · exact hyx
      · exact hl.1 z hz

theorem sortBy_pairwise {le : α → α → Bool} (h : TotalOrder le) (l : List α) :
    (sortBy le l).Pairwise (fun a b => le a b = true) := by
  induction l with
  | nil => simp [sortBy]
  | cons x xs ih => exact insertBy_pairwise h x ih

end Sorting

/-! ### 全体 -/

/-- 位置 `i` のパスを表から引く（Rust の `result[i]`） -/
def lookupIdx (i : Nat) : List (Nat × Str) → Str
  | [] => []
  | (j, p) :: rest => if i = j then p else lookupIdx i rest

/-- (キー, 入力の位置) を `entryLe` の順に並べたもの -/
def sortedEntries (keys : List PathKey) : List (PathKey × Nat) := sortBy entryLe keys.zipIdx

/-- キーのリストから、入力の順にパスを返す -/
def uniqueByKeys (keys : List PathKey) : List Str :=
  (List.range keys.length).map fun i =>
    lookupIdx i (((sortedEntries keys).map Prod.snd).zip (core ((sortedEntries keys).map Prod.fst)))

/-- Rust の `generate_unique_file_paths` -/
def generateUniqueFilePaths (items : List Item) : List Str := uniqueByKeys (items.map pathKey)

/-! ### 長さ -/

theorem assign_length (coll : PathKey → Bool) (ks : List PathKey) (used : List Str) :
    (assign coll ks used).length = ks.length := by
  induction ks generalizing used with
  | nil => simp [assign]
  | cons k rest ih =>
    simp only [assign]
    split <;> simp [ih]

theorem core_length (keys : List PathKey) : (core keys).length = keys.length :=
  assign_length _ _ _

/-- 事後条件「返り値の長さは `files` と同じ」 -/
theorem generateUniqueFilePaths_length (items : List Item) :
    (generateUniqueFilePaths items).length = items.length := by
  simp [generateUniqueFilePaths, uniqueByKeys]

/-! ### `core` の性質（キーの並び順によらずに成り立つ） -/

/-- 衝突しないファイルは基本パス -/
theorem assign_base (coll : PathKey → Bool) :
    ∀ (ks : List PathKey) (used : List Str) (k : PathKey) (p : Str),
      (k, p) ∈ ks.zip (assign coll ks used) → coll k = false → p = k.base
  | [], _, _, _, h, _ => by simp at h
  | k' :: ks, used, k, p, h, hc => by
    simp only [assign] at h
    split at h
    · rename_i hk'
      simp only [List.zip_cons_cons, List.mem_cons, Prod.mk.injEq] at h
      rcases h with ⟨rfl, rfl⟩ | h
      · simp_all
      · exact assign_base coll ks _ k p h hc
    · simp only [List.zip_cons_cons, List.mem_cons, Prod.mk.injEq] at h
      rcases h with ⟨rfl, rfl⟩ | h
      · rfl
      · exact assign_base coll ks _ k p h hc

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

/-- 連番の候補のキーは互いに異なる -/
theorem tagged_numbered_inj (k : PathKey) (i j : Nat)
    (h : lower (k.tagged (numberedTag k.sid i)) = lower (k.tagged (numberedTag k.sid j))) :
    i = j := by
  rw [numberedTag_eq, numberedTag_eq] at h
  have h' : lower (Nat.toDigits 10 i) = lower (Nat.toDigits 10 j) := by
    simpa [PathKey.tagged, assemble, lower, List.append_assoc] using h
  rw [lower_toDigits, lower_toDigits] at h'
  have := congrArg (fun l => Nat.ofDigitChars 10 l 0) h'
  simpa [Nat.ofDigitChars_ten_toDigits] using this
/-- 実際のパスの組み立てでも、連番の候補のキーは互いに異なる -/
theorem buildFilePath_numbered_inj (it : Item) (i j : Nat)
    (h : lower (buildFilePath it (some (numberedTag (sanitizeComponent it.stableId 8) i))) =
      lower (buildFilePath it (some (numberedTag (sanitizeComponent it.stableId 8) j)))) :
    i = j :=
  tagged_numbered_inj (pathKey it) i j h

/-- `choose` が返すパスのキーは `used` に入っていない（連番の探索は必ず空きを見つける） -/
theorem choose_not_mem (k : PathKey) (used : List Str) : lower (choose k used) ∉ used :=
  chosen_not_mem _ (tagged_numbered_inj k) _ used

/-- 衝突しないキーの基本パスが互いに異なり使用済みにあるとき、`assign` の返すパスは互いに異なる -/
theorem assign_nodup (coll : PathKey → Bool) :
    ∀ (ks : List PathKey) (used : List Str),
      (∀ k ∈ ks, coll k = false → lower k.base ∈ used) →
      ((ks.filter fun k => !coll k).map fun k => lower k.base).Nodup →
      ((assign coll ks used).map lower).Nodup ∧
        ∀ p ∈ assign coll ks used,
          lower p ∈ (ks.filter fun k => !coll k).map (fun k => lower k.base) ∨ lower p ∉ used
  | [], _, _, _ => by simp [assign]
  | k :: ks, used, h1, h2 => by
    have h1' : ∀ k' ∈ ks, coll k' = false → lower k'.base ∈ used :=
      fun k' hk' => h1 k' (List.mem_cons_of_mem _ hk')
    have hN : ∀ x ∈ (ks.filter fun k => !coll k).map (fun k => lower k.base), x ∈ used := by
      intro x hx
      simp only [List.mem_map, List.mem_filter, Bool.not_eq_eq_eq_not, Bool.not_true] at hx
      obtain ⟨k', ⟨hk', hc⟩, rfl⟩ := hx
      exact h1' k' hk' hc
    simp only [assign]
    split
    · rename_i hk
      have hfil : (k :: ks).filter (fun k => !coll k) = ks.filter (fun k => !coll k) := by
        simp [hk]
      rw [hfil] at h2 ⊢
      have hp := choose_not_mem k used
      obtain ⟨hnd, hr⟩ := assign_nodup coll ks (lower (choose k used) :: used)
        (fun k' hk' hc => List.mem_cons_of_mem _ (h1' k' hk' hc)) h2
      refine ⟨?_, ?_⟩
      · rw [List.map_cons, List.nodup_cons]
        refine ⟨?_, hnd⟩
        intro hm
        obtain ⟨q, hq, hq'⟩ := List.mem_map.1 hm
        rcases hr q hq with h | h
        · exact hp (hq' ▸ hN _ h)
        · exact h (hq' ▸ List.mem_cons_self)
      · intro q hq
        rcases List.mem_cons.1 hq with rfl | hq
        · exact Or.inr hp
        · rcases hr q hq with h | h
          · exact Or.inl h
          · exact Or.inr (fun e => h (List.mem_cons_of_mem _ e))
    · rename_i hk
      have hk : coll k = false := by simpa using hk
      have hfil : (k :: ks).filter (fun k => !coll k) = k :: ks.filter (fun k => !coll k) := by
        simp [hk]
      rw [hfil] at h2 ⊢
      rw [List.map_cons, List.nodup_cons] at h2
      have hkused : lower k.base ∈ used := h1 k List.mem_cons_self hk
      obtain ⟨hnd, hr⟩ := assign_nodup coll ks used h1' h2.2
      refine ⟨?_, ?_⟩
      · rw [List.map_cons, List.nodup_cons]
        refine ⟨?_, hnd⟩
        intro hm
        obtain ⟨q, hq, hq'⟩ := List.mem_map.1 hm
        rcases hr q hq with h | h
        · exact h2.1 (hq' ▸ h)
        · exact h (hq' ▸ hkused)
      · intro q hq
        rcases List.mem_cons.1 hq with rfl | hq
        · exact Or.inl (by simp)
        · rcases hr q hq with h | h
          · exact Or.inl (List.mem_cons_of_mem _ h)
          · exact Or.inr h

/-- 衝突しないファイルの基本パスのキーは互いに異なる -/
theorem seedKeys_nodup (keys : List PathKey) : (seedKeys keys).Nodup := by
  rw [List.nodup_iff_count]
  intro a
  by_cases ha : a ∈ seedKeys keys
  · obtain ⟨k, hk, rfl⟩ := List.mem_map.1 ha
    have hk' := (List.mem_filter.1 hk).2
    have hc : ¬ 1 < (keys.map fun k => lower k.base).count (lower k.base) := by
      simpa [collides] using hk'
    have hsub : List.Sublist (seedKeys keys) (keys.map (fun k => lower k.base)) :=
      List.filter_sublist.map _
    have := hsub.count_le (lower k.base)
    omega
  · rw [List.count_eq_zero.2 ha]
    omega

/-- `core` の返すパスは（ASCII の大文字・小文字を区別せず）互いに異なる。キーの並び順によらない -/
theorem core_nodup (keys : List PathKey) : ((core keys).map lower).Nodup := by
  refine (assign_nodup (collides keys) keys (seedKeys keys) ?_ (seedKeys_nodup keys)).1
  intro k hk hc
  exact List.mem_map.2 ⟨k, List.mem_filter.2 ⟨hk, by simp [hc]⟩, rfl⟩

/-! ### 元の順に戻す -/

/-- 位置が互いに異なれば、表から位置で引いた値は、整列後の同じ場所の値 -/
theorem lookup_table {κ : Type} :
    ∀ (S : List (κ × Nat)) (ps : List Str), (S.map Prod.snd).Nodup → ps.length = S.length →
      S.map (fun x => (x.1, lookupIdx x.2 ((S.map Prod.snd).zip ps))) = (S.map Prod.fst).zip ps
  | [], _, _, _ => by simp
  | (_, _) :: _, [], _, h => by simp at h
  | (k, i) :: S, p :: ps, hnd, hlen => by
    rw [List.map_cons, List.nodup_cons] at hnd
    have ih := lookup_table S ps hnd.2 (by simpa using hlen)
    simp only [List.map_cons, List.zip_cons_cons, lookupIdx, ite_true, List.cons.injEq, true_and]
    rw [← ih]
    apply List.map_congr_left
    intro x hx
    have : x.2 ≠ i := fun e => hnd.1 (List.mem_map.2 ⟨x, hx, e⟩)
    simp [this]

/-- 鍵の補題: (キー, 結果) の対の集まりは、整列したキーと `core` の結果の対の集まりの並べ替え -/
theorem uniqueByKeys_zip_perm (keys : List PathKey) :
    (keys.zip (uniqueByKeys keys)).Perm
      (((sortedEntries keys).map Prod.fst).zip (core ((sortedEntries keys).map Prod.fst))) := by
  have hperm : (sortedEntries keys).Perm keys.zipIdx := sortBy_perm _ _
  have hnd : ((sortedEntries keys).map Prod.snd).Nodup := by
    rw [(hperm.map Prod.snd).nodup_iff, List.zipIdx_map_snd]
    exact List.nodup_range'
  have hlen : (core ((sortedEntries keys).map Prod.fst)).length = (sortedEntries keys).length := by
    simp [core_length]
  rw [← lookup_table _ _ hnd hlen]
  unfold uniqueByKeys
  rw [List.zip_map_right, List.range_eq_range', ← List.zipIdx_eq_zip_range']
  exact (hperm.map _).symm

/-- 整列したキーの列は、入力の並べ替えによらない -/
theorem sortedKeys_eq {keys keys' : List PathKey} (h : keys.Perm keys') :
    (sortedEntries keys).map Prod.fst = (sortedEntries keys').map Prod.fst := by
  have hpw : ∀ ks : List PathKey,
      ((sortedEntries ks).map Prod.fst).Pairwise (fun a b => keyLe a b = true) := by
    intro ks
    refine List.Pairwise.map _ ?_ (sortBy_pairwise entryLe_totalOrder _)
    intro a b hab
    simp only [entryLe, lexLe] at hab
    split at hab
    · rename_i he
      rw [he]
      simpa using keyLe_totalOrder.total b.1 b.1
    · exact hab
  have hp : ∀ ks : List PathKey, ((sortedEntries ks).map Prod.fst).Perm ks := by
    intro ks
    have := (sortBy_perm entryLe ks.zipIdx).map Prod.fst
    rwa [List.zipIdx_map_fst] at this
  exact List.Perm.eq_of_pairwise (fun a b _ _ => keyLe_totalOrder.antisymm a b)
    (hpw keys) (hpw keys') ((hp keys).trans (h.trans (hp keys').symm))

/-! ### `generate_unique_file_paths` の性質 -/

/-- 事後条件「返り値の全パスは互いに異なる（大文字小文字を区別せず比較）」 -/
theorem generateUniqueFilePaths_nodup (items : List Item) :
    ((generateUniqueFilePaths items).map lower).Nodup := by
  unfold generateUniqueFilePaths
  have hp := (uniqueByKeys_zip_perm (items.map pathKey)).map (fun x => lower x.2)
  have e : ∀ {β : Type} (a : List β) (b : List Str), b.length ≤ a.length →
      (a.zip b).map (fun x => lower x.2) = b.map lower := by
    intro β a b hb
    rw [show (fun x : β × Str => lower x.2) = lower ∘ Prod.snd from rfl, ← List.map_map,
      List.map_snd_zip hb]
  rw [e _ _ (by simp [uniqueByKeys]), e _ _ (by simp [core_length])] at hp
  exact hp.nodup_iff.2 (core_nodup _)

/--
事後条件「基本パスが他と衝突しないファイルは基本パスのまま」:
入力の i 番目の基本パスのキー（小文字化したパス）が全体に 1 つしかなければ、結果の i 番目はその基本パス。
-/
theorem generateUniqueFilePaths_base (items : List Item) (i : Nat) (hi : i < items.length)
    (h : (items.map fun it => lower (generateFilePath it)).count (lower (generateFilePath items[i])) = 1) :
    (generateUniqueFilePaths items)[i]? = some (generateFilePath items[i]) := by
  unfold generateUniqueFilePaths
  have hlen : (uniqueByKeys (items.map pathKey)).length = items.length := by simp [uniqueByKeys]
  have hi' : i < ((items.map pathKey).zip (uniqueByKeys (items.map pathKey))).length := by
    simp [hlen, hi]
  have hmem := List.getElem_mem hi'
  rw [List.getElem_zip] at hmem
  have hmem' := (uniqueByKeys_zip_perm (items.map pathKey)).subset hmem
  have hkp : (sortedEntries (items.map pathKey)).map Prod.fst |>.Perm (items.map pathKey) := by
    have := (sortBy_perm entryLe (items.map pathKey).zipIdx).map Prod.fst
    rwa [List.zipIdx_map_fst] at this
  have hc : collides ((sortedEntries (items.map pathKey)).map Prod.fst)
      ((items.map pathKey)[i]'(by simpa using hi)) =
      false := by
    simp only [collides, List.getElem_map]
    rw [(hkp.map _).count_eq, List.map_map]
    have : (fun k : PathKey => lower k.base) ∘ pathKey = fun it => lower (generateFilePath it) := rfl
    rw [this]
    rw [show (pathKey items[i]).base = generateFilePath items[i] from rfl, h]
    decide
  have := assign_base _ _ _ _ _ hmem' hc
  rw [List.getElem?_eq_getElem (by simp [hlen, hi]), this]
  simp only [List.getElem_map]
  rfl

/--
事後条件「どのファイルがどのパスになるかは入力の順序によらない」:
入力を並べ替えても、(キー, パス) の対の集まりは（並べ替えを除いて）変わらない。
キーは名前付けに使う情報のすべて（ステム, 拡張子, `stable_id`）なので、キーが同じファイルどうしを除き、
各ファイルのパスは入力の順序によらない。
-/
theorem generateUniqueFilePaths_perm {items items' : List Item} (h : items.Perm items') :
    ((items.map pathKey).zip (generateUniqueFilePaths items)).Perm
      ((items'.map pathKey).zip (generateUniqueFilePaths items')) := by
  have e := sortedKeys_eq (h.map pathKey)
  have h1 := uniqueByKeys_zip_perm (items.map pathKey)
  have h2 := uniqueByKeys_zip_perm (items'.map pathKey)
  unfold generateUniqueFilePaths
  rw [e] at h1
  exact h1.trans h2.symm

/-! ## 直す前の反例の入力での結果 -/

/-- 直す前の反例 3 の入力: `x` と `y` は基本パスが同じ。`z` の基本パスは、`x` に ID を付けた後のパスと同じ -/
def exX : Item :=
  { startTime := "2024-01-01T10:00:00Z".toList, topic := "t".toList, fileId := "aaaaaaaa".toList
    fileType := .mp4, fileExtension := "mp4".toList, recordingType := "x".toList }

def exY : Item := { exX with fileId := "bbbbbbbb".toList }

def exZ : Item := { exX with fileId := "cccc".toList, recordingType := "x_aaaaaaaa".toList }

/--
直した後: `z` はどの順でも基本パスのまま。`x` は `z` の基本パスを避けて連番が付き、そのパスは順序によらない
（直す前は、[x, y, z] の順で `z` に連番が付き、`x` のパスが順序で変わった）。
-/
theorem exXYZ_paths :
    generateUniqueFilePaths [exX, exY, exZ] =
        ["2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa_2.mp4".toList,
         "2024-01-01/2024-01-01_10-00_t_mp4_x_bbbbbbbb.mp4".toList,
         "2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa.mp4".toList] ∧
      generateUniqueFilePaths [exZ, exX, exY] =
        ["2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa.mp4".toList,
         "2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa_2.mp4".toList,
         "2024-01-01/2024-01-01_10-00_t_mp4_x_bbbbbbbb.mp4".toList] := by
  decide +kernel

end ZvmSpec.Paths
