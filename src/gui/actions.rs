//! ユーザー操作に対応するアクション
//!
//! 認証・検索・ダウンロードのバックグラウンド起動、
//! ダウンロードの一時停止・再開・キャンセル、エラーからのリトライ、ログ出力を扱う。
//! 外部とのやり取りはすべて `AppServices` 経由で行う。

use super::state::{DownloadView, StatusLine};
use super::{AppScreen, LogLevel, ZoomDownloaderApp};
use crate::components::download::DownloadControl;
use crate::messages::{AppMessage, ErrorKind, ErrorReport, RetryAction, UiSender};
use crate::services::{DownloadOutcome, Selection};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::thread;

/// パニックのペイロードから表示用メッセージを取り出す
///
/// # 不変条件
/// - 純粋関数
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// バックグラウンド処理を別スレッドで実行し、結果をGUIへ送る
///
/// 処理がパニックしてもGUIが処理中の状態に取り残されないよう、スレッド境界でパニックを捕捉し
/// `AppMessage::Error` に変換して送る（Error を受けると検索中・ダウンロード中等の状態が解除される）。
///
/// # 副作用
/// - スレッドを1つ起動する。op の戻り値（Some の場合）またはパニック時のエラーを sender に送る
///
/// # 事後条件
/// - op が戻れば、その戻り値（Some）がちょうど1回送られる
/// - op がパニックすれば、"<context>: internal error: <panic message>" のエラーが retry 付きで1回送られる
fn spawn_guarded<F>(sender: UiSender, context: &'static str, retry: Option<RetryAction>, op: F)
where
    F: FnOnce(&UiSender) -> Option<AppMessage> + Send + 'static,
{
    thread::spawn(
        move || match panic::catch_unwind(AssertUnwindSafe(|| op(&sender))) {
            Ok(Some(message)) => {
                sender.send(message);
            }
            Ok(None) => {}
            Err(payload) => {
                let detail = panic_message(payload.as_ref());
                log::error!("{}: background operation panicked: {}", context, detail);
                sender.send(AppMessage::Error(ErrorReport {
                    message: format!("{}: internal error: {}", context, detail),
                    kind: ErrorKind::General,
                    retry,
                }));
            }
        },
    );
}

impl ZoomDownloaderApp {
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
            self.status = StatusLine::info("Download paused by user");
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
            self.status = StatusLine::info("Download resumed");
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
            self.status = StatusLine::info("Cancelling download...");
            self.push_download_log("Cancelling...".to_string());
            self.add_log_entry(
                LogLevel::Warning,
                "Download cancel requested".to_string(),
                Some("User requested cancellation".to_string()),
            );
        }
    }

    /// エラー画面から、失敗した操作を再実行する
    ///
    /// # 事後条件
    /// - error_retry が Some の場合: エラー表示を消し、対応する操作を再実行する
    ///   （認可コード交換は入力済みのコードで再送信する）
    /// - None の場合: 何もしない
    /// - ステータスの古いエラーは残らない（再実行を始めた操作の表示か、"Ready" になる）
    pub fn retry_last_operation(&mut self) {
        let Some(action) = self.error_retry.take() else {
            return;
        };
        self.error_message.clear();
        self.error_details.clear();
        // 古い「Error: …」をステータスに残さない。検索とダウンロードは、始めるときに自分のメッセージで置き換える
        self.status = StatusLine::info("Ready");
        match action {
            RetryAction::GenerateAuthUrl => {
                self.current_screen = AppScreen::Auth;
                self.status = StatusLine::info("Retrying...");
                self.start_authentication();
            }
            RetryAction::ExchangeToken => {
                self.current_screen = AppScreen::Auth;
                self.is_authenticating = self.auth_url.is_some();
                if self.is_authenticating && !self.auth_code.is_empty() {
                    self.status = StatusLine::info("Retrying...");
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

    /// 検索期間の開始日の既定値（当月 1 日、`%Y-%m-%d`）
    ///
    /// # 不変条件
    /// - 状態を持たない（現在の日付だけから決まる）
    pub(in crate::gui) fn default_from_date() -> String {
        use chrono::Datelike;
        let today = chrono::Local::now().date_naive();
        today
            .with_day(1)
            .expect("1 日はどの月にもある")
            .format("%Y-%m-%d")
            .to_string()
    }

    /// 検索期間の終了日の既定値（今日、`%Y-%m-%d`）
    ///
    /// # 不変条件
    /// - 状態を持たない（現在の日付だけから決まる）
    pub(in crate::gui) fn default_to_date() -> String {
        chrono::Local::now()
            .date_naive()
            .format("%Y-%m-%d")
            .to_string()
    }

    /// 録画データを取得する（サービス経由・バックグラウンド）
    ///
    /// # 副作用
    /// - 開始日・終了日が空（空白だけを含む）なら、既定値（当月 1 日・今日）を入れる
    /// - 日付が妥当かつ認証済みなら、別スレッドで検索を開始する
    ///
    /// # 事後条件
    /// - 日付が不正ならステータスにエラーを表示し、検索しない
    /// - 検索開始時は is_searching = true。終了時は RecordingsLoaded / Error のいずれかが届く
    pub(in crate::gui) fn fetch_recordings(&mut self) {
        // 欄が空のまま検索が呼ばれることがある（入力中のままボタンが押された、エラー画面からのリトライ）。
        // その場合は既定の期間で検索する（検索に使った日付が欄に表示されるよう、値を書き換える）
        if self.from_date.trim().is_empty() {
            self.from_date = Self::default_from_date();
        }
        if self.to_date.trim().is_empty() {
            self.to_date = Self::default_to_date();
        }

        // 日付バリデーション
        let from_parsed = chrono::NaiveDate::parse_from_str(&self.from_date, "%Y-%m-%d");
        let to_parsed = chrono::NaiveDate::parse_from_str(&self.to_date, "%Y-%m-%d");

        match (from_parsed, to_parsed) {
            (Err(_), _) => {
                self.status = StatusLine::error("エラー: 開始日の形式が不正です (YYYY-MM-DD)");
                return;
            }
            (_, Err(_)) => {
                self.status = StatusLine::error("エラー: 終了日の形式が不正です (YYYY-MM-DD)");
                return;
            }
            (Ok(from), Ok(to)) if from > to => {
                self.status = StatusLine::error("エラー: 開始日は終了日以前にしてください");
                return;
            }
            _ => {} // OK
        }

        if let Some(session) = &self.auth_session {
            self.is_searching = true;
            self.search_warning = None;
            self.status = StatusLine::info("録画を検索中...");

            let session = Arc::clone(session);
            let from_date = self.from_date.clone();
            let to_date = self.to_date.clone();
            let recording_service = Arc::clone(&self.services.recording_service);

            const CONTEXT: &str = "Failed to fetch recordings";
            const RETRY: Option<RetryAction> = Some(RetryAction::FetchRecordings);
            spawn_guarded(self.ui_sender(), CONTEXT, RETRY, move |sender| {
                Some(
                    match recording_service.get_recordings(
                        session,
                        "me",
                        &from_date,
                        &to_date,
                        sender.clone(),
                    ) {
                        Ok(recordings) => AppMessage::RecordingsLoaded(recordings),
                        Err(e) => AppMessage::Error(ErrorReport::from_error(CONTEXT, &*e, RETRY)),
                    },
                )
            });
        }
    }

    /// 認証開始（サービス経由・バックグラウンド）
    ///
    /// # 事後条件
    /// - AuthUrlGenerated / Error のいずれかが届く
    pub(in crate::gui) fn start_authentication(&mut self) {
        let client_id = self.client_id.clone();
        let client_secret = self.client_secret.clone();
        let auth_service = Arc::clone(&self.services.auth_service);

        const CONTEXT: &str = "Auth URL generation error";
        const RETRY: Option<RetryAction> = Some(RetryAction::GenerateAuthUrl);
        spawn_guarded(self.ui_sender(), CONTEXT, RETRY, move |_| {
            Some(
                match auth_service.generate_auth_url(&client_id, &client_secret) {
                    Ok(url) => AppMessage::AuthUrlGenerated(url),
                    Err(e) => AppMessage::Error(ErrorReport::from_error(CONTEXT, &*e, RETRY)),
                },
            )
        });
    }

    /// 保存済みトークンから認証セッションを復元する（サービス経由・バックグラウンド）
    ///
    /// # 副作用
    /// - 別スレッドで保存済みトークンを読み込み、あれば SessionRestored を送信する
    ///
    /// # 事後条件
    /// - 未認証かつ資格情報が入力済みの場合のみ復元を試みる。失敗はログのみ（画面遷移しない）
    pub(in crate::gui) fn restore_session(&mut self) {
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
    pub(in crate::gui) fn sign_out(&mut self) {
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

    /// 認証完了（サービス経由・バックグラウンド）
    ///
    /// # 事後条件
    /// - AuthComplete / Error のいずれかが届く
    pub(in crate::gui) fn complete_authentication(&mut self) {
        let client_id = self.client_id.clone();
        let client_secret = self.client_secret.clone();
        let auth_code = self.auth_code.clone();
        let auth_service = Arc::clone(&self.services.auth_service);

        const CONTEXT: &str = "Token acquisition error";
        const RETRY: Option<RetryAction> = Some(RetryAction::ExchangeToken);
        spawn_guarded(self.ui_sender(), CONTEXT, RETRY, move |_| {
            Some(
                match auth_service.exchange_code_for_token(&client_id, &client_secret, &auth_code) {
                    Ok(session) => AppMessage::AuthComplete(session),
                    Err(e) => AppMessage::Error(ErrorReport::from_error(CONTEXT, &*e, RETRY)),
                },
            )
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
    ///   （ダウンロード処理がパニックした場合も Error が届き、ダウンロード中の状態は解除される）
    pub fn start_download(&mut self) {
        if self.is_downloading {
            return;
        }
        if let (Some(session), Some(recordings)) = (&self.auth_session, &self.recordings) {
            let session = Arc::clone(session);
            let recordings = recordings.clone();
            let output_dir = self.effective_output_dir();
            let selected: Vec<Selection> = self.selected_recordings.iter().cloned().collect();
            let download_service = Arc::clone(&self.services.download_service);
            let control = DownloadControl::new();

            self.is_downloading = true;
            self.is_download_paused = false;
            self.is_cancelling = false;
            self.download_control = Some(control.clone());
            self.download_log.clear();
            self.download_view = DownloadView::default();
            self.status = StatusLine::info("Starting download...");
            self.current_screen = AppScreen::Progress;

            const CONTEXT: &str = "Download error";
            const RETRY: Option<RetryAction> = Some(RetryAction::Download);
            spawn_guarded(self.ui_sender(), CONTEXT, RETRY, move |sender| {
                Some(
                    match download_service.download_files(
                        session,
                        &recordings,
                        &selected,
                        &output_dir,
                        sender.clone(),
                        control.clone(),
                    ) {
                        Ok(DownloadOutcome::Completed(files)) => {
                            AppMessage::DownloadComplete(files)
                        }
                        Ok(DownloadOutcome::Cancelled(files)) => {
                            AppMessage::DownloadCancelled(files)
                        }
                        // キャンセル後の失敗はキャンセルとして扱う
                        Err(_) if control.is_cancelled() => AppMessage::DownloadCancelled(vec![]),
                        Err(e) => AppMessage::Error(ErrorReport::from_error(CONTEXT, &*e, RETRY)),
                    },
                )
            });
        }
    }

    /// ログ出力のファイルのパス: 使う出力ディレクトリ（`effective_output_dir`）の下の `filename`
    ///
    /// # 不変条件
    /// - 状態を変更せず、ファイルにも触れない
    fn log_export_path(&self, filename: &str) -> std::path::PathBuf {
        std::path::Path::new(&self.effective_output_dir()).join(filename)
    }

    /// ログをファイルにエクスポートする
    ///
    /// # 事前条件
    /// - 使う出力ディレクトリ（`effective_output_dir`。output_dir が空なら既定値）が、ディレクトリとして作れるパスである
    ///   （まだ存在しなくてよい）
    ///
    /// # 副作用
    /// - 出力ディレクトリがなければ、親も含めて作成する
    /// - ログファイルを書き込む
    /// - 失敗した呼び出しが既に作ったフォルダ（後ろの階層の作成に失敗する前に作った親を含む）は、削除せずそのまま残る
    ///
    /// # 事後条件
    /// - 成功時は、ログファイルが出力ディレクトリに作成され、そのファイルパスが返される
    /// - 失敗時の理由は「<OS のエラー> while <操作> <パス>」の形（操作はフォルダの作成またはファイルの書き込み）。
    ///   ステータスバーは末尾が省略されるので、原因を先頭に置く
    fn export_logs(&self) -> Result<String, String> {
        let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let filename = format!("zoom_video_mover_log_{}.txt", timestamp);
        let filepath = self.log_export_path(&filename);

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

        if let Some(dir) = filepath.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("{} while creating the folder {}", e, dir.display()))?;
        }
        std::fs::write(&filepath, log_content)
            .map_err(|e| format!("{} while writing the file {}", e, filepath.display()))?;
        Ok(filepath.to_string_lossy().to_string())
    }

    /// ログをエクスポートし、結果をメッセージとして送る（エラー画面の「ログ出力」）
    ///
    /// # 副作用
    /// - 出力ディレクトリの作成とログファイルの書き込みを行い、LogExported（成功）または
    ///   LogExportFailed（失敗。エラー画面は変えない）を送信する
    pub(in crate::gui) fn export_logs_and_notify(&self) {
        let sender = self.ui_sender();
        match self.export_logs() {
            Ok(filepath) => {
                sender.send(AppMessage::LogExported(filepath));
            }
            Err(reason) => {
                sender.send(AppMessage::LogExportFailed(reason));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services_impl::AppServices;
    use std::path::Path;

    /// ログ出力のパスは、出力先が空なら既定の出力ディレクトリの下、空でなければその下になること
    /// （ファイルは書かない）
    #[test]
    fn test_log_export_path_uses_the_effective_output_dir() {
        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());

        app.output_dir = String::new();
        let path = app.log_export_path("diag.txt");
        assert_ne!(
            path,
            Path::new("diag.txt"),
            "ファイル名だけの相対パスになった"
        );
        assert_eq!(
            path,
            Path::new(&ZoomDownloaderApp::get_default_downloads_dir()).join("diag.txt")
        );
        assert_eq!(app.output_dir, "");

        app.output_dir = "diag_out".to_string();
        assert_eq!(
            app.log_export_path("diag.txt"),
            Path::new("diag_out").join("diag.txt")
        );
    }

    /// 存在しない出力先（2階層）が作られ、その下にログが1つ書かれること
    #[test]
    fn test_export_logs_creates_missing_output_folder() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("not_yet").join("created");
        let dir = folder.to_str().unwrap().to_string();
        assert!(!dir.trim().is_empty() && dir.starts_with(temp.path().to_str().unwrap()));
        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());
        app.output_dir = dir;

        let path = app.export_logs().expect("export should succeed");

        assert!(folder.is_dir(), "出力先が作られていない");
        let files: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "ファイルが1つのはず: {files:?}");
        let name = files[0].file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with("zoom_video_mover_log_") && name.ends_with(".txt"),
            "{name}"
        );
        assert_eq!(Path::new(&path), files[0].as_path());
        let content = std::fs::read_to_string(&files[0]).unwrap();
        assert!(content.starts_with("=== Zoom Video Mover Log Export ==="));
    }

    /// 出力先を作れないとき（親が通常のファイル）は、原因が先・フォルダのパスが最後の理由で失敗し、何も作らないこと
    ///
    /// ステータスバーは末尾を省略するので、原因（OS のエラー）が先頭になければならない。
    #[test]
    fn test_export_logs_reports_uncreatable_folder() {
        let temp = tempfile::tempdir().unwrap();
        let blocker = temp.path().join("blocker.txt");
        std::fs::write(&blocker, "original").unwrap();
        let folder = blocker.join("sub");
        let dir = folder.to_str().unwrap().to_string();
        assert!(!dir.trim().is_empty() && dir.starts_with(temp.path().to_str().unwrap()));
        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());
        app.output_dir = dir;

        let reason = app.export_logs().expect_err("export should fail");

        const MARK: &str = " while creating the folder ";
        assert!(reason.contains(MARK), "reason: {reason}");
        assert!(
            reason.ends_with(&folder.display().to_string()),
            "reason: {reason}"
        );
        assert!(
            !reason.split(MARK).next().unwrap().is_empty(),
            "OS エラーが先頭にない: {reason}"
        );
        assert_eq!(std::fs::read_to_string(&blocker).unwrap(), "original");
        let names: Vec<_> = std::fs::read_dir(temp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
    }
}
