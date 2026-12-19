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

/-- `xs` の要素からなる、長さ `n` の全列 -/
def seqs {α : Type} (xs : List α) : Nat → List (List α)
  | 0 => [[]]
  | n + 1 => (seqs xs n).flatMap fun l => xs.map (· :: l)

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

/-! ## retry_backoff -/

/-- 基準の待機時間（ナノ秒）: 境界（0、`base * 2^16` が上限 60 秒を超える境目 915527 / 915528、`Duration::MAX` など）を含む -/
def retryBases : List Nat :=
  [ 0, 1, 1000000, 915527, 915528, 1000000000, 2000000000, 5000000000, 59000000000,
    60000000000, 61000000000, 3600000000000, 1000000000000000000,
    ZvmSpec.Control.durationMaxNanos - 1, 18446744073709551615 * 1000000000,
    ZvmSpec.Control.durationMaxNanos ]

/-- 失敗回数: 0〜40 と u32 の上端 -/
def retryAttempts : List Nat := List.range 41 ++ [4294967294, 4294967295]

def retryBackoffTable : Table :=
  { file := "retry_backoff.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Control.retryBackoffDelay。手で編集しない。",
        "# 列: base（ナノ秒）, failed_attempts, 期待する待機時間（ナノ秒）" ] ++
      (retryBases.flatMap fun b => retryAttempts.map fun n =>
        tab [toString b, toString n, toString (ZvmSpec.Control.retryBackoffDelay b n)]) }

/-! ## control_ops -/

/-- 長さ `n` の操作列すべて -/
def opLists : Nat → List (List ZvmSpec.Control.Op)
  | 0 => [[]]
  | n + 1 => (opLists n).flatMap fun l =>
      [.pause :: l, .resume :: l, .cancel :: l]

def opChar : ZvmSpec.Control.Op → Char
  | .pause => 'P'
  | .resume => 'R'
  | .cancel => 'C'

def stateName : ZvmSpec.Control.ControlState → String
  | .running => "running"
  | .paused => "paused"
  | .cancelled => "cancelled"

def controlOpsTable : Table :=
  { file := "control_ops.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Control.run（初期状態 running）。手で編集しない。",
        "# 列: 操作列（P=pause R=resume C=cancel、空列は -）, 期待する状態" ] ++
      ((List.range 7).flatMap opLists).map fun ops =>
        let str := String.ofList (ops.map opChar)
        tab [if str.isEmpty then "-" else str,
             stateName (ZvmSpec.Control.run .running ops)] }

/-! ## monthly_chunks -/

open ZvmSpec.Chunks

def padNat (width : Nat) (n : Nat) : String :=
  let s := toString n
  "".pushn '0' (width - s.length) ++ s

/-- `YYYY-MM-DD` -/
def dateStr (d : Date) : String :=
  s!"{padNat 4 d.year.toNat}-{padNat 2 d.month}-{padNat 2 d.day}"

def mkDate (y : Int) (m d : Nat) : Date := { year := y, month := m, day := d }

/-- 翌日（`civilNextDay` をキーの上で適用） -/
def nextDate (d : Date) : Date := Date.ofKey (civilNextDay d.key)

/-- `d` から連続する `n` 日 -/
def daysFrom (d : Date) (n : Nat) : List Date := Id.run do
  let mut cur := d
  let mut acc := []
  for _ in [0:n] do
    acc := cur :: acc
    cur := nextDate cur
  return acc.reverse

def chunksStr (lo hi : Date) : String :=
  match splitDates lo hi with
  | [] => "-"
  | cs => ",".intercalate (cs.map fun (a, b) => s!"{dateStr a}..{dateStr b}")

def chunkLine (lo hi : Date) : String := tab [dateStr lo, dateStr hi, chunksStr lo hi]

/-- (a) 2023-11-25 〜 2024-03-05 の毎日を from とし、to を from の -2 日〜+70 日の範囲で動かす。
`days[i]` は 2023-11-23 から数える（from は i ≥ 2 の範囲） -/
def monthlyGridLines : List String :=
  let days := (daysFrom (mkDate 2023 11 23) 220).toArray
  let fromCount := (daysFrom (mkDate 2023 11 25) 102).length  -- 2023-11-25 〜 2024-03-05
  let dflt := mkDate 0 1 1
  let offsets : List Int := [-2, -1, 0, 1, 2, 3, 5, 8, 13, 20, 27, 28, 29, 30, 31, 32, 33, 35, 45, 60, 70]
  (List.range fromCount).flatMap fun k =>
    let i := k + 2
    offsets.map fun o => chunkLine (days.getD i dflt) (days.getD (((i : Int) + o).toNat) dflt)

/-- (b) 月末・月初・2 月末（うるう年と平年）を含む、`y` 年の日付 -/
def boundaryDatesOf (y : Int) : List Date :=
  [mkDate y 1 1, mkDate y 1 31, mkDate y 2 1, mkDate y 2 28, mkDate y 2 (daysInMonth y 2),
   mkDate y 3 1, mkDate y 4 30, mkDate y 5 1, mkDate y 12 31]

/-- `as` と `bs` のすべての組 -/
def chunkLinesOf (as bs : List Date) : List String :=
  as.flatMap fun a => bs.map fun b => chunkLine a b

/-- (b) 同じ年の中のすべての組（1900・2000・2023・2024・2100 年）と、年をまたぐ組（2023 年と 2024 年）。
年が離れた組は、チャンクの数が多く表が大きくなるので入れない（長い範囲は (c) に数件だけ置く） -/
def monthlyBoundaryLines : List String :=
  ([1900, 2000, 2023, 2024, 2100].flatMap fun y =>
    chunkLinesOf (boundaryDatesOf y) (boundaryDatesOf y)) ++
    chunkLinesOf (boundaryDatesOf 2023) (boundaryDatesOf 2024) ++
    chunkLinesOf (boundaryDatesOf 2024) (boundaryDatesOf 2023)

/-- (c)(d) 1 年を超える長い範囲と、from > to -/
def monthlyExtraLines : List String :=
  [ (mkDate 2020 1 31, mkDate 2022 3 1), (mkDate 2019 12 31, mkDate 2024 2 29),
    (mkDate 2000 2 29, mkDate 2001 3 1), (mkDate 1999 12 31, mkDate 2100 3 1),
    (mkDate 2023 1 1, mkDate 2023 12 31), (mkDate 2024 1 1, mkDate 2024 12 31),
    (mkDate 2024 3 5, mkDate 2024 3 4), (mkDate 2024 3 1, mkDate 2024 2 29),
    (mkDate 2024 1 1, mkDate 2023 12 31), (mkDate 2024 12 31, mkDate 2020 1 1) ].map
    fun (a, b) => chunkLine a b

def monthlyChunksTable : Table :=
  { file := "monthly_chunks.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Chunks.splitDates。手で編集しない。",
        "# 列: from, to（YYYY-MM-DD）, 期待するチャンク列（`開始..終了` を `,` で連結。空なら -）" ] ++
      monthlyGridLines ++ monthlyBoundaryLines ++ monthlyExtraLines }

/-! ## overall_fraction -/

open ZvmSpec.Progress

def optStr : Option Nat → String
  | none => "-"
  | some n => toString n

def overallLine (o : Overall) : String :=
  let (n, d) := o.fraction
  tab [toString o.totalFiles, toString o.completedFiles, toString o.skippedFiles,
       toString o.failedFiles, toString o.bytesReceived, optStr o.totalBytes,
       toString n, toString d]

def countVals : List Nat := [0, 1, 2, 3, 10]

def bytesVals : List Nat := [0, 1, 999, 1000, 1001, 2 ^ 53, 2 ^ 53 + 1, 18446744073709551615]

def totalBytesVals : List (Option Nat) := [none, some 0, some 1, some 1000, some (2 ^ 53), some 18446744073709551615]

/-- (受信, 総バイト) の全 48 組 -/
def bytePairs : List (Nat × Option Nat) :=
  bytesVals.flatMap fun b => totalBytesVals.map fun t => (b, t)

def mkOverall (t c s f : Nat) (bt : Nat × Option Nat) : Overall :=
  { totalFiles := t, completedFiles := c, skippedFiles := s, failedFiles := f,
    bytesReceived := bt.1, totalBytes := bt.2 }

/-- ファイル数 4 欄の全 625 組 × 固定の規則で選ぶ 5 組のバイト組、
さらに代表的なファイル数（終了数 > 総数を含む）× バイト組の全 48 組 -/
def overallCases : List Overall :=
  let counts := countVals.flatMap fun t => countVals.flatMap fun c =>
    countVals.flatMap fun s => countVals.map fun f => (t, c, s, f)
  let pairs := bytePairs.toArray
  let sampled := (List.range counts.length).flatMap fun i =>
    let (t, c, s, f) := counts[i]!
    (List.range 5).map fun k => mkOverall t c s f pairs[(i * 7 + k * 11) % pairs.size]!
  let full := [(10, 3, 0, 0), (0, 0, 0, 0), (2, 3, 0, 0), (2, 1, 1, 1), (3, 0, 0, 0)].flatMap
    fun (t, c, s, f) => bytePairs.map fun bt => mkOverall t c s f bt
  sampled ++ full

def overallFractionTable : Table :=
  { file := "overall_fraction.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Progress.Overall.fraction。手で編集しない。",
        "# 列: total_files, completed, skipped, failed, bytes_received, total_bytes（- は None）, 分子, 分母" ] ++
      overallCases.map overallLine }

/-! ## download_view -/

/-- 表に書く進捗イベント（Rust の `DownloadProgressEvent` の各種類に 1 対 1 で対応する） -/
inductive DvEvent where
  | started (name : String) (total : Option Nat)
  | progress (name : String) (bytes : Nat) (total : Option Nat)
  | retrying (name : String)
  | completed (name : String)
  | skipped (name : String)
  | failed (name : String)
  | overall
  | notice
  deriving Inhabited

/-- モデルのイベント（完了・スキップ・失敗は同じ処理、全体進捗と補足情報は一覧を変えない） -/
def DvEvent.model : DvEvent → ZvmSpec.Progress.Event
  | .started n t => .started n t
  | .progress n b t => .progress n b t
  | .retrying n => .retrying n
  | .completed n | .skipped n | .failed n => .finished n
  | .overall | .notice => .other

/-- 表での表記: `S:名前:総` `P:名前:受信:総` `R:名前` `C:名前` `K:名前` `F:名前` `O` `N`（総バイトの None は -） -/
def DvEvent.token : DvEvent → String
  | .started n t => s!"S:{n}:{optStr t}"
  | .progress n b t => s!"P:{n}:{b}:{optStr t}"
  | .retrying n => s!"R:{n}"
  | .completed n => s!"C:{n}"
  | .skipped n => s!"K:{n}"
  | .failed n => s!"F:{n}"
  | .overall => "O"
  | .notice => "N"

/-- 表に使うイベント（ファイル名は a・b・c。同じ名前の開始・進捗・再試行・終了が重なるようにする） -/
def dvEvents : List DvEvent :=
  [ .started "a" none, .started "a" (some 100), .started "b" (some 50), .started "c" (some 0),
    .progress "a" 10 (some 100), .progress "b" 5 none, .progress "c" 7 (some 70),
    .progress "a" 18446744073709551615 (some 18446744073709551615),
    .retrying "a", .retrying "b", .completed "a", .skipped "b", .failed "c", .failed "a",
    .completed "b", .overall, .notice ]

/-- 1 回の適用: イベント列（空白区切り。空列は -）、適用後の一覧（`名前:受信:総` を `,` で連結。空なら -）、
現在ファイル（なければ -）、`current_entry`（`受信:総`。なければ -） -/
def downloadViewLine (events : List DvEvent) : String :=
  let v := events.foldl (fun v e => ZvmSpec.Progress.apply v e.model) ZvmSpec.Progress.View.empty
  let active := v.active.map fun e => s!"{e.name}:{e.bytes}:{optStr e.total}"
  let entry := match ZvmSpec.Progress.currentEntry v with
    | none => "-"
    | some (b, t) => s!"{b}:{optStr t}"
  tab [if events.isEmpty then "-" else " ".intercalate (events.map DvEvent.token),
       if active.isEmpty then "-" else ",".intercalate active, v.current.getD "-", entry]

/-- 固定の種の擬似乱数: 長さ 4〜12 のイベント列を `n` 件 -/
def downloadViewRandom (n : Nat) : List (List DvEvent) := Id.run do
  let evs := dvEvents.toArray
  let mut s := 24681357
  let mut acc := []
  for _ in [0:n] do
    s := lcgNext s
    let len := 4 + (lcgOut s 9).toNat
    let mut seq : List DvEvent := []
    for _ in [0:len] do
      s := lcgNext s
      seq := evs[(lcgOut s evs.size).toNat]! :: seq
    acc := seq :: acc
  return acc.reverse

def downloadViewTable : Table :=
  { file := "download_view.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Progress.apply / currentEntry（初期値 View.empty）。手で編集しない。",
        "# 列: イベント列（空白区切り。空列は -。S:名前:総=開始 P:名前:受信:総=進捗 R:名前=再試行 C:名前=完了 K:名前=スキップ F:名前=失敗 O=全体進捗 N=補足情報。総バイトの None は -）, 適用後の進行中の一覧（`名前:受信:総` を `,` で連結。空なら -）, 現在ファイル（なければ -）, current_entry（`受信:総`。なければ -）" ] ++
      (((List.range 4).flatMap fun n => seqs dvEvents n) ++ downloadViewRandom 2000).map
        downloadViewLine }

/-! ## auth_time -/

/-- 秒の境目から 500 ミリ秒離した値（ミリ秒）。実装は現在時刻を自分で読むので、結果が変わる境目
（0 と、1000 ミリ秒の倍数）ちょうどの入力は、テストで再現できない -/
def offBoundaryMs (seconds : List Int) : List Int := seconds.map (· * 1000 + 500)

/-- 残り秒数が同じになる区間（1000 ミリ秒ごと。左端を含まず、右端を含む）の右端と、その 1 ミリ秒手前
（ミリ秒）。時間が経つと「有効期限 − 現在時刻」は減るだけなので、判定が 999 ミリ秒以内に終われば、
実装が現在時刻を自分で読んでも結果は変わらない。境目のすぐ上（1・1001・299001・300001 ミリ秒）は、
判定が 1 ミリ秒以内に終わらないと結果が変わるので、表には入れない。299000 は、更新の判定
（残り 300 秒未満）の境目 -/
def rightEndMs : List Int := [-1, 0, 999, 1000, 299000, 299999, 300000]

def authTimeTable : Table :=
  let bit (x : Bool) : String := if x then "1" else "0"
  let tokenRows :=
    (offBoundaryMs [-86400, -3600, -301, -300, -2, -1, 0, 1, 2, 59, 60, 299, 300, 301, 3599, 3600,
      86400] ++ rightEndMs).flatMap fun d => [true, false].map fun nonEmpty =>
        tab ["token", toString d, bit nonEmpty, bit (ZvmSpec.Auth.isValid 0 d nonEmpty),
             toString (ZvmSpec.Auth.remainingSeconds 0 d)]
  let flowRows :=
    (offBoundaryMs [-3600, -1, 0, 1, 60, 598, 599, 600, 601, 3600]).map fun age =>
      tab ["flow", toString age, "-",
           bit (ZvmSpec.Auth.flowValid age { csrf := 0, createdAt := 0 }), "-"]
  { file := "auth_time.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Auth.isValid / remainingSeconds / flowValid。手で編集しない。",
        "# 列: 種類, ミリ秒, トークンが空でないか, 期待する is_valid, 期待する remaining_seconds",
        "# token: ミリ秒 = 有効期限 − 現在時刻。flow: ミリ秒 = 現在時刻 − 作成時刻（トークンの列と remaining_seconds の列は -）",
        "# ミリ秒の値は、結果が変わる境目から 500 ミリ秒離してある（実装は現在時刻を自分で読むため）。ただし token の末尾の 14 行は、残り秒数が同じになる区間の右端とその 1 ミリ秒手前（時間が経っても区間から出ない側）" ] ++
      tokenRows ++ flowRows }

/-! ## app_trace -/

/-- GUI の状態機械: 歩行（出来事の列）と、1 歩ごとの観測（`ZvmSpec.AppTrace.lines`） -/
def appTraceTable : Table :=
  { file := "app_trace.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.AppDesign の dstep / flat と、ZvmSpec.AppState の enabled（`ZvmSpec.AppTrace.lines`）。手で編集しない。",
        "# 1 行は、歩行（起動直後から始まる出来事の列）の 1 歩。同じ歩行の行は、歩数の順に続けて並ぶ。0 歩目は起動直後の状態で、出来事は -。",
        "# 列: 歩行の番号, 何歩目か, 出来事（表記は ZvmSpec.AppTrace.eventToken）, 適用後のアプリの状態 " ++
          toString ZvmSpec.AppTrace.appHeader.length ++ " 列（" ++
          ", ".intercalate ZvmSpec.AppTrace.appHeader ++ "）, 動いていてまだ結果が処理されていない処理の数 " ++
          toString ZvmSpec.AppTrace.envHeader.length ++ " 列（" ++
          ", ".intercalate ZvmSpec.AppTrace.envHeader ++
          "）, 適用後の状態で押せる操作（`,` 区切り。表記は ZvmSpec.AppTrace.userActions）",
        "# 歩行: 先頭の " ++ toString ZvmSpec.AppTrace.fixedWalks.length ++
          " 本は、以前の実装で反例になっていた操作の列（ZvmSpec.AppTrace.fixedWalks。直した挙動を通る）。続く " ++
          toString ZvmSpec.AppTrace.reviewWalks.length ++
          " 本は、差分のレビューで見つかった操作の列（ZvmSpec.AppTrace.reviewWalks。直した挙動を通る）。その後は場面ごとに、列挙した状態から出る遷移をすべて 1 回以上通る。場面ごとの規模: " ++
          "; ".intercalate ZvmSpec.AppTrace.scenarioStats ++ "。末尾の " ++
          toString ZvmSpec.AppTrace.extraWalks.length ++
          " 本は、場面の範囲の外にある遷移を通るために手で足した列（ZvmSpec.AppTrace.extraWalks）" ] ++
      ZvmSpec.AppTrace.lines }

/-! ## sanitize_filename / unique_file_paths -/

section PathTables

open ZvmSpec.Paths

/-- 文字列を「コードポイントの 16 進をスペース区切り」で書く（空文字列は `-`） -/
def hexStr (s : Str) : String :=
  if s.isEmpty then "-"
  else " ".intercalate (s.map fun c => String.ofList (Nat.toDigits 16 c.val.toNat))

/-- 文字の集合 `alpha` から作る、長さ `n` の全列 -/
def allStrs (alpha : List Char) : Nat → List Str
  | 0 => [[]]
  | n + 1 => (allStrs alpha n).flatMap fun l => alpha.map (· :: l)

def sanitizeLine (s : Str) : String := tab [hexStr s, hexStr (sanitize s)]

/-- (a) の文字の集合 -/
def sanAlpha : List Char := ['a', 'C', 'O', 'N', ' ', '.', '/', '_', '\t', '　', 'あ']

/-- (d) の文字の集合: (a) に禁止文字・Unicode の空白と制御文字・アクセント付き文字を足したもの -/
def sanAlphaExt : List Char :=
  sanAlpha ++ [':', '*', '?', '"', '<', '>', '|', '\\', '\u0085', ' ', '\u007F', 'é', 'ß']

/-- (b) 予約名とその変形 -/
def sanReserved : List String :=
  [ "CON", "con", "Con.", " CON ", "CON.txt", "COM1", "LPT9", "NUL.", "_CON", "ＣＯＮ",
    "cıon", "ſ", "ı", "PRN", "aux", "Aux ", "com0", "COM10", "LPT0", "lpt1.", "CON ", "  CON",
    "C O N", "CO N", "C\x00ON", "C\x07ON", "con\x7f", "CON\u0085", "CON ", "CON　",
    "　CON", "CON\t", "CON/", "CON:", "CoN", "cOm9", "nUl", "NUl..", "NUL. .", "aUx.",
    "PRN.txt", "_PRN", "ＬＰＴ１", "lpt９", "ſon", "coı", "CONı", "Cıon.", "com1 ", "COM1.COM1",
    "con..con", "...", " ", ".", "..", "\x00", "\t\t", "  ", "a  b", "a   b", "a    b" ]

def rep (c : Char) (n : Nat) : Str := List.replicate n c

/-- (c) 長い入力（200 バイトの境界付近） -/
def sanLong : List Str :=
  [ rep 'a' 199, rep 'a' 200, rep 'a' 201, rep 'あ' 66, rep 'あ' 67, rep 'あ' 68,
    rep '😀' 50, rep '😀' 51, exReserved,
    rep 'a' 199 ++ " b".toList, rep 'a' 198 ++ "..b".toList, rep 'a' 199 ++ ".x".toList,
    rep 'a' 200 ++ " ".toList, rep 'a' 200 ++ ".".toList, rep 'a' 200 ++ "..".toList,
    rep 'a' 199 ++ "  b".toList, rep 'a' 190 ++ rep ' ' 20 ++ "b".toList,
    rep 'a' 198 ++ ['😀'], rep 'a' 197 ++ ['😀'], rep 'a' 200 ++ ['あ'],
    rep 'あ' 66 ++ "..x".toList, rep 'あ' 66 ++ "ab".toList, rep 'あ' 66 ++ ". x".toList,
    rep 'あ' 65 ++ "a.b".toList, rep 'あ' 66 ++ ['　', 'x'],
    "NUL".toList ++ rep '.' 198 ++ "x".toList, "COM1".toList ++ rep ' ' 198 ++ "x".toList,
    "con".toList ++ rep '.' 197 ++ "x".toList, "LPT1".toList ++ rep '.' 196 ++ "x".toList,
    rep '.' 201, rep ' ' 201, rep '.' 100 ++ "a".toList ++ rep '.' 150,
    rep '/' 201, rep 'a' 100 ++ ['\x00'] ++ rep 'a' 101, rep '\x01' 300,
    rep '😀' 49 ++ rep 'a' 4, rep '😀' 50 ++ "a".toList ]

/--
(e) 直した性質（冪等・予約名の確認は切り詰めの後）が効く入力: 3 個以上続く空白、末尾の `.` と Unicode の空白、
切り詰めの後に予約名になるもの、先頭の空白と予約名
-/
def sanFixed : List Str :=
  [ "a   b", "a     b", "   a   b   ", "a \u3000  b", "a  .  ", "a\u3000.", "a.\u3000", "a\u00A0.",
    "a .\u00A0 .", "a\u2003\u3000..", "a\u3000\u3000", "a\u0085.", "CON\u3000.", "CON.\u00A0",
    "nul \u3000. ", "\u3000 CON", " \t CON. ", "\u00A0nul", "\u3000\u3000aux\u3000", " . CON",
    "\u3000CON\u3000", "  com1  .  ", "_CON", "__CON", "C  O   N" ].map String.toList ++
  [ "PRN".toList ++ (List.replicate 99 ". ".toList).flatten ++ "x".toList,
    "Con".toList ++ rep '\u00A0' 99 ++ "x".toList,
    "aux".toList ++ rep '\u3000' 66 ++ "x".toList,
    "com1".toList ++ rep ' ' 300 ++ rep '.' 197 ++ "x".toList,
    "  CON".toList ++ rep '.' 197 ++ "x".toList,
    "\u3000CON".toList ++ rep '.' 197 ++ "x".toList,
    "LPT9".toList ++ rep '\u3000' 66 ++ ".".toList,
    "nUl".toList ++ rep '.' 100 ++ rep '\u2003' 33 ++ "x".toList,
    rep 'a' 198 ++ "  b".toList, rep 'a' 198 ++ "   b".toList, "a".toList ++ rep ' ' 400 ++ "b".toList,
    rep 'a' 199 ++ "\u3000.b".toList, rep 'a' 197 ++ " .\u3000x".toList ]

/-- (d) 固定の種の擬似乱数: 長さ 0〜30 の列を `n` 件 -/
def sanitizeRandom (n : Nat) : List Str := Id.run do
  let alpha := sanAlphaExt.toArray
  let mut s := 987654321
  let mut acc := []
  for _ in [0:n] do
    s := lcgNext s
    let len := (lcgOut s 31).toNat
    let mut str : Str := []
    for _ in [0:len] do
      s := lcgNext s
      str := alpha[(lcgOut s alpha.size).toNat]! :: str
    acc := str :: acc
  return acc.reverse

def sanitizeFilenameTable : Table :=
  let inputs : List Str :=
    ((List.range 5).flatMap fun n => allStrs sanAlpha n) ++ sanReserved.map String.toList ++
      sanLong ++ sanFixed ++ sanitizeRandom 2000
  { file := "sanitize_filename.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Paths.sanitize。手で編集しない。",
        "# 列: 入力, 期待する出力（どちらも文字のコードポイントの 16 進をスペース区切りで書く。空文字列は -）" ] ++
      inputs.map sanitizeLine }

def fileTypeName : FileType → String
  | .mp4 => "mp4"
  | .m4a => "m4a"
  | .transcript => "transcript"
  | .chat => "chat"
  | .closedCaption => "cc"
  | .timeline => "timeline"
  | .summary => "summary"
  | .unknown => "unknown"

instance : Inhabited FileType := ⟨.mp4⟩

def allFileTypes : List FileType :=
  [.mp4, .m4a, .transcript, .chat, .closedCaption, .timeline, .summary, .unknown]

def mkItem (startTime topic fileId : String) (ft : FileType) (ext recType : String) : Item :=
  { startTime := startTime.toList, topic := topic.toList, fileId := fileId.toList,
    fileType := ft, fileExtension := ext.toList, recordingType := recType.toList }

/-- 1 ファイル: `start_time|topic|file_id|file_type|file_extension|recording_type` -/
def itemStr (it : Item) : String :=
  "|".intercalate
    [hexStr it.startTime, hexStr it.topic, hexStr it.fileId, fileTypeName it.fileType,
     hexStr it.fileExtension, hexStr it.recordingType]

/-- 1 回の呼び出し: ファイルを `;` でつないだもの（空のリストは `-`）、期待するパスを `,` でつないだもの -/
def uniqueLine (items : List Item) : String :=
  let out := generateUniqueFilePaths items
  tab [if items.isEmpty then "-" else ";".intercalate (items.map itemStr),
       if out.isEmpty then "-" else ",".intercalate (out.map hexStr)]

/-- (a) `exX`、`exY`、`exZ` の全順列と部分リスト -/
def uniqueEx : List (List Item) :=
  let xs := [exX, exY, exZ]
  [[]] ++ xs.map (fun a => [a]) ++
    xs.flatMap (fun a => xs.filterMap fun b => if a == b then none else some [a, b]) ++
    xs.flatMap fun a => xs.flatMap fun b => xs.filterMap fun c =>
      if a == b || b == c || a == c then none else some [a, b, c]

/-- 基本パスが同じになる元の 1 ファイル -/
def baseItem : Item := mkItem "2024-01-01T10:00:00Z" "t" "" .mp4 "mp4" ""

/-- (b) 同じ基本パスになる 2〜4 件（file_id が同じ／先頭 8 文字が同じ／空／記号だけ） -/
def uniqueSameBase : List (List Item) :=
  let withIds (ids : List String) : List Item := ids.map fun i => { baseItem with fileId := i.toList }
  let ids6 := ["aaaaaaaa", "12345678a", "12345678b", "", "!!!", "bbbbbbbb"]
  let ids4 := ["aaaaaaaa", "12345678a", "", "!!!"]
  ((seqs ids6 2) ++ (seqs ids6 3) ++ (seqs ids4 4)).map withIds

/-- (c) 大文字小文字だけが違う topic（ASCII）。file_id は全部同じか、全部違う -/
def uniqueCase : List (List Item) :=
  let topics := ["Meeting", "meeting", "MEETING", "MeEtInG"]
  ((seqs topics 2) ++ (seqs topics 3)).flatMap fun ts =>
    [ ts.map fun t => { baseItem with topic := t.toList, fileId := "id1".toList },
      (ts.zip (List.range ts.length)).map fun (t, i) =>
        { baseItem with topic := t.toList, fileId := s!"id{i}".toList } ]

/-- (d) file_type 8 種 × 拡張子 × recording_type。1 件のものと、同じ基本パスの 2 件のもの -/
def uniqueTypes : List (List Item) :=
  let exts := ["", "MP4", "m.p4", "!!!"]
  let rts := ["", "shared_screen", "a/b"]
  allFileTypes.flatMap fun ft => exts.flatMap fun ex => rts.flatMap fun rt =>
    let it := { baseItem with fileType := ft, fileExtension := ex.toList, recordingType := rt.toList }
    [[it], [{ it with fileId := "id1".toList }, { it with fileId := "id2".toList }]]

/--
(e) start_time の変形。1 件のものと、同じ基本パスの 2 件のもの。
末尾の 3 つは、時刻を `Z`・`+` の手前で切るかどうかで結果が変わるもの（秒がない時刻と、`Z` の後ろに数字が続く時刻）
-/
def uniqueTimes : List (List Item) :=
  ["2024-01-01T10:00:00Z", "2024-01-01 10:00:00Z", "", "2024-01-01T10:00:00+09:00",
   "2024-01-01T1:2", "../..T../..", "2024-01-01T10:30+09:00", "2024-01-01T10+09:00",
   "2024-01-01T10:30Z15:00"].flatMap fun st =>
    let it := { baseItem with startTime := st.toList }
    [[it], [{ it with fileId := "id1".toList }, { it with fileId := "id2".toList }]]

/--
(g) タグを付けた名前が別のファイルの基本パスと重なる組（`exX`・`exY`・`exZ` の一般化）。
ID の先頭 8 文字が同じもの、`dup` になるもの、連番を付けた名前が別のファイルの基本パスと重なるものを含む 6 件から選んだ、
2〜4 件の全順列（同じファイルを 2 回使わない）
-/
def uniqueTagClash : List (List Item) :=
  let mk (id rt : String) : Item := { baseItem with fileId := id.toList, recordingType := rt.toList }
  let xs := [mk "aaaaaaaa" "x", mk "aaaaaaaa9" "x", mk "c1" "x_aaaaaaaa", mk "d1" "x_aaaaaaaa_2",
    mk "!!!" "x", mk "f1" "x_dup"]
  let idx := List.range xs.length
  ((seqs idx 2) ++ (seqs idx 3) ++ (seqs idx 4)).filterMap fun is =>
    if is.Nodup then some (is.map fun i => xs.getD i baseItem) else none

/--
(h) 連番を振る順序が効く組。4 件とも基本パスのキーが同じ（topic は大文字・小文字だけが違う）で、
ID の先頭 8 文字も同じなので、ID を付けた名前がすべて重なり、処理した順に連番が付く。
ステムの順と ID の順が逆になる組（`Meeting` と `…b`、`meeting` と `…a`）を含むので、
並べる順のキーの成分を入れ替えると結果が変わる。4 件から選んだ 2〜4 件の全順列
-/
def uniqueOrder : List (List Item) :=
  let mk (topic id : String) : Item := { baseItem with topic := topic.toList, fileId := id.toList }
  let xs := [mk "Meeting" "12345678a", mk "Meeting" "12345678b", mk "meeting" "12345678a",
    mk "meeting" "12345678b"]
  let idx := List.range xs.length
  ((seqs idx 2) ++ (seqs idx 3) ++ (seqs idx 4)).filterMap fun is =>
    if is.Nodup then some (is.map fun i => xs.getD i baseItem) else none

/-- 乱数で選ぶ -/
def pickOf {α : Type} [Inhabited α] (xs : List α) (s : Nat) : α :=
  xs.toArray[(lcgOut s xs.length).toNat]!

/-- (f) 固定の種の擬似乱数で作る、2〜5 件の組 `n` 回（topic は ASCII と日本語だけ） -/
def uniqueRandom (n : Nat) : List (List Item) := Id.run do
  let starts := ["2024-01-01T10:00:00Z", "2024-01-01T10:00:00Z", "2024-01-02T11:30:00Z",
    "2024-01-01T1:2", "", "2024-01-01", "2024-01-01T10:00:00+09:00", "../..T../.."]
  let topics := ["t", "T", "Meeting", "meeting", "MEETING", "CON", "", "a/b", "a:b", "  x  ",
    "あいう", "会議", "..", String.ofList (List.replicate 210 'a')]
  let ids := ["", "aaaaaaaa", "aaaaaaab", "AAAAAAAA", "12345678z", "12345678y", "!!", "x",
    "a_b_c_d_e"]
  let exts := ["", "mp4", "MP4", "m.p4", "!!!", "vtt"]
  let rts := ["", "shared_screen", "a/b", "x"]
  let fts := [FileType.mp4, .mp4, .m4a, .transcript, .chat, .closedCaption, .timeline, .summary,
    .unknown]
  let mut s := 424242
  let mut acc := []
  for _ in [0:n] do
    s := lcgNext s
    let k := 2 + (lcgOut s 4).toNat
    let mut items : List Item := []
    for _ in [0:k] do
      s := lcgNext s; let st := pickOf starts s
      s := lcgNext s; let tp := pickOf topics s
      s := lcgNext s; let id := pickOf ids s
      s := lcgNext s; let ft := pickOf fts s
      s := lcgNext s; let ex := pickOf exts s
      s := lcgNext s; let rt := pickOf rts s
      items := items ++ [mkItem st tp id ft ex rt]
    acc := items :: acc
  return acc.reverse

def uniqueFilePathsTable : Table :=
  { file := "unique_file_paths.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Paths.generateUniqueFilePaths。手で編集しない。",
        "# 列: ファイルのリスト（`;` 区切り。空のリストは -。1 ファイルは `|` 区切りで start_time, topic, file_id, file_type, file_extension, recording_type。文字列は 16 進のコードポイント列、空は -）, 期待するパスのリスト（`,` 区切り。各パスは 16 進のコードポイント列）" ] ++
      (uniqueEx ++ uniqueSameBase ++ uniqueCase ++ uniqueTypes ++ uniqueTimes ++
        uniqueRandom 500 ++ uniqueTagClash ++ uniqueOrder).map uniqueLine }

end PathTables

/-! ## selection_resolve -/

section SelectionTable

open ZvmSpec.Selection

/-- 会議を作る（UUID と、ファイルの識別子の列） -/
def mkMeeting (uuid : String) (files : List String) : Meeting :=
  { uuid := uuid.toList, files := files.map String.toList }

/-- リストを区切り文字でつなぐ。空のリストは `_` -/
def joinOr (sep : String) (xs : List String) : String :=
  if xs.isEmpty then "_" else sep.intercalate xs

/-- 1 会議: `UUID=識別子,識別子,…`（ファイルがなければ `UUID=`） -/
def meetingStr (m : Meeting) : String :=
  String.ofList m.uuid ++ "=" ++ ",".intercalate (m.files.map String.ofList)

/-- 選択 1 件: 会議全体は `M:UUID`、個別ファイルは `F:UUID=識別子` -/
def selStr : Sel → String
  | .meeting u => "M:" ++ String.ofList u
  | .file u f => "F:" ++ String.ofList u ++ "=" ++ String.ofList f

/-- 1 回の呼び出し: 会議のリスト、選択のリスト、期待する結果（`resolve`）、期待するタスク ID（`taskIds`） -/
def selectionLine (c : List Meeting × List Sel) : String :=
  let r := resolve c.1 c.2
  tab [joinOr ";" (c.1.map meetingStr), joinOr "," (c.2.map selStr),
       joinOr ";" (r.map fun (u, f) => String.ofList u ++ "=" ++ String.ofList f),
       joinOr ";" ((taskIds r).map String.ofList)]

/-- (a) 手で選んだ入力: 直す前の反例の入力、重複と順序、存在しない対象、空の UUID・識別子、`-` を含む UUID と識別子 -/
def selectionFixed : List (List Meeting × List Sel) :=
  let M (u : String) : Sel := .meeting u.toList
  let F (u f : String) : Sel := .file u.toList f.toList
  let plain := [mkMeeting "abc" ["x"], mkMeeting "abd" ["y"]]
  let one := [mkMeeting "m" ["x", "y", "z"]]
  let summaries := [mkMeeting "m" ["auto_summary"], mkMeeting "n" ["auto_summary"]]
  [ -- `Selection.exMeetings`（直す前の反例の入力。UUID に `-` がある）
    (exMeetings, [F "a-b" "c"]), (exMeetings, [M "a-b"]), (exMeetings, [M "a"]),
    (exMeetings, [F "a" "b-c"]), (exMeetings, [F "a" "b"]),
    (exMeetings, [F "a-b" "c", F "a" "b-c"]), (exMeetings, [F "a" "b-c", F "a-b" "c"]),
    (exMeetings, [F "a-b" "c", M "a-b"]), (exMeetings, [M "a-b", F "a-b" "c"]),
    (exMeetings, [M "a", M "a-b"]), (exMeetings, [M "a-b", M "a"]),
    (exMeetings, [F "a-b" "c", F "a-b" "c"]), (exMeetings, [M "a-b", M "a-b", M "a-b"]),
    (exMeetings, [F "a" "b", M "a", F "a" "b-c"]), (exMeetings, [F "a" "b-c", M "a", F "a" "b"]),
    -- 存在しない会議・ファイルを指す選択
    (exMeetings, [F "a-b" "b-c"]), (exMeetings, [F "a" "c"]), (exMeetings, [M "a-"]),
    (exMeetings, [F "a-" "b-c"]), (exMeetings, [F "a-b-c" ""]), (exMeetings, [M "z", F "z" "c"]),
    (exMeetings, [M "z", F "a-b" "c"]),
    (exMeetings, []), ([], [M "a"]), ([], [F "a" "b"]), ([], []),
    -- 対照: UUID に `-` がない
    (plain, [F "abc" "x"]), (plain, [M "abd"]), (plain, [F "abc" "y"]), (plain, [M "ab"]),
    (plain, [M "abd", M "abc"]), (plain, [M "abc", M "abd"]),
    -- 会議全体と個別ファイルの併用、同じ選択の繰り返し（重複除去と順序）
    (one, [F "m" "y", M "m"]), (one, [M "m", F "m" "y"]), (one, [F "m" "z", F "m" "x", F "m" "z"]),
    (one, [F "m" "x", F "m" "z"]), (one, [F "m" "z", F "m" "x"]),
    -- 同じ会議の中に同じ識別子が 2 つ／同じ会議がリストに 2 回
    ([mkMeeting "m" ["x", "x", "y"]], [M "m"]), ([mkMeeting "m" ["x", "x"]], [F "m" "x"]),
    ([mkMeeting "m" ["x"], mkMeeting "m" ["x", "y"]], [M "m"]),
    ([mkMeeting "m" ["x"], mkMeeting "m" ["y"]], [F "m" "y", F "m" "x"]),
    ([mkMeeting "m" ["x", "y"], mkMeeting "n" ["z"], mkMeeting "m" ["x", "y"]], [F "m" "y", M "n"]),
    -- 別の会議に同じ識別子（重複除去のキーは UUID を含む）
    (summaries, [M "m", M "n"]), (summaries, [F "n" "auto_summary", F "m" "auto_summary"]),
    (summaries, [F "n" "auto_summary"]),
    -- 空の UUID、空の識別子、ファイルのない会議
    ([mkMeeting "" ["x"]], [M ""]), ([mkMeeting "" ["x"]], [F "" "x"]),
    ([mkMeeting "" ["x"]], [F "" ""]), ([mkMeeting "" ["x"]], [M "x"]),
    ([mkMeeting "" ["-x", "x"]], [F "" "-x"]), ([mkMeeting "" ["-x", "x"]], [F "-" "x"]),
    ([mkMeeting "" ["x"], mkMeeting "m" ["x"]], [M ""]),
    ([mkMeeting "m" []], [M "m"]), ([mkMeeting "m" []], [F "m" ""]),
    ([mkMeeting "m" ["x"]], [M ""]), ([mkMeeting "m" ["x"]], [M "", M ""]),
    ([mkMeeting "m" ["x"]], [F "m" ""]), ([mkMeeting "m" ["x"]], [F "" "x"]),
    -- 識別子に `-` が含まれる（Zoom のファイル ID は `-` 区切りの形式）
    ([mkMeeting "m" ["a-b", "a"]], [F "m" "a-b"]), ([mkMeeting "m" ["a-b", "a"]], [F "m" "a"]),
    ([mkMeeting "m" ["a-b", "a"]], [F "m-a" "b"]), ([mkMeeting "m" ["-"]], [F "m" "-"]),
    ([mkMeeting "m-" ["x"], mkMeeting "m" ["-x"]], [F "m-" "x"]),
    ([mkMeeting "m-" ["x"], mkMeeting "m" ["-x"]], [F "m" "-x"]),
    ([mkMeeting "m-" ["x"], mkMeeting "m" ["-x"]], [M "m"]),
    ([mkMeeting "m-" ["x"], mkMeeting "m" ["-x"]], [M "m-"]) ]

/-- (b) 固定の種の擬似乱数: 会議 1〜3 件（各 0〜3 ファイル）と選択 1〜4 件を `n` 回。
選択は、その回の会議の全体・ファイル、その回の会議の UUID と別の識別子（空を含む）、別の UUID の全体・ファイルを混ぜる -/
def selectionRandom (n : Nat) : List (List Meeting × List Sel) := Id.run do
  let uuids := ["a", "a-b", "b", "ab", "a-", "-a", "a-b-c", ""].map String.toList
  let fids := ["b", "c", "b-c", "-", "-b", "c-", "a", "x"].map String.toList
  let selFids := fids ++ [[]]
  let mut s := 13579
  let mut acc := []
  for _ in [0:n] do
    s := lcgNext s
    let mcount := 1 + (lcgOut s 3).toNat
    let mut ms : List Meeting := []
    for _ in [0:mcount] do
      s := lcgNext s
      let u := pickOf uuids s
      s := lcgNext s
      let fcount := (lcgOut s 4).toNat
      let mut fs : List (List Char) := []
      for _ in [0:fcount] do
        s := lcgNext s
        fs := fs ++ [pickOf fids s]
      ms := ms ++ [{ uuid := u, files := fs }]
    s := lcgNext s
    let scount := 1 + (lcgOut s 4).toNat
    let mut sels : List Sel := []
    for _ in [0:scount] do
      s := lcgNext s
      let kind := (lcgOut s 6).toNat
      s := lcgNext s
      let m := pickOf ms s
      s := lcgNext s
      let f := pickOf (if m.files.isEmpty then fids else m.files) s
      s := lcgNext s
      let u := pickOf uuids s
      s := lcgNext s
      let g := pickOf selFids s
      let sel : Sel :=
        if kind == 0 then .meeting m.uuid
        else if kind == 1 || kind == 2 then .file m.uuid f
        else if kind == 3 then .file m.uuid g
        else if kind == 4 then .meeting u
        else .file u g
      sels := sels ++ [sel]
    acc := (ms, sels) :: acc
  return acc.reverse

def selectionResolveTable : Table :=
  { file := "selection_resolve.tsv"
    lines :=
      [ "# 生成元: formal/Vectors.lean（`lake exe vectors`）。モデル: ZvmSpec.Selection.resolve、ZvmSpec.Selection.taskIds。手で編集しない。",
        "# 列: 会議のリスト（`;` 区切り。空のリストは _。1 会議は `UUID=識別子,識別子,…`）, 選択のリスト（`,` 区切り。空のリストは _。会議全体は `M:UUID`、個別ファイルは `F:UUID=識別子`）, 期待する結果（`;` 区切りの `UUID=識別子`。空なら _）, 期待するタスク ID（期待する結果の順。`;` 区切り。空なら _）" ] ++
      (selectionFixed ++ selectionRandom 3000).map selectionLine }

end SelectionTable

/-! ## 書き出し -/

/-- 領域ごとの表の一覧。他の領域の表はここに足す -/
def tables : List Table :=
  [fitRectTable, retryBackoffTable, controlOpsTable, monthlyChunksTable, overallFractionTable,
   downloadViewTable, authTimeTable, appTraceTable, sanitizeFilenameTable,
   uniqueFilePathsTable, selectionResolveTable]

def main : IO Unit := do
  -- 表の作り方の誤り（起こり得ない出来事を含む歩行）があれば、書き出さずに失敗する
  for (events, i) in ZvmSpec.AppTrace.walks.zipIdx do
    unless ZvmSpec.AppTrace.walkValid events do
      throw <| IO.userError s!"app_trace: 歩行 {i} に、起こり得ない出来事が含まれています"
  IO.FS.createDirAll "vectors"
  for t in tables do
    IO.FS.writeFile s!"vectors/{t.file}" ("\n".intercalate t.lines ++ "\n")
    IO.println s!"wrote vectors/{t.file} ({t.lines.length} lines)"
