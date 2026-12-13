# 🚀 クイックスタートガイド - Zoom Video Mover

このガイドでは、30分以内に開発環境をセットアップし、最初のビルドを実行できます。

## 📋 前提条件

- **Rust**: 1.100以上（[rustup.rs](https://rustup.rs/)からインストール。`Cargo.toml` の `rust-version`。使用する版は `rust-toolchain.toml` で 1.100.1 に固定）
- **Git**: 最新版
- **エディタ**: VSCode推奨（rust-analyzer拡張機能付き）

## 🎯 5分で開発開始

### 1. リポジトリをクローン
```bash
git clone <repository-url>
cd zoom_video_mover
```

### 2. 依存関係をインストール
```bash
cargo build
```

### 3. アプリケーションを実行
```bash
cargo run
```

起動後、「設定」タブにClient IDとClient Secretを入力して「設定を保存」すると、設定ファイルが `%APPDATA%\ZoomVideoMover\config.toml` に作成されます（アプリのフォルダではありません）。

## ⚙️ Zoom OAuth設定（必須）

### 1. Zoom App Marketplaceでアプリ作成
1. [Zoom App Marketplace](https://marketplace.zoom.us/)にアクセス
2. "Develop" → "Build App" → "OAuth"を選択
3. 以下のスコープを追加：
   - `recording:read`
   - `user:read`
   - `meeting:read`（AI要約使用時）

4. Redirect URL に `http://localhost:8080/callback` を設定（完全一致が必要）

### 2. アプリに認証情報を入力
1. 「設定」タブで Client ID と Client Secret を入力し「設定を保存」（Client Secretは暗号化されて保存されます）
2. 「認証」タブで「認証開始」→「ブラウザで開く」でZoomにログイン・承認
3. 承認後に移動する `http://localhost:8080/callback?code=...` のURL全体（または `code` の値のみ）を貼り付けて「認証完了」
4. 次回以降は、起動後に「設定を読込」を押すと保存済みのサインイン状態が復元されます（トークンは自動更新されます）

設定・鍵・トークンの保存場所とリセット方法は [README.md](README.md) の「設定・鍵・トークンの保存場所」を参照してください。旧バージョンの `./config.toml` は初回の読込時に新しい場所へコピーされ、コピー元は削除されません（移行後は手動で削除できます）。

## 🔧 必須コマンド チートシート

| コマンド | 説明 | 使用タイミング |
|---------|------|--------------|
| `cargo run` | アプリケーション実行 | 開発・デバッグ時 |
| `cargo build --release` | リリースビルド | 配布用バイナリ作成時 |
| `cargo test --all-features` | 全テスト実行（GUI含む） | コミット前 |
| `cargo test --test gui_tests --features test-support` | GUIテストのみ | GUI変更時 |
| `cargo fmt` | コードフォーマット | コード変更後 |
| `cargo clippy --all-targets --all-features -- -D warnings` | 静的解析 | コミット前 |
| `cargo check` | 型チェック | コンパイルエラー確認時 |

## 🐛 よくあるエラーと対処法

### Windows環境

**エラー**: `error: linker 'link.exe' not found`
```bash
# 解決方法: Visual Studio Build Toolsをインストール
# https://visualstudio.microsoft.com/downloads/#build-tools-for-visual-studio-2022
```

**エラー**: 日本語文字化け
- 対処は [README.md](README.md) のトラブルシューティング（日本語の文字化け）を参照してください

### Mac/Linux環境

Windows以外は動作未検証です（暗号化キーが永続化されないなどの制限があります）。TLSは rustls を使うためOpenSSLは不要です。

### 共通

**エラー**: `cargo test`で大量のテストケース
```bash
# 解決方法: テストケース数を制限
PROPTEST_CASES=10 cargo test
```

**エラー**: OAuth認証失敗
- 「設定」タブのClient ID/Client Secretを確認
- 貼り付けたコードやURLが最新のものか確認（認証コードは一度しか使えず、「認証開始」ごとに作り直されます）
- Zoom App Marketplaceでredirect_uriが一致しているか確認
- クライアントID/シークレットが正しいか確認

## 📚 詳細ドキュメント

### 必須（初日に読む）
- 🔴 **[development_checklist.md](docs/policies/development_checklist.md)** - 開発フローチェックリスト
- 🔴 **[git_workflow.md](docs/policies/git_workflow.md)** - Gitワークフロー
- 🔴 **[rust_development.md](docs/policies/rust_development.md)** - Rust開発ガイド・コーディング規約

### 機能開発時
- 🟡 **[rust_development.md](docs/policies/rust_development.md)** - Rust開発環境詳細
- 🟡 **[testing_strategy.md](docs/policies/testing_strategy.md)** - テスト戦略

### 必要に応じて参照
- 🟢 **[CLAUDE.md](CLAUDE.md)** - プロジェクト全体の構成
- 🟢 **[docs/policies/](docs/policies/)** - 各種ポリシー文書
- 🟢 **[README.md](README.md)** - 詳細なトラブルシューティング

## 💡 開発のヒント

### デバッグモード
```bash
# 詳細ログを出力
RUST_LOG=debug cargo run

# 特定モジュールのみデバッグ
RUST_LOG=zoom_video_mover_lib::gui=debug cargo run
```

### 高速ビルド
```bash
# インクリメンタルビルドを有効化
export CARGO_INCREMENTAL=1

# 並列ビルド数を指定
cargo build -j 4
```

### テスト高速化
```bash
# 単体テストのみ実行
cargo test --lib

# 特定テストのみ実行
cargo test test_generate_file_path
```

## 🆘 ヘルプ・サポート

### 問題が解決しない場合

1. **[README.md](README.md)** のトラブルシューティングセクションを確認
2. `RUST_LOG=trace cargo run` で詳細ログを確認
3. エラーメッセージでGitHubのIssuesを検索
4. それでも解決しない場合は新規Issueを作成

## ✅ 次のステップ

開発環境のセットアップが完了したら：

1. **[development_checklist.md](docs/policies/development_checklist.md)** で開発フローを確認
2. 簡単な機能追加やバグ修正から始める
3. PRを作成して他の開発者からフィードバックを得る

---
**最終更新**: 2026-12-13  
**所要時間**: 約30分（Zoom OAuth設定含む）