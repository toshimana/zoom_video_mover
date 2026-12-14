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
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::fs::File;
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, watch, Mutex, RwLock};

/// リトライ待機時間の基準値（指数バックオフの初回待機時間）
const RETRY_BASE_DELAY: Duration = Duration::from_secs(2);
/// リトライ待機時間の上限
const RETRY_MAX_DELAY: Duration = Duration::from_secs(60);
/// 進捗イベントの送信間隔（タスクごと）
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// ダウンロード制御状態
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlState {
    /// 実行中
    Running,
    /// 一時停止中
    Paused,
    /// キャンセル済み（終端状態）
    Cancelled,
}

/// キャンセルにより処理が中断されたことを表すマーカー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelledError;

/// ダウンロードの一時停止・再開・キャンセルをワーカーへ伝える制御ハンドル
///
/// GUIスレッド（同期）から操作し、ダウンロードワーカー（非同期）が監視する。
/// クローンはすべて同じ状態を共有する。
///
/// # 不変条件
/// - Cancelled は終端状態であり、以降 pause / resume で状態は変わらない
#[derive(Debug, Clone)]
pub struct DownloadControl {
    state: Arc<watch::Sender<ControlState>>,
}

impl Default for DownloadControl {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadControl {
    /// 実行中状態の制御ハンドルを作成する
    ///
    /// # 事後条件
    /// - state() == ControlState::Running
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(ControlState::Running);
        Self {
            state: Arc::new(tx),
        }
    }

    /// 一時停止を要求する
    ///
    /// # 副作用
    /// - 共有状態を更新し、待機中のワーカーに通知する
    ///
    /// # 事後条件
    /// - Running だった場合のみ Paused になる
    pub fn pause(&self) {
        self.state.send_if_modified(|s| {
            let changed = *s == ControlState::Running;
            if changed {
                *s = ControlState::Paused;
            }
            changed
        });
    }

    /// 再開を要求する
    ///
    /// # 副作用
    /// - 共有状態を更新し、待機中のワーカーに通知する
    ///
    /// # 事後条件
    /// - Paused だった場合のみ Running になる
    pub fn resume(&self) {
        self.state.send_if_modified(|s| {
            let changed = *s == ControlState::Paused;
            if changed {
                *s = ControlState::Running;
            }
            changed
        });
    }

    /// キャンセルを要求する
    ///
    /// # 副作用
    /// - 共有状態を更新し、待機中のワーカーに通知する
    ///
    /// # 事後条件
    /// - state() == ControlState::Cancelled（以降変化しない）
    pub fn cancel(&self) {
        self.state.send_replace(ControlState::Cancelled);
    }

    /// 現在の制御状態を返す
    pub fn state(&self) -> ControlState {
        *self.state.borrow()
    }

    /// キャンセル済みか
    pub fn is_cancelled(&self) -> bool {
        self.state() == ControlState::Cancelled
    }

    /// 一時停止中か
    pub fn is_paused(&self) -> bool {
        self.state() == ControlState::Paused
    }

    /// キャンセルされるまで待機する
    ///
    /// # 事後条件
    /// - 戻った時点で is_cancelled() == true
    pub async fn cancelled(&self) {
        let mut rx = self.state.subscribe();
        // 送信側は self が保持しているため Err（送信側破棄）にはならない
        let _ = rx.wait_for(|s| *s == ControlState::Cancelled).await;
    }

    /// 一時停止が解除されるまで待機する
    ///
    /// # 事後条件
    /// - Ok: 戻った時点で Running
    /// - Err(CancelledError): 待機前または待機中にキャンセルされた
    pub async fn wait_while_paused(&self) -> Result<(), CancelledError> {
        let mut rx = self.state.subscribe();
        let state = rx
            .wait_for(|s| *s != ControlState::Paused)
            .await
            .map(|s| *s)
            .unwrap_or(ControlState::Cancelled);
        match state {
            ControlState::Running => Ok(()),
            _ => Err(CancelledError),
        }
    }

    /// キャンセルで中断可能な待機
    ///
    /// # 事後条件
    /// - Ok: duration 経過した
    /// - Err(CancelledError): 待機前または待機中にキャンセルされた（即座に戻る）
    pub async fn sleep(&self, duration: Duration) -> Result<(), CancelledError> {
        if self.is_cancelled() {
            return Err(CancelledError);
        }
        tokio::select! {
            _ = tokio::time::sleep(duration) => Ok(()),
            _ = self.cancelled() => Err(CancelledError),
        }
    }
}

/// 1ファイルの処理を中断・失敗させた原因
#[derive(Debug)]
enum TaskError {
    /// ユーザーによるキャンセル
    Cancelled,
    /// ダウンロード失敗
    Failed(AppError),
}

impl From<AppError> for TaskError {
    fn from(e: AppError) -> Self {
        TaskError::Failed(e)
    }
}

impl From<CancelledError> for TaskError {
    fn from(_: CancelledError) -> Self {
        TaskError::Cancelled
    }
}

/// 1ファイルの処理結果（成功時）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileOutcome {
    /// ダウンロードして保存した
    Downloaded,
    /// 期待サイズの最終ファイルが既にあったためスキップした
    AlreadyExists,
}

/// 同時ダウンロード数の既定値（0 でないことはコンパイル時に確認される）
const DEFAULT_CONCURRENT_DOWNLOADS: NonZeroUsize = NonZeroUsize::new(3).unwrap();

/// ダウンロード設定
#[derive(Debug, Clone)]
pub struct DownloadConfig {
    /// 同時ダウンロード数
    /// 0 は型で表せない（`NonZeroUsize`）
    pub concurrent_downloads: NonZeroUsize,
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
            concurrent_downloads: DEFAULT_CONCURRENT_DOWNLOADS,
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

/// ダウンロードイベント
///
/// キューに追加された各タスクは、終端イベント（TaskCompleted / TaskSkipped /
/// TaskFailed / TaskCancelled）のいずれかをちょうど1回送信する。
/// 全体進捗は受信側が終端イベントと ProgressUpdate から集計する。
#[derive(Debug, Clone)]
pub enum DownloadEvent {
    /// タスク開始
    TaskStarted { task_id: String },
    /// 進捗更新（タスクごとに PROGRESS_INTERVAL 以上の間隔で送信）
    ProgressUpdate {
        task_id: String,
        progress: DownloadProgress,
    },
    /// 失敗後のリトライ待機に入った
    TaskRetrying {
        task_id: String,
        /// 次の試行番号（2 以上）
        attempt: u32,
        delay: Duration,
        error: String,
    },
    /// タスク完了
    TaskCompleted {
        task_id: String,
        output_path: PathBuf,
    },
    /// 期待サイズの最終ファイルが既に存在したためスキップ
    TaskSkipped {
        task_id: String,
        output_path: PathBuf,
    },
    /// タスク失敗
    TaskFailed { task_id: String, error: String },
    /// キャンセルにより中断または未開始のまま終了
    TaskCancelled { task_id: String },
    /// ワーカーがパニックで停止した（処理中だったタスクの終端イベントは届かない）
    WorkerPanicked { worker_id: usize, message: String },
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
    /// 一時停止・再開・キャンセルの制御ハンドル
    control: DownloadControl,
    /// リトライ待機（指数バックオフ）の基準値
    retry_base_delay: Duration,
    /// 起動したワーカータスクの中断ハンドル（破棄時に中断する）
    workers: std::sync::Mutex<Vec<tokio::task::AbortHandle>>,
}

impl Drop for DownloadComponent {
    /// 起動したワーカーを中断する
    ///
    /// ランタイムは複数の操作で共有されるため、コンポーネントの寿命を超えて
    /// ワーカーが動き続けないようにする（中断されたダウンロードの .part は次回の開始時に作り直される）。
    ///
    /// # 事後条件
    /// - start_downloads() で起動した全ワーカーに中断が要求される（ブロックしない）
    fn drop(&mut self) {
        let workers = self.workers.get_mut().unwrap_or_else(|e| e.into_inner());
        for worker in workers.drain(..) {
            worker.abort();
        }
    }
}

/// ワーカーが共有する実行時コンテキスト
#[derive(Clone)]
struct WorkerContext {
    task_queue: Arc<Mutex<VecDeque<DownloadTask>>>,
    active_tasks: Arc<RwLock<HashMap<String, DownloadTask>>>,
    http_client: Client,
    event_sender: Option<mpsc::UnboundedSender<DownloadEvent>>,
    shutdown_signal: Arc<RwLock<bool>>,
    config: DownloadConfig,
    token_provider: Option<Arc<dyn TokenProvider>>,
    control: DownloadControl,
    retry_base_delay: Duration,
}

impl WorkerContext {
    /// イベントを送信する（リスナー未設定なら何もしない）
    fn emit(&self, event: DownloadEvent) {
        if let Some(sender) = &self.event_sender {
            let _ = sender.send(event);
        }
    }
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
            control: DownloadControl::new(),
            retry_base_delay: RETRY_BASE_DELAY,
            workers: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// 一時停止・再開・キャンセルの制御ハンドルを設定する
    ///
    /// # 副作用
    /// - 内部の control が置き換えられる
    ///
    /// # 事前条件
    /// - start_downloads() より前に呼び出す
    ///
    /// # 事後条件
    /// - control.pause(): 実行中のダウンロードは次のチャンク受信時点で書き込みを止め、新しいファイルは開始されない
    /// - control.resume(): 停止していたダウンロードが続きから再開する
    /// - control.cancel(): 実行中のダウンロードは中断され（.part は削除）、未開始のタスクは開始されない
    pub fn set_control(&mut self, control: DownloadControl) {
        self.control = control;
    }

    /// 制御ハンドルを返す（クローンは同じ状態を共有する）
    pub fn control(&self) -> DownloadControl {
        self.control.clone()
    }

    /// リトライ待機の基準値を設定する（主にテスト用）
    ///
    /// # 事後条件
    /// - n 回目の失敗後の待機時間は delay * 2^(n-1)（RETRY_MAX_DELAY で頭打ち）
    pub fn set_retry_base_delay(&mut self, delay: Duration) {
        self.retry_base_delay = delay;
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
    /// - ワーカーがパニックした場合は DownloadEvent::WorkerPanicked が送信される
    ///   （受信側が終端イベントを待ち続けて停止しないようにするため）
    pub async fn start_downloads(&self) -> AppResult<()> {
        let concurrent_downloads = self.config.concurrent_downloads;
        let ctx = WorkerContext {
            task_queue: self.task_queue.clone(),
            active_tasks: self.active_tasks.clone(),
            http_client: self.http_client.clone(),
            event_sender: self.event_sender.clone(),
            shutdown_signal: self.shutdown_signal.clone(),
            config: self.config.clone(),
            token_provider: self.token_provider.clone(),
            control: self.control.clone(),
            retry_base_delay: self.retry_base_delay,
        };

        let mut workers = self.workers.lock().unwrap_or_else(|e| e.into_inner());
        for worker_id in 0..concurrent_downloads.get() {
            let ctx = ctx.clone();
            let worker = tokio::spawn(Self::download_worker(worker_id, ctx.clone()));
            workers.push(worker.abort_handle());
            // ワーカーの終了を監視し、パニックを JoinError として検出する（中断はパニックではない）
            tokio::spawn(async move {
                if let Err(e) = worker.await {
                    if e.is_panic() {
                        let payload = e.into_panic();
                        let message = payload
                            .downcast_ref::<&str>()
                            .map(|s| (*s).to_string())
                            .or_else(|| payload.downcast_ref::<String>().cloned())
                            .unwrap_or_else(|| "unknown panic".to_string());
                        log::error!("Download worker {} panicked: {}", worker_id, message);
                        ctx.emit(DownloadEvent::WorkerPanicked { worker_id, message });
                    }
                }
            });
        }

        log::info!("Started {} download workers", concurrent_downloads);
        Ok(())
    }

    /// ダウンロードワーカー
    ///
    /// # 副作用
    /// - キューからタスクを取り出してダウンロードし、イベントを送信する
    ///
    /// # 事後条件
    /// - 取り出した各タスクについて終端イベントをちょうど1回送信する
    /// - 一時停止中は新しいタスクを取り出さない
    /// - キャンセル時は未開始のタスクをキューから取り除き TaskCancelled を送信して終了する
    async fn download_worker(worker_id: usize, ctx: WorkerContext) {
        log::info!("Download worker {} started", worker_id);

        loop {
            // シャットダウンチェック
            if *ctx.shutdown_signal.read().await {
                log::info!("Download worker {} shutting down", worker_id);
                break;
            }

            // 一時停止中は新しいファイルを開始しない。キャンセルされたら未開始タスクを破棄して終了
            if ctx.control.wait_while_paused().await.is_err() {
                Self::cancel_queued_tasks(&ctx).await;
                log::info!("Download worker {} stopped by cancel", worker_id);
                break;
            }

            // タスク取得
            let task = {
                let mut queue = ctx.task_queue.lock().await;
                queue.pop_front()
            };

            match task {
                Some(task) => Self::run_task(&ctx, task).await,
                None => {
                    // タスクがない場合は少し待機（キャンセルで即座に起床）
                    let _ = ctx.control.sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }

    /// キュー内の未開始タスクをすべて取り除き、TaskCancelled を送信する
    ///
    /// # 副作用
    /// - task_queue が空になる
    async fn cancel_queued_tasks(ctx: &WorkerContext) {
        let drained: Vec<DownloadTask> = ctx.task_queue.lock().await.drain(..).collect();
        for task in drained {
            log::info!("Download cancelled before start: {}", task.task_id);
            ctx.emit(DownloadEvent::TaskCancelled {
                task_id: task.task_id,
            });
        }
    }

    /// 1タスクを実行する（失敗時は指数バックオフでリトライ）
    ///
    /// # 副作用
    /// - HTTPリクエスト、ファイル書き込み、イベント送信
    ///
    /// # 事後条件
    /// - 終端イベント（Completed / Skipped / Failed / Cancelled）をちょうど1回送信する
    /// - 失敗・キャンセル時は .part ファイルが残らない
    async fn run_task(ctx: &WorkerContext, mut task: DownloadTask) {
        let task_id = task.task_id.clone();
        ctx.emit(DownloadEvent::TaskStarted {
            task_id: task_id.clone(),
        });

        task.state = TaskState::InProgress;
        ctx.active_tasks
            .write()
            .await
            .insert(task_id.clone(), task.clone());

        let result = loop {
            let error = match Self::download_file(ctx, &mut task).await {
                Ok(outcome) => break Ok(outcome),
                Err(TaskError::Cancelled) => break Err(TaskError::Cancelled),
                Err(TaskError::Failed(e)) => e,
            };
            task.error = Some(error.to_string());
            task.retry_count += 1;

            // 不完全な一時ファイルを削除（既存の最終ファイルには触れない）
            Self::remove_part_file(&task.output_path).await;

            if !Self::is_retryable(&error) {
                log::error!(
                    "Download failed with non-retryable error: {} - {}",
                    task_id,
                    error
                );
                break Err(TaskError::Failed(error));
            }
            if task.retry_count >= ctx.config.max_retries {
                log::error!(
                    "Download failed after {} attempts: {}",
                    task.retry_count,
                    task_id
                );
                break Err(TaskError::Failed(error));
            }

            let delay = Self::retry_backoff_delay(ctx.retry_base_delay, task.retry_count);
            log::warn!(
                "Download failed, retrying in {:?}: {} (attempt {}) - {}",
                delay,
                task_id,
                task.retry_count + 1,
                error
            );
            ctx.emit(DownloadEvent::TaskRetrying {
                task_id: task_id.clone(),
                attempt: task.retry_count + 1,
                delay,
                error: error.to_string(),
            });
            // バックオフ待機もキャンセルで中断する
            if ctx.control.sleep(delay).await.is_err() {
                break Err(TaskError::Cancelled);
            }
        };

        match result {
            Ok(outcome) => {
                task.state = TaskState::Completed;
                let output_path = task.output_path.clone();
                let task_id = task_id.clone();
                ctx.emit(match outcome {
                    FileOutcome::Downloaded => DownloadEvent::TaskCompleted {
                        task_id,
                        output_path,
                    },
                    FileOutcome::AlreadyExists => DownloadEvent::TaskSkipped {
                        task_id,
                        output_path,
                    },
                });
                log::info!("Download completed: {}", task.task_id);
            }
            Err(TaskError::Cancelled) => {
                task.state = TaskState::Cancelled;
                Self::remove_part_file(&task.output_path).await;
                log::info!("Download cancelled: {}", task_id);
                ctx.emit(DownloadEvent::TaskCancelled {
                    task_id: task_id.clone(),
                });
            }
            Err(TaskError::Failed(e)) => {
                task.state = TaskState::Failed;
                ctx.emit(DownloadEvent::TaskFailed {
                    task_id: task_id.clone(),
                    error: e.to_string(),
                });
            }
        }

        // アクティブタスクから削除
        ctx.active_tasks.write().await.remove(&task_id);
    }

    /// 不完全な一時ファイル(.part)があれば削除する
    ///
    /// # 副作用
    /// - `<output_path>.part` の削除
    async fn remove_part_file(output_path: &Path) {
        let part_path = Self::part_path(output_path);
        if tokio::fs::remove_file(&part_path).await.is_ok() {
            log::info!("Removed incomplete file: {}", part_path.display());
        }
    }

    /// ファイルをダウンロード
    ///
    /// # 副作用
    /// - HTTPリクエスト、`.part` への書き込みと最終名へのリネーム、ProgressUpdate の送信
    ///
    /// # 事後条件
    /// - Ok(Downloaded): 検証済みのファイルが output_path に存在する
    /// - Ok(AlreadyExists): 期待サイズの既存ファイルがあり、通信していない
    /// - Err(Cancelled): キャンセルにより中断した（ストリームは破棄済み、.part は呼び出し側で削除）
    /// - 一時停止中はチャンクを書き込まず、再開まで待機する
    async fn download_file(
        ctx: &WorkerContext,
        task: &mut DownloadTask,
    ) -> Result<FileOutcome, TaskError> {
        if ctx.control.is_cancelled() {
            return Err(TaskError::Cancelled);
        }

        // 出力ディレクトリの作成
        if let Some(parent) = task.output_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| AppError::io("Failed to create output directory", Some(e)))?;
        }

        // 期待サイズと一致する最終ファイルが既にあればダウンロードをスキップ
        if Self::is_already_downloaded(task).await {
            log::info!(
                "File already exists with expected size, skipping: {}",
                task.output_path.display()
            );
            if let Some(size) = task.expected_size {
                task.progress.update(size, Some(size), 0.0);
            }
            return Ok(FileOutcome::AlreadyExists);
        }

        // HTTPリクエスト（トークンはこの時点で取得する）。応答待ちもキャンセルで中断する
        let response = tokio::select! {
            biased;
            _ = ctx.control.cancelled() => return Err(TaskError::Cancelled),
            response = Self::send_download_request(
                &ctx.http_client,
                &task.download_url,
                ctx.token_provider.as_ref(),
            ) => response?,
        };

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
            )
            .into());
        }

        // ファイルサイズ取得
        let content_length = response
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|ct_len| ct_len.to_str().ok())
            .and_then(|ct_len| ct_len.parse::<u64>().ok());
        let total_size = content_length.or(task.expected_size);

        task.progress = DownloadProgress::new();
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

        loop {
            let next = tokio::select! {
                biased;
                _ = ctx.control.cancelled() => return Err(TaskError::Cancelled),
                next = tokio::time::timeout(ctx.config.timeout, stream.next()) => next,
            };
            let Some(chunk_result) = next.map_err(|_| {
                AppError::network::<reqwest::Error>(
                    "Chunk read timed out: no data received within timeout period",
                    None,
                )
            })?
            else {
                break;
            };
            let chunk =
                chunk_result.map_err(|e| AppError::network("Failed to download chunk", Some(e)))?;

            // 一時停止中は書き込まずに待機する（ストリームは保持し、再開後に続きを読む）
            if ctx.control.is_paused() {
                log::info!("Download paused: {}", task.task_id);
                ctx.control.wait_while_paused().await?;
                log::info!("Download resumed: {}", task.task_id);
            }

            file.write_all(&chunk)
                .await
                .map_err(|e| AppError::io("Failed to write chunk", Some(e)))?;

            downloaded += chunk.len() as u64;

            // 進捗更新（タスクごとに PROGRESS_INTERVAL 間隔に間引く）
            let now = Instant::now();
            if now.duration_since(last_update_time) > PROGRESS_INTERVAL {
                let elapsed = now.duration_since(start_time).as_secs_f64();
                let speed = if elapsed > 0.0 {
                    downloaded as f64 / elapsed
                } else {
                    0.0
                };

                task.progress.update(downloaded, total_size, speed);
                ctx.emit(DownloadEvent::ProgressUpdate {
                    task_id: task.task_id.clone(),
                    progress: task.progress.clone(),
                });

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
        if let Some(expected_size) = task.expected_size.or(content_length) {
            if downloaded != expected_size {
                return Err(AppError::data_integrity(format!(
                    "File size mismatch: expected {}, got {}",
                    expected_size, downloaded
                ))
                .into());
            }
        }

        // 検証済みの一時ファイルを最終名へリネーム
        tokio::fs::rename(&part_path, &task.output_path)
            .await
            .map_err(|e| AppError::io("Failed to rename downloaded file", Some(e)))?;

        Ok(FileOutcome::Downloaded)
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
    pub(crate) fn part_path(output_path: &Path) -> PathBuf {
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
    /// - base_delay * 2^(failed_attempts-1) を RETRY_MAX_DELAY で頭打ちにした値
    ///
    /// # 不変条件
    /// - 純粋関数
    fn retry_backoff_delay(base_delay: Duration, failed_attempts: u32) -> Duration {
        let exponent = failed_attempts.saturating_sub(1).min(16);
        base_delay
            .saturating_mul(1u32 << exponent)
            .min(RETRY_MAX_DELAY)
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
            DownloadComponent::retry_backoff_delay(RETRY_BASE_DELAY, 1),
            Duration::from_secs(2)
        );
        assert_eq!(
            DownloadComponent::retry_backoff_delay(RETRY_BASE_DELAY, 2),
            Duration::from_secs(4)
        );
        assert_eq!(
            DownloadComponent::retry_backoff_delay(RETRY_BASE_DELAY, 3),
            Duration::from_secs(8)
        );
        assert_eq!(
            DownloadComponent::retry_backoff_delay(RETRY_BASE_DELAY, 100),
            RETRY_MAX_DELAY
        );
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
                concurrent_downloads: NonZeroUsize::new(1).unwrap(),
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
                    let ev = rx.recv().await.expect("event channel closed");
                    if is_terminal(&ev) {
                        results.push(ev);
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
                concurrent_downloads: NonZeroUsize::new(1).unwrap(),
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
                    let ev = rx.recv().await.expect("event channel closed");
                    if is_terminal(&ev) {
                        break ev;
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

        /// 回帰テスト: 期待サイズと同じ既存ファイルはダウンロードせずスキップ扱い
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
                DownloadEvent::TaskSkipped { output_path, .. } => {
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

        /// 制御ハンドル付きでコンポーネントを起動する
        async fn start_with_control(
            output_dir: &Path,
            tasks: Vec<(String, String, Option<u64>)>,
            control: DownloadControl,
            max_retries: u32,
            retry_base_delay: Duration,
        ) -> (DownloadComponent, mpsc::UnboundedReceiver<DownloadEvent>) {
            let config = DownloadConfig {
                concurrent_downloads: NonZeroUsize::new(1).unwrap(),
                max_retries,
                output_directory: output_dir.to_path_buf(),
                ..DownloadConfig::default()
            };
            let mut component = DownloadComponent::new(config);
            component.set_control(control);
            component.set_retry_base_delay(retry_base_delay);
            let (tx, rx) = mpsc::unbounded_channel();
            component.set_event_listener(tx);
            for (i, (url, name, size)) in tasks.into_iter().enumerate() {
                component
                    .add_download_task(format!("task-{}", i), url, name, size)
                    .await
                    .unwrap();
            }
            component.start_downloads().await.unwrap();
            (component, rx)
        }

        /// 条件に合うイベントを受信するまで待つ（途中のイベントは返す）
        async fn wait_for_event(
            rx: &mut mpsc::UnboundedReceiver<DownloadEvent>,
            within: Duration,
            pred: impl Fn(&DownloadEvent) -> bool,
        ) -> Vec<DownloadEvent> {
            let mut seen = Vec::new();
            tokio::time::timeout(within, async {
                loop {
                    let ev = rx.recv().await.expect("event channel closed");
                    let done = pred(&ev);
                    seen.push(ev);
                    if done {
                        break;
                    }
                }
            })
            .await
            .unwrap_or_else(|_| panic!("expected event not received; got {:?}", seen));
            seen
        }

        fn is_terminal(ev: &DownloadEvent) -> bool {
            matches!(
                ev,
                DownloadEvent::TaskCompleted { .. }
                    | DownloadEvent::TaskSkipped { .. }
                    | DownloadEvent::TaskFailed { .. }
                    | DownloadEvent::TaskCancelled { .. }
            )
        }

        /// ファイルサイズが size になるまで待つ
        async fn wait_for_file_len(path: &Path, size: u64) {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if std::fs::metadata(path).map(|m| m.len()).ok() == Some(size) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{} never reached {} bytes", path.display(), size));
        }

        /// 本文の前半を送った後、release されるまで後半を送らないHTTPサーバー（1接続のみ）
        async fn start_stalling_server(
            first: Vec<u8>,
            rest: Vec<u8>,
            release: tokio::sync::oneshot::Receiver<()>,
        ) -> String {
            use tokio::io::AsyncReadExt;
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    request.extend_from_slice(&buf[..n]);
                }
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    first.len() + rest.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&first).await;
                let _ = socket.flush().await;
                if release.await.is_ok() {
                    let _ = socket.write_all(&rest).await;
                    let _ = socket.flush().await;
                }
                // クライアントが読み終える（または切断する）まで接続を保持する
                let _ = socket.read(&mut buf).await;
            });
            format!("http://{}/file", addr)
        }

        /// 応答待ちの間にキャンセルすると即座に中断し、ファイル・.part を残さず、未開始タスクを開始しない
        #[tokio::test]
        async fn test_cancel_during_slow_response_stops_and_skips_queued() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/slow"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_bytes(b"0123456789".to_vec())
                        .set_delay(Duration::from_secs(30)),
                )
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/queued"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"q".to_vec()))
                .expect(0)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let control = DownloadControl::new();
            let (component, mut rx) = start_with_control(
                dir.path(),
                vec![
                    (
                        format!("{}/slow", server.uri()),
                        "slow.mp4".into(),
                        Some(10),
                    ),
                    (
                        format!("{}/queued", server.uri()),
                        "queued.mp4".into(),
                        Some(1),
                    ),
                ],
                control.clone(),
                3,
                RETRY_BASE_DELAY,
            )
            .await;

            wait_for_event(&mut rx, Duration::from_secs(5), |e| {
                matches!(e, DownloadEvent::TaskStarted { .. })
            })
            .await;
            // リクエストがサーバーに届いてからキャンセルする
            tokio::time::timeout(Duration::from_secs(5), async {
                while server.received_requests().await.unwrap().is_empty() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();

            let cancelled_at = Instant::now();
            control.cancel();
            let mut terminal = Vec::new();
            while terminal.len() < 2 {
                let events = wait_for_event(&mut rx, Duration::from_secs(2), is_terminal).await;
                terminal.extend(events.into_iter().filter(is_terminal));
            }
            assert!(cancelled_at.elapsed() < Duration::from_secs(2));
            assert!(
                terminal
                    .iter()
                    .all(|e| matches!(e, DownloadEvent::TaskCancelled { .. })),
                "{:?}",
                terminal
            );

            let final_path = dir.path().join("slow.mp4");
            assert!(!final_path.exists());
            assert!(!DownloadComponent::part_path(&final_path).exists());
            assert!(!dir.path().join("queued.mp4").exists());
            component.stop_downloads().await.unwrap();
            server.verify().await;
        }

        /// 受信途中でキャンセルすると .part を削除して中断する
        #[tokio::test]
        async fn test_cancel_mid_stream_removes_part_file() {
            let (_release_tx, release_rx) = tokio::sync::oneshot::channel();
            let url = start_stalling_server(vec![b'a'; 1000], vec![b'b'; 1000], release_rx).await;
            let dir = tempfile::tempdir().unwrap();
            let control = DownloadControl::new();
            let (component, mut rx) = start_with_control(
                dir.path(),
                vec![(url, "v.mp4".into(), Some(2000))],
                control.clone(),
                3,
                RETRY_BASE_DELAY,
            )
            .await;

            let final_path = dir.path().join("v.mp4");
            let part_path = DownloadComponent::part_path(&final_path);
            wait_for_file_len(&part_path, 1000).await;

            control.cancel();
            let events = wait_for_event(&mut rx, Duration::from_secs(2), is_terminal).await;
            assert!(
                matches!(events.last(), Some(DownloadEvent::TaskCancelled { .. })),
                "{:?}",
                events
            );
            assert!(!final_path.exists());
            assert!(!part_path.exists());
            component.stop_downloads().await.unwrap();
        }

        /// 受信途中で一時停止すると書き込みが止まり、再開すると完了する
        #[tokio::test]
        async fn test_pause_mid_stream_halts_writes_and_resume_completes() {
            let (release_tx, release_rx) = tokio::sync::oneshot::channel();
            let url = start_stalling_server(vec![b'a'; 1000], vec![b'b'; 1000], release_rx).await;
            let dir = tempfile::tempdir().unwrap();
            let control = DownloadControl::new();
            let (component, mut rx) = start_with_control(
                dir.path(),
                vec![(url, "v.mp4".into(), Some(2000))],
                control.clone(),
                3,
                RETRY_BASE_DELAY,
            )
            .await;

            let final_path = dir.path().join("v.mp4");
            let part_path = DownloadComponent::part_path(&final_path);
            wait_for_file_len(&part_path, 1000).await;

            // 一時停止してから残りを送らせる: 受信しても書き込まれない
            control.pause();
            release_tx.send(()).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(std::fs::metadata(&part_path).unwrap().len(), 1000);
            assert!(!final_path.exists());
            while let Ok(ev) = rx.try_recv() {
                assert!(!is_terminal(&ev), "finished while paused: {:?}", ev);
            }

            control.resume();
            let events = wait_for_event(&mut rx, Duration::from_secs(5), is_terminal).await;
            assert!(
                matches!(events.last(), Some(DownloadEvent::TaskCompleted { .. })),
                "{:?}",
                events
            );
            let content = std::fs::read(&final_path).unwrap();
            assert_eq!(content.len(), 2000);
            assert!(content[..1000].iter().all(|b| *b == b'a'));
            assert!(content[1000..].iter().all(|b| *b == b'b'));
            assert!(!part_path.exists());
            component.stop_downloads().await.unwrap();
        }

        /// 一時停止中は新しいファイルを開始せず、再開すると開始して完了する
        #[tokio::test]
        async fn test_pause_before_start_defers_new_files_until_resume() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/file"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"hello".to_vec()))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let control = DownloadControl::new();
            control.pause();
            let (component, mut rx) = start_with_control(
                dir.path(),
                vec![(format!("{}/file", server.uri()), "f.bin".into(), Some(5))],
                control.clone(),
                3,
                RETRY_BASE_DELAY,
            )
            .await;

            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(rx.try_recv().is_err(), "no task may start while paused");
            assert!(server.received_requests().await.unwrap().is_empty());

            control.resume();
            let events = wait_for_event(&mut rx, Duration::from_secs(5), is_terminal).await;
            assert!(
                matches!(events.last(), Some(DownloadEvent::TaskCompleted { .. })),
                "{:?}",
                events
            );
            assert_eq!(std::fs::read(dir.path().join("f.bin")).unwrap(), b"hello");
            component.stop_downloads().await.unwrap();
            server.verify().await;
        }

        /// リトライ前のバックオフ待機はキャンセルで即座に中断される
        #[tokio::test]
        async fn test_cancel_interrupts_retry_backoff() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(500))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let control = DownloadControl::new();
            let (component, mut rx) = start_with_control(
                dir.path(),
                vec![(format!("{}/file", server.uri()), "f.bin".into(), Some(5))],
                control.clone(),
                3,
                Duration::from_secs(30),
            )
            .await;

            let events = wait_for_event(&mut rx, Duration::from_secs(5), |e| {
                matches!(e, DownloadEvent::TaskRetrying { .. })
            })
            .await;
            assert!(
                matches!(
                    events.last(),
                    Some(DownloadEvent::TaskRetrying { attempt: 2, .. })
                ),
                "{:?}",
                events
            );

            control.cancel();
            let events = wait_for_event(&mut rx, Duration::from_secs(2), is_terminal).await;
            assert!(
                matches!(events.last(), Some(DownloadEvent::TaskCancelled { .. })),
                "{:?}",
                events
            );
            component.stop_downloads().await.unwrap();
            server.verify().await;
        }

        /// 一時的なエラーは短縮したバックオフで再試行され、成功すれば完了する
        #[tokio::test]
        async fn test_retry_after_server_error_completes() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(503))
                .up_to_n_times(1)
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"ok!".to_vec()))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let (component, mut rx) = start_with_control(
                dir.path(),
                vec![(format!("{}/file", server.uri()), "f.bin".into(), Some(3))],
                DownloadControl::new(),
                3,
                Duration::from_millis(10),
            )
            .await;

            let events = wait_for_event(&mut rx, Duration::from_secs(5), is_terminal).await;
            assert!(events
                .iter()
                .any(|e| matches!(e, DownloadEvent::TaskRetrying { .. })));
            assert!(
                matches!(events.last(), Some(DownloadEvent::TaskCompleted { .. })),
                "{:?}",
                events
            );
            component.stop_downloads().await.unwrap();
            server.verify().await;
        }
    }

    #[tokio::test]
    async fn test_download_control_state_transitions() {
        let control = DownloadControl::new();
        assert_eq!(control.state(), ControlState::Running);
        control.resume(); // Running では変化しない
        assert_eq!(control.state(), ControlState::Running);
        control.pause();
        assert!(control.is_paused());

        // 一時停止中の待機は再開で戻る
        let waiter = {
            let control = control.clone();
            tokio::spawn(async move { control.wait_while_paused().await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiter.is_finished());
        control.resume();
        assert_eq!(waiter.await.unwrap(), Ok(()));

        // キャンセルは終端状態で、待機中の sleep / wait を即座に起こす
        let sleeper = {
            let control = control.clone();
            tokio::spawn(async move { control.sleep(Duration::from_secs(60)).await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        control.cancel();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), sleeper)
                .await
                .unwrap()
                .unwrap(),
            Err(CancelledError)
        );
        control.pause();
        control.resume();
        assert!(control.is_cancelled());
        assert_eq!(control.wait_while_paused().await, Err(CancelledError));
    }

    /// Lean のモデル（`ZvmSpec.Control.retryBackoffDelay`）が計算した表との照合
    ///
    /// 表: `formal/vectors/retry_backoff.tsv`（`cd formal && lake exe vectors` で再生成。手で編集しない）
    #[test]
    fn retry_backoff_delay_matches_lean_model() {
        const TSV: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/formal/vectors/retry_backoff.tsv"
        ));
        let mut checked = 0usize;
        for (i, line) in TSV.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let line_no = i + 1;
            let cols: Vec<&str> = line.split('\t').collect();
            assert_eq!(cols.len(), 3, "{line_no} 行目: 列数が不正です: {cols:?}");
            let base_ns: u128 = cols[0].parse().expect("base が整数ではありません");
            let failed: u32 = cols[1]
                .parse()
                .expect("failed_attempts が整数ではありません");
            let expected: u128 = cols[2].parse().expect("期待値が整数ではありません");
            let base = Duration::new(
                u64::try_from(base_ns / 1_000_000_000).expect("秒が u64 に収まりません"),
                (base_ns % 1_000_000_000) as u32,
            );
            let actual = DownloadComponent::retry_backoff_delay(base, failed).as_nanos();
            assert_eq!(
                actual, expected,
                "{line_no} 行目: base={base_ns}ns failed_attempts={failed}\n  実装: {actual}ns\n  表  : {expected}ns"
            );
            checked += 1;
        }
        assert!(checked >= 600, "照合したケースが少なすぎます: {checked}");
    }
}
