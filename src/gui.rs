use crate::components::api::RecordingSearchResponse;
use crate::components::auth::TokenProvider;
use crate::components::download::DownloadControl;
use crate::services::DownloadOutcome;
use crate::services_impl::AppServices;
use crate::Config;
use chrono::{Datelike, Local};
use eframe::egui;
use egui::Color32;
use std::collections::VecDeque;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

/// ダウンロードログの最大保持行数（超えた分は古い行から捨てる）
pub const DOWNLOAD_LOG_CAPACITY: usize = 1000;

/// 処理中（検索・ダウンロード）の定期再描画間隔。メッセージ受信時は送信側が即座に起こす
const BUSY_REPAINT_INTERVAL: Duration = Duration::from_millis(500);

// === Modern Color Palette ===
// Primary
const PRIMARY: Color32 = Color32::from_rgb(59, 130, 246); // Blue-500
const PRIMARY_HOVER: Color32 = Color32::from_rgb(37, 99, 235); // Blue-600

// Semantic
const SUCCESS_BG: Color32 = Color32::from_rgb(220, 252, 231); // Green-100
const SUCCESS_TEXT: Color32 = Color32::from_rgb(22, 101, 52); // Green-800
const WARNING_BG: Color32 = Color32::from_rgb(254, 243, 199); // Amber-100
const WARNING_TEXT: Color32 = Color32::from_rgb(146, 64, 14); // Amber-800
const ERROR: Color32 = Color32::from_rgb(239, 68, 68); // Red-500
const ERROR_BG: Color32 = Color32::from_rgb(254, 226, 226); // Red-100
const ERROR_TEXT: Color32 = Color32::from_rgb(153, 27, 27); // Red-800

// Button
const BTN_SAVE: Color32 = Color32::from_rgb(34, 197, 94); // Green
const BTN_LOAD: Color32 = Color32::from_rgb(59, 130, 246); // Blue
const BTN_PAUSE: Color32 = Color32::from_rgb(245, 158, 11); // Amber
const BTN_CANCEL: Color32 = Color32::from_rgb(239, 68, 68); // Red

// Neutral / Background
const BG_BASE: Color32 = Color32::from_rgb(241, 245, 249); // Slate-100
const BG_CARD: Color32 = Color32::from_rgb(255, 255, 255); // White
const BORDER_DEFAULT: Color32 = Color32::from_rgb(226, 232, 240); // Slate-200

// Text
const TEXT_PRIMARY: Color32 = Color32::from_rgb(15, 23, 42); // Slate-900
const TEXT_SECONDARY: Color32 = Color32::from_rgb(100, 116, 139); // Slate-500
const TEXT_ON_PRIMARY: Color32 = Color32::from_rgb(255, 255, 255); // White

// Progress
const PROGRESS_FILL: Color32 = Color32::from_rgb(59, 130, 246); // Blue

/// GUI表示設定（フォント・テーマ・スタイル）
/// テストのスクリーンショット生成でも使用
///
/// 事前条件:
/// - ctx は有効なegui::Contextである
///
/// 事後条件:
/// - 日本語フォント（NotoSansJP）が設定される
/// - ライトテーマが適用される
/// - フォントサイズ・スペーシング・色が読みやすく調整される
pub fn setup_gui_appearance(ctx: &egui::Context) {
    // 日本語フォント（NotoSansJP）を埋め込み設定
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "NotoSansJP".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/NotoSansJP-Regular.ttf"
        ))),
    );
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, "NotoSansJP".to_owned());
    fonts
        .families
        .get_mut(&egui::FontFamily::Monospace)
        .unwrap()
        .insert(1, "NotoSansJP".to_owned());
    ctx.set_fonts(fonts);

    // ライトテーマを明示的に設定（カラーパレット適用）
    ctx.set_visuals(egui::Visuals::light());

    // フォントとスタイルの設定
    ctx.style_mut(|style| {
        // フォントサイズを大幅に拡大（日本語の可読性向上）
        for (_, font_id) in style.text_styles.iter_mut() {
            font_id.size = (font_id.size * 1.5).max(20.0);
        }

        // 文字のアンチエイリアス濃度を egui 0.28 と同じ（alpha = coverage^0.55）に保つ。
        // egui 0.32 のライトモード既定値（Linear）では文字が細く薄くなり、
        // 色付きボタン上の白文字などが読みにくくなるため。
        style.visuals.text_alpha_from_coverage = egui::epaint::AlphaFromCoverage::Gamma(0.55);

        // スペーシングの改善
        style.spacing.item_spacing.x = 12.0;
        style.spacing.item_spacing.y = 10.0;
        style.spacing.button_padding.x = 20.0;
        style.spacing.button_padding.y = 10.0;

        let rounding = egui::CornerRadius::same(8);

        // noninteractive
        style.visuals.widgets.noninteractive.bg_fill = BG_CARD;
        style.visuals.widgets.noninteractive.corner_radius = rounding;
        style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);

        // inactive
        style.visuals.widgets.inactive.bg_fill = Color32::from_gray(245);
        style.visuals.widgets.inactive.weak_bg_fill = Color32::from_gray(240);
        style.visuals.widgets.inactive.corner_radius = rounding;
        style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
        style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER_DEFAULT);

        // hovered
        style.visuals.widgets.hovered.bg_fill = Color32::from_gray(230);
        style.visuals.widgets.hovered.weak_bg_fill = Color32::from_gray(225);
        style.visuals.widgets.hovered.corner_radius = rounding;
        style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);

        // active
        style.visuals.widgets.active.bg_fill = PRIMARY;
        style.visuals.widgets.active.weak_bg_fill = PRIMARY_HOVER;
        style.visuals.widgets.active.corner_radius = rounding;
        style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, TEXT_ON_PRIMARY);

        // パネル・ウィンドウ背景
        style.visuals.panel_fill = BG_BASE;
        style.visuals.window_fill = BG_CARD;
        style.visuals.window_shadow = egui::Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(20),
        };

        // 選択色
        style.visuals.selection.bg_fill = PRIMARY.gamma_multiply(0.3);
    });
}

/// カード型フレーム（各セクションの囲み用）
fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_CARD)
        .corner_radius(egui::CornerRadius::same(12))
        .shadow(egui::Shadow {
            offset: [0, 2],
            blur: 8,
            spread: 0,
            color: Color32::from_black_alpha(15),
        })
        .stroke(egui::Stroke::new(1.0, BORDER_DEFAULT))
        .inner_margin(egui::Margin::same(20))
        .outer_margin(egui::Margin::symmetric(0, 6))
}

/// エラー表示用カードフレーム
fn error_card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(ERROR_BG)
        .corner_radius(egui::CornerRadius::same(12))
        .stroke(egui::Stroke::new(2.0, ERROR))
        .inner_margin(egui::Margin::same(20))
        .outer_margin(egui::Margin::symmetric(0, 6))
}

/// バックグラウンド処理からGUIへメッセージを送る送信口
///
/// 送信のたびに再描画コールバック（本番では `egui::Context::request_repaint`）を呼び、
/// アイドル時に常時再描画しなくてもメッセージが即座に処理されるようにする。
/// テストではコールバックなしで生成できる。
#[derive(Clone)]
pub struct UiSender {
    tx: mpsc::Sender<AppMessage>,
    repaint: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for UiSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiSender")
            .field("has_repaint", &self.repaint.is_some())
            .finish()
    }
}

impl UiSender {
    /// 再描画コールバックなしの送信口を作る（テスト用）
    ///
    /// # 事後条件
    /// - send() はチャネルへの送信のみを行う
    pub fn new(tx: mpsc::Sender<AppMessage>) -> Self {
        Self { tx, repaint: None }
    }

    /// 再描画コールバック付きの送信口を作る
    ///
    /// # 事後条件
    /// - send() のたびに repaint が呼ばれる
    pub fn with_repaint(
        tx: mpsc::Sender<AppMessage>,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            tx,
            repaint: Some(repaint),
        }
    }

    /// メッセージを送信し、GUIを起こす
    ///
    /// # 副作用
    /// - チャネルへの送信、再描画要求
    ///
    /// # 事後条件
    /// - 受信側が破棄済みなら false（GUI終了時など。呼び出し側は無視してよい）
    pub fn send(&self, msg: AppMessage) -> bool {
        let ok = self.tx.send(msg).is_ok();
        if let Some(repaint) = &self.repaint {
            repaint();
        }
        ok
    }
}

/// ダウンロード全体の進捗スナップショット
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverallProgressSnapshot {
    /// 対象ファイル総数（URLなしでスキップしたものを含む）
    pub total_files: usize,
    /// 完了数
    pub completed_files: usize,
    /// スキップ数（既存ファイル・URLなし）
    pub skipped_files: usize,
    /// 失敗数
    pub failed_files: usize,
    /// 受信済みバイト数（完了・スキップ分と進行中の分を含む）
    pub bytes_received: u64,
    /// 総バイト数（全ファイルのサイズが既知の場合のみ）
    pub total_bytes: Option<u64>,
}

impl OverallProgressSnapshot {
    /// 終了（完了・スキップ・失敗）したファイル数
    pub fn finished_files(&self) -> usize {
        self.completed_files + self.skipped_files + self.failed_files
    }

    /// 全体進捗率（0.0〜1.0）
    ///
    /// # 事後条件
    /// - 総バイト数が既知（>0）ならバイト数基準、そうでなければ終了ファイル数基準
    /// - 戻り値は常に 0.0〜1.0
    ///
    /// # 不変条件
    /// - 純粋関数
    pub fn fraction(&self) -> f32 {
        let fraction = match self.total_bytes {
            Some(total) if total > 0 => self.bytes_received as f64 / total as f64,
            _ if self.total_files > 0 => self.finished_files() as f64 / self.total_files as f64,
            _ => 0.0,
        };
        fraction.clamp(0.0, 1.0) as f32
    }
}

/// ダウンロード進捗の型付きイベント（GUIはこれらから進捗バー・現在ファイル・ログを導出する）
#[derive(Debug, Clone, PartialEq)]
pub enum DownloadProgressEvent {
    /// ファイルのダウンロード開始
    FileStarted {
        file_name: String,
        total_bytes: Option<u64>,
    },
    /// 受信バイト数の更新（間引き済み）
    FileProgress {
        file_name: String,
        bytes_received: u64,
        total_bytes: Option<u64>,
    },
    /// 失敗したため待機後に再試行する
    FileRetrying {
        file_name: String,
        attempt: u32,
        delay: std::time::Duration,
        error: String,
    },
    /// ファイル完了
    FileCompleted { file_name: String, path: String },
    /// ファイルをスキップ（既存・URLなし・要約なし等）
    FileSkipped { file_name: String, reason: String },
    /// ファイル失敗
    FileFailed { file_name: String, error: String },
    /// 全体進捗の更新
    Overall(OverallProgressSnapshot),
    /// 補足情報（AI要約の取得開始など）
    Notice(String),
}

impl DownloadProgressEvent {
    /// ログに残す1行を返す（進捗更新・全体更新はログに残さない）
    ///
    /// # 不変条件
    /// - 純粋関数
    pub fn log_line(&self) -> Option<String> {
        match self {
            Self::FileStarted { file_name, .. } => Some(format!("Downloading: {}", file_name)),
            Self::FileProgress { .. } | Self::Overall(_) => None,
            Self::FileRetrying {
                file_name,
                attempt,
                delay,
                error,
            } => Some(format!(
                "Retrying in {}s (attempt {}): {} - {}",
                delay.as_secs(),
                attempt,
                file_name,
                error
            )),
            Self::FileCompleted { path, .. } => Some(format!("Completed: {}", path)),
            Self::FileSkipped { file_name, reason } => {
                Some(format!("Skipped: {} ({})", file_name, reason))
            }
            Self::FileFailed { file_name, error } => {
                Some(format!("Failed: {} - {}", file_name, error))
            }
            Self::Notice(message) => Some(message.clone()),
        }
    }
}

/// エラー種別（推奨アクションの表示に使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Authentication,
    Network,
    FileSystem,
    General,
}

impl ErrorKind {
    /// エラー（とその source チェーン）の型から種別を判定する
    ///
    /// # 事後条件
    /// - AppError の認証系/401/403 → Authentication、Network/RateLimit → Network、FileSystem → FileSystem
    /// - std::io::Error → FileSystem、reqwest::Error → Network
    /// - 型で判定できなければ General（メッセージ文字列では判定しない）
    ///
    /// # 不変条件
    /// - 純粋関数
    pub fn classify(error: &(dyn std::error::Error + 'static)) -> Self {
        use crate::errors::AppError;
        let mut current = Some(error);
        while let Some(e) = current {
            if let Some(app) = e.downcast_ref::<AppError>() {
                return match app {
                    AppError::Authentication { .. }
                    | AppError::InvalidToken { .. }
                    | AppError::Api {
                        code: 401 | 403, ..
                    } => Self::Authentication,
                    AppError::Network { .. } | AppError::RateLimit { .. } => Self::Network,
                    AppError::FileSystem { .. } => Self::FileSystem,
                    _ => Self::General,
                };
            }
            if e.downcast_ref::<std::io::Error>().is_some() {
                return Self::FileSystem;
            }
            if e.downcast_ref::<reqwest::Error>().is_some() {
                return Self::Network;
            }
            current = e.source();
        }
        Self::General
    }

    /// 画面表示用ラベル
    pub fn label(&self) -> &'static str {
        match self {
            Self::Authentication => "認証エラー",
            Self::Network => "ネットワークエラー",
            Self::FileSystem => "ファイルエラー",
            Self::General => "一般エラー",
        }
    }
}

/// エラー画面の「リトライ」で再実行できる操作
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryAction {
    /// 認可URLの生成
    GenerateAuthUrl,
    /// 認可コードの交換（認証画面に戻ってコードを再送信する）
    ExchangeToken,
    /// 録画の検索
    FetchRecordings,
    /// 選択済み録画のダウンロード
    Download,
}

/// GUIに表示するエラー
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorReport {
    pub message: String,
    pub kind: ErrorKind,
    /// 再実行できる操作（なければリトライボタンを出さない）
    pub retry: Option<RetryAction>,
}

impl ErrorReport {
    /// 種別不明・再実行なしのエラー
    pub fn general(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: ErrorKind::General,
            retry: None,
        }
    }

    /// エラー値から種別を判定して作成する
    ///
    /// # 事後条件
    /// - message は "<context>: <error>" 形式、kind は ErrorKind::classify(error)
    pub fn from_error(
        context: &str,
        error: &(dyn std::error::Error + 'static),
        retry: Option<RetryAction>,
    ) -> Self {
        Self {
            message: format!("{}: {}", context, error),
            kind: ErrorKind::classify(error),
            retry,
        }
    }
}

#[derive(Debug)]
pub enum AppMessage {
    AuthUrlGenerated(String),
    /// 認証完了（トークンは自動更新される認証セッション経由で取得する）
    AuthComplete(Arc<dyn TokenProvider>),
    /// 保存済みトークンからの認証セッション復元
    SessionRestored(Arc<dyn TokenProvider>),
    RecordingsLoaded(RecordingSearchResponse),
    /// 検索中に1回だけ表示する警告（AI要約の権限不足など）
    SearchWarning(String),
    /// 型付きのダウンロード進捗
    DownloadProgress(DownloadProgressEvent),
    /// バッチ終了（キャンセルされずに最後まで処理した。個別の失敗はログに出る）
    DownloadComplete(Vec<String>),
    /// バッチがキャンセルで終了した（キャンセル前に保存できたファイル）
    DownloadCancelled(Vec<String>),
    LogExported(String),
    SearchProgress(String),
    Error(ErrorReport),
}

#[derive(Debug, PartialEq)]
pub enum AppScreen {
    Config,     // SC002: 設定画面
    Auth,       // SC003: 認証画面
    Recordings, // SC004: 録画リスト画面
    Progress,   // SC005: ダウンロード進捗画面
    Error,      // SC006: エラー表示画面
}

/// 進捗画面の表示状態（型付き進捗イベントから導出する）
#[derive(Debug, Clone, Default)]
struct DownloadView {
    /// 全体進捗
    overall: OverallProgressSnapshot,
    /// 進行中のファイル（開始順）: (ファイル名, 受信バイト, 総バイト)
    active_files: Vec<(String, u64, Option<u64>)>,
    /// 現在表示中のファイル（最後に開始・更新されたもの）
    current_file: Option<String>,
}

impl DownloadView {
    /// 進捗イベントを反映する
    ///
    /// # 事後条件
    /// - 開始・進捗イベントのファイルが現在ファイルになる
    /// - 終了（完了・スキップ・失敗）したファイルは進行中から外れ、現在ファイルは残りの最新のものになる
    fn apply(&mut self, event: &DownloadProgressEvent) {
        match event {
            DownloadProgressEvent::FileStarted {
                file_name,
                total_bytes,
            } => self.update_file(file_name, 0, *total_bytes),
            DownloadProgressEvent::FileProgress {
                file_name,
                bytes_received,
                total_bytes,
            } => self.update_file(file_name, *bytes_received, *total_bytes),
            DownloadProgressEvent::FileRetrying { file_name, .. } => {
                let total = self
                    .active_files
                    .iter()
                    .find(|(name, _, _)| name == file_name)
                    .and_then(|(_, _, total)| *total);
                self.update_file(file_name, 0, total);
            }
            DownloadProgressEvent::FileCompleted { file_name, .. }
            | DownloadProgressEvent::FileSkipped { file_name, .. }
            | DownloadProgressEvent::FileFailed { file_name, .. } => {
                self.active_files.retain(|(name, _, _)| name != file_name);
                if self.current_file.as_deref() == Some(file_name.as_str()) {
                    self.current_file = self.active_files.last().map(|(name, _, _)| name.clone());
                }
            }
            DownloadProgressEvent::Overall(snapshot) => self.overall = snapshot.clone(),
            DownloadProgressEvent::Notice(_) => {}
        }
    }

    fn update_file(&mut self, file_name: &str, bytes: u64, total: Option<u64>) {
        match self
            .active_files
            .iter_mut()
            .find(|(name, _, _)| name == file_name)
        {
            Some(entry) => {
                entry.1 = bytes;
                entry.2 = total;
            }
            None => self
                .active_files
                .push((file_name.to_string(), bytes, total)),
        }
        self.current_file = Some(file_name.to_string());
    }

    /// 現在ファイルの (受信バイト, 総バイト)
    fn current_entry(&self) -> Option<(u64, Option<u64>)> {
        let current = self.current_file.as_deref()?;
        self.active_files
            .iter()
            .find(|(name, _, _)| name == current)
            .map(|(_, bytes, total)| (*bytes, *total))
    }

    /// 現在ファイルの進捗率（総バイト不明なら None）
    fn current_fraction(&self) -> Option<f32> {
        match self.current_entry()? {
            (bytes, Some(total)) if total > 0 => {
                Some((bytes as f64 / total as f64).min(1.0) as f32)
            }
            _ => None,
        }
    }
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
    /// ZoomDownloaderAppの新しいインスタンスを作成する
    ///
    /// 事前条件:
    /// - mpsc::channel() が正常に動作する
    ///
    /// 事後条件:
    /// - 初期状態のZoomDownloaderAppインスタンスが作成される
    /// - 全てのフィールドが適切なデフォルト値で初期化される
    /// - 内部通信チャンネルが正常に設定される
    fn default() -> Self {
        let mut app = Self::with_services(AppServices::default());

        // 初期ログエントリを追加
        app.add_log_entry(LogLevel::Info, "Application started".to_string(), None);
        app
    }
}

impl ZoomDownloaderApp {
    /// 指定サービスで初期状態のアプリを作成する
    ///
    /// # 事後条件
    /// - 設定画面・未認証・処理なしの状態
    fn with_services(services: AppServices) -> Self {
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
    fn ui_sender(&self) -> UiSender {
        UiSender {
            tx: self.sender.clone(),
            repaint: self.repaint.clone(),
        }
    }

    /// ダウンロードログに1行追加する
    ///
    /// # 事後条件
    /// - download_log.len() <= DOWNLOAD_LOG_CAPACITY（超えた分は古い行から捨てる）
    fn push_download_log(&mut self, line: String) {
        if self.download_log.len() >= DOWNLOAD_LOG_CAPACITY {
            self.download_log.pop_front();
        }
        self.download_log.push_back(line);
    }

    /// 型付き進捗イベントを表示状態とログに反映する
    ///
    /// # 事後条件
    /// - 進捗バー・現在ファイルが更新される
    /// - 意味のあるイベント（開始・完了・失敗・スキップ・再試行・補足）のみログ1行とステータスになる
    /// - 画面遷移はしない
    fn apply_download_event(&mut self, event: DownloadProgressEvent) {
        self.download_view.apply(&event);
        if let Some(line) = event.log_line() {
            self.status_message = line.clone();
            self.push_download_log(line);
        }
    }

    /// ダウンロード終了時の共通状態リセット
    ///
    /// # 事後条件
    /// - ダウンロード中・一時停止・キャンセル中フラグが解除され、制御ハンドルが破棄される
    /// - 進捗画面を表示中なら録画リスト画面へ戻る（ログは「ダウンロード」タブで引き続き確認できる）
    fn finish_download(&mut self) {
        self.is_downloading = false;
        self.is_download_paused = false;
        self.is_cancelling = false;
        self.download_control = None;
        self.download_view.active_files.clear();
        self.download_view.current_file = None;
        if self.current_screen == AppScreen::Progress {
            self.current_screen = AppScreen::Recordings;
        }
    }

    /// ログエントリを追加する
    ///
    /// # 事前条件
    /// - level は有効なLogLevelである
    /// - message は空でない文字列である
    ///
    /// # 事後条件
    /// - 新しいログエントリがlog_entriesに追加される
    /// - タイムスタンプが自動で設定される
    fn add_log_entry(&mut self, level: LogLevel, message: String, details: Option<String>) {
        let entry = LogEntry {
            timestamp: chrono::Local::now(),
            level,
            message,
            details,
        };
        self.log_entries.push(entry);

        // ログエントリ数制限（最大1000件）
        if self.log_entries.len() > 1000 {
            self.log_entries.remove(0);
        }
    }

    /// ログをファイルにエクスポートする
    ///
    /// # 事前条件
    /// - output_dir が有効なディレクトリパスである
    ///
    /// # 事後条件
    /// - ログファイルが指定ディレクトリに作成される
    /// - 成功時はファイルパスが返される
    fn export_logs(&self) -> Result<String, String> {
        let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let filename = format!("zoom_video_mover_log_{}.txt", timestamp);
        let filepath = std::path::Path::new(&self.output_dir).join(&filename);

        let mut log_content = String::new();
        log_content.push_str("=== Zoom Video Mover Log Export ===\n");
        log_content.push_str(&format!(
            "Export Time: {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        ));
        log_content.push_str(&format!("Total Entries: {}\n", self.log_entries.len()));
        log_content.push_str("=====================================\n\n");

        for entry in &self.log_entries {
            log_content.push_str(&format!(
                "[{}] {} - {}\n",
                entry.timestamp.format("%Y-%m-%d %H:%M:%S"),
                match entry.level {
                    LogLevel::Info => "INFO ",
                    LogLevel::Warning => "WARN ",
                    LogLevel::Error => "ERROR",
                    LogLevel::Debug => "DEBUG",
                },
                entry.message
            ));

            if let Some(details) = &entry.details {
                log_content.push_str(&format!("  Details: {}\n", details));
            }
            log_content.push('\n');
        }

        // 現在のアプリ状態も追加
        log_content.push_str("\n=== Current Application State ===\n");
        log_content.push_str(&format!("Current Screen: {:?}\n", self.current_screen));
        log_content.push_str(&format!("Config Loaded: {}\n", self.config_loaded));
        log_content.push_str(&format!("Is Authenticating: {}\n", self.is_authenticating));
        log_content.push_str(&format!("Is Downloading: {}\n", self.is_downloading));
        log_content.push_str(&format!(
            "Is Download Paused: {}\n",
            self.is_download_paused
        ));
        log_content.push_str(&format!(
            "Access Token Present: {}\n",
            self.auth_session.is_some()
        ));
        log_content.push_str(&format!(
            "Selected Recordings: {}\n",
            self.selected_recordings.len()
        ));
        log_content.push_str(&format!(
            "Progress: {:.1}%\n",
            self.download_view.overall.fraction() * 100.0
        ));

        match std::fs::write(&filepath, log_content) {
            Ok(_) => Ok(filepath.to_string_lossy().to_string()),
            Err(e) => Err(format!("Failed to write log file: {}", e)),
        }
    }

    /// ダウンロードを一時停止する
    ///
    /// # 副作用
    /// - ワーカーへ一時停止を通知する（実行中のファイルは次のチャンクで書き込みを止め、新しいファイルは開始しない）
    ///
    /// # 事後条件
    /// - ダウンロード中かつ未停止・未キャンセルの場合のみ is_download_paused = true
    pub fn pause_download(&mut self) {
        if self.is_downloading && !self.is_download_paused && !self.is_cancelling {
            if let Some(control) = &self.download_control {
                control.pause();
            }
            self.is_download_paused = true;
            self.status_message = "Download paused by user".to_string();
            self.push_download_log("Paused".to_string());
            self.add_log_entry(
                LogLevel::Info,
                "Download paused".to_string(),
                Some("User requested pause".to_string()),
            );
        }
    }

    /// ダウンロードを再開する
    ///
    /// # 副作用
    /// - ワーカーへ再開を通知する
    ///
    /// # 事後条件
    /// - 一時停止中かつ未キャンセルの場合のみ is_download_paused = false
    pub fn resume_download(&mut self) {
        if self.is_downloading && self.is_download_paused && !self.is_cancelling {
            if let Some(control) = &self.download_control {
                control.resume();
            }
            self.is_download_paused = false;
            self.status_message = "Download resumed".to_string();
            self.push_download_log("Resumed".to_string());
            self.add_log_entry(
                LogLevel::Info,
                "Download resumed".to_string(),
                Some("User requested resume".to_string()),
            );
        }
    }

    /// ダウンロードをキャンセルする
    ///
    /// # 副作用
    /// - ワーカーへキャンセルを通知する（実行中のダウンロードは中断され .part は削除、未開始のファイルは開始しない）
    ///
    /// # 事後条件
    /// - is_cancelling = true。ワーカー停止後に DownloadCancelled を受けて is_downloading = false になる
    pub fn cancel_download(&mut self) {
        if self.is_downloading && !self.is_cancelling {
            if let Some(control) = &self.download_control {
                control.cancel();
            }
            self.is_cancelling = true;
            self.is_download_paused = false;
            self.status_message = "Cancelling download...".to_string();
            self.push_download_log("Cancelling...".to_string());
            self.add_log_entry(
                LogLevel::Warning,
                "Download cancel requested".to_string(),
                Some("User requested cancellation".to_string()),
            );
        }
    }

    /// メッセージを処理する
    fn process_messages(&mut self) {
        while let Ok(msg) = self.receiver.try_recv() {
            match msg {
                AppMessage::AuthUrlGenerated(url) => {
                    self.auth_url = Some(url);
                    self.is_authenticating = true;
                    self.status_message =
                        "Auth URL generated. Please complete authentication in browser."
                            .to_string();
                }
                AppMessage::AuthComplete(session) => {
                    self.auth_session = Some(session);
                    self.is_authenticating = false;
                    self.auth_code.clear();
                    self.current_screen = AppScreen::Recordings;
                    self.status_message = "Authentication completed.".to_string();
                }
                AppMessage::SessionRestored(session) => {
                    if self.auth_session.is_none() && !self.is_authenticating {
                        self.auth_session = Some(session);
                        self.status_message = "Signed in using the saved session.".to_string();
                        self.add_log_entry(
                            LogLevel::Info,
                            "Saved authentication session restored".to_string(),
                            None,
                        );
                    }
                }
                AppMessage::RecordingsLoaded(recordings) => {
                    self.recordings = Some(recordings);
                    self.is_searching = false;
                    self.status_message = if self.search_warning.is_some() {
                        "Recordings loaded (with warnings).".to_string()
                    } else {
                        "Recordings loaded.".to_string()
                    };
                }
                AppMessage::SearchWarning(warning) => {
                    self.add_log_entry(LogLevel::Warning, warning.clone(), None);
                    self.search_warning = Some(warning);
                }
                AppMessage::SearchProgress(msg) => {
                    self.status_message = msg;
                }
                AppMessage::DownloadProgress(event) => {
                    self.apply_download_event(event);
                }
                AppMessage::DownloadComplete(files) => {
                    let failed = self.download_view.overall.failed_files;
                    self.finish_download();
                    self.status_message = if failed > 0 {
                        format!(
                            "Download completed: {} files ({} failed)",
                            files.len(),
                            failed
                        )
                    } else {
                        format!("Download completed: {} files", files.len())
                    };
                    self.push_download_log(format!("Completed: Downloaded {} files", files.len()));
                }
                AppMessage::DownloadCancelled(files) => {
                    self.finish_download();
                    self.status_message = format!(
                        "Download cancelled ({} files saved before cancel)",
                        files.len()
                    );
                    self.push_download_log(format!(
                        "Cancelled: {} files saved before cancel",
                        files.len()
                    ));
                    self.add_log_entry(LogLevel::Warning, "Download cancelled".to_string(), None);
                }
                AppMessage::LogExported(filepath) => {
                    self.add_log_entry(
                        LogLevel::Info,
                        format!("Log exported to: {}", filepath),
                        None,
                    );
                    self.status_message = format!("Log exported successfully: {}", filepath);
                }
                AppMessage::Error(report) => {
                    let ErrorReport {
                        message: err,
                        kind,
                        retry,
                    } = report;
                    self.is_authenticating = false;
                    if self.is_downloading {
                        self.finish_download();
                    }
                    self.is_searching = false;
                    self.error_kind = kind;
                    self.error_retry = retry;
                    self.error_message = err.clone();
                    self.error_details = format!(
                        "Timestamp: {}",
                        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
                    );
                    self.current_screen = AppScreen::Error;
                    self.status_message = format!("Error: {}", err);
                    self.add_log_entry(
                        LogLevel::Error,
                        err,
                        Some("Application error occurred".to_string()),
                    );
                }
            }
        }
    }

    /// UI更新ロジック（テストからも呼び出し可能）
    ///
    /// # 副作用
    /// - 初回呼び出し時に、バックグラウンド送信でGUIを起こす再描画コールバックを登録する
    /// - 検索・ダウンロード中のみ定期再描画を予約する（アイドル時は入力かメッセージ受信まで再描画しない）
    pub fn update_ui(&mut self, ctx: &egui::Context) {
        if self.repaint.is_none() {
            let ctx = ctx.clone();
            self.repaint = Some(Arc::new(move || ctx.request_repaint()));
        }
        self.process_messages();

        let panel_frame = egui::Frame::new()
            .fill(BG_BASE)
            .inner_margin(egui::Margin::same(24));

        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(ctx, |ui| {
                // ヘッダー
                ui.add(egui::Label::new(
                    egui::RichText::new("Zoom Video Mover")
                        .size(28.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                ));
                ui.add_space(4.0);

                // SC001: メイン画面 - タブコンテナ（ピル型）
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
                        let btn =
                            egui::Button::new(egui::RichText::new(label).color(if is_active {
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
            });

        if self.is_downloading || self.is_searching {
            ctx.request_repaint_after(BUSY_REPAINT_INTERVAL);
        }
    }

    /// SC002: 設定画面をレンダリングする
    fn render_config(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("設定")
                .size(26.0)
                .strong()
                .color(TEXT_PRIMARY),
        ));
        ui.add(egui::Label::new(
            egui::RichText::new("Zoom API接続の設定を行います")
                .size(14.0)
                .color(TEXT_SECONDARY),
        ));
        ui.add_space(8.0);

        // 設定フォーム（カード内）
        card_frame().show(ui, |ui| {
            let field_width = (ui.available_width() - 180.0 - 20.0).max(300.0);
            egui::Grid::new("config_grid")
                .num_columns(2)
                .spacing([20.0, 12.0])
                .show(ui, |ui| {
                    // CF001: Client ID入力
                    ui.add(egui::Label::new(
                        egui::RichText::new("Client ID").color(TEXT_SECONDARY),
                    ));
                    let id_changed = ui
                        .add_sized(
                            [field_width, 30.0],
                            egui::TextEdit::singleline(&mut self.client_id),
                        )
                        .changed();
                    ui.end_row();

                    // CF002: Client Secret入力 (パスワード形式)
                    ui.add(egui::Label::new(
                        egui::RichText::new("Client Secret").color(TEXT_SECONDARY),
                    ));
                    let secret_changed = ui
                        .add_sized(
                            [field_width, 30.0],
                            egui::TextEdit::singleline(&mut self.client_secret).password(true),
                        )
                        .changed();
                    ui.end_row();
                    if id_changed || secret_changed {
                        self.on_credentials_edited();
                    }

                    // CF003: 出力ディレクトリ入力
                    ui.add(egui::Label::new(
                        egui::RichText::new("Output Directory").color(TEXT_SECONDARY),
                    ));
                    if self.output_dir.is_empty() {
                        self.output_dir = self.get_default_downloads_dir();
                    }
                    ui.add_sized(
                        [field_width, 30.0],
                        egui::TextEdit::singleline(&mut self.output_dir),
                    );
                    ui.end_row();
                });
        });

        ui.add_space(12.0);

        // CF004 & CF005: 設定保存・読込ボタン
        ui.horizontal(|ui| {
            let save_button =
                egui::Button::new(egui::RichText::new("設定を保存").color(TEXT_ON_PRIMARY))
                    .fill(BTN_SAVE)
                    .corner_radius(egui::CornerRadius::same(8));
            if ui.add_sized([140.0, 40.0], save_button).clicked() {
                self.save_config();
            }

            ui.add_space(12.0);

            let load_button =
                egui::Button::new(egui::RichText::new("設定を読込").color(TEXT_ON_PRIMARY))
                    .fill(BTN_LOAD)
                    .corner_radius(egui::CornerRadius::same(8));
            if ui.add_sized([140.0, 40.0], load_button).clicked() {
                self.load_config();
            }
        });

        ui.add_space(12.0);

        // 入力検証とバリデーションメッセージ（色付きフレーム）
        if self.client_id.is_empty() {
            egui::Frame::new()
                .fill(WARNING_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, WARNING_TEXT))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("Client ID is required").color(WARNING_TEXT),
                    ));
                });
        } else if self.client_secret.is_empty() {
            egui::Frame::new()
                .fill(WARNING_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, WARNING_TEXT))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("Client Secret is required").color(WARNING_TEXT),
                    ));
                });
        } else {
            egui::Frame::new()
                .fill(SUCCESS_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, SUCCESS_TEXT))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("設定が有効です").color(SUCCESS_TEXT),
                    ));
                });
        }
    }

    /// 資格情報（Client ID / Secret）が編集されたときに設定済みフラグを更新する
    ///
    /// # 事後条件
    /// - config_loaded == (client_id と client_secret がともに空でない)
    pub fn on_credentials_edited(&mut self) {
        self.config_loaded = !self.client_id.is_empty() && !self.client_secret.is_empty();
    }
}

impl eframe::App for ZoomDownloaderApp {
    /// GUI の更新処理を実行する（画面仕様準拠・タブベース）
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_ui(ctx);
    }
}

impl ZoomDownloaderApp {
    /// SC003: 認証画面をレンダリングする
    fn render_auth(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("認証")
                .size(26.0)
                .strong()
                .color(TEXT_PRIMARY),
        ));
        ui.add(egui::Label::new(
            egui::RichText::new("Zoom OAuthで接続します")
                .size(14.0)
                .color(TEXT_SECONDARY),
        ));
        ui.add_space(8.0);

        // 認証状態バッジ
        card_frame().show(ui, |ui| {
            let (badge_text, badge_bg, badge_fg) = if self.auth_session.is_some() {
                ("Authenticated", SUCCESS_BG, SUCCESS_TEXT)
            } else if self.is_authenticating {
                ("Waiting for Code", WARNING_BG, WARNING_TEXT)
            } else if self.auth_url.is_some() {
                ("Auth URL Generated", WARNING_BG, WARNING_TEXT)
            } else {
                ("Ready", Color32::from_gray(240), TEXT_SECONDARY)
            };

            egui::Frame::new()
                .fill(badge_bg)
                .corner_radius(egui::CornerRadius::same(16))
                .inner_margin(egui::Margin::symmetric(14, 6))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new(badge_text).color(badge_fg).size(14.0),
                    ));
                });

            ui.add_space(12.0);

            if self.auth_session.is_none() {
                if !self.is_authenticating {
                    // AU001: 認証開始ボタン
                    let btn =
                        egui::Button::new(egui::RichText::new("認証開始").color(TEXT_ON_PRIMARY))
                            .fill(PRIMARY)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui.add_sized([140.0, 40.0], btn).clicked() {
                        self.start_authentication();
                    }
                } else {
                    self.render_auth_in_progress(ui);
                }
            } else {
                ui.add(egui::Label::new(
                    egui::RichText::new("Authenticated").color(SUCCESS_TEXT),
                ));
                let btn = egui::Button::new("Reset Authentication")
                    .corner_radius(egui::CornerRadius::same(8));
                if ui.add(btn).clicked() {
                    self.sign_out();
                }
            }
        });
    }

    /// SC003: 認証進行中の詳細UIをレンダリングする
    fn render_auth_in_progress(&mut self, ui: &mut egui::Ui) {
        if let Some(url) = &self.auth_url {
            // AU002: Auth URL表示
            ui.add(egui::Label::new(
                egui::RichText::new("Auth URL").color(TEXT_SECONDARY),
            ));
            let mut url_display = url.clone();
            ui.add_sized(
                [ui.available_width(), 60.0],
                egui::TextEdit::multiline(&mut url_display),
            );

            let url_for_open = url.clone();
            ui.horizontal(|ui| {
                // AU003: URLコピーボタン
                let copy_btn =
                    egui::Button::new("コピー").corner_radius(egui::CornerRadius::same(8));
                if ui.add(copy_btn).clicked() {
                    ui.ctx().copy_text(url_for_open.clone());
                }

                // AU004: ブラウザ起動ボタン（サービス経由）
                let open_btn =
                    egui::Button::new(egui::RichText::new("ブラウザで開く").color(TEXT_ON_PRIMARY))
                        .fill(PRIMARY)
                        .corner_radius(egui::CornerRadius::same(8));
                if ui.add(open_btn).clicked() {
                    let _ = self.services.browser_launcher.open_url(&url_for_open);
                }
            });

            ui.add_space(12.0);

            // AU005: 認証コード入力（リダイレクト先URL全体の貼り付けも可）
            ui.add(egui::Label::new(
                egui::RichText::new("Authorization Code (or the full redirect URL)")
                    .color(TEXT_SECONDARY),
            ));
            ui.add_sized(
                [ui.available_width(), 30.0],
                egui::TextEdit::singleline(&mut self.auth_code),
            );

            ui.add_space(10.0);

            // AU006: 認証完了ボタン
            let complete_btn =
                egui::Button::new(egui::RichText::new("認証完了").color(TEXT_ON_PRIMARY))
                    .fill(PRIMARY)
                    .corner_radius(egui::CornerRadius::same(8));
            if ui
                .add_enabled(!self.auth_code.is_empty(), complete_btn)
                .clicked()
            {
                self.complete_authentication();
            }
        }
    }

    /// SC004: 録画リスト画面をレンダリングする
    fn render_recordings(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("録画リスト")
                .size(26.0)
                .strong()
                .color(TEXT_PRIMARY),
        ));
        ui.add_space(8.0);

        // 検索期間設定（カード内）
        card_frame().show(ui, |ui| {
            ui.add(egui::Label::new(
                egui::RichText::new("検索期間").color(TEXT_SECONDARY),
            ));
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new("From").color(TEXT_SECONDARY),
                ));
                if self.from_date.is_empty() {
                    let today = Local::now().date_naive();
                    let month_start = today.with_day(1).unwrap();
                    self.from_date = month_start.format("%Y-%m-%d").to_string();
                }
                ui.add_sized(
                    [150.0, 30.0],
                    egui::TextEdit::singleline(&mut self.from_date),
                );

                ui.add(egui::Label::new(
                    egui::RichText::new("To").color(TEXT_SECONDARY),
                ));
                if self.to_date.is_empty() {
                    self.to_date = Local::now().date_naive().format("%Y-%m-%d").to_string();
                }
                ui.add_sized([150.0, 30.0], egui::TextEdit::singleline(&mut self.to_date));

                // RL003: 検索実行ボタン
                if self.is_searching {
                    ui.add(egui::Spinner::new().size(20.0));
                    let disabled_btn =
                        egui::Button::new(egui::RichText::new("検索中...").color(TEXT_SECONDARY))
                            .fill(BORDER_DEFAULT)
                            .corner_radius(egui::CornerRadius::same(8));
                    ui.add_sized([120.0, 36.0], disabled_btn);
                } else {
                    let search_btn =
                        egui::Button::new(egui::RichText::new("検索実行").color(TEXT_ON_PRIMARY))
                            .fill(PRIMARY)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui.add_sized([120.0, 36.0], search_btn).clicked() {
                        self.fetch_recordings();
                    }
                }
            });
        });

        // 検索時の警告（AI要約の権限不足など）
        if let Some(warning) = &self.search_warning {
            egui::Frame::new()
                .fill(WARNING_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, WARNING_TEXT))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new(warning).color(WARNING_TEXT),
                    ));
                });
        }

        // 録画リスト表示
        if let Some(recordings) = &self.recordings {
            let meeting_uuids: Vec<String> =
                recordings.meetings.iter().map(|m| m.uuid.clone()).collect();

            card_frame().show(ui, |ui| {
                // ヘッダー行: 選択数バッジ + 全選択/全解除
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("録画一覧").strong().color(TEXT_PRIMARY),
                    ));

                    // 選択数バッジ
                    egui::Frame::new()
                        .fill(PRIMARY)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(10, 3))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(
                                egui::RichText::new(format!("{}", self.selected_recordings.len()))
                                    .color(TEXT_ON_PRIMARY)
                                    .size(13.0),
                            ));
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let deselect_btn =
                            egui::Button::new("全解除").corner_radius(egui::CornerRadius::same(8));
                        if ui.add(deselect_btn).clicked() {
                            self.selected_recordings.clear();
                        }
                        let select_btn =
                            egui::Button::new("全選択").corner_radius(egui::CornerRadius::same(8));
                        if ui.add(select_btn).clicked() {
                            for uuid in &meeting_uuids {
                                self.selected_recordings.insert(uuid.clone());
                            }
                        }
                    });
                });

                ui.add_space(6.0);

                // 録画リスト
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for meeting in &recordings.meetings {
                            ui.horizontal(|ui| {
                                let mut meeting_selected =
                                    self.selected_recordings.contains(&meeting.uuid);
                                if ui
                                    .checkbox(
                                        &mut meeting_selected,
                                        format!("Meeting - {}", meeting.topic),
                                    )
                                    .changed()
                                {
                                    if meeting_selected {
                                        self.selected_recordings.insert(meeting.uuid.clone());
                                    } else {
                                        self.selected_recordings.remove(&meeting.uuid);
                                    }
                                }
                            });

                            for file in &meeting.recording_files {
                                ui.horizontal(|ui| {
                                    ui.add_space(20.0);
                                    let file_id = format!("{}-{}", meeting.uuid, file.stable_id());
                                    let mut file_selected =
                                        self.selected_recordings.contains(&file_id);
                                    let ext_display = if file.file_extension.is_empty() {
                                        file.file_type.to_string()
                                    } else {
                                        file.file_extension.clone()
                                    };
                                    if ui
                                        .checkbox(
                                            &mut file_selected,
                                            format!(
                                                "{} ({}) - {}MB",
                                                file.file_type,
                                                ext_display,
                                                file.file_size / 1024 / 1024
                                            ),
                                        )
                                        .changed()
                                    {
                                        if file_selected {
                                            self.selected_recordings.insert(file_id);
                                        } else {
                                            self.selected_recordings.remove(&file_id);
                                        }
                                    }
                                });
                            }
                            ui.add_space(5.0);
                        }
                    });
            });

            ui.add_space(8.0);

            // ダウンロードボタン
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new(format!(
                        "Selected: {} items",
                        self.selected_recordings.len()
                    ))
                    .color(TEXT_SECONDARY),
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let dl_btn = egui::Button::new(
                        egui::RichText::new("ダウンロード").color(TEXT_ON_PRIMARY),
                    )
                    .fill(PRIMARY)
                    .corner_radius(egui::CornerRadius::same(8));
                    if ui
                        .add_enabled(
                            !self.selected_recordings.is_empty() && !self.is_downloading,
                            dl_btn,
                        )
                        .clicked()
                    {
                        self.start_download();
                    }
                });
            });
        } else {
            // 空状態
            card_frame().show(ui, |ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new(
                        "録画データを読み込むには検索実行ボタンをクリックしてください。",
                    )
                    .color(TEXT_SECONDARY),
                ));
            });
        }
    }

    /// SC005: ダウンロード進捗画面をレンダリングする
    fn render_progress(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("ダウンロード進捗")
                .size(26.0)
                .strong()
                .color(TEXT_PRIMARY),
        ));
        ui.add_space(8.0);

        // 進捗カード
        card_frame().show(ui, |ui| {
            // PR001: 全体進捗バー
            let overall = &self.download_view.overall;
            ui.add(egui::Label::new(
                egui::RichText::new(format!(
                    "Overall Progress ({}/{} files)",
                    overall.finished_files(),
                    overall.total_files
                ))
                .color(TEXT_SECONDARY),
            ));
            ui.add(
                egui::ProgressBar::new(overall.fraction())
                    .fill(PROGRESS_FILL)
                    .corner_radius(egui::CornerRadius::same(6))
                    .desired_height(12.0)
                    .show_percentage(),
            );

            ui.add_space(10.0);

            // PR002: 現在ファイル名
            if let Some(current_file) = &self.download_view.current_file {
                ui.add(egui::Label::new(
                    egui::RichText::new(format!("Current: {}", current_file)).color(TEXT_PRIMARY),
                ));

                // PR003: ファイル進捗バー（総サイズ不明時は受信量のみ表示）
                let bytes = self
                    .download_view
                    .current_entry()
                    .map(|(bytes, _)| bytes)
                    .unwrap_or(0);
                let bar = match self.download_view.current_fraction() {
                    Some(fraction) => egui::ProgressBar::new(fraction).show_percentage(),
                    None => egui::ProgressBar::new(0.0)
                        .text(format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)),
                };
                ui.add(
                    bar.fill(PROGRESS_FILL)
                        .corner_radius(egui::CornerRadius::same(6))
                        .desired_height(12.0),
                );
            }

            ui.add_space(12.0);

            // PR004 & PR005: 制御ボタン
            ui.horizontal(|ui| {
                let controls_enabled = self.is_downloading && !self.is_cancelling;
                if self.is_download_paused {
                    let resume_button =
                        egui::Button::new(egui::RichText::new("再開").color(TEXT_ON_PRIMARY))
                            .fill(BTN_SAVE)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui
                        .add_enabled_ui(controls_enabled, |ui| {
                            ui.add_sized([120.0, 40.0], resume_button)
                        })
                        .inner
                        .clicked()
                    {
                        self.resume_download();
                    }
                } else {
                    let pause_button =
                        egui::Button::new(egui::RichText::new("一時停止").color(TEXT_ON_PRIMARY))
                            .fill(BTN_PAUSE)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui
                        .add_enabled_ui(controls_enabled, |ui| {
                            ui.add_sized([120.0, 40.0], pause_button)
                        })
                        .inner
                        .clicked()
                    {
                        self.pause_download();
                    }
                }

                ui.add_space(8.0);

                let cancel_label = if self.is_cancelling {
                    "キャンセル中..."
                } else {
                    "キャンセル"
                };
                let cancel_button =
                    egui::Button::new(egui::RichText::new(cancel_label).color(TEXT_ON_PRIMARY))
                        .fill(BTN_CANCEL)
                        .corner_radius(egui::CornerRadius::same(8));
                if ui
                    .add_enabled_ui(controls_enabled, |ui| {
                        ui.add_sized([120.0, 40.0], cancel_button)
                    })
                    .inner
                    .clicked()
                {
                    self.cancel_download();
                }
            });
        });

        // ログカード（表示行のみ描画する）
        card_frame().show(ui, |ui| {
            ui.add(egui::Label::new(
                egui::RichText::new("Download Log")
                    .strong()
                    .color(TEXT_PRIMARY),
            ));
            ui.add_space(4.0);
            let font = egui::FontId::proportional(13.0);
            let row_height = ui.fonts(|f| f.row_height(&font));
            egui::ScrollArea::vertical()
                .max_height(200.0)
                .auto_shrink([false, true])
                .stick_to_bottom(true)
                .show_rows(ui, row_height, self.download_log.len(), |ui, row_range| {
                    for msg in self.download_log.range(row_range) {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(msg)
                                    .font(font.clone())
                                    .color(TEXT_SECONDARY),
                            )
                            .truncate(),
                        );
                    }
                });
        });

        ui.add_space(6.0);

        // PR007: 統計情報
        let overall = &self.download_view.overall;
        ui.add(egui::Label::new(
            egui::RichText::new(format!(
                "Completed: {} / Skipped: {} / Failed: {}",
                overall.completed_files, overall.skipped_files, overall.failed_files
            ))
            .size(14.0)
            .color(TEXT_SECONDARY),
        ));
        ui.add(egui::Label::new(
            egui::RichText::new(format!("Status: {}", self.status_message))
                .size(14.0)
                .color(TEXT_SECONDARY),
        ));
    }

    /// SC006: エラー表示画面をレンダリングする
    fn render_error(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("エラー")
                .size(26.0)
                .strong()
                .color(ERROR_TEXT),
        ));
        ui.add_space(8.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // エラー種別（エラー発生元の型から判定済み）
            let error_kind = self.error_kind;
            let error_type = error_kind.label();

            // エラー詳細カード（赤枠）
            error_card_frame().show(ui, |ui| {
                // エラー種別バッジ
                egui::Frame::new()
                    .fill(ERROR)
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(
                            egui::RichText::new(error_type)
                                .color(TEXT_ON_PRIMARY)
                                .size(13.0),
                        ));
                    });

                ui.add_space(8.0);

                // エラーメッセージ
                ui.add(egui::Label::new(
                    egui::RichText::new("エラーメッセージ")
                        .color(ERROR_TEXT)
                        .size(14.0),
                ));
                let error_width = ui.available_width();
                ui.add_sized(
                    [error_width, 40.0],
                    egui::TextEdit::multiline(&mut self.error_message.clone())
                        .desired_width(f32::INFINITY),
                );

                ui.add_space(6.0);

                // 詳細情報
                ui.add(egui::Label::new(
                    egui::RichText::new("詳細情報").color(ERROR_TEXT).size(14.0),
                ));
                ui.add_sized(
                    [error_width, 50.0],
                    egui::TextEdit::multiline(&mut self.error_details.clone())
                        .desired_width(f32::INFINITY),
                );
            });

            // 推奨アクション（通常カード）
            card_frame().show(ui, |ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new("推奨アクション")
                        .strong()
                        .color(TEXT_PRIMARY),
                ));
                ui.add_space(4.0);
                match error_kind {
                    ErrorKind::Authentication => {
                        ui.label("・設定画面でClient IDとClient Secretを確認してください");
                        ui.label("・Zoom Developer Appの設定を確認してください");
                    }
                    ErrorKind::Network => {
                        ui.label("・インターネット接続を確認してください");
                        ui.label("・ファイアウォール設定を確認してください");
                    }
                    ErrorKind::FileSystem => {
                        ui.label("・ディスク容量を確認してください");
                        ui.label("・出力ディレクトリの権限を確認してください");
                    }
                    ErrorKind::General => {
                        ui.label("・設定を確認してからリトライしてください");
                    }
                }
            });

            ui.add_space(8.0);

            // アクションボタン
            ui.horizontal(|ui| {
                // 失敗した操作を再実行できる場合のみ表示する
                if self.error_retry.is_some() {
                    let retry_btn =
                        egui::Button::new(egui::RichText::new("リトライ").color(TEXT_ON_PRIMARY))
                            .fill(PRIMARY)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui.add_sized([120.0, 40.0], retry_btn).clicked() {
                        self.retry_last_operation();
                    }
                }

                let back_btn = egui::Button::new("設定に戻る")
                    .corner_radius(egui::CornerRadius::same(8))
                    .stroke(egui::Stroke::new(1.0, PRIMARY));
                if ui.add_sized([120.0, 40.0], back_btn).clicked() {
                    self.error_message.clear();
                    self.error_details.clear();
                    self.current_screen = AppScreen::Config;
                }

                let log_button =
                    egui::Button::new(egui::RichText::new("ログ出力").color(TEXT_ON_PRIMARY))
                        .fill(BTN_LOAD)
                        .corner_radius(egui::CornerRadius::same(8));
                if ui.add_sized([120.0, 40.0], log_button).clicked() {
                    let sender = self.ui_sender();
                    match self.export_logs() {
                        Ok(filepath) => {
                            sender.send(AppMessage::LogExported(filepath));
                        }
                        Err(error_msg) => {
                            sender.send(AppMessage::Error(ErrorReport {
                                message: format!("Failed to export log: {}", error_msg),
                                kind: ErrorKind::FileSystem,
                                retry: None,
                            }));
                        }
                    }
                }
            });
        });
    }

    /// エラー画面から、失敗した操作を再実行する
    ///
    /// # 事後条件
    /// - error_retry が Some の場合: エラー表示を消し、対応する操作を再実行する
    ///   （認可コード交換は入力済みのコードで再送信する）
    /// - None の場合: 何もしない
    pub fn retry_last_operation(&mut self) {
        let Some(action) = self.error_retry.take() else {
            return;
        };
        self.error_message.clear();
        self.error_details.clear();
        match action {
            RetryAction::GenerateAuthUrl => {
                self.current_screen = AppScreen::Auth;
                self.start_authentication();
            }
            RetryAction::ExchangeToken => {
                self.current_screen = AppScreen::Auth;
                self.is_authenticating = self.auth_url.is_some();
                if self.is_authenticating && !self.auth_code.is_empty() {
                    self.complete_authentication();
                }
            }
            RetryAction::FetchRecordings => {
                self.current_screen = AppScreen::Recordings;
                self.fetch_recordings();
            }
            RetryAction::Download => {
                self.current_screen = AppScreen::Recordings;
                self.start_download();
            }
        }
    }

    /// 録画データを取得する（サービス経由）
    fn fetch_recordings(&mut self) {
        // 日付バリデーション
        let from_parsed = chrono::NaiveDate::parse_from_str(&self.from_date, "%Y-%m-%d");
        let to_parsed = chrono::NaiveDate::parse_from_str(&self.to_date, "%Y-%m-%d");

        match (from_parsed, to_parsed) {
            (Err(_), _) => {
                self.status_message = "エラー: 開始日の形式が不正です (YYYY-MM-DD)".to_string();
                return;
            }
            (_, Err(_)) => {
                self.status_message = "エラー: 終了日の形式が不正です (YYYY-MM-DD)".to_string();
                return;
            }
            (Ok(from), Ok(to)) if from > to => {
                self.status_message = "エラー: 開始日は終了日以前にしてください".to_string();
                return;
            }
            _ => {} // OK
        }

        if let Some(session) = &self.auth_session {
            self.is_searching = true;
            self.search_warning = None;
            self.status_message = "録画を検索中...".to_string();

            let session = Arc::clone(session);
            let from_date = self.from_date.clone();
            let to_date = self.to_date.clone();
            let sender = self.ui_sender();
            let recording_service = Arc::clone(&self.services.recording_service);

            thread::spawn(move || {
                match recording_service.get_recordings(
                    session,
                    "me",
                    &from_date,
                    &to_date,
                    sender.clone(),
                ) {
                    Ok(recordings) => {
                        let _ = sender.send(AppMessage::RecordingsLoaded(recordings));
                    }
                    Err(e) => {
                        sender.send(AppMessage::Error(ErrorReport::from_error(
                            "Failed to fetch recordings",
                            &*e,
                            Some(RetryAction::FetchRecordings),
                        )));
                    }
                }
            });
        }
    }

    /// 設定ファイルのパス（`<config_dir>/ZoomVideoMover/config.toml`、取得できなければ ./config.toml）
    fn config_path() -> String {
        crate::default_config_path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| crate::LEGACY_CONFIG_PATH.to_string())
    }

    /// 設定ファイルを読み込み、GUI状態を更新する（サービス経由）
    ///
    /// # 副作用
    /// - 新しい場所に設定がなく ./config.toml がある場合はコピーして移行する（旧ファイルは残す）
    ///
    /// # 事後条件
    /// - 移行した場合は旧ファイル削除を促すメッセージがステータス・ログに表示される
    fn load_config(&mut self) {
        let path = Self::config_path();
        let migrated = if path != crate::LEGACY_CONFIG_PATH {
            match self
                .services
                .config_service
                .migrate_legacy_config(crate::LEGACY_CONFIG_PATH, &path)
            {
                Ok(migrated) => migrated,
                Err(e) => {
                    self.add_log_entry(
                        LogLevel::Warning,
                        format!("Failed to migrate ./config.toml to {}: {}", path, e),
                        None,
                    );
                    false
                }
            }
        } else {
            false
        };

        self.load_config_from(&path);

        if migrated {
            let message = format!(
                "Settings were migrated from ./config.toml to {}. The old file ./config.toml still contains the client secret in plain text and can be deleted.",
                path
            );
            self.status_message = format!("{} {}", self.status_message, message);
            self.add_log_entry(LogLevel::Warning, message, None);
        }
    }

    /// 指定パスの設定ファイルを読み込み、GUI状態を更新する（サービス経由）
    ///
    /// # 副作用
    /// - ファイルが存在しない場合のみサンプル設定ファイルを作成する
    /// - status_message / ログを更新する
    ///
    /// # 事後条件
    /// - 読込成功時: client_id / client_secret が更新され config_loaded = true
    /// - ファイルが存在しない場合: サンプル設定ファイルが作成される
    /// - 読込・パースに失敗した場合: 既存ファイルは一切変更されず、エラーが表示される
    fn load_config_from(&mut self, path: &str) {
        match self.services.config_service.load_config(path) {
            Ok(config) => {
                self.client_id = config.client_id;
                self.client_secret = config.client_secret;
                self.config_loaded = true;
                self.status_message = "Configuration loaded".to_string();
                self.restore_session();
            }
            Err(e) => {
                let not_found = e
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound);
                if not_found {
                    match self.services.config_service.create_sample_config(path) {
                        Ok(()) => {
                            self.status_message =
                                format!("Configuration file not found. Created {}.", path);
                        }
                        Err(create_err) => {
                            self.status_message = format!(
                                "Configuration file not found and failed to create {}: {}",
                                path, create_err
                            );
                        }
                    }
                } else {
                    // パースエラー等: ユーザーの設定（client_secret等）を上書きしない。
                    // TOMLエラーのDisplayは該当行の抜粋（秘密情報を含みうる）を含むため、
                    // メッセージ部分のみを表示する。
                    let detail = match e.downcast_ref::<toml::de::Error>() {
                        Some(toml_err) => toml_err.message().trim().to_string(),
                        None => e.to_string(),
                    };
                    let message = format!(
                        "Failed to load configuration ({}): {}. The file was left unchanged; please fix it manually.",
                        path, detail
                    );
                    self.status_message = message.clone();
                    self.add_log_entry(LogLevel::Error, message, None);
                }
            }
        }
    }

    /// 現在のGUI設定をファイルに保存する（サービス経由）
    fn save_config(&mut self) {
        let config = Config {
            client_id: self.client_id.clone(),
            client_secret: self.client_secret.clone(),
            redirect_uri: Some("http://localhost:8080/callback".to_string()),
        };

        match self
            .services
            .config_service
            .save_config(&config, &Self::config_path())
        {
            Ok(_) => {
                self.status_message = "Configuration saved".to_string();
            }
            Err(e) => {
                self.status_message = format!("Failed to save configuration: {}", e);
            }
        }
    }

    fn get_default_downloads_dir(&self) -> String {
        if cfg!(windows) {
            match dirs::download_dir() {
                Some(path) => path.join("ZoomRecordings").to_string_lossy().to_string(),
                None => ".\\downloads".to_string(),
            }
        } else {
            "./downloads".to_string()
        }
    }

    /// 認証開始（サービス経由）
    fn start_authentication(&mut self) {
        let client_id = self.client_id.clone();
        let client_secret = self.client_secret.clone();
        let sender = self.ui_sender();
        let auth_service = Arc::clone(&self.services.auth_service);

        thread::spawn(
            move || match auth_service.generate_auth_url(&client_id, &client_secret) {
                Ok(url) => {
                    sender.send(AppMessage::AuthUrlGenerated(url));
                }
                Err(e) => {
                    sender.send(AppMessage::Error(ErrorReport::from_error(
                        "Auth URL generation error",
                        &*e,
                        Some(RetryAction::GenerateAuthUrl),
                    )));
                }
            },
        );
    }

    /// 保存済みトークンから認証セッションを復元する（サービス経由・バックグラウンド）
    ///
    /// # 副作用
    /// - 別スレッドで保存済みトークンを読み込み、あれば SessionRestored を送信する
    ///
    /// # 事後条件
    /// - 未認証かつ資格情報が入力済みの場合のみ復元を試みる。失敗はログのみ（画面遷移しない）
    fn restore_session(&mut self) {
        if self.auth_session.is_some()
            || self.is_authenticating
            || self.client_id.is_empty()
            || self.client_secret.is_empty()
        {
            return;
        }
        let client_id = self.client_id.clone();
        let client_secret = self.client_secret.clone();
        let sender = self.ui_sender();
        let auth_service = Arc::clone(&self.services.auth_service);

        thread::spawn(
            move || match auth_service.restore_session(&client_id, &client_secret) {
                Ok(Some(session)) => {
                    sender.send(AppMessage::SessionRestored(session));
                }
                Ok(None) => {}
                Err(e) => log::warn!("Failed to restore saved session: {}", e),
            },
        );
    }

    /// サインアウト（保存済みトークンを削除し、認証状態をリセット）
    ///
    /// # 事後条件
    /// - auth_session / auth_url / auth_code がクリアされる
    fn sign_out(&mut self) {
        if let Err(e) = self.services.auth_service.sign_out() {
            self.add_log_entry(
                LogLevel::Warning,
                format!("Failed to delete saved session: {}", e),
                None,
            );
        }
        self.auth_session = None;
        self.auth_url = None;
        self.auth_code.clear();
        self.is_authenticating = false;
    }

    /// 認証完了（サービス経由）
    fn complete_authentication(&mut self) {
        let client_id = self.client_id.clone();
        let client_secret = self.client_secret.clone();
        let auth_code = self.auth_code.clone();
        let sender = self.ui_sender();
        let auth_service = Arc::clone(&self.services.auth_service);

        thread::spawn(move || {
            match auth_service.exchange_code_for_token(&client_id, &client_secret, &auth_code) {
                Ok(session) => {
                    sender.send(AppMessage::AuthComplete(session));
                }
                Err(e) => {
                    sender.send(AppMessage::Error(ErrorReport::from_error(
                        "Token acquisition error",
                        &*e,
                        Some(RetryAction::ExchangeToken),
                    )));
                }
            }
        });
    }

    /// ダウンロード開始（サービス経由）
    ///
    /// # 副作用
    /// - バックグラウンドスレッドでダウンロードを開始する
    ///
    /// # 事前条件
    /// - 認証済みかつ録画リスト取得済み、ダウンロード中でない
    ///
    /// # 事後条件
    /// - 進捗表示・ログがリセットされ、進捗画面へ1回だけ切り替わる
    /// - 終了時は DownloadComplete / DownloadCancelled / Error のいずれかが届く
    pub fn start_download(&mut self) {
        if self.is_downloading {
            return;
        }
        if let (Some(session), Some(recordings)) = (&self.auth_session, &self.recordings) {
            let session = Arc::clone(session);
            let recordings = recordings.clone();
            let output_dir = self.output_dir.clone();
            let selected: Vec<String> = self.selected_recordings.iter().cloned().collect();
            let sender = self.ui_sender();
            let download_service = Arc::clone(&self.services.download_service);
            let control = DownloadControl::new();

            self.is_downloading = true;
            self.is_download_paused = false;
            self.is_cancelling = false;
            self.download_control = Some(control.clone());
            self.download_log.clear();
            self.download_view = DownloadView::default();
            self.status_message = "Starting download...".to_string();
            self.current_screen = AppScreen::Progress;

            thread::spawn(move || {
                let message = match download_service.download_files(
                    session,
                    &recordings,
                    &selected,
                    &output_dir,
                    sender.clone(),
                    control.clone(),
                ) {
                    Ok(DownloadOutcome::Completed(files)) => AppMessage::DownloadComplete(files),
                    Ok(DownloadOutcome::Cancelled(files)) => AppMessage::DownloadCancelled(files),
                    // キャンセル後の失敗はキャンセルとして扱う
                    Err(_) if control.is_cancelled() => AppMessage::DownloadCancelled(vec![]),
                    Err(e) => AppMessage::Error(ErrorReport::from_error(
                        "Download error",
                        &*e,
                        Some(RetryAction::Download),
                    )),
                };
                sender.send(message);
            });
        }
    }
}

// テスト用アクセサ・ファクトリ
#[cfg(any(test, feature = "test-support"))]
impl ZoomDownloaderApp {
    pub fn new_with_services(services: AppServices) -> Self {
        Self::with_services(services)
    }

    pub fn current_screen(&self) -> &AppScreen {
        &self.current_screen
    }

    pub fn sender(&self) -> &mpsc::Sender<AppMessage> {
        &self.sender
    }

    pub fn is_authenticating(&self) -> bool {
        self.is_authenticating
    }

    pub fn is_downloading(&self) -> bool {
        self.is_downloading
    }

    pub fn is_searching(&self) -> bool {
        self.is_searching
    }

    pub fn is_download_paused(&self) -> bool {
        self.is_download_paused
    }

    pub fn is_authenticated(&self) -> bool {
        self.auth_session.is_some()
    }

    pub fn config_loaded(&self) -> bool {
        self.config_loaded
    }

    pub fn error_message(&self) -> &str {
        &self.error_message
    }

    pub fn status_message(&self) -> &str {
        &self.status_message
    }

    pub fn recordings(&self) -> &Option<RecordingSearchResponse> {
        &self.recordings
    }

    pub fn download_progress_log(&self) -> Vec<String> {
        self.download_log.iter().cloned().collect()
    }

    /// 全体進捗率（0.0〜1.0）
    pub fn overall_progress(&self) -> f32 {
        self.download_view.overall.fraction()
    }

    /// 現在表示中のファイル名
    pub fn current_file(&self) -> Option<&str> {
        self.download_view.current_file.as_deref()
    }

    /// 現在ファイルの進捗率（総サイズ不明なら None）
    pub fn current_file_progress(&self) -> Option<f32> {
        self.download_view.current_fraction()
    }

    pub fn is_cancelling(&self) -> bool {
        self.is_cancelling
    }

    pub fn search_warning(&self) -> Option<&str> {
        self.search_warning.as_deref()
    }

    pub fn error_kind(&self) -> ErrorKind {
        self.error_kind
    }

    pub fn error_retry(&self) -> Option<RetryAction> {
        self.error_retry
    }

    pub fn process_messages_for_test(&mut self) {
        self.process_messages();
    }

    // 状態設定用
    pub fn set_config_loaded(&mut self, v: bool) {
        self.config_loaded = v;
    }

    pub fn set_auth_session(&mut self, v: Option<Arc<dyn TokenProvider>>) {
        self.auth_session = v;
    }

    pub fn set_is_downloading(&mut self, v: bool) {
        self.is_downloading = v;
    }

    pub fn set_is_searching(&mut self, v: bool) {
        self.is_searching = v;
    }

    pub fn set_is_authenticating(&mut self, v: bool) {
        self.is_authenticating = v;
    }

    pub fn set_current_screen(&mut self, screen: AppScreen) {
        self.current_screen = screen;
    }

    pub fn set_error_message(&mut self, msg: String) {
        self.error_message = msg;
    }

    pub fn set_recordings(&mut self, recordings: Option<RecordingSearchResponse>) {
        self.recordings = recordings;
    }

    pub fn select_recording(&mut self, id: &str) {
        self.selected_recordings.insert(id.to_string());
    }

    pub fn set_output_dir(&mut self, dir: &str) {
        self.output_dir = dir.to_string();
    }

    pub fn set_credentials(&mut self, client_id: &str, client_secret: &str) {
        self.client_id = client_id.to_string();
        self.client_secret = client_secret.to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 回帰テスト: 不正な設定ファイルは読込時に上書きされず、バイト単位で保持されること
    #[test]
    fn test_load_config_leaves_malformed_file_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let original = b"client_id = \"abc\"\nclient_secret = \"SECRET_VALUE\nbroken = [\n";
        std::fs::write(&path, original).unwrap();

        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());
        app.load_config_from(path.to_str().unwrap());

        assert_eq!(std::fs::read(&path).unwrap(), original.to_vec());
        assert!(!app.config_loaded());
        assert!(
            app.status_message()
                .contains("Failed to load configuration"),
            "{}",
            app.status_message()
        );
        assert!(!app.status_message().contains("SECRET_VALUE"));
    }

    #[test]
    fn test_load_config_creates_sample_only_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");

        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());
        app.load_config_from(path.to_str().unwrap());

        assert!(path.exists());
        assert!(app.status_message().contains("Created"));
    }
}
