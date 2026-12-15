//! Lean の形式モデルとの照合テスト
//!
//! # テスト戦略
//! - `formal/` の Lean モデルで計算した「入力 → 期待する出力」の表（TSV）をリポジトリに置く
//! - 表は `include_str!` でコンパイル時に埋め込むので、`cargo test` に Lean は不要
//! - 実装が表と同じ出力を返すことを、1 行ずつ確かめる
//! - 表の再生成は `cd formal && lake exe vectors`（手で編集しない）

use zoom_video_mover_lib::components::api::{MeetingRecording, RecordingFile, RecordingFileType};
use zoom_video_mover_lib::components::auth::{AuthFlowState, AuthToken};
use zoom_video_mover_lib::components::download::{ControlState, DownloadControl};
use zoom_video_mover_lib::generate_unique_file_paths;
use zoom_video_mover_lib::messages::OverallProgressSnapshot;
use zoom_video_mover_lib::window_placement::{fit_rect, PixelRect};

/// A. ウィンドウ配置の表（`fit_rect`）
const FIT_RECT_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/formal/vectors/fit_rect.tsv"
));

/// TSV の 1 行（コメントと空行を除く）。行番号は 1 始まり（エディタの表示と合わせる）
struct Row<'a> {
    line_no: usize,
    cols: Vec<&'a str>,
}

/// TSV を読み、データ行（`#` で始まらない・空でない行）を列に分ける
///
/// 事前条件: なし
/// 事後条件: 各行の列数が `min_cols..=max_cols` の範囲にあることを保証する。
///           データ行が 0 件なら失敗にする（表が空でテストが素通りしないように）
/// 副作用: なし（不正な表ならパニックする）
fn read_tsv(tsv: &str, min_cols: usize, max_cols: usize) -> Vec<Row<'_>> {
    let rows: Vec<Row<'_>> = tsv
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|(i, l)| Row {
            line_no: i + 1,
            cols: l.split('\t').collect(),
        })
        .collect();
    assert!(!rows.is_empty(), "表にデータ行がありません");
    for row in &rows {
        assert!(
            (min_cols..=max_cols).contains(&row.cols.len()),
            "{} 行目: 列数が不正です（{} 列、期待は {}〜{} 列）: {:?}",
            row.line_no,
            row.cols.len(),
            min_cols,
            max_cols,
            row.cols
        );
    }
    rows
}

/// 行番号つきで `i32` を読む
fn parse_i32(row: &Row<'_>, col: usize) -> i32 {
    row.cols[col].parse().unwrap_or_else(|e| {
        panic!(
            "{} 行目の {} 列目が整数ではありません: {:?} ({e})",
            row.line_no,
            col + 1,
            row.cols[col]
        )
    })
}

/// 4 列（left, top, right, bottom）から矩形を作る
fn parse_rect(row: &Row<'_>, start: usize) -> PixelRect {
    PixelRect {
        left: parse_i32(row, start),
        top: parse_i32(row, start + 1),
        right: parse_i32(row, start + 2),
        bottom: parse_i32(row, start + 3),
    }
}

#[test]
fn fit_rect_matches_lean_model() {
    // 入力 8 列 + (`none` の 1 列 | 結果 4 列)
    let rows = read_tsv(FIT_RECT_TSV, 9, 12);
    let mut checked = 0usize;
    for row in &rows {
        let window = parse_rect(row, 0);
        let work = parse_rect(row, 4);
        let expected = match row.cols.len() {
            9 => {
                assert_eq!(
                    row.cols[8], "none",
                    "{} 行目: 9 列目が none ではありません",
                    row.line_no
                );
                None
            }
            12 => Some(parse_rect(row, 8)),
            n => panic!(
                "{} 行目: 列数が 9 でも 12 でもありません（{n} 列）",
                row.line_no
            ),
        };
        let actual = fit_rect(window, work);
        assert_eq!(
            actual, expected,
            "{} 行目: window={:?} work={:?}\n  実装: {:?}\n  表  : {:?}",
            row.line_no, window, work, actual, expected
        );
        checked += 1;
    }
    assert!(checked >= 9000, "照合したケースが少なすぎます: {checked}");
}

/// B. ダウンロード制御の操作列の表（`DownloadControl`）
const CONTROL_OPS_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/formal/vectors/control_ops.tsv"
));

/// D. 全体進捗率の表（`OverallProgressSnapshot::fraction`）
const OVERALL_FRACTION_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/formal/vectors/overall_fraction.tsv"
));

#[test]
fn download_control_ops_match_lean_model() {
    // 操作列 + 期待する状態
    let rows = read_tsv(CONTROL_OPS_TSV, 2, 2);
    let mut checked = 0usize;
    for row in &rows {
        let control = DownloadControl::new();
        // 空の操作列は `-`
        if row.cols[0] != "-" {
            for c in row.cols[0].chars() {
                match c {
                    'P' => control.pause(),
                    'R' => control.resume(),
                    'C' => control.cancel(),
                    other => panic!("{} 行目: 未知の操作 {other:?}", row.line_no),
                }
            }
        }
        let expected = match row.cols[1] {
            "running" => ControlState::Running,
            "paused" => ControlState::Paused,
            "cancelled" => ControlState::Cancelled,
            other => panic!("{} 行目: 未知の状態 {other:?}", row.line_no),
        };
        let actual = control.state();
        assert_eq!(
            actual, expected,
            "{} 行目: 操作列={}\n  実装: {:?}\n  表  : {:?}",
            row.line_no, row.cols[0], actual, expected
        );
        checked += 1;
    }
    assert!(checked >= 1093, "照合したケースが少なすぎます: {checked}");
}

/// 総バイト数の欄（`-` は None）を読む
fn parse_opt_u64(row: &Row<'_>, col: usize) -> Option<u64> {
    if row.cols[col] == "-" {
        None
    } else {
        Some(parse_u64(row, col))
    }
}

/// 行番号つきで `u64` を読む
fn parse_u64(row: &Row<'_>, col: usize) -> u64 {
    row.cols[col].parse().unwrap_or_else(|e| {
        panic!(
            "{} 行目の {} 列目が整数ではありません: {:?} ({e})",
            row.line_no,
            col + 1,
            row.cols[col]
        )
    })
}

#[test]
fn overall_fraction_matches_lean_model() {
    // total, completed, skipped, failed, bytes, total_bytes, 分子, 分母
    let rows = read_tsv(OVERALL_FRACTION_TSV, 8, 8);
    let mut checked = 0usize;
    for row in &rows {
        let snapshot = OverallProgressSnapshot {
            total_files: parse_u64(row, 0) as usize,
            completed_files: parse_u64(row, 1) as usize,
            skipped_files: parse_u64(row, 2) as usize,
            failed_files: parse_u64(row, 3) as usize,
            bytes_received: parse_u64(row, 4),
            total_bytes: parse_opt_u64(row, 5),
        };
        let numerator = parse_u64(row, 6);
        let denominator = parse_u64(row, 7);
        assert!(denominator > 0, "{} 行目: 分母が 0 です", row.line_no);
        // 表の (分子, 分母) を f64 で割って f32 にしたものと、ビット単位で等しいこと
        let expected = (numerator as f64 / denominator as f64) as f32;
        let actual = snapshot.fraction();
        assert_eq!(
            actual.to_bits(),
            expected.to_bits(),
            "{} 行目: {:?}\n  実装: {actual} ({:#010x})\n  表  : {expected} ({:#010x}) = {numerator}/{denominator}",
            row.line_no,
            snapshot,
            actual.to_bits(),
            expected.to_bits()
        );
        checked += 1;
    }
    assert!(checked >= 3000, "照合したケースが少なすぎます: {checked}");
}

// ---------------------------------------------------------------------------
// F. ファイル名とパス（`sanitize_filename` / `generate_unique_file_paths`）
// ---------------------------------------------------------------------------

/// F-1. `sanitize_filename` の表
const SANITIZE_FILENAME_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/formal/vectors/sanitize_filename.tsv"
));

/// F-2. `generate_unique_file_paths` の表
const UNIQUE_FILE_PATHS_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/formal/vectors/unique_file_paths.tsv"
));

/// 「コードポイントの 16 進をスペース区切り」で書かれた文字列（空文字列は `-`）を読む
///
/// 事後条件: 不正な 16 進・コードポイントならパニックする（表の誤りを素通りさせない）
fn decode_hex_str(row: &Row<'_>, text: &str) -> String {
    if text == "-" {
        return String::new();
    }
    text.split(' ')
        .map(|h| {
            let n = u32::from_str_radix(h, 16)
                .unwrap_or_else(|e| panic!("{} 行目: 16 進が不正です: {h:?} ({e})", row.line_no));
            char::from_u32(n)
                .unwrap_or_else(|| panic!("{} 行目: コードポイントが不正です: {h:?}", row.line_no))
        })
        .collect()
}

/// 文字列を `decode_hex_str` の形に書く（失敗時の表示用）
fn encode_hex_str(s: &str) -> String {
    if s.is_empty() {
        return "-".to_string();
    }
    s.chars()
        .map(|c| format!("{:x}", c as u32))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn sanitize_filename_matches_lean_model() {
    // 入力, 期待する出力
    let rows = read_tsv(SANITIZE_FILENAME_TSV, 2, 2);
    let mut mismatches = Vec::new();
    for row in &rows {
        let input = decode_hex_str(row, row.cols[0]);
        let expected = decode_hex_str(row, row.cols[1]);
        let actual = zoom_video_mover_lib::sanitize_filename(&input);
        if actual != expected {
            mismatches.push(format!(
                "{} 行目: 入力 {:?}\n  実装: {:?} ({})\n  表  : {:?} ({})",
                row.line_no,
                input,
                actual,
                encode_hex_str(&actual),
                expected,
                encode_hex_str(&expected)
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} / {} 件が表と食い違います（先頭 20 件）:\n{}",
        mismatches.len(),
        rows.len(),
        mismatches
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        rows.len() >= 18200,
        "照合したケースが少なすぎます: {}",
        rows.len()
    );
}

/// 表の file_type の名前から `RecordingFileType` を得る
fn parse_file_type(row: &Row<'_>, name: &str) -> RecordingFileType {
    match name {
        "mp4" => RecordingFileType::MP4,
        "m4a" => RecordingFileType::M4A,
        "transcript" => RecordingFileType::Transcript,
        "chat" => RecordingFileType::Chat,
        "cc" => RecordingFileType::ClosedCaption,
        "timeline" => RecordingFileType::Timeline,
        "summary" => RecordingFileType::Summary,
        "unknown" => RecordingFileType::Unknown,
        other => panic!("{} 行目: 未知の file_type {other:?}", row.line_no),
    }
}

/// 表の 1 ファイル（`start_time|topic|file_id|file_type|file_extension|recording_type`）から、
/// 会議（start_time と topic）と録画ファイル（残りの欄）を組み立てる。他の欄は固定値
fn parse_unique_item(row: &Row<'_>, text: &str) -> (MeetingRecording, RecordingFile) {
    let f: Vec<&str> = text.split('|').collect();
    assert_eq!(
        f.len(),
        6,
        "{} 行目: ファイルの欄が 6 つではありません",
        row.line_no
    );
    let meeting = MeetingRecording {
        uuid: "test-uuid".to_string(),
        id: 1234567890,
        account_id: String::new(),
        host_id: "host".to_string(),
        topic: decode_hex_str(row, f[1]),
        meeting_type: 2,
        start_time: decode_hex_str(row, f[0]),
        timezone: "UTC".to_string(),
        duration: 3600,
        total_size: 0,
        recording_count: 0,
        recording_files: vec![],
    };
    let file = RecordingFile {
        id: decode_hex_str(row, f[2]),
        meeting_id: String::new(),
        recording_start: String::new(),
        recording_end: String::new(),
        file_type: parse_file_type(row, f[3]),
        file_extension: decode_hex_str(row, f[4]),
        file_size: 0,
        play_url: None,
        download_url: String::new(),
        status: String::new(),
        recording_type: decode_hex_str(row, f[5]),
    };
    (meeting, file)
}

#[test]
fn generate_unique_file_paths_matches_lean_model() {
    // ファイルのリスト, 期待するパスのリスト
    let rows = read_tsv(UNIQUE_FILE_PATHS_TSV, 2, 2);
    let mut mismatches = Vec::new();
    for row in &rows {
        let items: Vec<(MeetingRecording, RecordingFile)> = if row.cols[0] == "-" {
            Vec::new()
        } else {
            row.cols[0]
                .split(';')
                .map(|t| parse_unique_item(row, t))
                .collect()
        };
        let expected: Vec<String> = if row.cols[1] == "-" {
            Vec::new()
        } else {
            row.cols[1]
                .split(',')
                .map(|t| decode_hex_str(row, t))
                .collect()
        };
        let refs: Vec<(&MeetingRecording, &RecordingFile)> =
            items.iter().map(|(m, f)| (m, f)).collect();
        let actual = generate_unique_file_paths(&refs);
        if actual != expected {
            mismatches.push(format!(
                "{} 行目: {} 件\n  実装: {:?}\n  表  : {:?}",
                row.line_no,
                items.len(),
                actual,
                expected
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} / {} 件が表と食い違います（先頭 20 件）:\n{}",
        mismatches.len(),
        rows.len(),
        mismatches
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        rows.len() >= 1950,
        "照合したケースが少なすぎます: {}",
        rows.len()
    );
}

/// G. トークンと認証フローの有効性の表（`AuthToken::is_valid` / `remaining_seconds`、`AuthFlowState::is_valid`）
const AUTH_TIME_TSV: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/formal/vectors/auth_time.tsv"
));

/// Lean のモデル（`ZvmSpec.Auth.isValid` / `remainingSeconds` / `flowValid`）が計算した表との照合
///
/// 実装は現在時刻を自分で読む（`Utc::now()`）ので、表の時刻は「いま」からの差（ミリ秒）で与える。
/// 表の値は 2 種類ある。どちらも、時刻を作ってから判定が終わるまでが 400 ミリ秒未満なら、結果は表と一致する
/// （超えた回は捨ててやり直す）。
/// - 結果が変わる境目（0 と、1000 ミリ秒の倍数）から 500 ミリ秒離した値
/// - トークンの残り秒数が同じになる区間（1000 ミリ秒ごと。左端を含まず、右端を含む）の右端と、その 1 ミリ秒手前。
///   判定までに時間が経つと「有効期限 − 現在時刻」は減るだけなので、区間から出ない
///
/// 境目のすぐ上（1・1001 ミリ秒など）は、判定が 1 ミリ秒以内に終わらないと結果が変わるので、この方法では
/// 確かめられない（モデルの定理 `remaining_pos_iff` と、`tests/lean_findings.rs` の項目 4 の回帰テストで扱う）。
#[test]
fn auth_time_checks_match_lean_model() {
    use chrono::{Duration, Utc};

    let rows = read_tsv(AUTH_TIME_TSV, 5, 5);
    let (mut tokens, mut flows) = (0usize, 0usize);
    for row in &rows {
        let ms: i64 = row.cols[1].parse().unwrap_or_else(|e| {
            panic!(
                "{} 行目: ミリ秒が整数ではありません: {:?} ({e})",
                row.line_no, row.cols[1]
            )
        });
        let mut checked = false;
        for _ in 0..20 {
            let before = Utc::now();
            // 実装の結果を表と同じ書式（is_valid は 0/1、remaining_seconds は数。フローは -）にする
            let (valid, remaining) = match row.cols[0] {
                "token" => {
                    let token = AuthToken {
                        access_token: if row.cols[2] == "1" { "t" } else { "" }.to_string(),
                        token_type: "Bearer".to_string(),
                        expires_at: before + Duration::milliseconds(ms),
                        refresh_token: None,
                        scopes: Vec::new(),
                    };
                    (token.is_valid(), token.remaining_seconds().to_string())
                }
                "flow" => {
                    let flow = AuthFlowState {
                        state_id: "state".to_string(),
                        csrf_token: "csrf".to_string(),
                        pkce_verifier: oauth2::PkceCodeVerifier::new("v".repeat(43)),
                        created_at: before - Duration::milliseconds(ms),
                        auth_url: String::new(),
                    };
                    (flow.is_valid(), "-".to_string())
                }
                other => panic!("{} 行目: 種類が不正です: {other:?}", row.line_no),
            };
            if Utc::now() - before >= Duration::milliseconds(400) {
                // 判定に時間がかかりすぎた（境目をまたいだ可能性がある）ので、この回は使わない
                continue;
            }
            assert_eq!(
                [if valid { "1" } else { "0" }, remaining.as_str()],
                [row.cols[3], row.cols[4]],
                "{} 行目: {} ミリ秒={ms} トークン={}（左が実装、右が表。is_valid・remaining_seconds の順）",
                row.line_no,
                row.cols[0],
                row.cols[2]
            );
            checked = true;
            break;
        }
        assert!(
            checked,
            "{} 行目: 20 回試しても、判定が 400 ミリ秒以内に終わりませんでした",
            row.line_no
        );
        match row.cols[0] {
            "token" => tokens += 1,
            _ => flows += 1,
        }
    }
    assert!(tokens >= 30, "トークンのケースが少なすぎます: {tokens}");
    assert!(flows >= 10, "認証フローのケースが少なすぎます: {flows}");
}
