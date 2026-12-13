use super::helpers::{create_test_app, mock_services, run_frame, test_session};
use super::screenshot::default_window_rect;
/// egui headless UIテスト
///
/// egui::Context::default() + helpers::run_frame（ctx.run_ui の中で
/// app.update_logic → app.update_ui）パターンで
/// 各画面のレンダリングがパニックしないことと、設定画面がウィンドウに収まることを検証する。
use zoom_video_mover_lib::gui::setup_gui_appearance;
use zoom_video_mover_lib::gui::AppScreen;
use zoom_video_mover_lib::gui::ZoomDownloaderApp;
use zoom_video_mover_lib::services::MockConfigService;
use zoom_video_mover_lib::Config;

/// headless contextで1フレーム（update_logic → update_ui）を実行するヘルパー
fn run_update_ui(app: &mut ZoomDownloaderApp) {
    let ctx = egui::Context::default();
    // 描画はしないので、テクスチャの差分は適用せずに捨てる
    run_frame(&ctx, app, egui::RawInput::default()).drop_without_applying_deltas();
}

/// UI-001: 初期状態でupdate_uiがパニックしない
#[test]
fn ui001_initial_state_renders_without_panic() {
    let mut app = create_test_app();
    run_update_ui(&mut app);
}

/// UI-002: Config画面レンダリング
#[test]
fn ui002_config_screen_renders() {
    let mut app = create_test_app();
    // Config画面はデフォルト
    assert_eq!(app.current_screen(), &AppScreen::Config);
    run_update_ui(&mut app);
}

/// UI-003: Auth画面レンダリング
#[test]
fn ui003_auth_screen_renders() {
    let mut app = create_test_app();
    app.set_config_loaded(true);
    app.set_current_screen(AppScreen::Auth);
    run_update_ui(&mut app);
}

/// UI-004: Recordings画面レンダリング
#[test]
fn ui004_recordings_screen_renders() {
    let mut app = create_test_app();
    app.set_config_loaded(true);
    app.set_auth_session(Some(test_session("test_token")));
    app.set_current_screen(AppScreen::Recordings);
    run_update_ui(&mut app);
}

/// UI-005: Progress画面レンダリング
#[test]
fn ui005_progress_screen_renders() {
    let mut app = create_test_app();
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Progress);
    run_update_ui(&mut app);
}

/// UI-006: Error画面レンダリング
#[test]
fn ui006_error_screen_renders() {
    let mut app = create_test_app();
    app.set_error_message("Test error message".to_string());
    app.set_current_screen(AppScreen::Error);
    run_update_ui(&mut app);
}

/// UI-007: 全画面順次レンダリング
#[test]
fn ui007_all_screens_render_sequentially() {
    let mut app = create_test_app();
    app.set_config_loaded(true);
    app.set_auth_session(Some(test_session("token")));

    // Config画面
    app.set_current_screen(AppScreen::Config);
    run_update_ui(&mut app);

    // Auth画面
    app.set_current_screen(AppScreen::Auth);
    run_update_ui(&mut app);

    // Recordings画面
    app.set_current_screen(AppScreen::Recordings);
    run_update_ui(&mut app);

    // Progress画面
    app.set_is_downloading(true);
    app.set_current_screen(AppScreen::Progress);
    run_update_ui(&mut app);

    // Error画面
    app.set_error_message("error".to_string());
    app.set_current_screen(AppScreen::Error);
    run_update_ui(&mut app);
}

/// UI-008: load_config Mock呼び出し検証
/// MockConfigServiceが正しく差し込まれ、呼び出し時に機能することを確認
#[test]
fn ui008_load_config_uses_mock_service() {
    let mut mock_config = MockConfigService::new();
    mock_config
        .expect_load_config()
        .withf(|path| {
            zoom_video_mover_lib::default_config_path().is_some_and(|p| p.to_string_lossy() == path)
        })
        .returning(|_| {
            Ok(Config {
                client_id: "mock_client_id".to_string(),
                client_secret: "mock_secret".to_string(),
                redirect_uri: Some("http://localhost:8080/callback".to_string()),
            })
        });
    // update_uiで他のconfigメソッドが呼ばれる可能性に備える
    mock_config.expect_save_config().returning(|_, _| Ok(()));
    mock_config
        .expect_create_sample_config()
        .returning(|_| Ok(()));

    let mut services = mock_services();
    services.config_service = Box::new(mock_config);

    let mut app = ZoomDownloaderApp::new_with_services(services);

    // 状態確認：初期状態
    assert!(!app.config_loaded());

    // update_uiがパニックしないことを検証
    run_update_ui(&mut app);

    // load_configはUIボタンクリックで発火するため、
    // 直接テスト不可（egui headlessではボタンクリックをシミュレートできない）。
    // ここではMock付きアプリが正常にレンダリングできることを確認。
}

/// UI-009: save_config Mock呼び出し（パニックしない検証）
#[test]
fn ui009_save_config_does_not_panic_with_mock() {
    let mut services = mock_services();

    let mut mock_config = MockConfigService::new();
    mock_config.expect_save_config().returning(|_, _| Ok(()));
    mock_config.expect_load_config().returning(|_| {
        Err(Box::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "not found",
        )) as Box<dyn std::error::Error>)
    });
    mock_config
        .expect_create_sample_config()
        .returning(|_| Ok(()));

    services.config_service = Box::new(mock_config);

    let mut app = ZoomDownloaderApp::new_with_services(services);
    run_update_ui(&mut app);
}

/// ウィンドウの初期サイズで数フレーム描画し、画面全体が占めた矩形を返す
///
/// CentralPanel は、内容が収まらないとその分だけ親の Ui の領域を広げる。
/// 収まっていれば、返る矩形はウィンドウの矩形と一致する。
fn layout_in_default_window(app: &mut ZoomDownloaderApp) -> egui::Rect {
    let ctx = egui::Context::default();
    setup_gui_appearance(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(default_window_rect()),
        ..Default::default()
    };
    let mut used = egui::Rect::NOTHING;
    // 寸法が前のフレームに依存する要素に備え、数フレーム回して落ち着かせる
    for _ in 0..3 {
        ctx.run_ui(raw_input.clone(), |ui| {
            app.update_logic(ui.ctx());
            app.update_ui(ui);
            used = ui.min_rect();
        })
        .drop_without_applying_deltas();
    }
    used
}

/// UI-010: 設定画面が、スクロールなしでウィンドウの初期サイズに収まること
///
/// 設定画面にはスクロール領域がないので、内容が伸びると下端の要素がウィンドウの外に出る。
/// egui 0.38 への更新で入力欄の既定の余白が変わったときに実際に起きた（パニックしないため、
/// 他のテストでは検出できない）。入力欄の余白（theme.rs の TEXT_EDIT_MARGIN）の指定が外れると失敗する。
#[test]
fn ui010_config_screen_fits_in_default_window() {
    let mut app = create_test_app();
    // 初期状態の設定画面。検証メッセージはどの状態でも1行なので、高さは入力内容によらない
    assert_eq!(app.current_screen(), &AppScreen::Config);

    let used = layout_in_default_window(&mut app);

    let window = default_window_rect();
    assert!(
        window.contains_rect(used),
        "設定画面がウィンドウからはみ出している: 内容 {used:?}、ウィンドウ {window:?}"
    );
}
