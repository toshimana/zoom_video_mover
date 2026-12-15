//! テスト用アクセサ（`test` または `test-support` feature 有効時のみ）
//!
//! 状態の参照・設定とメッセージ処理をテストから行うためのメソッド群。本番コードからは使わない。
//!
//! 読み取りのアクセサは、状態の型（`view.rs` の `View`・`DownloadPhase`）から計算する。
//! セッターは、型で表せる状態だけを作る。表せない状態を求められたら、何が表せないかを書いてパニックする
//! （例: 認証 URL のない認証中、未認証での録画リストの画面、内容のないエラー画面）。

use super::state::StatusKind;
use super::view::{AuthPhase, DownloadPhase, Screen, View};
use super::{AppScreen, LogEntry, ZoomDownloaderApp};
use crate::components::api::RecordingSearchResponse;
use crate::components::auth::TokenProvider;
use crate::components::download::{ControlState, DownloadControl};
use crate::messages::{AppMessage, ErrorKind, RetryAction};
use crate::services::Selection;
use std::sync::{mpsc, Arc};

impl ZoomDownloaderApp {
    pub fn current_screen(&self) -> &AppScreen {
        match self.view.screen_kind() {
            AppScreen::Config => &AppScreen::Config,
            AppScreen::Auth => &AppScreen::Auth,
            AppScreen::Recordings => &AppScreen::Recordings,
            AppScreen::Progress => &AppScreen::Progress,
            AppScreen::Error => &AppScreen::Error,
        }
    }

    pub fn sender(&self) -> &mpsc::Sender<AppMessage> {
        &self.sender
    }

    /// 認証 URL を表示して、認可コードの入力を待っている
    pub fn is_authenticating(&self) -> bool {
        self.view.is_awaiting_code()
    }

    pub fn is_downloading(&self) -> bool {
        self.download.is_downloading()
    }

    pub fn is_searching(&self) -> bool {
        self.is_searching
    }

    pub fn is_download_paused(&self) -> bool {
        self.download.is_paused()
    }

    pub fn is_authenticated(&self) -> bool {
        self.view.session().is_some()
    }

    /// エラー画面のエラーメッセージ（エラー画面でなければ空）
    pub fn error_message(&self) -> &str {
        self.view.error().map_or("", |e| e.message.as_str())
    }

    /// エラー画面の詳細情報（エラー画面でなければ空）
    pub fn error_details(&self) -> &str {
        self.view.error().map_or("", |e| e.details.as_str())
    }

    pub fn status_message(&self) -> &str {
        &self.status.message
    }

    /// ステータスバーのメッセージがエラーとして表示されるか
    pub fn status_is_error(&self) -> bool {
        self.status.kind == StatusKind::Error
    }

    /// ステータスバーのメッセージの表示色（種類から決まる色）
    pub fn status_color(&self) -> eframe::egui::Color32 {
        self.status.kind.color()
    }

    /// アプリのログ（ログ出力の対象になる記録）
    pub fn log_entries(&self) -> &[LogEntry] {
        &self.log_entries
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
        self.download.is_cancelling()
    }

    pub fn search_warning(&self) -> Option<&str> {
        self.search_warning.as_deref()
    }

    /// エラー画面のエラーの種類（エラー画面でなければ `General`）
    pub fn error_kind(&self) -> ErrorKind {
        self.view.error().map_or(ErrorKind::General, |e| e.kind)
    }

    /// エラー画面の「リトライ」でやり直す操作（エラー画面でなければ None）
    pub fn error_retry(&self) -> Option<RetryAction> {
        self.view.error().and_then(|e| e.retry)
    }

    pub fn process_messages_for_test(&mut self) {
        self.process_messages();
    }

    // 状態設定用（表せる状態だけを作る）

    /// Some: 認証済みにする（画面はそのまま）。None: 未認証（認証 URL なし・認可コードは空）にする
    /// （録画リストの画面なら認証画面になる）
    pub fn set_auth_session(&mut self, v: Option<Arc<dyn TokenProvider>>) {
        self.view.set_auth(match v {
            Some(session) => AuthPhase::SignedIn(session),
            None => AuthPhase::SignedOut {
                stale_url: None,
                code: String::new(),
            },
        });
    }

    /// 真: ダウンロード中でなければ、新しい制御のハンドルで実行中にする（ダウンロード中ならそのまま）。
    /// 偽: ダウンロードの状態を終える（ハンドルを手放す。画面は変えない）
    pub fn set_is_downloading(&mut self, v: bool) {
        if !v {
            self.download = DownloadPhase::Idle;
        } else if !self.download.is_downloading() {
            self.download = DownloadPhase::Running(DownloadControl::new());
        }
    }

    pub fn set_is_searching(&mut self, v: bool) {
        self.is_searching = v;
    }

    /// 真: 認証 URL が残っている未認証なら、コード待ちにする（コード待ちならそのまま）。
    /// 偽: コード待ちなら解く（認証 URL と認可コードは残す）
    ///
    /// # パニック
    /// - 真で、認証 URL のない未認証、または認証済みのとき（URL なしの認証中・認証済みかつ認証中は表せない。
    ///   コード待ちにするには `AppMessage::AuthUrlGenerated` を送る）
    pub fn set_is_authenticating(&mut self, v: bool) {
        if !v {
            self.view.stop_awaiting_code();
            return;
        }
        match &self.view {
            View::AwaitingCode { .. } => {}
            View::SignedOut {
                stale_url: Some(_), ..
            } => self.view.resume_awaiting_code(),
            View::SignedOut { stale_url: None, .. } => panic!(
                "認証 URL のない認証中は表せない（AppMessage::AuthUrlGenerated を送ってコード待ちにする）"
            ),
            View::SignedIn { .. } => panic!("認証済みかつ認証中は表せない"),
        }
    }

    /// 画面を変える（認証の状態は変えない）
    ///
    /// # パニック
    /// - `Recordings` で、認証済みでないとき（未認証の録画リストの画面は表せない）
    /// - `Error` のとき（内容のないエラー画面は表せない。`AppMessage::Error` を送ってエラー画面にする）
    pub fn set_current_screen(&mut self, screen: AppScreen) {
        match screen {
            AppScreen::Config => self.view.set_screen(Screen::Config),
            AppScreen::Auth => self.view.set_screen(Screen::Auth),
            AppScreen::Progress => self.view.set_screen(Screen::Progress),
            AppScreen::Recordings => {
                assert!(
                    self.view.session().is_some(),
                    "未認証の録画リストの画面は表せない（先に set_auth_session で認証済みにする）"
                );
                self.view.show_recordings_or_auth();
            }
            AppScreen::Error => panic!(
                "内容のないエラー画面は表せない（AppMessage::Error を送ってエラー画面にする）"
            ),
        }
    }

    /// エラー画面の詳細情報を書き換える
    ///
    /// # パニック
    /// - エラー画面でないとき（エラー画面のほかに、エラーの内容を持つところはない）
    pub fn set_error_details(&mut self, v: String) {
        self.view
            .error_mut()
            .expect("エラー画面でないので、詳細情報を持つところがない")
            .details = v;
    }

    pub fn set_recordings(&mut self, recordings: Option<RecordingSearchResponse>) {
        self.recordings = recordings;
    }

    /// 録画リストの画面での選択を 1 件足す（チェックボックスを入れたのと同じ）
    pub fn select_recording(&mut self, selection: Selection) {
        self.selected_recordings.insert(selection);
    }

    /// 認証コード入力欄の内容を設定する
    ///
    /// # パニック
    /// - 認証済みのとき（認証済みなら、認可コードの欄はない）
    pub fn set_auth_code(&mut self, code: &str) {
        match &mut self.view {
            View::SignedOut { code: field, .. } | View::AwaitingCode { code: field, .. } => {
                *field = code.to_string();
            }
            View::SignedIn { .. } => panic!("認証済みなら、認可コードの欄はない"),
        }
    }

    pub fn set_output_dir(&mut self, dir: &str) {
        self.output_dir = dir.to_string();
    }

    /// 検索期間（開始日・終了日の入力欄の値）
    pub fn search_dates(&self) -> (&str, &str) {
        (&self.from_date, &self.to_date)
    }

    /// 検索期間（開始日・終了日の入力欄）を設定する
    pub fn set_search_dates(&mut self, from: &str, to: &str) {
        self.from_date = from.to_string();
        self.to_date = to.to_string();
    }

    pub fn set_credentials(&mut self, client_id: &str, client_secret: &str) {
        self.client_id = client_id.to_string();
        self.client_secret = client_secret.to_string();
    }

    // 状態機械の照合テスト（`tests/gui_tests/app_trace_tests.rs`）用

    /// 認証 URL を持っている（コード待ちの URL、または残っている URL。認証済みなら偽）
    pub fn auth_url_present(&self) -> bool {
        self.view.auth_url().is_some()
    }

    /// 認可コードの欄が空でない（認証済みなら偽）
    pub fn auth_code_nonempty(&self) -> bool {
        !self.view.auth_code().is_empty()
    }

    /// `client_id` と `client_secret` がともに空でない（「認証」タブが出る条件）
    pub fn credentials_filled(&self) -> bool {
        self.has_credentials()
    }

    /// 認証 URL の生成が動いている
    pub fn auth_url_requested(&self) -> bool {
        self.auth_url_requested
    }

    /// 認可コードの交換が動いている
    pub fn exchanging(&self) -> bool {
        self.exchanging
    }

    /// ダウンロードの制御のハンドルの制御状態（ハンドルがなければ None）
    pub fn download_control_state(&self) -> Option<ControlState> {
        self.download.control().map(|c| c.state())
    }

    /// `!selected_recordings.is_empty()`
    pub fn has_selection(&self) -> bool {
        !self.selected_recordings.is_empty()
    }

    /// 再描画コールバックを差し替える
    ///
    /// バックグラウンドの送信口（`ui_sender()`）は、送信のたびにこのコールバックを呼ぶ。
    /// アプリを作った直後（最初のフレームの前）に入れれば、`update_logic` はこれを置き換えない。
    pub fn set_repaint_for_test(&mut self, cb: Arc<dyn Fn() + Send + Sync>) {
        self.repaint = Some(cb);
    }
}
