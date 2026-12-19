//! 本番用サービス実装
//!
//! services.rsで定義されたtraitの本番実装。
//! 外部呼び出し（設定ファイル・OAuth・Zoom API・ダウンロード・ブラウザ）をラップする。
//! プレゼンテーション層には依存せず、GUIへの通知は `crate::messages` の型で行う。
//! 非同期処理は共有の `ServiceRuntime` 上で実行する。

use crate::components::api::{
    ApiComponent, ApiConfig, MeetingRecording, MeetingSummaryLookup, RecordingFile,
    RecordingFileType, RecordingSearchRequest, RecordingSearchResponse,
};
use crate::components::auth::{
    delete_persisted_token, parse_auth_callback_input, AuthComponent, AuthSession, OAuthConfig,
    TokenProvider,
};
use crate::components::download::{
    DownloadComponent, DownloadConfig, DownloadControl, DownloadEvent,
};
use crate::components::{ComponentLifecycle, Configurable};
use crate::messages::{AppMessage, DownloadProgressEvent, OverallProgressSnapshot, UiSender};
use crate::services::{
    AuthService, BrowserLauncher, ConfigService, DownloadOutcome, DownloadService,
    RecordingService, Selection,
};
use crate::Config;
use chrono::{Datelike, NaiveDate};
use log;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::Semaphore;

/// サービス層のエラー型
type ServiceError = Box<dyn std::error::Error + Send + Sync>;

/// OAuthリダイレクトURI（手動コピー方式。ローカルでの待受は行わない）
const OAUTH_REDIRECT_URI: &str = "http://localhost:8080/callback";

/// サービス層で共有する tokio マルチスレッドランタイム
///
/// サービスのメソッドはGUIが起動したワーカースレッド（非 async コンテキスト）から呼ばれ、
/// このランタイム上で非同期処理を完了まで実行する（操作ごとにランタイムを作らない）。
/// 破棄時は `shutdown_background` で停止するため、処理中のタスクがあっても破棄はブロックしない。
///
/// # 不変条件
/// - runtime は Drop されるまで常に Some
pub struct ServiceRuntime {
    runtime: Option<tokio::runtime::Runtime>,
}

impl std::fmt::Debug for ServiceRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceRuntime").finish_non_exhaustive()
    }
}

impl ServiceRuntime {
    /// マルチスレッドランタイムを起動する
    ///
    /// # 副作用
    /// - ワーカースレッド（CPUコア数）を起動する
    ///
    /// # 事後条件
    /// - IO・タイマーが有効なランタイムを保持する。起動できなければ Err
    pub fn new() -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("zvm-service")
            .build()?;
        Ok(Self {
            runtime: Some(runtime),
        })
    }

    /// 非同期処理を完了まで実行し、結果を返す（呼び出し元スレッドをブロックする）
    ///
    /// # 事前条件
    /// - 非 async コンテキスト（tokio ランタイム外のスレッド）から呼ぶ
    ///
    /// # 事後条件
    /// - ランタイム内から呼ばれた場合はパニックせず Err を返す（ランタイムの入れ子を防ぐ）
    /// - それ以外は future の出力を Ok で返す
    pub fn block_on<F: std::future::Future>(&self, future: F) -> Result<F::Output, ServiceError> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(
                "Service operations must not be called from within an async runtime context".into(),
            );
        }
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| -> ServiceError { "Service runtime has been shut down".into() })?;
        Ok(runtime.block_on(future))
    }
}

impl Drop for ServiceRuntime {
    /// ランタイムを停止する（処理中のタスクの終了を待たない）
    ///
    /// # 事後条件
    /// - 呼び出し元をブロックしない。残ったタスクは次の await 地点で破棄される
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// 本番用設定サービス
pub struct RealConfigService;

impl ConfigService for RealConfigService {
    fn load_config(&self, path: &str) -> Result<Config, Box<dyn std::error::Error>> {
        Config::load_from_file(path)
    }

    fn save_config(&self, config: &Config, path: &str) -> Result<(), Box<dyn std::error::Error>> {
        config.save_to_file(path)
    }

    fn create_sample_config(&self, path: &str) -> Result<(), Box<dyn std::error::Error>> {
        Config::create_sample_file(path)
    }

    fn migrate_legacy_config(
        &self,
        legacy_path: &str,
        target_path: &str,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        Ok(crate::migrate_legacy_config(
            std::path::Path::new(legacy_path),
            std::path::Path::new(target_path),
        )?)
    }
}

/// 進行中の認証フロー（認可URL生成時の AuthComponent を交換まで保持する）
struct PendingAuth {
    component: AuthComponent,
    state_id: String,
}

/// 本番用認証サービス
///
/// `AuthComponent` を使い、認可URL生成時に作った PKCE verifier・CSRF state を
/// 同じインスタンスで交換時に使用する。交換後は `AuthSession`（自動更新・暗号化保存付き）を返す。
/// 交換に失敗したときは、保留中のフローが空の場合に限り、そのフローを戻して再試行できるようにする
/// （交換中に新しい認証 URL が生成されていたら、新しいフローを残す）。
pub struct RealAuthService {
    /// トークン・暗号化キーの保存先（None は既定のユーザーデータディレクトリ）
    storage_dir: Option<PathBuf>,
    /// OAuthエンドポイント差し替え（テスト用）: (認可URL, トークンURL)
    endpoints: Option<(String, String)>,
    /// 認可URL生成から交換までの状態
    pending: Mutex<Option<PendingAuth>>,
    /// 非同期処理を実行する共有ランタイム
    runtime: Arc<ServiceRuntime>,
}

impl RealAuthService {
    /// 既定の保存先・Zoomエンドポイントを使う認証サービスを作成
    ///
    /// # 事後条件
    /// - 進行中の認証フローなしのインスタンスが返される
    /// - 非同期処理は runtime 上で実行される
    pub fn new(runtime: Arc<ServiceRuntime>) -> Self {
        Self {
            storage_dir: None,
            endpoints: None,
            pending: Mutex::new(None),
            runtime,
        }
    }

    /// 保存先とOAuthエンドポイントを指定して作成（テスト用）
    ///
    /// # 事後条件
    /// - トークン・キーは storage_dir に保存され、OAuth通信は指定エンドポイントに行われる
    pub fn with_storage_dir_and_endpoints(
        runtime: Arc<ServiceRuntime>,
        storage_dir: impl Into<PathBuf>,
        auth_url: impl Into<String>,
        token_url: impl Into<String>,
    ) -> Self {
        Self {
            storage_dir: Some(storage_dir.into()),
            endpoints: Some((auth_url.into(), token_url.into())),
            pending: Mutex::new(None),
            runtime,
        }
    }

    /// 資格情報から AuthComponent を構築する（未初期化）
    ///
    /// # 事後条件
    /// - スコープは OAuthConfig の既定値（recording:read, user:read, meeting:read）
    fn build_component(&self, client_id: &str, client_secret: &str) -> AuthComponent {
        let config = OAuthConfig {
            client_id: client_id.to_string(),
            client_secret: client_secret.to_string(),
            redirect_uri: OAUTH_REDIRECT_URI.to_string(),
            ..OAuthConfig::default()
        };
        let component = match &self.storage_dir {
            Some(dir) => AuthComponent::with_storage_dir(config, dir.clone()),
            None => AuthComponent::new(config),
        };
        match &self.endpoints {
            Some((auth_url, token_url)) => component.with_endpoints(auth_url, token_url),
            None => component,
        }
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, Option<PendingAuth>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl AuthService for RealAuthService {
    fn generate_auth_url(
        &self,
        client_id: &str,
        client_secret: &str,
    ) -> Result<String, ServiceError> {
        let mut component = self.build_component(client_id, client_secret);
        self.runtime.block_on(component.initialize())??;
        let (auth_url, state_id) = component.generate_auth_url()?;
        *self.lock_pending() = Some(PendingAuth {
            component,
            state_id,
        });
        Ok(auth_url)
    }

    fn exchange_code_for_token(
        &self,
        client_id: &str,
        client_secret: &str,
        auth_input: &str,
    ) -> Result<Arc<dyn TokenProvider>, ServiceError> {
        let (code, returned_state) = parse_auth_callback_input(auth_input)?;

        let PendingAuth {
            mut component,
            state_id,
        } = self.lock_pending().take().ok_or_else(|| -> ServiceError {
            "No authentication in progress. Please start authentication first.".into()
        })?;

        let config = component.get_config();
        if config.client_id != client_id || config.client_secret != client_secret {
            return Err(
                "Client credentials changed after the auth URL was generated. Please start authentication again."
                    .into(),
            );
        }

        let result = self.runtime.block_on(component.exchange_code_for_token(
            &code,
            &state_id,
            returned_state.as_deref(),
        ))?;
        match result {
            Ok(_) => Ok(Arc::new(AuthSession::new(component))),
            Err(e) => {
                // 入力ミス（別URLの貼り付け等）の再試行に備えてフローを戻す。
                // 交換中に新しい認証 URL が生成されていたら、そのフロー（画面に出ている URL のフロー）を残す
                self.lock_pending().get_or_insert(PendingAuth {
                    component,
                    state_id,
                });
                Err(Box::new(e))
            }
        }
    }

    fn restore_session(
        &self,
        client_id: &str,
        client_secret: &str,
    ) -> Result<Option<Arc<dyn TokenProvider>>, ServiceError> {
        let mut component = self.build_component(client_id, client_secret);
        self.runtime.block_on(component.initialize())??;
        if component.get_current_token().is_none() {
            return Ok(None);
        }
        Ok(Some(Arc::new(AuthSession::new(component))))
    }

    fn sign_out(&self) -> Result<(), ServiceError> {
        *self.lock_pending() = None;
        delete_persisted_token(self.storage_dir.as_deref())?;
        Ok(())
    }
}

/// 本番用録画取得サービス
pub struct RealRecordingService {
    /// 非同期処理を実行する共有ランタイム
    runtime: Arc<ServiceRuntime>,
    /// Zoom API のベースURL（既定は本番、テストではモックサーバーに差し替える）
    api_base_url: String,
}

impl RealRecordingService {
    /// 共有ランタイム上で動く録画取得サービスを作成する
    ///
    /// # 事後条件
    /// - 非同期処理は runtime 上で実行される
    /// - API呼び出し先は本番の Zoom API（`ApiConfig::default().base_url`）
    pub fn new(runtime: Arc<ServiceRuntime>) -> Self {
        Self {
            runtime,
            api_base_url: ApiConfig::default().base_url,
        }
    }

    /// API呼び出し先のベースURLを差し替える（主にテスト用）
    ///
    /// # 事後条件
    /// - 以降の録画検索・AI要約照会は base_url 配下に送られる
    pub fn with_api_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.api_base_url = base_url.into();
        self
    }
}

/// 日付範囲を最大1ヶ月ごとのチャンクに分割する
///
/// Zoom APIの `from`/`to` パラメータは最大1ヶ月の範囲のみ許容するため、
/// 1ヶ月を超える期間を月単位に分割する。
/// 各チャンクの `to` は次チャンクの `from` と同じ値（API側でexclusive扱い対策として+1日）。
fn split_into_monthly_chunks(from: NaiveDate, to: NaiveDate) -> Vec<(NaiveDate, NaiveDate)> {
    let mut chunks = Vec::new();
    let mut chunk_start = from;

    while chunk_start <= to {
        // chunk_startの翌月1日を計算
        let next_month_first = if chunk_start.month() == 12 {
            NaiveDate::from_ymd_opt(chunk_start.year() + 1, 1, 1)
        } else {
            NaiveDate::from_ymd_opt(chunk_start.year(), chunk_start.month() + 1, 1)
        };

        let chunk_end = match next_month_first {
            Some(nm) if nm <= to => nm,
            // 最後のチャンク: toに+1日してexclusive対策
            _ => to + chrono::Duration::days(1),
        };

        chunks.push((chunk_start, chunk_end));
        chunk_start = chunk_end;
    }

    chunks
}

impl RecordingService for RealRecordingService {
    fn get_recordings(
        &self,
        token_provider: Arc<dyn TokenProvider>,
        user_id: &str,
        from_date: &str,
        to_date: &str,
        progress_sender: UiSender,
    ) -> Result<RecordingSearchResponse, Box<dyn std::error::Error + Send + Sync>> {
        let user_id = user_id.to_string();
        let from_date = from_date.to_string();
        let to_date = to_date.to_string();
        self.runtime.block_on(async {
            // ApiComponent を生成し、リクエストごとに有効なトークンを取得させる
            let api = ApiComponent::new(ApiConfig {
                base_url: self.api_base_url.clone(),
                ..ApiConfig::default()
            })
            .with_token_provider(token_provider);

            // 日付パース
            let from = NaiveDate::parse_from_str(&from_date, "%Y-%m-%d")
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
                    Box::new(e)
                })?;
            let to = NaiveDate::parse_from_str(&to_date, "%Y-%m-%d")
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
                    Box::new(e)
                })?;

            // 月単位チャンクに分割してページネーション対応で全件取得（並列）
            let chunks = split_into_monthly_chunks(from, to);
            let total_chunks = chunks.len();
            log::info!("Fetching recordings: from={} to={}, split into {} chunk(s)", from, to, total_chunks);

            let api = Arc::new(api);
            let mut all_meetings: Vec<MeetingRecording> = Vec::new();

            let chunk_semaphore = Arc::new(Semaphore::new(3));
            let mut handles = Vec::new();
            for (chunk_idx, (chunk_from, chunk_to)) in chunks.iter().enumerate() {
                let api = Arc::clone(&api);
                let sem = Arc::clone(&chunk_semaphore);
                let user_id = user_id.clone();
                let progress_sender = progress_sender.clone();
                let chunk_from = *chunk_from;
                let chunk_to = *chunk_to;
                handles.push(tokio::spawn(async move {
                    let _permit = sem.acquire().await.unwrap();
                    let _ = progress_sender.send(AppMessage::SearchProgress(
                        format!("録画データを取得中... ({}/{})", chunk_idx + 1, total_chunks),
                    ));
                    log::info!("Fetching chunk: from={} to={}", chunk_from, chunk_to);
                    let request = RecordingSearchRequest {
                        user_id: Some(user_id),
                        from: chunk_from,
                        to: chunk_to,
                        page_size: None,
                        next_page_token: None,
                    };
                    let result = api.get_all_recordings(request).await
                        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) });
                    log::info!("Chunk from={} to={}: completed", chunk_from, chunk_to);
                    result
                }));
            }
            // チャンク境界の日付は隣接チャンクの双方に含まれるため、UUIDで重複除去する
            let mut seen_uuids: HashSet<String> = HashSet::new();
            for handle in handles {
                let chunk_meetings = handle.await
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) })??;
                for meeting in chunk_meetings {
                    if seen_uuids.insert(meeting.uuid.clone()) {
                        all_meetings.push(meeting);
                    } else {
                        log::info!("Duplicate meeting across chunks skipped: uuid={}", meeting.uuid);
                    }
                }
            }

            log::info!("Total meetings fetched: {}", all_meetings.len());

            let mut recordings = RecordingSearchResponse {
                from: from_date.clone(),
                to: to_date.clone(),
                page_count: 1,
                page_size: all_meetings.len() as u32,
                total_records: all_meetings.len() as u32,
                next_page_token: None,
                meetings: all_meetings,
            };

            // 各ミーティングのrecording_filesにSUMMARYが含まれない場合、
            // Meeting Summary APIで自動チェックし、仮想エントリを追加（セマフォ付き並列化）
            let total_meetings = recordings.meetings.len();
            let semaphore = Arc::new(Semaphore::new(5));
            let mut summary_handles = Vec::new();

            for (meeting_idx, meeting) in recordings.meetings.iter().enumerate() {
                let has_summary = meeting.recording_files.iter()
                    .any(|f| f.file_type == RecordingFileType::Summary);
                if !has_summary {
                    let api = Arc::clone(&api);
                    let sem = Arc::clone(&semaphore);
                    let uuid = meeting.uuid.clone();
                    let topic = meeting.topic.clone();
                    let progress_sender = progress_sender.clone();
                    summary_handles.push((meeting_idx, tokio::spawn(async move {
                        let _permit = sem.acquire().await.unwrap();
                        let _ = progress_sender.send(AppMessage::SearchProgress(
                            format!("AI要約をチェック中... ({}/{})", meeting_idx + 1, total_meetings),
                        ));
                        log::info!("[DL-DIAG] No SUMMARY in recording_files, checking Meeting Summary API: meeting_uuid={}, topic='{}'",
                            uuid, topic);
                        api.get_meeting_summary(&uuid).await
                    })));
                }
            }

            let mut summary_forbidden_count = 0usize;
            for (meeting_idx, handle) in summary_handles {
                let meeting = &mut recordings.meetings[meeting_idx];
                match handle.await {
                    Ok(Ok(MeetingSummaryLookup::Available(_))) => {
                        log::info!("[DL-DIAG] Meeting summary available via API: meeting_uuid={}", meeting.uuid);
                        meeting.recording_files.push(RecordingFile {
                            id: String::new(),
                            meeting_id: meeting.id.to_string(),
                            recording_start: meeting.start_time.clone(),
                            recording_end: String::new(),
                            file_type: RecordingFileType::Summary,
                            file_extension: "json".to_string(),
                            file_size: 0,
                            play_url: None,
                            download_url: String::new(),
                            status: String::new(),
                            recording_type: String::new(),
                        });
                    }
                    Ok(Ok(MeetingSummaryLookup::NotAvailable)) => {
                        log::info!("[DL-DIAG] No meeting summary available for meeting_uuid={}", meeting.uuid);
                    }
                    Ok(Ok(MeetingSummaryLookup::Forbidden)) => {
                        summary_forbidden_count += 1;
                    }
                    Ok(Err(e)) => {
                        log::warn!("[DL-DIAG] Failed to check meeting summary for meeting_uuid={}: {}", meeting.uuid, e);
                    }
                    Err(e) => {
                        log::warn!("[DL-DIAG] Summary check task panicked for meeting_uuid={}: {}", meeting.uuid, e);
                    }
                }
            }

            // 権限不足（403）は会議ごとではなく検索ごとに1回だけ通知する（検索自体は失敗させない）
            if summary_forbidden_count > 0 {
                let _ = progress_sender.send(AppMessage::SearchWarning(
                    summary_forbidden_warning(summary_forbidden_count),
                ));
            }

            Ok(recordings)
        })?
    }
}

/// AI要約APIが403を返した場合の警告文
///
/// # 不変条件
/// - 純粋関数
fn summary_forbidden_warning(meeting_count: usize) -> String {
    format!(
        "AI要約を取得する権限がありません（HTTP 403、{}件の会議）。Zoomアプリに meeting:read スコープが付与されているか確認してください。AI要約以外の録画は表示されています。",
        meeting_count
    )
}

/// 本番用ブラウザ起動サービス
pub struct RealBrowserLauncher;

impl BrowserLauncher for RealBrowserLauncher {
    fn open_url(&self, url: &str) -> Result<(), Box<dyn std::error::Error>> {
        open::that(url)?;
        Ok(())
    }
}

/// 本番用ダウンロードサービス
pub struct RealDownloadService {
    /// 非同期処理を実行する共有ランタイム
    runtime: Arc<ServiceRuntime>,
    /// AI要約フォールバックで使う Zoom API のベースURL（既定は本番）
    api_base_url: String,
}

impl RealDownloadService {
    /// 共有ランタイム上で動くダウンロードサービスを作成する
    ///
    /// # 事後条件
    /// - 非同期処理は runtime 上で実行される
    /// - AI要約フォールバックの呼び出し先は本番の Zoom API（`ApiConfig::default().base_url`）
    pub fn new(runtime: Arc<ServiceRuntime>) -> Self {
        Self {
            runtime,
            api_base_url: ApiConfig::default().base_url,
        }
    }

    /// AI要約フォールバックの呼び出し先ベースURLを差し替える（主にテスト用）
    ///
    /// # 事後条件
    /// - 以降の Meeting Summary API 呼び出しは base_url 配下に送られる
    ///   （録画ファイル本体は各ファイルの download_url から取得するため影響しない）
    pub fn with_api_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.api_base_url = base_url.into();
        self
    }

    /// 画面での選択から、ダウンロードの対象のファイルを解決する
    ///
    /// 録画リストを会議の順に、会議の中のファイルを順に見て、選ばれているものを残す。
    /// ファイルが選ばれているとは、その会議全体（`Selection::Meeting`）が選ばれているか、
    /// (その会議の UUID, そのファイルの `stable_id()`) の `Selection::File` が選ばれていること。
    ///
    /// # 事後条件
    /// - 結果は、録画リストの全ファイルを会議の順・ファイルの順に並べた列の部分列
    /// - 同じ (UUID, `stable_id()`) は 1 回だけ現れる（同じ会議が 2 回現れるリストや、
    ///   同じ会議の中の同じ `stable_id()` でも、最初の 1 件だけを残す）
    /// - 結果は、選択の並び順と重複に依らない
    /// - 選択が指す会議・ファイルがリストになければ、その選択は何も選ばない
    ///
    /// 対応する Lean のモデル: `formal/ZvmSpec/Selection.lean` の `resolve`
    fn resolve_selected_files<'a>(
        recordings: &'a RecordingSearchResponse,
        selected_recordings: &[Selection],
    ) -> Vec<(&'a MeetingRecording, &'a RecordingFile)> {
        log::info!(
            "[DL-DIAG] resolve_selected_files: {} selections, {} meetings",
            selected_recordings.len(),
            recordings.meetings.len()
        );

        let mut selected_meetings: HashSet<&str> = HashSet::new();
        let mut selected_files: HashSet<(&str, &str)> = HashSet::new();
        for selection in selected_recordings {
            match selection {
                Selection::Meeting { uuid } => {
                    selected_meetings.insert(uuid.as_str());
                }
                Selection::File {
                    meeting_uuid,
                    file_id,
                } => {
                    selected_files.insert((meeting_uuid.as_str(), file_id.as_str()));
                }
            }
        }

        let mut result = Vec::new();
        // 重複除去のキー。stable_id は会議の間で重複し得る（例: "auto_summary"）ので、UUID を含める
        let mut seen: HashSet<(&str, String)> = HashSet::new();
        let mut duplicates = 0usize;
        for meeting in &recordings.meetings {
            let whole_meeting = selected_meetings.contains(meeting.uuid.as_str());
            if whole_meeting {
                log::info!(
                    "[DL-DIAG] Meeting-level selection: uuid={}, {} files",
                    meeting.uuid,
                    meeting.recording_files.len()
                );
            }
            for file in &meeting.recording_files {
                let stable_id = file.stable_id();
                let individually =
                    selected_files.contains(&(meeting.uuid.as_str(), stable_id.as_str()));
                if !whole_meeting && !individually {
                    continue;
                }
                if !seen.insert((meeting.uuid.as_str(), stable_id.clone())) {
                    duplicates += 1;
                    continue;
                }
                if whole_meeting {
                    log::info!(
                        "[DL-DIAG]   file: type={}, stable_id={}, download_url_len={}",
                        file.file_type,
                        stable_id,
                        file.download_url.len()
                    );
                } else {
                    log::info!(
                        "[DL-DIAG] Individual file matched: uuid={}, stable_id={}",
                        meeting.uuid,
                        stable_id
                    );
                }
                result.push((meeting, file));
            }
        }

        log::info!(
            "[DL-DIAG] resolve result: {} files ({} duplicates skipped)",
            result.len(),
            duplicates
        );
        result
    }
}

/// ダウンロードのタスク ID（対象のファイルの `index` 番目。0 始まり）
///
/// 形式は `{index}:{UUID}-{stable_id}`。先頭の通し番号で、1 回のバッチの中では必ず一意になる
/// （UUID や識別子にどんな文字が含まれても衝突しない）。タスク ID は、ダウンロードの部品と
/// 進捗の集計で、ファイルを見分けるキーとしてだけ使う（中身を分解して使うコードはない）。
///
/// # 事後条件
/// - `index` が異なれば、結果は異なる（10 進の通し番号の後に、数字でない `:` が続くため）
///
/// 対応する Lean のモデル: `formal/ZvmSpec/Selection.lean` の `taskId`
fn task_id(index: usize, meeting: &MeetingRecording, file: &RecordingFile) -> String {
    format!("{index}:{}-{}", meeting.uuid, file.stable_id())
}

/// ダウンロードバッチ内の1ファイルの集計状態
struct TrackedFile {
    file_name: String,
    expected_bytes: Option<u64>,
    received_bytes: u64,
    finished: bool,
}

/// ダウンロードバッチの進捗集計（全体進捗スナップショットの元）
///
/// # 不変条件
/// - completed + skipped + failed + cancelled <= total_files
struct BatchTracker {
    files: HashMap<String, TrackedFile>,
    total_files: usize,
    completed: usize,
    skipped: usize,
    failed: usize,
    cancelled: usize,
    /// 全ファイルのサイズが既知か
    sizes_known: bool,
}

impl BatchTracker {
    fn new() -> Self {
        Self {
            files: HashMap::new(),
            total_files: 0,
            completed: 0,
            skipped: 0,
            failed: 0,
            cancelled: 0,
            sizes_known: true,
        }
    }

    /// 集計対象のファイルを追加する
    fn add(&mut self, key: &str, file_name: &str, expected_bytes: Option<u64>) {
        self.total_files += 1;
        if expected_bytes.is_none() {
            self.sizes_known = false;
        }
        self.files.insert(
            key.to_string(),
            TrackedFile {
                file_name: file_name.to_string(),
                expected_bytes,
                received_bytes: 0,
                finished: false,
            },
        );
    }

    fn file_name(&self, key: &str) -> String {
        self.files
            .get(key)
            .map(|f| f.file_name.clone())
            .unwrap_or_else(|| key.to_string())
    }

    fn expected_bytes(&self, key: &str) -> Option<u64> {
        self.files.get(key).and_then(|f| f.expected_bytes)
    }

    fn is_active(&self, key: &str) -> bool {
        self.files.get(key).is_some_and(|f| !f.finished)
    }

    fn set_received(&mut self, key: &str, bytes: u64) {
        if let Some(f) = self.files.get_mut(key) {
            if !f.finished {
                f.received_bytes = bytes;
            }
        }
    }

    /// ファイルを終了状態にする（進捗率の計算上は処理済みバイトとして扱う）
    fn finish(&mut self, key: &str) {
        if let Some(f) = self.files.get_mut(key) {
            if !f.finished {
                f.finished = true;
                f.received_bytes = f.expected_bytes.unwrap_or(f.received_bytes);
            }
        }
    }

    fn snapshot(&self) -> OverallProgressSnapshot {
        let total_bytes = if self.sizes_known {
            Some(self.files.values().filter_map(|f| f.expected_bytes).sum())
        } else {
            None
        };
        OverallProgressSnapshot {
            total_files: self.total_files,
            completed_files: self.completed,
            skipped_files: self.skipped,
            failed_files: self.failed,
            bytes_received: self.files.values().map(|f| f.received_bytes).sum(),
            total_bytes,
        }
    }
}

/// 一時ファイル(.part)に書き込んでから最終名へリネームする
///
/// # 副作用
/// - `<path>.part` の作成・削除、path の作成（既存なら置き換え）
///
/// # 事後条件
/// - Ok: path に bytes 全体が書かれている
/// - Err: path は変更されず、.part は残らない
async fn write_file_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part_path = DownloadComponent::part_path(path);
    let result = async {
        tokio::fs::write(&part_path, bytes).await?;
        tokio::fs::rename(&part_path, path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&part_path).await;
    }
    result
}

impl DownloadService for RealDownloadService {
    fn download_files(
        &self,
        token_provider: Arc<dyn TokenProvider>,
        recordings: &RecordingSearchResponse,
        selected_recordings: &[Selection],
        output_dir: &str,
        sender: UiSender,
        control: DownloadControl,
    ) -> Result<DownloadOutcome, Box<dyn std::error::Error + Send + Sync>> {
        let notify = |event: DownloadProgressEvent| {
            let _ = sender.send(AppMessage::DownloadProgress(event));
        };

        // 選択されたファイルを解決
        let files_to_download = Self::resolve_selected_files(recordings, selected_recordings);

        if files_to_download.is_empty() {
            return Ok(DownloadOutcome::Completed(vec![]));
        }

        // DownloadComponent用のタスク情報を事前に収集
        let output_dir = output_dir.to_string();
        let mut tasks: Vec<(String, String, String, Option<u64>)> = Vec::new();
        let mut summary_fallback_targets: Vec<(MeetingRecording, String)> = Vec::new();
        let mut tracker = BatchTracker::new();
        let mut skipped_no_url: Vec<String> = Vec::new();

        // バッチ内の全ファイル（SUMMARYフォールバック含む）で保存パスが衝突しないよう一括生成
        let file_paths = crate::generate_unique_file_paths(&files_to_download);

        for (index, ((meeting, file), file_name)) in
            files_to_download.iter().zip(file_paths).enumerate()
        {
            let task_id = task_id(index, meeting, file);
            if file.download_url.is_empty() {
                if file.file_type == RecordingFileType::Summary {
                    // SUMMARYファイルはMeeting Summary APIでフォールバック取得（サイズ不明）
                    log::info!("[DL-DIAG] SUMMARY file has empty download_url, will use Meeting Summary API: meeting_id={}", meeting.id);
                    tracker.add(&task_id, &file_name, None);
                    summary_fallback_targets.push(((*meeting).clone(), task_id));
                } else {
                    log::warn!(
                        "[DL-DIAG] Skipping file with empty download_url: {}: meeting='{}' ({})",
                        file.file_type,
                        meeting.topic,
                        meeting.start_time
                    );
                    tracker.add(&task_id, &file_name, Some(0));
                    tracker.finish(&task_id);
                    tracker.skipped += 1;
                    skipped_no_url.push(file_name);
                }
                continue;
            }
            // トークンはURLに付けず、各ファイルのダウンロード開始時に Authorization ヘッダーで送る
            let file_size = if file.file_size > 0 {
                Some(file.file_size)
            } else {
                None
            };
            log::info!(
                "[DL-DIAG] Task created: id={}, type={}, url_len={}",
                task_id,
                file.file_type,
                file.download_url.len()
            );
            tracker.add(&task_id, &file_name, file_size);
            tasks.push((task_id, file.download_url.clone(), file_name, file_size));
        }

        for file_name in &skipped_no_url {
            notify(DownloadProgressEvent::FileSkipped {
                file_name: file_name.clone(),
                reason: "no download URL".to_string(),
            });
        }
        notify(DownloadProgressEvent::Overall(tracker.snapshot()));

        // 共有ランタイムで非同期ダウンロードを実行
        let api_base_url = self.api_base_url.clone();
        self.runtime.block_on(async move {
            let mut completed_files: Vec<String> = Vec::new();

            // 出力ディレクトリを作成
            tokio::fs::create_dir_all(&output_dir).await.map_err(
                |e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) },
            )?;

            if !tasks.is_empty() {
                // DownloadComponent を設定
                let config = DownloadConfig {
                    output_directory: PathBuf::from(&output_dir),
                    ..DownloadConfig::default()
                };
                let mut component = DownloadComponent::new(config);
                component.set_token_provider(Arc::clone(&token_provider));
                component.set_control(control.clone());

                // イベントリスナーを設定（ワーカー側で進捗を100ms間隔に間引き、ここで受信済み分をまとめて処理する）
                let (event_tx, mut event_rx) =
                    tokio::sync::mpsc::unbounded_channel::<DownloadEvent>();
                component.set_event_listener(event_tx);

                for (task_id, download_url, file_name, file_size) in &tasks {
                    component
                        .add_download_task(
                            task_id.clone(),
                            download_url.clone(),
                            file_name.clone(),
                            *file_size,
                        )
                        .await
                        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) })?;
                }

                component
                    .start_downloads()
                    .await
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) })?;

                // 各タスクは終端イベントをちょうど1回送る（キャンセル時の未開始タスクも含む）
                let mut finished_tasks = 0usize;
                while finished_tasks < tasks.len() {
                    let Some(first) = event_rx.recv().await else {
                        break;
                    };
                    let mut events = vec![first];
                    while let Ok(event) = event_rx.try_recv() {
                        events.push(event);
                    }

                    // 進捗更新はタスクごとに最新の1件へまとめる
                    let mut progressed: Vec<String> = Vec::new();
                    for event in events {
                        match event {
                            DownloadEvent::TaskStarted { task_id } => {
                                notify(DownloadProgressEvent::FileStarted {
                                    file_name: tracker.file_name(&task_id),
                                    total_bytes: tracker.expected_bytes(&task_id),
                                });
                            }
                            DownloadEvent::ProgressUpdate { task_id, progress } => {
                                tracker.set_received(&task_id, progress.downloaded_bytes);
                                if !progressed.contains(&task_id) {
                                    progressed.push(task_id);
                                }
                            }
                            DownloadEvent::TaskRetrying {
                                task_id,
                                attempt,
                                delay,
                                error,
                            } => {
                                tracker.set_received(&task_id, 0);
                                notify(DownloadProgressEvent::FileRetrying {
                                    file_name: tracker.file_name(&task_id),
                                    attempt,
                                    delay,
                                    error,
                                });
                            }
                            DownloadEvent::TaskCompleted {
                                task_id,
                                output_path,
                            } => {
                                finished_tasks += 1;
                                tracker.finish(&task_id);
                                tracker.completed += 1;
                                let path = output_path.to_string_lossy().to_string();
                                completed_files.push(path.clone());
                                notify(DownloadProgressEvent::FileCompleted {
                                    file_name: tracker.file_name(&task_id),
                                    path,
                                });
                            }
                            DownloadEvent::TaskSkipped {
                                task_id,
                                output_path,
                            } => {
                                finished_tasks += 1;
                                tracker.finish(&task_id);
                                tracker.skipped += 1;
                                completed_files.push(output_path.to_string_lossy().to_string());
                                notify(DownloadProgressEvent::FileSkipped {
                                    file_name: tracker.file_name(&task_id),
                                    reason: "already downloaded".to_string(),
                                });
                            }
                            DownloadEvent::TaskFailed { task_id, error } => {
                                finished_tasks += 1;
                                tracker.finish(&task_id);
                                tracker.failed += 1;
                                notify(DownloadProgressEvent::FileFailed {
                                    file_name: tracker.file_name(&task_id),
                                    error,
                                });
                            }
                            DownloadEvent::TaskCancelled { task_id } => {
                                finished_tasks += 1;
                                tracker.finish(&task_id);
                                tracker.cancelled += 1;
                            }
                            // 処理中だったタスクの終端イベントは届かないため、待たずにバッチを失敗で終える
                            // （残りのワーカーは component の破棄時に中断される）
                            DownloadEvent::WorkerPanicked { worker_id, message } => {
                                let _ = component.stop_downloads().await;
                                return Err(format!(
                                    "Download worker {} stopped unexpectedly: {}",
                                    worker_id, message
                                )
                                .into());
                            }
                        }
                    }
                    for task_id in progressed {
                        if let Some(file) = tracker.files.get(&task_id).filter(|f| !f.finished) {
                            notify(DownloadProgressEvent::FileProgress {
                                file_name: file.file_name.clone(),
                                bytes_received: file.received_bytes,
                                total_bytes: file.expected_bytes,
                            });
                        }
                    }
                    notify(DownloadProgressEvent::Overall(tracker.snapshot()));
                }

                // シャットダウン
                let _ = component.stop_downloads().await;
            }

            // Meeting Summary APIフォールバック処理（一時停止・キャンセルに従う）
            if !summary_fallback_targets.is_empty() && !control.is_cancelled() {
                notify(DownloadProgressEvent::Notice(format!(
                    "Fetching {} AI summary(ies) via Meeting Summary API...",
                    summary_fallback_targets.len()
                )));

                let api = ApiComponent::new(ApiConfig {
                    base_url: api_base_url,
                    ..ApiConfig::default()
                })
                .with_token_provider(Arc::clone(&token_provider));

                for (meeting, key) in &summary_fallback_targets {
                    if control.wait_while_paused().await.is_err() {
                        break;
                    }
                    let file_name = tracker.file_name(key);
                    notify(DownloadProgressEvent::FileStarted {
                        file_name: file_name.clone(),
                        total_bytes: None,
                    });

                    let lookup = tokio::select! {
                        biased;
                        _ = control.cancelled() => break,
                        lookup = api.get_meeting_summary(&meeting.uuid) => lookup,
                    };
                    let output_path = PathBuf::from(&output_dir).join(&file_name);
                    let result: Result<String, String> = match lookup {
                        Ok(MeetingSummaryLookup::Available(summary)) => {
                            match serde_json::to_string_pretty(&summary) {
                                Ok(json) => write_file_atomically(&output_path, json.as_bytes())
                                    .await
                                    .map(|_| output_path.to_string_lossy().to_string())
                                    .map_err(|e| format!("Failed to save AI summary: {}", e)),
                                Err(e) => Err(format!("Failed to serialize AI summary: {}", e)),
                            }
                        }
                        Ok(MeetingSummaryLookup::NotAvailable) => {
                            log::info!("No AI summary available for meeting_id={}", meeting.id);
                            tracker.finish(key);
                            tracker.skipped += 1;
                            notify(DownloadProgressEvent::FileSkipped {
                                file_name,
                                reason: "AI summary not available".to_string(),
                            });
                            notify(DownloadProgressEvent::Overall(tracker.snapshot()));
                            continue;
                        }
                        Ok(MeetingSummaryLookup::Forbidden) => Err(
                            "AI summary access forbidden (HTTP 403). Check that the Zoom app has the meeting:read scope."
                                .to_string(),
                        ),
                        Err(e) => Err(format!("AI summary fetch failed: {}", e)),
                    };
                    tracker.finish(key);
                    match result {
                        Ok(path) => {
                            tracker.completed += 1;
                            completed_files.push(path.clone());
                            notify(DownloadProgressEvent::FileCompleted { file_name, path });
                        }
                        Err(error) => {
                            log::warn!("AI summary for meeting_id={} failed: {}", meeting.id, error);
                            tracker.failed += 1;
                            notify(DownloadProgressEvent::FileFailed { file_name, error });
                        }
                    }
                    notify(DownloadProgressEvent::Overall(tracker.snapshot()));
                }
            }

            // キャンセルで処理されなかったAI要約も「キャンセル」として数える
            for (_, key) in &summary_fallback_targets {
                if tracker.is_active(key) {
                    tracker.finish(key);
                    tracker.cancelled += 1;
                }
            }

            if tracker.cancelled > 0 {
                Ok(DownloadOutcome::Cancelled(completed_files))
            } else {
                Ok(DownloadOutcome::Completed(completed_files))
            }
        })?
    }
}

// サービスコンテナ - 全サービスをまとめて保持
pub struct AppServices {
    pub config_service: Box<dyn ConfigService>,
    pub auth_service: Arc<dyn AuthService>,
    pub recording_service: Arc<dyn RecordingService>,
    pub browser_launcher: Box<dyn BrowserLauncher>,
    pub download_service: Arc<dyn DownloadService>,
}

impl Default for AppServices {
    /// 本番サービス一式を作成する
    ///
    /// # 副作用
    /// - 認証・録画取得・ダウンロードで共有する tokio ランタイムを1つ起動する
    ///
    /// # 事後条件
    /// - 非同期処理を行うサービスはすべて同じ ServiceRuntime を共有する
    /// - ランタイムは最後のサービスが破棄されたとき、処理の終了を待たずに停止する
    ///
    /// # パニック
    /// - OS がランタイムのスレッドを起動できない場合（起動時の致命的な資源不足）
    fn default() -> Self {
        let runtime = Arc::new(
            ServiceRuntime::new().expect("failed to start the tokio runtime for the service layer"),
        );
        Self {
            config_service: Box::new(RealConfigService),
            auth_service: Arc::new(RealAuthService::new(Arc::clone(&runtime))),
            recording_service: Arc::new(RealRecordingService::new(Arc::clone(&runtime))),
            browser_launcher: Box::new(RealBrowserLauncher),
            download_service: Arc::new(RealDownloadService::new(runtime)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::api::{RecordingFile, RecordingFileType};

    fn make_meeting(uuid: &str, files: Vec<RecordingFile>) -> MeetingRecording {
        MeetingRecording {
            uuid: uuid.to_string(),
            id: 123,
            account_id: String::new(),
            host_id: "host1".to_string(),
            topic: "Test Meeting".to_string(),
            meeting_type: 2,
            start_time: "2025-01-01T00:00:00Z".to_string(),
            timezone: String::new(),
            duration: 60,
            total_size: 0,
            recording_count: 0,
            recording_files: files,
        }
    }

    /// 会議全体の選択
    fn meeting_sel(uuid: &str) -> Selection {
        Selection::Meeting {
            uuid: uuid.to_string(),
        }
    }

    /// 個別ファイルの選択
    fn file_sel(uuid: &str, file_id: &str) -> Selection {
        Selection::File {
            meeting_uuid: uuid.to_string(),
            file_id: file_id.to_string(),
        }
    }

    fn make_file(id: &str, file_type: RecordingFileType, download_url: &str) -> RecordingFile {
        RecordingFile {
            id: id.to_string(),
            meeting_id: String::new(),
            recording_start: String::new(),
            recording_end: String::new(),
            file_type,
            file_extension: String::new(),
            file_size: 1000,
            play_url: None,
            download_url: download_url.to_string(),
            status: String::new(),
            recording_type: String::new(),
        }
    }

    #[test]
    fn test_split_into_monthly_chunks_within_one_month() {
        let from = NaiveDate::from_ymd_opt(2025, 1, 5).unwrap();
        let to = NaiveDate::from_ymd_opt(2025, 1, 20).unwrap();
        let chunks = split_into_monthly_chunks(from, to);
        // 1ヶ月以内なら1チャンク、toに+1日
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].0, from);
        assert_eq!(chunks[0].1, NaiveDate::from_ymd_opt(2025, 1, 21).unwrap());
    }

    #[test]
    fn test_split_into_monthly_chunks_exact_one_month() {
        let from = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let to = NaiveDate::from_ymd_opt(2025, 1, 31).unwrap();
        let chunks = split_into_monthly_chunks(from, to);
        // 1月1日〜1月31日 → 1チャンク（翌月1日 = 2/1 > to なので最後のチャンク）
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].0, from);
        assert_eq!(chunks[0].1, NaiveDate::from_ymd_opt(2025, 2, 1).unwrap());
    }

    #[test]
    fn test_split_into_monthly_chunks_multi_month() {
        let from = NaiveDate::from_ymd_opt(2025, 12, 1).unwrap();
        let to = NaiveDate::from_ymd_opt(2026, 2, 27).unwrap();
        let chunks = split_into_monthly_chunks(from, to);
        // 3チャンク: 12/1-1/1, 1/1-2/1, 2/1-2/28
        assert_eq!(chunks.len(), 3);
        assert_eq!(
            chunks[0],
            (
                NaiveDate::from_ymd_opt(2025, 12, 1).unwrap(),
                NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            )
        );
        assert_eq!(
            chunks[1],
            (
                NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
                NaiveDate::from_ymd_opt(2026, 2, 1).unwrap(),
            )
        );
        assert_eq!(
            chunks[2],
            (
                NaiveDate::from_ymd_opt(2026, 2, 1).unwrap(),
                NaiveDate::from_ymd_opt(2026, 2, 28).unwrap(),
            )
        );
    }

    #[test]
    fn test_split_into_monthly_chunks_year_boundary() {
        let from = NaiveDate::from_ymd_opt(2025, 11, 15).unwrap();
        let to = NaiveDate::from_ymd_opt(2026, 1, 10).unwrap();
        let chunks = split_into_monthly_chunks(from, to);
        // 3チャンク: 11/15-12/1, 12/1-1/1, 1/1-1/11
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].0, NaiveDate::from_ymd_opt(2025, 11, 15).unwrap());
        assert_eq!(chunks[0].1, NaiveDate::from_ymd_opt(2025, 12, 1).unwrap());
        assert_eq!(chunks[1].0, NaiveDate::from_ymd_opt(2025, 12, 1).unwrap());
        assert_eq!(chunks[1].1, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert_eq!(chunks[2].0, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert_eq!(chunks[2].1, NaiveDate::from_ymd_opt(2026, 1, 11).unwrap());
    }

    #[test]
    fn test_split_into_monthly_chunks_same_day() {
        let date = NaiveDate::from_ymd_opt(2025, 6, 15).unwrap();
        let chunks = split_into_monthly_chunks(date, date);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].0, date);
        assert_eq!(chunks[0].1, NaiveDate::from_ymd_opt(2025, 6, 16).unwrap());
    }

    #[test]
    fn test_resolve_selected_files_meeting_level_includes_summary() {
        let summary_file = make_file("", RecordingFileType::Summary, "");
        let mp4_file = make_file(
            "file1",
            RecordingFileType::MP4,
            "https://example.com/video.mp4",
        );

        let meeting = make_meeting("uuid-1", vec![mp4_file, summary_file]);
        let recordings = RecordingSearchResponse {
            from: "2025-01-01".to_string(),
            to: "2025-01-31".to_string(),
            page_count: 1,
            page_size: 30,
            total_records: 1,
            next_page_token: None,
            meetings: vec![meeting],
        };

        let selected = vec![meeting_sel("uuid-1")];
        let result = RealDownloadService::resolve_selected_files(&recordings, &selected);

        // ミーティング全体選択ではSUMMARYファイルも含まれる
        assert_eq!(result.len(), 2);
        let types: Vec<_> = result.iter().map(|(_, f)| &f.file_type).collect();
        assert!(types.contains(&&RecordingFileType::Summary));
        assert!(types.contains(&&RecordingFileType::MP4));
    }

    #[test]
    fn test_resolve_selected_files_individual_summary() {
        let summary_file = make_file("", RecordingFileType::Summary, "");
        let mp4_file = make_file(
            "file1",
            RecordingFileType::MP4,
            "https://example.com/video.mp4",
        );

        let meeting = make_meeting("uuid-1", vec![mp4_file, summary_file]);
        let recordings = RecordingSearchResponse {
            from: "2025-01-01".to_string(),
            to: "2025-01-31".to_string(),
            page_count: 1,
            page_size: 30,
            total_records: 1,
            next_page_token: None,
            meetings: vec![meeting],
        };

        // (uuid-1, auto_summary) でSUMMARYファイルを個別選択
        let selected = vec![file_sel("uuid-1", "auto_summary")];
        let result = RealDownloadService::resolve_selected_files(&recordings, &selected);

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].1.file_type, RecordingFileType::Summary);
        assert_eq!(result[0].1.stable_id(), "auto_summary");
    }

    /// 回帰テスト: 重複選択は1件に集約され、別ミーティングの同一stable_idは両方残ること。
    /// 結果は録画リストの順（会議の順・ファイルの順）で、選択の並び順によらないこと
    #[test]
    fn test_resolve_selected_files_dedup_keyed_by_meeting_and_stable_id() {
        let mp4_a = make_file(
            "file-a",
            RecordingFileType::MP4,
            "https://example.com/a.mp4",
        );
        let summary_a = make_file("", RecordingFileType::Summary, "");
        let summary_b = make_file("", RecordingFileType::Summary, "");
        let recordings = RecordingSearchResponse {
            from: "2025-01-01".to_string(),
            to: "2025-01-31".to_string(),
            page_count: 1,
            page_size: 30,
            total_records: 2,
            next_page_token: None,
            meetings: vec![
                make_meeting("uuid-a", vec![mp4_a, summary_a]),
                make_meeting("uuid-b", vec![summary_b]),
            ],
        };

        // ミーティング全体選択と個別選択を非隣接に混在させる（HashSet由来の任意順を模擬）
        let mut selected = vec![
            file_sel("uuid-a", "file-a"),
            file_sel("uuid-b", "auto_summary"),
            meeting_sel("uuid-a"),
            file_sel("uuid-a", "auto_summary"),
        ];
        let keys = |selected: &[Selection]| -> Vec<(String, String)> {
            RealDownloadService::resolve_selected_files(&recordings, selected)
                .iter()
                .map(|(m, f)| (m.uuid.clone(), f.stable_id()))
                .collect()
        };
        let expected = vec![
            ("uuid-a".to_string(), "file-a".to_string()),
            ("uuid-a".to_string(), "auto_summary".to_string()),
            ("uuid-b".to_string(), "auto_summary".to_string()),
        ];
        assert_eq!(keys(&selected), expected);
        selected.reverse();
        assert_eq!(keys(&selected), expected);
    }

    /// AI要約の保存は .part 経由で行い、既存ファイルを置き換え、一時ファイルを残さない
    #[test]
    fn test_write_file_atomically_replaces_and_leaves_no_part() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("summary.json");
        let rt = tokio::runtime::Runtime::new().unwrap();

        rt.block_on(write_file_atomically(&path, b"{\"v\":1}"))
            .unwrap();
        rt.block_on(write_file_atomically(&path, b"{\"v\":2}"))
            .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"{\"v\":2}");
        assert!(!DownloadComponent::part_path(&path).exists());
    }

    /// 全体進捗はサイズが全て既知ならバイト数、未知を含むならファイル数で集計される
    #[test]
    fn test_batch_tracker_snapshot() {
        let mut tracker = BatchTracker::new();
        tracker.add("a", "a.mp4", Some(100));
        tracker.add("b", "b.mp4", Some(300));
        tracker.set_received("a", 40);
        let snap = tracker.snapshot();
        assert_eq!(snap.total_bytes, Some(400));
        assert_eq!(snap.bytes_received, 40);
        assert_eq!(snap.fraction(), 0.1);

        tracker.finish("a");
        tracker.completed += 1;
        let snap = tracker.snapshot();
        assert_eq!(snap.bytes_received, 100);
        assert_eq!(snap.completed_files, 1);

        tracker.add("s", "summary.json", None);
        let snap = tracker.snapshot();
        assert_eq!(snap.total_bytes, None);
        assert!((snap.fraction() - 1.0 / 3.0).abs() < 1e-6);
    }

    mod http {
        use super::*;
        use crate::components::auth::StaticTokenProvider;
        use oauth2::{PkceCodeChallenge, PkceCodeVerifier};
        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, MockServer, Request, ResponseTemplate};

        /// サービスは ServiceRuntime をブロッキングで使うため、モックサーバー用のランタイムを別に用意する
        fn start_server(rt: &tokio::runtime::Runtime) -> MockServer {
            rt.block_on(MockServer::start())
        }

        fn query_param(url: &str, key: &str) -> Option<String> {
            url::Url::parse(url)
                .unwrap()
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        }

        fn auth_service_for(server: &MockServer, dir: &std::path::Path) -> RealAuthService {
            RealAuthService::with_storage_dir_and_endpoints(
                Arc::new(ServiceRuntime::new().unwrap()),
                dir,
                format!("{}/oauth/authorize", server.uri()),
                format!("{}/oauth/token", server.uri()),
            )
        }

        /// RFC 7636 Appendix B のテストベクタで challenge 計算を検証する
        #[test]
        fn test_pkce_s256_reference_vector() {
            let verifier =
                PkceCodeVerifier::new("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string());
            assert_eq!(
                PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str(),
                "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
            );
        }

        /// 交換時に送る code_verifier が認可URLの code_challenge と対応し、
        /// リダイレクトURL全体の貼り付け（state検証あり）を受け付けること
        #[test]
        fn test_exchange_uses_verifier_matching_auth_url_challenge() {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let server = start_server(&rt);
            rt.block_on(
                Mock::given(method("POST"))
                    .and(path("/oauth/token"))
                    .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                        "access_token": "at_1",
                        "token_type": "bearer",
                        "refresh_token": "rt_1",
                        "expires_in": 3599
                    })))
                    .expect(1)
                    .mount(&server),
            );
            let dir = tempfile::tempdir().unwrap();
            let service = auth_service_for(&server, dir.path());

            let auth_url = service.generate_auth_url("cid", "csecret").unwrap();
            let challenge = query_param(&auth_url, "code_challenge").unwrap();
            let state = query_param(&auth_url, "state").unwrap();
            assert_eq!(
                query_param(&auth_url, "code_challenge_method").as_deref(),
                Some("S256")
            );
            let scopes = query_param(&auth_url, "scope").unwrap();
            for scope in ["recording:read", "user:read", "meeting:read"] {
                assert!(scopes.split(' ').any(|s| s == scope), "{}", scopes);
            }

            let mut redirect = url::Url::parse("http://localhost:8080/callback").unwrap();
            redirect
                .query_pairs_mut()
                .append_pair("code", "the_code")
                .append_pair("state", &state);
            let session = service
                .exchange_code_for_token("cid", "csecret", redirect.as_str())
                .unwrap();

            let requests = rt.block_on(server.received_requests()).unwrap();
            assert_eq!(requests.len(), 1);
            let form: std::collections::HashMap<String, String> =
                url::form_urlencoded::parse(&requests[0].body)
                    .into_owned()
                    .collect();
            assert_eq!(form.get("code").map(String::as_str), Some("the_code"));
            assert_eq!(
                form.get("grant_type").map(String::as_str),
                Some("authorization_code")
            );
            let verifier = PkceCodeVerifier::new(form.get("code_verifier").unwrap().clone());
            assert_eq!(
                PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str(),
                challenge
            );

            assert_eq!(rt.block_on(session.access_token()).unwrap(), "at_1");
            assert!(dir.path().join("auth_token.encrypted").exists());
            rt.block_on(server.verify());
        }

        /// state が一致しないリダイレクトURLは拒否され、トークン交換は行われない
        #[test]
        fn test_exchange_rejects_state_mismatch() {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let server = start_server(&rt);
            rt.block_on(
                Mock::given(method("POST"))
                    .respond_with(ResponseTemplate::new(500))
                    .expect(0)
                    .mount(&server),
            );
            let dir = tempfile::tempdir().unwrap();
            let service = auth_service_for(&server, dir.path());

            service.generate_auth_url("cid", "csecret").unwrap();
            let result = service.exchange_code_for_token(
                "cid",
                "csecret",
                "http://localhost:8080/callback?code=c&state=forged",
            );
            let err = result.expect_err("state mismatch must be rejected");
            assert!(err.to_string().contains("state mismatch"), "{}", err);
            rt.block_on(server.verify());
        }

        /// アクセストークンクエリパラメータを含まないリクエストにマッチする
        struct NoAccessTokenQuery;
        impl wiremock::Match for NoAccessTokenQuery {
            fn matches(&self, request: &Request) -> bool {
                !request.url.query_pairs().any(|(k, _)| k == "access_token")
            }
        }

        /// ダウンロードは Authorization ヘッダーで認証し、URLに access_token を付けないこと
        #[test]
        fn test_download_sends_bearer_header_without_access_token_query() {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let server = start_server(&rt);
            rt.block_on(
                Mock::given(method("GET"))
                    .and(path("/rec/download/abc"))
                    .and(header("authorization", "Bearer secret-token"))
                    .and(NoAccessTokenQuery)
                    .respond_with(ResponseTemplate::new(200).set_body_bytes(b"0123456789".to_vec()))
                    .expect(1)
                    .mount(&server),
            );
            let mut file = make_file(
                "file1",
                RecordingFileType::MP4,
                &format!("{}/rec/download/abc?type=mp4", server.uri()),
            );
            file.file_size = 10;
            let recordings = RecordingSearchResponse {
                from: "2025-01-01".to_string(),
                to: "2025-01-31".to_string(),
                page_count: 1,
                page_size: 30,
                total_records: 1,
                next_page_token: None,
                meetings: vec![make_meeting("uuid-1", vec![file])],
            };
            let out = tempfile::tempdir().unwrap();
            let (tx, _rx) = std::sync::mpsc::channel();

            let outcome = RealDownloadService::new(Arc::new(ServiceRuntime::new().unwrap()))
                .download_files(
                    Arc::new(StaticTokenProvider::new("secret-token")),
                    &recordings,
                    &[Selection::Meeting {
                        uuid: "uuid-1".to_string(),
                    }],
                    out.path().to_str().unwrap(),
                    UiSender::new(tx),
                    DownloadControl::new(),
                )
                .unwrap();
            let DownloadOutcome::Completed(files) = outcome else {
                panic!("unexpected outcome: {:?}", outcome);
            };

            assert_eq!(files.len(), 1, "{:?}", files);
            let requests = rt.block_on(server.received_requests()).unwrap();
            assert_eq!(requests.len(), 1);
            assert!(!requests[0].url.as_str().contains("secret-token"));
            assert_eq!(
                query_param(requests[0].url.as_str(), "type").as_deref(),
                Some("mp4")
            );
            rt.block_on(server.verify());
        }

        /// トークン取得時にパニックする認証セッション（ワーカータスク内のパニックを再現する）
        #[derive(Debug)]
        struct PanickingTokenProvider;

        #[async_trait::async_trait]
        impl TokenProvider for PanickingTokenProvider {
            async fn access_token(&self) -> crate::errors::AppResult<String> {
                panic!("injected token provider panic");
            }

            async fn refresh_after_unauthorized(
                &self,
                _rejected_token: &str,
            ) -> crate::errors::AppResult<String> {
                panic!("injected token provider panic");
            }
        }

        /// 回帰テスト: ダウンロードワーカーがパニックしてもバッチは停止せず、エラーで終わること
        #[test]
        fn test_download_worker_panic_ends_batch_with_error() {
            let mut file = make_file(
                "file1",
                RecordingFileType::MP4,
                "http://127.0.0.1:9/rec/download/never-requested",
            );
            file.file_size = 10;
            let recordings = RecordingSearchResponse {
                from: "2025-01-01".to_string(),
                to: "2025-01-31".to_string(),
                page_count: 1,
                page_size: 30,
                total_records: 1,
                next_page_token: None,
                meetings: vec![make_meeting("uuid-1", vec![file])],
            };
            let out = tempfile::tempdir().unwrap();
            let out_path = out.path().to_str().unwrap().to_string();
            let service = RealDownloadService::new(Arc::new(ServiceRuntime::new().unwrap()));

            // 停止した場合でもテストが終わるよう、別スレッドで実行して結果を待つ
            let (done_tx, done_rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let (tx, _rx) = std::sync::mpsc::channel();
                let result = service.download_files(
                    Arc::new(PanickingTokenProvider),
                    &recordings,
                    &[Selection::Meeting {
                        uuid: "uuid-1".to_string(),
                    }],
                    &out_path,
                    UiSender::new(tx),
                    DownloadControl::new(),
                );
                let _ = done_tx.send(result.map_err(|e| e.to_string()));
            });

            let result = done_rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("download batch hung after a worker panic");
            let error = result.expect_err("a worker panic must fail the batch");
            assert!(error.contains("stopped unexpectedly"), "{}", error);
            assert!(error.contains("injected token provider panic"), "{}", error);
        }
    }

    /// 非同期コンテキスト内からの呼び出しはランタイムを入れ子にせず、パニックせずにエラーを返す
    #[test]
    fn test_service_runtime_rejects_nested_block_on() {
        let service_runtime = ServiceRuntime::new().unwrap();
        let outer = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let result = outer.block_on(async { service_runtime.block_on(async { 1 }) });
        assert!(result.is_err());
        assert_eq!(service_runtime.block_on(async { 1 }).unwrap(), 1);
    }

    /// 処理中のタスクが残っていても、ランタイムの破棄は待たずに戻ること
    #[test]
    fn test_service_runtime_drop_does_not_wait_for_running_tasks() {
        let service_runtime = ServiceRuntime::new().unwrap();
        service_runtime
            .block_on(async {
                tokio::spawn(async {
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await
                });
                tokio::task::spawn_blocking(|| {
                    std::thread::sleep(std::time::Duration::from_secs(60))
                });
            })
            .unwrap();
        let started = std::time::Instant::now();
        drop(service_runtime);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    /// Lean のモデル（`ZvmSpec.Chunks.splitDates`）が計算した表との照合
    ///
    /// 表: `formal/vectors/monthly_chunks.tsv`（`cd formal && lake exe vectors` で再生成。手で編集しない）
    #[test]
    fn split_into_monthly_chunks_matches_lean_model() {
        const TSV: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/formal/vectors/monthly_chunks.tsv"
        ));
        let parse_date = |line_no: usize, s: &str| {
            NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .unwrap_or_else(|e| panic!("{line_no} 行目: 日付が不正です: {s:?} ({e})"))
        };
        let mut checked = 0usize;
        for (i, line) in TSV.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let line_no = i + 1;
            let cols: Vec<&str> = line.split('\t').collect();
            assert_eq!(cols.len(), 3, "{line_no} 行目: 列数が不正です: {cols:?}");
            let from = parse_date(line_no, cols[0]);
            let to = parse_date(line_no, cols[1]);
            // 実装の結果を表と同じ書式（`開始..終了` を `,` で連結、空なら `-`）にして比べる
            let chunks = split_into_monthly_chunks(from, to);
            let actual = if chunks.is_empty() {
                "-".to_string()
            } else {
                chunks
                    .iter()
                    .map(|(a, b)| format!("{a}..{b}"))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            assert_eq!(
                actual, cols[2],
                "{line_no} 行目: from={from} to={to}\n  実装: {actual}\n  表  : {}",
                cols[2]
            );
            checked += 1;
        }
        assert!(checked >= 2700, "照合したケースが少なすぎます: {checked}");
    }

    /// Lean のモデル（`ZvmSpec.Selection.resolve`、`ZvmSpec.Selection.taskIds`）が計算した表との照合
    ///
    /// 表: `formal/vectors/selection_resolve.tsv`（`cd formal && lake exe vectors` で再生成。手で編集しない）
    ///
    /// 結果は、順序と重複除去を含めて比べる。タスク ID は、解決した i 番目のファイルに `task_id(i, …)` を
    /// 適用した結果と比べる。会議のファイルの識別子は空でないものだけを使う
    /// （`id` が空でなければ `stable_id()` は `id` をそのまま返す。空の識別子は、選択の側にだけ現れる）。
    #[test]
    fn resolve_selected_files_matches_lean_model() {
        const TSV: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/formal/vectors/selection_resolve.tsv"
        ));
        let mut checked = 0usize;
        let mut non_empty = 0usize;
        for (i, line) in TSV.lines().enumerate() {
            // 空の UUID や空の識別子も入力にあるので、行は切り詰めない
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line_no = i + 1;
            let cols: Vec<&str> = line.split('\t').collect();
            assert_eq!(cols.len(), 4, "{line_no} 行目: 列数が不正です: {cols:?}");
            // 会議のリスト: `;` 区切り（空のリストは `_`）。1 会議は `UUID=識別子,識別子,…`
            let meetings: Vec<MeetingRecording> = if cols[0] == "_" {
                Vec::new()
            } else {
                cols[0]
                    .split(';')
                    .map(|m| {
                        let (uuid, files) = m.split_once('=').unwrap_or_else(|| {
                            panic!("{line_no} 行目: 会議の書式が不正です: {m:?}")
                        });
                        let files = if files.is_empty() {
                            Vec::new()
                        } else {
                            files
                                .split(',')
                                .map(|id| {
                                    assert!(!id.is_empty(), "{line_no} 行目: 識別子が空です");
                                    make_file(id, RecordingFileType::MP4, "https://example.com/x")
                                })
                                .collect()
                        };
                        make_meeting(uuid, files)
                    })
                    .collect()
            };
            // 選択のリスト: `,` 区切り（空のリストは `_`）。会議全体は `M:UUID`、個別ファイルは `F:UUID=識別子`
            let selected: Vec<Selection> = if cols[1] == "_" {
                Vec::new()
            } else {
                cols[1]
                    .split(',')
                    .map(|sel| {
                        if let Some(uuid) = sel.strip_prefix("M:") {
                            meeting_sel(uuid)
                        } else if let Some((uuid, file_id)) =
                            sel.strip_prefix("F:").and_then(|rest| rest.split_once('='))
                        {
                            file_sel(uuid, file_id)
                        } else {
                            panic!("{line_no} 行目: 選択の書式が不正です: {sel:?}")
                        }
                    })
                    .collect()
            };
            let recordings = RecordingSearchResponse {
                from: "2025-01-01".to_string(),
                to: "2025-01-31".to_string(),
                page_count: 1,
                page_size: 30,
                total_records: meetings.len() as u32,
                next_page_token: None,
                meetings,
            };
            // 実装の結果を表と同じ書式（`;` で連結、空なら `_`）にして比べる
            let join = |items: Vec<String>| {
                if items.is_empty() {
                    "_".to_string()
                } else {
                    items.join(";")
                }
            };
            let resolved = RealDownloadService::resolve_selected_files(&recordings, &selected);
            let actual = join(
                resolved
                    .iter()
                    .map(|(m, f)| format!("{}={}", m.uuid, f.stable_id()))
                    .collect(),
            );
            assert_eq!(
                actual, cols[2],
                "{line_no} 行目: 会議={:?} 選択={:?}\n  実装: {actual}\n  表  : {}",
                cols[0], cols[1], cols[2]
            );
            let actual_ids = join(
                resolved
                    .iter()
                    .enumerate()
                    .map(|(index, (m, f))| task_id(index, m, f))
                    .collect(),
            );
            assert_eq!(
                actual_ids, cols[3],
                "{line_no} 行目（タスク ID）: 会議={:?} 選択={:?}\n  実装: {actual_ids}\n  表  : {}",
                cols[0], cols[1], cols[3]
            );
            checked += 1;
            if cols[2] != "_" {
                non_empty += 1;
            }
        }
        assert!(checked >= 3000, "照合したケースが少なすぎます: {checked}");
        assert!(
            non_empty >= 1500,
            "結果が空でないケースが少なすぎます: {non_empty}"
        );
    }

    /// 項目 11（修正済み）: 選択キーのあいまいさ。同じ入力で、直した後の挙動を確かめる回帰テスト。
    ///
    /// - 元の反例: 選択を文字列のキー（会議全体は `meeting.uuid`、個別ファイルは
    ///   `format!("{}-{}", meeting.uuid, file.stable_id())`）で持っていて、`resolve_selected_files` は、
    ///   キーが `UUID-` で始まれば残りを識別子として探していた。区切りの `-` が UUID の中にも現れ得るので、
    ///   会議 A（uuid `a`、ファイル id `b-c` と `b`）と会議 B（uuid `a-b`、ファイル id `c`）で、
    ///   B のファイル `c` だけを選ぶ（キー `a-b-c`）と A の `b-c` も対象に入り、B 全体を選ぶ（キー `a-b`）と
    ///   A の `b` も対象に入った。同じ入力で、2 つのファイルのタスク ID（`format!("{}-{}", uuid, stable_id)`）も
    ///   同じ `a-b-c` になった（`add_download_task` の事前条件「task_id は一意」が破れる）。
    /// - 直した箇所: 選択を型 `Selection`（`src/services.rs`）にした（GUI の `selected_recordings`、
    ///   `DownloadService::download_files` の引数）。`resolve_selected_files` は、録画リストを順に見て、
    ///   会議全体の選択か、(UUID, `stable_id()`) の組の選択と一致するファイルを残す。
    ///   タスク ID は通し番号を含む `task_id`（`{index}:{UUID}-{stable_id}`）にした。
    /// - Lean（`formal/ZvmSpec/Selection.lean`）: 仮定なしで、対象は選んだものとちょうど一致する（`resolve_exact`）、
    ///   タスク ID は互いに異なる（`taskIds_nodup`）。同じ入力での結果は `ex_file_only`・`ex_meeting_only`・
    ///   `ex_taskIds_differ`。直す前の定理（削除した）: `fileKey_ambiguous`・`meetingKey_ambiguous`・
    ///   `resolve_not_exact`・`taskIds_collide`。
    #[test]
    fn fixed_selection_key_unambiguous() {
        let file = |id: &str| make_file(id, RecordingFileType::MP4, "https://example.com/x");
        let meetings = vec![
            make_meeting("a", vec![file("b-c"), file("b")]),
            make_meeting("a-b", vec![file("c")]),
        ];
        let recordings = RecordingSearchResponse {
            from: "2025-01-01".to_string(),
            to: "2025-01-31".to_string(),
            page_count: 1,
            page_size: 30,
            total_records: meetings.len() as u32,
            next_page_token: None,
            meetings,
        };
        let keys = |selected: &[Selection]| {
            RealDownloadService::resolve_selected_files(&recordings, selected)
                .iter()
                .map(|(m, f)| (m.uuid.clone(), f.stable_id()))
                .collect::<Vec<_>>()
        };
        let pair = |u: &str, f: &str| (u.to_string(), f.to_string());

        // (1) 会議 B のファイル `c` だけを選ぶと、対象はそのファイルだけ
        assert_eq!(keys(&[file_sel("a-b", "c")]), vec![pair("a-b", "c")]);

        // (2) 会議 B 全体を選ぶと、対象は会議 B のファイルだけ
        assert_eq!(keys(&[meeting_sel("a-b")]), vec![pair("a-b", "c")]);

        // 個別ファイルの選択は (UUID, 識別子) の組で一致する。別の会議にある識別子を指しても、何も選ばない
        assert_eq!(keys(&[file_sel("a", "c")]), vec![]);
        assert_eq!(keys(&[file_sel("a-b", "b-c")]), vec![]);

        // (3) A の `b-c` と B の `c` を両方選ぶと、対象は 2 つで、タスク ID は異なる
        let both = [file_sel("a-b", "c"), file_sel("a", "b-c")];
        let resolved = RealDownloadService::resolve_selected_files(&recordings, &both);
        let resolved_keys: Vec<_> = resolved
            .iter()
            .map(|(m, f)| (m.uuid.clone(), f.stable_id()))
            .collect();
        assert_eq!(resolved_keys, vec![pair("a", "b-c"), pair("a-b", "c")]);
        let ids: Vec<String> = resolved
            .iter()
            .enumerate()
            .map(|(index, (m, f))| task_id(index, m, f))
            .collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1], "タスク ID が衝突しています: {ids:?}");
    }
}
