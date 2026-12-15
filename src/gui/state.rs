//! GUI状態の更新（メッセージ処理・進捗表示状態・ログ）
//!
//! バックグラウンド処理から届く `AppMessage` を状態へ反映するリデューサと、
//! 進捗画面の表示状態 `DownloadView` を持つ。描画は行わない。

use super::theme::{ERROR_TEXT, SUCCESS_TEXT};
use super::view::{AuthPhase, DownloadPhase, ErrorView, Screen, View};
use super::{AppScreen, LogEntry, LogLevel, ZoomDownloaderApp, DOWNLOAD_LOG_CAPACITY};
use crate::messages::{
    AppMessage, DownloadProgressEvent, ErrorReport, OverallProgressSnapshot, RetryAction,
};
use eframe::egui;

/// ログエントリの最大保持件数（超えた分は古いものから捨てる）
const LOG_ENTRY_CAPACITY: usize = 1000;

/// 認証 URL を生成した直後（ブラウザでの認証待ち）のステータス
pub(in crate::gui) const STATUS_AUTH_URL_READY: &str =
    "Auth URL generated. Please complete authentication in browser.";

/// 「ブラウザで開く」が失敗したときのステータス（エラーの文は含めない）
pub(in crate::gui) const STATUS_BROWSER_OPEN_FAILED: &str =
    "Failed to open the browser. Copy the URL and open it manually.";

/// ステータスバーのメッセージの種類
///
/// # 不変条件
/// - 表示色はメッセージの種類だけで決まる（画面やエラー表示の有無には依存しない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum StatusKind {
    /// 通常のメッセージ
    Info,
    /// 失敗を知らせるメッセージ
    Error,
}

impl StatusKind {
    /// 種類に対応する表示色（Info は成功色、Error はエラー色）
    ///
    /// # 不変条件
    /// - 純粋関数
    pub(in crate::gui) fn color(self) -> egui::Color32 {
        match self {
            StatusKind::Info => SUCCESS_TEXT,
            StatusKind::Error => ERROR_TEXT,
        }
    }
}

/// ステータスバーに表示する1行（メッセージと種類）
///
/// # 不変条件
/// - 種類はメッセージを設定した時点で決まり、次に設定されるまで変わらない
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui) struct StatusLine {
    /// 表示するメッセージ
    pub(in crate::gui) message: String,
    /// メッセージの種類
    pub(in crate::gui) kind: StatusKind,
}

impl StatusLine {
    /// 通常のメッセージを作る
    ///
    /// # 事後条件
    /// - kind == Info、message == 引数
    pub(in crate::gui) fn info(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: StatusKind::Info,
        }
    }

    /// エラーのメッセージを作る
    ///
    /// # 事後条件
    /// - kind == Error、message == 引数
    pub(in crate::gui) fn error(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind: StatusKind::Error,
        }
    }
}

/// 進捗画面の表示状態（型付き進捗イベントから導出する）
#[derive(Debug, Clone, Default)]
pub(in crate::gui) struct DownloadView {
    /// 全体進捗
    pub(in crate::gui) overall: OverallProgressSnapshot,
    /// 進行中のファイル（開始順）: (ファイル名, 受信バイト, 総バイト)
    pub(in crate::gui) active_files: Vec<(String, u64, Option<u64>)>,
    /// 現在表示中のファイル（最後に開始・更新されたもの）
    pub(in crate::gui) current_file: Option<String>,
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

    /// ファイルの受信状況を更新し、現在ファイルにする
    ///
    /// # 事後条件
    /// - file_name のエントリが (bytes, total) になり（なければ末尾に追加）、current_file == file_name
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
    ///
    /// # 不変条件
    /// - 純粋関数
    pub(in crate::gui) fn current_entry(&self) -> Option<(u64, Option<u64>)> {
        let current = self.current_file.as_deref()?;
        self.active_files
            .iter()
            .find(|(name, _, _)| name == current)
            .map(|(_, bytes, total)| (*bytes, *total))
    }

    /// 現在ファイルの進捗率（総バイト不明なら None）
    ///
    /// # 不変条件
    /// - 純粋関数
    pub(in crate::gui) fn current_fraction(&self) -> Option<f32> {
        match self.current_entry()? {
            (bytes, Some(total)) if total > 0 => {
                Some((bytes as f64 / total as f64).min(1.0) as f32)
            }
            _ => None,
        }
    }
}

impl ZoomDownloaderApp {
    /// ダウンロードログに1行追加する
    ///
    /// # 事後条件
    /// - download_log.len() <= DOWNLOAD_LOG_CAPACITY（超えた分は古い行から捨てる）
    pub(in crate::gui) fn push_download_log(&mut self, line: String) {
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
            let failed = matches!(event, DownloadProgressEvent::FileFailed { .. });
            self.status = if failed {
                StatusLine::error(line.clone())
            } else {
                StatusLine::info(line.clone())
            };
            self.push_download_log(line);
        }
    }

    /// ダウンロードの状態を終える（画面は変えない）
    ///
    /// # 事後条件
    /// - download == Idle（制御のハンドルを手放す）。進行中のファイルの表示を消す
    fn end_download(&mut self) {
        self.download = DownloadPhase::Idle;
        self.download_view.active_files.clear();
        self.download_view.current_file = None;
    }

    /// ダウンロードのバッチが終わった（完了・キャンセル）。Lean: `AppDesign.finishBatch`
    ///
    /// # 事後条件
    /// - `end_download` の事後条件
    /// - 進捗画面を表示中なら、録画リストの画面へ戻る（認証済みでなければ認証画面）。
    ///   ログは「ダウンロード」タブで引き続き確認できる
    fn finish_download(&mut self) {
        self.end_download();
        if self.view.screen_kind() == AppScreen::Progress {
            self.view.show_recordings_or_auth();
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
    pub(in crate::gui) fn add_log_entry(
        &mut self,
        level: LogLevel,
        message: String,
        details: Option<String>,
    ) {
        let entry = LogEntry {
            timestamp: chrono::Local::now(),
            level,
            message,
            details,
        };
        self.log_entries.push(entry);

        // ログエントリ数制限（最大1000件）
        if self.log_entries.len() > LOG_ENTRY_CAPACITY {
            self.log_entries.remove(0);
        }
    }

    /// 受信済みのメッセージをすべて状態へ反映する
    ///
    /// # 副作用
    /// - チャネルから受信済みメッセージを取り出す
    ///
    /// # 事後条件
    /// - 受信済みメッセージが送信順に反映され、チャネルは空になる
    pub(in crate::gui) fn process_messages(&mut self) {
        while let Ok(msg) = self.receiver.try_recv() {
            self.apply_message(msg);
        }
    }

    /// メッセージ1件を状態へ反映する（Lean: `AppDesign.dstep` の、処理の結果の出来事）
    ///
    /// 処理中の印（`auth_url_requested`・`exchanging`・`is_searching`・ダウンロードの状態）は、
    /// その処理の結果のメッセージでだけ下ろす（Lean: `flags_cleared_only_by_result`）。
    ///
    /// # 事後条件
    /// - AuthUrlGenerated: 生成中の印を下ろす。未認証ならコード待ちになる（認可コードの欄はそのまま）。
    ///   コード待ちなら表示中の URL を届いた URL に置き換える。認証済みなら URL は使わない。画面は変えない
    /// - AuthComplete: 交換中の印を下ろし、認証済みにして録画リストの画面へ
    /// - SessionRestored: 未認証（コード待ちでない）のときだけ認証済みにする。画面は変えない
    /// - Error: `ErrorReport.retry` の操作のエラーとして扱う（`handle_error`）
    /// - LogExportFailed: ステータスバー（エラー色）とログ（と標準エラー）に理由が出るだけで、画面・エラーの内容・リトライ・
    ///   認証中/検索中/ダウンロード中の状態は変わらない
    /// - DownloadComplete / DownloadCancelled: ダウンロードの状態を終える（`finish_download`）
    fn apply_message(&mut self, msg: AppMessage) {
        match msg {
            AppMessage::AuthUrlGenerated(url) => {
                self.auth_url_requested = false;
                match &mut self.view {
                    View::SignedOut { code, .. } => {
                        let code = std::mem::take(code);
                        self.view.set_auth(AuthPhase::AwaitingCode { url, code });
                        self.status = StatusLine::info(STATUS_AUTH_URL_READY);
                    }
                    // 認証サービスは最後に生成したフローを待っているので、古い URL を見せ続けない
                    // （モデルは URL の中身を持たないので、置き換えても状態は変わらない）
                    View::AwaitingCode { url: shown, .. } => {
                        *shown = url;
                        self.status = StatusLine::info(STATUS_AUTH_URL_READY);
                    }
                    // 認証済みなら、届いた URL は使わない
                    View::SignedIn { .. } => {}
                }
            }
            AppMessage::AuthComplete(session) => {
                self.exchanging = false;
                self.view.set_auth(AuthPhase::SignedIn(session));
                self.view.show_recordings_or_auth();
                self.status = StatusLine::info("Authentication completed.");
            }
            AppMessage::SessionRestored(session) => {
                if matches!(self.view, View::SignedOut { .. }) {
                    self.view.set_auth(AuthPhase::SignedIn(session));
                    self.status = StatusLine::info("Signed in using the saved session.");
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
                self.status = StatusLine::info(if self.search_warning.is_some() {
                    "Recordings loaded (with warnings)."
                } else {
                    "Recordings loaded."
                });
            }
            AppMessage::SearchWarning(warning) => {
                self.add_log_entry(LogLevel::Warning, warning.clone(), None);
                self.search_warning = Some(warning);
            }
            AppMessage::SearchProgress(msg) => {
                self.status = StatusLine::info(msg);
            }
            AppMessage::DownloadProgress(event) => {
                self.apply_download_event(event);
            }
            AppMessage::DownloadComplete(files) => {
                let failed = self.download_view.overall.failed_files;
                self.finish_download();
                self.status = if failed > 0 {
                    StatusLine::error(format!(
                        "Download completed: {} files ({} failed)",
                        files.len(),
                        failed
                    ))
                } else {
                    StatusLine::info(format!("Download completed: {} files", files.len()))
                };
                self.push_download_log(format!("Completed: Downloaded {} files", files.len()));
            }
            AppMessage::DownloadCancelled(files) => {
                self.finish_download();
                self.status = StatusLine::info(format!(
                    "Download cancelled ({} files saved before cancel)",
                    files.len()
                ));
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
                self.status = StatusLine::info(format!("Log exported successfully: {}", filepath));
            }
            AppMessage::LogExportFailed(reason) => {
                let text = format!("Failed to export log: {}", reason);
                // アプリ内のログはエクスポートしないと読めないので、出力の失敗の理由は標準エラーにも出す
                log::error!("{}", text);
                self.status = StatusLine::error(text.clone());
                self.add_log_entry(LogLevel::Error, text, None);
            }
            AppMessage::Error(report) => self.handle_error(report),
        }
    }

    /// エラーの処理。どの操作のエラーか（`ErrorReport.retry`）で扱いを分ける。Lean: `AppDesign.onError`
    ///
    /// # 事後条件
    /// - コード待ちなら解く（認証 URL と認可コードは残す）。ほかの認証の状態は変えない
    /// - その操作の処理中の印だけを下ろす: 認証 URL の生成 → `auth_url_requested`、交換 → `exchanging`、
    ///   検索 → `is_searching`、ダウンロード → ダウンロードの状態（Idle。ログは足さない）。
    ///   ほかの操作のエラーでは、ダウンロードは続き（ハンドルを持ったまま）、キャンセルもできる
    /// - 操作を持たないエラー（`retry` が None。本体のコードは送らない）は、どの印も下ろさない
    /// - 画面は、エラーの内容とリトライの操作を持つエラー画面になる
    /// - 資格情報・録画リスト・選択・ダウンロードのログは変えない
    fn handle_error(&mut self, report: ErrorReport) {
        let ErrorReport {
            message: err,
            kind,
            retry,
        } = report;
        match retry {
            Some(RetryAction::GenerateAuthUrl) => self.auth_url_requested = false,
            Some(RetryAction::ExchangeToken) => self.exchanging = false,
            Some(RetryAction::FetchRecordings) => self.is_searching = false,
            Some(RetryAction::Download) => self.end_download(),
            None => {}
        }
        self.view.stop_awaiting_code();
        self.view.set_screen(Screen::Error(ErrorView {
            message: err.clone(),
            details: format!(
                "Timestamp: {}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
            ),
            kind,
            retry,
        }));
        self.status = StatusLine::error(format!("Error: {}", err));
        self.add_log_entry(
            LogLevel::Error,
            err,
            Some("Application error occurred".to_string()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 種類ごとの表示色
    #[test]
    fn status_kind_colors() {
        assert_eq!(StatusKind::Info.color(), SUCCESS_TEXT);
        assert_eq!(StatusKind::Error.color(), ERROR_TEXT);
    }

    /// コンストラクタが種類とメッセージを設定する
    #[test]
    fn status_line_constructors_set_kind_and_message() {
        let info = StatusLine::info("ok");
        assert_eq!(info.kind, StatusKind::Info);
        assert_eq!(info.message, "ok");
        let error = StatusLine::error(String::from("bad"));
        assert_eq!(error.kind, StatusKind::Error);
        assert_eq!(error.message, "bad");
    }

    /// Lean のモデル（`ZvmSpec.Progress.apply` / `currentEntry`）が計算した表との照合
    ///
    /// 表: `formal/vectors/download_view.tsv`（`cd formal && lake exe vectors` で再生成。手で編集しない）
    ///
    /// 初期値の `DownloadView` にイベント列を順に適用し、進行中の一覧（順序を含む）・現在ファイル・
    /// `current_entry()` を表と比べる。
    #[test]
    fn download_view_apply_matches_lean_model() {
        const TSV: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/formal/vectors/download_view.tsv"
        ));
        let num = |line_no: usize, s: &str| -> u64 {
            s.parse()
                .unwrap_or_else(|e| panic!("{line_no} 行目: 数でない: {s:?} ({e})"))
        };
        // 総バイト: `-` は None
        let opt = |line_no: usize, s: &str| -> Option<u64> {
            if s == "-" {
                None
            } else {
                Some(num(line_no, s))
            }
        };
        let fmt_opt = |v: Option<u64>| v.map_or_else(|| "-".to_string(), |n| n.to_string());
        let mut checked = 0usize;
        for (i, line) in TSV.lines().enumerate() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line_no = i + 1;
            let cols: Vec<&str> = line.split('\t').collect();
            assert_eq!(cols.len(), 4, "{line_no} 行目: 列数が不正です: {cols:?}");
            let mut view = DownloadView::default();
            let tokens: Vec<&str> = if cols[0] == "-" {
                Vec::new()
            } else {
                cols[0].split(' ').collect()
            };
            for token in tokens {
                let parts: Vec<&str> = token.split(':').collect();
                let name = || parts[1].to_string();
                let event = match (parts[0], parts.len()) {
                    ("S", 3) => DownloadProgressEvent::FileStarted {
                        file_name: name(),
                        total_bytes: opt(line_no, parts[2]),
                    },
                    ("P", 4) => DownloadProgressEvent::FileProgress {
                        file_name: name(),
                        bytes_received: num(line_no, parts[2]),
                        total_bytes: opt(line_no, parts[3]),
                    },
                    ("R", 2) => DownloadProgressEvent::FileRetrying {
                        file_name: name(),
                        attempt: 1,
                        delay: std::time::Duration::from_secs(1),
                        error: "e".to_string(),
                    },
                    ("C", 2) => DownloadProgressEvent::FileCompleted {
                        file_name: name(),
                        path: "p".to_string(),
                    },
                    ("K", 2) => DownloadProgressEvent::FileSkipped {
                        file_name: name(),
                        reason: "r".to_string(),
                    },
                    ("F", 2) => DownloadProgressEvent::FileFailed {
                        file_name: name(),
                        error: "e".to_string(),
                    },
                    ("O", 1) => DownloadProgressEvent::Overall(OverallProgressSnapshot::default()),
                    ("N", 1) => DownloadProgressEvent::Notice("n".to_string()),
                    _ => panic!("{line_no} 行目: イベントの書式が不正です: {token:?}"),
                };
                view.apply(&event);
            }
            // 実装の結果を表と同じ書式にして比べる
            let active = if view.active_files.is_empty() {
                "-".to_string()
            } else {
                view.active_files
                    .iter()
                    .map(|(name, bytes, total)| format!("{name}:{bytes}:{}", fmt_opt(*total)))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let current = view.current_file.clone().unwrap_or_else(|| "-".to_string());
            let entry = view.current_entry().map_or_else(
                || "-".to_string(),
                |(bytes, total)| format!("{bytes}:{}", fmt_opt(total)),
            );
            assert_eq!(
                [active.as_str(), current.as_str(), entry.as_str()],
                [cols[1], cols[2], cols[3]],
                "{line_no} 行目: イベント列 {:?}（左が実装、右が表。一覧・現在ファイル・current_entry の順）",
                cols[0]
            );
            checked += 1;
        }
        assert!(checked >= 7000, "照合したケースが少なすぎます: {checked}");
    }
}
