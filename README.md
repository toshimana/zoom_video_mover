# Zoom Cloud Recording Downloader

ZoomクラウドレコーディングをローカルにダウンロードするRust GUIアプリケーション

## ドキュメント構成

### `docs/policies/` - 開発ポリシー（5ファイル）
- **rust_development.md** - Rust開発ガイド・コーディング規約
- **testing_strategy.md** - テスト戦略（Property-basedテスト）
- **git_workflow.md** - Gitワークフロー・コミット規則
- **human_judgment_guidelines.md** - 人の判断ガイドライン
- **development_checklist.md** - 開発チェックリスト

### `docs/user_manual.md` - GUI操作マニュアル
- [user_manual.md](docs/user_manual.md) - 画面ごとの操作手順・設定・トラブルシューティング

### `docs/testing/` - テスト観点図
- **test_viewpoint_diagram.md** - テスト観点図の説明（`.dot` / `.svg` が図の本体）

### `docs/requirements/` - 要件定義（RDRA手法、13ファイル）
- **phase0〜phase6** - RDRA Phase別要件（各1ファイルに統合）
- **system_requirements.md** - システム要件
- **project_features_detailed.md** - 機能仕様詳細
- **rdra_analysis_models.md** - RDRA分析モデル
- **rdra_sheets.md** - RDRAシート集
- **traceability_matrix.md** - トレーサビリティマトリックス
- **change_management.md** - 変更管理

## 必要なソフトウェア

### Windows 11
1. **Rust** - https://rustup.rs/ からインストール（Rust 1.100 以上が必要。`Cargo.toml` の `rust-version = "1.100"`。使用する版は `rust-toolchain.toml` で 1.100.1 に固定）
2. **Visual Studio Build Tools** - C++ build toolsが必要
   - Visual Studio Installer から "C++ によるデスクトップ開発" をインストール
   - または Visual Studio Community をインストール
3. **Windows SDK** (通常Visual Studio Build Toolsに含まれる)

## セットアップ

### 1. Zoom OAuth アプリを作成

**重要: 正しい手順で作成してください**

1. **Zoom Marketplace にアクセス**
   - https://marketplace.zoom.us/develop/create

2. **アプリタイプを選択**
   - "OAuth" を選択（Server-to-Server OAuthではない）

3. **基本情報を入力**
   - App Name: 任意の名前（例: "Recording Downloader"）
   - Choose App Type: **User-managed app** を選択
   - Would you like to publish this app?: **No** を選択

4. **OAuth情報を設定**
   - Redirect URL: `http://localhost:8080/callback`
   - Allow users to install: チェックを入れる

5. **Scopes (権限) を追加**
   - `recording:read` スコープを追加
   - `user:read` スコープを追加（必須）
   - `meeting:read` スコープを追加（AI要約機能用）

6. **認証情報を取得**
   - **App Credentials** セクションから:
     - Client ID をコピー
     - Client Secret をコピー

**注意事項:**
- Client IDは通常、英数字とハイフンの組み合わせです
- Server-to-Server OAuthアプリではなく、通常のOAuthアプリを作成してください
- アプリが "Development" ステータスであることを確認してください

### 2. 設定ファイルの作成
「設定」タブでClient IDとClient Secretを入力し「設定を保存」を押すと、設定ファイルが作成されます。設定ファイルがない状態で「設定を読込」を押すと、サンプルが作成されます。保存先は `%APPDATA%\ZoomVideoMover\config.toml` です（詳細は「設定・鍵・トークンの保存場所」）。

```toml
client_id = "あなたのZoom Client ID"
client_secret_encrypted = "（保存時に自動で書き込まれる暗号化済みの値）"
redirect_uri = "http://localhost:8080/callback"
```

Client Secretは暗号化されて保存されるため、ファイルを直接編集して秘密情報を書く必要はありません。

## 使用方法

### Windows PowerShellでの実行
```powershell
# プロジェクトディレクトリに移動
cd path\to\zoom_video_mover

# 初回ビルド・実行
cargo run

# 2回目以降
cargo run --release
```

### Windows コマンドプロンプトでの実行
```cmd
rem プロジェクトディレクトリに移動
cd path\to\zoom_video_mover

rem 初回ビルド・実行
cargo run

rem 2回目以降
cargo run --release
```

## 実行手順

1. `cargo run --release` でGUIアプリケーションを起動
2. 「設定」タブでClient ID・Client Secretを入力して「設定を保存」（保存済みの場合は「設定を読込」。読込時に保存済みのサインイン状態も復元されます）
3. 「認証」タブで「認証開始」を押し、「ブラウザで開く」でZoomにログイン・承認
4. 承認後、ブラウザは `http://localhost:8080/callback?code=...` に移動します（ページは表示されなくて構いません）。認証コード、またはアドレスバーのURL全体をGUIに貼り付けて「認証完了」（PKCEとstateを検証します）
5. 「録画リスト」タブで日付範囲を指定して録画を検索
6. ダウンロードしたい録画を選択し「ダウンロード」をクリック
7. 進捗バーでダウンロード状況を確認。「一時停止」「再開」「キャンセル」が使えます

詳細な操作手順は [GUI操作マニュアル](docs/user_manual.md) をご覧ください。

## 開発者向けコマンド

```powershell
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

- `--all-features` は `test-support` フィーチャ（GUIテスト用）を有効にするために必要です
- 依存クレートを更新するときは `cargo update` を使用してください（`Cargo.toml` の `resolver = "3"` により、`rust-version` でビルドできる版が選ばれます）。更新後の確認手順は [Rust開発ガイド](docs/policies/rust_development.md) を参照してください

## Windows固有の機能

- **日本語文字化け対策**: Windows環境での日本語表示問題を自動解決
  - コンソール出力をUTF-8エンコーディングに自動設定
  - 日本語メッセージが正しく表示されます
- **ブラウザ起動**: 「認証」タブの「ブラウザで開く」ボタンでデフォルトブラウザが開きます
- **Windowsパス対応**: ファイル名にWindows で使用できない文字が含まれる場合は自動で置換
- **ダウンロードフォルダ**: デフォルトでユーザーのダウンロードフォルダ内にZoomRecordingsフォルダを作成
- **暗号化キーの保護**: Windows DPAPIで暗号化キーを保護（詳細は「設定・鍵・トークンの保存場所」）

### GUIアプリケーション

```powershell
# GUIアプリケーションを起動
cargo run --release
```

**詳細な操作手順は [GUI操作マニュアル](docs/user_manual.md) をご覧ください。**

**GUI版の機能:**
- 直感的なユーザーインターフェース
- ダウンロード進捗表示（全体の進捗バーと、現在のファイルの進捗バー）
- ダウンロードの一時停止・再開・キャンセル
- 設定ファイルのサンプル自動生成（存在しない場合）と、設定画面からの保存・読込
- 日付範囲の指定による録画検索
- 日本語表示: 埋め込みフォント（Noto Sans JP）を使用

## トラブルシューティング

### 日本語の文字化け
**✅ 修正済み**: Windows環境での日本語文字化けは自動的に解決されるようになりました。

**修正内容:**
- Windows API (`SetConsoleOutputCP`, `SetConsoleCP`) を使用してUTF-8エンコーディングを自動設定
- 適切なエラーハンドリングを実装してすべてのWindows環境で動作
- 出力バッファリング問題も解決

それでも文字化けが発生する場合は以下を試してください：

**PowerShellの場合:**
```powershell
# UTF-8エンコーディングを設定
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
cargo run --release
```

**コマンドプロンプトの場合:**
```cmd
# UTF-8コードページを設定
chcp 65001
cargo run --release
```

### GUIアプリケーションでの日本語表示問題
GUIの日本語表示には、アプリに埋め込まれた日本語フォント（Noto Sans JP、`assets/fonts/NotoSansJP-Regular.ttf`、ライセンスは `assets/fonts/OFL.txt`）を使用します。システムフォントには依存しません。

- 日本語が表示されない場合は、`assets/fonts/NotoSansJP-Regular.ttf` が存在するか確認し、`cargo clean` の後にビルドし直してください（フォントはビルド時に実行ファイルへ埋め込まれます）

### エラー: "linker 'link.exe' not found"
Visual Studio Build Tools がインストールされていません。上記の必要なソフトウェアをインストールしてください。

### エラー: "failed to run custom build command for 'openssl-sys'"
このプロジェクトはrustls-tlsを使用しているため、OpenSSLは不要です。それでもエラーが発生する場合:
```powershell
# 依存関係をクリーンアップ
cargo clean
cargo build --release
```

### エラー: Rustのバージョンが古い
このプロジェクトは Rust 1.100 以上が必要です（`Cargo.toml` の `rust-version`）。使用する版は `rust-toolchain.toml` で 1.100.1 に固定しています。エラーが出る場合は、プロジェクトディレクトリで次を実行してください。
```powershell
# rustup 本体を更新し、rust-toolchain.toml が指定する版を導入
rustup update
rustup toolchain install
cargo build --release
```

### エラー: "'client_id' は、内部コマンドまたは外部コマンド..."
このエラーはWindowsのコマンドライン解析の問題です：

**原因**: OAuth URLに含まれる `&` 文字がWindowsコマンドで別々のコマンドとして解釈される

**対処法**: 
1. 「認証」タブの「ブラウザで開く」はURLをOSに直接渡して開きます。それでも開かない場合は、表示されたURLをコピー（「コピー」ボタン）してブラウザのアドレスバーに貼り付けてください
2. 手動でコマンドを実行してURLを開く場合は、URL全体を `"` で囲んでください

### AI要約のダウンロードが失敗する
AI要約のダウンロードが失敗する場合は、以下を確認してください：

#### 1. 必要な権限の確認
Zoom Marketplace でアプリの設定を確認し、以下のスコープが **すべて** 追加されていることを確認：
- `recording:read` ✓
- `user:read` ✓ 
- `meeting:read` ✓ **（AI要約用に必須）**

#### 2. Zoom AI Companionの有効化
- ミーティングでZoom AI Companionが有効になっている必要があります
- AI Companionが有効でないミーティングには要約は生成されません
- Zoom プロ/ビジネス/エンタープライズアカウントが必要です

#### 3. ミーティングの要件
- ミーティング時間が一定時間以上必要（通常10分以上）
- 参加者が複数人いる必要がある場合があります
- ミーティング終了から要約生成まで時間がかかる場合があります

#### 4. エラーメッセージの確認
アプリケーション実行時に表示されるエラーメッセージを確認：
- `401 (Unauthorized)` → アクセストークンの問題
- `403 (Forbidden)` → 権限不足（上記スコープを確認）
- `404 (Not found)` → 要約が存在しない（正常）
- `429 (Rate limit)` → API制限、時間をおいて再試行

### エラー: "申し訳ございません。リクエストを完了できませんでした。(4,700)"
このエラーはZoom OAuth設定の問題です。以下を順番に確認してください:

#### 1. Zoom Marketplace でのアプリ設定を確認

**App Type の確認:**
- アプリタイプが "OAuth" であることを確認
- "Server-to-Server OAuth" ではないことを確認

**App Information:**
- "Would you like to publish this app on Zoom Marketplace?" → **No** を選択
- "Choose your app type" → **User-managed app** を選択

**OAuth Information:**
- Redirect URL: `http://localhost:8080/callback` （完全一致必須）
- OAuth Allowlist: 空欄でOK

**Scopes:**
- `recording:read` を追加
- `user:read` を追加（**必須**）
- `meeting:read` を追加（AI要約を取得する場合）

#### 2. App Status を Activated にする方法

**重要**: アプリを使用するには必ずActivatedステータスにする必要があります。

**手順:**
1. **Zoom Marketplace** (https://marketplace.zoom.us/develop/create) にアクセス
2. 作成したOAuthアプリをクリック
3. **左サイドバー** の "App Credentials" をクリック
4. **"Activation" セクション** を確認:
   - Status が "Development" と表示されている場合
   - **"Activate your app"** ボタンまたは **"Activate"** ボタンをクリック
5. 確認ダイアログが表示されたら **"Activate"** をクリック
6. Status が **"Activated"** に変わることを確認

**注意事項:**
- アプリがActivatedステータスでないと OAuth認証が失敗します
- Development ステータスでも一部テストは可能ですが、本格的な使用にはActivation が必要
- 一度Activatedにすると、一部設定変更時に再Activationが必要な場合があります

**トラブルシューティング:**
- "Activate" ボタンが見つからない場合:
  1. App Information の設定が完了していることを確認
  2. 必要なScopes (`recording:read`, `user:read`, `meeting:read`) が追加されていることを確認
  3. Redirect URL が正しく設定されていることを確認

#### 3. Client ID/Secret の確認
- 設定画面のClient IDが正しいかチェック
- スペースや改行文字が含まれていないか確認
- Client Secret も正確にコピーされているか確認

#### 4. 一般的な解決方法
1. Zoom Marketplace でアプリを一度削除
2. 上記の設定で新しいOAuthアプリを作成
3. 新しいClient ID/Secretを設定画面に入力して保存
4. プログラムを再実行

### ダウンロードが失敗する
- インターネット接続を確認
- Zoom APIの制限（API rate limit）に達している可能性があります。しばらく待ってから再試行
- 1回の失敗では中止せず、最大3回まで自動で再試行します。それでも失敗した場合はログ画面のエラー内容を確認してください
- アクセストークンは期限前に自動更新されます。「Access token expired and could not be refreshed」と表示された場合や、更新トークンが無効になった場合は、「認証」タブの「Reset Authentication」を押して再認証してください

## 設定・鍵・トークンの保存場所

設定ファイル・暗号化キー・認証トークンは、ユーザーごとの設定フォルダ内の `ZoomVideoMover` フォルダに保存されます（アプリのフォルダやカレントディレクトリではありません）。

| ファイル | 場所（Windows） | 内容 |
|---------|----------------|------|
| `config.toml` | `%APPDATA%\ZoomVideoMover\config.toml` | Client ID、Redirect URI、暗号化済みClient Secret（`client_secret_encrypted`） |
| `encryption.key` | `%APPDATA%\ZoomVideoMover\encryption.key` | 暗号化キー（Windows DPAPIで保護） |
| `auth_token.encrypted` | `%APPDATA%\ZoomVideoMover\auth_token.encrypted` | 暗号化済みのアクセストークン・更新トークン |

- Client Secret は `client_secret_encrypted` として AES-256-GCM で暗号化して保存されます。`config.toml` に平文の `client_secret` を手書きした場合も読み込め、次回の読み込み時に暗号化形式へ書き換えられます。
- 認証トークンは暗号化して保存され、アプリを再起動しても（設定の読込後に）サインイン状態が復元されます。
- Windows以外の環境では暗号化キーが保存されないため、再起動のたびにClient Secretの再入力と再認証が必要です（Windows以外は動作未検証です）。
- 旧バージョンが使っていたカレントディレクトリの `./config.toml` は、新しい場所に設定がない場合に初回の読込時に新しい場所へコピーされます。コピー元は削除されず、**平文のClient Secretが残ったまま**になるため、移行を確認したら手動で削除して構いません。

### リセット方法
- **認証だけやり直す**: 「認証」タブの「Reset Authentication」を押す（`auth_token.encrypted` が削除されます）
- **設定を完全に初期化する**: アプリを終了し、`%APPDATA%\ZoomVideoMover` フォルダを削除する（次回起動時に設定ファイルのサンプルが再作成されます。Client Secretを入力し直してください）
- Client Secretを復号できない（`encryption.key` を削除した、別ユーザーでコピーした等）場合は、Client Secretを再入力して「設定を保存」してください

## ファイル形式

ダウンロードされるファイル（Zoomが返す録画ファイルの種別に応じて）:
- **MP4形式の動画ファイル** - メインの録画動画
- **M4A形式の音声ファイル** - 音声のみの録画
- **TXT形式のチャットファイル** - ミーティング中のチャット履歴
- **VTT形式のトランスクリプトファイル** - 自動生成された会話の文字起こし
- **VTT形式のクローズドキャプション（CC）** - アクセシビリティ用字幕
- **タイムライン（TIMELINE）ファイル**
- **AI Companion要約ファイル (JSON形式)** - Zoom AI Companionが生成した会議要約

**AI Companion要約**: 
- Zoom AI Companionが有効なミーティングでは、Meeting Summary API から要約を取得し、JSON形式で保存します
- 要約JSONには、タイトル・概要（`summary_overview`）・詳細セクション（`summary_details`）・次のアクション（`next_steps`）・本文（`summary_content`）などが含まれます（Zoomが返した内容のまま保存されます）

ファイル名形式: 
- 録画ファイル: `YYYY-MM-DD/YYYY-MM-DD_HH-MM_<会議トピック>_<ファイル種別>[_<録画タイプ>][_<ID先頭8文字>].<拡張子>`
  - 保存先フォルダ直下に日付フォルダ（`YYYY-MM-DD`）が作られます
  - `<録画タイプ>` は Zoom が返す `recording_type`（例: `shared_screen_with_speaker_view`）で、空の場合は省略されます
  - `_<ID先頭8文字>` は、同じ会議・同じ種別・同じ録画タイプのファイルが複数あり名前が衝突する場合にだけ付きます
  - 会議トピックに含まれるWindowsで使えない文字（`\ / : * ? " < > |`）は `_` に置換されます
- AI要約ファイル: 録画ファイルと同じ命名規則で、種別が `summary`、拡張子が `json` になります

例:
- `2026-12-01/2026-12-01_10-00_週次定例_mp4_shared_screen_with_speaker_view.mp4` (画面共有の動画)
- `2026-12-01/2026-12-01_10-00_週次定例_m4a_audio_only.m4a` (音声のみ)
- `2026-12-01/2026-12-01_10-00_週次定例_chat_chat_file.txt` (チャット履歴)
- `2026-12-01/2026-12-01_10-00_週次定例_transcript_audio_transcript.vtt` (音声文字起こし)
- `2026-12-01/2026-12-01_10-00_週次定例_summary.json` (AI Companion要約)

ダウンロード時の動作:
- ファイルは一時ファイル（`.part`）に書き込み、完了後に最終名へリネームします
- 同名で期待サイズと一致するファイルが既にある場合は、再ダウンロードせずスキップします
- 失敗時は指数バックオフ（2秒、4秒、8秒…、最大60秒）で再試行します（最大3回試行）。401/403/404などの再試行しても直らないエラーは再試行しません
- 同時ダウンロード数は3固定です（設定項目はありません）
- ダウンロード画面の「一時停止」「再開」「キャンセル」が使えます。キャンセルすると未完了の `.part` ファイルは削除されます

## ライセンス

このプロジェクトは [MIT License](LICENSE) で提供します。

次のものは MIT License の対象外で、それぞれの条件に従います。

- **同梱フォント**（`assets/fonts/NotoSansJP-Regular.ttf`、Noto Sans JP）: SIL Open Font License 1.1（[assets/fonts/OFL.txt](assets/fonts/OFL.txt)）
- **`.devcontainer/`**: Anthropic が公開している Claude Code のリファレンス構成（devcontainer）に由来します。元の提供条件に従います
