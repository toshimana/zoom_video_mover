//! テスト用アクセサ（`test` または `test-support` feature 有効時のみ）
//!
//! 状態の参照・設定とメッセージ処理をテストから行うためのメソッド群。本番コードからは使わない。

use super::state::StatusKind;
use super::{AppScreen, LogEntry, ZoomDownloaderApp};
use crate::components::api::RecordingSearchResponse;
use crate::components::auth::TokenProvider;
use crate::components::download::ControlState;
use crate::messages::{AppMessage, ErrorKind, RetryAction};
use std::sync::{mpsc, Arc};

impl ZoomDownloaderApp {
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

    pub fn error_details(&self) -> &str {
        &self.error_details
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

    pub fn set_error_details(&mut self, v: String) {
        self.error_details = v;
    }

    pub fn set_recordings(&mut self, recordings: Option<RecordingSearchResponse>) {
        self.recordings = recordings;
    }

    pub fn select_recording(&mut self, id: &str) {
        self.selected_recordings.insert(id.to_string());
    }

    /// 認証コード入力欄の内容を設定する
    pub fn set_auth_code(&mut self, code: &str) {
        self.auth_code = code.to_string();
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

    /// `auth_url.is_some()`
    pub fn auth_url_present(&self) -> bool {
        self.auth_url.is_some()
    }

    /// `!auth_code.is_empty()`
    pub fn auth_code_nonempty(&self) -> bool {
        !self.auth_code.is_empty()
    }

    /// `client_id` と `client_secret` がともに空でない
    pub fn credentials_filled(&self) -> bool {
        !self.client_id.is_empty() && !self.client_secret.is_empty()
    }

    /// 保持している `download_control` の制御状態（ハンドルがなければ None）
    pub fn download_control_state(&self) -> Option<ControlState> {
        self.download_control.as_ref().map(|c| c.state())
    }

    /// `!selected_recordings.is_empty()`
    pub fn has_selection(&self) -> bool {
        !self.selected_recordings.is_empty()
    }

    /// 選択を空にする
    pub fn clear_selection(&mut self) {
        self.selected_recordings.clear();
    }

    /// チャネルに届いているメッセージを、状態に反映せずに捨て、その件数を返す
    ///
    /// バックグラウンドのスレッドが勝手にメッセージを送っていないことを確かめるために使う。
    pub fn drain_unexpected_messages(&mut self) -> usize {
        let mut n = 0;
        while self.receiver.try_recv().is_ok() {
            n += 1;
        }
        n
    }

    /// `start_authentication`（別スレッドでサービスを呼ぶ）
    pub fn start_authentication_for_test(&mut self) {
        self.start_authentication();
    }

    /// `complete_authentication`（別スレッドでサービスを呼ぶ）
    pub fn complete_authentication_for_test(&mut self) {
        self.complete_authentication();
    }

    /// `sign_out`（同期）
    pub fn sign_out_for_test(&mut self) {
        self.sign_out();
    }

    /// `fetch_recordings`（日付が妥当で認証済みなら別スレッドで検索する）
    pub fn fetch_recordings_for_test(&mut self) {
        self.fetch_recordings();
    }

    /// 「設定を読込」（`load_config` → `load_config_from`。成功すれば `restore_session` まで進む）
    pub fn load_config_for_test(&mut self) {
        self.load_config();
    }

    /// 再描画コールバックを差し替える
    ///
    /// バックグラウンドの送信口（`ui_sender()`）は、送信のたびにこのコールバックを呼ぶ。
    /// アプリを作った直後（最初のフレームの前）に入れれば、`update_logic` はこれを置き換えない。
    pub fn set_repaint_for_test(&mut self, cb: Arc<dyn Fn() + Send + Sync>) {
        self.repaint = Some(cb);
    }
}
