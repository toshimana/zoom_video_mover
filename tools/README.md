# 開発ツール

## フォルダ構成

### plantuml/
PlantUML図を生成するための作業ディレクトリ。

- `package.json` / `package-lock.json` - Node.js依存関係設定（内容は `@anthropic-ai/claude-code` のみで、PlantUMLとは無関係）
- `plantuml.jar` - **Gitでは管理していません**。使う場合は [PlantUML公式サイト](https://plantuml.com/ja/download) から別途ダウンロードして、このフォルダに置いてください（`.gitignore` で除外済み）
- `node_modules/` - `npm install` で生成されるもの（Git管理外）

リポジトリには `.puml` ソースが存在しないため、図の生成コマンドは用意していません。
PlantUML図が必要な場合は、任意の `.puml` ファイルを用意して次のように実行します。

```bash
cd tools/plantuml
java -jar plantuml.jar <path/to/diagram.puml>
```

### notify_completion.ps1
Claude Code の作業完了をトースト通知するPowerShellスクリプト。

```powershell
powershell -File tools/notify_completion.ps1 -Title "Claude Code" -Message "作業が完了しました"
```

### workspace/（Git管理外）
手元で自由に使うための作業用フォルダ。`.gitignore` で除外しているため、
ファイルはコミットされません。リポジトリのテストは `tests/` と `src/` 内の `#[cfg(test)]` にあります。
