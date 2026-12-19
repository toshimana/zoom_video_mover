//! ユーザー操作に対応するアクション
//!
//! 認証・検索・ダウンロードのバックグラウンド起動、
//! ダウンロードの一時停止・再開・キャンセル、エラーからのリトライ、ログ出力を扱う。
//! 外部とのやり取りはすべて `AppServices` 経由で行う。

use super::state::{DownloadView, StatusLine};
use super::view::{AuthPhase, DownloadPhase, Screen, View};
use super::{LogLevel, ZoomDownloaderApp};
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
/// `AppMessage::Error` に変換して送る（Error を受けると、`retry` の操作の処理中の状態だけが解除される。
/// `state.rs` の `handle_error`）。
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
    /// - Running の場合のみ Paused になる（ハンドルの制御状態も Paused）。それ以外は何もしない
    pub fn pause_download(&mut self) {
        if let DownloadPhase::Running(control) = &self.download {
            control.pause();
            self.download = DownloadPhase::Paused(control.clone());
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
    /// - Paused の場合のみ Running になる（ハンドルの制御状態も Running）。それ以外は何もしない
    pub fn resume_download(&mut self) {
        if let DownloadPhase::Paused(control) = &self.download {
            control.resume();
            self.download = DownloadPhase::Running(control.clone());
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
    /// - Running・Paused の場合のみ Cancelling になる（ハンドルの制御状態は Cancelled）。
    ///   ワーカー停止後に DownloadCancelled を受けて Idle になる
    pub fn cancel_download(&mut self) {
        if let DownloadPhase::Running(control) | DownloadPhase::Paused(control) = &self.download {
            control.cancel();
            self.download = DownloadPhase::Cancelling(control.clone());
            self.status = StatusLine::info("Cancelling download...");
            self.push_download_log("Cancelling...".to_string());
            self.add_log_entry(
                LogLevel::Warning,
                "Download cancel requested".to_string(),
                Some("User requested cancellation".to_string()),
            );
        }
    }

    /// エラー画面から、失敗した操作を再実行する。Lean: `AppDesign.retryD`
    ///
    /// # 事後条件
    /// - エラー画面でリトライの操作がある場合: エラー画面を出て、操作ごとに次のとおり
    ///   - 認証 URL の生成: 認証画面へ。「認証開始」と同じ（`can_request_auth_url()` が偽なら、つまり
    ///     生成中か認証済みなら、画面が変わるだけ。Lean: `startAuth_noop_when_signedIn`）
    ///   - 認可コードの交換: 認証画面へ。「認証完了」と同じ（入力済みのコードで再送信する。
    ///     `can_start_exchange()` が偽なら、画面が変わるだけ）
    ///   - 検索・ダウンロード: 録画リストの画面へ（認証済みでなければ認証画面）。「検索実行」・「ダウンロード」と同じ
    /// - それ以外の場合: 何もしない
    /// - ステータスの古いエラーは残らない（再実行を始めた操作の表示か、"Ready" になる。
    ///   "Retrying..." は、認証 URL の生成か交換を実際に始めたときだけ）
    pub fn retry_last_operation(&mut self) {
        let Some(action) = self.view.error().and_then(|e| e.retry) else {
            return;
        };
        // 古い「Error: …」をステータスに残さない。検索とダウンロードは、始めるときに自分のメッセージで置き換える
        self.status = StatusLine::info("Ready");
        match action {
            RetryAction::GenerateAuthUrl => {
                self.view.set_screen(Screen::Auth);
                if self.can_request_auth_url() {
                    self.status = StatusLine::info("Retrying...");
                }
                self.start_authentication();
            }
            RetryAction::ExchangeToken => {
                self.view.set_screen(Screen::Auth);
                if self.can_start_exchange() {
                    self.status = StatusLine::info("Retrying...");
                }
                self.complete_authentication();
            }
            RetryAction::FetchRecordings => {
                self.view.show_recordings_or_auth();
                self.fetch_recordings();
            }
            RetryAction::Download => {
                self.view.show_recordings_or_auth();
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
    /// Lean: `AppDesign.fetchRecordingsD`（日付が妥当で、認証済みで、検索中でないときだけ始める）
    ///
    /// # 副作用
    /// - 開始日・終了日が空（空白だけを含む）なら、既定値（当月 1 日・今日）を入れる
    /// - 日付が妥当かつ認証済みなら、別スレッドで検索を開始する
    ///
    /// # 事後条件
    /// - 検索中なら何もしない（検索は同時に 1 つまで）
    /// - 日付が不正ならステータスにエラーを表示し、検索しない
    /// - 検索開始時は is_searching = true。終了時は RecordingsLoaded / Error のいずれかが届く
    pub(in crate::gui) fn fetch_recordings(&mut self) {
        if self.is_searching {
            return;
        }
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

        if let Some(session) = self.view.session() {
            let session = Arc::clone(session);
            self.is_searching = true;
            self.search_warning = None;
            self.status = StatusLine::info("録画を検索中...");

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

    /// 認証 URL の生成を始められるか: 生成中でなく、認証済みでない（未認証でも、コード待ちでもよい）。
    /// Lean: `AppDesign.DApp.requestAuthUrl`、`AppState.enabled` の `.startAuth`
    ///
    /// # 不変条件
    /// - 純粋関数
    pub(in crate::gui) fn can_request_auth_url(&self) -> bool {
        !self.auth_url_requested && self.view.session().is_none()
    }

    /// 認証開始（サービス経由・バックグラウンド）。Lean: `dstep` の `.startAuth`（`DApp.requestAuthUrl`）
    ///
    /// 未認証の「認証開始」と、コード待ちの「URL を再生成」から呼ばれる。画面・資格情報は見ない。
    ///
    /// # 事後条件
    /// - `can_request_auth_url()` が偽なら何もしない（生成は同時に 1 つまで。
    ///   Lean: `startAuth_noop_while_requested`。認証済みなら、届いた URL を使うところがないので始めない。
    ///   Lean: `startAuth_noop_when_signedIn`）
    /// - 真なら auth_url_requested = true にして生成を始める。認証の状態は変えない（コード待ちなら、結果が
    ///   届くまで今の URL と認可コードのまま）。AuthUrlGenerated / Error のいずれかが届く
    pub(in crate::gui) fn start_authentication(&mut self) {
        if !self.can_request_auth_url() {
            return;
        }
        self.auth_url_requested = true;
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
    /// - 未認証（コード待ちでない）かつ資格情報が入力済みの場合のみ復元を試みる。失敗はログのみ（画面遷移しない）。
    ///   復元は、呼ぶたびに 1 つ起動する（同時に 1 つまで、ではない。Lean: `dstep` の `.loadConfig`）
    pub(in crate::gui) fn restore_session(&mut self) {
        if !matches!(self.view, View::SignedOut { .. }) || !self.has_credentials() {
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
    /// - 未認証（認証 URL も認可コードも持たない）になる。録画リストの画面なら認証画面になる
    /// - 処理中の印・ダウンロード・録画リスト・選択・ログは変えない（Lean: `dstep` の `.signOut`）
    pub(in crate::gui) fn sign_out(&mut self) {
        if let Err(e) = self.services.auth_service.sign_out() {
            self.add_log_entry(
                LogLevel::Warning,
                format!("Failed to delete saved session: {}", e),
                None,
            );
        }
        self.view.set_auth(AuthPhase::SignedOut);
    }

    /// 認可コードの交換を始められるか: コード待ちで、認可コードが空でなく、交換中でない
    ///
    /// # 不変条件
    /// - 純粋関数
    pub(in crate::gui) fn can_start_exchange(&self) -> bool {
        matches!(&self.view, View::AwaitingCode { code, .. } if !code.is_empty())
            && !self.exchanging
    }

    /// 認証完了（サービス経由・バックグラウンド）。Lean: `dstep` の `.completeAuth`（`DApp.startExchange`）
    ///
    /// # 事後条件
    /// - `can_start_exchange()` が偽なら何もしない（交換は同時に 1 つまで。
    ///   Lean: `completeAuth_noop_while_exchanging`）
    /// - 真なら exchanging = true にして交換を始める。認証の状態はコード待ちのまま（結果が届くまで）。
    ///   AuthComplete / Error のいずれかが届く
    pub(in crate::gui) fn complete_authentication(&mut self) {
        if !self.can_start_exchange() {
            return;
        }
        self.exchanging = true;
        let client_id = self.client_id.clone();
        let client_secret = self.client_secret.clone();
        let auth_code = self.view.auth_code().to_string();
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

    /// ダウンロード開始（サービス経由）。Lean: `AppDesign.startDownloadD`
    ///
    /// # 副作用
    /// - バックグラウンドスレッドでダウンロードを開始する
    ///
    /// # 事後条件
    /// - ダウンロード中なら何もしない（バッチは同時に 1 つまで。Lean: `startDownload_noop_while_downloading`）
    /// - 認証済みかつ録画リスト取得済みのときだけ始める: Running（新しいハンドル）になり、進捗表示・ログがリセットされ、
    ///   進捗画面へ1回だけ切り替わる
    /// - 終了時は DownloadComplete / DownloadCancelled / Error のいずれかが届く
    ///   （ダウンロード処理がパニックした場合も Error が届き、ダウンロード中の状態は解除される）
    pub fn start_download(&mut self) {
        if self.download.is_downloading() {
            return;
        }
        if let (Some(session), Some(recordings)) = (self.view.session(), &self.recordings) {
            let session = Arc::clone(session);
            let recordings = recordings.clone();
            let output_dir = self.effective_output_dir();
            let selected: Vec<Selection> = self.selected_recordings.iter().cloned().collect();
            let download_service = Arc::clone(&self.services.download_service);
            let control = DownloadControl::new();

            self.download = DownloadPhase::Running(control.clone());
            self.download_log.clear();
            self.download_view = DownloadView::default();
            self.status = StatusLine::info("Starting download...");
            self.view.set_screen(Screen::Progress);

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
        log_content.push_str(&format!("Current Screen: {:?}\n", self.view.screen_kind()));
        log_content.push_str(&format!("Credentials Filled: {}\n", self.has_credentials()));
        log_content.push_str(&format!(
            "Is Authenticating: {}\n",
            self.view.is_awaiting_code()
        ));
        log_content.push_str(&format!(
            "Is Downloading: {}\n",
            self.download.is_downloading()
        ));
        log_content.push_str(&format!(
            "Is Download Paused: {}\n",
            self.download.is_paused()
        ));
        log_content.push_str(&format!(
            "Access Token Present: {}\n",
            self.view.session().is_some()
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

    /// 呼ばれた操作の名前を通知する AuthService（呼ばれた回数を数えるためのもの）
    struct CountingAuth(std::sync::Mutex<std::sync::mpsc::Sender<&'static str>>);

    impl crate::services::AuthService for CountingAuth {
        fn generate_auth_url(
            &self,
            _: &str,
            _: &str,
        ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
            self.0.lock().unwrap().send("generate").unwrap();
            Err("stub".into())
        }
        fn exchange_code_for_token(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<
            Arc<dyn crate::components::auth::TokenProvider>,
            Box<dyn std::error::Error + Send + Sync>,
        > {
            self.0.lock().unwrap().send("exchange").unwrap();
            Err("stub".into())
        }
        fn restore_session(
            &self,
            _: &str,
            _: &str,
        ) -> Result<
            Option<Arc<dyn crate::components::auth::TokenProvider>>,
            Box<dyn std::error::Error + Send + Sync>,
        > {
            Ok(None)
        }
        fn sign_out(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }
    }

    /// 結果が届く前に 2 回呼んでも、サービスは 1 回しか呼ばれないこと（2 回目は入口で何もしない）
    ///
    /// UI ではボタンが無効になるため 2 回目は押せない。入口の判定そのものをここで確かめる。
    /// Lean: `startAuth_noop_while_requested`、`completeAuth_noop_while_exchanging`
    #[test]
    fn test_auth_operations_are_single_flight_at_entry() {
        use std::sync::mpsc::{channel, RecvTimeoutError};
        use std::time::Duration;

        let (tx, rx) = channel();
        let services = AppServices {
            auth_service: Arc::new(CountingAuth(std::sync::Mutex::new(tx))),
            ..AppServices::default()
        };
        let mut app = ZoomDownloaderApp::new_with_services(services);
        let quiet = Duration::from_millis(500);

        app.start_authentication();
        app.start_authentication();
        assert!(app.auth_url_requested);
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok("generate"));
        assert_eq!(rx.recv_timeout(quiet), Err(RecvTimeoutError::Timeout));

        app.view = View::AwaitingCode {
            url: "https://example.invalid/auth".to_string(),
            code: "code".to_string(),
            screen: Screen::Auth,
        };
        app.complete_authentication();
        app.complete_authentication();
        assert!(app.exchanging);
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok("exchange"));
        assert_eq!(rx.recv_timeout(quiet), Err(RecvTimeoutError::Timeout));
    }

    /// 呼ばれたことを通知する RecordingService（呼ばれた回数を数えるためのもの）
    struct CountingRecording(std::sync::Mutex<std::sync::mpsc::Sender<&'static str>>);

    impl crate::services::RecordingService for CountingRecording {
        fn get_recordings(
            &self,
            _: Arc<dyn crate::components::auth::TokenProvider>,
            _: &str,
            _: &str,
            _: &str,
            _: UiSender,
        ) -> Result<
            crate::components::api::RecordingSearchResponse,
            Box<dyn std::error::Error + Send + Sync>,
        > {
            self.0.lock().unwrap().send("search").unwrap();
            Err("stub".into())
        }
    }

    /// 検索の結果が届く前にもう一度呼んでも、サービスは 1 回しか呼ばれないこと（2 回目は入口で何もしない）
    ///
    /// UI では、検索中は「検索実行」のボタンが出ない（「検索中...」になる）ので 2 回目は押せない。
    /// 入口の判定そのものをここで確かめる。Lean: `search_noop_while_searching`
    #[test]
    fn test_search_is_single_flight_at_entry() {
        use crate::components::auth::StaticTokenProvider;
        use crate::gui::view::SignedInScreen;
        use std::sync::mpsc::{channel, RecvTimeoutError};
        use std::time::Duration;

        let (tx, rx) = channel();
        let services = AppServices {
            recording_service: Arc::new(CountingRecording(std::sync::Mutex::new(tx))),
            ..AppServices::default()
        };
        let mut app = ZoomDownloaderApp::new_with_services(services);
        app.view = View::SignedIn {
            session: Arc::new(StaticTokenProvider::new("token")),
            screen: SignedInScreen::Recordings,
        };

        app.fetch_recordings();
        app.fetch_recordings();
        assert!(app.is_searching);
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok("search"));
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(500)),
            Err(RecvTimeoutError::Timeout)
        );
    }
}
