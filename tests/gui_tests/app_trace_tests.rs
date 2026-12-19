//! 状態機械の照合テスト: Lean のモデル（`formal/ZvmSpec/AppDesign.lean` の `dstep`・`flat` と、
//! `formal/ZvmSpec/AppState.lean` の `enabled`）が計算した表
//! `formal/vectors/app_trace.tsv` と、実物の `ZoomDownloaderApp` の挙動を比べる。
//!
//! 表の書式は `formal/ZvmSpec/AppTrace.lean` を参照。歩行（起動直後からの出来事の列）ごとに新しいアプリを作り、
//! 出来事を 1 つずつ実物の経路で適用して、1 歩ごと（0 歩目を含む）に次の 3 つを表と比べる。
//!
//! - (A) アプリの状態 16 列（テスト用アクセサで読む）
//! - (B) 動いている処理の数 5 列（下の「台帳」で止まっている、サービスの呼び出しの数）
//! - (C) 押せる操作の集合（実際に描画したフレームの accesskit ツリーから求める。無効のボタンは押せると数えない）
//!
//! 利用者の操作は、前の歩の後に描画したフレームからボタンを探して `Probe::click` で押す。
//! バックグラウンドの処理（`spawn_guarded` / `thread::spawn` が呼ぶサービス）は、手書きのサービスが
//! 台帳に登録して止まり、テストの返事で値を返す。その後のメッセージは、アプリの本物のクロージャが送る。
//! メッセージの到着は、アプリの再描画コールバック（`set_repaint_for_test`）で数える。

use super::helpers::mock_services;
use super::layout::{Measured, Node, Probe};
use egui::accesskit::Role;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use zoom_video_mover_lib::components::api::{
    MeetingRecording, RecordingFile, RecordingFileType, RecordingSearchResponse,
};
use zoom_video_mover_lib::components::auth::{StaticTokenProvider, TokenProvider};
use zoom_video_mover_lib::components::download::{ControlState, DownloadControl};
use zoom_video_mover_lib::gui::{
    AppMessage, AppScreen, DownloadProgressEvent, RetryAction, UiSender, ZoomDownloaderApp,
};
use zoom_video_mover_lib::services::{
    AuthService, BrowserLauncher, ConfigService, DownloadOutcome, DownloadService,
    RecordingService, Selection,
};
use zoom_video_mover_lib::services_impl::AppServices;
use zoom_video_mover_lib::Config;

/// 照合用の表（`cd formal && lake exe vectors` が生成する）
const TABLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/formal/vectors/app_trace.tsv"
));

/// アプリの状態の列の名前（表の 4〜19 列目と同じ順。`AppTrace.appHeader`）
const APP_HEADER: [&str; 16] = [
    "screen",
    "credsFilled",
    "hasAuthCode",
    "isAuthenticating",
    "isDownloading",
    "isSearching",
    "isPaused",
    "isCancelling",
    "control",
    "authSession",
    "authUrlRequested",
    "exchanging",
    "recordings",
    "hasSelection",
    "hasDownloadLog",
    "errorRetry",
];

/// 表に現れるはずの出来事の表記（`AppTrace.allEvents` の 36 個）
const ALL_EVENT_TOKENS: [&str; 36] = [
    "clickTab:config",
    "clickTab:auth",
    "clickTab:recordings",
    "clickTab:progress",
    "editCredentials:0",
    "editCredentials:1",
    "loadConfig:0",
    "loadConfig:1",
    "startAuth",
    "editAuthCode:0",
    "editAuthCode:1",
    "completeAuth",
    "signOut",
    "search:0",
    "search:1",
    "setSelection:0",
    "setSelection:1",
    "startDownload",
    "pause",
    "resume",
    "cancel",
    "retry:0",
    "retry:1",
    "backToConfig",
    "authUrlGenerated",
    "authUrlFailed",
    "authComplete",
    "exchangeFailed",
    "sessionRestored",
    "restoreNothing",
    "recordingsLoaded",
    "searchFailed",
    "downloadProgress",
    "downloadComplete",
    "downloadCancelled",
    "downloadFailed",
];

/// どの画面もスクロールなしで全部入るウィンドウ
fn window_rect() -> egui::Rect {
    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 1400.0))
}

/// 返事を出してから、台帳の数と送信回数が期待どおりになるまで待つ時間の上限
const WAIT_TIMEOUT: Duration = Duration::from_secs(3);

/// 歩行の終わりに、止まっている呼び出しがすべて戻るまで待つ時間の上限
const RELEASE_TIMEOUT: Duration = Duration::from_secs(10);

// ---------------------------------------------------------------------------
// 表
// ---------------------------------------------------------------------------

/// 表の 1 行
#[derive(Debug, Clone)]
struct Row {
    walk: usize,
    step: usize,
    event: String,
    app: Vec<String>,
    /// pendingAuthUrl, pendingExchange, pendingSearch, pendingRestore, pendingDownload
    env: [usize; 5],
    actions: BTreeSet<String>,
}

impl Row {
    /// 台帳で止まっているはずの呼び出しの数（種類の順: AuthUrl, Exchange, Search, Restore, Download）
    fn pending(&self) -> [usize; 5] {
        self.env
    }
}

/// 表を読み、歩行ごとの行の列にする（歩行の番号の順。各歩行は 0 歩目から歩数の順）
fn parse_table() -> Vec<Vec<Row>> {
    let mut walks: Vec<Vec<Row>> = Vec::new();
    for (lineno, line) in TABLE.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!(cols.len(), 25, "{} 行目の列の数: {line}", lineno + 1);
        let num = |i: usize| -> usize {
            cols[i]
                .parse()
                .unwrap_or_else(|_| panic!("{} 行目の {} 列目が数でない", lineno + 1, i + 1))
        };
        let row = Row {
            walk: num(0),
            step: num(1),
            event: cols[2].to_string(),
            app: cols[3..19].iter().map(|s| s.to_string()).collect(),
            env: [num(19), num(20), num(21), num(22), num(23)],
            actions: cols[24].split(',').map(str::to_string).collect(),
        };
        match walks.last_mut() {
            Some(w) if w[0].walk == row.walk => {
                assert_eq!(
                    row.step,
                    w.len(),
                    "{} 行目: 歩行 {} の歩数が連続していない",
                    lineno + 1,
                    row.walk
                );
                w.push(row);
            }
            _ => {
                assert_eq!(
                    row.step,
                    0,
                    "{} 行目: 歩行が 0 歩目から始まらない",
                    lineno + 1
                );
                assert_eq!(row.event, "-");
                walks.push(vec![row]);
            }
        }
    }
    walks
}

// ---------------------------------------------------------------------------
// 出来事
// ---------------------------------------------------------------------------

/// バックグラウンドの処理の種類（添字は `Row::pending` の順）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    AuthUrl,
    Exchange,
    Search,
    Restore,
    Download,
}

impl Kind {
    const ALL: [Kind; 5] = [
        Kind::AuthUrl,
        Kind::Exchange,
        Kind::Search,
        Kind::Restore,
        Kind::Download,
    ];

    fn idx(self) -> usize {
        self as usize
    }

    fn pending_name(self) -> &'static str {
        match self {
            Kind::AuthUrl => "pendingAuthUrl",
            Kind::Exchange => "pendingExchange",
            Kind::Search => "pendingSearch",
            Kind::Restore => "pendingRestore",
            Kind::Download => "pendingDownload",
        }
    }
}

/// 止まっている呼び出しへの返事
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reply {
    /// AuthUrl / Exchange / Search: 成功、Restore: セッションあり
    Succeed,
    /// AuthUrl / Exchange / Search / Download: 失敗
    Fail,
    /// Restore: セッションなし（メッセージは送られない）
    Nothing,
    /// Download: 進捗を 1 件送り、止まったままでいる
    Progress,
    /// Download: 完了
    Complete,
    /// Download: キャンセルで終了
    Cancel,
    /// 歩行の終わり: 無害な値で戻る
    Release,
}

impl Reply {
    /// この返事で呼び出しが戻るか（進捗以外は戻る）
    fn finishes(self) -> bool {
        self != Reply::Progress
    }
}

/// どの呼び出しに返事をするか
#[derive(Debug, Clone, Copy)]
enum Pick {
    /// いちばん古いもの
    Oldest,
    /// アプリがハンドルを持つバッチ（最後に始まったもの。ハンドルがなければ食い違い）。
    /// モデルではバッチは同時に 1 つまでで、動いている間はアプリがハンドルを持つ（`AppDesign.flat_noOrphan`）
    Current,
}

#[derive(Debug, Clone, Copy)]
enum Ev {
    ClickTab(&'static str),
    EditCredentials(bool),
    LoadConfig(bool),
    StartAuth,
    EditAuthCode(bool),
    CompleteAuth,
    SignOut,
    Search(bool),
    SetSelection(bool),
    StartDownload,
    Pause,
    Resume,
    Cancel,
    Retry(bool),
    BackToConfig,
    Reply(Kind, Pick, Reply),
}

impl Ev {
    fn parse(token: &str) -> Option<Ev> {
        let (name, arg) = match token.split_once(':') {
            Some((n, a)) => (n, Some(a)),
            None => (token, None),
        };
        let flag = || match arg {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None,
        };
        let ev = match name {
            "clickTab" => Ev::ClickTab(match arg? {
                "config" => "設定",
                "auth" => "認証",
                "recordings" => "録画リスト",
                "progress" => "ダウンロード",
                _ => return None,
            }),
            "editCredentials" => Ev::EditCredentials(flag()?),
            "loadConfig" => Ev::LoadConfig(flag()?),
            "startAuth" => Ev::StartAuth,
            "editAuthCode" => Ev::EditAuthCode(flag()?),
            "completeAuth" => Ev::CompleteAuth,
            "signOut" => Ev::SignOut,
            "search" => Ev::Search(flag()?),
            "setSelection" => Ev::SetSelection(flag()?),
            "startDownload" => Ev::StartDownload,
            "pause" => Ev::Pause,
            "resume" => Ev::Resume,
            "cancel" => Ev::Cancel,
            "retry" => Ev::Retry(flag()?),
            "backToConfig" => Ev::BackToConfig,
            "authUrlGenerated" => Ev::Reply(Kind::AuthUrl, Pick::Oldest, Reply::Succeed),
            "authUrlFailed" => Ev::Reply(Kind::AuthUrl, Pick::Oldest, Reply::Fail),
            "authComplete" => Ev::Reply(Kind::Exchange, Pick::Oldest, Reply::Succeed),
            "exchangeFailed" => Ev::Reply(Kind::Exchange, Pick::Oldest, Reply::Fail),
            "sessionRestored" => Ev::Reply(Kind::Restore, Pick::Oldest, Reply::Succeed),
            "restoreNothing" => Ev::Reply(Kind::Restore, Pick::Oldest, Reply::Nothing),
            "recordingsLoaded" => Ev::Reply(Kind::Search, Pick::Oldest, Reply::Succeed),
            "searchFailed" => Ev::Reply(Kind::Search, Pick::Oldest, Reply::Fail),
            "downloadProgress" => Ev::Reply(Kind::Download, Pick::Current, Reply::Progress),
            "downloadComplete" => Ev::Reply(Kind::Download, Pick::Current, Reply::Complete),
            "downloadCancelled" => Ev::Reply(Kind::Download, Pick::Current, Reply::Cancel),
            "downloadFailed" => Ev::Reply(Kind::Download, Pick::Current, Reply::Fail),
            _ => return None,
        };
        // 引数のない出来事に引数が付いていたら読めない
        match ev {
            Ev::ClickTab(_)
            | Ev::EditCredentials(_)
            | Ev::LoadConfig(_)
            | Ev::EditAuthCode(_)
            | Ev::Search(_)
            | Ev::SetSelection(_)
            | Ev::Retry(_) => Some(ev),
            _ if arg.is_some() => None,
            _ => Some(ev),
        }
    }

    /// この出来事で戻る呼び出しの種類
    fn finished_kind(self) -> Option<Kind> {
        match self {
            Ev::Reply(kind, _, reply) if reply.finishes() => Some(kind),
            _ => None,
        }
    }

    /// この出来事でアプリへ送られるメッセージの数
    fn sends(self) -> usize {
        match self {
            Ev::Reply(_, _, Reply::Nothing) => 0,
            Ev::Reply(..) => 1,
            _ => 0,
        }
    }
}

// ---------------------------------------------------------------------------
// 台帳と、制御できるサービス
// ---------------------------------------------------------------------------

/// 止まっている呼び出し 1 つ
struct Call {
    seq: u64,
    kind: Kind,
    reply: Option<Reply>,
}

/// 台帳から読んだ数
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Counts {
    /// 止まっている呼び出しの数（種類ごと）
    pending: [usize; 5],
    /// これまでに始まった呼び出しの総数（種類ごと）
    started: [usize; 5],
    /// アプリの送信口から送られたメッセージの数
    sends: usize,
    /// サービスを持って動いているスレッドの数（認証・検索・ダウンロードのサービスごと）
    ///
    /// アプリは、スレッドを起動する前に UI スレッドでサービスの `Arc` を複製し、スレッドは終わるまでそれを持つ。
    /// そのため、操作の直後から（スレッドがまだ台帳に登録していなくても）起動したスレッドの数が正確に分かる。
    /// 台帳の数だけで待つと、余計に起動したスレッドが登録する前に「一致した」と判断してしまう。
    threads: [usize; 3],
}

impl Counts {
    /// 止まっている呼び出しの数から決まる、動いているスレッドの数
    fn threads_for(pending: &[usize; 5]) -> [usize; 3] {
        [
            pending[Kind::AuthUrl.idx()]
                + pending[Kind::Exchange.idx()]
                + pending[Kind::Restore.idx()],
            pending[Kind::Search.idx()],
            pending[Kind::Download.idx()],
        ]
    }
}

const THREAD_NAMES: [&str; 3] = [
    "threads:auth(AuthUrl+Exchange+Restore)",
    "threads:recording(Search)",
    "threads:download(Download)",
];

/// アプリに渡したサービス（`Arc` の数を数えるための弱い参照）
struct ServiceRefs {
    auth: Weak<TraceAuth>,
    recording: Weak<TraceRecording>,
    download: Weak<TraceDownload>,
}

impl ServiceRefs {
    /// サービスを持って動いているスレッドの数（アプリ自身が持つ 1 つを除く）
    fn threads(&self) -> [usize; 3] {
        [
            self.auth.strong_count().saturating_sub(1),
            self.recording.strong_count().saturating_sub(1),
            self.download.strong_count().saturating_sub(1),
        ]
    }
}

#[derive(Default)]
struct LedgerState {
    /// 止まっている呼び出し（始まった順）
    calls: Vec<Call>,
    started: [usize; 5],
    sends: usize,
    released: bool,
    next_seq: u64,
    services: Option<ServiceRefs>,
}

impl LedgerState {
    fn counts(&self) -> Counts {
        let mut pending = [0; 5];
        for c in &self.calls {
            pending[c.kind.idx()] += 1;
        }
        Counts {
            pending,
            started: self.started,
            sends: self.sends,
            threads: self.services.as_ref().map_or([0; 3], ServiceRefs::threads),
        }
    }
}

/// 歩行ごとの台帳（サービスとテストで共有する）
#[derive(Default)]
struct Ledger {
    state: Mutex<LedgerState>,
    changed: Condvar,
}

impl Ledger {
    fn lock(&self) -> MutexGuard<'_, LedgerState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// サービスの呼び出し（別スレッド）から: 台帳に登録し、返事が届くまで止まる
    ///
    /// 進捗の返事なら `sender` でメッセージを 1 件送って、また止まる。それ以外の返事では、台帳から外れて戻る。
    fn block(&self, kind: Kind, sender: Option<&UiSender>) -> Reply {
        let seq = {
            let mut s = self.lock();
            let seq = s.next_seq;
            s.next_seq += 1;
            s.calls.push(Call {
                seq,
                kind,
                reply: None,
            });
            s.started[kind.idx()] += 1;
            seq
        };
        self.changed.notify_all();
        loop {
            let mut s = self.lock();
            loop {
                if s.released {
                    break;
                }
                let call = s.calls.iter().find(|c| c.seq == seq).expect("自分の登録");
                if call.reply.is_some() {
                    break;
                }
                s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            let reply = if s.released {
                Reply::Release
            } else {
                let call = s
                    .calls
                    .iter_mut()
                    .find(|c| c.seq == seq)
                    .expect("自分の登録");
                call.reply.take().expect("返事")
            };
            if reply == Reply::Progress {
                // 送信口は再描画コールバックで台帳を触るので、ロックを放してから送る
                drop(s);
                sender
                    .expect("進捗はダウンロードにだけ返す")
                    .send(AppMessage::DownloadProgress(DownloadProgressEvent::Notice(
                        "progress".to_string(),
                    )));
                continue;
            }
            s.calls.retain(|c| c.seq != seq);
            drop(s);
            self.changed.notify_all();
            return reply;
        }
    }

    /// アプリの再描画コールバックから: 送信を 1 回数える
    fn count_send(&self) {
        self.lock().sends += 1;
        self.changed.notify_all();
    }

    /// テストから: `kind` の止まっている呼び出しの 1 つに返事をする
    ///
    /// `newest` が真なら最後に始まったもの。偽なら、いちばん古いもの。
    fn reply(&self, kind: Kind, newest: bool, reply: Reply) -> Result<(), String> {
        let mut s = self.lock();
        let seqs: Vec<u64> = s
            .calls
            .iter()
            .filter(|c| c.kind == kind)
            .map(|c| c.seq)
            .collect();
        let seq = if newest { seqs.last() } else { seqs.first() };
        let Some(&seq) = seq else {
            return Err(format!("{kind:?} の止まっている呼び出しがない"));
        };
        let call = s.calls.iter_mut().find(|c| c.seq == seq).expect("登録済み");
        if call.reply.is_some() {
            return Err(format!(
                "{kind:?} の呼び出しに、前の返事がまだ処理されていない"
            ));
        }
        call.reply = Some(reply);
        drop(s);
        self.changed.notify_all();
        Ok(())
    }

    fn counts(&self) -> Counts {
        self.lock().counts()
    }

    /// 数が条件を満たすまで待つ（だめなら、最後に読んだ数）
    ///
    /// 台帳の変化は通知で起きるが、スレッドの終わり（`Arc` の解放）は通知されないので、短い間隔でも読み直す。
    fn wait_until(&self, timeout: Duration, done: impl Fn(&Counts) -> bool) -> Result<(), Counts> {
        let deadline = Instant::now() + timeout;
        let mut s = self.lock();
        loop {
            let actual = s.counts();
            if done(&actual) {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(actual);
            }
            let slice = (deadline - now).min(Duration::from_millis(1));
            s = self
                .changed
                .wait_timeout(s, slice)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// 台帳の数・送信回数・動いているスレッドの数が `expected` になるまで待つ
    fn wait_for(&self, expected: &Counts, timeout: Duration) -> Result<(), Counts> {
        self.wait_until(timeout, |c| c == expected)
    }

    /// 歩行の終わり: 止まっている呼び出しをすべて無害な値で戻し、スレッドが終わるまで待つ（終われば真）
    fn release(&self) -> bool {
        self.lock().released = true;
        self.changed.notify_all();
        self.wait_until(RELEASE_TIMEOUT, |c| {
            c.pending == [0; 5] && c.threads == [0; 3]
        })
        .is_ok()
    }
}

fn session() -> Arc<dyn TokenProvider> {
    Arc::new(StaticTokenProvider::new("token"))
}

fn forced_failure() -> Box<dyn std::error::Error + Send + Sync> {
    "forced failure".into()
}

/// 会議 1 件・ファイル 1 件の検索結果
fn one_recording() -> RecordingSearchResponse {
    RecordingSearchResponse {
        from: "2025-01-01".to_string(),
        to: "2025-01-31".to_string(),
        page_count: 1,
        page_size: 30,
        total_records: 1,
        next_page_token: None,
        meetings: vec![MeetingRecording {
            uuid: "uuid-1".to_string(),
            id: 1,
            account_id: String::new(),
            host_id: String::new(),
            topic: "Meeting".to_string(),
            meeting_type: 2,
            start_time: "2025-01-02T00:00:00Z".to_string(),
            timezone: String::new(),
            duration: 10,
            total_size: 100,
            recording_count: 1,
            recording_files: vec![RecordingFile {
                id: "f1".to_string(),
                meeting_id: "1".to_string(),
                recording_start: String::new(),
                recording_end: String::new(),
                file_type: RecordingFileType::MP4,
                file_extension: "MP4".to_string(),
                file_size: 100,
                play_url: None,
                download_url: "https://example.invalid/f1".to_string(),
                status: String::new(),
                recording_type: String::new(),
            }],
        }],
    }
}

/// 設定ファイル: 「設定を読込」で返す中身はテストが直前に指定する（真なら ID と Secret がともに空でない）
struct TraceConfig {
    filled: Arc<AtomicBool>,
}

impl ConfigService for TraceConfig {
    fn load_config(&self, _path: &str) -> Result<Config, Box<dyn std::error::Error>> {
        let filled = self.filled.load(Ordering::SeqCst);
        Ok(Config {
            client_id: "id".to_string(),
            client_secret: if filled { "secret" } else { "" }.to_string(),
            redirect_uri: None,
        })
    }

    fn save_config(&self, _config: &Config, _path: &str) -> Result<(), Box<dyn std::error::Error>> {
        Ok(())
    }

    fn create_sample_config(&self, _path: &str) -> Result<(), Box<dyn std::error::Error>> {
        Ok(())
    }

    fn migrate_legacy_config(
        &self,
        _legacy_path: &str,
        _target_path: &str,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        Ok(false)
    }
}

struct TraceAuth {
    ledger: Arc<Ledger>,
}

impl AuthService for TraceAuth {
    fn generate_auth_url(
        &self,
        _client_id: &str,
        _client_secret: &str,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        match self.ledger.block(Kind::AuthUrl, None) {
            Reply::Succeed => Ok("https://example.invalid/oauth/authorize".to_string()),
            _ => Err(forced_failure()),
        }
    }

    fn exchange_code_for_token(
        &self,
        _client_id: &str,
        _client_secret: &str,
        _auth_input: &str,
    ) -> Result<Arc<dyn TokenProvider>, Box<dyn std::error::Error + Send + Sync>> {
        match self.ledger.block(Kind::Exchange, None) {
            Reply::Succeed => Ok(session()),
            _ => Err(forced_failure()),
        }
    }

    fn restore_session(
        &self,
        _client_id: &str,
        _client_secret: &str,
    ) -> Result<Option<Arc<dyn TokenProvider>>, Box<dyn std::error::Error + Send + Sync>> {
        match self.ledger.block(Kind::Restore, None) {
            Reply::Succeed => Ok(Some(session())),
            _ => Ok(None),
        }
    }

    fn sign_out(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Ok(())
    }
}

struct TraceRecording {
    ledger: Arc<Ledger>,
}

impl RecordingService for TraceRecording {
    fn get_recordings(
        &self,
        _token_provider: Arc<dyn TokenProvider>,
        _user_id: &str,
        _from_date: &str,
        _to_date: &str,
        _progress_sender: UiSender,
    ) -> Result<RecordingSearchResponse, Box<dyn std::error::Error + Send + Sync>> {
        match self.ledger.block(Kind::Search, None) {
            Reply::Succeed => Ok(one_recording()),
            _ => Err(forced_failure()),
        }
    }
}

struct TraceBrowser;

impl BrowserLauncher for TraceBrowser {
    fn open_url(&self, _url: &str) -> Result<(), Box<dyn std::error::Error>> {
        Ok(())
    }
}

struct TraceDownload {
    ledger: Arc<Ledger>,
}

impl DownloadService for TraceDownload {
    fn download_files(
        &self,
        _token_provider: Arc<dyn TokenProvider>,
        _recordings: &RecordingSearchResponse,
        _selected_recordings: &[Selection],
        _output_dir: &str,
        sender: UiSender,
        control: DownloadControl,
    ) -> Result<DownloadOutcome, Box<dyn std::error::Error + Send + Sync>> {
        match self.ledger.block(Kind::Download, Some(&sender)) {
            Reply::Cancel => Ok(DownloadOutcome::Cancelled(vec![])),
            // キャンセル済みの制御で `Err` を返すと、`start_download` のクロージャが DownloadCancelled に
            // 変えてしまう。パニックで抜けると、`spawn_guarded` が Error（retry = Download）を送る。
            // `resume_unwind` はパニックフックを呼ばないので、出力は汚れない
            Reply::Fail if control.is_cancelled() => {
                std::panic::resume_unwind(Box::new("forced failure"))
            }
            Reply::Fail => Err(forced_failure()),
            _ => Ok(DownloadOutcome::Completed(vec![])),
        }
    }
}

// ---------------------------------------------------------------------------
// 実物のアプリの読み取り
// ---------------------------------------------------------------------------

fn bit(b: bool) -> String {
    if b { "1" } else { "0" }.to_string()
}

/// (A) アプリの状態 16 列（`APP_HEADER` の順）
fn app_columns(app: &ZoomDownloaderApp) -> Vec<String> {
    let screen = match app.current_screen() {
        AppScreen::Config => "config",
        AppScreen::Auth => "auth",
        AppScreen::Recordings => "recordings",
        AppScreen::Progress => "progress",
        AppScreen::Error => "error",
    };
    let control = match app.download_control_state() {
        None => "none",
        Some(ControlState::Running) => "running",
        Some(ControlState::Paused) => "paused",
        Some(ControlState::Cancelled) => "cancelled",
    };
    let retry = match app.error_retry() {
        None => "none",
        Some(RetryAction::GenerateAuthUrl) => "generateAuthUrl",
        Some(RetryAction::ExchangeToken) => "exchangeToken",
        Some(RetryAction::FetchRecordings) => "fetchRecordings",
        Some(RetryAction::Download) => "download",
    };
    vec![
        screen.to_string(),
        bit(app.credentials_filled()),
        bit(app.auth_code_nonempty()),
        bit(app.is_authenticating()),
        bit(app.is_downloading()),
        bit(app.is_searching()),
        bit(app.is_download_paused()),
        bit(app.is_cancelling()),
        control.to_string(),
        bit(app.is_authenticated()),
        bit(app.auth_url_requested()),
        bit(app.exchanging()),
        bit(app.recordings().is_some()),
        bit(app.has_selection()),
        bit(!app.download_progress_log().is_empty()),
        retry.to_string(),
    ]
}

const TAB_LABELS: [(&str, &str); 4] = [
    ("設定", "clickTab:config"),
    ("認証", "clickTab:auth"),
    ("録画リスト", "clickTab:recordings"),
    ("ダウンロード", "clickTab:progress"),
];

/// モデルにない既知のボタン（状態 16 列を変えない）
const KNOWN_EXTRA_BUTTONS: [&str; 6] = [
    "設定を保存",
    "コピー",
    "ブラウザで開く",
    "検索中...",
    "キャンセル中...",
    "ログ出力",
];

const CLIENT_ID_LABEL: &str = "Client ID";
const AUTH_CODE_LABEL: &str = "Authorization Code (or the full redirect URL)";

/// タブの行の縦位置（「設定」のタブのボタンの中心）
fn tab_row_y(m: &Measured) -> Result<f32, String> {
    let tabs: Vec<&Node> = m
        .all(Role::Button)
        .into_iter()
        .filter(|n| n.label.as_deref() == Some("設定"))
        .collect();
    match tabs.as_slice() {
        [one] => Ok(one.rect.center().y),
        _ => Err(format!("「設定」のタブのボタンが {} 個ある", tabs.len())),
    }
}

fn on_tab_row(n: &Node, tab_y: f32) -> bool {
    (n.rect.center().y - tab_y).abs() < 1.0
}

fn has_label(m: &Measured, text: &str) -> bool {
    m.count(Role::Label, text) > 0
}

/// (C) 押せる操作の集合（`AppTrace.userActions` の名前）
fn enabled_actions(m: &Measured, window: egui::Rect) -> Result<BTreeSet<String>, String> {
    let tab_y = tab_row_y(m)?;
    let mut out = BTreeSet::new();
    let mut add = |name: &str| {
        out.insert(name.to_string());
    };
    let (mut select_all, mut deselect_all) = (false, false);
    for b in m.all(Role::Button) {
        let label = b.label.as_deref().unwrap_or("");
        if !window.contains_rect(b.rect) {
            return Err(format!(
                "ボタン {label:?} がウィンドウの外にある: {:?}",
                b.rect
            ));
        }
        let enabled = !b.disabled;
        if on_tab_row(b, tab_y) {
            if let Some((_, name)) = TAB_LABELS.iter().find(|(l, _)| *l == label) {
                add(name);
                continue;
            }
        }
        match label {
            "設定を読込" => add("loadConfig"),
            // 未認証の「認証開始」と、コード待ちの「URL を再生成」は、同じ操作（`startAuth`）
            "認証開始" | "URL を再生成" if enabled => add("startAuth"),
            "認証完了" if enabled => add("completeAuth"),
            "Reset Authentication" => add("signOut"),
            "検索実行" => add("search"),
            "全選択" => select_all = true,
            "全解除" => deselect_all = true,
            "ダウンロード" if enabled => add("startDownload"),
            "一時停止" if enabled => add("pause"),
            "再開" if enabled => add("resume"),
            "キャンセル" if enabled => add("cancel"),
            "リトライ" => add("retry"),
            "設定に戻る" => add("backToConfig"),
            "認証開始" | "URL を再生成" | "認証完了" | "ダウンロード" | "一時停止" | "再開"
            | "キャンセル" => {}
            l if KNOWN_EXTRA_BUTTONS.contains(&l) => {}
            l => {
                return Err(format!(
                    "モデルが知らないボタン {l:?}（無効: {}）が現れた",
                    b.disabled
                ))
            }
        }
    }
    if select_all && deselect_all {
        add("setSelection");
    }
    if has_label(m, CLIENT_ID_LABEL) {
        add("editCredentials");
    }
    if has_label(m, AUTH_CODE_LABEL) {
        add("editAuthCode");
    }
    Ok(out)
}

/// 前のフレームから、条件に合うボタンをちょうど 1 つ探し、存在・有効・ウィンドウ内を確かめてクリックする
fn click_button(
    probe: &mut Probe,
    app: &mut ZoomDownloaderApp,
    m: &Measured,
    what: &str,
    hit: impl Fn(&Node) -> bool,
) -> Result<(), String> {
    let hits: Vec<&Node> = m.all(Role::Button).into_iter().filter(|n| hit(n)).collect();
    let node = match hits.as_slice() {
        [one] => *one,
        _ => return Err(format!("ボタン「{what}」が {} 個ある", hits.len())),
    };
    if node.disabled {
        return Err(format!("ボタン「{what}」が無効"));
    }
    if !probe.window().contains_rect(node.rect) {
        return Err(format!(
            "ボタン「{what}」がウィンドウの外にある: {:?}",
            node.rect
        ));
    }
    probe.click(app, node.rect.center());
    Ok(())
}

fn click_label(
    probe: &mut Probe,
    app: &mut ZoomDownloaderApp,
    m: &Measured,
    label: &str,
) -> Result<(), String> {
    click_button(probe, app, m, label, |n| n.label.as_deref() == Some(label))
}

/// 検索期間の欄に入れる値（妥当 / 開始 > 終了）
fn set_dates(app: &mut ZoomDownloaderApp, ok: bool) {
    if ok {
        app.set_search_dates("2025-01-01", "2025-01-31");
    } else {
        app.set_search_dates("2025-02-01", "2025-01-01");
    }
}

/// 出来事を実物の経路で適用する（起こせなければ、その理由）
fn apply(
    ev: Ev,
    probe: &mut Probe,
    app: &mut ZoomDownloaderApp,
    m: &Measured,
    ledger: &Ledger,
    config_filled: &AtomicBool,
) -> Result<(), String> {
    match ev {
        Ev::ClickTab(label) => {
            let tab_y = tab_row_y(m)?;
            click_button(probe, app, m, &format!("{label}（タブ）"), |n| {
                n.label.as_deref() == Some(label) && on_tab_row(n, tab_y)
            })
        }
        Ev::EditCredentials(filled) => {
            if !has_label(m, CLIENT_ID_LABEL) {
                return Err("「Client ID」の欄がない".to_string());
            }
            app.set_credentials("id", if filled { "secret" } else { "" });
            Ok(())
        }
        Ev::LoadConfig(filled) => {
            config_filled.store(filled, Ordering::SeqCst);
            click_label(probe, app, m, "設定を読込")
        }
        // 未認証なら「認証開始」、コード待ちなら「URL を再生成」（どちらか 1 つだけが出る）
        Ev::StartAuth => click_button(probe, app, m, "認証開始 / URL を再生成", |n| {
            matches!(n.label.as_deref(), Some("認証開始" | "URL を再生成"))
        }),
        Ev::EditAuthCode(non_empty) => {
            if !has_label(m, AUTH_CODE_LABEL) {
                return Err("認可コードの欄がない".to_string());
            }
            app.set_auth_code(if non_empty { "code" } else { "" });
            Ok(())
        }
        Ev::CompleteAuth => click_label(probe, app, m, "認証完了"),
        Ev::SignOut => click_label(probe, app, m, "Reset Authentication"),
        Ev::Search(ok) => {
            set_dates(app, ok);
            click_label(probe, app, m, "検索実行")
        }
        Ev::SetSelection(true) => click_label(probe, app, m, "全選択"),
        Ev::SetSelection(false) => click_label(probe, app, m, "全解除"),
        Ev::StartDownload => {
            let tab_y = tab_row_y(m)?;
            click_button(
                probe,
                app,
                m,
                "ダウンロード（録画リスト）",
                |n| n.label.as_deref() == Some("ダウンロード") && !on_tab_row(n, tab_y),
            )
        }
        Ev::Pause => click_label(probe, app, m, "一時停止"),
        Ev::Resume => click_label(probe, app, m, "再開"),
        Ev::Cancel => click_label(probe, app, m, "キャンセル"),
        Ev::Retry(ok) => {
            set_dates(app, ok);
            click_label(probe, app, m, "リトライ")
        }
        Ev::BackToConfig => click_label(probe, app, m, "設定に戻る"),
        Ev::Reply(kind, pick, reply) => {
            let newest = match pick {
                Pick::Oldest => false,
                Pick::Current => {
                    if app.download_control_state().is_none() {
                        return Err(
                            "アプリがダウンロードのハンドルを持っていない（download_control_state() が None）"
                                .to_string(),
                        );
                    }
                    true
                }
            };
            ledger.reply(kind, newest, reply)
        }
    }
}

// ---------------------------------------------------------------------------
// 歩行の実行
// ---------------------------------------------------------------------------

/// 食い違い 1 件
#[derive(Debug, Clone)]
struct Mismatch {
    walk: usize,
    step: usize,
    event: String,
    item: String,
    expected: String,
    actual: String,
}

#[derive(Default)]
struct WalkOutcome {
    /// 比べた歩数（0 歩目を含む）
    checked: usize,
    /// 実行できた出来事の表記
    executed: BTreeSet<String>,
    mismatches: Vec<Mismatch>,
    /// 今の歩（パニックの記録用）
    at: (usize, String),
}

impl WalkOutcome {
    fn record(&mut self, row: &Row, item: &str, expected: String, actual: String) {
        self.mismatches.push(Mismatch {
            walk: row.walk,
            step: row.step,
            event: row.event.clone(),
            item: item.to_string(),
            expected,
            actual,
        });
    }
}

/// 台帳の数の食い違いを、項目ごとに記録する
fn record_counts(out: &mut WalkOutcome, row: &Row, expected: &Counts, actual: &Counts) {
    for k in Kind::ALL {
        let i = k.idx();
        if expected.pending[i] != actual.pending[i] {
            out.record(
                row,
                k.pending_name(),
                expected.pending[i].to_string(),
                actual.pending[i].to_string(),
            );
        }
        if expected.started[i] != actual.started[i] {
            out.record(
                row,
                &format!("started:{k:?}"),
                expected.started[i].to_string(),
                actual.started[i].to_string(),
            );
        }
    }
    if expected.sends != actual.sends {
        out.record(
            row,
            "sends",
            expected.sends.to_string(),
            actual.sends.to_string(),
        );
    }
    for (i, name) in THREAD_NAMES.iter().enumerate() {
        if expected.threads[i] != actual.threads[i] {
            out.record(
                row,
                name,
                expected.threads[i].to_string(),
                actual.threads[i].to_string(),
            );
        }
    }
}

/// 1 歩の (A)(B)(C) を比べ、食い違いを記録する（食い違いがあれば偽）
fn check_step(
    out: &mut WalkOutcome,
    row: &Row,
    app: &ZoomDownloaderApp,
    m: &Measured,
    ledger: &Ledger,
    expected: &Counts,
    window: egui::Rect,
) -> bool {
    let before = out.mismatches.len();
    // (A)
    let actual = app_columns(app);
    for (i, name) in APP_HEADER.iter().enumerate() {
        if actual[i] != row.app[i] {
            out.record(row, name, row.app[i].clone(), actual[i].clone());
        }
    }
    // (B)
    let counts = ledger.counts();
    if counts != *expected {
        record_counts(out, row, expected, &counts);
    }
    // (C)
    match enabled_actions(m, window) {
        Ok(actions) => {
            if actions != row.actions {
                let missing: Vec<&String> = row.actions.difference(&actions).collect();
                let extra: Vec<&String> = actions.difference(&row.actions).collect();
                out.record(
                    row,
                    "enabled",
                    row.actions.iter().cloned().collect::<Vec<_>>().join(","),
                    format!(
                        "{}（足りない: {missing:?}、余分: {extra:?}）",
                        actions.iter().cloned().collect::<Vec<_>>().join(",")
                    ),
                );
            }
        }
        Err(e) => out.record(row, "enabled", "（ボタンの読み取り）".to_string(), e),
    }
    if out.mismatches.len() == before {
        out.checked += 1;
        true
    } else {
        false
    }
}

/// 歩行の本体（食い違いが出たら、そこで打ち切る）
fn drive(
    rows: &[Row],
    app: &mut ZoomDownloaderApp,
    ledger: &Ledger,
    config_filled: &AtomicBool,
    out: &mut WalkOutcome,
) {
    let window = window_rect();
    let mut probe = Probe::with_window(window);
    let mut expected = Counts::default();
    out.at = (0, rows[0].event.clone());
    let mut measured = probe.frames(app, 2);
    if !check_step(out, &rows[0], app, &measured, ledger, &expected, window) {
        return;
    }
    for row in &rows[1..] {
        out.at = (row.step, row.event.clone());
        let Some(ev) = Ev::parse(&row.event) else {
            out.record(row, "event", "読める出来事".to_string(), row.event.clone());
            return;
        };
        // 期待する台帳の数: 始まった数 = 止まっている数の増減 + この歩で戻した数
        let pending = row.pending();
        for k in Kind::ALL {
            let i = k.idx();
            let finished = usize::from(ev.finished_kind() == Some(k));
            let Some(new) = (pending[i] + finished).checked_sub(expected.pending[i]) else {
                out.record(
                    row,
                    &format!("table:{}", k.pending_name()),
                    format!("{} 以上", expected.pending[i].saturating_sub(finished)),
                    pending[i].to_string(),
                );
                return;
            };
            expected.started[i] += new;
        }
        expected.pending = pending;
        expected.threads = Counts::threads_for(&pending);
        expected.sends += ev.sends();

        if let Err(e) = apply(ev, &mut probe, app, &measured, ledger, config_filled) {
            out.record(row, "operation", "起こせる".to_string(), e);
            return;
        }
        out.executed.insert(row.event.clone());
        if let Err(actual) = ledger.wait_for(&expected, WAIT_TIMEOUT) {
            record_counts(out, row, &expected, &actual);
            return;
        }
        measured = probe.frames(app, 2);
        if !check_step(out, row, app, &measured, ledger, &expected, window) {
            return;
        }
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// 1 つの歩行を、新しいアプリと新しい台帳で実行する
fn run_walk(rows: &[Row]) -> WalkOutcome {
    let ledger = Arc::new(Ledger::default());
    let config_filled = Arc::new(AtomicBool::new(true));
    let auth = Arc::new(TraceAuth {
        ledger: Arc::clone(&ledger),
    });
    let recording = Arc::new(TraceRecording {
        ledger: Arc::clone(&ledger),
    });
    let download = Arc::new(TraceDownload {
        ledger: Arc::clone(&ledger),
    });
    ledger.lock().services = Some(ServiceRefs {
        auth: Arc::downgrade(&auth),
        recording: Arc::downgrade(&recording),
        download: Arc::downgrade(&download),
    });
    // 強い参照はアプリだけが持つ（以後の強い参照は、サービスを持って動いているスレッド）
    let services = AppServices {
        config_service: Box::new(TraceConfig {
            filled: Arc::clone(&config_filled),
        }),
        auth_service: auth,
        recording_service: recording,
        browser_launcher: Box::new(TraceBrowser),
        download_service: download,
    };
    let mut app = ZoomDownloaderApp::new_with_services(services);
    {
        let ledger = Arc::clone(&ledger);
        app.set_repaint_for_test(Arc::new(move || ledger.count_send()));
    }
    let mut out = WalkOutcome::default();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        drive(rows, &mut app, &ledger, &config_filled, &mut out)
    }));
    if let Err(payload) = result {
        let (step, event) = out.at.clone();
        out.mismatches.push(Mismatch {
            walk: rows[0].walk,
            step,
            event,
            item: "panic".to_string(),
            expected: String::new(),
            actual: panic_text(payload.as_ref()),
        });
    }
    // 必ず止まっている呼び出しを戻して、スレッドを終わらせる
    if !ledger.release() {
        let last = rows.last().expect("行がある");
        out.record(
            last,
            "release",
            "止まっている呼び出しがすべて戻る".to_string(),
            format!("{:?}", ledger.counts()),
        );
    }
    drop(app);
    out
}

/// 表のすべての歩行を、実物の GUI で照合する
#[test]
fn app_trace_matches_model() {
    let started_at = Instant::now();
    let walks = parse_table();
    let table_tokens: BTreeSet<&str> = walks
        .iter()
        .flat_map(|w| w[1..].iter().map(|r| r.event.as_str()))
        .collect();
    for token in &table_tokens {
        assert!(Ev::parse(token).is_some(), "読めない出来事: {token}");
    }
    let total_rows: usize = walks.iter().map(Vec::len).sum();

    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, WalkOutcome)>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for w in 0..workers {
            std::thread::Builder::new()
                .name(format!("app-trace-{w}"))
                .stack_size(16 * 1024 * 1024)
                .spawn_scoped(scope, || loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(rows) = walks.get(i) else { break };
                    let outcome = run_walk(rows);
                    results
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((i, outcome));
                })
                .expect("ワーカーを起動できる");
        }
    });
    let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    results.sort_by_key(|(i, _)| *i);

    let checked: usize = results.iter().map(|(_, o)| o.checked).sum();
    let executed: BTreeSet<String> = results
        .iter()
        .flat_map(|(_, o)| o.executed.iter().cloned())
        .collect();
    let mismatches: Vec<&Mismatch> = results
        .iter()
        .flat_map(|(_, o)| o.mismatches.iter())
        .collect();
    let failed_walks = results
        .iter()
        .filter(|(_, o)| !o.mismatches.is_empty())
        .count();
    let elapsed = started_at.elapsed();
    println!(
        "app_trace: 歩行 {}（食い違い {failed_walks}）、表の歩数 {total_rows}、照合した歩数 {checked}、食い違い {} 件、ワーカー {workers}、{:.1} 秒",
        walks.len(),
        mismatches.len(),
        elapsed.as_secs_f64()
    );

    if !mismatches.is_empty() {
        let mut kinds: BTreeMap<(String, String), usize> = BTreeMap::new();
        for m in &mismatches {
            *kinds.entry((m.event.clone(), m.item.clone())).or_default() += 1;
        }
        let head: Vec<String> = mismatches
            .iter()
            .take(30)
            .map(|m| {
                format!(
                    "  歩行 {} / {} 歩目 / {} / {}: 期待 {:?}、実際 {:?}",
                    m.walk, m.step, m.event, m.item, m.expected, m.actual
                )
            })
            .collect();
        let summary: Vec<String> = kinds
            .iter()
            .map(|((event, item), n)| format!("  {event} × {item}: {n}"))
            .collect();
        panic!(
            "モデルと実装の食い違い {} 件（歩行 {failed_walks} 本で打ち切り）\n先頭 30 件:\n{}\n種類別（出来事 × 項目）:\n{}",
            mismatches.len(),
            head.join("\n"),
            summary.join("\n")
        );
    }

    // 素通りしていないこと（表は 261 本・19,565 行）
    assert!(walks.len() >= 255, "歩行が少ない: {}", walks.len());
    assert!(checked >= 19_000, "照合した歩数が少ない: {checked}");
    assert_eq!(checked, total_rows, "表のすべての歩を照合していない");
    let all: BTreeSet<&str> = ALL_EVENT_TOKENS.iter().copied().collect();
    assert_eq!(table_tokens, all, "表に現れる出来事が 36 種類でない");
    let executed_ref: BTreeSet<&str> = executed.iter().map(String::as_str).collect();
    assert_eq!(executed_ref, all, "実行していない出来事がある");
}

/// 照合の仕組みの確認: 無効なボタン（認可コードが空のときの「認証完了」）は `disabled == true`、
/// 有効なボタンは `false` と読めること
#[test]
fn app_trace_reads_disabled_buttons() {
    let mut app = ZoomDownloaderApp::new_with_services(mock_services());
    app.set_credentials("id", "secret");
    app.set_current_screen(AppScreen::Auth);
    app.sender()
        .send(AppMessage::AuthUrlGenerated(
            "https://example.invalid/oauth/authorize".to_string(),
        ))
        .unwrap();
    let mut probe = Probe::with_window(window_rect());
    let button = |m: &Measured, label: &str| -> Node {
        let hits: Vec<&Node> = m
            .all(Role::Button)
            .into_iter()
            .filter(|n| n.label.as_deref() == Some(label))
            .collect();
        assert_eq!(hits.len(), 1, "ボタン {label:?}");
        hits[0].clone()
    };

    let m = probe.frames(&mut app, 2);
    assert!(app.is_authenticating());
    assert!(!app.auth_code_nonempty());
    assert!(button(&m, "認証完了").disabled, "認可コードが空なら無効");
    assert!(!button(&m, "コピー").disabled);
    assert!(!button(&m, "設定").disabled);
    // コード待ちの画面には「認証開始」はなく、「URL を再生成」が `startAuth` として有効
    assert!(!button(&m, "URL を再生成").disabled);
    assert_eq!(m.count(Role::Button, "認証開始"), 0);
    let actions = enabled_actions(&m, window_rect()).unwrap();
    assert!(!actions.contains("completeAuth"), "{actions:?}");
    assert!(actions.contains("editAuthCode"), "{actions:?}");
    assert!(actions.contains("startAuth"), "{actions:?}");

    app.set_auth_code("code");
    let m = probe.frames(&mut app, 2);
    assert!(!button(&m, "認証完了").disabled, "認可コードがあれば有効");
    let actions = enabled_actions(&m, window_rect()).unwrap();
    assert!(actions.contains("completeAuth"), "{actions:?}");
}

/// 照合の仕組みの確認: 処理中に押せない表示になるボタン（認証 URL の生成中の「認証開始」と「URL を再生成」、
/// 認可コードの交換中の「認証完了」）は `disabled == true` と読め、押せる操作に数えないこと。
/// 無効のボタンを押しても、2 つ目の処理は始まらない（サービスは、押せたときの回数しか呼ばれない）。
/// 「URL を再生成」は、交換中でも押せる
///
/// Lean: `AppState.enabled` の `.startAuth`・`.completeAuth`、`enabled_single_flight`
#[test]
fn app_trace_reads_buttons_disabled_while_in_flight() {
    use std::sync::mpsc;
    use zoom_video_mover_lib::services::MockAuthService;

    // サービスの返事は、テストが合図するまで止めておく
    // （認証 URL: 合図 1 つで 1 回分を返す。交換: 送信側を drop すると返す）
    let (url_gate, url_wait) = mpsc::channel::<()>();
    let (exchange_gate, exchange_wait) = mpsc::channel::<()>();
    let url_wait = Mutex::new(url_wait);
    let exchange_wait = Mutex::new(exchange_wait);
    let mut auth = MockAuthService::new();
    // 「認証開始」で 1 回、「URL を再生成」で 1 回
    auth.expect_generate_auth_url()
        .times(2)
        .returning(move |_, _| {
            let _ = url_wait.lock().unwrap().recv();
            Ok("https://example.invalid/oauth/authorize".to_string())
        });
    auth.expect_exchange_code_for_token()
        .times(1)
        .returning(move |_, _, _| {
            let _ = exchange_wait.lock().unwrap().recv();
            Err("forced failure".into())
        });
    let mut services = mock_services();
    services.auth_service = Arc::new(auth);
    let mut app = ZoomDownloaderApp::new_with_services(services);
    app.set_credentials("id", "secret");
    app.set_current_screen(AppScreen::Auth);
    let mut probe = Probe::with_window(window_rect());
    let button = |m: &Measured, label: &str| -> Node {
        let hits: Vec<&Node> = m
            .all(Role::Button)
            .into_iter()
            .filter(|n| n.label.as_deref() == Some(label))
            .collect();
        assert_eq!(hits.len(), 1, "ボタン {label:?}");
        hits[0].clone()
    };
    let wait_frames = |probe: &mut Probe,
                       app: &mut ZoomDownloaderApp,
                       what: &str,
                       done: &dyn Fn(&ZoomDownloaderApp) -> bool| {
        let deadline = Instant::now() + WAIT_TIMEOUT;
        loop {
            let m = probe.frames(app, 1);
            if done(app) {
                return m;
            }
            assert!(Instant::now() < deadline, "待ちきれなかった: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    // 「認証開始」: 生成中は無効
    let m = probe.frames(&mut app, 2);
    assert!(!button(&m, "認証開始").disabled);
    assert!(enabled_actions(&m, window_rect())
        .unwrap()
        .contains("startAuth"));
    let start = button(&m, "認証開始").rect.center();
    probe.click(&mut app, start);
    let m = probe.frames(&mut app, 2);
    assert!(app.auth_url_requested());
    assert!(button(&m, "認証開始").disabled, "認証 URL の生成中は無効");
    let actions = enabled_actions(&m, window_rect()).unwrap();
    assert!(!actions.contains("startAuth"), "{actions:?}");
    probe.click(&mut app, start); // 無効なので、2 つ目の生成は始まらない
    url_gate.send(()).unwrap();
    wait_frames(&mut probe, &mut app, "認証 URL", &|a| {
        a.is_authenticating()
    });
    assert!(!app.auth_url_requested());

    // 「認証完了」: 交換中は無効。「URL を再生成」は交換中でも有効
    app.set_auth_code("code");
    let m = probe.frames(&mut app, 2);
    assert!(!button(&m, "認証完了").disabled);
    let complete = button(&m, "認証完了").rect.center();
    probe.click(&mut app, complete);
    let m = probe.frames(&mut app, 2);
    assert!(app.exchanging());
    assert!(app.is_authenticating(), "結果が届くまでコード待ちのまま");
    assert!(button(&m, "認証完了").disabled, "認可コードの交換中は無効");
    assert!(!button(&m, "URL を再生成").disabled, "交換中でも有効");
    let actions = enabled_actions(&m, window_rect()).unwrap();
    assert!(!actions.contains("completeAuth"), "{actions:?}");
    assert!(actions.contains("editAuthCode"), "{actions:?}");
    assert!(actions.contains("startAuth"), "{actions:?}");
    probe.click(&mut app, complete); // 無効なので、2 つ目の交換は始まらない
    drop(exchange_gate);
    wait_frames(&mut probe, &mut app, "交換の失敗", &|a| {
        a.current_screen() == &AppScreen::Error
    });
    assert!(!app.exchanging());
    assert_eq!(app.error_retry(), Some(RetryAction::ExchangeToken));
    assert!(app.is_authenticating(), "エラーでコード待ちは解けない");

    // 「URL を再生成」（コード待ちの画面）: 生成中は無効
    let m = probe.frames(&mut app, 2);
    let auth_tab = button(&m, "認証").rect.center();
    probe.click(&mut app, auth_tab);
    let m = probe.frames(&mut app, 2);
    assert_eq!(app.current_screen(), &AppScreen::Auth);
    assert!(!button(&m, "URL を再生成").disabled);
    let regenerate = button(&m, "URL を再生成").rect.center();
    probe.click(&mut app, regenerate);
    let m = probe.frames(&mut app, 2);
    assert!(app.auth_url_requested());
    assert!(
        button(&m, "URL を再生成").disabled,
        "認証 URL の生成中は無効"
    );
    let actions = enabled_actions(&m, window_rect()).unwrap();
    assert!(!actions.contains("startAuth"), "{actions:?}");
    probe.click(&mut app, regenerate); // 無効なので、3 つ目の生成は始まらない
    drop(url_gate);
    wait_frames(&mut probe, &mut app, "再生成した認証 URL", &|a| {
        !a.auth_url_requested()
    });
    assert!(app.is_authenticating());
    assert!(
        !app.auth_code_nonempty(),
        "新しい URL では認可コードは空から"
    );
}

/// 照合の仕組みの確認: 設定画面の入力欄に実際に文字を打つと、資格情報が変わり、
/// 次のフレームの「認証」タブの表示がそれに従うこと
/// （照合では `editCredentials` を `set_credentials` の直接呼び出しで代用している。
/// 「認証」タブは、資格情報がともに空でないときだけ出る。Lean: `enabled` の `.clickTab .auth`）
#[test]
fn app_trace_typing_credentials_toggles_auth_tab() {
    let mut app = ZoomDownloaderApp::new_with_services(mock_services());
    let mut probe = Probe::with_window(window_rect());
    let m = probe.frames(&mut app, 2);
    let auth_tab = |m: &Measured| {
        enabled_actions(m, window_rect())
            .unwrap()
            .contains("clickTab:auth")
    };
    assert!(!auth_tab(&m));

    // Client ID の欄: 「Client ID」のラベルと同じ行にある 1 行の入力欄
    let label_y = m.label(CLIENT_ID_LABEL).center().y;
    let id_fields: Vec<&Node> = m
        .all(Role::TextInput)
        .into_iter()
        .filter(|n| (n.rect.center().y - label_y).abs() < 6.0)
        .collect();
    assert_eq!(id_fields.len(), 1, "Client ID の欄");
    let id_pos = id_fields[0].rect.center();
    let secret_fields = m.all(Role::PasswordInput);
    assert_eq!(secret_fields.len(), 1, "Client Secret の欄");
    let secret_pos = secret_fields[0].rect.center();

    probe.click(&mut app, id_pos);
    probe.type_text(&mut app, "id");
    let m = probe.frames(&mut app, 2);
    assert!(!app.credentials_filled(), "Secret が空");
    assert!(!auth_tab(&m), "Secret が空なので「認証」タブは出ない");

    probe.click(&mut app, secret_pos);
    probe.type_text(&mut app, "s");
    let m = probe.frames(&mut app, 2);
    assert!(app.credentials_filled(), "ID と Secret が入った");
    assert!(auth_tab(&m), "両方入力すると「認証」タブが出る");

    probe.key(&mut app, egui::Key::Backspace, egui::Modifiers::NONE);
    let m = probe.frames(&mut app, 2);
    assert!(!app.credentials_filled(), "Secret を消した");
    assert!(!auth_tab(&m), "片方を消すと「認証」タブは消える");
}
