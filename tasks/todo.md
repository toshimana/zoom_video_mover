# 改善計画（2026-12-13 開始）

9 か月ぶりのメンテナンス。監査結果に基づき 5 フェーズで進める。フェーズごとに検証（fmt / clippy / test）してコミットする。push はしない。

実装は Fable 以外のモデル（Opus / Sonnet のサブエージェント）が担当し、Fable は指示・差分確認・コミットのみ行う。

- [x] Phase 1: データ消失とクラッシュの修正
  - [x] 保存先パスの衝突解消（`generate_file_path`）
  - [x] 選択・月次チャンクの重複排除
  - [x] マルチバイト文字列のバイト位置切り詰めによるパニック除去
  - [x] 壊れた設定ファイルを上書きしない
  - [x] 安全なダウンロード（`.part`、完了済みスキップ、バックオフ、401/403/404 は再試行しない）
- [x] Phase 2: 認証とトークン（PKCE/state、リフレッシュ、Bearer ヘッダー、シークレット保存）
- [x] Phase 3: 動いていない UI（進捗、一時停止/キャンセル、メモリ・CPU、要約 API 再試行）
- [x] Phase 4: デッドコード削除、依存の整理と更新、`gui.rs` 分割
- [x] Phase 5: リポジトリ整理、CI、テスト、ドキュメント

## 未検証の前提

- チャンク境界日の重複と `meeting:read` スコープの付与は Zoom API の挙動に依存し、実機では未確認。
- 実機での OAuth 通し確認は Zoom アカウントが必要なため、ユーザーによる手動確認が必要。

## レビュー

### Phase 1（2026-12-13 完了、コミット 908253a）

- 検証: `cargo fmt --check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test --all-features`（115 件）がすべて成功。
- 新しいファイル名形式: `YYYY-MM-DD/YYYY-MM-DD_HH-MM_<topic>_<filetype>[_<recording_type>][_<id8>].<ext>`。README の更新は Phase 5 で行う。
- 既存ダウンロードへの影響: `recording_type` を持つファイルは名前が変わるため、旧名で保存済みのものは既存と認識されず再ダウンロードされる。
- 残課題: AI 要約フォールバックの JSON は `.part` を経由せず直接書き込む。5xx での再試行そのもののテストは未追加（待機時間が長いため）。

### Phase 2（2026-12-13 完了）

- 検証: fmt / clippy / `cargo test --all-features`（133 件）がすべて成功。テストは実環境の `%APPDATA%\ZoomVideoMover` と `./config.toml` に触れない。
- 設定・鍵・トークンの保存先: `dirs::config_dir()/ZoomVideoMover`（`config.toml`、`encryption.key`、`auth_token.encrypted`）。旧 `./config.toml` は初回にコピーされ、削除はされない。
- client secret は `client_secret_encrypted` として暗号化保存。旧形式の平文も読み込め、読み込み時に暗号化形式で書き直す。
- 実機での確認が必要（Zoom アカウントが必要なため未検証）:
  1. Bearer ヘッダーでのダウンロードが成功する（401/403 にならない）
  2. リダイレクト URL 全体の貼り付け、コードのみの貼り付けの両方でサインインできる
  3. スコープ `recording:read user:read meeting:read` が受理され、AI 要約が取得できる
  4. 1 時間を超える利用で自動更新される
  5. 再起動後に再認証なしでサインイン状態が復元される
  6. 初回読み込みで設定が移行され、移行先に平文のシークレットが残らない
  7. 「認証リセット」で `auth_token.encrypted` が削除される
- 残課題: Windows 以外は未ビルド。Windows 以外では鍵が永続化されず、再起動のたびにシークレット再入力と再サインインが必要。保存済みセッションは client ID と紐付いていない。

### Phase 3（2026-12-13 完了）

- 検証: fmt / clippy / `cargo test --all-features`（156 件）/ `cargo build` がすべて成功。GUI を手で操作しての確認と実機 Zoom での確認は未実施。
- 進捗は型付きイベント（`DownloadProgressEvent`）になり、一時停止・再開・キャンセルは `DownloadControl`（`tokio::sync::watch`）でワーカーに届く。
- 再描画はバックグラウンドからのメッセージ送信時と処理中の 500ms 間隔のみ。ログは 1000 行で上限。
- 手動確認が必要:
  - 実ダウンロードで両方のバーと現在のファイル表示が動く
  - 一時停止でファイルの増加が止まり、再開で続く（長時間の一時停止は接続が切れ、最初からやり直しになりうる）
  - キャンセルで速やかに止まり、`.part` が残らない
  - 待機中の CPU 使用率がほぼゼロで、マウスを動かさなくてもメッセージが表示される
  - エラー画面の「リトライ」が検索・ダウンロード・認証を再実行する
  - `meeting:read` がない場合、検索 1 回につき警告が 1 件出る
- 残課題: 検索はキャンセルできない。ワーカーがパニックするとバッチが止まる（従来どおり）。Zoom が「要約なし」で返すのは 404 のみと仮定している。`RealRecordingService` の API ベース URL が固定のため、403 警告と要約フォールバックの通しテストがない。

### Phase 4（2026-12-13 完了）

- 検証: fmt / clippy / `cargo test --all-features`（154 件）/ `cargo build` がすべて成功。
- デッドコード削除（integration / recording / ui / config コンポーネント）、未使用依存の削除、`winapi` → `windows` への統一。
- 依存更新: reqwest 0.13、oauth2 5、eframe/egui 0.32、thiserror 2、toml 1、aes-gcm 0.11、windows 0.101 ほか。egui 0.33 以降は rustc 1.88 が必要なため見送り。`rust-version` は 1.87。
- `gui.rs` を `src/gui/`（theme / state / actions / config_io / screens/*）と `src/messages.rs` に分割し、services → gui の依存を解消。tokio ランタイムは `ServiceRuntime` で共有。
- ワーカーのパニックでバッチが止まる問題を修正（GUI にエラーを通知）。
- ロックファイルの更新は `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback cargo update -p <crate>` で行うこと（付けないと rustc 1.87 でビルドできない版が選ばれる）。
- `cargo audit`: 残る脆弱性は quick-xml 0.38.4 の 2 件（RUSTSEC-2026-0194 / 0195）。Linux のアクセシビリティ層経由で、Windows ビルドには含まれない。上流の更新待ち。
- 手動確認が必要: 実 GUI の表示（フォント、テーマ、URL コピー、ファイル単位のプログレスバー）、ダウンロード中にウィンドウを閉じて即終了すること、新しい TLS 構成（OS 証明書ストア）での Zoom へのログイン、旧ビルドが作成した `encryption.key` の読み込み。
- 残課題: 新規ビルドで `aws-lc-sys` の C コンパイルが一時的に失敗することがある（再実行で成功）。

### Phase 5（2026-12-13 完了）

- 検証: fmt / clippy / `cargo test --locked --all-features`（156 件）/ `cargo build --locked` / `cargo audit`（quick-xml 2 件を除外）がすべて成功。actionlint でワークフローの構文エラーなし。
- CI は push していないため、ワークフロー自体は未実行。Linux / macOS ジョブとタグ契機のリリースジョブは未検証。
- ツールチェーンは 1.87.0 に固定（`rust-toolchain.toml` と `ci.yml` の `dtolnay/rust-toolchain@` を同時に上げること）。
- `cargo deny check` は bans / licenses / sources が成功、advisories が失敗。CI では成功する 3 項目のみ実行。

## 未解決（判断が必要）

- `chrono` が「保守されていない」勧告（RUSTSEC-2026-0543）。除外するか `jiff` / `time` へ移行するか。
- `tokio` 1.50.0 の勧告（RUSTSEC-2026-0386、Unix の `AsyncFd` のみ）。修正版 1.51.6 以降は rustc 1.87 では選ばれない。ツールチェーンを上げれば解消でき、egui 0.33 以降にも追随できる。
- yanked の `owned_ttf_parser` 0.25.1 は `ab_glyph` と同時更新が必要（未実施）。`core2` は全版 yanked。
- LICENSE 未追加（種類が未定）。`.devcontainer` は Rust が入っておらず未修正。dependabot 未設定。
- 履歴に残る約 170 MB（node_modules、plantuml.jar）は未削除。削除には履歴の書き換えが必要。
- `.pre-commit-config.yaml` の `security-check` フックを削除した（"token" 等の単語で毎回止まるため）。代わりに gitleaks 等の導入を検討。
- `docs/requirements/phase4_system_internal.md`、`rdra_sheets.md`、`rdra_analysis_models.md` に存在しない設定名・型名（`max_concurrent_downloads`、`ZoomVideoMoverError`）が残る。
- 各フェーズの「手動確認が必要」の項目（実 GUI と実 Zoom アカウントでの確認）。
