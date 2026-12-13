use super::helpers::{create_test_app, mock_services, run_frame, test_session};
use std::sync::Arc;
/// 状態遷移テスト
///
/// mpscチャネル経由でAppMessageを送信し、
/// process_messages_for_test()後の状態を検証する。
use std::time::{Duration, Instant};
use zoom_video_mover_lib::components::api::{MeetingRecording, RecordingFile, RecordingFileType};
use zoom_video_mover_lib::components::auth::TokenProvider;
use zoom_video_mover_lib::components::download::DownloadControl;
use zoom_video_mover_lib::errors::AppError;
use zoom_video_mover_lib::gui::{
    AppMessage, AppScreen, DownloadProgressEvent, ErrorKind, ErrorReport, OverallProgressSnapshot,
    RetryAction, UiSender, ZoomDownloaderApp, DOWNLOAD_LOG_CAPACITY,
};
use zoom_video_mover_lib::services::{
    DownloadOutcome, DownloadService, MockDownloadService, RecordingService,
};
use zoom_video_mover_lib::RecordingSearchResponse;

fn progress(event: DownloadProgressEvent) -> AppMessage {
    AppMessage::DownloadProgress(event)
}

/// 条件を満たすまでメッセージを処理し続ける（最大5秒）
fn pump_until(app: &mut ZoomDownloaderApp, cond: impl Fn(&ZoomDownloaderApp) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.process_messages_for_test();
        if cond(app) {
            return;
        }
        assert!(Instant::now() < deadline, "condition not reached in time");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 1会議1ファイルの録画リスト
fn one_recording() -> RecordingSearchResponse {
    RecordingSearchResponse {
        from: "2025-01-01".to_string(),
        to: "2025-01-31".to_string(),
        page_count: 1,
        page_size: 30,
        total_records: 1,
        next_page_token: None,
        meetings: vec![MeetingRecording {
            uuid: "uuid-1".to_string(),
            id: 1,
            account_id: String::new(),
            host_id: String::new(),
            topic: "Meeting".to_string(),
            meeting_type: 2,
            start_time: "2025-01-02T00:00:00Z".to_string(),
            timezone: String::new(),
            duration: 10,
            total_size: 100,
            recording_count: 1,
            recording_files: vec![RecordingFile {
                id: "f1".to_string(),
                meeting_id: "1".to_string(),
                recording_start: String::new(),
                recording_end: String::new(),
                file_type: RecordingFileType::MP4,
                file_extension: "MP4".to_string(),
                file_size: 100,
                play_url: None,
                download_url: "https://example.invalid/f1".to_string(),
                status: String::new(),
                recording_type: String::new(),
            }],
        }],
    }
}

/// ダウンロードを開始できる状態のアプリを作る
fn app_ready_to_download(download: MockDownloadService) -> ZoomDownloaderApp {
    let mut services = mock_services();
    services.download_service = std::sync::Arc::new(download);
    let mut app = ZoomDownloaderApp::new_with_services(services);
    app.set_auth_session(Some(test_session("token")));
    app.set_recordings(Some(one_recording()));
    app.select_recording("uuid-1");
    app.set_output_dir("unused-by-mock");
    app.set_current_screen(AppScreen::Recordings);
    app
}

/// ST-001: AuthUrlGenerated処理
#[test]
fn st001_auth_url_generated_sets_state() {
    let mut app = create_test_app();
    let url = "https://zoom.us/oauth/authorize?client_id=test".to_string();

    app.sender()
        .send(AppMessage::AuthUrlGenerated(url.clone()))
        .unwrap();
    app.process_messages_for_test();

    assert!(app.is_authenticating());
    assert!(app.status_message().contains("Auth URL generated"));
}

/// ST-002: AuthComplete処理
#[test]
fn st002_auth_complete_sets_token_and_screen() {
    let mut app = create_test_app();
    assert!(!app.is_authenticated());

    app.sender()
        .send(AppMessage::AuthComplete(test_session(
            "test_access_token_12345",
        )))
        .unwrap();
    app.process_messages_for_test();

    assert!(app.is_authenticated());
    assert_eq!(app.current_screen(), &AppScreen::Recordings);
    assert!(!app.is_authenticating());
}

/// ST-003: RecordingsLoaded処理
#[test]
fn st003_recordings_loaded_sets_recordings() {
    let mut app = create_test_app();
    let recordings = RecordingSearchResponse {
        from: "2025-01-01".to_string(),
        to: "2025-01-31".to_string(),
        page_count: 1,
        page_size: 30,
        total_records: 0,
        next_page_token: None,
        meetings: vec![],
    };

    app.sender()
        .send(AppMessage::RecordingsLoaded(recordings))
        .unwrap();
    app.process_messages_for_test();

    assert!(app.recordings().is_some());
    assert!(app.status_message().contains("Recordings loaded"));
}

/// ST-004: DownloadProgress処理（開始イベントはログ1行になり、画面は切り替えない）
#[test]
fn st004_download_progress_updates_state() {
    let mut app = create_test_app();
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Progress);

    app.sender()
        .send(progress(DownloadProgressEvent::FileStarted {
            file_name: "a.mp4".to_string(),
            total_bytes: Some(100),
        }))
        .unwrap();
    app.process_messages_for_test();

    assert_eq!(app.current_screen(), &AppScreen::Progress);
    assert_eq!(app.download_progress_log(), vec!["Downloading: a.mp4"]);
    assert_eq!(app.current_file(), Some("a.mp4"));
}

/// ST-005: DownloadComplete処理
#[test]
fn st005_download_complete_resets_state() {
    let mut app = create_test_app();
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Progress);

    let files = vec!["file1.mp4".to_string(), "file2.mp4".to_string()];
    app.sender()
        .send(AppMessage::DownloadComplete(files))
        .unwrap();
    app.process_messages_for_test();

    assert!(!app.is_downloading());
    assert_eq!(app.current_screen(), &AppScreen::Recordings);
    assert!(app.status_message().contains("2 files"));
}

/// ST-006: Error処理
#[test]
fn st006_error_resets_flags_and_shows_error() {
    let mut app = create_test_app();
    app.set_is_authenticating(true);
    app.set_is_downloading(true);

    let err = "Test error occurred".to_string();
    app.sender()
        .send(AppMessage::Error(ErrorReport::general(err.clone())))
        .unwrap();
    app.process_messages_for_test();

    assert!(!app.is_authenticating());
    assert!(!app.is_downloading());
    assert_eq!(app.error_message(), err);
    assert_eq!(app.current_screen(), &AppScreen::Error);
}

/// ST-007: 一時停止（ダウンロード中のみ有効）
#[test]
fn st007_download_paused_sets_flag() {
    let mut app = create_test_app();

    app.pause_download();
    assert!(!app.is_download_paused(), "not downloading: no-op");

    app.set_is_downloading(true);
    app.pause_download();
    assert!(app.is_download_paused());
}

/// ST-008: 再開
#[test]
fn st008_download_resumed_clears_flag() {
    let mut app = create_test_app();
    app.set_is_downloading(true);

    app.pause_download();
    assert!(app.is_download_paused());

    app.resume_download();
    assert!(!app.is_download_paused());
}

/// ST-009: DownloadCancelled処理
#[test]
fn st009_download_cancelled_resets_state() {
    let mut app = create_test_app();
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Progress);

    app.sender()
        .send(AppMessage::DownloadCancelled(vec![]))
        .unwrap();
    app.process_messages_for_test();

    assert!(!app.is_downloading());
    assert!(!app.is_download_paused());
    assert_eq!(app.current_screen(), &AppScreen::Recordings);
}

/// ST-010: LogExported処理
#[test]
fn st010_log_exported_updates_status() {
    let mut app = create_test_app();
    let filepath = "/tmp/zoom_log_20250101.txt".to_string();

    app.sender()
        .send(AppMessage::LogExported(filepath.clone()))
        .unwrap();
    app.process_messages_for_test();

    assert!(app.status_message().contains("Log exported successfully"));
    assert!(app.status_message().contains(&filepath));
}

/// ST-011: Error後にauth/download状態リセット
#[test]
fn st011_error_resets_both_auth_and_download() {
    let mut app = create_test_app();
    app.set_is_authenticating(true);
    app.set_is_downloading(true);

    app.sender()
        .send(AppMessage::Error(ErrorReport::general("test")))
        .unwrap();
    app.process_messages_for_test();

    assert!(!app.is_authenticating());
    assert!(!app.is_downloading());
}

/// ST-012: SearchProgress処理
#[test]
fn st012_search_progress_updates_status() {
    let mut app = create_test_app();
    app.set_is_searching(true);

    let msg = "録画データを取得中... (1/3)".to_string();
    app.sender()
        .send(AppMessage::SearchProgress(msg.clone()))
        .unwrap();
    app.process_messages_for_test();

    assert!(app.is_searching()); // 検索中フラグは維持される
    assert_eq!(app.status_message(), msg);
}

/// ST-013: SearchProgress後にRecordingsLoadedでis_searchingがリセットされる
#[test]
fn st013_recordings_loaded_resets_is_searching() {
    let mut app = create_test_app();
    app.set_is_searching(true);

    let recordings = RecordingSearchResponse {
        from: "2025-01-01".to_string(),
        to: "2025-01-31".to_string(),
        page_count: 1,
        page_size: 30,
        total_records: 0,
        next_page_token: None,
        meetings: vec![],
    };

    app.sender()
        .send(AppMessage::RecordingsLoaded(recordings))
        .unwrap();
    app.process_messages_for_test();

    assert!(!app.is_searching()); // 検索完了でリセット
    assert!(app.recordings().is_some());
}

/// ST-014: Error時にis_searchingがリセットされる
#[test]
fn st014_error_resets_is_searching() {
    let mut app = create_test_app();
    app.set_is_searching(true);

    app.sender()
        .send(AppMessage::Error(ErrorReport::general("search failed")))
        .unwrap();
    app.process_messages_for_test();

    assert!(!app.is_searching()); // エラー時もリセット
}

/// ST-015: 連続メッセージ処理
#[test]
fn st015_sequential_messages_maintain_consistency() {
    let mut app = create_test_app();

    // 認証完了 → 録画ロード → ダウンロード開始 → ダウンロード完了
    app.sender()
        .send(AppMessage::AuthComplete(test_session("token")))
        .unwrap();
    app.sender()
        .send(AppMessage::RecordingsLoaded(RecordingSearchResponse {
            from: "2025-01-01".to_string(),
            to: "2025-01-31".to_string(),
            page_count: 1,
            page_size: 30,
            total_records: 1,
            next_page_token: None,
            meetings: vec![],
        }))
        .unwrap();
    app.sender()
        .send(progress(DownloadProgressEvent::Notice(
            "Starting...".to_string(),
        )))
        .unwrap();
    app.sender()
        .send(AppMessage::DownloadComplete(vec!["a.mp4".to_string()]))
        .unwrap();

    app.process_messages_for_test();

    // 最終的にRecordings画面に戻り、ダウンロード完了状態
    assert_eq!(app.current_screen(), &AppScreen::Recordings);
    assert!(app.is_authenticated());
    assert!(app.recordings().is_some());
    assert!(!app.is_downloading());
    assert!(app.status_message().contains("1 files"));
}

/// ST-016: 型付き進捗イベントからファイル進捗・全体進捗・現在ファイルが導出される
#[test]
fn st016_typed_progress_updates_percentages_and_current_file() {
    let mut app = create_test_app();
    app.set_is_downloading(true);
    let tx = app.sender().clone();

    tx.send(progress(DownloadProgressEvent::Overall(
        OverallProgressSnapshot {
            total_files: 2,
            total_bytes: Some(400),
            ..Default::default()
        },
    )))
    .unwrap();
    tx.send(progress(DownloadProgressEvent::FileStarted {
        file_name: "a.mp4".to_string(),
        total_bytes: Some(200),
    }))
    .unwrap();
    tx.send(progress(DownloadProgressEvent::FileProgress {
        file_name: "a.mp4".to_string(),
        bytes_received: 50,
        total_bytes: Some(200),
    }))
    .unwrap();
    tx.send(progress(DownloadProgressEvent::Overall(
        OverallProgressSnapshot {
            total_files: 2,
            bytes_received: 100,
            total_bytes: Some(400),
            ..Default::default()
        },
    )))
    .unwrap();
    app.process_messages_for_test();

    assert_eq!(app.current_file(), Some("a.mp4"));
    assert_eq!(app.current_file_progress(), Some(0.25));
    assert_eq!(app.overall_progress(), 0.25);
    // 進捗更新・全体更新はログ行を増やさない
    assert_eq!(app.download_progress_log(), vec!["Downloading: a.mp4"]);

    // 2ファイル目開始 → 現在ファイルが切り替わる。1ファイル目完了後も2ファイル目が現在ファイル
    tx.send(progress(DownloadProgressEvent::FileStarted {
        file_name: "b.mp4".to_string(),
        total_bytes: Some(200),
    }))
    .unwrap();
    tx.send(progress(DownloadProgressEvent::FileCompleted {
        file_name: "a.mp4".to_string(),
        path: "out/a.mp4".to_string(),
    }))
    .unwrap();
    tx.send(progress(DownloadProgressEvent::Overall(
        OverallProgressSnapshot {
            total_files: 2,
            completed_files: 1,
            bytes_received: 300,
            total_bytes: Some(400),
            ..Default::default()
        },
    )))
    .unwrap();
    app.process_messages_for_test();

    assert_eq!(app.current_file(), Some("b.mp4"));
    assert_eq!(app.current_file_progress(), Some(0.0));
    assert_eq!(app.overall_progress(), 0.75);
    assert_eq!(
        app.download_progress_log(),
        vec![
            "Downloading: a.mp4",
            "Downloading: b.mp4",
            "Completed: out/a.mp4"
        ]
    );
}

/// ST-017: 総バイト数が不明な場合は終了ファイル数で全体進捗を計算する
#[test]
fn st017_overall_progress_falls_back_to_file_count() {
    let snapshot = OverallProgressSnapshot {
        total_files: 4,
        completed_files: 1,
        skipped_files: 1,
        failed_files: 1,
        bytes_received: 999,
        total_bytes: None,
    };
    assert_eq!(snapshot.fraction(), 0.75);
    assert_eq!(OverallProgressSnapshot::default().fraction(), 0.0);
}

/// ST-018: ダウンロードログは上限行数で打ち切られ、新しい行が残る
#[test]
fn st018_download_log_is_capped() {
    let mut app = create_test_app();
    app.set_is_downloading(true);
    for i in 0..DOWNLOAD_LOG_CAPACITY + 500 {
        app.sender()
            .send(progress(DownloadProgressEvent::Notice(format!(
                "line {}",
                i
            ))))
            .unwrap();
    }
    app.process_messages_for_test();

    let log = app.download_progress_log();
    assert_eq!(log.len(), DOWNLOAD_LOG_CAPACITY);
    assert_eq!(log.first().unwrap(), "line 500");
    assert_eq!(
        log.last().unwrap(),
        &format!("line {}", DOWNLOAD_LOG_CAPACITY + 499)
    );
}

/// ST-019: 開始時に1回だけ進捗画面へ切り替わり、以降の進捗メッセージでは画面が変わらない
#[test]
fn st019_progress_messages_do_not_change_screen_after_start() {
    let mut download = MockDownloadService::new();
    download.expect_download_files().times(1).returning(
        |_, _, _, _, sender: UiSender, control: DownloadControl| {
            sender.send(AppMessage::DownloadProgress(
                DownloadProgressEvent::FileStarted {
                    file_name: "a.mp4".to_string(),
                    total_bytes: Some(100),
                },
            ));
            // GUI側が画面を切り替えるまで待ってから残りを送る
            let deadline = Instant::now() + Duration::from_secs(5);
            while !control.is_paused() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            for bytes in [10, 50, 90] {
                sender.send(AppMessage::DownloadProgress(
                    DownloadProgressEvent::FileProgress {
                        file_name: "a.mp4".to_string(),
                        bytes_received: bytes,
                        total_bytes: Some(100),
                    },
                ));
            }
            // GUI側が進捗を確認して再開するまで終了しない
            while control.is_paused() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(DownloadOutcome::Completed(vec!["a.mp4".to_string()]))
        },
    );
    let mut app = app_ready_to_download(download);

    app.start_download();
    assert_eq!(app.current_screen(), &AppScreen::Progress);
    pump_until(&mut app, |a| a.current_file() == Some("a.mp4"));

    // 利用者が別タブへ移動した後は、進捗が届いても画面を奪わない
    app.set_current_screen(AppScreen::Config);
    app.pause_download(); // モックに続きの送信を合図する
    pump_until(&mut app, |a| a.current_file_progress() == Some(0.9));
    assert_eq!(app.current_screen(), &AppScreen::Config);

    app.resume_download();
    pump_until(&mut app, |a| !a.is_downloading());
    assert_eq!(app.current_screen(), &AppScreen::Config);
    assert!(app.status_message().contains("1 files"));
}

/// ST-020: キャンセルはワーカーへ届き、キャンセル完了で「キャンセル済み」状態になる
#[test]
fn st020_cancel_reaches_worker_and_ends_cancelled() {
    let mut download = MockDownloadService::new();
    download.expect_download_files().times(1).returning(
        |_, _, _, _, _sender: UiSender, control: DownloadControl| {
            // 実サービス同様、キャンセルされるまでブロックする
            let deadline = Instant::now() + Duration::from_secs(5);
            while !control.is_cancelled() {
                assert!(Instant::now() < deadline, "cancel never reached the worker");
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(DownloadOutcome::Cancelled(vec![]))
        },
    );
    let mut app = app_ready_to_download(download);

    app.start_download();
    assert!(app.is_downloading());

    app.cancel_download();
    assert!(app.is_cancelling());
    assert!(
        app.is_downloading(),
        "stays downloading until the worker stops"
    );

    pump_until(&mut app, |a| !a.is_downloading());
    assert!(!app.is_cancelling());
    assert!(!app.is_download_paused());
    assert_eq!(app.current_screen(), &AppScreen::Recordings);
    assert!(
        app.status_message().contains("cancelled"),
        "{}",
        app.status_message()
    );
    assert!(!app.status_message().contains("completed"));
}

/// ST-021: エラー種別は型から判定され、メッセージの文字列には依存しない
#[test]
fn st021_error_kind_uses_typed_error() {
    let auth = AppError::authentication("expired", None::<std::io::Error>);
    assert_eq!(
        ErrorReport::from_error("x", &auth, None).kind,
        ErrorKind::Authentication
    );
    let io = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
    assert_eq!(
        ErrorReport::from_error("x", &io, None).kind,
        ErrorKind::FileSystem
    );
    let net = AppError::network::<std::io::Error>("timeout", None);
    assert_eq!(
        ErrorReport::from_error("x", &net, None).kind,
        ErrorKind::Network
    );
    // 文字列に "auth" を含んでも型が不明なら一般エラー
    let plain: Box<dyn std::error::Error + Send + Sync> = "auth file network".into();
    assert_eq!(
        ErrorReport::from_error("x", &*plain, None).kind,
        ErrorKind::General
    );
}

/// ST-022: エラー画面のリトライは失敗したダウンロードを再実行する
#[test]
fn st022_retry_reruns_failed_download() {
    let mut download = MockDownloadService::new();
    let mut calls = 0;
    download
        .expect_download_files()
        .times(2)
        .returning(move |_, _, _, _, _, _| {
            calls += 1;
            if calls == 1 {
                Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "denied",
                )))
            } else {
                Ok(DownloadOutcome::Completed(vec!["a.mp4".to_string()]))
            }
        });
    let mut app = app_ready_to_download(download);

    app.start_download();
    pump_until(&mut app, |a| a.current_screen() == &AppScreen::Error);
    assert_eq!(app.error_kind(), ErrorKind::FileSystem);
    assert_eq!(app.error_retry(), Some(RetryAction::Download));

    app.retry_last_operation();
    assert!(app.is_downloading());
    assert_eq!(app.current_screen(), &AppScreen::Progress);
    pump_until(&mut app, |a| !a.is_downloading());
    assert!(app.status_message().contains("Download completed: 1 files"));
    assert_eq!(app.error_message(), "");
}

/// ST-023: 設定済みフラグは描画ではなく資格情報の編集・読込で更新される
#[test]
fn st023_config_loaded_follows_credentials() {
    let mut app = create_test_app();
    app.set_credentials("id", "secret");
    assert!(
        !app.config_loaded(),
        "rendering/setting fields alone does not flip it"
    );
    app.on_credentials_edited();
    assert!(app.config_loaded());
    app.set_credentials("id", "");
    app.on_credentials_edited();
    assert!(!app.config_loaded());
}

/// ST-024: AI要約の権限警告は保持され、録画読込後のステータスに反映される
#[test]
fn st024_search_warning_is_kept_once() {
    let mut app = create_test_app();
    app.set_is_searching(true);
    app.sender()
        .send(AppMessage::SearchWarning("403".to_string()))
        .unwrap();
    app.sender()
        .send(AppMessage::RecordingsLoaded(one_recording()))
        .unwrap();
    app.process_messages_for_test();

    assert_eq!(app.search_warning(), Some("403"));
    assert!(app.status_message().contains("with warnings"));
}

/// ダウンロード処理の途中でパニックするダウンロードサービス（パニック注入用）
struct PanickingDownloadService;

impl DownloadService for PanickingDownloadService {
    fn download_files(
        &self,
        _token_provider: Arc<dyn TokenProvider>,
        _recordings: &RecordingSearchResponse,
        _selected_recordings: &[String],
        _output_dir: &str,
        sender: UiSender,
        _control: DownloadControl,
    ) -> Result<DownloadOutcome, Box<dyn std::error::Error + Send + Sync>> {
        sender.send(progress(DownloadProgressEvent::FileStarted {
            file_name: "a.mp4".to_string(),
            total_bytes: Some(10),
        }));
        panic!("injected download panic");
    }
}

/// 検索の途中でパニックする録画取得サービス（パニック注入用）
struct PanickingRecordingService;

impl RecordingService for PanickingRecordingService {
    fn get_recordings(
        &self,
        _token_provider: Arc<dyn TokenProvider>,
        _user_id: &str,
        _from_date: &str,
        _to_date: &str,
        _progress_sender: UiSender,
    ) -> Result<RecordingSearchResponse, Box<dyn std::error::Error + Send + Sync>> {
        panic!("injected search panic");
    }
}

/// ST-025: ダウンロード処理がパニックしてもエラーが届き、ダウンロード中の状態から抜けること
#[test]
fn st025_download_panic_reports_error_and_leaves_downloading() {
    let mut services = mock_services();
    services.download_service = Arc::new(PanickingDownloadService);
    let mut app = ZoomDownloaderApp::new_with_services(services);
    app.set_auth_session(Some(test_session("token")));
    app.set_recordings(Some(one_recording()));
    app.select_recording("uuid-1");
    app.set_output_dir("unused-by-mock");

    app.start_download();
    assert!(app.is_downloading());
    pump_until(&mut app, |a| a.current_screen() == &AppScreen::Error);

    assert!(!app.is_downloading());
    assert!(!app.is_download_paused());
    assert!(!app.is_cancelling());
    assert_eq!(app.current_file(), None);
    assert!(
        app.error_message().contains("Download error")
            && app.error_message().contains("injected download panic"),
        "{}",
        app.error_message()
    );
    assert_eq!(app.error_retry(), Some(RetryAction::Download));
}

/// ST-026: 検索処理がパニックしてもエラーが届き、検索中の状態から抜けること
#[test]
fn st026_search_panic_reports_error_and_leaves_searching() {
    let mut services = mock_services();
    services.recording_service = Arc::new(PanickingRecordingService);
    let mut app = ZoomDownloaderApp::new_with_services(services);
    app.set_auth_session(Some(test_session("token")));
    app.set_current_screen(AppScreen::Recordings);
    // 録画リスト画面を1回描画して検索期間の既定値を入れる
    let ctx = egui::Context::default();
    run_frame(&ctx, &mut app, egui::RawInput::default()).drop_without_applying_deltas();

    // 検索の失敗をリトライする経路で検索を開始する
    app.sender()
        .send(AppMessage::Error(ErrorReport {
            message: "previous failure".to_string(),
            kind: ErrorKind::Network,
            retry: Some(RetryAction::FetchRecordings),
        }))
        .unwrap();
    app.process_messages_for_test();
    app.retry_last_operation();
    assert!(app.is_searching());
    pump_until(&mut app, |a| a.current_screen() == &AppScreen::Error);

    assert!(!app.is_searching());
    assert!(
        app.error_message().contains("injected search panic"),
        "{}",
        app.error_message()
    );
    assert_eq!(app.error_retry(), Some(RetryAction::FetchRecordings));
}

/// ST-027: ウィンドウが非表示の間も、メッセージが状態に反映されること
///
/// eframe はウィンドウが最小化・非表示の間、egui のパスを実行せず `Context::run_logic` で
/// `App::logic` だけを呼ぶ（`App::ui` は呼ばれない）。同じ経路で `update_logic` だけを実行し、
/// ダウンロードの完了が処理されることを確かめる。
#[test]
fn st027_messages_are_applied_while_window_is_hidden() {
    let mut app = create_test_app();
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Progress);
    app.sender()
        .send(AppMessage::DownloadComplete(vec!["a.mp4".to_string()]))
        .unwrap();

    let ctx = egui::Context::default();
    let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| app.update_logic(ctx));

    assert!(!app.is_downloading());
    assert_eq!(app.current_screen(), &AppScreen::Recordings);
}
