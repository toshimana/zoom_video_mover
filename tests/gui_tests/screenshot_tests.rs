//! 各画面のスクリーンショット成果物生成
//!
//! これらは回帰テストではなく、目視確認用のPNGを生成するための成果物ジェネレータである。
//! 基準画像との比較は行わず、検証しているのは「各画面がパニックせずに描画できること」のみ。
//!
//! `cargo test --features test-support --test gui_tests screenshot -- --nocapture`
//! で実行し、tests/snapshots/（gitignore対象）にPNG画像を出力する。
//! wgpu アダプタが無い環境（GPUなしのCIランナー等）では描画をスキップして成功扱いとする。
use super::fixtures::{auth_app, error_app, progress_app, recordings_app, AUTH_URL};
use super::helpers::{create_test_app, test_session};
use super::screenshot::render_app_to_png;
use std::path::PathBuf;
use zoom_video_mover_lib::gui::{AppMessage, AppScreen, ErrorReport, ZoomDownloaderApp};

/// スナップショット出力ディレクトリ
fn snapshots_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
}

/// アプリを描画してPNG成果物を出力する（アダプタが無ければスキップを報告する）
fn generate_screenshot(app: &mut ZoomDownloaderApp, file_name: &str) {
    if !render_app_to_png(app, &snapshots_dir().join(file_name)) {
        eprintln!("{file_name}: wgpu アダプタが無いため生成をスキップしました");
    }
}

/// 設定画面のスクリーンショット成果物を生成する
#[test]
fn screenshot_config_screen() {
    let mut app = create_test_app();
    app.set_current_screen(AppScreen::Config);
    generate_screenshot(&mut app, "config_screen.png");
}

/// 認証画面のスクリーンショット成果物を生成する
#[test]
fn screenshot_auth_screen() {
    let mut app = create_test_app();
    app.set_credentials("id", "secret");
    app.set_current_screen(AppScreen::Auth);
    generate_screenshot(&mut app, "auth_screen.png");
}

/// 録画一覧画面のスクリーンショット成果物を生成する
#[test]
fn screenshot_recordings_screen() {
    let mut app = create_test_app();
    app.set_credentials("id", "secret");
    app.set_auth_session(Some(test_session("test_token")));
    app.set_current_screen(AppScreen::Recordings);
    generate_screenshot(&mut app, "recordings_screen.png");
}

/// 進捗画面のスクリーンショット成果物を生成する
#[test]
fn screenshot_progress_screen() {
    let mut app = create_test_app();
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Progress);
    generate_screenshot(&mut app, "progress_screen.png");
}

/// エラー画面のスクリーンショット成果物を生成する
#[test]
fn screenshot_error_screen() {
    // エラー画面はエラーの内容を持つので、エラーのメッセージを送って作る（描画の前に反映される）
    let mut app = create_test_app();
    app.sender()
        .send(AppMessage::Error(ErrorReport::general(
            "Test error: connection timeout",
        )))
        .unwrap();
    app.process_messages_for_test();
    assert_eq!(app.current_screen(), &AppScreen::Error);
    generate_screenshot(&mut app, "error_screen.png");
}

/// 認証コード待ちの認証画面（認可 URL を表示し、認証コードを入力済み）のスクリーンショット成果物を生成する
#[test]
fn screenshot_auth_in_progress_screen() {
    generate_screenshot(&mut auth_app(AUTH_URL), "auth_in_progress_screen.png");
}

/// 録画一覧を表示した録画リスト画面のスクリーンショット成果物を生成する
#[test]
fn screenshot_recordings_list_screen() {
    generate_screenshot(&mut recordings_app(), "recordings_list_screen.png");
}

/// ダウンロード中（現在のファイルとログを表示）の進捗画面のスクリーンショット成果物を生成する
#[test]
fn screenshot_progress_with_log_screen() {
    generate_screenshot(&mut progress_app(), "progress_with_log_screen.png");
}

/// リトライできるエラーを表示したエラー画面のスクリーンショット成果物を生成する
#[test]
fn screenshot_error_with_retry_screen() {
    generate_screenshot(&mut error_app(), "error_with_retry_screen.png");
}
