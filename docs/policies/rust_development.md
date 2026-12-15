# Rust開発ガイド - Zoom Video Mover

## プロジェクト構造
```
src/
├── main.rs            # GUIアプリケーションのエントリーポイント
├── lib.rs             # コアライブラリ（Config、保存先パス、ファイル名生成）
├── errors.rs          # エラー型定義（AppError / AppResult）
├── messages.rs        # GUIとバックグラウンド処理の間のメッセージ型（AppMessage など）
├── services.rs        # サービスインターフェース（トレイト定義）
├── services_impl.rs   # サービス実装
├── windows_console.rs # Windows固有のコンソール処理
├── window_placement.rs# 起動時にウィンドウを画面の作業領域に収める処理（Windowsのみ動作）
├── self_screenshot.rs # 診断用: 自分の描画結果を PNG に保存する（self-screenshot フィーチャのときだけコンパイル）
├── gui/               # GUI実装（eframe/egui）
│   ├── mod.rs         # ZoomDownloaderApp・タブ描画
│   ├── view.rs        # 状態の型（View: 認証の状態と表示中の画面、DownloadPhase: ダウンロードの状態）
│   ├── state.rs       # メッセージ処理・状態更新
│   ├── actions.rs     # ボタン操作に対応する処理（認証・検索・ダウンロード）
│   ├── config_io.rs   # 設定の読込・保存
│   ├── theme.rs       # テーマ・埋め込みフォント（assets/fonts）の設定
│   ├── test_support.rs# GUIテスト用の公開口（test-support フィーチャ）
│   └── screens/       # 画面ごとの描画（config / auth / recordings / progress / error）
└── components/        # 機能別コンポーネント
    ├── mod.rs         # モジュール定義
    ├── api.rs         # Zoom API通信
    ├── auth.rs        # OAuth認証（PKCE・トークン更新・保存）
    ├── crypto.rs      # 暗号化処理（AES-256-GCM、Windows DPAPI）
    └── download.rs    # ダウンロード処理

tests/                 # 結合テスト（gui_tests/ はGUIテスト、snapshots/ は生成物でGit管理外）
formal/                # Lean 4 の形式モデル（証明）と、照合用の表（vectors/*.tsv）。formal/README.md を参照
assets/fonts/          # 埋め込み日本語フォント（Noto Sans JP）
```

## 主要依存関係
バージョンは `Cargo.toml` を参照（`rust-version = "1.100"`。ツールチェーンは `rust-toolchain.toml` で 1.100.1 に固定）。
- **HTTP/OAuth**: `reqwest` 0.13（rustls）, `oauth2` 5, `url`
- **GUI**: `eframe` / `egui` 0.38（描画は glow。eframe の既定機能は使わず、必要な機能を `Cargo.toml` で個別に指定）
- **非同期処理**: `tokio`, `futures`, `async-trait`
- **シリアライゼーション**: `serde`, `serde_json`, `toml`
- **エラー**: `thiserror` 2
- **暗号化**: `aes-gcm` 0.11, `zeroize`
- **Windows固有**: `windows` 0.101
- **診断用（任意）**: `image`（`self-screenshot` フィーチャのときだけ有効な optional 依存。eframe / arboard 経由で通常のビルドにも含まれているため、クレートは増えない）
- **開発用**: `proptest`, `tempfile`, `wiremock`, `mockall`（`test-support` フィーチャ）, スクリーンショットテスト用に `egui-wgpu` / `wgpu` / `image`

## ビルド・実行コマンド

```bash
cargo run              # GUIアプリケーション実行
cargo build --release  # リリースビルド
```

## テスト

```bash
cargo test --all-features                 # 全テスト実行（GUIテストを含む）
cargo test --lib --all-features           # ライブラリ内の単体テストのみ
cargo test --all-features <テスト名の一部>   # 特定のテストのみ
PROPTEST_CASES=100 cargo test --all-features   # Property-basedテストのケース数を指定
```

`tests/gui_tests.rs` は `test-support` フィーチャが必要なため、`--all-features`（または `--features test-support`）を付けないと実行されません。

Lean の形式モデルとの照合テスト（`tests/lean_conformance.rs` など）は、リポジトリにある表（`formal/vectors/*.tsv`）を読むだけなので、Lean を導入していなくても実行されます。

## リント・フォーマット・型チェック

```bash
cargo fmt                     # コードフォーマット
cargo clippy --all-targets --all-features -- -D warnings   # 静的解析（警告はエラー扱い）
cargo check                   # 型チェック
cargo check --all-targets     # 全ターゲットの型チェック
```

## 依存クレートの更新（ロックファイル）

`Cargo.toml` で `resolver = "3"` を指定しているため、`cargo update` は `rust-version`（1.100）でビルドできる版を選びます。環境変数の指定は不要です。

```bash
cargo update                          # 全体を更新
cargo update -p <crate>               # 指定したクレートだけを更新
cargo update -p <crate> --recursive   # 指定したクレートと、その依存を更新
```

更新後は、テストと下の品質チェックに加えて、CI と同じ依存の検査を実行します（`cargo-audit` 0.22.1 と `cargo-deny` 0.22.3 を使用）。

```bash
cargo audit        # 脆弱性があれば失敗
cargo deny check   # 勧告・禁止クレート・ライセンス・取得元（設定は deny.toml）
```

勧告を除外するときは、理由と解除条件を `deny.toml` に書きます。

## コード変更時の品質チェック

ビルドに影響するファイル（`*.rs`, `Cargo.toml`, `build.rs`）を変更した際は必ず実行：

```bash
cargo check && cargo clippy --all-targets --all-features -- -D warnings && cargo fmt --check
```

## 形式モデル（Lean 4）

`formal/` に、入出力を伴わない計算と状態遷移の Lean 4 のモデルと証明があります（対象と対応表は [formal/README.md](../../formal/README.md)）。Lean の版は `formal/lean-toolchain`（4.36.0）で固定していて、[elan](https://github.com/leanprover/elan) を導入していれば、`lake` を最初に実行したときにその版が取得されます。外部パッケージ（Mathlib など）は使っていません。

```bash
cd formal
lake build --wfail                 # モデルと証明をビルドする（警告も失敗にする）
lake env lean ZvmSpec/Audit.lean   # 公理の監査
lake exe vectors                   # 照合用の表（formal/vectors/*.tsv）を作り直す
git status --short -- vectors      # 何も出なければ、コミット済みの表は最新
```

モデルが写している関数（`formal/README.md` の対応表の「実装」）を変えたときは、モデルも合わせて変え、表を作り直してコミットします。`cargo` だけで作業するとき（モデルが写していない箇所の変更）は、Lean は不要です。

## コーディング基本原則

- **型安全性**: Rustの型システムを最大限活用
- **メモリ安全性**: 所有権システムによる安全なメモリ管理
- **エラー安全性**: Result型による明示的エラーハンドリング
- **関数の長さ**: 50行以内（推奨25行以内）
- **循環的複雑度**: 関数あたり10以下
- **ネストレベル**: 4レベル以内

## 関数コメント規約

すべての**public関数**に以下を含むコメントを記載：

1. **事前条件**: 正常動作に必要な条件
2. **事後条件**: 実行後に保証される条件
3. **不変条件**: 実行中に維持される条件
4. **副作用**: 外部への影響（ファイル操作、ネットワーク通信等）

```rust
/// 認可コードをトークンに交換する（記述例。実際の実装は `src/components/auth.rs` を参照）
///
/// # 副作用
/// - HTTPリクエストの送信
/// - 成功時、暗号化したトークンを `auth_token.encrypted` に保存する
///
/// # 事前条件
/// - `code`が空でない
///
/// # 事後条件
/// - 成功時：有効なAuthTokenが返される
///
/// # 不変条件
/// - 処理中にclient_idとclient_secretは変更されない
async fn exchange_code(&mut self, code: &str) -> AppResult<AuthToken> {
    assert!(!code.is_empty(), "code must not be empty");
    // ...
}
```

## アサーション使い分け

- **`assert!`**: 常にチェックが必要な重要な条件（本番環境でも実行）
- **`debug_assert!`**: デバッグ時のみチェック（本番環境では無効化）
- **`unreachable!`**: 到達不可能なコードパス

## エラー型設計

アプリ共通のエラー型は `src/errors.rs` の `AppError`（thiserror 使用）で、結果型は `AppResult<T>` です。

```rust
#[derive(Error, Debug)]
pub enum AppError {
    Network { message: String, source: Option<Box<dyn Error + Send + Sync>> },
    Authentication { message: String, source: Option<Box<dyn Error + Send + Sync>> },
    FileSystem { message: String, source: Option<Box<dyn Error + Send + Sync>> },
    Configuration { message: String, source: Option<Box<dyn Error + Send + Sync>> },
    RateLimit { message: String, retry_after: Option<u64> },
    InvalidToken { message: String },
    Api { code: u16, message: String, source: Option<Box<dyn Error + Send + Sync>> },
    Validation { message: String, field: Option<String> },
    Serialization { message: String, source: Option<Box<dyn Error + Send + Sync>> },
}
```

（各バリアントの `#[error("...")]` 属性は省略。新しいエラーは既存のバリアントとコンストラクタ `AppError::network(...)` などを使って表現します）

## 品質基準

- **clippy警告**: 0件
- **関数コメント**: public関数100%準拠
- **assertion**: 事前・事後条件の適切な配置

## デバッグ・ログ

- `env_logger`を使用
- `RUST_LOG=debug cargo run`でデバッグログ出力

### 自分の描画結果を保存する（self-screenshot フィーチャ）

モニターが消えていると、Windows の合成（コンポジター）経由の画面キャプチャには何も写りません（この PC では真っ白になりました）。そのような環境でも実際の実行ファイルの描画を確かめられるように、アプリが自分のフレームバッファーを読み出して PNG に保存する診断機能があります（`src/self_screenshot.rs`）。

```powershell
$env:ZOOM_VIDEO_MOVER_SCREENSHOT_TO = "C:\work\shot.png"
cargo run --features self-screenshot
```

```bash
ZOOM_VIDEO_MOVER_SCREENSHOT_TO=/c/work/shot.png cargo run --features self-screenshot
```

- 保存するのはウィンドウのクライアント領域（タイトルバーを除く）で、大きさは物理ピクセル
- 起動後 5 フレーム描画した後に 1 回だけ保存する。保存の後もアプリはそのまま動き続ける。数えるのはフレームで、egui が捨ててやり直すパス（`request_discard`）は数えない
- 拡張子に関係なく PNG で書く。一時ファイルに書いてから名前を変えるので、ファイルがあれば完全な PNG である。既にあるファイルは置き換える。保存先のフォルダは作らない（なければ失敗する）
- 結果はログに 1 行出る。成功（`self screenshot: saved <パス> (<幅>x<高さ>)`）は info なので、`RUST_LOG=zoom_video_mover_lib::self_screenshot=info` などが必要。失敗（`self screenshot: failed to save <パス>: <理由>`）は error なので既定で表示される
- 制限: 最小化中は描画されないので保存されない。保存されるのはアプリの描画結果であり、コンポジターが実際に画面に出したものではない
- 一時ファイルの名前は、保存先のパスの後ろに `.tmp` を付けたもの。同じ名前のファイルが既にあると、上書きされ、保存の後には残らない
- 保存を要求してから次の描画までの間（1 フレーム）にウィンドウが最小化されると、eframe 0.38 は大きさ 0 の画面を読み出そうとしてパニックする可能性がある（eframe のソースを読んだ結果で、再現は確かめていない）
- 実際のウィンドウで保存した画像では、平らな色の領域でも、画素の数 % が 1/255 だけ違う値になる（この PC で確認。原因は未確認）。画像どうしを比べるときや、色の数で判定するときは、小さな差を許容する
- 既定のビルド（フィーチャなし）にはこのコードは含まれない。環境変数を設定しても何も起きない
- `target\debug` の実行ファイルは、最後に実行したビルドのフィーチャの組み合わせで置き換わる。確認の後は `cargo build` を実行して、既定のビルドに戻す
