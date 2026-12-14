/// テスト用ヘルパー・Mock設定
use std::sync::Arc;
use zoom_video_mover_lib::components::auth::{StaticTokenProvider, TokenProvider};
use zoom_video_mover_lib::gui::ZoomDownloaderApp;
use zoom_video_mover_lib::services::{
    MockAuthService, MockBrowserLauncher, MockConfigService, MockDownloadService,
    MockRecordingService,
};
use zoom_video_mover_lib::services_impl::AppServices;

/// デフォルトMockサービスを構築する
/// 各Mockは何も呼ばれないことを期待する
pub fn mock_services() -> AppServices {
    AppServices {
        config_service: Box::new(MockConfigService::new()),
        auth_service: Arc::new(MockAuthService::new()),
        recording_service: Arc::new(MockRecordingService::new()),
        browser_launcher: Box::new(MockBrowserLauncher::new()),
        download_service: Arc::new(MockDownloadService::new()),
    }
}

/// 固定トークンを返すテスト用認証セッションを作成する
pub fn test_session(token: &str) -> Arc<dyn TokenProvider> {
    Arc::new(StaticTokenProvider::new(token))
}

/// テスト用アプリインスタンスを作成する
pub fn create_test_app() -> ZoomDownloaderApp {
    ZoomDownloaderApp::new_with_services(mock_services())
}

/// アプリの1フレームを、eframe と同じ順（`update_logic` → `update_ui`）で実行する
///
/// eframe 0.38 がウィンドウ表示中に `App::logic` → `App::ui` を呼ぶのと同じ経路
/// （`Context::run_ui` の中で両方を呼ぶ）を再現する。
///
/// # 事後条件
/// - 返り値の `FullOutput` はテクスチャの差分を含む。描画しない場合は
///   `drop_without_applying_deltas` で捨てること（差分を残したまま捨てると、
///   デバッグビルドでは epaint の `TexturesDelta` がパニックする）
pub fn run_frame(
    ctx: &egui::Context,
    app: &mut ZoomDownloaderApp,
    raw_input: egui::RawInput,
) -> egui::FullOutput {
    ctx.run_ui(raw_input, |ui| {
        app.update_logic(ui.ctx());
        app.update_ui(ui);
    })
}

/// 日付の欄の既定値の確かめ方（日付をまたいで実行しても落ちないよう、実行の前後どちらかの日付で受ける）
#[derive(Clone, Copy, Debug)]
pub enum DateDefault {
    /// 当月 1 日
    MonthStart,
    /// 今日
    Today,
}

impl DateDefault {
    /// `value` が、`before`〜今の間のどちらかの日付から決まる既定値か
    pub fn accepts(self, value: &str, before: chrono::NaiveDate) -> bool {
        use chrono::Datelike;
        let Ok(date) = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") else {
            return false;
        };
        let after = chrono::Local::now().date_naive();
        [before, after].iter().any(|day| match self {
            DateDefault::MonthStart => date == day.with_day(1).unwrap(),
            DateDefault::Today => date == *day,
        })
    }
}
