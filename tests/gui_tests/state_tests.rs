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
    DownloadOutcome, DownloadService, MockDownloadService, RecordingService, Selection,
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

/// 認証 URL を受け取って、コード待ち（認証中）にする
fn await_code(app: &mut ZoomDownloaderApp) {
    app.sender()
        .send(AppMessage::AuthUrlGenerated(
            "https://zoom.us/oauth/authorize?client_id=test".to_string(),
        ))
        .unwrap();
    app.process_messages_for_test();
    assert!(app.is_authenticating());
}

/// 指定の操作のエラーを受け取って処理する（ステータスは確かめない）
fn send_error_from(app: &mut ZoomDownloaderApp, message: &str, retry: Option<RetryAction>) {
    app.sender()
        .send(AppMessage::Error(ErrorReport {
            message: message.to_string(),
            kind: ErrorKind::Network,
            retry,
        }))
        .unwrap();
    app.process_messages_for_test();
}

/// ダウンロードを開始できる状態のアプリを作る
fn app_ready_to_download(download: MockDownloadService) -> ZoomDownloaderApp {
    let mut services = mock_services();
    services.download_service = std::sync::Arc::new(download);
    let mut app = ZoomDownloaderApp::new_with_services(services);
    app.set_auth_session(Some(test_session("token")));
    app.set_recordings(Some(one_recording()));
    app.select_recording(Selection::Meeting {
        uuid: "uuid-1".to_string(),
    });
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
///
/// 進捗画面から戻る先は、認証済みなら録画リストの画面、そうでなければ認証画面
/// （以前は認証の有無によらず録画リストの画面にしていた。未認証で録画リストの画面になるのは反例 9。
/// Lean: `AppDesign.finishBatch`、`finish_on_progress_without_session`）。
#[test]
fn st005_download_complete_resets_state() {
    for (signed_in, expected) in [(true, AppScreen::Recordings), (false, AppScreen::Auth)] {
        let mut app = create_test_app();
        if signed_in {
            app.set_auth_session(Some(test_session("token")));
        }
        app.set_is_downloading(true);
        app.set_current_screen(AppScreen::Progress);

        let files = vec!["file1.mp4".to_string(), "file2.mp4".to_string()];
        app.sender()
            .send(AppMessage::DownloadComplete(files))
            .unwrap();
        app.process_messages_for_test();

        assert!(!app.is_downloading());
        assert_eq!(app.current_screen(), &expected, "認証済み: {signed_in}");
        assert!(app.status_message().contains("2 files"));
    }
}

/// ST-006: Error処理（ダウンロードのエラー）
///
/// 以前は種類不明のエラー（`ErrorReport::general`）で確かめていたが、エラーはどの操作のエラーか
/// （`retry`）で扱いを分けるようになったので、ダウンロードのエラーで確かめる
/// （Lean: `AppDesign.onError`。種類不明のエラーは ST-034）。
///
/// 以前はコード待ちも解けることを期待していたが、エラーは認証の状態を変えないようにした
/// （コード待ちのまま、同じ認証 URL のフローで続けられる。Lean: `onError_keeps_auth`）。
#[test]
fn st006_error_resets_flags_and_shows_error() {
    let mut app = create_test_app();
    await_code(&mut app);
    app.set_is_downloading(true);

    let err = "Test error occurred";
    send_error_from(&mut app, err, Some(RetryAction::Download));

    assert!(app.is_authenticating(), "エラーでコード待ちは解けない");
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
///
/// 録画リストの画面へ戻ることを確かめるので、認証済みにする（未認証なら認証画面へ戻る。ST-005）
#[test]
fn st009_download_cancelled_resets_state() {
    let mut app = create_test_app();
    app.set_auth_session(Some(test_session("token")));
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

/// ST-011: Error で解けるのは、そのエラーの操作だけ
///
/// ダウンロードを終わらせるのは、ダウンロードのエラーだけ。コード待ちは、どの操作のエラーでも解けない
/// （以前は種類不明のエラーで両方が解けることを確かめ、その後はコード待ちがどのエラーでも解けることを
/// 確かめていた。エラーは認証の状態を変えないようにしたので、コード待ちのままであることを確かめる。
/// Lean: `AppDesign.onError`、`onError_download`、`onError_keeps_auth`）。
#[test]
fn st011_error_resets_only_its_own_operation() {
    let mut app = create_test_app();
    await_code(&mut app);
    app.set_is_downloading(true);
    send_error_from(&mut app, "test", Some(RetryAction::Download));
    assert!(app.is_authenticating(), "エラーでコード待ちは解けない");
    assert!(!app.is_downloading());

    // 検索のエラーは、ダウンロードを終わらせない（コード待ちも解けない）
    let mut app = create_test_app();
    await_code(&mut app);
    app.set_is_downloading(true);
    send_error_from(&mut app, "test", Some(RetryAction::FetchRecordings));
    assert!(app.is_authenticating(), "エラーでコード待ちは解けない");
    assert!(app.is_downloading());
    assert!(
        app.download_control_state().is_some(),
        "ハンドルを持ったまま"
    );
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

/// ST-014: 検索のエラーでis_searchingがリセットされる
///
/// 検索中を解くのは検索のエラーだけ（以前は種類不明のエラーで確かめていた。Lean: `onError_searching`）。
#[test]
fn st014_error_resets_is_searching() {
    let mut app = create_test_app();
    app.set_is_searching(true);
    send_error_from(
        &mut app,
        "search failed",
        Some(RetryAction::FetchRecordings),
    );
    assert!(!app.is_searching()); // エラー時もリセット

    // ほかの操作のエラーでは、検索中のまま（結果はまだ届く）
    let mut app = create_test_app();
    app.set_is_searching(true);
    send_error_from(&mut app, "download failed", Some(RetryAction::Download));
    assert!(app.is_searching());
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

/// ST-023: 「認証」タブは、資格情報（Client ID と Secret）がともに空でないときだけ出る
///
/// 以前は「設定済み」のフラグ（`config_loaded`）を持ち、編集・読込のときに更新していた。
/// フラグが資格情報と食い違う（反例 8）ので、フラグをなくし、描画のたびに資格情報から決めるようにした
/// （Lean: `AppState.enabled` の `.clickTab .auth`）。
#[test]
fn st023_auth_tab_follows_credentials() {
    let auth_tab = |app: &mut ZoomDownloaderApp| {
        let m = super::layout::Probe::new().frames(app, 2);
        m.count(egui::accesskit::Role::Button, "認証") > 0
    };
    let mut app = create_test_app();
    assert!(!auth_tab(&mut app));
    app.set_credentials("id", "secret");
    assert!(auth_tab(&mut app));
    app.set_credentials("id", "");
    assert!(!auth_tab(&mut app));
    app.set_credentials("", "secret");
    assert!(!auth_tab(&mut app));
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
        _selected_recordings: &[Selection],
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
    app.select_recording(Selection::Meeting {
        uuid: "uuid-1".to_string(),
    });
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
    // 録画リストの画面へ戻ることを確かめるので、認証済みにする（未認証なら認証画面へ戻る。ST-005）
    app.set_auth_session(Some(test_session("token")));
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

/// ステータスバーを描画するフレームを回して、ボタン（ラベルが `text`）を押す
fn click_button(app: &mut ZoomDownloaderApp, text: &str) {
    let mut probe = super::layout::Probe::new();
    let m = probe.frames(app, 6);
    let rect = m.button(text);
    probe.click(app, rect.center());
    probe.frames(app, 2);
}

/// ST-028: ステータスの種類はメッセージ自身が持ち、エラー画面の出入りで変わらないこと
///
/// (a) エラーを受け取ると、ステータスはエラー（`Error:` で始まる）になる。
/// (b) 「設定に戻る」を押して `error_message` が消えても、ステータスはエラーのまま。
///     その後の通常のメッセージ（`SearchProgress`）で、エラーではなくなる。
#[test]
fn st028_status_kind_follows_the_message_not_the_error_screen() {
    // (a)
    let mut app = super::fixtures::error_app();
    app.process_messages_for_test();
    assert!(app.status_message().starts_with("Error:"));
    assert!(
        app.status_is_error(),
        "(a) エラーを受け取ってもエラー扱いでない"
    );

    // (b)
    click_button(&mut app, "設定に戻る");
    assert_eq!(app.current_screen(), &AppScreen::Config);
    assert!(app.status_message().starts_with("Error:"));
    assert!(
        app.status_is_error(),
        "(b) 「設定に戻る」の後、Error: のメッセージがエラー扱いでなくなった"
    );
    app.sender()
        .send(AppMessage::SearchProgress("searching".into()))
        .unwrap();
    app.process_messages_for_test();
    assert!(
        !app.status_is_error(),
        "(b) 通常のメッセージがエラー扱いのまま"
    );
}

/// ST-028(c): タブでエラー画面を離れた後の通常のメッセージは、エラーとして扱われないこと
///
/// エラーの内容はエラー画面が持つので、タブで離れると消える（以前は `error_message` が残っていた）。
/// ステータスの `Error:` は、次のメッセージまで残る。
#[test]
fn st028_normal_message_after_leaving_the_error_screen_by_tab_is_not_an_error() {
    let mut app = super::fixtures::error_app();
    app.process_messages_for_test();
    app.set_current_screen(AppScreen::Config);
    assert!(
        app.error_message().is_empty(),
        "エラーの内容はエラー画面と一緒に消える"
    );
    assert!(
        app.status_is_error(),
        "前提: ステータスはエラーのまま残っているはず"
    );
    app.sender()
        .send(AppMessage::SearchProgress("searching".into()))
        .unwrap();
    app.process_messages_for_test();
    assert!(
        !app.status_is_error(),
        "(c) エラー画面をタブで離れた後の通常のメッセージがエラー扱い"
    );
}

/// ステータスバーに描画されたメッセージの色
fn painted_status_color(app: &mut ZoomDownloaderApp) -> egui::Color32 {
    let m = super::layout::Probe::new().frames(app, 2);
    m.text_color(app.status_message())
}

/// ST-028（描画）: 「設定に戻る」の後、`Error:` のメッセージはエラーの色で描画されること
#[test]
fn st028_error_status_is_painted_in_the_error_color_after_back_to_config() {
    let mut app = create_test_app();
    let ready = painted_status_color(&mut app);
    assert!(!app.status_is_error());
    assert_eq!(ready, app.status_color());

    let mut app = super::fixtures::error_app();
    app.process_messages_for_test();
    click_button(&mut app, "設定に戻る");
    let painted = painted_status_color(&mut app);
    assert!(app.status_message().starts_with("Error:"));
    assert!(app.error_message().is_empty());
    assert!(app.status_is_error());
    assert_eq!(painted, app.status_color());
    assert_ne!(painted, ready);
}

/// ST-028（描画）: タブでエラー画面を離れた後の通常のメッセージは、通常の色で描画されること
#[test]
fn st028_normal_status_is_painted_in_the_normal_color_after_leaving_the_error_screen_by_tab() {
    let mut app = create_test_app();
    let ready = painted_status_color(&mut app);

    let mut app = super::fixtures::error_app();
    app.process_messages_for_test();
    app.set_current_screen(AppScreen::Config);
    app.sender()
        .send(AppMessage::SearchProgress("searching".into()))
        .unwrap();
    app.process_messages_for_test();
    assert!(app.error_message().is_empty());
    assert!(!app.status_is_error());
    let painted = painted_status_color(&mut app);
    assert_eq!(painted, ready);
    assert_eq!(painted, app.status_color());
}

/// ST-029(1): 日付の入力エラー（3種）はエラーとして表示されること
#[test]
fn st029_invalid_date_is_an_error() {
    let cases = [
        ("2026-13-99", "2026-01-31", "エラー: 開始日の形式が不正です"),
        ("2026-01-01", "not-a-date", "エラー: 終了日の形式が不正です"),
        (
            "2026-02-01",
            "2026-01-31",
            "エラー: 開始日は終了日以前にしてください",
        ),
    ];
    for (from, to, prefix) in cases {
        let mut app = super::fixtures::recordings_app_with(mock_services());
        app.set_search_dates(from, to);
        click_button(&mut app, "検索実行");
        assert!(
            app.status_message().starts_with(prefix),
            "{from} / {to}: {}",
            app.status_message()
        );
        assert!(
            app.status_is_error(),
            "{from} / {to}: {}",
            app.status_message()
        );
    }
}

/// ST-029(2): 設定の保存の失敗はエラー、成功は通常のメッセージとして表示されること
#[test]
fn st029_config_save_result_kind() {
    use zoom_video_mover_lib::services::MockConfigService;
    for (fail, expected, is_error) in [
        (true, "Failed to save configuration", true),
        (false, "Configuration saved", false),
    ] {
        let mut config = MockConfigService::new();
        config.expect_save_config().returning(move |_, _| {
            if fail {
                Err("disk full".into())
            } else {
                Ok(())
            }
        });
        let mut services = mock_services();
        services.config_service = Box::new(config);
        let mut app = ZoomDownloaderApp::new_with_services(services);
        assert_eq!(app.current_screen(), &AppScreen::Config);
        click_button(&mut app, "設定を保存");
        assert!(
            app.status_message().contains(expected),
            "{}",
            app.status_message()
        );
        assert_eq!(app.status_is_error(), is_error, "{}", app.status_message());
    }
}

/// ST-029(3): ダウンロードの失敗を知らせる進捗行だけがエラーで、次の進捗行で通常に戻ること
#[test]
fn st029_file_failed_progress_is_an_error() {
    let mut app = create_test_app();
    app.sender()
        .send(progress(DownloadProgressEvent::FileFailed {
            file_name: "a.mp4".into(),
            error: "boom".into(),
        }))
        .unwrap();
    app.process_messages_for_test();
    assert!(app.status_message().starts_with("Failed"));
    assert!(app.status_is_error());

    app.sender()
        .send(progress(DownloadProgressEvent::FileStarted {
            file_name: "b.mp4".into(),
            total_bytes: None,
        }))
        .unwrap();
    app.process_messages_for_test();
    assert!(!app.status_is_error());
}

/// ST-029(4): 失敗があるダウンロード完了だけがエラーで表示されること
#[test]
fn st029_download_complete_with_failures_is_an_error() {
    for (failed_files, is_error) in [(1, true), (0, false)] {
        let mut app = create_test_app();
        app.sender()
            .send(progress(DownloadProgressEvent::Overall(
                OverallProgressSnapshot {
                    total_files: 2,
                    completed_files: 2 - failed_files,
                    skipped_files: 0,
                    failed_files,
                    bytes_received: 0,
                    total_bytes: None,
                },
            )))
            .unwrap();
        app.sender()
            .send(AppMessage::DownloadComplete(vec!["a".into()]))
            .unwrap();
        app.process_messages_for_test();
        assert_eq!(app.status_is_error(), is_error, "{}", app.status_message());
        assert_eq!(
            app.status_message().contains("(1 failed)"),
            is_error,
            "{}",
            app.status_message()
        );
    }
}

/// ST-029(5): 検索の進捗・録画の取得・ダウンロードのキャンセルは通常のメッセージであること
#[test]
fn st029_other_messages_are_info() {
    let mut app = create_test_app();
    app.sender()
        .send(AppMessage::SearchProgress("searching".into()))
        .unwrap();
    app.process_messages_for_test();
    assert!(!app.status_is_error());

    app.sender()
        .send(AppMessage::RecordingsLoaded(one_recording()))
        .unwrap();
    app.process_messages_for_test();
    assert!(!app.status_is_error());

    app.sender()
        .send(AppMessage::DownloadCancelled(vec![]))
        .unwrap();
    app.process_messages_for_test();
    assert!(!app.status_is_error());
}

/// ST-029(6): 設定の読込の結果（作成失敗・作成成功・読込失敗）の種類
#[test]
fn st029_config_load_result_kind() {
    use zoom_video_mover_lib::services::MockConfigService;
    // (ファイルなしか, サンプル作成の成否, 期待する文字, エラーか)
    let cases = [
        (true, false, "failed to create", true),
        (true, true, "Created", false),
        (false, true, "Failed to load configuration", true),
    ];
    for (not_found, create_ok, expected, is_error) in cases {
        let mut config = MockConfigService::new();
        config
            .expect_migrate_legacy_config()
            .returning(|_, _| Ok(false));
        config.expect_load_config().returning(move |_| {
            if not_found {
                Err(Box::new(std::io::Error::from(std::io::ErrorKind::NotFound)))
            } else {
                Err("broken".into())
            }
        });
        config.expect_create_sample_config().returning(move |_| {
            if create_ok {
                Ok(())
            } else {
                Err("denied".into())
            }
        });
        let mut services = mock_services();
        services.config_service = Box::new(config);
        let mut app = ZoomDownloaderApp::new_with_services(services);
        click_button(&mut app, "設定を読込");
        assert!(
            app.status_message().contains(expected),
            "{expected}: {}",
            app.status_message()
        );
        assert_eq!(
            app.status_is_error(),
            is_error,
            "{expected}: {}",
            app.status_message()
        );
    }
}

/// 指定のリトライ付きエラーを受け取って処理する
fn receive_error(app: &mut ZoomDownloaderApp, retry: RetryAction) {
    app.sender()
        .send(AppMessage::Error(ErrorReport {
            message: "diag error".to_string(),
            kind: ErrorKind::Network,
            retry: Some(retry),
        }))
        .unwrap();
    app.process_messages_for_test();
    assert!(app.status_is_error());
}

/// ST-028(d): 再実行するものがないリトライでも、古い `Error:` はステータスに残らないこと
#[test]
fn st028_retry_without_anything_to_rerun_resets_the_status_to_ready() {
    let mut app = create_test_app();
    receive_error(&mut app, RetryAction::ExchangeToken);
    app.retry_last_operation();
    assert_eq!(app.status_message(), "Ready");
    assert!(!app.status_is_error());
}

/// ST-028(d): 認証のリトライは、結果が届くまで `Retrying...`（通常）を表示すること
///
/// モックの処理は、テストが合図（送信側を drop）するまで止めておく。
/// アサーションが失敗しても、送信側が drop されるのでスレッドは残らない。
#[test]
fn st028_retry_of_auth_shows_retrying_until_the_result_arrives() {
    use std::sync::{mpsc, Mutex};
    use zoom_video_mover_lib::services::MockAuthService;

    // (i) GenerateAuthUrl
    let (gate, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let mut auth = MockAuthService::new();
    auth.expect_generate_auth_url().returning(move |_, _| {
        let _ = wait.lock().unwrap().recv();
        Ok("https://diag.invalid/oauth".to_string())
    });
    let mut services = mock_services();
    services.auth_service = Arc::new(auth);
    let mut app = ZoomDownloaderApp::new_with_services(services);
    receive_error(&mut app, RetryAction::GenerateAuthUrl);
    app.retry_last_operation();
    assert_eq!(app.status_message(), "Retrying...");
    assert!(!app.status_is_error());
    drop(gate);
    pump_until(&mut app, |a| {
        a.status_message().contains("Auth URL generated")
    });
    assert!(!app.status_is_error());

    // (ii) ExchangeToken
    let (gate, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let mut auth = MockAuthService::new();
    auth.expect_exchange_code_for_token()
        .returning(move |_, _, _| {
            let _ = wait.lock().unwrap().recv();
            Ok(test_session("diag_token"))
        });
    let mut services = mock_services();
    services.auth_service = Arc::new(auth);
    let mut app = super::fixtures::auth_app_with(super::fixtures::AUTH_URL, services);
    app.process_messages_for_test();
    receive_error(&mut app, RetryAction::ExchangeToken);
    app.retry_last_operation();
    assert_eq!(app.status_message(), "Retrying...");
    assert!(!app.status_is_error());
    drop(gate);
    pump_until(&mut app, |a| {
        a.status_message() == "Authentication completed."
    });
    assert!(!app.status_is_error());
}

/// ST-029(7): 設定の移行の追記は、元のメッセージの種類を変えないこと
#[test]
fn st029_migration_notice_keeps_the_status_kind() {
    use zoom_video_mover_lib::services::MockConfigService;
    if zoom_video_mover_lib::default_config_path().is_none() {
        eprintln!("skip: 設定のパスが取れない環境では移行の処理が呼ばれない");
        return;
    }
    // (ファイルなしか, 期待する文字, エラーか)
    let cases = [
        (false, "Failed to load configuration", true),
        (true, "Created", false),
    ];
    for (not_found, expected, is_error) in cases {
        let mut config = MockConfigService::new();
        config
            .expect_migrate_legacy_config()
            .returning(|_, _| Ok(true));
        config.expect_load_config().returning(move |_| {
            if not_found {
                Err(Box::new(std::io::Error::from(std::io::ErrorKind::NotFound)))
            } else {
                Err("broken".into())
            }
        });
        config.expect_create_sample_config().returning(|_| Ok(()));
        let mut services = mock_services();
        services.config_service = Box::new(config);
        let mut app = ZoomDownloaderApp::new_with_services(services);
        click_button(&mut app, "設定を読込");
        assert!(
            app.status_message().contains("Settings were migrated"),
            "{}",
            app.status_message()
        );
        assert!(
            app.status_message().contains(expected),
            "{expected}: {}",
            app.status_message()
        );
        assert_eq!(app.status_is_error(), is_error, "{}", app.status_message());
    }
}

/// ST-030: 出力先が空のままダウンロードを開始すると、既定の出力ディレクトリ（空でない）が使われること
///
/// 設定画面の欄を空にしたままタブで離れると、欄が描画されないので空のまま残る。
/// 空の出力先はカレントディレクトリからの相対パスとして扱われてしまうため、使う時点で既定値にする。
#[test]
fn st030_empty_output_dir_falls_back_to_default_on_download() {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let tx = std::sync::Mutex::new(tx);
    let mut download = MockDownloadService::new();
    download
        .expect_download_files()
        .times(1)
        .returning(move |_, _, _, output_dir, _, _| {
            tx.lock().unwrap().send(output_dir.to_string()).unwrap();
            Ok(DownloadOutcome::Completed(vec![]))
        });
    let mut app = app_ready_to_download(download);
    app.set_output_dir("");

    app.start_download();
    pump_until(&mut app, |a| !a.is_downloading());

    let output_dir = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("download_files が呼ばれていない");
    assert!(
        !output_dir.is_empty(),
        "空の出力先がそのままダウンロードに渡された"
    );
}

/// ST-031: 日付の欄が空（空白だけを含む）のまま検索が呼ばれても、既定の期間で検索されること
///
/// 入力中のまま（AccessKit で）ボタンが押された場合や、エラー画面からリトライした場合は、
/// 録画リスト画面の欄が既定値を入れる前に検索が呼ばれる。ここではリトライの経路で確かめる。
#[test]
fn st031_search_with_empty_dates_uses_the_defaults() {
    use super::helpers::DateDefault;
    use std::sync::Mutex;
    use zoom_video_mover_lib::services::MockRecordingService;

    for blank in ["", "  "] {
        let before = chrono::Local::now().date_naive();
        let seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let mut recording = MockRecordingService::new();
        {
            let seen = Arc::clone(&seen);
            recording
                .expect_get_recordings()
                .times(1)
                .returning(move |_, _, from, to, _| {
                    seen.lock()
                        .unwrap()
                        .push((from.to_string(), to.to_string()));
                    Ok(one_recording())
                });
        }
        let mut services = mock_services();
        services.recording_service = Arc::new(recording);
        let mut app = ZoomDownloaderApp::new_with_services(services);
        app.set_auth_session(Some(test_session("token")));
        app.set_current_screen(AppScreen::Recordings);
        app.set_search_dates(blank, blank);

        app.sender()
            .send(AppMessage::Error(ErrorReport {
                message: "previous failure".to_string(),
                kind: ErrorKind::Network,
                retry: Some(RetryAction::FetchRecordings),
            }))
            .unwrap();
        app.process_messages_for_test();
        app.retry_last_operation();
        assert!(
            !app.status_is_error(),
            "{blank:?}: 検索がエラーになった: {}",
            app.status_message()
        );
        pump_until(&mut app, |a| !a.is_searching());

        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1, "{blank:?}: 検索が 1 回だけ呼ばれていない");
        let (from, to) = &seen[0];
        assert!(
            DateDefault::MonthStart.accepts(from, before),
            "{blank:?}: 検索に渡された開始日が当月 1 日でない: {from:?}"
        );
        assert!(
            DateDefault::Today.accepts(to, before),
            "{blank:?}: 検索に渡された終了日が今日でない: {to:?}"
        );
        let (from_field, to_field) = app.search_dates();
        assert_eq!(
            (from_field, to_field),
            (from.as_str(), to.as_str()),
            "{blank:?}: 欄の値が、検索に使った既定値に書き換わっていない"
        );
    }
}

/// ST-032: ログ出力の失敗は、ステータスバーとログだけを変え、画面・エラーの内容・処理中のフラグは変えないこと
#[test]
fn st032_log_export_failed_changes_only_status_and_log() {
    let expected = "Failed to export log: diag reason";

    // (a) リトライできるエラー画面
    let mut app = create_test_app();
    app.sender()
        .send(AppMessage::Error(ErrorReport {
            message: "original error".to_string(),
            kind: ErrorKind::Network,
            retry: Some(RetryAction::Download),
        }))
        .unwrap();
    app.process_messages_for_test();
    app.set_error_details("sentinel details".to_string());
    let logs_before = app.log_entries().len();
    app.sender()
        .send(AppMessage::LogExportFailed("diag reason".to_string()))
        .unwrap();
    app.process_messages_for_test();
    assert_eq!(app.status_message(), expected);
    assert!(app.status_is_error());
    assert_eq!(app.log_entries().len(), logs_before + 1);
    let last = app.log_entries().last().unwrap();
    assert_eq!(last.level, zoom_video_mover_lib::gui::LogLevel::Error);
    assert_eq!(last.message, expected);
    assert_eq!(*app.current_screen(), AppScreen::Error);
    assert_eq!(app.error_message(), "original error");
    assert_eq!(app.error_kind(), ErrorKind::Network);
    assert_eq!(app.error_retry(), Some(RetryAction::Download));
    assert_eq!(app.error_details(), "sentinel details");

    // (b) 処理中のフラグが立った設定画面
    let mut app = create_test_app();
    app.set_current_screen(AppScreen::Config);
    app.set_is_searching(true);
    await_code(&mut app);
    app.set_is_downloading(true);
    let logs_before = app.log_entries().len();
    app.sender()
        .send(AppMessage::LogExportFailed("diag reason".to_string()))
        .unwrap();
    app.process_messages_for_test();
    assert_eq!(app.status_message(), expected);
    assert!(app.status_is_error());
    assert_eq!(app.log_entries().len(), logs_before + 1);
    assert_eq!(app.log_entries().last().unwrap().message, expected);
    assert_eq!(*app.current_screen(), AppScreen::Config);
    assert!(app.is_searching() && app.is_authenticating() && app.is_downloading());
}

/// ST-034: 操作を持たないエラー（`retry` が None）は、どの処理も止めず、リトライのないエラー画面を出すこと
///
/// 本体のコードは、操作を持たないエラーを送らない（`spawn_guarded` の呼び出し元は、すべて操作を渡す）。
/// モデル（Lean の `AppDesign.onError`）にない出来事なので、処理中の印は下ろさず、
/// ダウンロードも検索も止めない（結果のメッセージは、まだ届く）。コード待ちは、ほかのエラーと同じく解けない
/// （以前は、ほかのエラーと同じく解けることを期待していた。エラーは認証の状態を変えないようにした。
/// Lean: `onError_keeps_auth`）。
#[test]
fn st034_error_without_operation_stops_nothing() {
    let mut app = create_test_app();
    await_code(&mut app);
    app.set_is_searching(true);
    app.set_is_downloading(true);

    app.sender()
        .send(AppMessage::Error(ErrorReport::general("general")))
        .unwrap();
    app.process_messages_for_test();

    assert_eq!(app.current_screen(), &AppScreen::Error);
    assert_eq!(app.error_message(), "general");
    assert_eq!(app.error_retry(), None);
    assert!(app.is_authenticating(), "エラーでコード待ちは解けない");
    assert!(app.is_searching());
    assert!(app.is_downloading());
    assert!(app.download_control_state().is_some());
}

/// ST-035: コード待ちのときに新しい認証 URL が届くと、表示中の URL を置き換え、認可コードの欄を空にすること
///
/// 認証サービス（`RealAuthService::generate_auth_url`）は、待っているフローを 1 つだけ持ち、生成のたびに置き換える。
/// 古い URL を見せ続けると、その URL で得たコードは必ず失敗するので、新しい URL を表示する。
/// 以前は認可コードの欄をそのまま残すことを期待していたが、前の URL で得たコードは新しい URL のフローでは
/// 使えないので、欄を空にするようにした（Lean: `authUrlGenerated_awaits_with_empty_code`。URL の中身はモデルにない）。
#[test]
fn st035_auth_url_while_awaiting_code_replaces_url_and_clears_code() {
    let mut app = super::fixtures::auth_app(super::fixtures::AUTH_URL);
    let mut probe = super::layout::Probe::new();
    probe.frames(&mut app, 2);
    assert!(app.is_authenticating());
    assert!(app.auth_code_nonempty());

    let new_url = "https://diag.invalid/oauth/authorize?state=second";
    app.sender()
        .send(AppMessage::AuthUrlGenerated(new_url.to_string()))
        .unwrap();
    let m = probe.frames(&mut app, 2);

    assert!(app.is_authenticating());
    assert!(!app.auth_code_nonempty(), "認可コードの欄は空になる");
    assert!(!app.auth_url_requested());
    assert_eq!(
        m.count(egui::accesskit::Role::MultilineTextInput, new_url),
        1,
        "新しい URL が表示されていない"
    );
    assert_eq!(
        m.count(
            egui::accesskit::Role::MultilineTextInput,
            super::fixtures::AUTH_URL
        ),
        0,
        "古い URL が表示されたまま"
    );
}

/// レビューの指摘 R1 の回帰テスト: 認可コードを打ち間違えて交換に失敗しても、同じ認証 URL のフローのまま、
/// 認可コードを直して送り直せる。
///
/// - 元の挙動: エラー（`AppMessage::Error`）は、どの操作のものでもコード待ちを解き、認証 URL と認可コードを
///   残した未認証にしていた。認証画面には「認証開始」しか出ず、認可コードの欄も「認証完了」もないので、
///   同じフローのままコードを直せなかった（エラー画面の「リトライ」は、同じ間違ったコードを送り直すだけだった）。
/// - 直した箇所: `src/gui/state.rs` の `handle_error`（認証の状態を変えない）と、`src/gui/view.rs` の `View`
///   （未認証は認証 URL も認可コードも持たない。`stop_awaiting_code`・`resume_awaiting_code` を削除した）。
/// - Lean: `AppDesign.lean` の `onError_keeps_auth`、`failures_keep_auth`、`wrongCodeTrace_can_fix_code`
#[test]
fn fixed_wrong_code_can_be_corrected_in_same_flow() {
    use std::sync::Mutex;
    use zoom_video_mover_lib::services::MockAuthService;

    const WRONG: &str = "wrong-code";
    const FIXED: &str = "fixed-code";
    // サービスに渡った認可コード（渡った順）
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut auth = MockAuthService::new();
    {
        let seen = Arc::clone(&seen);
        auth.expect_exchange_code_for_token()
            .times(2)
            .returning(move |_, _, code| {
                seen.lock().unwrap().push(code.to_string());
                if code == FIXED {
                    Ok(test_session("diag_token"))
                } else {
                    Err("invalid authorization code".into())
                }
            });
    }
    let mut services = mock_services();
    services.auth_service = Arc::new(auth);
    let mut app = ZoomDownloaderApp::new_with_services(services);
    app.set_credentials("diagclient01", "diagsecret02");
    app.set_current_screen(AppScreen::Auth);
    await_code(&mut app);

    let mut probe = super::layout::Probe::new();
    // ちょうど 1 つあるボタンの、中心と有効かどうか
    let button = |m: &super::layout::Measured, label: &str| -> (egui::Pos2, bool) {
        let hits: Vec<_> = m
            .all(egui::accesskit::Role::Button)
            .into_iter()
            .filter(|n| n.label.as_deref() == Some(label))
            .collect();
        assert_eq!(hits.len(), 1, "ボタン {label:?}");
        (hits[0].rect.center(), !hits[0].disabled)
    };

    // 間違ったコードで「認証完了」→ 交換に失敗してエラー画面
    app.set_auth_code(WRONG);
    let m = probe.frames(&mut app, 2);
    let (complete, enabled) = button(&m, "認証完了");
    assert!(enabled);
    probe.click(&mut app, complete);
    pump_until(&mut app, |a| a.current_screen() == &AppScreen::Error);
    assert_eq!(app.error_retry(), Some(RetryAction::ExchangeToken));
    assert!(app.is_authenticating(), "エラーでコード待ちは解けない");
    assert!(app.auth_code_nonempty(), "認可コードも残る");
    assert!(!app.is_authenticated());

    // 「認証」タブで認証画面へ: 認可コードの欄・「認証完了」・「URL を再生成」が出る（どちらも有効）
    let m = probe.frames(&mut app, 2);
    let (auth_tab, _) = button(&m, "認証");
    probe.click(&mut app, auth_tab);
    let m = probe.frames(&mut app, 2);
    assert_eq!(app.current_screen(), &AppScreen::Auth);
    assert_eq!(
        m.count(
            egui::accesskit::Role::Label,
            "Authorization Code (or the full redirect URL)"
        ),
        1,
        "認可コードの欄がない"
    );
    assert_eq!(m.count(egui::accesskit::Role::TextInput, WRONG), 1);
    assert!(button(&m, "認証完了").1, "「認証完了」が有効");
    assert!(button(&m, "URL を再生成").1, "「URL を再生成」が有効");
    assert_eq!(
        m.count(egui::accesskit::Role::Button, "認証開始"),
        0,
        "コード待ちの画面に「認証開始」は出ない"
    );

    // 認可コードを直して「認証完了」→ 直したコードがサービスに渡り、認証済みになる
    app.set_auth_code(FIXED);
    let m = probe.frames(&mut app, 2);
    let (complete, enabled) = button(&m, "認証完了");
    assert!(enabled);
    probe.click(&mut app, complete);
    pump_until(&mut app, |a| a.is_authenticated());
    assert_eq!(app.current_screen(), &AppScreen::Recordings);
    assert!(!app.is_authenticating());
    assert_eq!(*seen.lock().unwrap(), vec![WRONG, FIXED]);
}
