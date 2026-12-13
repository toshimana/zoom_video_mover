//! サービスtrait定義
//!
//! 外部依存を抽象化し、テスト時にMock化可能にするためのtrait群。
//! GUI層はこれらのtraitを通じて外部システムにアクセスする。

use crate::components::api::RecordingSearchResponse;
use crate::components::auth::TokenProvider;
use crate::gui::AppMessage;
use crate::Config;
use std::sync::{mpsc, Arc};

#[cfg(feature = "test-support")]
use mockall::automock;

/// 設定ファイルの読み書きを担当するサービス
#[cfg_attr(feature = "test-support", automock)]
pub trait ConfigService: Send + Sync {
    fn load_config(&self, path: &str) -> Result<Config, Box<dyn std::error::Error>>;
    fn save_config(&self, config: &Config, path: &str) -> Result<(), Box<dyn std::error::Error>>;
    fn create_sample_config(&self, path: &str) -> Result<(), Box<dyn std::error::Error>>;
    /// 旧設定ファイルを新しい場所へコピーする（旧ファイルは残す）。コピーした場合 true
    fn migrate_legacy_config(
        &self,
        legacy_path: &str,
        target_path: &str,
    ) -> Result<bool, Box<dyn std::error::Error>>;
}

/// OAuth認証フローを担当するサービス
///
/// 認可URL生成時のPKCE verifier・CSRF state は実装側が保持し、交換時に使用する。
#[cfg_attr(feature = "test-support", automock)]
pub trait AuthService: Send + Sync + 'static {
    /// 認可URLを生成する（PKCE・stateを保持する）
    fn generate_auth_url(
        &self,
        client_id: &str,
        client_secret: &str,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>>;

    /// 認可コード（またはリダイレクトURL全体）をトークンに交換し、認証セッションを返す
    fn exchange_code_for_token(
        &self,
        client_id: &str,
        client_secret: &str,
        auth_input: &str,
    ) -> Result<Arc<dyn TokenProvider>, Box<dyn std::error::Error + Send + Sync>>;

    /// 保存済みトークンから認証セッションを復元する（なければ None）
    fn restore_session(
        &self,
        client_id: &str,
        client_secret: &str,
    ) -> Result<Option<Arc<dyn TokenProvider>>, Box<dyn std::error::Error + Send + Sync>>;

    /// サインアウト（保存済みトークンと進行中の認証フローを破棄）
    fn sign_out(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
}

/// 録画データ取得を担当するサービス
#[cfg_attr(feature = "test-support", automock)]
pub trait RecordingService: Send + Sync + 'static {
    fn get_recordings(
        &self,
        token_provider: Arc<dyn TokenProvider>,
        user_id: &str,
        from_date: &str,
        to_date: &str,
        progress_sender: mpsc::Sender<AppMessage>,
    ) -> Result<RecordingSearchResponse, Box<dyn std::error::Error + Send + Sync>>;
}

/// ブラウザ起動を担当するサービス
#[cfg_attr(feature = "test-support", automock)]
pub trait BrowserLauncher: Send + Sync {
    fn open_url(&self, url: &str) -> Result<(), Box<dyn std::error::Error>>;
}

/// ファイルダウンロードを担当するサービス
#[cfg_attr(feature = "test-support", automock)]
pub trait DownloadService: Send + Sync + 'static {
    fn download_files(
        &self,
        token_provider: Arc<dyn TokenProvider>,
        recordings: &RecordingSearchResponse,
        selected_recordings: &[String],
        output_dir: &str,
        sender: mpsc::Sender<AppMessage>,
    ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>>;
}
