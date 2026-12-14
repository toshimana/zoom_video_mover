//! Zoom APIクライアントの結合テスト（wiremock によるモックサーバー使用）
//!
//! # テスト戦略
//! - 実際の Zoom API には接続せず、ベースURLをローカルのモックサーバーに差し替える
//! - ページネーション（空文字列トークンでの終了・最大ページ数）、月単位チャンク分割、
//!   AI要約 403 の検索ごと1回の警告、ダウンロード時の AI要約フォールバックを端から端まで検証する
//! - 出力先は一時ディレクトリのみ（%APPDATA% や設定ファイルには触れない）

use std::sync::mpsc;
use std::sync::Arc;

use chrono::NaiveDate;
use wiremock::matchers::{method, path, path_regex, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zoom_video_mover_lib::components::api::{
    ApiComponent, ApiConfig, RecordingSearchRequest, RecordingSearchResponse,
};
use zoom_video_mover_lib::components::auth::TokenProvider;
use zoom_video_mover_lib::components::download::DownloadControl;
use zoom_video_mover_lib::errors::AppResult;
use zoom_video_mover_lib::messages::{AppMessage, DownloadProgressEvent, UiSender};
use zoom_video_mover_lib::services::{
    DownloadOutcome, DownloadService, RecordingService, Selection,
};
use zoom_video_mover_lib::services_impl::{
    RealDownloadService, RealRecordingService, ServiceRuntime,
};

const RECORDINGS_PATH: &str = "/users/me/recordings";

/// 常に同じトークンを返すテスト用トークンプロバイダ
#[derive(Debug)]
struct FixedToken;

#[async_trait::async_trait]
impl TokenProvider for FixedToken {
    async fn access_token(&self) -> AppResult<String> {
        Ok("test-token".to_string())
    }

    async fn refresh_after_unauthorized(&self, _rejected_token: &str) -> AppResult<String> {
        Ok("test-token".to_string())
    }
}

/// 録画検索APIの会議1件分のJSON
fn meeting_json(uuid: &str, id: u64) -> serde_json::Value {
    serde_json::json!({
        "uuid": uuid,
        "id": id,
        "host_id": "host",
        "topic": format!("Meeting {uuid}"),
        "start_time": "2025-01-20T01:00:00Z",
        "duration": 30,
        "recording_files": [{
            "id": format!("{uuid}-mp4"),
            "file_type": "MP4",
            "file_size": 10,
            "download_url": format!("https://example.invalid/{uuid}.mp4")
        }]
    })
}

/// 録画検索APIの1ページ分のJSON
fn page_json(meetings: Vec<serde_json::Value>, next_page_token: Option<&str>) -> serde_json::Value {
    let mut body = serde_json::json!({
        "from": "2025-01-01",
        "to": "2025-01-31",
        "page_size": 300,
        "total_records": meetings.len(),
        "meetings": meetings
    });
    if let Some(token) = next_page_token {
        body["next_page_token"] = serde_json::Value::String(token.to_string());
    }
    body
}

/// モックサーバーに向けた、ページ間待機なしのAPIコンポーネント
fn api_for(server: &MockServer, max_pages: u32) -> ApiComponent {
    ApiComponent::new(ApiConfig {
        base_url: server.uri(),
        max_pages,
        page_interval_ms: 0,
        ..ApiConfig::default()
    })
    .with_token_provider(Arc::new(FixedToken))
}

/// 2025年1月の検索リクエスト
fn january_request() -> RecordingSearchRequest {
    RecordingSearchRequest {
        user_id: None,
        from: NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
        to: NaiveDate::from_ymd_opt(2025, 1, 31).unwrap(),
        page_size: None,
        next_page_token: None,
    }
}

/// 複数ページを next_page_token で辿り、空文字列のトークンで終了すること
#[tokio::test]
async fn pagination_follows_tokens_and_stops_on_empty_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(RECORDINGS_PATH))
        .and(query_param_is_missing("next_page_token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(page_json(vec![meeting_json("m1", 1)], Some("p2"))),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(RECORDINGS_PATH))
        .and(query_param("next_page_token", "p2"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(page_json(vec![meeting_json("m2", 2)], Some("p3"))),
        )
        .expect(1)
        .mount(&server)
        .await;
    // Zoom は最終ページで next_page_token を空文字列で返す（過去にここで無限ループした）
    Mock::given(method("GET"))
        .and(path(RECORDINGS_PATH))
        .and(query_param("next_page_token", "p3"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(page_json(vec![meeting_json("m3", 3)], Some(""))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let meetings = api_for(&server, 100)
        .get_all_recordings(january_request())
        .await
        .unwrap();

    let uuids: Vec<&str> = meetings.iter().map(|m| m.uuid.as_str()).collect();
    assert_eq!(uuids, vec!["m1", "m2", "m3"]);
    server.verify().await;
}

/// next_page_token が無いレスポンスは1ページで終了すること
#[tokio::test]
async fn pagination_stops_when_token_is_absent() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(RECORDINGS_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(page_json(vec![meeting_json("only", 1)], None)),
        )
        .expect(1)
        .mount(&server)
        .await;

    let meetings = api_for(&server, 100)
        .get_all_recordings(january_request())
        .await
        .unwrap();

    assert_eq!(meetings.len(), 1);
    server.verify().await;
}

/// 次ページトークンが返り続けても max_pages で打ち切り、取得済みの結果を返すこと
#[tokio::test]
async fn pagination_is_capped_at_max_pages() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(RECORDINGS_PATH))
        .and(query_param_is_missing("next_page_token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(page_json(vec![meeting_json("first", 1)], Some("again"))),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(RECORDINGS_PATH))
        .and(query_param("next_page_token", "again"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(page_json(vec![meeting_json("next", 2)], Some("again"))),
        )
        .expect(2)
        .mount(&server)
        .await;

    let meetings = api_for(&server, 3)
        .get_all_recordings(january_request())
        .await
        .unwrap();

    assert_eq!(meetings.len(), 3);
    server.verify().await;
}

/// サービスは ServiceRuntime 上でブロッキング実行するため、モックサーバー用ランタイムを別に用意する
fn start_server(rt: &tokio::runtime::Runtime) -> MockServer {
    rt.block_on(MockServer::start())
}

/// モックサーバーに向けた録画取得サービス
fn recording_service_for(server: &MockServer) -> RealRecordingService {
    RealRecordingService::new(Arc::new(ServiceRuntime::new().unwrap()))
        .with_api_base_url(server.uri())
}

/// 受信済みメッセージをすべて取り出す
fn drain(rx: &mpsc::Receiver<AppMessage>) -> Vec<AppMessage> {
    rx.try_iter().collect()
}

/// 1ヶ月を超える期間は月単位のチャンクで検索され、チャンク境界で重複した会議は1件にまとめられること
#[test]
fn recording_search_splits_range_into_monthly_chunks() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = start_server(&rt);
    let chunks = [
        ("2025-01-15", "2025-02-01", vec!["jan", "boundary"]),
        ("2025-02-01", "2025-03-01", vec!["boundary", "feb"]),
        ("2025-03-01", "2025-03-11", vec!["mar"]),
    ];
    for (i, (from, to, uuids)) in chunks.iter().enumerate() {
        let meetings = uuids
            .iter()
            .map(|u| meeting_json(u, i as u64 + 1))
            .collect();
        rt.block_on(
            Mock::given(method("GET"))
                .and(path(RECORDINGS_PATH))
                .and(query_param("from", *from))
                .and(query_param("to", *to))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(page_json(meetings, Some(""))),
                )
                .expect(1)
                .mount(&server),
        );
    }
    // 録画一覧にAI要約が無い会議は Meeting Summary API で確認される（ここでは要約なし）
    rt.block_on(
        Mock::given(method("GET"))
            .and(path_regex(r"^/meetings/[^/]+/meeting_summary$"))
            .respond_with(ResponseTemplate::new(404))
            .expect(4)
            .mount(&server),
    );

    let (tx, rx) = mpsc::channel();
    let result = recording_service_for(&server)
        .get_recordings(
            Arc::new(FixedToken),
            "me",
            "2025-01-15",
            "2025-03-10",
            UiSender::new(tx),
        )
        .unwrap();

    let mut uuids: Vec<&str> = result.meetings.iter().map(|m| m.uuid.as_str()).collect();
    uuids.sort_unstable();
    assert_eq!(uuids, vec!["boundary", "feb", "jan", "mar"]);
    assert_eq!(result.total_records, 4);
    assert!(
        !drain(&rx)
            .iter()
            .any(|m| matches!(m, AppMessage::SearchWarning(_))),
        "404 (no summary) must not produce a warning"
    );
    rt.block_on(server.verify());
}

/// AI要約APIが403を返しても検索は成功し、警告は会議ごとではなく検索ごとに1回だけ送られること
#[test]
fn recording_search_warns_once_when_summary_scope_is_missing() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = start_server(&rt);
    rt.block_on(
        Mock::given(method("GET"))
            .and(path(RECORDINGS_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(page_json(
                vec![
                    meeting_json("a", 1),
                    meeting_json("b", 2),
                    meeting_json("c", 3),
                ],
                Some(""),
            )))
            .expect(1)
            .mount(&server),
    );
    rt.block_on(
        Mock::given(method("GET"))
            .and(path_regex(r"^/meetings/[^/]+/meeting_summary$"))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "code": 4711,
                "message": "Invalid access token, does not contain scopes:[meeting:read]"
            })))
            // 403 は再試行しない
            .expect(3)
            .mount(&server),
    );

    let (tx, rx) = mpsc::channel();
    let result = recording_service_for(&server)
        .get_recordings(
            Arc::new(FixedToken),
            "me",
            "2025-01-01",
            "2025-01-31",
            UiSender::new(tx),
        )
        .unwrap();

    assert_eq!(result.meetings.len(), 3);
    assert!(result.meetings.iter().all(|m| m.recording_files.len() == 1));
    let warnings: Vec<String> = drain(&rx)
        .into_iter()
        .filter_map(|m| match m {
            AppMessage::SearchWarning(text) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(warnings.len(), 1, "{:?}", warnings);
    assert!(warnings[0].contains("403"), "{}", warnings[0]);
    assert!(warnings[0].contains("3件"), "{}", warnings[0]);
    assert!(warnings[0].contains("meeting:read"), "{}", warnings[0]);
    rt.block_on(server.verify());
}

/// download_url の無い AI要約1件だけを含む検索結果
fn summary_only_recordings() -> RecordingSearchResponse {
    let mut meeting = meeting_json("sum-uuid", 42);
    meeting["recording_files"] = serde_json::json!([{ "file_type": "SUMMARY" }]);
    serde_json::from_value(page_json(vec![meeting], None)).unwrap()
}

/// モックサーバーに向けたダウンロードサービス
fn download_service_for(server: &MockServer) -> RealDownloadService {
    RealDownloadService::new(Arc::new(ServiceRuntime::new().unwrap()))
        .with_api_base_url(server.uri())
}

/// download_url の無いAI要約は Meeting Summary API から取得して JSON として保存されること
#[test]
fn download_fetches_ai_summary_via_meeting_summary_api() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = start_server(&rt);
    rt.block_on(
        Mock::given(method("GET"))
            .and(path("/meetings/sum-uuid/meeting_summary"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "meeting_uuid": "sum-uuid",
                "summary_title": "Weekly sync",
                "summary_overview": "Discussed the release plan"
            })))
            .expect(1)
            .mount(&server),
    );
    let out = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();

    let outcome = download_service_for(&server)
        .download_files(
            Arc::new(FixedToken),
            &summary_only_recordings(),
            &[Selection::Meeting {
                uuid: "sum-uuid".to_string(),
            }],
            out.path().to_str().unwrap(),
            UiSender::new(tx),
            DownloadControl::new(),
        )
        .unwrap();

    let DownloadOutcome::Completed(files) = outcome else {
        panic!("unexpected outcome: {outcome:?}");
    };
    assert_eq!(files.len(), 1, "{files:?}");
    let saved = std::path::Path::new(&files[0]);
    assert!(saved.starts_with(out.path()), "{}", saved.display());
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(saved).unwrap()).unwrap();
    assert_eq!(json["summary_title"], "Weekly sync");
    assert_eq!(json["summary_overview"], "Discussed the release plan");
    assert!(drain(&rx).iter().any(|m| matches!(
        m,
        AppMessage::DownloadProgress(DownloadProgressEvent::FileCompleted { .. })
    )));
    rt.block_on(server.verify());
}

/// AI要約APIが403の場合は該当ファイルだけ失敗として通知し、スコープ不足を案内すること
#[test]
fn download_reports_missing_scope_for_ai_summary_fallback() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = start_server(&rt);
    rt.block_on(
        Mock::given(method("GET"))
            .and(path("/meetings/sum-uuid/meeting_summary"))
            .respond_with(ResponseTemplate::new(403))
            .expect(1)
            .mount(&server),
    );
    let out = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();

    let outcome = download_service_for(&server)
        .download_files(
            Arc::new(FixedToken),
            &summary_only_recordings(),
            &[Selection::Meeting {
                uuid: "sum-uuid".to_string(),
            }],
            out.path().to_str().unwrap(),
            UiSender::new(tx),
            DownloadControl::new(),
        )
        .unwrap();

    let DownloadOutcome::Completed(files) = outcome else {
        panic!("unexpected outcome: {outcome:?}");
    };
    assert!(files.is_empty(), "{files:?}");
    let errors: Vec<String> = drain(&rx)
        .into_iter()
        .filter_map(|m| match m {
            AppMessage::DownloadProgress(DownloadProgressEvent::FileFailed { error, .. }) => {
                Some(error)
            }
            _ => None,
        })
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("meeting:read"), "{}", errors[0]);
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
    rt.block_on(server.verify());
}
