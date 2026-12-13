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

## 追加計画: ツールチェーン・egui・ライセンス（2026-12-13 承認）

ユーザーの指示: ツールチェーンを上げる、egui も最新へ、ライセンスは MIT、chrono の勧告は理由付きで除外。

実装の担当は Fable を含めて問題の複雑さで選ぶ（低 = Haiku、中 = Sonnet、高 = Opus、誤りが既存のテストで検出されない判断 = Fable）。差分のレビューは公式の `code-review` スキルで行う。ステップごとに検証してコミットする。push はしない。

- [x] Step 1（Sonnet）: ツールチェーンを 1.100.1 に固定（`rust-toolchain.toml`、`rust-version = "1.100"`、`resolver = "3"`、CI は `rustup toolchain install`）。依存の版は変えない
- [x] Step 2: eframe / egui を 0.38 へ
  - [x] 2a（Fable）: 中核。`logic` と `ui` の分割、glow の維持、機能指定（`clipboard`、絵文字フォント、Linux 向け winit）
  - [x] 2b（Opus）: 画面コードとテストの追従、テスト用の描画コードの wgpu 30 対応
  - [x] 2c（Fable）: 見た目の判定（文字の濃さの補正の要否）、実機描画のスモークテスト、入力欄の高さの退行の修正
- [x] 追加（Fable）: OS がライトテーマのときに、アプリのテーマ（文字の大きさ・余白・配色）が適用されない問題を修正（Step 2 のレビューで判明。以前からある問題）
- [x] Step 3（Sonnet）: 依存の更新（`cargo update`、`image` を PNG のみに）、`cargo deny check` の全項目通過、chrono の除外
- [x] Step 4（Haiku）: MIT の LICENSE、`license = "MIT"`、README のライセンス節、版の記述の更新
- [x] 記録: レビューの追記、「未解決」の整理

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
- 注: 版の固定（`rust-version` 1.87、egui 0.32）、ロックファイルの更新手順（環境変数の指定）、quick-xml の 2 件は、追加計画 Step 1〜3 で置き換わった（下記）。

### Phase 5（2026-12-13 完了）

- 検証: fmt / clippy / `cargo test --locked --all-features`（156 件）/ `cargo build --locked` / `cargo audit`（quick-xml 2 件を除外）がすべて成功。actionlint でワークフローの構文エラーなし。
- CI は push していないため、ワークフロー自体は未実行。Linux / macOS ジョブとタグ契機のリリースジョブは未検証。
- ツールチェーンは 1.87.0 に固定（`rust-toolchain.toml` と `ci.yml` の `dtolnay/rust-toolchain@` を同時に上げること）。
- `cargo deny check` は bans / licenses / sources が成功、advisories が失敗。CI では成功する 3 項目のみ実行。
- 注: ツールチェーンの固定方法と `cargo deny check` の実行範囲は、追加計画 Step 1・3 で置き換わった（下記）。

### 追加計画 Step 1: ツールチェーン 1.100.1（2026-12-13 完了）

- 検証: fmt / clippy / `cargo test --locked --all-features`（156 件）/ `cargo build --locked` / `cargo audit`（quick-xml 2 件を除外）/ `cargo deny check bans licenses sources` / actionlint がすべて成功。`Cargo.lock` は無変更。公式の `code-review`（low）から指摘は返らなかった。
- ツールチェーンの版は `rust-toolchain.toml` だけで決まる。CI は各ジョブで引数なしの `rustup toolchain install` を実行する（ローカルで同じコマンドを実行して確認。CI 上では未実行）。Phase 5 の「`ci.yml` の `dtolnay/rust-toolchain@` を同時に上げる」は不要になった。
- 新しい rustc の指摘 13 か所（`Stroke::new(1.0, …)` の浮動小数リテラルを f32 と推論する動作が将来エラーになる）と、clippy の `for_kv_map` 1 か所を修正。挙動は変わらない。
- `resolver = "3"` により、`cargo update` は `rust-version` と互換の版を既定で選ぶ。Phase 4 の「`CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback` を付ける」は不要になった。
- ローカルの cargo-deny を 0.22.3 に入れ替えた（0.18.3 は現在の勧告データベースを読めない）。
- 注意: 新しいツールチェーンでの初回ビルドで、`aws-lc-sys` の C コンパイルが 2 回続けて失敗し、3 回目で成功した（サブエージェントの報告。失敗の内容は未確認）。CI の再試行は 1 回なので、CI で失敗が続く場合は回数の見直しが必要。

### 追加計画 Step 2: eframe / egui 0.38（2026-12-13 完了）

- 検証: fmt / clippy / `cargo test --locked --all-features`（159 件。3 件増）/ `cargo build --locked` / `cargo audit`（quick-xml 2 件を除外。警告 16 件は更新前と同じ）/ `cargo deny check bans licenses sources` がすべて成功。
- レビュー: 公式の `code-review`（high）の結果は「この変更が持ち込んだバグはない」。以前からある問題 4 件と軽微な指摘 2 件が返った。軽微な 1 件（テスト用の描画コードで、失敗時に二重パニックになりうる後始末の順序）は反映した。残りは「未解決」に記載。
- 0.32 から直接 0.38.0 に上げた。描画は glow のまま（`renderer: Glow` を明示）。`App::update` は `logic`（メッセージ処理）と `ui`（描画）に分かれ、ウィンドウが最小化・非表示の間は `logic` だけが呼ばれる。
- 機能指定: eframe は既定機能を外して `accesskit`・`clipboard`・`glow`・`wayland`・`x11`、egui は `default_fonts`・`monochrome_emoji_fonts`。Linux 向けの winit の機能は直接依存 `winit = "0.30"` で補い、3 ターゲットとも更新前と同一であることを確認した。通常ビルドに wgpu・`system_fonts`・`webbrowser` は入らず、`cargo tree -i openssl-sys` も「該当なし」のまま。
- 退行を 1 件修正: egui 0.38 の TextEdit は、余白をボタン用の設定（`button_padding`）から取る。入力欄が 1 つにつき約 16px 高くなり、設定画面の下端（Status）がウィンドウの外に出た。全 9 か所の入力欄に従来の余白（`TEXT_EDIT_MARGIN`）を指定し、検出するテスト（UI-010）を追加した。修正を外すとテストが失敗することも確認済み。
- 見た目: 5 画面とも更新前と同じレイアウト（差は画素の 1〜3%。文字の描画エンジンが ab_glyph から skrifa などに変わったことによる文字の輪郭の差）。日本語の豆腐、色や枠の消失はない。
- 文字の濃さの補正（Gamma 0.55）は残した。実機（glow）の描画で比べると、補正ありは更新前とのインク量の差が 5% 以内、補正なしは 24〜38% 少ない。
- 計画からの変更:
  - 実機描画の確認方法: eframe の `__screenshot` 機能は、この PC では透明な画像しか保存しなかった。代わりに、アプリ自身に egui の公式 API（`Context::request_screenshot`）で自分のウィンドウの描画結果を保存させた（一時的な確認用プログラム。リポジトリには入れていない）。実機の glow とテストのヘッドレス描画（wgpu）の差は、各色で最大 3 階調だった。
  - テスト用スクリーンショットの描画先を sRGB でない形式に変えた（sRGB 形式だと、実機より文字が薄く写る）。
  - `Cargo.lock`: gpu-allocator（テストでのみ使う）が `windows 0.61` を選び wgpu-hal がビルドできなかったため、`cargo update -p windows@0.61.3 --precise 0.62.2` を実行した。
- 未確認:
  - 更新後のウィンドウが画面に表示されること。確認時はディスプレイが省電力で消灯しており、ウィンドウの撮影（PrintWindow）は更新前のバイナリでも真っ白になった（消灯前の 0.32 では撮影できている）。描画結果そのものは上記の方法で確認済み。`cargo run` で一度目視してほしい。
  - 画面の操作（クリック、貼り付け）。貼り付けは依存の機能指定で、最小化中のメッセージ処理は追加したテスト（ST-027）で確かめたが、実際のウィンドウでは未確認。
  - Linux / macOS でのビルドと動作。

### 追加: OS がライトテーマのときにテーマが適用されない問題（2026-12-13 完了）

- 原因: egui（0.29 以降）はダーク用とライト用のスタイルを別々に持ち、OS のテーマに合わせて切り替える。`setup_gui_appearance` は egui が OS のテーマを知る前（最初のフレームより前）に呼ばれ、その時点の既定であるダーク用のスタイルだけを書き換えていた。OS がライトテーマだと、最初のフレームでライト用（未設定）に切り替わり、文字の大きさ・余白・配色・文字の濃さの補正が egui の既定になる。egui の更新とは無関係で、0.32 でも同じ。この PC は OS がダークテーマのため、これまで表に出なかった。
- 修正: 両方のスタイルに同じ設定を入れる（`Context::all_styles_mut`）。OS のテーマへの追従（タイトルバーの色）は変えていない。
- 検証: 再現テスト（OS のテーマが不明・ダーク・ライトの 3 通り）を追加。修正前はライトで失敗し、修正後は成功。OS がライトの条件で描画したスクリーンショット 5 枚が、通常の条件のものとバイト単位で一致。fmt / clippy / `cargo test --locked --all-features`（160 件）/ `cargo build --locked` が成功。OS がライトテーマの実機では未確認。

### 追加計画 Step 3: 依存の更新と `cargo deny`（2026-12-13 完了）

- 検証: fmt / clippy / `cargo test --locked --all-features`（160 件）/ `cargo build --locked` / `cargo audit`（除外なし）/ `cargo deny check`（advisories / bans / licenses / sources の全項目）/ actionlint がすべて成功。リリース構成のビルド（`cargo build --locked --release`。出力先は作業用フォルダ）も成功。
- レビュー: 公式の `code-review`（low）の指摘は 2 件で、どちらも「確認せよ」という内容。確認の結果、変更は不要だった（ロックファイルに quick-xml 0.38.4・yanked のクレート・古い tokio が残っていないこと、`image` の用途がテストでの PNG 保存だけであること）。
- `cargo update`（全体）を 1 回実行した。ロックファイルのパッケージ数は 663 から 587 に減った。
  - tokio 1.50.0 → 1.54.2（RUSTSEC-2026-0386 を解消）。
  - owned_ttf_parser 0.25.1 → 0.25.3、ab_glyph 0.2.32 → 0.2.33（yanked を解消）。
  - quick-xml 0.38.4 が消えた（zbus_xml 5.2.1 が quick-xml への依存をやめた）。RUSTSEC-2026-0194 / 0195 の除外を `deny.toml` と `ci.yml` の両方から削除した。
  - テスト用の `image` を PNG のみにして、core2（全版 yanked）と rav1e などの AVIF・EXR 系の依存が消えた。
  - 最新より遅れているのは 2 件だけ。generic-array 0.14.7（crypto-common 0.1.7 が `=0.14.7` と指定）と wgpu 30.0.2（egui-wgpu 0.38 が 30 系を要求）。
- 勧告の除外は chrono（RUSTSEC-2026-0543）の 1 件だけ。理由と解除条件は `deny.toml` に書いた。`cargo audit` の警告は 5 件で、すべて「保守されていない」という情報提供（chrono、ttf-parser、zbus_names、zvariant、zvariant_derive）。chrono 以外は推移的依存のため `cargo deny` では失敗にならない。
- 更新の前後で変わらないことを確認した: 5 画面のスクリーンショットと実機（glow）のウィンドウの描画結果（どちらもバイト単位で一致）、3 ターゲットの機能指定（eframe・egui・winit など）、通常ビルドに wgpu が入らないこと、`openssl-sys`・`native-tls` が「該当なし」のままであること。
- Windows の通常ビルドに新しく入ったクレートは 3 つ: `core_detect`・`multiversion_no_op`（encoding_rs 経由）、`utf_types`（utf8_iter 経由）。いずれも crates.io から取得され、ビルドスクリプトを持たない。
- 訂正: Phase 5 の時点では「tokio の修正版は rustc 1.87 では選ばれない」と記録していたが、原因は rustc の版ではなかった。`cargo update -p tokio` は tokio 自身の依存（mio、socket2、tokio-macros）を動かさないため上がらなかった。
- CI は未実行（push していない）。`cargo audit` と `cargo deny check` は、新しい勧告が公開されると、コードを変えていなくても失敗する（意図どおり）。

### 追加計画 Step 4: MIT ライセンスとドキュメント（2026-12-13 完了）

- `LICENSE`（MIT の標準文面）を追加し、`Cargo.toml` に `license = "MIT"` を指定した（`publish = false` は維持）。著作権表示は 2024-2026（最初のコミットが 2024-06-14）。
- README にライセンスの節を追加した。MIT の対象外として、同梱フォント（SIL Open Font License 1.1）と `.devcontainer/`（Anthropic の Claude Code リファレンス構成に由来）を明記した。
- 版の記述を更新した: README（3 か所）、QUICKSTART、Rust 開発ガイド、機能仕様詳細。Rust 開発ガイドの依存の更新手順は、`cargo update` と、更新後の `cargo audit` / `cargo deny check` に書き換えた。
- 検証: `LICENSE` の本文は、広く使われているクレート（serde、tokio など）が同梱する MIT の文面と一致した（空白を正規化して比較）。`cargo metadata` の license は MIT。`cargo deny check`（全項目）/ `cargo audit` / fmt / clippy / `cargo test --locked --all-features`（160 件）/ `cargo build --locked` が成功。`Cargo.lock` は無変更。編集したファイルの相対リンクはすべて解決する。
- レビュー: 文書と `Cargo.toml` の 1 行だけの変更なので、公式の `code-review` は使わず、Fable が差分の全文を指示した文面と照合した。

## 未解決（判断が必要）

- `.devcontainer` は Rust が入っておらず未修正。dependabot 未設定。
- 履歴に残る約 170 MB（node_modules、plantuml.jar）は未削除。削除には履歴の書き換えが必要。
- `.pre-commit-config.yaml` の `security-check` フックを削除した（"token" 等の単語で毎回止まるため）。代わりに gitleaks 等の導入を検討。
- `docs/requirements/phase4_system_internal.md`、`rdra_sheets.md`、`rdra_analysis_models.md` に存在しない設定名・型名（`max_concurrent_downloads`、`ZoomVideoMoverError`）が残る。
- 各フェーズの「手動確認が必要」の項目（実 GUI と実 Zoom アカウントでの確認）。
- CI は一度も実行されていない（push していない）。push 後に、全ジョブ（Windows、Linux / macOS、`cargo audit`、`cargo deny`）の結果を確認する必要がある。
- 追加計画（ツールチェーン・egui・依存の更新）の後に残る確認: 更新後のウィンドウを画面で見ること（`cargo run`）、OS がライトテーマの実機での表示、画面の操作（クリック、貼り付け）。
- 追加計画で対象外にしたもの:
  - 自前のコードの chrono から別のクレート（jiff など）への移行。oauth2 が chrono への依存を外すまでは、移行しても依存からは消えない（勧告の除外の解除条件は `deny.toml` に記載）。
  - 描画方式の wgpu への切り替え、egui の `system_fonts`（欠けた字形を OS のフォントで補う機能）の有効化、edition 2024 への移行。
  - バイナリ配布時のサードパーティのライセンス表記（依存クレートと同梱フォント）。リリースを出す前に必要になる。
- `docs/requirements/system_requirements.md` の 4.2（依存関係）と 4.3（プロジェクト構造）が初期の内容のまま（eframe 0.28、`gui.rs` など）。`docs/requirements/phase0_project_preparation.md` の法的制約には「MIT/Apache 2.0 ライセンス」とある（本体のライセンスは MIT に決めた）。
- 以前からある表示の問題（egui の更新とは無関係。`code-review` の指摘と画像で確認）:
  - エラー画面: 既定のウィンドウサイズでは内容が収まらず、下端の Status が切れる。「リトライ」などのボタンはスクロールしないと見えない。
  - 横並びのボタンとタブが、右へ行くほど数 px ずつ下がる（`add_sized` の高さ指定が実際のボタンより小さい）。
  - 進捗バーの「0%」などの文字が、高さ 12px のバーに切り取られて読めない。
  - 進捗画面: 下端の余白が 6px 切れる。
