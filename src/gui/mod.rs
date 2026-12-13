//! プレゼンテーション層（egui GUI）
//!
//! # モジュール構成
//! - `mod.rs`: アプリ本体 `ZoomDownloaderApp` の定義・構築・フレーム更新（ヘッダー・タブ・ステータスバー）
//! - `theme`: カラーパレット・フォント・スタイル・共通フレーム
//! - `state`: メッセージ処理（状態リデューサ）と進捗表示状態
//! - `actions`: ユーザー操作（認証・検索・ダウンロードの起動と制御、リトライ、ログ出力）
//! - `config_io`: 設定ファイルの読み書き
//! - `screens`: 各画面の描画
//! - `test_support`: テスト用アクセサ
//!
//! バックグラウンド処理とのメッセージ型は中立モジュール `crate::messages` にあり、
//! 互換性のためここから再公開する。

mod actions;
mod config_io;
mod screens;
mod state;
#[cfg(any(test, feature = "test-support"))]
mod test_support;
mod theme;

pub use crate::messages::{
    AppMessage, DownloadProgressEvent, ErrorKind, ErrorReport, OverallProgressSnapshot,
    RetryAction, UiSender,
};
pub use theme::setup_gui_appearance;

use crate::components::api::RecordingSearchResponse;
use crate::components::auth::TokenProvider;
use crate::components::download::DownloadControl;
use crate::services_impl::AppServices;
use eframe::egui;
use egui::Color32;
use state::DownloadView;
use std::collections::VecDeque;
use std::sync::{mpsc, Arc};
use std::time::Duration;
use theme::{
    BG_BASE, BG_CARD, BORDER_DEFAULT, ERROR_TEXT, PRIMARY, SUCCESS_TEXT, TEXT_ON_PRIMARY,
    TEXT_PRIMARY, TEXT_SECONDARY,
};

/// ダウンロードログの最大保持行数（超えた分は古い行から捨てる）
pub const DOWNLOAD_LOG_CAPACITY: usize = 1000;

/// 処理中（検索・ダウンロード）の定期再描画間隔。メッセージ受信時は送信側が即座に起こす
const BUSY_REPAINT_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug, PartialEq)]
pub enum AppScreen {
    Config,     // SC002: 設定画面
    Auth,       // SC003: 認証画面
    Recordings, // SC004: 録画リスト画面
    Progress,   // SC005: ダウンロード進捗画面
    Error,      // SC006: エラー表示画面
}

pub struct ZoomDownloaderApp {
    // UI State
    current_screen: AppScreen,
    client_id: String,
    client_secret: String,
    from_date: String,
    to_date: String,
    output_dir: String,
    auth_code: String,

    // App State
    config_loaded: bool,
    auth_url: Option<String>,
    is_authenticating: bool,
    is_downloading: bool,
    is_searching: bool,
    is_download_paused: bool,
    /// キャンセル要求済みで、ワーカーの停止を待っている
    is_cancelling: bool,
    /// 実行中ダウンロードの一時停止・再開・キャンセル制御
    download_control: Option<DownloadControl>,
    /// 認証セッション（API呼び出し・ダウンロードは都度ここから有効なトークンを取得する）
    auth_session: Option<Arc<dyn TokenProvider>>,

    // Recordings Data
    recordings: Option<RecordingSearchResponse>,
    selected_recordings: std::collections::HashSet<String>,

    /// 直近の検索で発生した警告（AI要約の権限不足など）
    search_warning: Option<String>,

    // Progress
    status_message: String,
    /// ダウンロードログ（最大 DOWNLOAD_LOG_CAPACITY 行）
    download_log: VecDeque<String>,
    download_view: DownloadView,

    // Error State
    error_message: String,
    error_details: String,
    error_kind: ErrorKind,
    /// エラー画面の「リトライ」で再実行する操作
    error_retry: Option<RetryAction>,

    // Logging
    log_entries: Vec<LogEntry>,

    // Communication
    receiver: mpsc::Receiver<AppMessage>,
    sender: mpsc::Sender<AppMessage>,
    /// バックグラウンドからの送信時にGUIを起こす再描画コールバック（初回描画時に設定）
    repaint: Option<Arc<dyn Fn() + Send + Sync>>,

    // Services (DI)
    services: AppServices,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub timestamp: chrono::DateTime<chrono::Local>,
    pub level: LogLevel,
    pub message: String,
    pub details: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
    Debug,
}

impl Default for ZoomDownloaderApp {
    /// 本番サービスで ZoomDownloaderApp の新しいインスタンスを作成する
    ///
    /// 事前条件:
    /// - mpsc::channel() が正常に動作する
    ///
    /// 事後条件:
    /// - new_with_services(AppServices::default()) と同じ初期状態に、起動ログ1件が追加される
    fn default() -> Self {
        let mut app = Self::new_with_services(AppServices::default());

        // 初期ログエントリを追加
        app.add_log_entry(LogLevel::Info, "Application started".to_string(), None);
        app
    }
}

impl ZoomDownloaderApp {
    /// 指定サービスで初期状態のアプリを作成する（全フィールドの初期化はここだけで行う）
    ///
    /// # 事後条件
    /// - 設定画面・未認証・処理なしの状態
    /// - ログエントリは空
    pub fn new_with_services(services: AppServices) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            current_screen: AppScreen::Config,
            client_id: String::new(),
            client_secret: String::new(),
            from_date: String::new(),
            to_date: String::new(),
            output_dir: String::new(),
            auth_code: String::new(),
            config_loaded: false,
            auth_url: None,
            is_authenticating: false,
            is_downloading: false,
            is_searching: false,
            is_download_paused: false,
            is_cancelling: false,
            download_control: None,
            auth_session: None,
            recordings: None,
            selected_recordings: std::collections::HashSet::new(),
            search_warning: None,
            status_message: "Ready".to_string(),
            download_log: VecDeque::new(),
            download_view: DownloadView::default(),
            error_message: String::new(),
            error_details: String::new(),
            error_kind: ErrorKind::General,
            error_retry: None,
            log_entries: Vec::new(),
            receiver,
            sender,
            repaint: None,
            services,
        }
    }

    /// バックグラウンド処理用の送信口（送信時にGUIを起こす）を返す
    ///
    /// # 事後条件
    /// - 再描画コールバックが登録済みなら、送信のたびにGUIが起こされる
    fn ui_sender(&self) -> UiSender {
        match &self.repaint {
            Some(repaint) => UiSender::with_repaint(self.sender.clone(), Arc::clone(repaint)),
            None => UiSender::new(self.sender.clone()),
        }
    }

    /// フレームごとの、描画を伴わない処理（テストからも呼び出し可能）
    ///
    /// eframe はウィンドウが最小化・非表示の間 `update_ui`（`App::ui`）を呼ばないが、
    /// 再描画要求があればこちら（`App::logic`）は呼ぶ。メッセージ処理をここに置くことで、
    /// 最小化中も進捗や完了が状態に反映され、チャネルに溜まらない。
    ///
    /// # 副作用
    /// - 初回呼び出し時に、バックグラウンド送信でGUIを起こす再描画コールバックを登録する
    /// - 受信済みメッセージをすべて状態へ反映する
    pub fn update_logic(&mut self, ctx: &egui::Context) {
        if self.repaint.is_none() {
            let ctx = ctx.clone();
            self.repaint = Some(Arc::new(move || ctx.request_repaint()));
        }
        self.process_messages();
    }

    /// 画面の描画（テストからも呼び出し可能）
    ///
    /// メッセージ処理は行わない。1フレームは eframe と同じく `update_logic`、`update_ui` の順で実行する。
    ///
    /// # 副作用
    /// - 検索・ダウンロード中のみ定期再描画を予約する（アイドル時は入力かメッセージ受信まで再描画しない）。
    ///   表示の更新が目的なので、描画されない間（ウィンドウが非表示の間）は予約されない
    pub fn update_ui(&mut self, ui: &mut egui::Ui) {
        let panel_frame = egui::Frame::new()
            .fill(BG_BASE)
            .inner_margin(egui::Margin::same(24));

        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(ui, |ui| {
                // ヘッダー
                ui.add(egui::Label::new(
                    egui::RichText::new("Zoom Video Mover")
                        .size(28.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                ));
                ui.add_space(4.0);

                // SC001: メイン画面 - タブコンテナ（ピル型）
                self.render_tabs(ui);

                ui.add_space(8.0);

                // 現在のタブコンテンツ表示エリア
                match self.current_screen {
                    AppScreen::Config => self.render_config(ui),
                    AppScreen::Auth => self.render_auth(ui),
                    AppScreen::Recordings => self.render_recordings(ui),
                    AppScreen::Progress => self.render_progress(ui),
                    AppScreen::Error => {
                        self.render_error(ui);
                    }
                }

                ui.add_space(8.0);

                // MC003: ステータスバー
                self.render_status_bar(ui);
            });

        if self.is_downloading || self.is_searching {
            ui.ctx().request_repaint_after(BUSY_REPAINT_INTERVAL);
        }
    }

    /// SC001: タブ（ピル型ボタン）をレンダリングする
    ///
    /// # 副作用
    /// - クリックされたタブの画面へ切り替える
    fn render_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            let tabs: Vec<(&str, AppScreen, bool)> = vec![
                ("設定", AppScreen::Config, true),
                ("認証", AppScreen::Auth, self.config_loaded),
                (
                    "録画リスト",
                    AppScreen::Recordings,
                    self.auth_session.is_some(),
                ),
                (
                    "ダウンロード",
                    AppScreen::Progress,
                    self.is_downloading || !self.download_log.is_empty(),
                ),
            ];

            for (label, screen, visible) in tabs {
                if !visible {
                    continue;
                }
                let is_active = self.current_screen == screen;
                let btn = egui::Button::new(egui::RichText::new(label).color(if is_active {
                    TEXT_ON_PRIMARY
                } else {
                    TEXT_PRIMARY
                }))
                .corner_radius(egui::CornerRadius::same(20))
                .fill(if is_active {
                    PRIMARY
                } else {
                    Color32::TRANSPARENT
                });
                if ui.add_sized([100.0, 36.0], btn).clicked() {
                    self.current_screen = screen;
                }
            }
        });
    }

    /// MC003: ステータスバーをレンダリングする
    fn render_status_bar(&self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(BG_CARD)
            .corner_radius(egui::CornerRadius::same(8))
            .stroke(egui::Stroke::new(1.0, BORDER_DEFAULT))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("Status:")
                            .size(14.0)
                            .color(TEXT_SECONDARY),
                    ));
                    let status_color = if self.error_message.is_empty() {
                        SUCCESS_TEXT
                    } else {
                        ERROR_TEXT
                    };
                    ui.add(egui::Label::new(
                        egui::RichText::new(&self.status_message)
                            .size(14.0)
                            .color(status_color),
                    ));
                });
            });
    }
}

impl eframe::App for ZoomDownloaderApp {
    /// 描画を伴わない処理（メッセージの反映）。ウィンドウが非表示でも、再描画要求があれば呼ばれる
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_logic(ctx);
    }

    /// GUI の描画（画面仕様準拠・タブベース）。ウィンドウが表示されているときだけ呼ばれる
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.update_ui(ui);
    }
}
