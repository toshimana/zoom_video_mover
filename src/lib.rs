//! Zoom Video Mover ライブラリ - レイヤードアーキテクチャ実装
//!
//! # アーキテクチャ構成
//! - components: ビジネスロジック・コンポーネント層
//! - errors: 統一エラーハンドリング層
//! - gui: プレゼンテーション層
//! - windows_console: プラットフォーム固有処理層

pub mod components;
pub mod errors;
pub mod gui;
pub mod services;
pub mod services_impl;
pub mod windows_console;

// 公開API
pub use components::api::{
    MeetingRecording, MeetingSummaryResponse, RecordingFile, RecordingFileType,
    RecordingSearchResponse, SummaryDetail,
};
pub use components::auth::AuthToken;
pub use components::config::{AppConfig, OAuthConfig};
pub use errors::{AppError, AppResult};
pub use gui::{AppMessage, ZoomDownloaderApp};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// 文字列を最大 `max_bytes` バイト以内で、UTF-8の文字境界に沿って切り詰める
///
/// ログ出力用に長いレスポンス本文を短縮する際など、マルチバイト文字
/// （日本語等）を含む文字列をバイト位置で切ってもパニックしないための共通ヘルパー。
///
/// # 事前条件
/// - なし（空文字列・`max_bytes == 0` も許可）
///
/// # 事後条件
/// - 返り値は `s` の先頭部分文字列であり、バイト長は `max_bytes` 以下
/// - `s.len() <= max_bytes` の場合は `s` 全体を返す
///
/// # 不変条件
/// - 入力文字列は変更されない（純粋関数）
pub fn truncate_at_char_boundary(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// ファイル名のサニタイズ
///
/// # 事前条件
/// - なし（空文字列も許可）
///
/// # 事後条件
/// - Windows/Linux/macOSで使用可能なファイル名が返される
/// - 特殊文字が適切に置換され、制御文字は除去される
/// - 末尾のドット・空白は除去される（Windowsで無効なため）
///
/// # 不変条件
/// - 入力文字列の意味は可能な限り保たれる
pub fn sanitize_filename(input: &str) -> String {
    // 空文字列の早期処理
    if input.is_empty() {
        return "unnamed".to_string();
    }

    let without_control: String = input.chars().filter(|c| !c.is_control()).collect();
    let mut result = without_control
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_")
        .replace("  ", " ")
        .trim()
        .trim_end_matches(['.', ' '])
        .to_string();

    // Windows予約名の回避
    let reserved_names = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if reserved_names
        .iter()
        .any(|&name| result.to_uppercase() == name)
    {
        result = format!("_{}", result);
    }

    // 空の場合のフォールバック
    if result.is_empty() {
        result = "unnamed".to_string();
    }

    // 長すぎる場合の切り詰め（文字境界を考慮）
    if result.len() > 200 {
        // 文字境界を考慮した切り詰め
        result = truncate_at_char_boundary(&result, 200)
            .trim_end()
            .trim_end_matches(['.', ' '])
            .to_string();

        // 切り詰め後に空になった場合の処理
        if result.is_empty() {
            result = "unnamed".to_string();
        }
    }

    debug_assert!(!result.is_empty(), "sanitized filename must not be empty");
    debug_assert!(
        !result.contains('/'),
        "sanitized filename must not contain /"
    );

    result
}

/// API由来の短い識別子（拡張子・recording_type等）をファイル名部品として安全な形にする
///
/// # 事前条件
/// - なし
///
/// # 事後条件
/// - ASCII英数字・`_`・`-` のみからなる小文字の文字列（最大 `max_len` 文字）が返される
/// - 該当文字がない場合は空文字列が返される
///
/// # 不変条件
/// - 入力文字列は変更されない（純粋関数）
fn sanitize_component(input: &str, max_len: usize) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(max_len)
        .collect::<String>()
        .to_lowercase()
}

/// 会議録画ファイルの保存パスを生成する（内部実装）
///
/// `disambiguator` が指定された場合、拡張子の直前に `_<disambiguator>` を付与する。
fn build_file_path(
    meeting: &MeetingRecording,
    recording_file: &RecordingFile,
    disambiguator: Option<&str>,
) -> String {
    // 日付フォルダ: 数字とハイフンのみ許可（パス区切り・".." 等の混入を防ぐ）
    let date_raw = meeting.start_time.split('T').next().unwrap_or("");
    let date_str: String = date_raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    let date_str = if date_str.is_empty() {
        "unknown-date".to_string()
    } else {
        date_str
    };
    let topic_safe = sanitize_filename(&meeting.topic);
    let file_type_label = recording_file.file_type.to_string().to_lowercase();
    let extension = match sanitize_component(&recording_file.file_extension, 16) {
        ext if !ext.is_empty() => ext,
        _ => recording_file.file_type.extension().to_string(),
    };

    // start_timeからHH-MMを抽出（数字以外は除去）
    let time_str = meeting.start_time.split('T').nth(1).unwrap_or("00:00:00");
    let time_clean = time_str
        .split('Z')
        .next()
        .unwrap_or(time_str)
        .split('+')
        .next()
        .unwrap_or(time_str);
    let mut time_parts = time_clean.split(':').map(|part| {
        let digits: String = part.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            "00".to_string()
        } else {
            digits
        }
    });
    let hh = time_parts.next().unwrap_or_else(|| "00".to_string());
    let mm = time_parts.next().unwrap_or_else(|| "00".to_string());

    let mut file_name = format!(
        "{}_{}-{}_{}_{}",
        date_str, hh, mm, topic_safe, file_type_label
    );
    let recording_type = sanitize_component(&recording_file.recording_type, 64);
    if !recording_type.is_empty() {
        file_name.push('_');
        file_name.push_str(&recording_type);
    }
    if let Some(tag) = disambiguator {
        file_name.push('_');
        file_name.push_str(tag);
    }

    format!("{}/{}.{}", date_str, file_name, extension)
}

/// 会議録画ファイルの保存パスを生成する
///
/// # 事前条件
/// - meeting.start_time はISO 8601形式の文字列である
///
/// # 事後条件
/// - "YYYY-MM-DD/YYYY-MM-DD_HH-MM_topic_filetype[_recordingtype].ext" 形式のパスが返される
///   （recording_type が空の場合は `_recordingtype` を省略）
/// - 拡張子は1つだけ付与される
/// - 日付フォルダ・拡張子・recording_type はサニタイズ済み
///
/// # 注意
/// - 同一バッチ内での一意性は保証しない。複数ファイルを保存する場合は
///   [`generate_unique_file_paths`] を使用すること
pub fn generate_file_path(meeting: &MeetingRecording, recording_file: &RecordingFile) -> String {
    build_file_path(meeting, recording_file, None)
}

/// ダウンロード対象ファイル群に対し、互いに衝突しない保存パスを生成する
///
/// # 事前条件
/// - なし（空スライスも許可）
///
/// # 事後条件
/// - 返り値の長さは `files` と同じで、順序も対応する
/// - 返り値の全パスは互いに異なる（Windowsを考慮し大文字小文字を区別せず比較）
/// - 基本パス（[`generate_file_path`]）が他と衝突しないファイルは基本パスのまま
/// - 基本パスが衝突するファイルは、該当する全ファイルに `_<ファイルID先頭8文字>` を付与する
///   （入力順に依存せず同じファイルは同じ名前になる）
/// - それでも衝突する場合は `_<ファイルID>_<連番>` を付与する
///
/// # 不変条件
/// - 入力は変更されない（純粋関数）
pub fn generate_unique_file_paths(files: &[(&MeetingRecording, &RecordingFile)]) -> Vec<String> {
    let base_paths: Vec<String> = files
        .iter()
        .map(|(meeting, file)| generate_file_path(meeting, file))
        .collect();

    let mut base_counts: HashMap<String, usize> = HashMap::new();
    for path in &base_paths {
        *base_counts.entry(path.to_lowercase()).or_insert(0) += 1;
    }

    let mut used: HashSet<String> = HashSet::new();
    let mut result = Vec::with_capacity(files.len());
    for ((meeting, file), base) in files.iter().zip(base_paths) {
        let mut path = if base_counts[&base.to_lowercase()] > 1 {
            let short_id: String = sanitize_component(&file.stable_id(), 8);
            let short_id = if short_id.is_empty() {
                "dup".to_string()
            } else {
                short_id
            };
            build_file_path(meeting, file, Some(&short_id))
        } else {
            base
        };

        // 短縮IDでも衝突する稀なケースは連番で回避
        if used.contains(&path.to_lowercase()) {
            let short_id = sanitize_component(&file.stable_id(), 8);
            let mut n = 2usize;
            loop {
                let tag = format!("{}_{}", short_id, n)
                    .trim_start_matches('_')
                    .to_string();
                let candidate = build_file_path(meeting, file, Some(&tag));
                if !used.contains(&candidate.to_lowercase()) {
                    path = candidate;
                    break;
                }
                n += 1;
            }
        }

        used.insert(path.to_lowercase());
        result.push(path);
    }

    debug_assert_eq!(result.len(), files.len());
    result
}

/// 日時文字列をパース
///
/// # 事前条件
/// - datetime_str は空でない文字列である
///
/// # 事後条件
/// - 有効なDateTime<Utc>が返される
/// - パース失敗時はデフォルト値が返される
///
/// # 不変条件
/// - 入力文字列は変更されない
pub fn parse_datetime(datetime_str: &str) -> DateTime<Utc> {
    assert!(!datetime_str.is_empty(), "datetime_str must not be empty");

    chrono::DateTime::parse_from_rfc3339(datetime_str)
        .unwrap_or_else(|_| {
            // フォールバック: 2025年1月1日のUTC時刻
            chrono::DateTime::parse_from_rfc3339("2025-01-01T00:00:00Z")
                .expect("Default datetime should be valid")
        })
        .with_timezone(&chrono::Utc)
}

// Config構造体（設定ファイル読み書き用）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: Option<String>,
}

impl Config {
    pub fn load_from_file(path: &str) -> Result<Self, Box<dyn std::error::Error>> {
        use std::fs;
        let content = fs::read_to_string(path)?;
        let config: Config = toml::from_str(&content)?;
        Ok(config)
    }

    pub fn create_sample_file(path: &str) -> Result<(), Box<dyn std::error::Error>> {
        use std::fs;
        let sample_config = Config {
            client_id: "your_zoom_client_id".to_string(),
            client_secret: "your_zoom_client_secret".to_string(),
            redirect_uri: Some("http://localhost:8080/callback".to_string()),
        };
        let content = toml::to_string_pretty(&sample_config)?;
        fs::write(path, content)?;
        Ok(())
    }

    pub fn save_to_file(&self, path: &str) -> Result<(), Box<dyn std::error::Error>> {
        use std::fs;
        let content = toml::to_string_pretty(self)?;
        fs::write(path, content)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    #[test]
    fn test_sanitize_filename() {
        assert_eq!(sanitize_filename("test"), "test");
        assert_eq!(sanitize_filename("test/file"), "test_file");
        assert_eq!(sanitize_filename("CON"), "_CON");
    }

    #[test]
    fn test_parse_datetime() {
        let dt = parse_datetime("2025-01-01T00:00:00Z");
        assert_eq!(dt.year(), 2025);
    }

    fn make_test_meeting(start_time: &str, topic: &str) -> MeetingRecording {
        MeetingRecording {
            uuid: "test-uuid".to_string(),
            id: 1234567890,
            account_id: String::new(),
            host_id: "host".to_string(),
            topic: topic.to_string(),
            meeting_type: 2,
            start_time: start_time.to_string(),
            timezone: "UTC".to_string(),
            duration: 3600,
            total_size: 0,
            recording_count: 0,
            recording_files: vec![],
        }
    }

    fn make_test_file(file_type: RecordingFileType, file_extension: &str) -> RecordingFile {
        RecordingFile {
            id: "file1".to_string(),
            meeting_id: String::new(),
            recording_start: String::new(),
            recording_end: String::new(),
            file_type,
            file_extension: file_extension.to_string(),
            file_size: 0,
            play_url: None,
            download_url: "https://example.com/dl".to_string(),
            status: String::new(),
            recording_type: String::new(),
        }
    }

    #[test]
    fn test_generate_file_path_mp4() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Project Discussion");
        let file = make_test_file(RecordingFileType::MP4, "MP4");
        let path = generate_file_path(&meeting, &file);
        assert_eq!(
            path,
            "2025-02-24/2025-02-24_10-30_Project Discussion_mp4.mp4"
        );
    }

    #[test]
    fn test_generate_file_path_summary_empty_extension() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Project Discussion");
        let file = make_test_file(RecordingFileType::Summary, "");
        let path = generate_file_path(&meeting, &file);
        assert_eq!(
            path,
            "2025-02-24/2025-02-24_10-30_Project Discussion_summary.json"
        );
    }

    #[test]
    fn test_generate_file_path_no_double_extension() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Test");
        let file = make_test_file(RecordingFileType::MP4, "MP4");
        let path = generate_file_path(&meeting, &file);
        // ファイル名に拡張子が1つだけであること
        assert!(path.ends_with(".mp4"));
        assert!(!path.ends_with(".mp4.mp4"));
    }

    #[test]
    fn test_generate_file_path_folder_is_date_only() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Test");
        let file = make_test_file(RecordingFileType::MP4, "MP4");
        let path = generate_file_path(&meeting, &file);
        let folder = path.split('/').next().unwrap();
        assert_eq!(folder, "2025-02-24");
    }

    fn make_typed_file(id: &str, recording_type: &str) -> RecordingFile {
        RecordingFile {
            id: id.to_string(),
            recording_type: recording_type.to_string(),
            ..make_test_file(RecordingFileType::MP4, "MP4")
        }
    }

    #[test]
    fn test_generate_file_path_includes_recording_type() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Project Discussion");
        let file = make_typed_file("file1", "shared_screen_with_speaker_view");
        assert_eq!(
            generate_file_path(&meeting, &file),
            "2025-02-24/2025-02-24_10-30_Project Discussion_mp4_shared_screen_with_speaker_view.mp4"
        );
    }

    /// 回帰テスト: 同一会議の複数MP4（ビュー違い）が同じパスにならないこと
    #[test]
    fn test_unique_paths_two_mp4_of_one_meeting_differ_by_recording_type() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Weekly");
        let speaker = make_typed_file("aaaa1111-x", "active_speaker");
        let gallery = make_typed_file("bbbb2222-y", "gallery_view");
        let paths = generate_unique_file_paths(&[(&meeting, &speaker), (&meeting, &gallery)]);
        assert_ne!(paths[0], paths[1]);
        // recording_type で区別できる場合はIDを付与しない
        assert!(
            paths[0].ends_with("_mp4_active_speaker.mp4"),
            "{}",
            paths[0]
        );
        assert!(paths[1].ends_with("_mp4_gallery_view.mp4"), "{}", paths[1]);
    }

    /// 回帰テスト: recording_type も同じ（途中停止・再開で分割された録画等）でも衝突しないこと
    #[test]
    fn test_unique_paths_same_recording_type_get_id_suffix_order_independent() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Weekly");
        let first = make_typed_file("aaaa1111-x", "active_speaker");
        let second = make_typed_file("bbbb2222-y", "active_speaker");
        let without_type = make_typed_file("cccc3333-z", "");

        let paths = generate_unique_file_paths(&[
            (&meeting, &first),
            (&meeting, &second),
            (&meeting, &without_type),
        ]);
        assert_eq!(
            paths[0],
            "2025-02-24/2025-02-24_10-30_Weekly_mp4_active_speaker_aaaa1111.mp4"
        );
        assert_eq!(
            paths[1],
            "2025-02-24/2025-02-24_10-30_Weekly_mp4_active_speaker_bbbb2222.mp4"
        );
        assert_eq!(paths[2], "2025-02-24/2025-02-24_10-30_Weekly_mp4.mp4");

        // 入力順を入れ替えても同じファイルは同じパスになる
        let reversed = generate_unique_file_paths(&[(&meeting, &second), (&meeting, &first)]);
        assert_eq!(reversed[0], paths[1]);
        assert_eq!(reversed[1], paths[0]);
    }

    #[test]
    fn test_unique_paths_never_collide_even_with_identical_ids() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Weekly");
        let a = make_typed_file("same", "active_speaker");
        let b = make_typed_file("same", "active_speaker");
        let c = make_typed_file("SAME", "Active_Speaker");
        let paths = generate_unique_file_paths(&[(&meeting, &a), (&meeting, &b), (&meeting, &c)]);
        let lowered: HashSet<String> = paths.iter().map(|p| p.to_lowercase()).collect();
        assert_eq!(lowered.len(), 3, "{:?}", paths);
    }

    #[test]
    fn test_generate_file_path_sanitizes_api_fields() {
        let meeting = make_test_meeting("../..\\x:T1/0:3.0", "Topic");
        let mut file = make_typed_file("id", "../type\\x");
        file.file_extension = "../MP4 \u{0007}".to_string();
        let path = generate_file_path(&meeting, &file);
        let (folder, name) = path.split_once('/').unwrap();
        assert!(!folder.contains('.') && !folder.contains('\\'), "{}", path);
        assert!(!name.contains('/') && !name.contains('\\'), "{}", path);
        assert!(!name.contains(".."), "{}", path);
        assert!(name.ends_with(".mp4"), "{}", path);
    }

    #[test]
    fn test_sanitize_filename_strips_control_chars_and_trailing_dots() {
        assert_eq!(sanitize_filename("a\u{0007}b\tc\n"), "abc");
        assert_eq!(sanitize_filename("meeting..."), "meeting");
        assert_eq!(sanitize_filename("meeting. . "), "meeting");
        assert_eq!(sanitize_filename("CON."), "_CON");
        assert_eq!(sanitize_filename("..."), "unnamed");
        assert_eq!(sanitize_filename("会議。"), "会議。");
    }

    /// 回帰テスト: 日本語文字の途中で切ってもパニックしないこと
    #[test]
    fn test_truncate_at_char_boundary_japanese_mid_character() {
        let s = "日本語のテキスト"; // 各文字3バイト
        for max in 0..=s.len() + 2 {
            let t = truncate_at_char_boundary(s, max);
            assert!(t.len() <= max);
            assert!(s.starts_with(t));
        }
        assert_eq!(truncate_at_char_boundary(s, 4), "日");
        assert_eq!(truncate_at_char_boundary(s, 2), "");
        assert_eq!(truncate_at_char_boundary("abc", 10), "abc");
    }
}
