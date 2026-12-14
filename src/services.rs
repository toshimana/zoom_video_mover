//! サービスtrait定義
//!
//! 外部依存を抽象化し、テスト時にMock化可能にするためのtrait群。
//! GUI層はこれらのtraitを通じて外部システムにアクセスする。

use crate::components::api::RecordingSearchResponse;
use crate::components::auth::TokenProvider;
use crate::components::download::DownloadControl;
use crate::messages::UiSender;
use crate::Config;
use std::sync::Arc;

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
        progress_sender: UiSender,
    ) -> Result<RecordingSearchResponse, Box<dyn std::error::Error + Send + Sync>>;
}

/// ブラウザ起動を担当するサービス
#[cfg_attr(feature = "test-support", automock)]
pub trait BrowserLauncher: Send + Sync {
    fn open_url(&self, url: &str) -> Result<(), Box<dyn std::error::Error>>;
}

/// ダウンロードバッチの終わり方
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadOutcome {
    /// 最後まで処理した（保存したファイルのパス。個別の失敗は進捗イベントで通知済み）
    Completed(Vec<String>),
    /// キャンセルで終了した（キャンセル前に保存したファイルのパス）
    Cancelled(Vec<String>),
}

/// 録画リストの画面での選択 1 件
///
/// 選択は (会議, ファイル) を区切り文字でつないだ文字列ではなく、この型で持つ。
/// 文字列のキーは、区切りの `-` が UUID の中にも現れ得るので、(会議, ファイル) が一意に決まらなかった
/// （`formal/ZvmSpec/Selection.lean`）。
///
/// # 不変条件
/// - 会議の UUID と、ファイルの識別子は、別々の値として持つ（どちらにどんな文字が含まれても、指す対象は一意）
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Selection {
    /// 会議全体（その会議の全ファイル）
    Meeting { uuid: String },
    /// 会議の中の 1 ファイル（`file_id` は `RecordingFile::stable_id()`）
    File {
        meeting_uuid: String,
        file_id: String,
    },
}

/// ファイルダウンロードを担当するサービス
#[cfg_attr(feature = "test-support", automock)]
pub trait DownloadService: Send + Sync + 'static {
    /// 選択された録画をダウンロードする（呼び出し元スレッドをブロックする）
    ///
    /// # 事後条件
    /// - 対象は、recordings の会議の順・会議の中のファイルの順に、選ばれているファイルを並べたもの
    ///   （同じ (UUID, `stable_id()`) は 1 回だけ）。selected_recordings の並び順と重複には依らない
    /// - 進捗は sender に `AppMessage::DownloadProgress` として送られる
    /// - control.pause()/resume()/cancel() に従う。キャンセル時は Ok(Cancelled) を返す
    /// - バッチ終了メッセージ（DownloadComplete 等）は送らない（呼び出し側が戻り値から送る）
    fn download_files(
        &self,
        token_provider: Arc<dyn TokenProvider>,
        recordings: &RecordingSearchResponse,
        selected_recordings: &[Selection],
        output_dir: &str,
        sender: UiSender,
        control: DownloadControl,
    ) -> Result<DownloadOutcome, Box<dyn std::error::Error + Send + Sync>>;
}
