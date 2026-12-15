//! プレゼンテーション層（egui GUI）
//!
//! # モジュール構成
//! - `mod.rs`: アプリ本体 `ZoomDownloaderApp` の定義・構築・フレーム更新（ヘッダー・タブ・ステータスバー）
//! - `theme`: カラーパレット・フォント・スタイル・共通フレーム
//! - `view`: 状態の型（認証の状態と画面の組 `View`、ダウンロードの状態 `DownloadPhase`）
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
mod view;

pub use crate::messages::{
    AppMessage, DownloadProgressEvent, ErrorKind, ErrorReport, OverallProgressSnapshot,
    RetryAction, UiSender,
};
pub use theme::setup_gui_appearance;

use crate::components::api::RecordingSearchResponse;
use crate::services_impl::AppServices;
use eframe::egui;
use egui::Color32;
use state::{DownloadView, StatusLine};
use std::collections::VecDeque;
use std::sync::{mpsc, Arc};
use std::time::Duration;
use theme::{
    button_row, pin_bottom, text_row, text_row_height, BG_BASE, BG_CARD, BORDER_DEFAULT, PRIMARY,
    TEXT_ON_PRIMARY, TEXT_PRIMARY, TEXT_SECONDARY,
};
use view::{DownloadPhase, Screen, View};

/// ウィンドウの初期サイズ（幅, 高さ。論理ピクセル）
///
/// 既定の状態で、どの画面も画面全体をスクロールせずに表示できる大きさ
/// （スクロールするのは一覧・ログ・認可 URL の欄だけ）。
pub const DEFAULT_WINDOW_SIZE: [f32; 2] = [820.0, 800.0];

/// ダウンロードログの最大保持行数（超えた分は古い行から捨てる）
pub const DOWNLOAD_LOG_CAPACITY: usize = 1000;

/// 処理中（検索・ダウンロード）の定期再描画間隔。メッセージ受信時は送信側が即座に起こす
const BUSY_REPAINT_INTERVAL: Duration = Duration::from_millis(500);

/// ステータスバーの文字の大きさ
const STATUS_TEXT_SIZE: f32 = 14.0;

/// 画面の種類（表示中の画面は `View` が持つ。これは表示とテストのために、そこから計算する）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScreen {
    Config,     // SC002: 設定画面
    Auth,       // SC003: 認証画面
    Recordings, // SC004: 録画リスト画面
    Progress,   // SC005: ダウンロード進捗画面
    Error,      // SC006: エラー表示画面
}

/// アプリの状態
///
/// 状態の形は Lean の `formal/ZvmSpec/AppDesign.lean` の `DApp` と同じ（`view.rs` を参照）。
/// 遷移は同じファイルの `dstep` のとおり（メッセージは `state.rs` の `apply_message`、
/// 利用者の操作は `actions.rs` と `config_io.rs`）。
pub struct ZoomDownloaderApp {
    // UI State
    client_id: String,
    client_secret: String,
    from_date: String,
    to_date: String,
    output_dir: String,

    // App State
    /// 認証の状態と、表示中の画面
    view: View,
    /// ダウンロードの状態（制御のハンドルを含む）
    download: DownloadPhase,
    /// 認証 URL の生成が動いている（結果のメッセージを処理するまで真。同時に 1 つまで）
    auth_url_requested: bool,
    /// 認可コードの交換が動いている（結果のメッセージを処理するまで真。同時に 1 つまで）
    exchanging: bool,
    /// 録画の検索が動いている（結果のメッセージを処理するまで真。同時に 1 つまで）
    is_searching: bool,

    // Recordings Data
    recordings: Option<RecordingSearchResponse>,
    selected_recordings: std::collections::HashSet<crate::services::Selection>,

    /// 直近の検索で発生した警告（AI要約の権限不足など）
    search_warning: Option<String>,

    // Progress
    /// ステータスバーに表示する1行（メッセージと種類）
    status: StatusLine,
    /// ダウンロードログ（最大 DOWNLOAD_LOG_CAPACITY 行）
    download_log: VecDeque<String>,
    download_view: DownloadView,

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
            client_id: String::new(),
            client_secret: String::new(),
            from_date: String::new(),
            to_date: String::new(),
            output_dir: String::new(),
            view: View::initial(),
            download: DownloadPhase::Idle,
            auth_url_requested: false,
            exchanging: false,
            is_searching: false,
            recordings: None,
            selected_recordings: std::collections::HashSet::new(),
            search_warning: None,
            status: StatusLine::info("Ready"),
            download_log: VecDeque::new(),
            download_view: DownloadView::default(),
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

                // MC003: ステータスバーはウィンドウの下端に固定し、その上の残りを現在のタブの画面に使う
                // （画面を先に描画し、ステータスバーはその後に描画する）
                let status_bar_height = Self::status_bar_height(ui);
                pin_bottom(
                    ui,
                    self,
                    status_bar_height,
                    8.0,
                    |ui, app| match app.view.screen_kind() {
                        AppScreen::Config => app.render_config(ui),
                        AppScreen::Auth => app.render_auth(ui),
                        AppScreen::Recordings => app.render_recordings(ui),
                        AppScreen::Progress => app.render_progress(ui),
                        AppScreen::Error => app.render_error(ui),
                    },
                    |ui, app| app.render_status_bar(ui),
                );
            });

        if self.download.is_downloading() || self.is_searching {
            ui.ctx().request_repaint_after(BUSY_REPAINT_INTERVAL);
        }
    }

    /// Client ID と Client Secret がともに空でない
    ///
    /// # 不変条件
    /// - 純粋関数
    fn has_credentials(&self) -> bool {
        !self.client_id.is_empty() && !self.client_secret.is_empty()
    }

    /// SC001: 表示するタブ（ラベルと画面の種類。表示する順）
    ///
    /// 表示の条件は Lean の `AppState.enabled` の `.clickTab`（「認証」は資格情報が揃っているとき、
    /// 「録画リスト」は認証済みのとき、「ダウンロード」はダウンロード中かログがあるとき）。
    ///
    /// # 不変条件
    /// - 純粋関数。「設定」は常に含む
    fn visible_tabs(&self) -> Vec<(&'static str, AppScreen)> {
        let tabs = [
            ("設定", AppScreen::Config, true),
            ("認証", AppScreen::Auth, self.has_credentials()),
            (
                "録画リスト",
                AppScreen::Recordings,
                self.view.session().is_some(),
            ),
            (
                "ダウンロード",
                AppScreen::Progress,
                self.download.is_downloading() || !self.download_log.is_empty(),
            ),
        ];
        tabs.into_iter()
            .filter(|(_, _, visible)| *visible)
            .map(|(label, screen, _)| (label, screen))
            .collect()
    }

    /// SC001: タブ（ピル型ボタン）をレンダリングする（表示するのは `visible_tabs`）
    ///
    /// # 副作用
    /// - クリックされたタブの画面へ切り替える（「録画リスト」は、認証済みでなければ認証画面）
    fn render_tabs(&mut self, ui: &mut egui::Ui) {
        button_row(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            let current = self.view.screen_kind();
            for (label, screen) in self.visible_tabs() {
                let is_active = current == screen;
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
                })
                .min_size(egui::vec2(100.0, 0.0));
                if ui.add(btn).clicked() {
                    match screen {
                        AppScreen::Config => self.view.set_screen(Screen::Config),
                        AppScreen::Auth => self.view.set_screen(Screen::Auth),
                        AppScreen::Progress => self.view.set_screen(Screen::Progress),
                        AppScreen::Recordings => self.view.show_recordings_or_auth(),
                        // エラー画面のタブはない
                        AppScreen::Error => {}
                    }
                }
            }
        });
    }

    /// MC003: ステータスバーをレンダリングする
    ///
    /// 下から上へ並ぶレイアウトの中でも下へはみ出さないよう、行の高さは文字の高さに固定する。
    /// メッセージは1行に収める。長い文や複数行のメッセージ（API のエラー応答を含むものなど）は
    /// 末尾を省略し、全文はポインタを重ねると表示される（エラー画面を出すエラーの全文は、エラー画面にも
    /// 表示される。ログ出力の失敗の理由は、エラー画面には出ず、ここと、アプリのログ、標準エラーに出る）。
    fn render_status_bar(&self, ui: &mut egui::Ui) {
        Self::status_bar_frame().show(ui, |ui| {
            text_row(ui, STATUS_TEXT_SIZE, |ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new("Status:")
                        .size(STATUS_TEXT_SIZE)
                        .color(TEXT_SECONDARY),
                ));
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&self.status.message)
                            .size(STATUS_TEXT_SIZE)
                            .color(self.status.kind.color()),
                    )
                    .truncate(),
                );
            });
        });
    }

    /// MC003: ステータスバーの枠（描画と高さの計算の両方で使う）
    ///
    /// # 不変条件
    /// - 純粋関数
    fn status_bar_frame() -> egui::Frame {
        egui::Frame::new()
            .fill(BG_CARD)
            .corner_radius(egui::CornerRadius::same(8))
            .stroke(egui::Stroke::new(1.0, BORDER_DEFAULT))
            .inner_margin(egui::Margin::same(10))
    }

    /// MC003: ステータスバーのために下端に確保する高さ（残りの領域の下端から枠の上端まで。`pin_bottom` に渡す）
    ///
    /// ふつうは、枠の高さ（上下の余白と線 + 文字の行の高さ）と同じになる。
    /// egui の Frame（0.38 の `Frame::begin`）は、残りの高さが枠の上下の余白より低いと、中身の領域が
    /// 負の高さにならないよう、中身の下端を「残りの領域の上端 + 上の余白」まで上げる。枠の高さは変わらず、
    /// 枠は残りの領域の下端より下へはみ出す。このとき枠の上端は、残りの領域の下端から
    /// 「残りの高さ + 文字の行の高さ」だけ上になる（とても低いウィンドウ。UI-021 の 240×160 で起きる）。
    /// 余白の分を残りの高さで頭打ちにして、その場合も実際の枠の上端に合わせる。
    ///
    /// # 事前条件
    /// - `ui` は、この直後に `pin_bottom` を呼ぶ Ui（残りの領域が `pin_bottom` の領域と同じ）
    ///
    /// # 不変条件
    /// - ui の配置を変更しない（スタイルとフォントから計算するだけ）
    fn status_bar_height(ui: &egui::Ui) -> f32 {
        let margin = Self::status_bar_frame().total_margin().sum().y;
        let available = ui.available_rect_before_wrap().height();
        margin.min(available) + text_row_height(ui, STATUS_TEXT_SIZE)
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
