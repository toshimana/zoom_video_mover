//! レイアウトテスト用の状態とデータ
//!
//! 各画面を、メッセージチャネル（`app.sender()`）と test-support のセッターだけで作る。

use super::helpers::{create_test_app, mock_services, test_session};
use zoom_video_mover_lib::components::api::RecordingSearchResponse;
use zoom_video_mover_lib::gui::{
    AppMessage, AppScreen, DownloadProgressEvent, ErrorKind, ErrorReport, OverallProgressSnapshot,
    RetryAction, ZoomDownloaderApp,
};
use zoom_video_mover_lib::services_impl::AppServices;

/// 3会議 × 2ファイルの録画一覧
pub fn fake_recordings() -> RecordingSearchResponse {
    let json = serde_json::json!({
        "from": "2026-11-01", "to": "2026-11-30", "page_count": 1, "page_size": 3, "total_records": 3,
        "meetings": [
            { "uuid": "diagUuid1==", "id": 81000000001u64, "host_id": "diaghost",
              "topic": "Diag Meeting 1", "type": 2, "start_time": "2026-11-03T01:00:00Z",
              "timezone": "Asia/Tokyo", "duration": 45, "total_size": 362_000_000u64, "recording_count": 2,
              "recording_files": [
                { "id": "diagfile1a", "meeting_id": "81000000001", "recording_start": "2026-11-03T01:00:00Z",
                  "recording_end": "2026-11-03T01:45:00Z", "file_type": "MP4", "file_extension": "MP4",
                  "file_size": 312_000_000u64, "download_url": "https://diag.invalid/rec/1a.mp4",
                  "status": "completed", "recording_type": "shared_screen_with_speaker_view" },
                { "id": "diagfile1b", "meeting_id": "81000000001", "recording_start": "2026-11-03T01:00:00Z",
                  "recording_end": "2026-11-03T01:45:00Z", "file_type": "M4A", "file_extension": "M4A",
                  "file_size": 50_000_000u64, "download_url": "https://diag.invalid/rec/1b.m4a",
                  "status": "completed", "recording_type": "audio_only" } ] },
            { "uuid": "diagUuid2==", "id": 81000000002u64, "host_id": "diaghost",
              "topic": "Diag Meeting 2", "type": 2, "start_time": "2026-11-10T05:30:00Z",
              "timezone": "Asia/Tokyo", "duration": 30, "total_size": 233_000_000u64, "recording_count": 2,
              "recording_files": [
                { "id": "diagfile2a", "meeting_id": "81000000002", "recording_start": "2026-11-10T05:30:00Z",
                  "recording_end": "2026-11-10T06:00:00Z", "file_type": "MP4", "file_extension": "MP4",
                  "file_size": 198_000_000u64, "download_url": "https://diag.invalid/rec/2a.mp4",
                  "status": "completed", "recording_type": "shared_screen_with_speaker_view" },
                { "id": "diagfile2b", "meeting_id": "81000000002", "recording_start": "2026-11-10T05:30:00Z",
                  "recording_end": "2026-11-10T06:00:00Z", "file_type": "M4A", "file_extension": "M4A",
                  "file_size": 35_000_000u64, "download_url": "https://diag.invalid/rec/2b.m4a",
                  "status": "completed", "recording_type": "audio_only" } ] },
            { "uuid": "diagUuid3==", "id": 81000000003u64, "host_id": "diaghost",
              "topic": "Diag Meeting 3", "type": 8, "start_time": "2026-11-21T09:00:00Z",
              "timezone": "Asia/Tokyo", "duration": 90, "total_size": 845_000_000u64, "recording_count": 2,
              "recording_files": [
                { "id": "diagfile3a", "meeting_id": "81000000003", "recording_start": "2026-11-21T09:00:00Z",
                  "recording_end": "2026-11-21T10:30:00Z", "file_type": "MP4", "file_extension": "MP4",
                  "file_size": 745_000_000u64, "download_url": "https://diag.invalid/rec/3a.mp4",
                  "status": "completed", "recording_type": "shared_screen_with_speaker_view" },
                { "id": "diagfile3b", "meeting_id": "81000000003", "recording_start": "2026-11-21T09:00:00Z",
                  "recording_end": "2026-11-21T10:30:00Z", "file_type": "M4A", "file_extension": "M4A",
                  "file_size": 100_000_000u64, "download_url": "https://diag.invalid/rec/3b.m4a",
                  "status": "completed", "recording_type": "audio_only" } ] }
        ]
    });
    serde_json::from_value(json).expect("fake recordings JSON must deserialize")
}

/// 260 文字の認可 URL
pub const AUTH_URL: &str = "https://diag.invalid/oauth/authorize?response_type=code&client_id=diagclient01&state=diagstate123&code_challenge=diagchallenge456&code_challenge_method=S256&redirect_uri=http%3A%2F%2Flocalhost%3A8080%2Fcallback&scope=recording%3Aread+user%3Aread+meeting%3Aread";
/// 認証コード欄に入れる文字列
pub const AUTH_CODE: &str = "diagpaste_Code-0123456789.AbC~xyz";

/// 録画一覧の会議名（先頭の会議）
pub const FIRST_MEETING_CHECKBOX: &str = "Meeting - Diag Meeting 1";

/// 認可 URL を 600 文字に伸ばしたもの（長い URL でもボタンの位置が変わらないことの確認用）
pub fn long_auth_url() -> String {
    let mut url = format!("{AUTH_URL}&padding=");
    url.push_str(&"x".repeat(600 - url.len()));
    assert_eq!(url.len(), 600);
    url
}

/// ダウンロードログの 14 行
pub fn log_lines() -> Vec<String> {
    let mut v = Vec::new();
    for i in 1..=7 {
        v.push(format!("Downloading: diag_file_{i}.mp4"));
        v.push(format!("Completed: diag_file_{i}.mp4"));
    }
    assert_eq!(v.len(), 14);
    v
}

/// 認証済みで資格情報を入力済み（「認証」タブが出る）のアプリ（指定のサービス付き）
fn authenticated_app_with(services: AppServices) -> ZoomDownloaderApp {
    let mut app = ZoomDownloaderApp::new_with_services(services);
    app.set_credentials("diagclient01", "diagsecret02");
    app.set_auth_session(Some(test_session("diag_token")));
    app
}

/// 設定画面（初期状態）
pub fn config_app() -> ZoomDownloaderApp {
    let app = create_test_app();
    assert_eq!(app.current_screen(), &AppScreen::Config);
    app
}

/// 認証コード待ちの認証画面（URL と認証コード入力済み）
pub fn auth_app_with(url: &str, services: AppServices) -> ZoomDownloaderApp {
    let mut app = ZoomDownloaderApp::new_with_services(services);
    app.set_credentials("diagclient01", "diagsecret02");
    app.set_current_screen(AppScreen::Auth);
    app.sender()
        .send(AppMessage::AuthUrlGenerated(url.to_string()))
        .unwrap();
    // 認可コードの欄はコード待ちのときだけあるので、URL を処理してコード待ちにしてから入れる
    app.process_messages_for_test();
    app.set_auth_code(AUTH_CODE);
    app
}

/// 認証コード待ちの認証画面（サービスは何も呼ばれない Mock）
pub fn auth_app(url: &str) -> ZoomDownloaderApp {
    auth_app_with(url, mock_services())
}

/// 録画リスト画面（指定のサービス付き）。会議は選択していない
pub fn recordings_app_with(services: AppServices) -> ZoomDownloaderApp {
    let mut app = authenticated_app_with(services);
    app.set_recordings(Some(fake_recordings()));
    app.set_current_screen(AppScreen::Recordings);
    app
}

/// 録画リスト画面（何も選択していない）
pub fn recordings_app() -> ZoomDownloaderApp {
    recordings_app_with(mock_services())
}

/// ダウンロード中の進捗画面
///
/// 現在のファイルは 37%、ログは 14 行、全体は 4 ファイル中 2 完了（バイト数でちょうど 50%）。
pub fn progress_app() -> ZoomDownloaderApp {
    let mut app = authenticated_app_with(mock_services());
    app.set_recordings(Some(fake_recordings()));
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Progress);
    let send = |event| {
        app.sender()
            .send(AppMessage::DownloadProgress(event))
            .unwrap();
    };
    // ログの 1 行目は現在ファイルの開始、残り 13 行は補足情報で、合計 14 行にする
    send(DownloadProgressEvent::FileStarted {
        file_name: "diag_current.mp4".to_string(),
        total_bytes: Some(100),
    });
    for line in &log_lines()[1..] {
        send(DownloadProgressEvent::Notice(line.clone()));
    }
    send(DownloadProgressEvent::FileProgress {
        file_name: "diag_current.mp4".to_string(),
        bytes_received: 37,
        total_bytes: Some(100),
    });
    send(DownloadProgressEvent::Overall(OverallProgressSnapshot {
        total_files: 4,
        completed_files: 2,
        skipped_files: 0,
        failed_files: 0,
        bytes_received: 500,
        total_bytes: Some(1000),
    }));
    app
}

/// ダウンロード中の進捗画面で、最後に補足のイベントを受け取り、ステータスが `message` になったもの
///
/// `progress_app` の状態に補足（`Notice`）を 1 件足す。補足はステータスとログの末尾の 1 行になる
/// （ログは 15 行になり、`log_lines()` の最後の行はその 1 つ前の行になる）。
pub fn progress_app_with_status(message: &str) -> ZoomDownloaderApp {
    let app = progress_app();
    app.sender()
        .send(AppMessage::DownloadProgress(DownloadProgressEvent::Notice(
            message.to_string(),
        )))
        .unwrap();
    app
}

/// リトライできるエラーを受け取ったエラー画面
pub fn error_app() -> ZoomDownloaderApp {
    error_app_with_message("diag error message")
}

/// リトライできるエラーを、指定のメッセージで受け取ったエラー画面
///
/// メッセージは `Error: <メッセージ>` としてステータスバーにも表示される。
pub fn error_app_with_message(message: &str) -> ZoomDownloaderApp {
    let app = create_test_app();
    app.sender()
        .send(AppMessage::Error(ErrorReport {
            message: message.to_string(),
            kind: ErrorKind::Network,
            retry: Some(RetryAction::Download),
        }))
        .unwrap();
    app
}

/// 4つのタブがすべて表示される設定画面
pub fn all_tabs_app() -> ZoomDownloaderApp {
    let mut app = authenticated_app_with(mock_services());
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Config);
    app
}
