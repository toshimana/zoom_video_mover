import ZvmSpec

/-!
Lean のモデルで計算した「入力 → 期待する出力」の表（TSV）を `vectors/` に書き出す。
`formal/` をカレントディレクトリにして `lake exe vectors` で実行する。
期待値は必ずモデル（`ZvmSpec.*`）の関数で計算する。ここでは計算を書き直さない。
出力は決定的（乱数は固定の種の線形合同法のみ）。
-/

open ZvmSpec.Geometry

/-- 表 1 つ分: ファイル名と、書き出す行のリスト（改行を含まない） -/
structure Table where
  file : String
  lines : List String

def tab (cols : List String) : String := "\t".intercalate cols

/-! ## fit_rect -/

/-- 1 軸の値の集合 V -/
def axisValues : Array Int :=
  #[-2147483648, -2147483647, -1, 0, 1, 100, 1920, 2147483646, 2147483647]

/-- (start, end, work_start, work_end) の全組合せ（9^4 = 6561 通り） -/
def axisCombos : Array (Int × Int × Int × Int) := Id.run do
  let mut acc := #[]
  for a in axisValues do
    for b in axisValues do
      for c in axisValues do
        for d in axisValues do
          acc := acc.push (a, b, c, d)
  return acc

/-- 矩形を表の 4 列にする -/
def rectCols (r : Rect) : List String :=
  [toString r.left, toString r.top, toString r.right, toString r.bottom]

/-- 1 ケースの行: 入力 8 列 + (`none` または結果 4 列) -/
def fitRectLine (window work : Rect) : String :=
  let out := match fitRect window work with
    | none => ["none"]
    | some r => rectCols r
  tab (rectCols window ++ rectCols work ++ out)

/-- (a) 全組合せ。横軸は i 番目、縦軸は固定の規則でずらした (i * 2654435761 + 12345) mod 6561 番目 -/
def gridCases : List (Rect × Rect) :=
  (List.range axisCombos.size).map fun i =>
    let (s, e, ws, we) := axisCombos[i]!
    let (t, b, wt, wb) := axisCombos[(i * 2654435761 + 12345) % axisCombos.size]!
    ({ left := s, top := t, right := e, bottom := b },
     { left := ws, top := wt, right := we, bottom := wb })

/-- 線形合同法の 1 ステップ（64 bit） -/
def lcgNext (s : Nat) : Nat := (s * 6364136223846793005 + 1442695040888963407) % 2 ^ 64

/-- 状態から値を取り出す（上位ビットを使う） -/
def lcgOut (s : Nat) (m : Nat) : Int := ((s / 2 ^ 33) % m : Nat)

/-- (b) 固定の種の線形合同法で作る小さい範囲の矩形の組（`n` 件） -/
def randomCases (n : Nat) : List (Rect × Rect) := Id.run do
  let mut s := 20240607
  let mut acc := []
  for _ in [0:n] do
    s := lcgNext s; let wl := lcgOut s 2051 - 50
    s := lcgNext s; let wt := lcgOut s 2051 - 50
    s := lcgNext s; let ww := lcgOut s 1500 - 100
    s := lcgNext s; let wh := lcgOut s 1500 - 100
    s := lcgNext s; let kl := lcgOut s 400 - 100
    s := lcgNext s; let kt := lcgOut s 400 - 100
    s := lcgNext s; let kw := lcgOut s 2050 - 50
    s := lcgNext s; let kh := lcgOut s 1200 - 50
    acc := ({ left := wl, top := wt, right := wl + ww, bottom := wt + wh },
            { left := kl, top := kt, right := kl + kw, bottom := kt + kh }) :: acc
  return acc.reverse

def r4 (l t r b : Int) : Rect := { left := l, top := t, right := r, bottom := b }

/-- 通常の作業領域（`src/window_placement.rs` のテストの `WORK`） -/
def workStd : Rect := r4 0 0 1920 1040

/-- (c) `src/window_placement.rs` の単体テストに出てくる代表的な入力 -/
def rustUnitCases : List (Rect × Rect) :=
  let big := r4 (-2147483648) (-2147483648) 2147483647 2147483647
  let hi := r4 (2147483647 - 10) (2147483647 - 10) 2147483647 2147483647
  let inv := r4 2147483647 2147483647 (-2147483648) (-2147483648)
  let w2 := r4 (-1920) 0 0 1040
  [ (r4 100 100 920 900, workStd), (workStd, workStd),
    (r4 100 500 920 1300, workStd), (r4 1500 100 2320 900, workStd),
    (r4 (-50) (-30) 770 770, workStd), (r4 100 50 920 1250, workStd),
    (r4 (-100) 100 2100 900, workStd), (r4 (-100) (-100) 3000 3000, workStd),
    (r4 (-1800) 100 (-980) 900, w2), (r4 (-500) 600 320 1400, w2),
    (r4 (-2000) 100 (-1180) 900, w2),
    (r4 100 100 920 900, r4 0 0 0 1040), (r4 100 100 920 900, r4 0 0 1920 0),
    (r4 100 100 920 900, r4 1920 0 0 1040), (r4 100 100 920 900, r4 0 1040 1920 0),
    (r4 100 100 100 5000, workStd), (r4 100 100 5000 100, workStd),
    (r4 5000 100 100 900, workStd), (r4 100 5000 900 100, workStd),
    (big, workStd), (workStd, big), (big, big), (hi, workStd),
    (r4 (-2147483648) (-2147483648) (-2147483638) (-2147483638), workStd),
    (workStd, hi), (inv, workStd), (workStd, inv), (inv, inv),
    (r4 100 50 1346 1080, r4 0 0 1920 1032),
    (r4 200 100 1036 2500, r4 0 0 3840 2112) ]

def fitRectTable : Table :=
  let cases := gridCases ++ randomCases 3000 ++ rustUnitCases
  { file := "fit_rect.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Geometry.fitRect。手で編集しない。",
        "# 列: window.left, window.top, window.right, window.bottom, work.left, work.top, work.right, work.bottom, 続いて `none`（変更なし）または 結果の left, top, right, bottom"
      ] ++ cases.map fun (w, k) => fitRectLine w k }

/-! ## 書き出し -/

/-- 領域ごとの表の一覧。他の領域の表はここに足す -/
def tables : List Table := [fitRectTable]

def main : IO Unit := do
  IO.FS.createDirAll "vectors"
  for t in tables do
    IO.FS.writeFile s!"vectors/{t.file}" ("\n".intercalate t.lines ++ "\n")
    IO.println s!"wrote vectors/{t.file} ({t.lines.length} lines)"
