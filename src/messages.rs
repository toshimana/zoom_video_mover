//! バックグラウンド処理とGUIの間でやり取りするメッセージ・イベント型
//!
//! サービス層（services / services_impl）とプレゼンテーション層（gui）の双方が使う中立モジュール。
//! 依存方向を gui -> services -> components に保つため、このモジュールは
//! egui（描画）にも services_impl にも依存しない。

use crate::components::api::RecordingSearchResponse;
use crate::components::auth::TokenProvider;
use std::sync::{mpsc, Arc};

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

/// バックグラウンド処理からGUIへ送るメッセージ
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
    /// ログ出力の失敗（値は理由。エラー画面は変えず、ステータスバーとログにだけ出す）
    LogExportFailed(String),
    SearchProgress(String),
    Error(ErrorReport),
}
