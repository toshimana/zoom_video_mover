//! Lean の形式モデルとの照合テスト
//!
//! # テスト戦略
//! - `formal/` の Lean モデルで計算した「入力 → 期待する出力」の表（TSV）をリポジトリに置く
//! - 表は `include_str!` でコンパイル時に埋め込むので、`cargo test` に Lean は不要
//! - 実装が表と同じ出力を返すことを、1 行ずつ確かめる
//! - 表の再生成は `cd formal && lake exe vectors`（手で編集しない）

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
