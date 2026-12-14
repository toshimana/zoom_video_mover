use chrono::{Duration, Utc};
use proptest::prelude::*;
use tempfile::TempDir;
/// Property-basedテスト基盤拡張 - 1000ケース以上の網羅的品質保証
///
/// # テスト戦略
/// - 全コンポーネントの重要関数をProperty-basedテストで検証
/// - 1000ケース以上の自動検証による品質保証基盤
/// - データ整合性・境界値・異常系の完全検証
use zoom_video_mover_lib::components::{
    api::{ApiComponent, ApiConfig, MeetingRecording, RecordingFile, RecordingFileType},
    auth::{AuthComponent, AuthToken, OAuthConfig},
    download::{DownloadComponent, DownloadConfig},
    ComponentLifecycle,
};
use zoom_video_mover_lib::errors::AppError;
use zoom_video_mover_lib::{generate_file_path, sanitize_filename};

// ===== 任意値生成器定義 =====

// 有効なファイル名文字列生成器
prop_compose! {
    fn arb_valid_filename()
        (base in "[a-zA-Z0-9_\\-]{1,50}",
         ext in "[a-zA-Z0-9]{2,5}")
        -> String
    {
        format!("{}.{}", base, ext)
    }
}

// 危険なファイル名文字列生成器（特殊文字含む）
prop_compose! {
    fn arb_dangerous_filename()
        (chars in "[\\PC]{1,100}")
        -> String
    {
        chars
    }
}

// OAuth設定生成器
prop_compose! {
    fn arb_oauth_config()
        (client_id in "[a-zA-Z0-9]{10,50}",
         client_secret in "[a-zA-Z0-9]{20,100}",
         port in 8000u16..9000u16,
         scopes in prop::collection::vec("[a-z:]{5,20}", 1..5))
        -> OAuthConfig
    {
        OAuthConfig {
            client_id,
            client_secret,
            redirect_uri: format!("http://localhost:{}/callback", port),
            scopes,
        }
    }
}

// 認証トークン生成器
prop_compose! {
    fn arb_auth_token()
        (access_token in "[a-zA-Z0-9]{50,100}",
         refresh_token in "[a-zA-Z0-9]{50,100}",
         // 期限（いまからのミリ秒）。期限切れも含め、秒未満の端数がある値も生成する。
         // 実時計を読むので、生成から判定までに期限をまたがないよう、いまの前後 5 秒は避ける
         expires_in_ms in prop_oneof![5_000i64..86_400_000i64, -86_400_000i64..-5_000i64],
         scopes in prop::collection::vec("[a-z:]{5,20}", 1..5))
        -> AuthToken
    {
        AuthToken {
            access_token,
            token_type: "Bearer".to_string(),
            expires_at: Utc::now() + Duration::milliseconds(expires_in_ms),
            refresh_token: Some(refresh_token),
            scopes,
        }
    }
}

// 録画ファイル情報生成器
prop_compose! {
    fn arb_recording_file()
        (id in "[a-zA-Z0-9]{10,20}",
         meeting_id in "[0-9]{10,15}",
         file_type in prop::sample::select(vec![
             RecordingFileType::MP4,
             RecordingFileType::M4A,
             RecordingFileType::Transcript,
             RecordingFileType::Chat,
             RecordingFileType::ClosedCaption,
             RecordingFileType::Timeline,
             RecordingFileType::Summary,
         ]),
         file_size in 1024u64..1_000_000_000u64,
         file_name in arb_valid_filename())
        -> RecordingFile
    {
        RecordingFile {
            id: id.clone(),
            meeting_id,
            recording_start: Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            recording_end: (Utc::now() + Duration::hours(1)).format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            file_type,
            file_extension: file_name.split('.').next_back().unwrap_or("mp4").to_string(),
            file_size,
            play_url: Some(format!("https://example.com/play/{}", id)),
            download_url: format!("https://example.com/download/{}", id),
            status: "completed".to_string(),
            recording_type: "shared_screen_with_speaker_view".to_string(),
        }
    }
}

// 会議録画情報生成器
prop_compose! {
    fn arb_meeting_recording()
        (id in 1000000000u64..9999999999u64,
         uuid in "[a-zA-Z0-9\\+/]{20,30}",
         topic in "[\\w\\s]{5,50}",
         duration in 300u32..7200u32,
         files in prop::collection::vec(arb_recording_file(), 1..5))
        -> MeetingRecording
    {
        MeetingRecording {
            uuid,
            id,
            account_id: "account123".to_string(),
            host_id: "host123".to_string(),
            topic,
            meeting_type: 2,
            start_time: Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            timezone: "UTC".to_string(),
            duration,
            total_size: files.iter().map(|f| f.file_size).sum(),
            recording_count: files.len() as u32,
            recording_files: files,
        }
    }
}

// ===== Property-basedテスト実装 =====

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// ファイル名サニタイズの完全性Property検証
    #[test]
    fn filename_sanitize_comprehensive_properties(
        input in arb_dangerous_filename()
    ) {
        let sanitized = sanitize_filename(&input);

        // Property 1: 結果は常に有効なファイル名
        prop_assert!(!sanitized.is_empty());
        prop_assert!(sanitized.len() <= 200);

        // Property 2: 危険な文字が除去されている
        prop_assert!(!sanitized.contains('/'));
        prop_assert!(!sanitized.contains('\\'));
        prop_assert!(!sanitized.contains(':'));
        prop_assert!(!sanitized.contains('*'));
        prop_assert!(!sanitized.contains('?'));
        prop_assert!(!sanitized.contains('"'));
        prop_assert!(!sanitized.contains('<'));
        prop_assert!(!sanitized.contains('>'));
        prop_assert!(!sanitized.contains('|'));

        // Property 3: Windows予約名が回避されている
        let windows_reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3",
                               "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
                               "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6",
                               "LPT7", "LPT8", "LPT9"];
        for reserved in windows_reserved {
            if sanitized.to_uppercase() == reserved {
                prop_assert!(sanitized.starts_with('_'));
            }
        }

        // Property 4: 冪等性（同じ入力に対して常に同じ出力）
        let sanitized2 = sanitize_filename(&input);
        prop_assert_eq!(sanitized, sanitized2);
    }

    /// 認証トークンのライフサイクルProperty検証
    #[test]
    fn auth_token_lifecycle_properties(
        token in arb_auth_token()
    ) {
        // Property 1: 有効なトークンは有効期限内
        if token.expires_at > Utc::now() {
            prop_assert!(token.is_valid());
        }

        // Property 2: アクセストークンが存在する
        prop_assert!(!token.access_token.is_empty());

        // Property 3: スコープが存在する
        prop_assert!(!token.scopes.is_empty());

        // Property 4: スコープ確認の正確性
        for scope in &token.scopes {
            prop_assert!(token.has_scope(scope));
        }

        // Property 5: 存在しないスコープは確認されない
        prop_assert!(!token.has_scope("nonexistent:scope"));

        // Property 6: 残り時間の一貫性（有効なら正、期限切れなら 0）。
        // 期限まで 1 秒未満の場合は、実時計では安定して作れないので `tests/lean_findings.rs` の
        // `fixed_valid_token_has_positive_remaining` と、Lean の `valid_iff_remaining_pos` で扱う
        let remaining = token.remaining_seconds();
        if token.is_valid() {
            prop_assert!(remaining > 0);
        } else {
            prop_assert_eq!(remaining, 0);
        }
    }

    /// エラー処理の回復可能性Property検証
    #[test]
    fn error_recovery_properties(
        message in "[\\PC]{1,100}",
        status_code in 400u16..600u16
    ) {
        // Property 1: ネットワークエラーの回復可能性
        let network_error = AppError::network(&message, None::<std::io::Error>);
        prop_assert!(network_error.is_recoverable());
        prop_assert!(network_error.retry_after().is_some());

        // Property 2: APIエラーの回復可能性判定
        let api_error = AppError::api(status_code, &message, None::<std::io::Error>);
        if status_code >= 500 {
            prop_assert!(api_error.is_recoverable());
        } else {
            prop_assert!(!api_error.is_recoverable());
        }

        // Property 3: バリデーションエラーの非回復性
        let validation_error = AppError::validation(&message, None);
        prop_assert!(!validation_error.is_recoverable());
        prop_assert!(validation_error.retry_after().is_none());

        // Property 4: レート制限エラーの回復可能性
        let rate_limit_error = AppError::rate_limit(&message);
        prop_assert!(rate_limit_error.is_recoverable());
    }

    /// generate_file_pathが二重拡張子を生成しないことのProperty検証
    #[test]
    fn generate_file_path_never_has_double_extension(
        meeting in arb_meeting_recording(),
        file in arb_recording_file()
    ) {
        let path = generate_file_path(&meeting, &file);

        // ファイル名部分を取得
        let file_name = path.split('/').next_back().unwrap_or(&path);

        // 二重拡張子パターンがないことを確認
        let double_ext_patterns = [
            ".mp4.mp4", ".m4a.m4a", ".vtt.vtt", ".txt.txt",
            ".json.json", ".dat.dat",
        ];
        for pattern in &double_ext_patterns {
            prop_assert!(
                !file_name.ends_with(pattern),
                "Double extension detected: {} in {}",
                pattern, file_name
            );
        }

        // フォルダ名がYYYY-MM-DD形式であること
        let folder = path.split('/').next().unwrap_or("");
        prop_assert!(
            folder.len() == 10 || folder == "unknown",
            "Folder name should be YYYY-MM-DD or 'unknown', got: {}",
            folder
        );
    }
}

// ===== 統合Property-basedテスト =====

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// 全コンポーネント連携のProperty検証
    #[test]
    fn component_integration_properties(
        oauth_config in arb_oauth_config()
    ) {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let result = rt.block_on(async {
            // Property 1: 認証コンポーネントの初期化成功
            let storage_dir = TempDir::new().unwrap();
            let mut auth_component =
                AuthComponent::with_storage_dir(oauth_config.clone(), storage_dir.path());
            let init_result = auth_component.initialize().await;
            prop_assert!(init_result.is_ok());

            // Property 2: APIコンポーネントの初期化成功
            let api_config = ApiConfig::default();
            let mut api_component = ApiComponent::new(api_config);
            let api_init_result = api_component.initialize().await;
            prop_assert!(api_init_result.is_ok());

            // Property 3: ダウンロードコンポーネントの初期化成功
            let temp_dir = TempDir::new().unwrap();
            let download_config = DownloadConfig {
                concurrent_downloads: std::num::NonZeroUsize::new(2).unwrap(),
                chunk_size: 1024,
                timeout: std::time::Duration::from_secs(30),
                max_retries: 3,
                output_directory: temp_dir.path().to_path_buf(),
            };
            let mut download_component = DownloadComponent::new(download_config);
            let download_init_result = download_component.initialize().await;
            prop_assert!(download_init_result.is_ok());

            // Property 4: コンポーネント間の健全性確認
            prop_assert!(auth_component.health_check().await);
            prop_assert!(api_component.health_check().await);
            prop_assert!(download_component.health_check().await);

            // Property 5: 適切なシャットダウン
            let shutdown_result1 = download_component.shutdown().await;
            prop_assert!(shutdown_result1.is_ok());
            let shutdown_result2 = api_component.shutdown().await;
            prop_assert!(shutdown_result2.is_ok());
            let shutdown_result3 = auth_component.shutdown().await;
            prop_assert!(shutdown_result3.is_ok());

            Ok(())
        });
        result.unwrap()
    }
}

// ===== ストレステスト =====

#[cfg(test)]
mod stress_tests {
    use super::*;
    use zoom_video_mover_lib::components::ComponentLifecycle;

    /// コンポーネント並行処理ストレステスト
    #[tokio::test]
    async fn test_concurrent_component_operations() {
        let mut handles = Vec::new();

        // 100個の並行タスクを起動
        for i in 0..100 {
            let handle = tokio::spawn(async move {
                let oauth_config = OAuthConfig {
                    client_id: format!("client_{}", i),
                    client_secret: format!("secret_{}", i),
                    redirect_uri: format!("http://localhost:808{}/callback", i % 10),
                    scopes: vec!["recording:read".to_string()],
                };

                let storage_dir = TempDir::new().unwrap();
                let mut auth_component =
                    AuthComponent::with_storage_dir(oauth_config, storage_dir.path());

                // 初期化・ヘルスチェック・シャットダウンのサイクル
                auth_component
                    .initialize()
                    .await
                    .expect("Initialize failed");
                assert!(auth_component.health_check().await);
                auth_component.shutdown().await.expect("Shutdown failed");

                i
            });

            handles.push(handle);
        }

        // すべてのタスクの完了を待機
        for handle in handles {
            let result = handle.await.expect("Task failed");
            assert!(result < 100);
        }
    }
}
