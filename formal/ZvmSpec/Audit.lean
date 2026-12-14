/-
公理の監査

`ZvmSpec` のモジュールで宣言されたすべての定数（定義・定理・自動生成された補助の定数・private なもの）について、
依存している公理が Lean の標準の 3 つ（`propext`、`Classical.choice`、`Quot.sound`）だけであることを確かめる。
1 つでも外れていれば、このファイルのビルドが失敗する。

確かめられること:
- 証明が未完成のまま残っていない（穴の開いた証明は、標準の 3 つ以外の公理への依存として現れる）
- コンパイラの計算結果を信頼する証明を使っていない（同じく、別の公理への依存として現れる）
- 独自の公理を足していない

確かめられないこと:
- 定理の「文」が意図どおりか（仮定が強すぎて何も言っていない定理や、対象の取り違え）。これは README の対応表と、Rust との照合テストで補う。
- 表を書き出す `Vectors.lean`（証明を含まないので対象にしていない）。
- 公理への依存として現れない抜け道。実行ファイルの計算だけを別の実装に差し替える属性と、カーネルによる検査を省くオプションは、
  ここでは見つからない。CI の「Forbidden words」のステップが、ソースの文字列で調べる
  （語の一覧は README の「公理の監査」。そのステップはコメントの中の語にも反応するので、ここには語そのものを書かない）。

このファイルは、ルート（`ZvmSpec.lean`）からは import しない（ルートを import する側なので循環する）。
`lakefile.toml` の `globs` で、`lake build` の対象に入れている。
-/

import Lean
import ZvmSpec

open Lean Elab Command

namespace ZvmSpec.Audit

/-- 依存してよい公理（Lean の標準の 3 つ） -/
def allowedAxioms : List Name := [``propext, ``Classical.choice, ``Quot.sound]

/-- 監査の対象にするモジュールか（`ZvmSpec` と、その下のモジュール。このファイル自身は import されないので含まれない） -/
def isTargetModule (m : Name) : Bool := (`ZvmSpec).isPrefixOf m

/--
`ZvmSpec` のモジュールの定数すべてについて、依存する公理を調べる。
あわせて、このファイルと同じフォルダにある `.lean` ファイルが、すべてルートから import されていることを確かめる
（import し忘れたモジュールが、監査されないまま残るのを防ぐ）。
-/
elab "#zvm_audit_axioms" : command => do
  let env ← getEnv
  let modNames := env.header.moduleNames
  -- 対象の定数を、宣言されたモジュールで選ぶ（名前空間では選ばない。private な定数の名前は `_private` で始まる）
  let mut targets : Array (Name × Bool) := #[]
  for (name, info) in env.constants.map₁ do
    if let some idx := env.getModuleIdxFor? name then
      if isTargetModule modNames[idx.toNat]! then
        targets := targets.push (name, info matches .thmInfo _)
  let mut used : NameSet := {}
  let mut bad : Array (Name × List Name) := #[]
  for (name, _) in targets do
    let axioms ← collectAxioms name
    used := axioms.foldl (init := used) fun acc a => acc.insert a
    let extra := axioms.toList.filter fun a => !allowedAxioms.contains a
    unless extra.isEmpty do
      bad := bad.push (name, extra)
  -- フォルダにあるモジュールが、すべて読み込まれているか
  let loaded := modNames.filter isTargetModule
  let dir := (System.FilePath.mk (← getFileName)).parent.getD "."
  let mut missing : Array String := #[]
  for entry in ← dir.readDir do
    if entry.path.extension == some "lean" then
      let stem := entry.path.fileStem.getD ""
      let modName := Name.mkStr `ZvmSpec stem
      if modName != `ZvmSpec.Audit && !loaded.contains modName then
        missing := missing.push entry.fileName
  unless missing.isEmpty do
    throwError "監査の対象に入っていないファイルがあります（ZvmSpec.lean から import してください）: {missing.toList}"
  unless bad.isEmpty do
    let shown := bad.toList.take 30 |>.map fun (n, ax) => s!"  {n}: {ax}"
    throwError "標準の 3 つ以外の公理に依存する定数が {bad.size} 個あります:\n{"\n".intercalate shown}"
  -- 素通りしていないこと（対象が空のまま「問題なし」にならない）
  let theorems := (targets.filter (·.2)).size
  if loaded.size < 12 || theorems < 300 then
    throwError "監査の対象が少なすぎます: モジュール {loaded.size} 個、定理 {theorems} 個"
  let usedSorted := used.toArray.qsort Name.lt
  logInfo m!"公理の監査: モジュール {loaded.size} 個、定数 {targets.size} 個（うち定理 {theorems} 個）。依存している公理: {usedSorted.toList}"

#zvm_audit_axioms

end ZvmSpec.Audit
