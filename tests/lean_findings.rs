//! Lean の形式モデルで見つかった「実装が満たしていない性質」が、実際の実装でも起きるかを確かめるテスト
//!
//! # 方針
//! - 各テストは**現在の挙動をそのまま assert する**。不具合が再現するなら、テストは成功する。
//! - 名前は `finding_..._reproduces`。挙動を直したら、該当テストを「期待する挙動」の assert に書き換え、
//!   名前を `fixed_...` にする（直した後の回帰テスト）。
//! - 非公開の関数に触れる項目（10(a)・11・8）は、該当モジュールの `#[cfg(test)]` 内にある
//!   （`src/components/api.rs`、`src/services_impl.rs`、`src/gui/config_io.rs`）。
//! - 直した項目: 4・5（回帰テストは `fixed_...`）
//!
//! # 項目と置き場所
//! 1〜4: このファイル（`sanitize_filename`・`generate_unique_file_paths`・`AuthToken`）
//! 5: このファイル（`AuthComponent` と `RealAuthService`、wiremock）
//! 6, 7, 9: このファイル末尾の `gui` モジュール（`test-support` feature が必要）
//! 8: `src/gui/config_io.rs`（`finding_config_loaded_without_credentials_reproduces`）
//! 10(a): `src/components/api.rs`（`finding_zero_requests_per_second_panics_when_burst_exhausted_reproduces`）
//! 10(b): このファイル（`DownloadComponent`、`test-support` feature が必要）
//! 11: `src/services_impl.rs`（`finding_selection_key_ambiguous_reproduces`）
//!
//! 再現しなかった項目はない。4・5 以外は、現在の挙動の assert が成功する。

use chrono::{Duration as ChronoDuration, Utc};
use zoom_video_mover_lib::components::api::{MeetingRecording, RecordingFile, RecordingFileType};
use zoom_video_mover_lib::components::auth::AuthToken;
use zoom_video_mover_lib::{generate_unique_file_paths, sanitize_filename};

// ---------------------------------------------------------------------------
// 1. 予約名がそのまま返る
// ---------------------------------------------------------------------------

/// 項目 1: 予約名の確認が 200 バイトの切り詰めより前にあるため、切り詰めの結果が予約名になると素通りする。
///
/// - Lean: `Paths.lean` の `sanitize_reserved_counterexample`
/// - Rust: `src/lib.rs:77-129`（予約名の確認は 92-101 行目、切り詰めは 111-113 行目）
/// - 起きること: `"CON" + "."×197 + "x"`（201 バイト）は、予約名の確認の時点では `CON...x` で予約名ではない。
///   その後 200 バイトに切り詰めると末尾の `.` が落ち、結果が `CON` になる。Windows では `CON` は予約名。
///
/// この挙動を直したら、このテストは「`CON` 等が返らない（例: `_CON`）」を期待する形に書き換える。
#[test]
fn finding_sanitize_reserved_name_after_truncation_reproduces() {
    let cases: Vec<(String, &str)> = vec![
        (format!("CON{}x", ".".repeat(197)), "CON"),
        // 連続する空白は `replace("  ", " ")` で半分になるので、2 倍の個数を並べる
        (format!("NUL{}x", " ".repeat(394)), "NUL"),
        (format!("com1{}x", ".".repeat(196)), "com1"),
        (format!("LPT9{}x", " ".repeat(392)), "LPT9"),
    ];
    for (input, expected) in cases {
        let out = sanitize_filename(&input);
        assert_eq!(out, expected, "入力の先頭: {:?}", &input[..6]);
    }

    // 対照: 切り詰めが起きない `CON` は `_CON` になる（予約名の回避自体は動いている）
    assert_eq!(sanitize_filename("CON"), "_CON");
    // `NUL` + 空白 + `.` 等、末尾の除去で予約名になるものは、除去の後に確認されるので回避される
    assert_eq!(sanitize_filename("NUL. ."), "_NUL");
}

// ---------------------------------------------------------------------------
// 2. 冪等でない
// ---------------------------------------------------------------------------

/// 項目 2: `sanitize_filename` は冪等ではない。連続する空白を `replace("  ", " ")` で 1 回だけ置き換えるため、
/// 空白が 3 つ以上並ぶと 1 回では詰め切れず、もう一度通すとさらに変わる。
///
/// - Lean: `Paths.lean` の `sanitize_not_idempotent`
/// - Rust: `src/lib.rs:86`（`.replace("  ", " ")`）
/// - 既存の proptest の「冪等性」（`tests/property_tests_extended.rs:178-180`）は、同じ入力で 2 回呼んで
///   結果が等しいことを見ているだけ（決定性の確認）で、`sanitize(sanitize(x)) == sanitize(x)` は見ていない。
///   なので、この不具合は既存のテストをすり抜ける。
///
/// この挙動を直したら、このテストは `sanitize(sanitize(x)) == sanitize(x)` を期待する形に書き換える。
#[test]
fn finding_sanitize_not_idempotent_reproduces() {
    let once = sanitize_filename("a   b");
    assert_eq!(once, "a  b");
    let twice = sanitize_filename(&once);
    assert_eq!(twice, "a b");
    assert_ne!(once, twice);

    // 空白が多いほど、収束までに多くの回数が要る
    let s = "a        b"; // 空白 8 個
    let mut cur = sanitize_filename(s);
    let mut passes = 1;
    while sanitize_filename(&cur) != cur {
        cur = sanitize_filename(&cur);
        passes += 1;
    }
    assert_eq!(cur, "a b");
    assert!(passes > 2, "収束までの回数: {passes}");
}

// ---------------------------------------------------------------------------
// 3. パスの生成が入力順に依存する
// ---------------------------------------------------------------------------

fn meeting_with(files: Vec<RecordingFile>) -> MeetingRecording {
    MeetingRecording {
        uuid: "u".to_string(),
        id: 1,
        account_id: String::new(),
        host_id: String::new(),
        topic: "t".to_string(),
        meeting_type: 2,
        start_time: "2024-01-01T10:00:00Z".to_string(),
        timezone: String::new(),
        duration: 1,
        total_size: 0,
        recording_count: files.len() as u32,
        recording_files: files,
    }
}

fn file_with(id: &str, recording_type: &str) -> RecordingFile {
    RecordingFile {
        id: id.to_string(),
        meeting_id: String::new(),
        recording_start: String::new(),
        recording_end: String::new(),
        file_type: RecordingFileType::MP4,
        file_extension: "mp4".to_string(),
        file_size: 1,
        play_url: None,
        download_url: String::new(),
        status: String::new(),
        recording_type: recording_type.to_string(),
    }
}

/// 項目 3: `generate_unique_file_paths` の結果は入力順に依存し、基本パスが他と衝突しないファイルに連番が付くことがある。
///
/// - Lean: `Paths.lean` の `base_path_not_kept`、`order_dependent`（入力 `exX` / `exY` / `exZ`）
/// - Rust: `src/lib.rs:232-296`。doc コメントの事後条件
///   「基本パスが他と衝突しないファイルは基本パスのまま」「入力順に依存せず同じファイルは同じ名前になる」に反する。
/// - 入力: x（id `aaaaaaaa`、recording_type `x`）と y（id `bbbbbbbb`、recording_type `x`）は基本パスが同じ。
///   z（id `cccc`、recording_type `x_aaaaaaaa`）の基本パスは、x に ID を付けた後のパスと同じになる。
///   z の基本パスは他の基本パス（x・y・z 自身）とは衝突しない（x・y の基本パスは `_x.mp4` で終わる）。
/// - 起きること: [x, y, z] の順だと、x に ID を付けたパスが先に使われ、z が「使用済み」と判定されて連番付きになる。
///   [z, x, y] の順だと z が基本パスのまま確保され、x のほうが連番付きになる。
///
/// この挙動を直したら、このテストは「z は常に基本パス」「x のパスは順序によらず同じ」を期待する形に書き換える。
#[test]
fn finding_unique_paths_order_dependent_reproduces() {
    let x = file_with("aaaaaaaa", "x");
    let y = file_with("bbbbbbbb", "x");
    let z = file_with("cccc", "x_aaaaaaaa");
    let m = meeting_with(vec![x.clone(), y.clone(), z.clone()]);

    let base = |f: &RecordingFile| generate_unique_file_paths(&[(&m, f)])[0].clone();
    let z_base = base(&z);
    assert_eq!(z_base, "2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa.mp4");

    // [x, y, z]
    let xyz = generate_unique_file_paths(&[(&m, &x), (&m, &y), (&m, &z)]);
    // z の基本パスは他と衝突しないのに、基本パスのままにならない
    assert_ne!(xyz[2], z_base, "z は基本パスにならない: {xyz:?}");
    assert_eq!(xyz[0], "2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa.mp4");
    assert_eq!(xyz[1], "2024-01-01/2024-01-01_10-00_t_mp4_x_bbbbbbbb.mp4");
    assert_eq!(
        xyz[2],
        "2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa_cccc_2.mp4"
    );

    // [z, x, y]
    let zxy = generate_unique_file_paths(&[(&m, &z), (&m, &x), (&m, &y)]);
    assert_eq!(zxy[0], z_base, "z は先頭だと基本パスのまま");
    assert_eq!(zxy[1], "2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa_2.mp4");
    assert_eq!(zxy[2], "2024-01-01/2024-01-01_10-00_t_mp4_x_bbbbbbbb.mp4");

    // 同じファイル x のパスが、順序によって変わる
    assert_ne!(xyz[0], zxy[1]);

    // 単独なら z は基本パス
    assert_eq!(generate_unique_file_paths(&[(&m, &z)])[0], z_base);

    // どちらの順でも、パス同士は衝突しない（衝突回避そのものは働いている）
    for paths in [&xyz, &zxy] {
        let set: std::collections::HashSet<_> = paths.iter().map(|p| p.to_lowercase()).collect();
        assert_eq!(set.len(), 3);
    }
}

// ---------------------------------------------------------------------------
// 4. 有効なのに残り 0 秒（直した）
// ---------------------------------------------------------------------------

/// 項目 4 の回帰テスト: 期限まで 1 秒未満の有効なトークンで、`remaining_seconds()` は 1 を返す。
///
/// - 元の反例: 期限まで 500 ms のトークンで、`is_valid()` が真なのに `remaining_seconds()` が 0 だった
///   （`remaining_seconds` が `num_seconds()` で秒未満を切り捨てていたため。直す前の Lean の定理は `valid_with_zero_remaining`（削除した）。
///   入力は 現在時刻 0、期限 999 ミリ秒）。
/// - 直した箇所: `src/components/auth.rs` の `AuthToken::remaining_seconds`。秒未満の端数を切り上げ、
///   期限内なら 1 以上、期限切れなら 0 を返す。
/// - Lean: `Auth.lean` の `remaining_pos_iff`、`valid_iff_remaining_pos`
/// - 時刻に依存するので、判定の前後で `expires_at` を過ぎていないこと（= 判定の間ずっと残り 500 ms 以内）を確かめ、
///   過ぎていたらやり直す。
#[test]
fn fixed_valid_token_has_positive_remaining() {
    for _ in 0..50 {
        let expires_at = Utc::now() + ChronoDuration::milliseconds(500);
        let token = AuthToken {
            access_token: "t".to_string(),
            token_type: "Bearer".to_string(),
            expires_at,
            refresh_token: None,
            scopes: vec![],
        };
        let valid = token.is_valid();
        let remaining = token.remaining_seconds();
        let after = Utc::now();
        if after >= expires_at {
            continue; // 実行が遅れて 500 ms を過ぎた。やり直す
        }
        assert!(valid, "期限前に評価したので有効なはず");
        assert_eq!(
            remaining, 1,
            "残り 500 ms 以内なので、切り上げて 1 秒になる"
        );
        return;
    }
    panic!("50 回試しても、500 ms 以内に判定が終わらなかった（環境が極端に遅い）");
}

// ---------------------------------------------------------------------------
// 5. トークン交換の失敗後、同じフローでやり直すと成功する（直した）
// ---------------------------------------------------------------------------

mod token_exchange_retry {
    use std::sync::Arc;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use zoom_video_mover_lib::components::auth::{AuthComponent, OAuthConfig};
    use zoom_video_mover_lib::components::ComponentLifecycle;
    use zoom_video_mover_lib::services::AuthService;
    use zoom_video_mover_lib::services_impl::{RealAuthService, ServiceRuntime};

    fn config() -> OAuthConfig {
        OAuthConfig {
            client_id: "cid".to_string(),
            client_secret: "csecret".to_string(),
            redirect_uri: "http://localhost:8080/callback".to_string(),
            scopes: OAuthConfig::default().scopes,
        }
    }

    /// 1 回目は 400、2 回目以降は 200 を返すトークンエンドポイント
    async fn token_server_400_then_200() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(ResponseTemplate::new(400).set_body_json(
                serde_json::json!({"error": "invalid_grant", "error_description": "bad code"}),
            ))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "at", "token_type": "bearer",
                "refresh_token": "rt", "expires_in": 3599
            })))
            .mount(&server)
            .await;
        server
    }

    /// 項目 5（コンポーネント）の回帰テスト: トークンエンドポイントが 400 を返して交換に失敗した後、
    /// 同じ `state_id` で正しいコードを渡すと成功する。成功した後は、同じフローはもう使えない。
    ///
    /// - 元の反例: 1 回目（"wrong_code"）が "Token exchange failed" になった後、2 回目（"right_code"）が
    ///   "Invalid or expired state" になり、トークンエンドポイントに届きすらしなかった
    ///   （フローを交換の前に `pending_flows.remove` で取り除いていたため。直す前の Lean の定理は `retry_after_failed_exchange_fails`（削除した））。
    /// - 直した箇所: `src/components/auth.rs` の `AuthComponent::exchange_code_for_token`。フローを取り除くのは、
    ///   成功したときと、期限切れのときだけにした（交換の失敗ではフローを残す）。
    /// - Lean: `Auth.lean` の `failed_exchange_keeps_flows`、`flow_removed_iff`、`retry_after_failed_exchange_succeeds`
    /// - 期限切れのフローが取り除かれることは、`src/components/auth.rs` の `test_exchange_removes_expired_flow` で確かめる。
    #[tokio::test]
    async fn fixed_retry_after_failed_exchange_succeeds_component() {
        let server = token_server_400_then_200().await;
        let dir = tempfile::tempdir().unwrap();
        let mut auth = AuthComponent::with_storage_dir(config(), dir.path()).with_endpoints(
            format!("{}/oauth/authorize", server.uri()),
            format!("{}/oauth/token", server.uri()),
        );
        auth.initialize().await.unwrap();
        let (_url, state_id) = auth.generate_auth_url().unwrap();

        let first = auth
            .exchange_code_for_token("wrong_code", &state_id, None)
            .await
            .unwrap_err();
        assert!(
            first.to_string().contains("Token exchange failed"),
            "1 回目: {first}"
        );

        // 同じ state_id で、正しいコードを渡す（サーバーは 2 回目から 200 を返す）
        let token = auth
            .exchange_code_for_token("right_code", &state_id, None)
            .await
            .expect("2 回目は成功する");
        assert_eq!(token.access_token, "at");
        assert_eq!(
            auth.get_current_token().map(|t| t.access_token.as_str()),
            Some("at")
        );

        // 2 回目はトークンエンドポイントに届き、1 回目と同じ PKCE verifier を送っている
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2, "トークンエンドポイントへの要求は 2 回");
        let verifier = |i: usize| {
            let body = String::from_utf8(requests[i].body.clone()).unwrap();
            body.split('&')
                .find(|kv| kv.starts_with("code_verifier="))
                .map(str::to_string)
                .unwrap_or_else(|| panic!("{} 回目の要求に code_verifier がない: {body}", i + 1))
        };
        assert_eq!(verifier(0), verifier(1));

        // 成功した後は、同じフローはもう使えない（トークンエンドポイントには届かない）
        let third = auth
            .exchange_code_for_token("right_code", &state_id, None)
            .await
            .unwrap_err();
        assert!(
            third.to_string().contains("Invalid or expired state"),
            "3 回目: {third}"
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    /// 項目 5（サービス経由）の回帰テスト: `RealAuthService` は失敗時に保留中の認証を戻し、
    /// 戻した `AuthComponent` にフローが残っているので、正しいコードでやり直すと成功する。
    ///
    /// - 元の反例: 2 回目（"right_code"）が "Invalid or expired state" になった
    ///   （利用者から見ると「コードを打ち間違えた後、正しいコードを入れても通らない」）。
    /// - 直した箇所: `src/components/auth.rs` の `AuthComponent::exchange_code_for_token`
    ///   （サービス側の `src/services_impl.rs` の `RealAuthService::exchange_code_for_token` は変えていない）。
    /// - 成功した後は保留中の認証が残らないので、3 回目は "No authentication in progress" になる。
    #[test]
    fn fixed_retry_after_failed_exchange_succeeds_service() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(token_server_400_then_200());
        let dir = tempfile::tempdir().unwrap();
        let service = RealAuthService::with_storage_dir_and_endpoints(
            Arc::new(ServiceRuntime::new().unwrap()),
            dir.path(),
            format!("{}/oauth/authorize", server.uri()),
            format!("{}/oauth/token", server.uri()),
        );
        service.generate_auth_url("cid", "csecret").unwrap();

        let first = service
            .exchange_code_for_token("cid", "csecret", "wrong_code")
            .expect_err("1 回目は 400 で失敗する");
        assert!(
            first.to_string().contains("Token exchange failed"),
            "1 回目: {first}"
        );

        // 保留中の認証は戻っていて、フローも残っているので、正しいコードでやり直すと成功する
        let provider = service
            .exchange_code_for_token("cid", "csecret", "right_code")
            .unwrap_or_else(|e| panic!("2 回目は成功する: {e}"));
        assert_eq!(rt.block_on(provider.access_token()).unwrap(), "at");

        let requests = rt.block_on(server.received_requests()).unwrap();
        assert_eq!(requests.len(), 2, "2 回目はトークンエンドポイントに届く");

        // 成功した後は、保留中の認証は残らない
        let third = service
            .exchange_code_for_token("cid", "csecret", "right_code")
            .expect_err("3 回目は失敗する");
        assert!(
            third.to_string().contains("No authentication in progress"),
            "3 回目: {third}"
        );
    }
}

// ---------------------------------------------------------------------------
// 10(b). concurrent_downloads = 0 のとき、ワーカーが 1 つも起動しない
// （`StaticTokenProvider` を使うので `test-support` feature が必要）
// ---------------------------------------------------------------------------

#[cfg(feature = "test-support")]
mod zero_workers {
    use std::time::Duration;
    use tokio::sync::mpsc;
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use zoom_video_mover_lib::components::auth::StaticTokenProvider;
    use zoom_video_mover_lib::components::download::{DownloadComponent, DownloadConfig};

    /// 項目 10(b): `DownloadConfig.concurrent_downloads = 0` だと、`start_downloads` は成功するがワーカーが 0 個で、
    /// キューのタスクは処理されず、完了も失敗のイベントも来ない（呼び出し側が終端イベントを待つと止まり続ける）。
    ///
    /// - Rust: `src/components/download.rs:595`（`0..concurrent_downloads` のループ。`:581` で値を読む）、`:616`（"Started 0 download workers"）
    /// - 到達性: 本番のコードは `DownloadConfig { output_directory, ..Default::default() }` だけを作る
    ///   （`src/services_impl.rs:855-858`）ので、`concurrent_downloads` は常に 3。設定ファイル（`Config`）にも
    ///   この値の項目はない。ライブラリの公開 API として `DownloadConfig` を直接作れば 0 にできる、というだけ。
    ///
    /// この挙動を直したら（0 を弾く、または 1 に丸める等）、このテストは期待する挙動に書き換える。
    #[tokio::test]
    async fn finding_zero_concurrent_downloads_processes_nothing_reproduces() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"x".to_vec()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let config = DownloadConfig {
            concurrent_downloads: 0,
            max_retries: 1,
            output_directory: dir.path().to_path_buf(),
            ..DownloadConfig::default()
        };
        let mut component = DownloadComponent::new(config);
        component.set_token_provider(std::sync::Arc::new(StaticTokenProvider::new("tok")));
        let (tx, mut rx) = mpsc::unbounded_channel();
        component.set_event_listener(tx);
        component
            .add_download_task(
                "task-0".to_string(),
                format!("{}/a", server.uri()),
                "a.bin".to_string(),
                None,
            )
            .await
            .unwrap();

        // エラーにならず、成功として戻る
        component.start_downloads().await.unwrap();

        // 1.5 秒待っても、イベントは 1 つも来ず、要求も出ず、ファイルもできない
        let waited = tokio::time::timeout(Duration::from_millis(1500), rx.recv()).await;
        assert!(waited.is_err(), "イベントが来た: {waited:?}");
        assert!(server.received_requests().await.unwrap().is_empty());
        assert!(!dir.path().join("a.bin").exists());
        component.stop_downloads().await.unwrap();
    }
}

// ---------------------------------------------------------------------------
// 6, 7, 9. GUI の状態（`test-support` feature が必要）
// ---------------------------------------------------------------------------

#[cfg(feature = "test-support")]
mod gui {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use zoom_video_mover_lib::components::api::{
        MeetingRecording, RecordingFile, RecordingFileType,
    };
    use zoom_video_mover_lib::components::auth::{StaticTokenProvider, TokenProvider};
    use zoom_video_mover_lib::components::download::DownloadControl;
    use zoom_video_mover_lib::gui::{
        AppMessage, AppScreen, ErrorKind, ErrorReport, RetryAction, UiSender, ZoomDownloaderApp,
    };
    use zoom_video_mover_lib::services::{
        DownloadOutcome, DownloadService, MockAuthService, MockBrowserLauncher, MockConfigService,
        MockRecordingService,
    };
    use zoom_video_mover_lib::services_impl::AppServices;
    use zoom_video_mover_lib::RecordingSearchResponse;

    /// テストが解放するまで止まる `download_files`。
    /// （mockall の期待は呼び出し中ロックを持つため、2 つ目の呼び出しが 1 つ目の終了まで待たされ、
    /// 「同時に 2 つ動く」ことを確かめられない。そのため手で実装する。）
    struct GatedDownload {
        release: Arc<AtomicBool>,
        started: Arc<AtomicUsize>,
        running: Arc<AtomicUsize>,
    }

    impl DownloadService for GatedDownload {
        fn download_files(
            &self,
            _token_provider: Arc<dyn TokenProvider>,
            _recordings: &RecordingSearchResponse,
            _selected_recordings: &[String],
            _output_dir: &str,
            _sender: UiSender,
            _control: DownloadControl,
        ) -> Result<DownloadOutcome, Box<dyn std::error::Error + Send + Sync>> {
            // `running` を先に増やす。テストは `started` が n になるのを待ってから `running` を読むので、
            // この順なら、`started == n` を見た時点で n 個とも `running` に数えられている
            self.running.fetch_add(1, Ordering::SeqCst);
            self.started.fetch_add(1, Ordering::SeqCst);
            // 解放されなければ 20 秒で諦める
            let deadline = Instant::now() + Duration::from_secs(20);
            while !self.release.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.running.fetch_sub(1, Ordering::SeqCst);
            Ok(DownloadOutcome::Completed(vec![]))
        }
    }

    impl GatedDownload {
        /// 呼ばれないはずのダウンロードサービス
        fn idle() -> Self {
            Self {
                release: Arc::new(AtomicBool::new(true)),
                started: Arc::new(AtomicUsize::new(0)),
                running: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    fn services_with(download: impl DownloadService) -> AppServices {
        AppServices {
            config_service: Box::new(MockConfigService::new()),
            auth_service: Arc::new(MockAuthService::new()),
            recording_service: Arc::new(MockRecordingService::new()),
            browser_launcher: Box::new(MockBrowserLauncher::new()),
            download_service: Arc::new(download),
        }
    }

    fn session() -> Arc<dyn TokenProvider> {
        Arc::new(StaticTokenProvider::new("token"))
    }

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

    fn wait_until(what: &str, cond: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !cond() {
            assert!(Instant::now() < deadline, "待ちきれなかった: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// 項目 6: ダウンロード中に、検索のエラー（`retry: FetchRecordings`）が届くと、ダウンロードの状態が解除される。
    /// ダウンロードのバッチ（別スレッドの `download_files`）は動き続けているので、GUI から見えないバッチが残り、
    /// その状態で `start_download()` を呼ぶと 2 つ目のバッチが同時に動く。
    ///
    /// - Lean: `Findings.lean` の `orphan_reachable`、`two_batches_reachable`（出来事の列は `orphanTrace` / `twoBatchesTrace`）
    /// - Rust: `src/gui/state.rs:369-394`（`AppMessage::Error` は種類・由来を問わず `finish_download()` を呼ぶ）、
    ///   `src/gui/actions.rs:372-418`（`start_download` は `is_downloading` だけでガードする）
    /// - 画面の操作で到達できる: ダウンロード中に「録画リスト」のタブへ戻って「検索実行」を押し、その検索が失敗して
    ///   Error が届く（録画リストの画面は、ダウンロード中でも検索を止めない）。その後、エラー画面の「設定に戻る」→
    ///   「録画リスト」→「ダウンロード」で 2 つ目が始まる。`tests/gui_tests/app_trace_tests.rs` が、表
    ///   `formal/vectors/app_trace.tsv` の歩行 0（`Findings.twoBatchesTrace`）として、実物のボタンのクリックで再生している。
    ///   Error の送り手が検索でなくても同じ。同じ出力先に 2 つのバッチが書き込み、進捗・一時停止・キャンセルは後のバッチにしか効かない。
    ///
    /// この挙動を直したら、このテストは「Error 後も is_downloading が真」または「2 つ目が始まらない」を期待する形に書き換える。
    #[test]
    fn finding_error_during_download_orphans_batch_reproduces() {
        let release = Arc::new(AtomicBool::new(false));
        let started = Arc::new(AtomicUsize::new(0));
        let running = Arc::new(AtomicUsize::new(0));

        let download = GatedDownload {
            release: release.clone(),
            started: started.clone(),
            running: running.clone(),
        };

        let mut app = ZoomDownloaderApp::new_with_services(services_with(download));
        app.set_auth_session(Some(session()));
        app.set_recordings(Some(one_recording()));
        app.select_recording("uuid-1");
        app.set_output_dir("unused-by-mock");
        app.set_current_screen(AppScreen::Recordings);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.start_download();
            assert!(app.is_downloading());
            wait_until("1 つ目のバッチの開始", || {
                started.load(Ordering::SeqCst) == 1
            });

            // ダウンロード中に、検索のエラーが届く
            app.sender()
                .send(AppMessage::Error(ErrorReport {
                    message: "search failed".to_string(),
                    kind: ErrorKind::Network,
                    retry: Some(RetryAction::FetchRecordings),
                }))
                .unwrap();
            app.process_messages_for_test();

            // ダウンロードの状態は解除されたが、バッチはまだ動いている
            assert!(!app.is_downloading(), "Error で is_downloading が偽になる");
            assert_eq!(running.load(Ordering::SeqCst), 1, "バッチは止まっていない");
            assert_eq!(app.current_screen(), &AppScreen::Error);

            // その後 start_download() を呼ぶと、2 つ目のバッチが同時に動く
            app.start_download();
            assert!(app.is_downloading());
            wait_until("2 つ目のバッチの開始", || {
                started.load(Ordering::SeqCst) == 2
            });
            assert_eq!(running.load(Ordering::SeqCst), 2, "同時に 2 つ動いている");
        }));

        // 必ずモックを解放して、スレッドを終わらせる
        release.store(true, Ordering::SeqCst);
        wait_until("バッチの終了", || running.load(Ordering::SeqCst) == 0);
        if let Err(e) = result {
            std::panic::resume_unwind(e);
        }
    }

    /// 項目 7: 認証済み（`SessionRestored` の処理後）に `AuthUrlGenerated` を処理すると、
    /// 認証済みかつ認証中になる。`AuthUrlGenerated` の処理は認証済みかどうかを見ない。
    ///
    /// - Lean: `Findings.lean` の `auth_overlap_reachable`
    /// - Rust: `src/gui/state.rs:286-290`（`AuthUrlGenerated` は無条件に `is_authenticating = true`）、
    ///   `:298-308`（`SessionRestored` は `auth_session` が None かつ `!is_authenticating` のときだけ反映）
    /// - 画面の操作で到達できる: 「設定を読込」の後、保存済みトークンの復元（`restore_session`、別スレッド）が終わる前に
    ///   「認証開始」を押し、復元が先に終わってから認証 URL が届く。`tests/gui_tests/app_trace_tests.rs` が、表
    ///   `formal/vectors/app_trace.tsv` の歩行 1（`Findings.authOverlapTrace`）として、実物のボタンのクリックで再生している。
    ///   順序が逆（`AuthUrlGenerated` が先）なら `SessionRestored` は `!is_authenticating` の条件で無視されるので、
    ///   この順の時だけ起きる。
    ///   結果は「認証済みなのに認証コード入力の状態が残る」見た目の不整合。
    ///
    /// この挙動を直したら、このテストは「`is_authenticating` が偽」等、期待する挙動に書き換える。
    #[test]
    fn finding_auth_url_after_session_restored_overlaps_reproduces() {
        let mut app = ZoomDownloaderApp::new_with_services(services_with(GatedDownload::idle()));
        app.sender()
            .send(AppMessage::SessionRestored(session()))
            .unwrap();
        app.process_messages_for_test();
        assert!(app.is_authenticated());
        assert!(!app.is_authenticating());

        app.sender()
            .send(AppMessage::AuthUrlGenerated(
                "https://zoom.us/oauth/authorize?x=1".to_string(),
            ))
            .unwrap();
        app.process_messages_for_test();

        assert!(app.is_authenticated());
        assert!(app.is_authenticating());
    }

    /// 項目 9: 認証していないのに録画リストの画面になる。未認証のまま、エラー画面
    /// （`error_retry = FetchRecordings`）から `retry_last_operation()` を呼ぶと、画面が `Recordings` になる。
    /// `fetch_recordings` は未認証だと何もしないので、録画のない録画リスト画面が出る。
    ///
    /// - Lean: `Findings.lean` の `recordings_without_session_reachable`
    /// - Rust: `src/gui/actions.rs:142-173`（`RetryAction::FetchRecordings` は認証の有無を見ずに画面を切り替える）、
    ///   `:209-266`（`fetch_recordings` は `:239` の `if let Some(session)` が外れると何もしない）
    /// - 画面の操作で到達できる: 検索中に「認証」のタブで「Reset Authentication」を押し、その後で検索が失敗して、
    ///   エラー画面の「リトライ」を押す（サインアウトは検索を止めず、後から届く Error がリトライを設定する）。
    ///   `tests/gui_tests/app_trace_tests.rs` が、表 `formal/vectors/app_trace.tsv` の歩行 4
    ///   （`Findings.recordingsWithoutSessionTrace`）として、実物のボタンのクリックで再生している。
    ///   ダウンロード中にサインアウトし、進捗画面で完了が届いた場合も、未認証のまま録画リストの画面になる（歩行 5）。
    ///
    /// この挙動を直したら、このテストは「未認証なら Auth 画面へ」等、期待する挙動に書き換える。
    #[test]
    fn finding_retry_fetch_without_session_shows_recordings_reproduces() {
        let mut app = ZoomDownloaderApp::new_with_services(services_with(GatedDownload::idle()));
        assert!(!app.is_authenticated());
        app.sender()
            .send(AppMessage::Error(ErrorReport {
                message: "search failed".to_string(),
                kind: ErrorKind::Network,
                retry: Some(RetryAction::FetchRecordings),
            }))
            .unwrap();
        app.process_messages_for_test();
        assert_eq!(app.current_screen(), &AppScreen::Error);
        assert_eq!(app.error_retry(), Some(RetryAction::FetchRecordings));

        app.retry_last_operation();

        assert!(!app.is_authenticated());
        assert_eq!(app.current_screen(), &AppScreen::Recordings);
        assert!(app.recordings().is_none());
        assert!(!app.is_searching(), "検索は始まっていない");
    }
}
