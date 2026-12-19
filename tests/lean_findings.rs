//! Lean の形式モデルで見つかった「実装が満たしていない性質」が、実際の実装でも起きるかを確かめるテスト
//!
//! # 方針
//! - 各テストは**現在の挙動をそのまま assert する**。不具合が再現するなら、テストは成功する。
//! - 名前は `finding_..._reproduces`。挙動を直したら、該当テストを「期待する挙動」の assert に書き換え、
//!   名前を `fixed_...` にする（直した後の回帰テスト）。
//! - 非公開の関数に触れる項目（11・8）は、該当モジュールの `#[cfg(test)]` 内にある
//!   （`src/services_impl.rs`、`src/gui/config_io.rs`）。
//! - 直した項目: すべて（1〜9・11 の回帰テストは `fixed_...`、10 は型で直したので、テストはない）
//!
//! # 項目と置き場所
//! 1〜4: このファイル（`sanitize_filename`・`generate_unique_file_paths`・`AuthToken`）
//! 5: このファイル（`AuthComponent` と `RealAuthService`、wiremock）
//! 6, 7, 9: このファイル末尾の `gui` モジュール（`test-support` feature が必要）
//! 8: `src/gui/config_io.rs`（`fixed_auth_tab_needs_credentials_after_load`）
//! 10: テストなし。`requests_per_second`・`burst_size` を `NonZeroU32`、`concurrent_downloads` を `NonZeroUsize` に
//!     したので、0 の値を作れない（0 を入れる再現テスト 2 件は、コンパイルできなくなるので削除した）
//! 11: `src/services_impl.rs`（`fixed_selection_key_unambiguous`）
//!
//! 6〜9 は、GUI の状態を Lean の設計（`formal/ZvmSpec/AppDesign.lean` の `DApp`・`dstep`）と同じ形の和型
//! （`src/gui/view.rs`）にして直した。同じ操作の列は、照合の表 `formal/vectors/app_trace.tsv` の歩行 0〜6
//! （`AppTrace.fixedWalks`）として、`tests/gui_tests/app_trace_tests.rs` が実物のボタンのクリックで再生している。
//! 「認証開始」「認証完了」の 2 回押し（歩行 2・3）も、そこで「押せない」ことを確かめる
//! （`app_trace_reads_buttons_disabled_while_in_flight` も参照）。
//!
//! 再現しなかった項目はない。
//!
//! # レビューの指摘（Lean のモデルからではなく、差分のレビューで見つかったもの。直した）
//! R1: `tests/gui_tests/state_tests.rs`（`fixed_wrong_code_can_be_corrected_in_same_flow`。画面を操作するので、
//!     `Probe` が使える GUI のテストに置く）
//! R2: このファイル末尾の `gui` モジュール（`fixed_new_auth_url_clears_auth_code`）
//! R3: このファイル（`token_exchange_retry` の `fixed_failed_exchange_keeps_newer_flow`）
//! R4: このファイル末尾の `gui` モジュール（`fixed_retry_auth_url_when_signed_in_requests_nothing`）

use chrono::{Duration as ChronoDuration, Utc};
use zoom_video_mover_lib::components::api::{MeetingRecording, RecordingFile, RecordingFileType};
use zoom_video_mover_lib::components::auth::AuthToken;
use zoom_video_mover_lib::{generate_unique_file_paths, sanitize_filename};

// ---------------------------------------------------------------------------
// 1. 予約名がそのまま返る（直した）
// ---------------------------------------------------------------------------

/// 項目 1 の回帰テスト: 200 バイトを超える入力でも、結果は Windows の予約名にならない。
///
/// - 元の反例: `"CON" + "."×197 + "x"`（201 バイト）が `CON` を返した。予約名の確認が 200 バイトの切り詰めより前にあり、
///   切り詰めと末尾の `.` の除去の後に確認し直さなかったため。直す前の Lean の定理は
///   `sanitize_reserved_counterexample`（削除した）。
/// - 直した箇所: `src/lib.rs` の `sanitize_filename`。予約名の確認（`eq_ignore_ascii_case`）を、切り詰めの後（最後）に移した。
/// - Lean: `Paths.lean` の `sanitize_not_reserved`（入力の長さの仮定なし）、`sanitize_exReserved`（この入力で `_CON`）
/// - 直す前の入力のうち、空白を並べたもの（`NUL` + 空白 394 個 + `x` など）は、空白をすべて 1 個に詰めるようになった
///   （項目 2 の修正）ので、切り詰めが起きずに `NUL x` になる。
#[test]
fn fixed_sanitize_reserved_name_after_truncation() {
    let cases: Vec<(String, &str)> = vec![
        (format!("CON{}x", ".".repeat(197)), "_CON"),
        (format!("NUL{}x", " ".repeat(394)), "NUL x"),
        (format!("com1{}x", ".".repeat(196)), "_com1"),
        (format!("LPT9{}x", " ".repeat(392)), "LPT9 x"),
        // 空白を詰めた後も 200 バイトを超え、切り詰めの後に予約名になるもの
        (format!("PRN{}x", ". ".repeat(99)), "_PRN"),
        (format!("aux{}x", "\u{3000}".repeat(66)), "_aux"),
        // 先頭の空白を取り除いた後に予約名になるもの
        (format!("  CON{}x", ".".repeat(197)), "_CON"),
    ];
    let reserved = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    for (input, expected) in cases {
        let out = sanitize_filename(&input);
        assert_eq!(out, expected, "入力の先頭: {:?}", &input[..6]);
        assert!(
            !reserved.iter().any(|r| out.eq_ignore_ascii_case(r)),
            "予約名が返った: {out:?}"
        );
    }

    // 切り詰めが起きない場合は、直す前と同じ
    assert_eq!(sanitize_filename("CON"), "_CON");
    assert_eq!(sanitize_filename("NUL. ."), "_NUL");
}

// ---------------------------------------------------------------------------
// 2. 冪等でない（直した）
// ---------------------------------------------------------------------------

/// 項目 2 の回帰テスト: `sanitize_filename` は冪等（`sanitize(sanitize(x)) == sanitize(x)`）。
///
/// - 元の反例: `"a   b"`（空白 3 つ）が 1 回目で `"a  b"`、2 回目で `"a b"` になった。連続する空白を
///   `replace("  ", " ")` で 1 回だけ置き換えていたため。直す前の Lean の定理は `sanitize_not_idempotent`、
///   `sanitize_three_spaces`（どちらも削除した。`sanitize_three_spaces` は、同じ名前で直した後の値の定理に置き換えた）。
/// - 同じ形の食い違い: 末尾が `"\u{3000}."` の入力は、`trim()` の後に `trim_end_matches(['.', ' '])` を
///   かけていたので全角空白が残り、2 回目で消えた。
/// - 直した箇所: `src/lib.rs` の `sanitize_filename`。連続する ASCII の空白をすべて 1 個に詰め、
///   末尾の「空白（`char::is_whitespace`）または `.`」をまとめて取り除くようにした。
/// - Lean: `Paths.lean` の `sanitize_idempotent`、`sanitize_three_spaces`（`"a   b"` は 1 回で `"a b"`）
#[test]
fn fixed_sanitize_idempotent() {
    assert_eq!(sanitize_filename("a   b"), "a b");
    assert_eq!(sanitize_filename("a        b"), "a b"); // 空白 8 個も 1 回で詰め切る
    assert_eq!(sanitize_filename("a\u{3000}."), "a");
    assert_eq!(sanitize_filename("a .\u{a0} ."), "a");

    let inputs = [
        "a   b".to_string(),
        "a        b".to_string(),
        "a\u{3000}.".to_string(),
        "a .\u{a0} .".to_string(),
        "  x   y  .\u{2003}".to_string(),
        format!("{}  b", "a".repeat(198)),
        format!("CON{}x", ".".repeat(197)),
    ];
    for input in &inputs {
        let once = sanitize_filename(input);
        assert_eq!(sanitize_filename(&once), once, "入力: {input:?}");
    }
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

/// 項目 3 の回帰テスト: `generate_unique_file_paths` の結果は入力の順序によらず、
/// 基本パスが他と衝突しないファイルは基本パスのまま。
///
/// - 元の反例: x（id `aaaaaaaa`、recording_type `x`）と y（id `bbbbbbbb`、recording_type `x`）は基本パスが同じ。
///   z（id `cccc`、recording_type `x_aaaaaaaa`）の基本パスは、x に ID を付けた後のパスと同じ。
///   [x, y, z] の順だと z に連番が付き（`..._x_aaaaaaaa_cccc_2.mp4`）、[z, x, y] の順だと x に連番が付いた。
///   直す前の Lean の定理は `base_path_not_kept`、`order_dependent`（どちらも削除した）。
/// - 直した箇所: `src/lib.rs` の `generate_unique_file_paths`。衝突しないファイルの基本パスを先に使用済みに入れ、
///   衝突するファイルを入力順ではなく `(ステム, 拡張子, stable_id, 入力の位置)` の順に処理するようにした。
/// - Lean: `Paths.lean` の `generateUniqueFilePaths_base`、`generateUniqueFilePaths_perm`、
///   `generateUniqueFilePaths_nodup`、`exXYZ_paths`（この入力での値）
/// - あわせて、ID を付けた名前どうしが重なる組（ID の先頭 8 文字が同じ）で、どちらに連番が付くかが
///   入力の順によらないことも確かめる（元の反例の入力では、衝突するファイルの処理順の違いは結果に出ないため）。
#[test]
fn fixed_unique_paths_order_independent() {
    let x = file_with("aaaaaaaa", "x");
    let y = file_with("bbbbbbbb", "x");
    let z = file_with("cccc", "x_aaaaaaaa");
    let m = meeting_with(vec![x.clone(), y.clone(), z.clone()]);

    let z_base = generate_unique_file_paths(&[(&m, &z)])[0].clone();
    assert_eq!(z_base, "2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa.mp4");
    let x_path = "2024-01-01/2024-01-01_10-00_t_mp4_x_aaaaaaaa_2.mp4";
    let y_path = "2024-01-01/2024-01-01_10-00_t_mp4_x_bbbbbbbb.mp4";

    // 6 通りの順序のすべてで、各ファイルのパスは同じ（z は基本パスのまま）
    let files = [(&x, x_path), (&y, y_path), (&z, z_base.as_str())];
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for order in orders {
        let input: Vec<(&MeetingRecording, &RecordingFile)> =
            order.iter().map(|&i| (&m, files[i].0)).collect();
        let paths = generate_unique_file_paths(&input);
        for (pos, &i) in order.iter().enumerate() {
            assert_eq!(paths[pos], files[i].1, "順序 {order:?} の {pos} 番目");
        }
        let set: std::collections::HashSet<_> = paths.iter().map(|p| p.to_lowercase()).collect();
        assert_eq!(set.len(), 3);
    }

    // 衝突するファイルどうしの順序: ID の先頭 8 文字が同じ p・q は、ID を付けた名前も同じになる。
    // どちらに連番が付くかは入力の順ではなく stable_id の順で決まる（`12345678a` < `12345678b`）
    let p = file_with("12345678a", "x");
    let q = file_with("12345678b", "x");
    let p_path = "2024-01-01/2024-01-01_10-00_t_mp4_x_12345678.mp4";
    let q_path = "2024-01-01/2024-01-01_10-00_t_mp4_x_12345678_2.mp4";
    assert_eq!(
        generate_unique_file_paths(&[(&m, &p), (&m, &q)]),
        vec![p_path, q_path]
    );
    assert_eq!(
        generate_unique_file_paths(&[(&m, &q), (&m, &p)]),
        vec![q_path, p_path]
    );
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
    use oauth2::{PkceCodeChallenge, PkceCodeVerifier};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};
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

    /// 1 回目の要求が届いたら `arrived` に合図し、`release` の合図があるまで応答を返さない。
    /// 合図の後の 1 回目は 400（`invalid_grant`）、2 回目以降は 200（トークン）を返す。
    struct GatedTokenResponder {
        calls: AtomicUsize,
        arrived: Mutex<mpsc::Sender<()>>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl Respond for GatedTokenResponder {
        fn respond(&self, _request: &Request) -> ResponseTemplate {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                self.arrived.lock().unwrap().send(()).unwrap();
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(WAIT_LIMIT)
                    .expect("テストからの解放の合図が来なかった");
                ResponseTemplate::new(400).set_body_json(
                    serde_json::json!({"error": "invalid_grant", "error_description": "bad code"}),
                )
            } else {
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "access_token": "at", "token_type": "bearer",
                    "refresh_token": "rt", "expires_in": 3599
                }))
            }
        }
    }

    /// 合図を待つ側の上限（テストが永久に止まらないようにする）
    const WAIT_LIMIT: Duration = Duration::from_secs(10);

    fn query_param(url: &str, key: &str) -> String {
        url::Url::parse(url)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == key)
            .unwrap_or_else(|| panic!("{key} がない: {url}"))
            .1
            .into_owned()
    }

    fn redirect_with(code: &str, state: &str) -> String {
        let mut redirect = url::Url::parse("http://localhost:8080/callback").unwrap();
        redirect
            .query_pairs_mut()
            .append_pair("code", code)
            .append_pair("state", state);
        redirect.to_string()
    }

    /// レビューの指摘 R3 の回帰テスト: 交換が動いている間に新しい認証 URL が生成されたとき、
    /// その交換が失敗しても、新しいフローは古いフローに置き換わらない。
    ///
    /// - 元の挙動: `RealAuthService::exchange_code_for_token` は、交換に失敗すると、保留中のフローが
    ///   あってもなくても、取り出した古いフローを無条件で戻していた。交換中に別のスレッドが
    ///   `generate_auth_url` で入れた新しいフローを上書きし、画面には新しい URL が出ているのに、
    ///   サービスは古いフローを待つことになった（新しい URL の state で交換すると失敗した）。
    /// - 直した箇所: `src/services_impl.rs` の `RealAuthService::exchange_code_for_token`。失敗時にフローを戻すのは、
    ///   保留中のフローが空のときだけにした（`get_or_insert`）。
    /// - 筋書き: URL 1 の交換をスレッドで始め、トークンエンドポイントが要求を受けた後で止める。
    ///   その間に URL 2 を生成し、1 回目の応答（400）を解放する。URL 2 の state で交換すると成功し、
    ///   その `code_verifier` は URL 2 の `code_challenge`（S256）に対応する。
    /// - 待ち合わせは合図（チャネル）で行い、待つ側には 10 秒の上限を付ける。
    #[test]
    fn fixed_failed_exchange_keeps_newer_flow() {
        let (arrived_tx, arrived_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/oauth/token"))
                .respond_with(GatedTokenResponder {
                    calls: AtomicUsize::new(0),
                    arrived: Mutex::new(arrived_tx),
                    release: Mutex::new(release_rx),
                })
                .mount(&server)
                .await;
            server
        });
        let dir = tempfile::tempdir().unwrap();
        let service = Arc::new(RealAuthService::with_storage_dir_and_endpoints(
            Arc::new(ServiceRuntime::new().unwrap()),
            dir.path(),
            format!("{}/oauth/authorize", server.uri()),
            format!("{}/oauth/token", server.uri()),
        ));

        let url1 = service.generate_auth_url("cid", "csecret").unwrap();
        let state1 = query_param(&url1, "state");

        // URL 1 の交換を別スレッドで始める（トークンエンドポイントが応答を止める）
        let worker = {
            let service = Arc::clone(&service);
            let input = redirect_with("code1", &state1);
            std::thread::spawn(move || service.exchange_code_for_token("cid", "csecret", &input))
        };
        arrived_rx
            .recv_timeout(WAIT_LIMIT)
            .expect("1 回目の要求がトークンエンドポイントに届かなかった");

        // 交換が動いている間に、新しい認証 URL を生成する
        let url2 = service.generate_auth_url("cid", "csecret").unwrap();
        let state2 = query_param(&url2, "state");
        let challenge2 = query_param(&url2, "code_challenge");
        assert_ne!(state1, state2);

        // 1 回目の応答（400）を解放する。交換は失敗する
        release_tx.send(()).unwrap();
        let first = match worker.join().unwrap() {
            Ok(_) => panic!("1 回目は 400 で失敗するはず"),
            Err(e) => e,
        };
        assert!(
            first.to_string().contains("Token exchange failed"),
            "1 回目: {first}"
        );

        // URL 2 の state で交換すると成功する（古いフローに置き換わっていない）
        let provider = service
            .exchange_code_for_token("cid", "csecret", &redirect_with("code2", &state2))
            .unwrap_or_else(|e| panic!("URL 2 の交換は成功する: {e}"));
        assert_eq!(rt.block_on(provider.access_token()).unwrap(), "at");

        // 2 回目の要求の code_verifier は、URL 2 の code_challenge に対応する
        let requests = rt.block_on(server.received_requests()).unwrap();
        assert_eq!(requests.len(), 2);
        let form: std::collections::HashMap<String, String> =
            url::form_urlencoded::parse(&requests[1].body)
                .into_owned()
                .collect();
        assert_eq!(form.get("code").map(String::as_str), Some("code2"));
        let verifier = PkceCodeVerifier::new(form.get("code_verifier").unwrap().clone());
        assert_eq!(
            PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str(),
            challenge2
        );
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
    use zoom_video_mover_lib::components::download::{ControlState, DownloadControl};
    use zoom_video_mover_lib::gui::{
        AppMessage, AppScreen, ErrorKind, ErrorReport, RetryAction, UiSender, ZoomDownloaderApp,
    };
    use zoom_video_mover_lib::services::{
        DownloadOutcome, DownloadService, MockAuthService, MockBrowserLauncher, MockConfigService,
        MockRecordingService, Selection,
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
            _selected_recordings: &[Selection],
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

    /// 項目 6 の回帰テスト: ダウンロード中に、検索のエラー（`retry: FetchRecordings`）が届いても、
    /// ダウンロードの状態は続き（制御のハンドルを持ったまま）、キャンセルできる。2 つ目のバッチは始まらない。
    ///
    /// - 元の反例: `AppMessage::Error` は種類・由来を問わず `finish_download()` を呼んでいたので、検索のエラーで
    ///   ダウンロードの状態が解除された。バッチ（別スレッドの `download_files`）は動き続けていて、GUI から見えないバッチが残り、
    ///   その状態で `start_download()` を呼ぶと 2 つ目のバッチが同時に動いた。
    ///   直す前の Lean の定理は `Findings.lean` の `orphan_reachable`、`two_batches_reachable`（削除した）。
    /// - 直した箇所: `src/gui/state.rs` の `handle_error`。どの操作のエラーか（`ErrorReport.retry`）で扱いを分け、
    ///   ダウンロードを終わらせるのはダウンロードのエラーだけにした。ダウンロードの状態は `src/gui/view.rs` の
    ///   `DownloadPhase`（ダウンロード中ならハンドルを必ず持つ）。
    /// - Lean: `AppDesign.lean` の `onError_download`、`other_errors_keep_download`、`flat_noOrphan`、
    ///   `orphanTrace_keeps_control`、`twoBatchesTrace_cannot_start_second`、`startDownload_noop_while_downloading`
    ///   （照合の表の歩行 0）
    #[test]
    fn fixed_error_during_download_keeps_batch() {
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
        app.select_recording(Selection::Meeting {
            uuid: "uuid-1".to_string(),
        });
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

            // ダウンロードの状態は続いていて、アプリはハンドルを持っている
            assert_eq!(app.current_screen(), &AppScreen::Error);
            assert!(
                app.is_downloading(),
                "検索のエラーでダウンロードを終わらせない"
            );
            assert_eq!(app.download_control_state(), Some(ControlState::Running));
            assert_eq!(running.load(Ordering::SeqCst), 1);

            // 同じ操作の列: 「設定に戻る」→「録画リスト」→「ダウンロード」。2 つ目のバッチは始まらない
            app.set_current_screen(AppScreen::Config);
            app.set_current_screen(AppScreen::Recordings);
            app.start_download();
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(
                started.load(Ordering::SeqCst),
                1,
                "2 つ目のバッチが始まった"
            );
            assert_eq!(
                app.current_screen(),
                &AppScreen::Recordings,
                "何も変わらない"
            );

            // 進捗の画面からキャンセルできる（ハンドルがバッチに届く）
            app.set_current_screen(AppScreen::Progress);
            app.cancel_download();
            assert!(app.is_cancelling());
            assert_eq!(app.download_control_state(), Some(ControlState::Cancelled));
        }));

        // 必ずモックを解放して、スレッドを終わらせる
        release.store(true, Ordering::SeqCst);
        wait_until("バッチの終了", || running.load(Ordering::SeqCst) == 0);
        if let Err(e) = result {
            std::panic::resume_unwind(e);
        }
        // バッチの結果（このモックは Completed を返す）が届くと、ダウンロードの状態が終わる
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.is_downloading() {
            assert!(Instant::now() < deadline, "バッチの結果が届かない");
            app.process_messages_for_test();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.download_control_state(), None);
    }

    /// 項目 7 の回帰テスト: 認証済み（`SessionRestored` の処理後）に `AuthUrlGenerated` を処理しても、
    /// 認証済みのまま（認証中にならず、届いた URL は使わない。認証済みの状態は、型の上で URL を持てない）。
    ///
    /// - 元の反例: `AuthUrlGenerated` の処理が認証済みかどうかを見ずに `is_authenticating = true` にしたので、
    ///   認証済みかつ認証中になった（「設定を読込」の後、復元が終わる前に「認証開始」を押し、復元が先に終わった場合）。
    ///   直す前の Lean の定理は `Findings.lean` の `auth_overlap_reachable`（削除した）。
    /// - 直した箇所: `src/gui/state.rs` の `apply_message` の `AuthUrlGenerated`。認証済みでないときだけコード待ちにし、
    ///   認証済みなら URL を使わない（生成中の印だけを下ろす）。認証の状態は `src/gui/view.rs` の `View`
    ///   （認証中かつ認証済み、は書けない）。
    /// - Lean: `AppDesign.lean` の `authUrlGenerated_keeps_signedIn`、`flat_authExclusive`、
    ///   `authOverlapTrace_stays_signedIn`（照合の表の歩行 1）
    #[test]
    fn fixed_auth_url_after_session_restored_keeps_signed_in() {
        let mut app = ZoomDownloaderApp::new_with_services(services_with(GatedDownload::idle()));
        app.sender()
            .send(AppMessage::SessionRestored(session()))
            .unwrap();
        app.process_messages_for_test();
        assert!(app.is_authenticated());
        assert!(!app.is_authenticating());
        let status = app.status_message().to_string();

        app.sender()
            .send(AppMessage::AuthUrlGenerated(
                "https://zoom.us/oauth/authorize?x=1".to_string(),
            ))
            .unwrap();
        app.process_messages_for_test();

        assert!(app.is_authenticated());
        assert!(!app.is_authenticating());
        assert_eq!(
            app.status_message(),
            status,
            "認証済みなら、届いた URL は使わない（URL 生成後の案内も出さない）"
        );
        assert!(!app.auth_url_requested());
    }

    /// レビューの指摘 R2 の回帰テスト: コード待ちで認可コードを入れた後に、新しい認証 URL が届くと、
    /// コード待ちのまま、認可コードの欄が空になる。
    ///
    /// - 元の挙動: コード待ちのときに `AuthUrlGenerated` が届くと、表示中の URL だけを置き換え、認可コードの欄は
    ///   そのまま残した。認証サービスは新しい URL のフローを待っているので、前の URL で得たコードを
    ///   「認証完了」で送ると、必ず失敗した。
    /// - 直した箇所: `src/gui/state.rs` の `apply_message` の `AuthUrlGenerated`。認証済みでなければ、届いた URL と
    ///   空の認可コードでコード待ちにする。
    /// - Lean: `AppDesign.lean` の `authUrlGenerated_awaits_with_empty_code`、`regenerateTrace_clears_code`
    #[test]
    fn fixed_new_auth_url_clears_auth_code() {
        let mut app = ZoomDownloaderApp::new_with_services(services_with(GatedDownload::idle()));
        app.set_current_screen(AppScreen::Auth);
        app.sender()
            .send(AppMessage::AuthUrlGenerated(
                "https://zoom.us/oauth/authorize?state=first".to_string(),
            ))
            .unwrap();
        app.process_messages_for_test();
        assert!(app.is_authenticating());
        app.set_auth_code("code-from-first-url");
        assert!(app.auth_code_nonempty());

        app.sender()
            .send(AppMessage::AuthUrlGenerated(
                "https://zoom.us/oauth/authorize?state=second".to_string(),
            ))
            .unwrap();
        app.process_messages_for_test();

        assert!(app.is_authenticating(), "コード待ちのまま");
        assert!(
            !app.auth_code_nonempty(),
            "前の URL で入れた認可コードは残らない"
        );
        assert!(!app.auth_url_requested());
        assert_eq!(app.current_screen(), &AppScreen::Auth, "画面は変わらない");
    }

    /// レビューの指摘 R4 の回帰テスト: 認証済みで、認証 URL の生成のエラー画面から `retry_last_operation()` を
    /// 呼ぶと、認証画面になるだけで、認証 URL の生成は始まらず、ステータスは "Retrying..." にならない。
    ///
    /// - 元の挙動: 認証 URL の生成のリトライは、認証済みかどうかを見ずに生成を始め、"Retrying..." を出した。
    ///   届いた URL は認証済みなので使われず、ステータスは "Retrying..." のまま残った。
    /// - 直した箇所: `src/gui/actions.rs` の `can_request_auth_url`（生成中でなく、認証済みでない）を足し、
    ///   `start_authentication` の入口と、`retry_last_operation` の "Retrying..." の判定に使う。
    /// - Lean: `AppDesign.lean` の `startAuth_noop_when_signedIn`、`retryAuthUrlSignedInTrace_requests_nothing`
    #[test]
    fn fixed_retry_auth_url_when_signed_in_requests_nothing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut auth = MockAuthService::new();
        {
            let calls = Arc::clone(&calls);
            auth.expect_generate_auth_url().returning(move |_, _| {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok("https://zoom.us/oauth/authorize?x=1".to_string())
            });
        }
        let mut services = services_with(GatedDownload::idle());
        services.auth_service = Arc::new(auth);
        let mut app = ZoomDownloaderApp::new_with_services(services);
        app.set_credentials("id", "secret");
        app.sender()
            .send(AppMessage::SessionRestored(session()))
            .unwrap();
        app.sender()
            .send(AppMessage::Error(ErrorReport {
                message: "auth url failed".to_string(),
                kind: ErrorKind::Network,
                retry: Some(RetryAction::GenerateAuthUrl),
            }))
            .unwrap();
        app.process_messages_for_test();
        assert!(app.is_authenticated());
        assert_eq!(app.error_retry(), Some(RetryAction::GenerateAuthUrl));

        app.retry_last_operation();

        assert_eq!(app.current_screen(), &AppScreen::Auth);
        assert!(app.is_authenticated());
        assert!(!app.auth_url_requested(), "生成中の印は立たない");
        assert_eq!(app.status_message(), "Ready", "\"Retrying...\" にならない");
        assert!(!app.status_is_error());
        // 生成を始めていれば、別スレッドがすぐにサービスを呼ぶ
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "generate_auth_url が呼ばれた"
        );
        app.process_messages_for_test();
        assert!(app.is_authenticated());
        assert_eq!(app.status_message(), "Ready");
    }

    /// 項目 9 の回帰テスト: 未認証のまま、エラー画面（リトライが `FetchRecordings`）から `retry_last_operation()` を
    /// 呼ぶと、認証画面になる（録画リストの画面にはならない）。検索は始まらない。
    ///
    /// - 元の反例: リトライが認証の有無を見ずに画面を `Recordings` にしたので、未認証のまま録画のない録画リストの画面が出た。
    ///   ダウンロード中にサインアウトし、進捗の画面で完了が届いた場合も同じだった（`finish_download`）。
    ///   直す前の Lean の定理は `Findings.lean` の `recordings_without_session_reachable`（削除した）。
    /// - 直した箇所: `src/gui/actions.rs` の `retry_last_operation` と `src/gui/state.rs` の `finish_download`。
    ///   録画リストの画面へ行く遷移を `src/gui/view.rs` の `View::show_recordings_or_auth`
    ///   （認証済みでなければ認証画面）にまとめた。録画リストの画面は、認証済みの枝（`SignedInScreen::Recordings`）にしかない。
    /// - Lean: `AppDesign.lean` の `ScreenD.recordingsOrAuth`、`retry_without_session`、
    ///   `finish_on_progress_without_session`、`flat_recordingsNeedsSession`、
    ///   `recordingsWithoutSessionTrace_goes_to_auth`、`recordingsWithoutSessionTrace2_goes_to_auth`（照合の表の歩行 5・6）
    #[test]
    fn fixed_retry_fetch_without_session_shows_auth() {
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
        assert_eq!(app.current_screen(), &AppScreen::Auth);
        assert!(app.recordings().is_none());
        assert!(!app.is_searching(), "検索は始まっていない");

        // ダウンロード中にサインアウトし、進捗の画面で完了が届いた場合も、認証画面になる
        let mut app = ZoomDownloaderApp::new_with_services(services_with(GatedDownload::idle()));
        app.set_is_downloading(true);
        app.set_current_screen(AppScreen::Progress);
        app.sender()
            .send(AppMessage::DownloadComplete(vec![]))
            .unwrap();
        app.process_messages_for_test();
        assert!(!app.is_authenticated());
        assert!(!app.is_downloading());
        assert_eq!(app.current_screen(), &AppScreen::Auth);
    }
}
