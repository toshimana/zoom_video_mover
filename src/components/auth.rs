//! 認証コンポーネント
//!
//! # 責任
//! - OAuth 2.0 + PKCE認証フローの実装
//! - アクセストークンの管理
//! - トークンの更新・無効化
//! - 認証状態の管理

use crate::components::crypto::{CryptoComponent, SecretData};
use crate::components::{ComponentLifecycle, Configurable};
use crate::errors::{AppError, AppResult};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use oauth2::{
    basic::BasicClient, AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointNotSet, EndpointSet, HttpClientError, HttpRequest, HttpResponse, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, RefreshToken, Scope, TokenResponse, TokenUrl,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use uuid::Uuid;

/// Zoom OAuth 認可エンドポイント
pub const ZOOM_AUTH_URL: &str = "https://zoom.us/oauth/authorize";
/// Zoom OAuth トークンエンドポイント
pub const ZOOM_TOKEN_URL: &str = "https://zoom.us/oauth/token";

/// アクセストークンをこの秒数より前に期限切れとみなして更新する
const REFRESH_MARGIN_SECONDS: i64 = 300;

/// トークンエンドポイントへの要求 1 回の上限（接続から本文の受信まで。API の要求と同じ長さ）
const OAUTH_HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// 認可エンドポイントとトークンエンドポイントが設定済みのOAuthクライアント型
type ZoomOAuthClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

/// OAuthトークンエンドポイントへのHTTPリクエストを送信する（oauth2 の AsyncHttpClient として使用）
///
/// oauth2 4.x の `oauth2::reqwest::async_http_client` と同じ振る舞いを、
/// アプリ本体と同じ reqwest で実装したもの。
///
/// # 副作用
/// - HTTPリクエストの送信
///
/// # 事後条件
/// - リダイレクトは追跡しない（SSRF対策。oauth2 クレートの推奨設定）
/// - 呼び出しごとに新しいクライアントを作成する（従来どおり接続は共有しない）
/// - 応答が `OAUTH_HTTP_TIMEOUT` の間に返らなければ Err を返す（待ち続けない。GUI は、
///   認可コードの交換の結果が届くまで「認証完了」を押せないので、結果は必ず届く必要がある）
/// - 成功時: ステータス・ヘッダー・本文をそのまま写した `HttpResponse` を返す
async fn oauth_http_client(
    request: HttpRequest,
) -> Result<HttpResponse, HttpClientError<reqwest::Error>> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(OAUTH_HTTP_TIMEOUT)
        .build()
        .map_err(Box::new)?;

    let response = client
        .execute(request.try_into().map_err(Box::new)?)
        .await
        .map_err(Box::new)?;

    let mut builder = oauth2::http::Response::builder()
        .status(response.status())
        .version(response.version());
    for (name, value) in response.headers() {
        builder = builder.header(name, value);
    }

    builder
        .body(response.bytes().await.map_err(Box::new)?.to_vec())
        .map_err(HttpClientError::Http)
}

/// Zoom OAuth設定
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthConfig {
    /// Client ID (必須)
    pub client_id: String,

    /// Client Secret (必須)
    pub client_secret: String,

    /// リダイレクトURI
    pub redirect_uri: String,

    /// 認証スコープ
    /// 現在のgenericスコープ(recording:read等)は引き続き有効
    /// Zoom APIは粒度の細かいスコープも提供:
    ///   cloud_recording:read:list_user_recordings
    ///   cloud_recording:read:list_recording_files
    /// 将来のAPI変更時に移行を検討
    pub scopes: Vec<String>,
}

impl Default for OAuthConfig {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            client_secret: String::new(),
            redirect_uri: "http://localhost:8080/callback".to_string(),
            scopes: vec![
                "recording:read".to_string(),
                "user:read".to_string(),
                "meeting:read".to_string(),
            ],
        }
    }
}

/// OAuth認証トークン
#[derive(Clone, Serialize, Deserialize)]
pub struct AuthToken {
    /// アクセストークン
    pub access_token: String,
    /// トークンタイプ
    pub token_type: String,
    /// 有効期限
    pub expires_at: DateTime<Utc>,
    /// リフレッシュトークン
    pub refresh_token: Option<String>,
    /// 許可されたスコープ
    pub scopes: Vec<String>,
}

impl std::fmt::Debug for AuthToken {
    /// トークン値をログに出さないよう伏せ字で表示する
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthToken")
            .field("access_token", &"***REDACTED***")
            .field("token_type", &self.token_type)
            .field("expires_at", &self.expires_at)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "***REDACTED***"),
            )
            .field("scopes", &self.scopes)
            .finish()
    }
}

impl AuthToken {
    /// トークンが有効かどうか確認
    ///
    /// # 事前条件
    /// - self は有効なAuthTokenインスタンスである
    ///
    /// # 事後条件
    /// - トークンが有効期限内で、アクセストークンが空でない場合 true を返す
    /// - そうでなければ false を返す
    ///
    /// # 不変条件
    /// - self の状態は変更されない
    pub fn is_valid(&self) -> bool {
        Utc::now() < self.expires_at && !self.access_token.is_empty()
    }

    /// 指定したスコープが含まれているか確認
    ///
    /// # 事前条件
    /// - required_scope は空でない文字列である
    ///
    /// # 事後条件
    /// - 指定したスコープが含まれている場合 true を返す
    /// - そうでなければ false を返す
    ///
    /// # 不変条件
    /// - self の状態は変更されない
    pub fn has_scope(&self, required_scope: &str) -> bool {
        assert!(
            !required_scope.is_empty(),
            "required_scope must not be empty"
        );
        self.scopes.iter().any(|scope| scope == required_scope)
    }

    /// 複数のスコープがすべて含まれているか確認
    ///
    /// # 事前条件
    /// - required_scopes は空でないスライスである
    ///
    /// # 事後条件
    /// - すべてのスコープが含まれている場合 true を返す
    /// - そうでなければ false を返す
    ///
    /// # 不変条件
    /// - self の状態は変更されない
    pub fn has_all_scopes(&self, required_scopes: &[&str]) -> bool {
        assert!(
            !required_scopes.is_empty(),
            "required_scopes must not be empty"
        );
        required_scopes.iter().all(|&scope| self.has_scope(scope))
    }

    /// トークンの残り有効時間を秒で取得
    ///
    /// # 副作用
    /// - なし（純粋関数）
    ///
    /// # 事前条件
    /// - expires_at が有効な DateTime<Utc> である
    ///
    /// # 事後条件
    /// - 期限までの残り時間を、秒単位に切り上げて返す（秒未満の端数は 1 秒として数える）
    /// - 期限内（現在時刻 < expires_at）なら 1 以上を返す
    /// - 0 を返すのは、期限切れ（現在時刻 >= expires_at）のとき、かつそのときに限る
    /// - 負の値は返されない
    ///
    /// # 不変条件
    /// - self の状態は変更されない
    /// - システムの現在時刻が基準となる（`is_valid` とは別に現在時刻を読むので、
    ///   期限の直前に両方を呼ぶと、間に期限を過ぎて食い違うことはある）
    pub fn remaining_seconds(&self) -> i64 {
        let remaining = self.expires_at - Utc::now();
        if remaining <= Duration::zero() {
            return 0;
        }
        // 切り捨て（num_seconds）だと、期限まで 1 秒未満のとき、有効なのに 0 になる
        remaining.num_seconds() + i64::from(remaining.subsec_nanos() > 0)
    }
}

/// OAuth認証フロー状態
#[derive(Debug)]
pub struct AuthFlowState {
    /// 状態ID
    pub state_id: String,
    /// CSRF Token
    pub csrf_token: String,
    /// PKCE Code Verifier
    pub pkce_verifier: PkceCodeVerifier,
    /// 作成時刻
    pub created_at: DateTime<Utc>,
    /// 認証URL
    pub auth_url: String,
}

impl AuthFlowState {
    /// 認証フロー状態が有効か確認（10分間有効）
    ///
    /// # 副作用
    /// - なし（純粋関数）
    ///
    /// # 事前条件
    /// - created_at が有効な DateTime<Utc> である
    ///
    /// # 事後条件
    /// - 作成から10分以内の場合 true を返す
    /// - 10分を超過している場合 false を返す
    ///
    /// # 不変条件
    /// - self の状態は変更されない
    /// - 10分の有効期限は固定値として維持される
    pub fn is_valid(&self) -> bool {
        let now = Utc::now();
        let expiry = self.created_at + Duration::minutes(10);
        now < expiry
    }
}

/// 認証コンポーネント
pub struct AuthComponent {
    /// OAuth設定
    config: OAuthConfig,
    /// OAuth クライアント
    oauth_client: Option<ZoomOAuthClient>,
    /// 現在のトークン（暗号化して保存）
    current_token: Option<AuthToken>,
    /// 進行中の認証フロー
    pending_flows: HashMap<String, AuthFlowState>,
    /// 暗号化コンポーネント
    crypto: CryptoComponent,
    /// トークン・暗号化キーの保存ディレクトリ（None の場合は既定のユーザーデータディレクトリ）
    storage_dir: Option<PathBuf>,
    /// 認可エンドポイントURL
    auth_endpoint: String,
    /// トークンエンドポイントURL
    token_endpoint: String,
}

impl AuthComponent {
    /// 新しい認証コンポーネントを作成（保存先は既定のユーザーデータディレクトリ）
    ///
    /// # 事前条件
    /// - config は有効なOAuth設定である
    ///
    /// # 事後条件
    /// - AuthComponentインスタンスが作成される
    /// - 内部状態が適切に初期化される
    pub fn new(config: OAuthConfig) -> Self {
        Self {
            config,
            oauth_client: None,
            current_token: None,
            pending_flows: HashMap::new(),
            crypto: CryptoComponent::new(),
            storage_dir: None,
            auth_endpoint: ZOOM_AUTH_URL.to_string(),
            token_endpoint: ZOOM_TOKEN_URL.to_string(),
        }
    }

    /// 保存ディレクトリを指定して認証コンポーネントを作成
    ///
    /// 暗号化キー（encryption.key）と暗号化トークン（auth_token.encrypted）を
    /// `storage_dir` 配下に保存する。テストではtempdirを渡す。
    ///
    /// # 事前条件
    /// - config は有効なOAuth設定である
    ///
    /// # 事後条件
    /// - 保存先が `storage_dir` に固定されたインスタンスが返される
    pub fn with_storage_dir(config: OAuthConfig, storage_dir: impl Into<PathBuf>) -> Self {
        let storage_dir = storage_dir.into();
        Self {
            crypto: CryptoComponent::with_storage_dir(storage_dir.clone()),
            storage_dir: Some(storage_dir),
            ..Self::new(config)
        }
    }

    /// OAuthエンドポイントを差し替える（テスト用のモックサーバー等）
    ///
    /// # 事前条件
    /// - auth_url / token_url は有効なURL文字列である
    /// - initialize() より前に呼び出す
    ///
    /// # 事後条件
    /// - 以降の認可URL生成・トークン交換・更新は指定エンドポイントを使う
    pub fn with_endpoints(
        mut self,
        auth_url: impl Into<String>,
        token_url: impl Into<String>,
    ) -> Self {
        self.auth_endpoint = auth_url.into();
        self.token_endpoint = token_url.into();
        self
    }

    /// OAuth クライアントを初期化
    ///
    /// # 事前条件
    /// - config が有効である
    ///
    /// # 事後条件
    /// - OAuth クライアントが初期化される
    /// - 失敗時は適切なエラーが返される
    fn initialize_oauth_client(&mut self) -> AppResult<()> {
        let auth_url = AuthUrl::new(self.auth_endpoint.clone())
            .map_err(|e| AppError::configuration("Invalid auth URL", Some(e)))?;

        let token_url = TokenUrl::new(self.token_endpoint.clone())
            .map_err(|e| AppError::configuration("Invalid token URL", Some(e)))?;

        let redirect_url = RedirectUrl::new(self.config.redirect_uri.clone())
            .map_err(|e| AppError::configuration("Invalid redirect URI", Some(e)))?;

        self.oauth_client = Some(
            BasicClient::new(ClientId::new(self.config.client_id.clone()))
                .set_client_secret(ClientSecret::new(self.config.client_secret.clone()))
                .set_auth_uri(auth_url)
                .set_token_uri(token_url)
                .set_redirect_uri(redirect_url),
        );

        log::info!("OAuth client initialized successfully");
        Ok(())
    }

    /// 認証URLを生成する
    ///
    /// # 副作用
    /// - 新しい認証フロー状態が作成される
    ///
    /// # 事前条件
    /// - OAuth クライアントが初期化されている
    ///
    /// # 事後条件
    /// - 成功時: 認証URLと状態IDが返される
    /// - 失敗時: 適切なエラーが返される
    pub fn generate_auth_url(&mut self) -> AppResult<(String, String)> {
        let oauth_client = self.oauth_client.as_ref().ok_or_else(|| {
            AppError::authentication("OAuth client not initialized", None::<std::io::Error>)
        })?;

        let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();
        let csrf_token = CsrfToken::new_random();
        let state_id = Uuid::new_v4().to_string();

        let mut auth_url_builder = oauth_client
            .authorize_url(|| csrf_token.clone())
            .set_pkce_challenge(pkce_challenge);

        // スコープを追加
        for scope in &self.config.scopes {
            auth_url_builder = auth_url_builder.add_scope(Scope::new(scope.clone()));
        }

        let (auth_url, _) = auth_url_builder.url();

        // 認証フロー状態を保存
        let flow_state = AuthFlowState {
            state_id: state_id.clone(),
            csrf_token: csrf_token.secret().clone(),
            pkce_verifier,
            created_at: Utc::now(),
            auth_url: auth_url.to_string(),
        };

        self.pending_flows.insert(state_id.clone(), flow_state);

        // 古い認証フローをクリーンアップ
        self.cleanup_expired_flows();

        log::info!("Auth URL generated for state: {}", state_id);
        Ok((auth_url.to_string(), state_id))
    }

    /// 認証コードをトークンに交換する
    ///
    /// # 副作用
    /// - HTTPリクエストの送信
    /// - 認証状態の更新・トークンの暗号化保存
    ///
    /// # 事前条件
    /// - auth_code は有効な認証コードである
    /// - state_id は generate_auth_url が返した状態IDである
    ///
    /// # 事後条件
    /// - returned_state が Some でCSRFトークンと一致しない場合: 認証フローを保持したままエラー
    /// - state_id の認証フローがない場合: "Invalid or expired state" のエラー
    /// - 認証フローが期限切れの場合: フローを取り除いて "Authentication flow expired" のエラー
    /// - トークンエンドポイントとの交換に失敗した場合: 認証フローを保持したまま "Token exchange failed" のエラー
    ///   （認可コードの入力ミスなどを、同じフローでやり直せる）
    /// - 成功時: generate_auth_url で生成したPKCE verifierで交換され、認証フローを取り除き、有効なトークンが設定される
    /// - 認証フローを取り除くのは、成功したときと、期限切れのときだけ
    pub async fn exchange_code_for_token(
        &mut self,
        auth_code: &str,
        state_id: &str,
        returned_state: Option<&str>,
    ) -> AppResult<AuthToken> {
        assert!(!auth_code.is_empty(), "auth_code must not be empty");
        assert!(!state_id.is_empty(), "state_id must not be empty");

        let oauth_client = self.oauth_client.as_ref().ok_or_else(|| {
            AppError::authentication("OAuth client not initialized", None::<std::io::Error>)
        })?;

        // CSRF検証（リダイレクトURLから state が得られた場合）
        if let Some(returned_state) = returned_state {
            let expected = self
                .pending_flows
                .get(state_id)
                .map(|f| f.csrf_token.as_str());
            if expected != Some(returned_state) {
                log::warn!("OAuth state mismatch; rejecting authorization code");
                return Err(AppError::authentication(
                    "OAuth state mismatch (possible CSRF or stale authorization). Please start authentication again.",
                    None::<std::io::Error>,
                ));
            }
        }

        let flow_state = self.pending_flows.get(state_id).ok_or_else(|| {
            AppError::authentication("Invalid or expired state", None::<std::io::Error>)
        })?;

        if !flow_state.is_valid() {
            // 期限切れのフローでは、やり直しても成功しないので取り除く
            self.pending_flows.remove(state_id);
            return Err(AppError::authentication(
                "Authentication flow expired",
                None::<std::io::Error>,
            ));
        }

        // 交換に失敗したときにフローを残す（同じフローでやり直せる）ため、verifier の写しを渡す
        let pkce_verifier = PkceCodeVerifier::new(flow_state.pkce_verifier.secret().clone());

        let token_result = oauth_client
            .exchange_code(AuthorizationCode::new(auth_code.to_string()))
            .set_pkce_verifier(pkce_verifier)
            .request_async(&oauth_http_client)
            .await
            .map_err(|e| AppError::authentication("Token exchange failed", Some(e)))?;

        // 交換に成功したフローは、もう使えないので取り除く
        self.pending_flows.remove(state_id);

        let expires_at = Utc::now()
            + Duration::seconds(
                token_result
                    .expires_in()
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(3600),
            );

        let token = AuthToken {
            access_token: token_result.access_token().secret().clone(),
            token_type: "Bearer".to_string(),
            expires_at,
            refresh_token: token_result.refresh_token().map(|t| t.secret().clone()),
            scopes: self.config.scopes.clone(),
        };

        // トークンの妥当性確認
        debug_assert!(
            !token.access_token.is_empty(),
            "access_token must not be empty"
        );
        debug_assert!(token.expires_at > Utc::now(), "token must not be expired");

        self.current_token = Some(token.clone());

        // トークンを暗号化して保存
        if let Err(e) = self.save_token_securely().await {
            log::warn!("Failed to save token securely: {:?}", e);
            // 保存失敗は致命的ではない（メモリ内のトークンは利用可能）
        }

        log::info!("Token exchange completed successfully");
        Ok(token)
    }

    /// リフレッシュトークンを使用してアクセストークンを更新する
    ///
    /// # 副作用
    /// - HTTPリクエストの送信
    /// - トークン状態の更新
    ///
    /// # 事前条件
    /// - リフレッシュトークンが利用可能である
    ///
    /// # 事後条件
    /// - 成功時: 新しいアクセストークンが設定され、暗号化保存される
    /// - レスポンスに新しいリフレッシュトークンがあれば古いものを置き換える
    /// - 失敗時: 適切なエラーが返される
    pub async fn refresh_token(&mut self) -> AppResult<AuthToken> {
        let oauth_client = self.oauth_client.as_ref().ok_or_else(|| {
            AppError::authentication("OAuth client not initialized", None::<std::io::Error>)
        })?;

        let current_token = self.current_token.as_ref().ok_or_else(|| {
            AppError::authentication("No current token available", None::<std::io::Error>)
        })?;

        let refresh_token = current_token.refresh_token.as_ref().ok_or_else(|| {
            AppError::authentication("No refresh token available", None::<std::io::Error>)
        })?;

        let token_result = oauth_client
            .exchange_refresh_token(&RefreshToken::new(refresh_token.clone()))
            .request_async(&oauth_http_client)
            .await
            .map_err(|e| AppError::authentication("Token refresh failed", Some(e)))?;

        let expires_at = Utc::now()
            + Duration::seconds(
                token_result
                    .expires_in()
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(3600),
            );

        let new_token = AuthToken {
            access_token: token_result.access_token().secret().clone(),
            token_type: "Bearer".to_string(),
            expires_at,
            refresh_token: token_result
                .refresh_token()
                .map(|t| t.secret().clone())
                .or_else(|| current_token.refresh_token.clone()),
            scopes: current_token.scopes.clone(),
        };

        self.current_token = Some(new_token.clone());

        // Zoomはリフレッシュトークンをローテーションするため、更新後は必ず永続化する
        if let Err(e) = self.save_token_securely().await {
            log::warn!("Failed to save refreshed token: {:?}", e);
        }

        log::info!("Token refreshed successfully");
        Ok(new_token)
    }

    /// 現在のトークンを取得する
    ///
    /// # 事前条件
    /// - なし
    ///
    /// # 事後条件
    /// - トークンが存在する場合は Some(AuthToken) を返す
    /// - 存在しない場合は None を返す
    ///
    /// # 不変条件
    /// - self の状態は変更されない
    pub fn get_current_token(&self) -> Option<&AuthToken> {
        self.current_token.as_ref()
    }

    /// 認証状態をクリアする
    ///
    /// # 副作用
    /// - 内部状態のクリア
    /// - 永続化されたトークンの削除
    ///
    /// # 事前条件
    /// - なし
    ///
    /// # 事後条件
    /// - 認証状態がクリアされる
    /// - 進行中の認証フローが削除される
    pub fn clear_auth_state(&mut self) {
        self.current_token = None;
        self.pending_flows.clear();

        // 永続化されたトークンファイルを削除
        if let Err(e) = self.delete_stored_token() {
            log::warn!("Failed to delete stored token: {:?}", e);
        }

        log::info!("Authentication state cleared");
    }

    /// トークンが自動更新可能か確認する
    ///
    /// # 副作用
    /// - なし（純粋関数）
    ///
    /// # 事前条件
    /// - なし
    ///
    /// # 事後条件
    /// - リフレッシュトークンが存在する場合 true を返す
    /// - 現在のトークンが存在しない、またはリフレッシュトークンが存在しない場合 false を返す
    ///
    /// # 不変条件
    /// - self の状態は変更されない
    /// - トークンの構造は変更されない
    pub fn can_auto_refresh(&self) -> bool {
        self.current_token
            .as_ref()
            .and_then(|t| t.refresh_token.as_ref())
            .is_some()
    }

    /// 期限切れの認証フローをクリーンアップ
    fn cleanup_expired_flows(&mut self) {
        let now = Utc::now();
        self.pending_flows.retain(|_, flow| {
            let expiry = flow.created_at + Duration::minutes(10);
            now < expiry
        });
    }

    /// トークンを暗号化して永続化する
    ///
    /// # セキュリティ要件
    /// - AES-256-GCM暗号化
    /// - Windows DPAPI保護
    /// - アクセストークン・リフレッシュトークンの暗号化
    ///
    /// # 副作用
    /// - ファイルシステムへの暗号化データ書き込み
    ///
    /// # 事前条件
    /// - 暗号化コンポーネントが初期化済み
    /// - current_token が Some である
    ///
    /// # 事後条件
    /// - トークンが暗号化されて保存される
    /// - 失敗時は適切なエラーが返される
    pub async fn save_token_securely(&self) -> AppResult<()> {
        let token = self
            .current_token
            .as_ref()
            .ok_or_else(|| AppError::authentication("No token to save", None::<std::io::Error>))?;

        if !self.crypto.is_initialized() {
            return Err(AppError::authentication(
                "Crypto component not initialized",
                None::<std::io::Error>,
            ));
        }

        // トークンをJSONにシリアライズ
        let token_json = serde_json::to_string(token)
            .map_err(|e| AppError::serialization("Failed to serialize token", Some(e)))?;

        // 暗号化
        let secret_data = SecretData::from_string(token_json);
        let encrypted_json = self.crypto.encrypt_to_json(&secret_data)?;

        // ファイルに保存
        let token_file_path = self.get_token_storage_path()?;

        // ディレクトリ作成
        if let Some(parent) = token_file_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| AppError::file_system("Failed to create token directory", Some(e)))?;
        }

        std::fs::write(&token_file_path, encrypted_json)
            .map_err(|e| AppError::file_system("Failed to save encrypted token", Some(e)))?;

        log::info!("Token saved securely to: {:?}", token_file_path);
        Ok(())
    }

    /// 暗号化されたトークンを読み込む
    ///
    /// # セキュリティ要件
    /// - 暗号化データの認証タグ検証
    /// - 復号化後の機密データ自動ゼロ化
    ///
    /// # 副作用
    /// - ファイルシステムからの読み取り
    /// - トークン状態の更新
    ///
    /// # 事前条件
    /// - 暗号化コンポーネントが初期化済み
    /// - 暗号化されたトークンファイルが存在する
    ///
    /// # 事後条件
    /// - 有効なトークンが復号化される
    /// - トークンの状態が更新される
    pub async fn load_token_securely(&mut self) -> AppResult<Option<AuthToken>> {
        if !self.crypto.is_initialized() {
            return Err(AppError::authentication(
                "Crypto component not initialized",
                None::<std::io::Error>,
            ));
        }

        let token_file_path = self.get_token_storage_path()?;

        if !token_file_path.exists() {
            log::debug!("No stored token file found");
            return Ok(None);
        }

        // 暗号化されたデータを読み込み
        let encrypted_json = std::fs::read_to_string(&token_file_path)
            .map_err(|e| AppError::file_system("Failed to read encrypted token file", Some(e)))?;

        // 復号化
        let secret_data = self.crypto.decrypt_from_json(&encrypted_json)?;
        let token_json = secret_data
            .expose_secret_string()
            .map_err(|e| AppError::serialization("Decrypted token is not valid UTF-8", Some(e)))?;

        // JSONからトークンをデシリアライズ
        let token: AuthToken = serde_json::from_str(token_json)
            .map_err(|e| AppError::serialization("Failed to deserialize token", Some(e)))?;

        // トークンの有効性確認（アクセストークン期限切れでもリフレッシュトークンがあれば復元する）
        if token.is_valid() || token.refresh_token.is_some() {
            self.current_token = Some(token.clone());
            log::info!("Token loaded from secure storage");
            Ok(Some(token))
        } else {
            log::warn!("Loaded token is expired, deleting");
            if let Err(e) = self.delete_stored_token() {
                log::warn!("Failed to delete expired token: {:?}", e);
            }
            Ok(None)
        }
    }

    /// 保存されたトークンファイルを削除する
    ///
    /// # 副作用
    /// - ファイルシステムからの削除
    ///
    /// # 事前条件
    /// - なし
    ///
    /// # 事後条件
    /// - トークンファイルが削除される
    /// - ファイルが存在しない場合はエラーなし
    pub fn delete_stored_token(&self) -> AppResult<()> {
        let token_file_path = self.get_token_storage_path()?;

        if token_file_path.exists() {
            std::fs::remove_file(&token_file_path)
                .map_err(|e| AppError::file_system("Failed to delete token file", Some(e)))?;
            log::info!("Stored token file deleted: {:?}", token_file_path);
        }

        Ok(())
    }

    /// トークン保存パスを取得（`<storage_dir>/auth_token.encrypted`）
    fn get_token_storage_path(&self) -> AppResult<std::path::PathBuf> {
        let dir = match &self.storage_dir {
            Some(dir) => dir.clone(),
            None => crate::default_app_data_dir().ok_or_else(|| {
                AppError::file_system(
                    "Could not determine config directory",
                    None::<std::io::Error>,
                )
            })?,
        };
        Ok(dir.join("auth_token.encrypted"))
    }

    /// 自動トークン更新とともに現在のトークンを取得
    ///
    /// # セキュリティ要件
    /// - 期限切れ5分前での自動更新
    /// - 更新失敗時の既存トークン保持
    ///
    /// # 副作用
    /// - 必要に応じてトークンの更新
    /// - HTTPリクエストの送信
    ///
    /// # 事前条件
    /// - なし
    ///
    /// # 事後条件
    /// - 有効なトークンが返される（自動更新込み）
    /// - トークンが存在しない場合は None が返される
    pub async fn get_valid_token(&mut self) -> AppResult<Option<&AuthToken>> {
        if let Some(token) = &self.current_token {
            // 5分以内に期限切れの場合、自動更新を試行（更新後の保存は refresh_token 内で行う）
            if token.remaining_seconds() < REFRESH_MARGIN_SECONDS && self.can_auto_refresh() {
                log::info!("Token expires soon, attempting auto-refresh");
                match self.refresh_token().await {
                    Ok(_) => {
                        log::info!("Token auto-refresh successful");
                    }
                    Err(e) => {
                        log::warn!("Token auto-refresh failed: {:?}", e);
                        // リフレッシュ失敗時は既存トークンをそのまま返す
                        // （ユーザーに再認証を促す）
                    }
                }
            }
        }

        Ok(self.current_token.as_ref())
    }
}

/// 現在有効なアクセストークンを提供する抽象
///
/// API呼び出し・ダウンロードはリクエスト直前にこのtraitからトークンを取得する
/// （バッチ開始時にトークンを固定しない）。
#[async_trait]
pub trait TokenProvider: Send + Sync + std::fmt::Debug {
    /// 有効なアクセストークンを返す（期限が近ければ更新してから返す）
    ///
    /// # 事後条件
    /// - 成功時: 期限切れでないアクセストークンを返す
    /// - 更新もできない場合: 認証エラー（再認証が必要）
    async fn access_token(&self) -> AppResult<String>;

    /// サーバーが 401 を返したトークンを受けて、トークンを更新して返す
    ///
    /// # 事後条件
    /// - 他の呼び出し元が既に更新済みなら（現在のトークン != rejected_token）、更新せずにそれを返す
    /// - そうでなければリフレッシュを1回行い、新しいトークンを返す
    async fn refresh_after_unauthorized(&self, rejected_token: &str) -> AppResult<String>;
}

/// AuthComponent を共有し、TokenProvider として公開する認証セッション
///
/// 内部の Mutex により、同時に期限切れを検出した複数のタスクがあっても
/// リフレッシュは直列化される（Zoomのリフレッシュトークンは使い捨てのため）。
pub struct AuthSession {
    auth: tokio::sync::Mutex<AuthComponent>,
}

impl AuthSession {
    /// 認証済み（またはトークン復元済み）の AuthComponent からセッションを作成
    ///
    /// # 事前条件
    /// - auth は initialize 済みである
    ///
    /// # 事後条件
    /// - auth を所有するセッションが返される
    pub fn new(auth: AuthComponent) -> Self {
        Self {
            auth: tokio::sync::Mutex::new(auth),
        }
    }

    /// 現在保持しているトークンのコピーを返す（テスト・診断用）
    ///
    /// # 不変条件
    /// - トークンは更新しない
    pub async fn current_token(&self) -> Option<AuthToken> {
        self.auth.lock().await.get_current_token().cloned()
    }
}

impl std::fmt::Debug for AuthSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AuthSession { .. }")
    }
}

#[async_trait]
impl TokenProvider for AuthSession {
    async fn access_token(&self) -> AppResult<String> {
        let mut auth = self.auth.lock().await;
        match auth.get_valid_token().await? {
            Some(token) if token.is_valid() => Ok(token.access_token.clone()),
            _ => Err(AppError::authentication(
                "Access token expired and could not be refreshed. Please authenticate again.",
                None::<std::io::Error>,
            )),
        }
    }

    async fn refresh_after_unauthorized(&self, rejected_token: &str) -> AppResult<String> {
        let mut auth = self.auth.lock().await;
        if let Some(current) = auth.get_current_token() {
            if current.access_token != rejected_token && current.is_valid() {
                return Ok(current.access_token.clone());
            }
        }
        log::info!("Access token was rejected (401); refreshing");
        Ok(auth.refresh_token().await?.access_token)
    }
}

/// 固定トークンを返す TokenProvider（テスト用）
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct StaticTokenProvider {
    token: String,
}

#[cfg(any(test, feature = "test-support"))]
impl StaticTokenProvider {
    /// 固定トークンのプロバイダを作成
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[async_trait]
impl TokenProvider for StaticTokenProvider {
    async fn access_token(&self) -> AppResult<String> {
        Ok(self.token.clone())
    }

    async fn refresh_after_unauthorized(&self, _rejected_token: &str) -> AppResult<String> {
        Err(AppError::authentication(
            "Static token cannot be refreshed",
            None::<std::io::Error>,
        ))
    }
}

/// テスト用: 呼び出しごとのトークン払い出しと更新回数を記録する TokenProvider
///
/// - `rotate_each_call == true`: access_token() のたびに `tok-1`, `tok-2`, ... を返す
/// - `rotate_each_call == false`: 更新回数 n に対し `tok-n` を返す（更新で `tok-(n+1)`）
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct RecordingTokenProvider {
    pub rotate_each_call: bool,
    pub access_calls: std::sync::atomic::AtomicU32,
    pub refreshes: std::sync::atomic::AtomicU32,
}

#[cfg(test)]
#[async_trait]
impl TokenProvider for RecordingTokenProvider {
    async fn access_token(&self) -> AppResult<String> {
        use std::sync::atomic::Ordering;
        let n = self.access_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.rotate_each_call {
            Ok(format!("tok-{}", n))
        } else {
            Ok(format!("tok-{}", self.refreshes.load(Ordering::SeqCst)))
        }
    }

    async fn refresh_after_unauthorized(&self, _rejected_token: &str) -> AppResult<String> {
        use std::sync::atomic::Ordering;
        let n = self.refreshes.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(format!("tok-{}", n))
    }
}

/// ユーザーが貼り付けた認可コード入力を解析する
///
/// 認可コードそのもの、またはリダイレクト先URL全体
/// （`http://localhost:8080/callback?code=...&state=...`）、クエリ文字列のいずれも受け付ける。
///
/// # 副作用
/// - なし（純粋関数）
///
/// # 事後条件
/// - 成功時: (認可コード, state) を返す。state はURL/クエリに含まれる場合のみ Some
/// - 空入力・コードを含まないURL・`error=` を含むURLはエラー
pub fn parse_auth_callback_input(input: &str) -> AppResult<(String, Option<String>)> {
    let input = input.trim();
    if input.is_empty() {
        return Err(AppError::validation("Authorization code is empty", None));
    }

    let query = match url::Url::parse(input) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => {
            Some(url.query().unwrap_or_default().to_string())
        }
        _ if input.contains("code=") => Some(input.trim_start_matches('?').to_string()),
        _ => None,
    };

    let Some(query) = query else {
        return Ok((input.to_string(), None));
    };

    let mut code = None;
    let mut state = None;
    let mut error = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "code" => code = Some(value.into_owned()),
            "state" => state = Some(value.into_owned()),
            "error" => error = Some(value.into_owned()),
            _ => {}
        }
    }
    if let Some(error) = error {
        return Err(AppError::authentication(
            format!("Authorization was not granted: {}", error),
            None::<std::io::Error>,
        ));
    }
    match code {
        Some(code) if !code.is_empty() => Ok((code, state)),
        _ => Err(AppError::validation(
            "No authorization code found in the pasted URL",
            None,
        )),
    }
}

/// サインアウト: 指定ディレクトリ（None なら既定）の永続化トークンを削除する
///
/// # 副作用
/// - `<storage_dir>/auth_token.encrypted` の削除
///
/// # 事後条件
/// - ファイルが存在しない場合もOK
pub fn delete_persisted_token(storage_dir: Option<&std::path::Path>) -> AppResult<()> {
    let component = match storage_dir {
        Some(dir) => AuthComponent::with_storage_dir(OAuthConfig::default(), dir),
        None => AuthComponent::new(OAuthConfig::default()),
    };
    component.delete_stored_token()
}

#[async_trait]
impl ComponentLifecycle for AuthComponent {
    async fn initialize(&mut self) -> AppResult<()> {
        log::info!("Initializing AuthComponent");

        // 暗号化コンポーネントの初期化
        self.crypto.initialize_master_key().await?;
        log::info!("Crypto component initialized");

        // OAuth クライアントの初期化
        self.initialize_oauth_client()?;

        // 保存されたトークンの読み込み試行
        match self.load_token_securely().await {
            Ok(Some(_)) => log::info!("Existing token loaded from secure storage"),
            Ok(None) => log::info!("No existing token found"),
            Err(e) => {
                log::warn!("Failed to load existing token: {:?}", e);
                // 読み込み失敗は致命的ではない（新規認証で継続可能）
            }
        }

        log::info!("AuthComponent initialized successfully");
        Ok(())
    }

    async fn shutdown(&mut self) -> AppResult<()> {
        log::info!("Shutting down AuthComponent");
        // メモリ上の状態のみ破棄する。永続化トークンは再起動後のサインイン維持のため残す
        // （明示的なサインアウトは clear_auth_state を使う）
        self.current_token = None;
        self.pending_flows.clear();
        log::info!("AuthComponent shut down successfully");
        Ok(())
    }

    async fn health_check(&self) -> bool {
        // OAuth クライアントが初期化されており、設定が有効であることを確認
        self.oauth_client.is_some()
            && !self.config.client_id.is_empty()
            && !self.config.client_secret.is_empty()
    }
}

impl Configurable<OAuthConfig> for AuthComponent {
    fn update_config(&mut self, config: OAuthConfig) -> AppResult<()> {
        self.config = config;
        self.initialize_oauth_client()?;
        // 設定変更時は認証状態をクリア
        self.clear_auth_state();
        Ok(())
    }

    fn get_config(&self) -> &OAuthConfig {
        &self.config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auth_token_validity() {
        let mut token = AuthToken {
            access_token: "test_token".to_string(),
            token_type: "Bearer".to_string(),
            expires_at: Utc::now() + Duration::hours(1),
            refresh_token: None,
            scopes: vec!["recording:read".to_string()],
        };

        assert!(token.is_valid());
        assert!(token.has_scope("recording:read"));
        assert!(!token.has_scope("invalid_scope"));

        // 期限切れトークン
        token.expires_at = Utc::now() - Duration::hours(1);
        assert!(!token.is_valid());
    }

    #[tokio::test]
    async fn test_auth_component_lifecycle() {
        let config = OAuthConfig {
            client_id: "test_client_id".to_string(),
            client_secret: "test_client_secret".to_string(),
            redirect_uri: "http://localhost:8080/callback".to_string(),
            scopes: vec!["recording:read".to_string()],
        };

        let dir = tempfile::tempdir().unwrap();
        let mut auth_component = AuthComponent::with_storage_dir(config, dir.path());

        // 初期化テスト
        assert!(auth_component.initialize().await.is_ok());
        assert!(auth_component.health_check().await);

        // 認証URL生成テスト
        let result = auth_component.generate_auth_url();
        assert!(result.is_ok());

        let (auth_url, state_id) = result.unwrap();
        assert!(!auth_url.is_empty());
        assert!(!state_id.is_empty());
        assert!(auth_url.contains("zoom.us/oauth/authorize"));

        // 終了処理テスト
        assert!(auth_component.shutdown().await.is_ok());
    }

    #[test]
    fn test_parse_auth_callback_input_variants() {
        assert_eq!(
            parse_auth_callback_input("  abc123 ").unwrap(),
            ("abc123".to_string(), None)
        );
        assert_eq!(
            parse_auth_callback_input("http://localhost:8080/callback?code=xyz&state=s%2B1")
                .unwrap(),
            ("xyz".to_string(), Some("s+1".to_string()))
        );
        assert_eq!(
            parse_auth_callback_input("?code=q1&state=st").unwrap(),
            ("q1".to_string(), Some("st".to_string()))
        );
        assert!(parse_auth_callback_input("").is_err());
        assert!(parse_auth_callback_input("http://localhost:8080/callback?state=x").is_err());
        assert!(
            parse_auth_callback_input("http://localhost:8080/callback?error=access_denied")
                .is_err()
        );
    }

    #[test]
    fn test_auth_token_debug_redacts_secrets() {
        let token = AuthToken {
            access_token: "AT_SECRET".to_string(),
            token_type: "Bearer".to_string(),
            expires_at: Utc::now(),
            refresh_token: Some("RT_SECRET".to_string()),
            scopes: vec![],
        };
        let debug = format!("{:?}", token);
        assert!(!debug.contains("AT_SECRET") && !debug.contains("RT_SECRET"));
    }

    mod http {
        use super::*;
        use wiremock::matchers::{body_string_contains, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        fn test_config() -> OAuthConfig {
            OAuthConfig {
                client_id: "cid".to_string(),
                client_secret: "csecret".to_string(),
                redirect_uri: "http://localhost:8080/callback".to_string(),
                scopes: OAuthConfig::default().scopes,
            }
        }

        async fn initialized_component(
            server: &MockServer,
            dir: &std::path::Path,
        ) -> AuthComponent {
            let mut auth = AuthComponent::with_storage_dir(test_config(), dir).with_endpoints(
                format!("{}/oauth/authorize", server.uri()),
                format!("{}/oauth/token", server.uri()),
            );
            auth.initialize().await.unwrap();
            auth
        }

        fn token_response(access: &str, refresh: &str) -> ResponseTemplate {
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": access,
                "token_type": "bearer",
                "refresh_token": refresh,
                "expires_in": 3599,
                "scope": "recording:read user:read meeting:read"
            }))
        }

        /// 期限切れトークンは同時アクセスでもリフレッシュ1回のみ。新しいリフレッシュトークンが古いものを置き換え、永続化される
        #[tokio::test]
        async fn test_expired_token_triggers_exactly_one_refresh_and_rotates_refresh_token() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/oauth/token"))
                .and(body_string_contains("grant_type=refresh_token"))
                .and(body_string_contains("refresh_token=old_rt"))
                .respond_with(token_response("new_at", "new_rt"))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let mut auth = initialized_component(&server, dir.path()).await;
            auth.current_token = Some(AuthToken {
                access_token: "old_at".to_string(),
                token_type: "Bearer".to_string(),
                expires_at: Utc::now() - Duration::minutes(5),
                refresh_token: Some("old_rt".to_string()),
                scopes: vec![],
            });
            let session = AuthSession::new(auth);

            let (a, b) = tokio::join!(session.access_token(), session.access_token());
            assert_eq!(a.unwrap(), "new_at");
            assert_eq!(b.unwrap(), "new_at");
            // 有効なトークンがあれば再リフレッシュしない
            assert_eq!(session.access_token().await.unwrap(), "new_at");

            let current = session.current_token().await.unwrap();
            assert_eq!(current.refresh_token.as_deref(), Some("new_rt"));
            assert!(current.remaining_seconds() > 3000);
            server.verify().await;

            // 永続化された新しいリフレッシュトークンが再起動後に復元される（キー永続化はWindowsのみ）
            #[cfg(target_os = "windows")]
            {
                let restored = initialized_component(&server, dir.path()).await;
                let token = restored.get_current_token().unwrap();
                assert_eq!(token.refresh_token.as_deref(), Some("new_rt"));
                assert_eq!(token.access_token, "new_at");
            }
        }

        /// 401 を受けたトークンに対しては1回だけ更新し、更新済みなら再更新しない
        #[tokio::test]
        async fn test_refresh_after_unauthorized_refreshes_once() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/oauth/token"))
                .respond_with(token_response("fresh_at", "fresh_rt"))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let mut auth = initialized_component(&server, dir.path()).await;
            auth.current_token = Some(AuthToken {
                access_token: "revoked_at".to_string(),
                token_type: "Bearer".to_string(),
                expires_at: Utc::now() + Duration::hours(1),
                refresh_token: Some("rt".to_string()),
                scopes: vec![],
            });
            let session = AuthSession::new(auth);

            assert_eq!(
                session
                    .refresh_after_unauthorized("revoked_at")
                    .await
                    .unwrap(),
                "fresh_at"
            );
            // 同じ古いトークンで401を受けた別タスク: 既に更新済みなので再更新しない
            assert_eq!(
                session
                    .refresh_after_unauthorized("revoked_at")
                    .await
                    .unwrap(),
                "fresh_at"
            );
            server.verify().await;
        }

        /// state不一致は拒否され、トークンエンドポイントは呼ばれず、フローは保持される
        #[tokio::test]
        async fn test_exchange_rejects_state_mismatch() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(token_response("at", "rt"))
                .expect(0)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let mut auth = initialized_component(&server, dir.path()).await;
            let (_url, state_id) = auth.generate_auth_url().unwrap();

            let result = auth
                .exchange_code_for_token("code", &state_id, Some("forged-state"))
                .await;
            assert!(result.is_err());
            assert!(auth.pending_flows.contains_key(&state_id));
            assert!(auth.get_current_token().is_none());
            server.verify().await;
        }

        /// 期限切れのフローは "Authentication flow expired" で拒否され、トークンエンドポイントは呼ばれず、
        /// フローは取り除かれる（もう一度渡すと "Invalid or expired state"）
        #[tokio::test]
        async fn test_exchange_removes_expired_flow() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(token_response("at", "rt"))
                .expect(0)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let mut auth = initialized_component(&server, dir.path()).await;
            let (_url, state_id) = auth.generate_auth_url().unwrap();
            // 作成時刻を 10 分と 1 秒前にずらして、期限切れにする
            auth.pending_flows.get_mut(&state_id).unwrap().created_at =
                Utc::now() - Duration::minutes(10) - Duration::seconds(1);

            let first = auth
                .exchange_code_for_token("code", &state_id, None)
                .await
                .unwrap_err();
            assert!(
                first.to_string().contains("Authentication flow expired"),
                "1 回目: {first}"
            );
            assert!(!auth.pending_flows.contains_key(&state_id));

            let second = auth
                .exchange_code_for_token("code", &state_id, None)
                .await
                .unwrap_err();
            assert!(
                second.to_string().contains("Invalid or expired state"),
                "2 回目: {second}"
            );
            assert!(auth.get_current_token().is_none());
            server.verify().await;
        }
    }
}
