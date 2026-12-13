//! ダウンロード実行コンポーネント
//!
//! # 責任
//! - ファイルダウンロード実行
//! - 並列処理管理
//! - 進捗監視
//! - エラー回復処理

use crate::components::auth::TokenProvider;
use crate::components::{ComponentLifecycle, Configurable};
use crate::errors::{AppError, AppResult};
use async_trait::async_trait;
use futures::stream::StreamExt;
use log;
use reqwest::Client;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::fs::File;
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, Mutex, RwLock};

/// リトライ待機時間の基準値（指数バックオフの初回待機時間）
const RETRY_BASE_DELAY: Duration = Duration::from_secs(2);
/// リトライ待機時間の上限
const RETRY_MAX_DELAY: Duration = Duration::from_secs(60);

/// ダウンロード設定
#[derive(Debug, Clone)]
pub struct DownloadConfig {
    /// 同時ダウンロード数
    pub concurrent_downloads: usize,
    /// チャンクサイズ
    pub chunk_size: usize,
    /// タイムアウト
    pub timeout: Duration,
    /// リトライ回数
    pub max_retries: u32,
    /// 出力ディレクトリ
    pub output_directory: PathBuf,
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            concurrent_downloads: 3,
            chunk_size: 8192 * 1024, // 8MB
            timeout: Duration::from_secs(300),
            max_retries: 3,
            output_directory: PathBuf::from("downloads"),
        }
    }
}

/// ダウンロードタスク
#[derive(Debug, Clone)]
pub struct DownloadTask {
    /// タスクID
    pub task_id: String,
    /// ダウンロードURL
    pub download_url: String,
    /// 出力ファイルパス
    pub output_path: PathBuf,
    /// 期待ファイルサイズ
    pub expected_size: Option<u64>,
    /// ファイル名
    pub file_name: String,
    /// タスク状態
    pub state: TaskState,
    /// 進捗情報
    pub progress: DownloadProgress,
    /// エラー情報
    pub error: Option<String>,
    /// リトライ数
    pub retry_count: u32,
}

/// タスク状態
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskState {
    /// 待機中
    Pending,
    /// 実行中
    InProgress,
    /// 完了
    Completed,
    /// 失敗
    Failed,
    /// キャンセル
    Cancelled,
}

/// ダウンロード進捗
#[derive(Debug, Clone)]
pub struct DownloadProgress {
    /// ダウンロード済みバイト数
    pub downloaded_bytes: u64,
    /// 総バイト数
    pub total_bytes: Option<u64>,
    /// 進捗率（0.0-1.0）
    pub percentage: f64,
    /// 現在の転送速度（bytes/sec）
    pub current_speed: f64,
    /// 推定残り時間
    pub eta: Option<Duration>,
}

impl DownloadProgress {
    fn new() -> Self {
        Self {
            downloaded_bytes: 0,
            total_bytes: None,
            percentage: 0.0,
            current_speed: 0.0,
            eta: None,
        }
    }

    fn update(&mut self, downloaded: u64, total: Option<u64>, speed: f64) {
        self.downloaded_bytes = downloaded;
        self.total_bytes = total;
        self.current_speed = speed;

        if let Some(total) = total {
            if total > 0 {
                self.percentage = (downloaded as f64 / total as f64).min(1.0);

                if speed > 0.0 {
                    let remaining_bytes = total.saturating_sub(downloaded);
                    let remaining_seconds = remaining_bytes as f64 / speed;
                    self.eta = Some(Duration::from_secs_f64(remaining_seconds));
                }
            }
        }
    }
}

/// 全体進捗情報
#[derive(Debug, Clone)]
pub struct OverallProgress {
    /// 総タスク数
    pub total_tasks: u32,
    /// 完了タスク数
    pub completed_tasks: u32,
    /// 失敗タスク数
    pub failed_tasks: u32,
    /// アクティブタスク数
    pub active_tasks: u32,
    /// 全体進捗率
    pub overall_percentage: f64,
}

/// ダウンロードイベント
#[derive(Debug, Clone)]
pub enum DownloadEvent {
    /// タスク開始
    TaskStarted { task_id: String },
    /// 進捗更新
    ProgressUpdate {
        task_id: String,
        progress: DownloadProgress,
    },
    /// タスク完了
    TaskCompleted {
        task_id: String,
        output_path: PathBuf,
    },
    /// タスク失敗
    TaskFailed { task_id: String, error: String },
    /// 全体進捗更新
    OverallProgressUpdate(OverallProgress),
}

/// ダウンロード実行コンポーネント
pub struct DownloadComponent {
    /// 設定
    config: DownloadConfig,
    /// HTTPクライアント
    http_client: Client,
    /// タスクキュー
    task_queue: Arc<Mutex<VecDeque<DownloadTask>>>,
    /// アクティブタスク
    active_tasks: Arc<RwLock<HashMap<String, DownloadTask>>>,
    /// イベント送信チャネル
    event_sender: Option<mpsc::UnboundedSender<DownloadEvent>>,
    /// シャットダウンシグナル
    shutdown_signal: Arc<RwLock<bool>>,
    /// 認証トークンプロバイダ（設定時は各ファイルのダウンロード開始時にBearerトークンを取得）
    token_provider: Option<Arc<dyn TokenProvider>>,
}

impl DownloadComponent {
    /// 新しいダウンロードコンポーネントを作成
    ///
    /// # 事前条件
    /// - config は有効なダウンロード設定である
    ///
    /// # 事後条件
    /// - DownloadComponentインスタンスが作成される
    /// - 内部状態が適切に初期化される
    pub fn new(config: DownloadConfig) -> Self {
        let http_client = Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .build()
            .expect("Failed to create HTTP client");

        Self {
            config,
            http_client,
            task_queue: Arc::new(Mutex::new(VecDeque::new())),
            active_tasks: Arc::new(RwLock::new(HashMap::new())),
            event_sender: None,
            shutdown_signal: Arc::new(RwLock::new(false)),
            token_provider: None,
        }
    }

    /// 認証トークンプロバイダを設定
    ///
    /// # 副作用
    /// - 内部の token_provider が更新される
    ///
    /// # 事前条件
    /// - start_downloads() より前に呼び出す
    ///
    /// # 事後条件
    /// - 各ファイルのダウンロード要求に `Authorization: Bearer <token>` が付与される
    ///   （トークンは要求ごとに provider から取得し、URLには含めない）
    /// - 401 を受けた場合は provider で1回だけ更新して再要求する
    pub fn set_token_provider(&mut self, provider: Arc<dyn TokenProvider>) {
        self.token_provider = Some(provider);
    }

    /// イベントリスナーを設定
    ///
    /// # 副作用
    /// - 内部の event_sender が更新される
    ///
    /// # 事前条件
    /// - sender は有効な UnboundedSender である
    ///
    /// # 事後条件
    /// - イベント通知が有効になる
    /// - 以降のダウンロード進捗がイベントとして送信される
    ///
    /// # 不変条件
    /// - コンポーネントの他の設定は変更されない
    pub fn set_event_listener(&mut self, sender: mpsc::UnboundedSender<DownloadEvent>) {
        self.event_sender = Some(sender);
    }

    /// ダウンロードタスクを追加
    ///
    /// # 副作用
    /// - タスクキューへの追加
    ///
    /// # 事前条件
    /// - task_id は一意である
    /// - download_url は有効なURLである
    /// - file_name は空でない
    ///
    /// # 事後条件
    /// - タスクがキューに追加される
    pub async fn add_download_task(
        &self,
        task_id: String,
        download_url: String,
        file_name: String,
        expected_size: Option<u64>,
    ) -> AppResult<()> {
        if task_id.is_empty() {
            return Err(AppError::validation("task_id must not be empty", None));
        }
        if download_url.is_empty() {
            return Err(AppError::validation("download_url must not be empty", None));
        }
        if file_name.is_empty() {
            return Err(AppError::validation("file_name must not be empty", None));
        }

        // 出力パスの構築
        let output_path = self.config.output_directory.join(&file_name);

        let task = DownloadTask {
            task_id: task_id.clone(),
            download_url,
            output_path,
            expected_size,
            file_name,
            state: TaskState::Pending,
            progress: DownloadProgress::new(),
            error: None,
            retry_count: 0,
        };

        let mut queue = self.task_queue.lock().await;
        queue.push_back(task);

        log::info!("Download task added: {}", task_id);
        Ok(())
    }

    /// ダウンロード処理を開始
    ///
    /// # 副作用
    /// - 非同期ワーカーの起動
    /// - HTTPリクエストの送信
    /// - ファイルの書き込み
    ///
    /// # 事前条件
    /// - コンポーネントが初期化されている
    ///
    /// # 事後条件
    /// - ダウンロードワーカーが起動される
    pub async fn start_downloads(&self) -> AppResult<()> {
        let concurrent_downloads = self.config.concurrent_downloads;

        for worker_id in 0..concurrent_downloads {
            let task_queue = self.task_queue.clone();
            let active_tasks = self.active_tasks.clone();
            let http_client = self.http_client.clone();
            let event_sender = self.event_sender.clone();
            let shutdown_signal = self.shutdown_signal.clone();
            let config = self.config.clone();
            let token_provider = self.token_provider.clone();

            tokio::spawn(async move {
                Self::download_worker(
                    worker_id,
                    task_queue,
                    active_tasks,
                    http_client,
                    event_sender,
                    shutdown_signal,
                    config,
                    token_provider,
                )
                .await;
            });
        }

        log::info!("Started {} download workers", concurrent_downloads);
        Ok(())
    }

    /// ダウンロードワーカー
    #[allow(clippy::too_many_arguments)]
    async fn download_worker(
        worker_id: usize,
        task_queue: Arc<Mutex<VecDeque<DownloadTask>>>,
        active_tasks: Arc<RwLock<HashMap<String, DownloadTask>>>,
        http_client: Client,
        event_sender: Option<mpsc::UnboundedSender<DownloadEvent>>,
        shutdown_signal: Arc<RwLock<bool>>,
        config: DownloadConfig,
        token_provider: Option<Arc<dyn TokenProvider>>,
    ) {
        log::info!("Download worker {} started", worker_id);

        loop {
            // シャットダウンチェック
            if *shutdown_signal.read().await {
                log::info!("Download worker {} shutting down", worker_id);
                break;
            }

            // タスク取得
            let task = {
                let mut queue = task_queue.lock().await;
                queue.pop_front()
            };

            match task {
                Some(mut task) => {
                    let task_id = task.task_id.clone();

                    // タスク開始イベント
                    if let Some(sender) = &event_sender {
                        let _ = sender.send(DownloadEvent::TaskStarted {
                            task_id: task_id.clone(),
                        });
                    }

                    // アクティブタスクに追加
                    task.state = TaskState::InProgress;
                    active_tasks
                        .write()
                        .await
                        .insert(task_id.clone(), task.clone());

                    // ダウンロード実行（失敗時は指数バックオフでリトライ）
                    let result = loop {
                        match Self::download_file(
                            &http_client,
                            &mut task,
                            &event_sender,
                            &config,
                            token_provider.as_ref(),
                        )
                        .await
                        {
                            Ok(()) => break Ok(()),
                            Err(e) => {
                                task.error = Some(e.to_string());
                                task.retry_count += 1;

                                // 不完全な一時ファイルを削除（既存の最終ファイルには触れない）
                                let part_path = Self::part_path(&task.output_path);
                                if tokio::fs::remove_file(&part_path).await.is_ok() {
                                    log::info!("Removed incomplete file: {}", part_path.display());
                                }

                                if !Self::is_retryable(&e) {
                                    log::error!(
                                        "Download failed with non-retryable error: {} - {}",
                                        task_id,
                                        e
                                    );
                                    break Err(e);
                                }
                                if task.retry_count >= config.max_retries {
                                    log::error!(
                                        "Download failed after {} attempts: {}",
                                        task.retry_count,
                                        task_id
                                    );
                                    break Err(e);
                                }

                                let delay = Self::retry_backoff_delay(task.retry_count);
                                log::warn!(
                                    "Download failed, retrying in {:?}: {} (attempt {}) - {}",
                                    delay,
                                    task_id,
                                    task.retry_count + 1,
                                    e
                                );
                                tokio::time::sleep(delay).await;
                            }
                        }
                    };

                    // 結果処理
                    match result {
                        Ok(()) => {
                            task.state = TaskState::Completed;
                            if let Some(sender) = &event_sender {
                                let _ = sender.send(DownloadEvent::TaskCompleted {
                                    task_id: task_id.clone(),
                                    output_path: task.output_path.clone(),
                                });
                            }
                            log::info!("Download completed: {}", task_id);
                        }
                        Err(e) => {
                            task.state = TaskState::Failed;
                            if let Some(sender) = &event_sender {
                                let _ = sender.send(DownloadEvent::TaskFailed {
                                    task_id: task_id.clone(),
                                    error: e.to_string(),
                                });
                            }
                        }
                    }

                    // アクティブタスクから削除
                    active_tasks.write().await.remove(&task_id);

                    // 全体進捗更新
                    Self::update_overall_progress(&active_tasks, &event_sender).await;
                }
                None => {
                    // タスクがない場合は少し待機
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }

    /// ファイルをダウンロード
    async fn download_file(
        http_client: &Client,
        task: &mut DownloadTask,
        event_sender: &Option<mpsc::UnboundedSender<DownloadEvent>>,
        config: &DownloadConfig,
        token_provider: Option<&Arc<dyn TokenProvider>>,
    ) -> AppResult<()> {
        // 出力ディレクトリの作成
        if let Some(parent) = task.output_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| AppError::io("Failed to create output directory", Some(e)))?;
        }

        // 期待サイズと一致する最終ファイルが既にあればダウンロードをスキップ（完了扱い）
        if Self::is_already_downloaded(task).await {
            log::info!(
                "File already exists with expected size, skipping: {}",
                task.output_path.display()
            );
            if let Some(size) = task.expected_size {
                task.progress.update(size, Some(size), 0.0);
            }
            return Ok(());
        }

        // HTTPリクエスト（トークンはこの時点で取得する）
        let response =
            Self::send_download_request(http_client, &task.download_url, token_provider).await?;

        // ステータスチェック
        if !response.status().is_success() {
            let status = response.status();
            let error_body = response.text().await.unwrap_or_default();
            log::error!(
                "[DL-DIAG] Download HTTP error: task={}, status={}, body={}",
                task.task_id,
                status,
                crate::truncate_at_char_boundary(&error_body, 500)
            );
            // ステータスコードを保持し、リトライ可否の判定に使う
            return Err(AppError::api(
                status.as_u16(),
                format!(
                    "Download failed with status: {} - {}",
                    status,
                    crate::truncate_at_char_boundary(&error_body, 200)
                ),
                None::<std::io::Error>,
            ));
        }

        // ファイルサイズ取得
        let total_size = response
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|ct_len| ct_len.to_str().ok())
            .and_then(|ct_len| ct_len.parse::<u64>().ok());

        task.progress.total_bytes = total_size;

        // 一時ファイル(.part)に書き込み、検証後に最終名へリネームする
        let part_path = Self::part_path(&task.output_path);
        let mut file = File::create(&part_path)
            .await
            .map_err(|e| AppError::io("Failed to create output file", Some(e)))?;

        // ストリームダウンロード
        let mut stream = response.bytes_stream();
        let mut downloaded = 0u64;
        let start_time = Instant::now();
        let mut last_update_time = start_time;

        while let Some(chunk_result) = tokio::time::timeout(config.timeout, stream.next())
            .await
            .map_err(|_| {
                AppError::network::<reqwest::Error>(
                    "Chunk read timed out: no data received within timeout period",
                    None,
                )
            })?
        {
            let chunk =
                chunk_result.map_err(|e| AppError::network("Failed to download chunk", Some(e)))?;

            file.write_all(&chunk)
                .await
                .map_err(|e| AppError::io("Failed to write chunk", Some(e)))?;

            downloaded += chunk.len() as u64;

            // 進捗更新（100msごと）
            let now = Instant::now();
            if now.duration_since(last_update_time) > Duration::from_millis(100) {
                let elapsed = now.duration_since(start_time).as_secs_f64();
                let speed = if elapsed > 0.0 {
                    downloaded as f64 / elapsed
                } else {
                    0.0
                };

                task.progress.update(downloaded, total_size, speed);

                if let Some(sender) = event_sender {
                    let _ = sender.send(DownloadEvent::ProgressUpdate {
                        task_id: task.task_id.clone(),
                        progress: task.progress.clone(),
                    });
                }

                last_update_time = now;
            }
        }

        // ファイルをフラッシュし、リネーム前にハンドルを閉じる（Windowsでは開いたままだと失敗する）
        file.flush()
            .await
            .map_err(|e| AppError::io("Failed to flush file", Some(e)))?;
        drop(file);

        // 最終進捗更新
        task.progress.downloaded_bytes = downloaded;
        task.progress.percentage = 1.0;

        // サイズ検証（APIの期待サイズ優先、なければContent-Length）
        if let Some(expected_size) = task.expected_size.or(total_size) {
            if downloaded != expected_size {
                return Err(AppError::data_integrity(format!(
                    "File size mismatch: expected {}, got {}",
                    expected_size, downloaded
                )));
            }
        }

        // 検証済みの一時ファイルを最終名へリネーム
        tokio::fs::rename(&part_path, &task.output_path)
            .await
            .map_err(|e| AppError::io("Failed to rename downloaded file", Some(e)))?;

        Ok(())
    }

    /// ダウンロード要求を送信する
    ///
    /// # 副作用
    /// - HTTPリクエストの送信、必要に応じてトークン更新
    ///
    /// # 事後条件
    /// - token_provider がある場合: `Authorization: Bearer` ヘッダーで認証する（URLにトークンを付けない）。
    ///   reqwest は別ホストへのリダイレクト時に Authorization を除去するため、
    ///   署名付きURLへのリダイレクト先にトークンは送られない
    /// - 401 の場合はトークンを1回だけ更新して再要求する
    /// - token_provider がない場合: 認証なしで要求する
    async fn send_download_request(
        http_client: &Client,
        url: &str,
        token_provider: Option<&Arc<dyn TokenProvider>>,
    ) -> AppResult<reqwest::Response> {
        let send = |token: Option<&str>| {
            let mut request = http_client.get(url);
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            async move {
                request
                    .send()
                    .await
                    .map_err(|e| AppError::network("Failed to send download request", Some(e)))
            }
        };

        let Some(provider) = token_provider else {
            return send(None).await;
        };
        let token = provider.access_token().await?;
        let response = send(Some(&token)).await?;
        if response.status() != reqwest::StatusCode::UNAUTHORIZED {
            return Ok(response);
        }
        log::warn!("Download request returned 401; refreshing token and retrying once");
        let refreshed = provider.refresh_after_unauthorized(&token).await?;
        send(Some(&refreshed)).await
    }

    /// 出力パスに対応する一時ファイル(.part)のパスを返す
    ///
    /// # 事後条件
    /// - `<output_path>.part` が返される
    ///
    /// # 不変条件
    /// - 純粋関数（ファイルシステムにはアクセスしない）
    fn part_path(output_path: &Path) -> PathBuf {
        let mut part = output_path.as_os_str().to_owned();
        part.push(".part");
        PathBuf::from(part)
    }

    /// 期待サイズ既知かつ同サイズの最終ファイルが既に存在するか判定する
    ///
    /// # 副作用
    /// - ファイルメタデータの読み取り
    ///
    /// # 事後条件
    /// - expected_size が Some(n) (n > 0) かつ output_path が n バイトの通常ファイルなら true
    async fn is_already_downloaded(task: &DownloadTask) -> bool {
        match task.expected_size {
            Some(expected) if expected > 0 => tokio::fs::metadata(&task.output_path)
                .await
                .map(|meta| meta.is_file() && meta.len() == expected)
                .unwrap_or(false),
            _ => false,
        }
    }

    /// エラーがリトライで回復しうるか判定する
    ///
    /// # 事後条件
    /// - HTTP 401/403/404・認証エラー（再認証が必要）は再試行しても成功しないため false
    /// - それ以外は true（従来どおり再試行する）
    ///
    /// # 不変条件
    /// - 純粋関数
    fn is_retryable(error: &AppError) -> bool {
        !matches!(
            error,
            AppError::Api {
                code: 401 | 403 | 404,
                ..
            } | AppError::Authentication { .. }
        )
    }

    /// リトライ前の待機時間（指数バックオフ）を返す
    ///
    /// # 事前条件
    /// - failed_attempts は失敗済み試行回数（1以上）
    ///
    /// # 事後条件
    /// - RETRY_BASE_DELAY * 2^(failed_attempts-1) を RETRY_MAX_DELAY で頭打ちにした値
    ///
    /// # 不変条件
    /// - 純粋関数
    fn retry_backoff_delay(failed_attempts: u32) -> Duration {
        let exponent = failed_attempts.saturating_sub(1).min(16);
        RETRY_BASE_DELAY
            .saturating_mul(1u32 << exponent)
            .min(RETRY_MAX_DELAY)
    }

    /// 全体進捗を更新
    async fn update_overall_progress(
        _active_tasks: &Arc<RwLock<HashMap<String, DownloadTask>>>,
        _event_sender: &Option<mpsc::UnboundedSender<DownloadEvent>>,
    ) {
        // TODO: 全体進捗の計算・通知
    }

    /// ダウンロードを停止
    ///
    /// # 副作用
    /// - shutdown_signal が true に設定される
    /// - ログ出力が実行される
    /// - 実行中のダウンロードワーカーが停止される
    ///
    /// # 事前条件
    /// - コンポーネントが初期化されている
    ///
    /// # 事後条件
    /// - 成功時: ダウンロードが停止される
    /// - 新しいダウンロードが開始されなくなる
    /// - 実行中のダウンロードは完了まで継続される
    ///
    /// # 不変条件
    /// - 既存のタスクキューは保持される
    pub async fn stop_downloads(&self) -> AppResult<()> {
        *self.shutdown_signal.write().await = true;
        log::info!("Download component shutdown initiated");
        Ok(())
    }
}

#[async_trait]
impl ComponentLifecycle for DownloadComponent {
    async fn initialize(&mut self) -> AppResult<()> {
        log::info!("Initializing DownloadComponent");

        // 出力ディレクトリの作成
        tokio::fs::create_dir_all(&self.config.output_directory)
            .await
            .map_err(|e| AppError::io("Failed to create output directory", Some(e)))?;

        log::info!("DownloadComponent initialized successfully");
        Ok(())
    }

    async fn shutdown(&mut self) -> AppResult<()> {
        log::info!("Shutting down DownloadComponent");

        // ダウンロード停止
        self.stop_downloads().await?;

        // アクティブタスクのログ
        let active_tasks = self.active_tasks.read().await;
        if !active_tasks.is_empty() {
            log::warn!("Shutting down with {} active downloads", active_tasks.len());
        }

        log::info!("DownloadComponent shut down successfully");
        Ok(())
    }

    async fn health_check(&self) -> bool {
        // シャットダウン中でないことを確認
        !*self.shutdown_signal.read().await
    }
}

impl Configurable<DownloadConfig> for DownloadComponent {
    fn update_config(&mut self, config: DownloadConfig) -> AppResult<()> {
        self.config = config;

        // HTTPクライアントの再構築
        self.http_client = Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| AppError::configuration("Failed to create HTTP client", Some(e)))?;

        log::info!("DownloadComponent configuration updated");
        Ok(())
    }

    fn get_config(&self) -> &DownloadConfig {
        &self.config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_download_progress_calculation() {
        let mut progress = DownloadProgress::new();

        // 初期状態テスト
        assert_eq!(progress.downloaded_bytes, 0);
        assert_eq!(progress.percentage, 0.0);
        assert!(progress.eta.is_none());

        // 進捗更新テスト（50%完了）
        progress.update(50, Some(100), 1000.0);
        assert_eq!(progress.percentage, 0.5);
        assert_eq!(progress.downloaded_bytes, 50);
        assert_eq!(progress.current_speed, 1000.0);

        // ETA計算テスト（残り50バイト、速度1000.0 = 0.05秒）
        if let Some(eta) = progress.eta {
            // 残り時間は0.05秒なので、ミリ秒単位で確認
            assert!(eta.as_millis() >= 50); // 少なくとも50ms
        }

        // 完了状態テスト
        progress.update(100, Some(100), 1000.0);
        assert_eq!(progress.percentage, 1.0);
        assert_eq!(progress.downloaded_bytes, 100);

        // 完了時はETAが0になる
        if let Some(eta) = progress.eta {
            assert_eq!(eta.as_secs(), 0);
        }
    }

    #[tokio::test]
    async fn test_download_component_lifecycle() {
        let config = DownloadConfig::default();
        let mut component = DownloadComponent::new(config);

        // 初期化テスト
        assert!(component.initialize().await.is_ok());
        assert!(component.health_check().await);

        // 終了処理テスト
        assert!(component.shutdown().await.is_ok());
        assert!(!component.health_check().await);
    }

    #[tokio::test]
    async fn test_add_download_task_empty_url_returns_error() {
        let config = DownloadConfig::default();
        let component = DownloadComponent::new(config);
        let result = component
            .add_download_task(
                "task-1".to_string(),
                "".to_string(),
                "file.mp4".to_string(),
                None,
            )
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_add_download_task_empty_task_id_returns_error() {
        let config = DownloadConfig::default();
        let component = DownloadComponent::new(config);
        let result = component
            .add_download_task(
                "".to_string(),
                "https://example.com/dl".to_string(),
                "file.mp4".to_string(),
                None,
            )
            .await;
        assert!(result.is_err());
    }

    #[test]
    fn test_retry_policy_and_backoff() {
        assert!(!DownloadComponent::is_retryable(&AppError::api(
            404,
            "nf",
            None::<std::io::Error>
        )));
        assert!(!DownloadComponent::is_retryable(&AppError::api(
            401,
            "x",
            None::<std::io::Error>
        )));
        assert!(!DownloadComponent::is_retryable(&AppError::api(
            403,
            "x",
            None::<std::io::Error>
        )));
        assert!(DownloadComponent::is_retryable(&AppError::api(
            500,
            "x",
            None::<std::io::Error>
        )));
        assert!(DownloadComponent::is_retryable(&AppError::data_integrity(
            "size"
        )));

        assert_eq!(
            DownloadComponent::retry_backoff_delay(1),
            Duration::from_secs(2)
        );
        assert_eq!(
            DownloadComponent::retry_backoff_delay(2),
            Duration::from_secs(4)
        );
        assert_eq!(
            DownloadComponent::retry_backoff_delay(3),
            Duration::from_secs(8)
        );
        assert_eq!(DownloadComponent::retry_backoff_delay(100), RETRY_MAX_DELAY);
    }

    mod http {
        use super::*;
        use crate::components::auth::RecordingTokenProvider;
        use std::sync::atomic::Ordering;
        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, MockServer, Request, ResponseTemplate};

        /// Authorization ヘッダーを持たないリクエストにマッチする
        struct NoAuthorizationHeader;
        impl wiremock::Match for NoAuthorizationHeader {
            fn matches(&self, request: &Request) -> bool {
                !request
                    .headers
                    .keys()
                    .any(|k| k.as_str().eq_ignore_ascii_case("authorization"))
            }
        }

        /// 複数タスクを実行し、全タスクの完了/失敗イベントを返す
        async fn run_tasks(
            output_dir: &Path,
            tasks: Vec<(String, String)>,
            provider: Arc<dyn TokenProvider>,
        ) -> Vec<DownloadEvent> {
            let config = DownloadConfig {
                concurrent_downloads: 1,
                max_retries: 1,
                output_directory: output_dir.to_path_buf(),
                ..DownloadConfig::default()
            };
            let mut component = DownloadComponent::new(config);
            component.set_token_provider(provider);
            let (tx, mut rx) = mpsc::unbounded_channel();
            component.set_event_listener(tx);
            let total = tasks.len();
            for (i, (url, name)) in tasks.into_iter().enumerate() {
                component
                    .add_download_task(format!("task-{}", i), url, name, None)
                    .await
                    .unwrap();
            }
            component.start_downloads().await.unwrap();
            let mut results = Vec::new();
            tokio::time::timeout(Duration::from_secs(20), async {
                while results.len() < total {
                    match rx.recv().await.expect("event channel closed") {
                        ev @ DownloadEvent::TaskCompleted { .. } => results.push(ev),
                        ev @ DownloadEvent::TaskFailed { .. } => results.push(ev),
                        _ => {}
                    }
                }
            })
            .await
            .expect("downloads did not finish in time");
            component.stop_downloads().await.unwrap();
            results
        }

        /// トークンはバッチ開始時ではなく各ファイルのダウンロード開始時に取得され、ヘッダーで送られる
        #[tokio::test]
        async fn test_token_resolved_per_file_and_sent_as_bearer_header() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/a"))
                .and(header("authorization", "Bearer tok-1"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"aaa".to_vec()))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/b"))
                .and(header("authorization", "Bearer tok-2"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"bbb".to_vec()))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let provider = Arc::new(RecordingTokenProvider {
                rotate_each_call: true,
                ..Default::default()
            });

            let events = run_tasks(
                dir.path(),
                vec![
                    (format!("{}/a", server.uri()), "a.bin".to_string()),
                    (format!("{}/b", server.uri()), "b.bin".to_string()),
                ],
                provider.clone(),
            )
            .await;

            assert!(
                events
                    .iter()
                    .all(|e| matches!(e, DownloadEvent::TaskCompleted { .. })),
                "{:?}",
                events
            );
            assert_eq!(provider.access_calls.load(Ordering::SeqCst), 2);
            server.verify().await;
        }

        /// 401 を受けたらトークンを1回更新して再要求する
        #[tokio::test]
        async fn test_download_refreshes_token_once_on_401() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(header("authorization", "Bearer tok-0"))
                .respond_with(ResponseTemplate::new(401))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(header("authorization", "Bearer tok-1"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"data".to_vec()))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let provider = Arc::new(RecordingTokenProvider::default());

            let events = run_tasks(
                dir.path(),
                vec![(format!("{}/file", server.uri()), "f.bin".to_string())],
                provider.clone(),
            )
            .await;

            assert!(
                matches!(events[0], DownloadEvent::TaskCompleted { .. }),
                "{:?}",
                events
            );
            assert_eq!(provider.refreshes.load(Ordering::SeqCst), 1);
            assert_eq!(std::fs::read(dir.path().join("f.bin")).unwrap(), b"data");
            server.verify().await;
        }

        /// 別ホスト（ポート違い）へのリダイレクト先には Authorization ヘッダーを送らない
        #[tokio::test]
        async fn test_redirect_to_other_host_drops_authorization_header() {
            let api_server = MockServer::start().await;
            let file_server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/rec/download/x"))
                .and(header("authorization", "Bearer tok-0"))
                .respond_with(ResponseTemplate::new(302).insert_header(
                    "Location",
                    format!("{}/signed/file?sig=abc", file_server.uri()).as_str(),
                ))
                .expect(1)
                .mount(&api_server)
                .await;
            Mock::given(method("GET"))
                .and(path("/signed/file"))
                .and(NoAuthorizationHeader)
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"video".to_vec()))
                .expect(1)
                .mount(&file_server)
                .await;
            let dir = tempfile::tempdir().unwrap();

            let events = run_tasks(
                dir.path(),
                vec![(
                    format!("{}/rec/download/x", api_server.uri()),
                    "v.mp4".to_string(),
                )],
                Arc::new(RecordingTokenProvider::default()),
            )
            .await;

            assert!(
                matches!(events[0], DownloadEvent::TaskCompleted { .. }),
                "{:?}",
                events
            );
            assert_eq!(std::fs::read(dir.path().join("v.mp4")).unwrap(), b"video");
            api_server.verify().await;
            file_server.verify().await;
        }

        /// 1タスクを実行し、完了/失敗イベントを返す
        async fn run_single_task(
            output_dir: &Path,
            url: String,
            file_name: &str,
            expected_size: Option<u64>,
            max_retries: u32,
        ) -> DownloadEvent {
            let config = DownloadConfig {
                concurrent_downloads: 1,
                max_retries,
                output_directory: output_dir.to_path_buf(),
                ..DownloadConfig::default()
            };
            let mut component = DownloadComponent::new(config);
            let (tx, mut rx) = mpsc::unbounded_channel();
            component.set_event_listener(tx);
            component
                .add_download_task(
                    "task-1".to_string(),
                    url,
                    file_name.to_string(),
                    expected_size,
                )
                .await
                .unwrap();
            component.start_downloads().await.unwrap();

            let event = tokio::time::timeout(Duration::from_secs(20), async {
                loop {
                    match rx.recv().await.expect("event channel closed") {
                        ev @ DownloadEvent::TaskCompleted { .. } => break ev,
                        ev @ DownloadEvent::TaskFailed { .. } => break ev,
                        _ => {}
                    }
                }
            })
            .await
            .expect("download did not finish in time");
            component.stop_downloads().await.unwrap();
            event
        }

        /// 回帰テスト: .part に書き込み、検証後に最終名へリネームされる
        #[tokio::test]
        async fn test_download_writes_part_then_renames() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/file"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"hello world".to_vec()))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();

            let event = run_single_task(
                dir.path(),
                format!("{}/file", server.uri()),
                "sub/video.mp4",
                Some(11),
                3,
            )
            .await;

            let final_path = dir.path().join("sub/video.mp4");
            assert!(
                matches!(event, DownloadEvent::TaskCompleted { .. }),
                "{:?}",
                event
            );
            assert_eq!(std::fs::read(&final_path).unwrap(), b"hello world");
            assert!(!DownloadComponent::part_path(&final_path).exists());
        }

        /// 回帰テスト: サイズ不一致なら最終名にリネームせず、.part を削除し、既存ファイルも壊さない
        #[tokio::test]
        async fn test_download_size_mismatch_keeps_existing_file_and_removes_part() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/file"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"short".to_vec()))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let final_path = dir.path().join("video.mp4");
            std::fs::write(&final_path, b"old").unwrap();

            let event = run_single_task(
                dir.path(),
                format!("{}/file", server.uri()),
                "video.mp4",
                Some(100),
                1,
            )
            .await;

            assert!(
                matches!(event, DownloadEvent::TaskFailed { .. }),
                "{:?}",
                event
            );
            assert_eq!(std::fs::read(&final_path).unwrap(), b"old");
            assert!(!DownloadComponent::part_path(&final_path).exists());
        }

        /// 回帰テスト: 期待サイズと同じ既存ファイルはダウンロードせず完了扱い
        #[tokio::test]
        async fn test_download_skips_existing_file_with_expected_size() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"new content".to_vec()))
                .expect(0)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let final_path = dir.path().join("video.mp4");
            std::fs::write(&final_path, b"old content").unwrap(); // 11 bytes

            let event = run_single_task(
                dir.path(),
                format!("{}/file", server.uri()),
                "video.mp4",
                Some(11),
                3,
            )
            .await;

            match event {
                DownloadEvent::TaskCompleted { output_path, .. } => {
                    assert_eq!(output_path, final_path)
                }
                other => panic!("unexpected event: {:?}", other),
            }
            assert_eq!(std::fs::read(&final_path).unwrap(), b"old content");
        }

        /// 回帰テスト: 404 はリトライしない（リクエストは1回のみ）
        #[tokio::test]
        async fn test_download_does_not_retry_on_404() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/missing"))
                .respond_with(ResponseTemplate::new(404).set_body_string("見つかりません"))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();

            let started = Instant::now();
            let event = run_single_task(
                dir.path(),
                format!("{}/missing", server.uri()),
                "video.mp4",
                Some(11),
                3,
            )
            .await;

            assert!(
                matches!(event, DownloadEvent::TaskFailed { .. }),
                "{:?}",
                event
            );
            // バックオフ待機が発生していないこと
            assert!(started.elapsed() < RETRY_BASE_DELAY);
            assert!(!dir.path().join("video.mp4").exists());
            server.verify().await;
        }
    }
}
