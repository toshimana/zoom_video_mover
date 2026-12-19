//! レイアウトのテスト（UI-010〜UI-027、UI-036）と、実際のクリックやキー入力で確かめる動作のテスト（UI-028〜UI-031、UI-035、UI-037、UI-038）
//!
//! ウィンドウの初期サイズ（`default_window_rect()`）で各画面を描画し、accesskit のツリーから
//! 実際のウィジェットの矩形を測って、操作に必要な要素がウィンドウに収まっていることを検証する。
//! UI-016・UI-021・UI-026 は、それより小さい・大きいウィンドウでも確かめる。UI-022・UI-023 は、表示倍率を変えて確かめる。
//! UI-024・UI-025 は、長い文字（エラーのメッセージ、会議名）で確かめる。UI-027 は、フォーカスが保たれることを確かめる。
//! UI-028 は、「ブラウザで開く」の結果がステータスバーとログにどう出るかを確かめる。
//! UI-029〜UI-031 は、既定値つきの入力欄（From / To / Output Directory）が入力中は空にでき、
//! 欄を離れると既定値に戻ることを確かめる。
//! UI-032〜UI-034 は、下端に固定した行が、その上の内容の後に描画されること（Tab キーの順番、
//! 同じフレームでの表示の更新）と、進捗画面の固定した行が長いメッセージでも 1 行のままであることを確かめる。
//! UI-035 は、検索結果が届いても `検索実行` ボタンがフォーカスを保つことを、UI-036 は、画面のスクロール領域と
//! 下端に固定した行との間隔を確かめる。
//! UI-037・UI-038 は、エラー画面の `ログ出力` ボタンが、まだない出力先のフォルダを作ってログを書くことと、
//! 出力に失敗してもエラー画面が変わらないことを確かめる（実際にファイルを書くが、一時フォルダの下だけ）。
//! UI-039 は、診断用の自己スクリーンショット（`self-screenshot` 機能）のプラグインを入れてもレイアウトが
//! 変わらないことを確かめる（この機能のときだけ）。
//! 「ウィンドウに収まる」とは `window.contains_rect(rect)` のこと。
//! ステータスバーの Label は文字がちょうど `Status:` のもの（進捗画面にある `Status: <メッセージ>` とは別）。

use super::fixtures::{
    all_tabs_app, auth_app, auth_app_with, config_app, error_app, error_app_with_message,
    fake_recordings, log_lines, long_auth_url, progress_app, progress_app_with_status,
    recordings_app, recordings_app_with, FIRST_MEETING_CHECKBOX,
};
use super::helpers::{mock_services, test_session, DateDefault};
use super::layout::{assert_above, assert_inside, Measured, Node, Probe, TOLERANCE};
use egui::accesskit::Role;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zoom_video_mover_lib::gui::{AppMessage, AppScreen, LogLevel, ZoomDownloaderApp};
use zoom_video_mover_lib::services::{
    DownloadOutcome, MockAuthService, MockDownloadService, Selection,
};

/// 状態ごとに回すフレーム数
///
/// レイアウトは最初のフレームから決まるが、スクロール位置（ログの末尾への追従）と
/// スクロールバーの表示・非表示のアニメーションは前のフレームに依存するので、数フレーム回して落ち着かせる。
const FRAMES: usize = 6;

/// 画面の状態を作る関数（fixtures の `*_app` など）
type MakeApp = fn() -> ZoomDownloaderApp;

/// 測定結果から、ある要素の矩形を取り出す関数
type FindRect = fn(&Measured) -> egui::Rect;

/// アプリを既定のウィンドウで描画し、測定器と結果を返す
fn measure(app: &mut ZoomDownloaderApp) -> (Probe, Measured) {
    let mut probe = Probe::new();
    let measured = probe.frames(app, FRAMES);
    (probe, measured)
}

/// 同じ行のウィジェットが、上端と高さをそろえて並んでいること
fn assert_same_top_and_height(row: &str, items: &[(&str, egui::Rect)]) {
    let (first_name, first) = items[0];
    for (name, rect) in &items[1..] {
        assert!(
            (rect.min.y - first.min.y).abs() <= TOLERANCE
                && (rect.height() - first.height()).abs() <= TOLERANCE,
            "{row}: {name} の上端・高さが {first_name} とそろっていない: \
             {first_name} = (top {}, height {})、{name} = (top {}, height {})",
            first.min.y,
            first.height(),
            rect.min.y,
            rect.height()
        );
    }
}

/// UI-010: 設定画面で、検証メッセージとステータスバーがウィンドウに収まり、重ならないこと
///
/// ステータスバーはウィンドウの下端に固定され、設定画面はその上の領域（収まらなければ縦にスクロールする）
/// に描画される。既定のウィンドウでは、検証メッセージがスクロールせずに見え、ステータスバーより上にあることを確認する
/// （画面全体がスクロールしないことは UI-020 で確認する）。
/// 検証メッセージはどの状態でも1行なので、高さは入力内容によらない。
#[test]
fn ui010_config_screen_fits_in_default_window() {
    let mut app = config_app();
    let (probe, m) = measure(&mut app);
    let window = probe.window();

    let message = m.label("Client ID is required");
    let status = m.status();
    assert_inside(window, message, "検証メッセージ");
    assert_inside(window, status, "Status ラベル");
    assert_above(message, "検証メッセージ", status, "Status ラベル");
}

/// UI-011: 認証待ちの画面で、`認証完了` ボタンが収まり、URL の長さで位置が変わらないこと
///
/// 認証コードを入れて押すのは `認証完了` なので、ウィンドウの外にあると認証を完了できない。
/// 認可 URL は 260 文字でも 600 文字でも、複数行の入力欄は同じ高さで表示されるはずなので、
/// ボタンの矩形は URL の長さによらず同じでなければならない。
/// 「コピー」「ブラウザで開く」と同じ行に並ぶ `URL を再生成` ボタンも、ウィンドウの中にあること。
#[test]
fn ui011_auth_complete_button_fits_and_is_stable() {
    let mut app = auth_app(super::fixtures::AUTH_URL);
    let (probe, m) = measure(&mut app);
    let window = probe.window();

    let button = m.button("認証完了");
    let status = m.status();
    assert_inside(window, m.button("URL を再生成"), "URL を再生成 ボタン");
    assert_inside(window, button, "認証完了 ボタン");
    assert_inside(window, status, "Status ラベル");
    assert_above(button, "認証完了 ボタン", status, "Status ラベル");

    let mut long_app = auth_app(&long_auth_url());
    let (_, long) = measure(&mut long_app);
    let long_button = long.button("認証完了");
    assert!(
        (long_button.min - button.min).abs().max_elem() <= TOLERANCE
            && (long_button.max - button.max).abs().max_elem() <= TOLERANCE,
        "URL が 600 文字のとき 認証完了 ボタンの位置が変わった: 260 文字 = {button:?}、600 文字 = {long_button:?}"
    );
}

/// UI-012: 録画リスト画面で、ダウンロードボタンと一覧が収まり、一覧が十分な高さを持つこと
///
/// 一覧はスクロール領域なので、画面の残りの高さに合わせて伸び縮みするはずである。
/// ボタン・`Selected:` 表示・ステータスバーがウィンドウの外に出ず、一覧の見える範囲が
/// 100 px 以上あり、ボタンに重ならないことを確認する。
/// 一覧の見える範囲は、先頭会議のチェックボックスを含む最小の ScrollBar の矩形で測る。
#[test]
fn ui012_recordings_screen_fits_in_default_window() {
    let mut app = recordings_app();
    let (probe, m) = measure(&mut app);
    let window = probe.window();

    let button = m.button("ダウンロード");
    let selected = m.label_starting_with("Selected:");
    let status = m.status();
    assert_inside(window, button, "ダウンロード ボタン");
    assert_inside(window, selected, "Selected 表示");
    assert_inside(window, status, "Status ラベル");
    assert_above(button, "ダウンロード ボタン", status, "Status ラベル");

    let first = m.rect(Role::CheckBox, FIRST_MEETING_CHECKBOX);
    let list = m.scroll_view_around(first.center().y);
    assert!(
        list.height() >= 100.0,
        "一覧の見える範囲が低すぎる: 高さ {}（100 以上のはず）、範囲 {list:?}",
        list.height()
    );
    assert_inside(window, list, "一覧の見える範囲");
    assert_above(list, "一覧の見える範囲", button, "ダウンロード ボタン");
}

/// UI-013: 進捗画面で、統計・ボタン・ステータスが収まり、ログが十分な高さを持つこと
///
/// ダウンロード中に操作する `一時停止` / `キャンセル` と、進行状況の統計・`Status: ...` が
/// ウィンドウの外に出ないこと、ログの見える範囲が 60 px 以上あり統計に重ならないことを確認する。
/// ログの見える範囲は、末尾付近の行（最後の行はステータスバーにも出るので、その1つ前）を
/// 含む最小の ScrollBar の矩形で測る。
#[test]
fn ui013_progress_screen_fits_in_default_window() {
    let mut app = progress_app();
    let (probe, m) = measure(&mut app);
    let window = probe.window();

    let stats = m.label_starting_with("Completed: 2 / Skipped: 0 / Failed: 0");
    let own_status = m.label_starting_with("Status: ");
    let status = m.status();
    let pause = m.button("一時停止");
    let cancel = m.button("キャンセル");
    assert_inside(window, stats, "統計 Label");
    assert_inside(window, own_status, "進捗画面の Status: ... Label");
    assert_inside(window, status, "Status ラベル");
    assert_inside(window, pause, "一時停止 ボタン");
    assert_inside(window, cancel, "キャンセル ボタン");

    let near_last_line = &log_lines()[12];
    let row = m.label(near_last_line);
    let log = m.scroll_view_around(row.center().y);
    assert!(
        log.height() >= 60.0,
        "ログの見える範囲が低すぎる: 高さ {}（60 以上のはず）、範囲 {log:?}",
        log.height()
    );
    assert_above(log, "ログの見える範囲", stats, "統計 Label");
}

/// UI-014: エラー画面で、3つのボタンとステータスバーが収まること
///
/// `リトライ` / `設定に戻る` / `ログ出力` はエラーから復帰する唯一の操作なので、
/// ウィンドウの外に出ると操作できない。
#[test]
fn ui014_error_screen_fits_in_default_window() {
    let mut app = error_app();
    let (probe, m) = measure(&mut app);
    let window = probe.window();

    let status = m.status();
    assert_inside(window, status, "Status ラベル");
    for name in ["リトライ", "設定に戻る", "ログ出力"] {
        let button = m.button(name);
        assert_inside(window, button, &format!("{name} ボタン"));
        assert_above(button, &format!("{name} ボタン"), status, "Status ラベル");
    }
}

/// UI-015: 進捗画面を見た後でも、録画一覧のスクロール位置が影響を受けないこと
///
/// 進捗画面のログと録画一覧が同じスクロール状態を共有していると、ログが末尾に張り付いた
/// スクロール位置が録画一覧にも持ち込まれ、先頭の会議が見えなくなる。
/// 同じ Context で進捗画面 → 録画リストと切り替えたときの先頭会議の位置が、
/// 録画リストだけを表示した新しい Context での位置と一致することを確認する。
#[test]
fn ui015_list_scroll_state_is_independent_of_progress_log() {
    let mut control_app = recordings_app();
    let (_, control) = measure(&mut control_app);
    let expected = control.rect(Role::CheckBox, FIRST_MEETING_CHECKBOX).min.y;

    let mut app = progress_app();
    let mut probe = Probe::new();
    probe.frames(&mut app, FRAMES);
    app.set_is_downloading(false);
    app.set_current_screen(AppScreen::Recordings);
    let m = probe.frames(&mut app, FRAMES);
    let actual = m.rect(Role::CheckBox, FIRST_MEETING_CHECKBOX).min.y;

    assert!(
        (actual - expected).abs() <= TOLERANCE,
        "進捗画面の後で録画一覧の先頭会議の位置が変わった: 進捗画面の後 {actual}、録画リストのみ {expected}"
    );
}

/// UI-016: 高さ 500 の小さいウィンドウでも、操作に必要な要素が見えること
///
/// 画面が狭くなっても、各画面のステータスバーと主要な操作がウィンドウの外に出ないこと
/// （縮められない部分は内容をスクロールして届くこと）を確認する。認証待ちの画面は
/// 画面中央にポインタを置いてホイールで下へスクロールし、`認証完了` が届くかを見る。
/// 全画面を調べてから、はみ出しをまとめて報告する。
#[test]
fn ui016_small_window_keeps_essentials_reachable() {
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 500.0));
    let mut failures: Vec<String> = Vec::new();
    fn check_in(
        window: egui::Rect,
        failures: &mut Vec<String>,
        screen: &str,
        name: &str,
        rect: egui::Rect,
    ) {
        if !window.contains_rect(rect) {
            failures.push(format!("{screen}: {name} がはみ出し {rect:?}"));
        }
    }
    macro_rules! check {
        ($screen:expr, $name:expr, $rect:expr $(,)?) => {
            check_in(window, &mut failures, $screen, $name, $rect)
        };
    }

    // 設定
    {
        let mut app = config_app();
        let m = Probe::with_window(window).frames(&mut app, FRAMES);
        check!("設定", "Status", m.status());
    }
    // 認証待ち（スクロールで届くこと）
    {
        let mut app = auth_app(super::fixtures::AUTH_URL);
        let mut probe = Probe::with_window(window);
        let m = probe.frames(&mut app, FRAMES);
        check!("認証", "Status", m.status());
        let m = probe.scroll_down(&mut app, window.center(), 20);
        let button = m.button("認証完了");
        let status = m.status();
        check!("認証(スクロール後)", "認証完了", button);
        if button.max.y > status.min.y {
            failures.push(format!(
                "認証(スクロール後): 認証完了 の下端 {} が Status の上端 {} より下",
                button.max.y, status.min.y
            ));
        }
    }
    // 録画リスト
    {
        let mut app = recordings_app();
        let m = Probe::with_window(window).frames(&mut app, FRAMES);
        check!("録画リスト", "Status", m.status());
        check!("録画リスト", "ダウンロード", m.button("ダウンロード"));
        check!(
            "録画リスト",
            "Selected:",
            m.label_starting_with("Selected:"),
        );
    }
    // 進捗
    {
        let mut app = progress_app();
        let m = Probe::with_window(window).frames(&mut app, FRAMES);
        check!("進捗", "Status", m.status());
        check!(
            "進捗",
            "統計",
            m.label_starting_with("Completed: 2 / Skipped: 0 / Failed: 0"),
        );
        check!("進捗", "Status: ...", m.label_starting_with("Status: "));
    }
    // エラー
    {
        let mut app = error_app();
        let m = Probe::with_window(window).frames(&mut app, FRAMES);
        check!("エラー", "Status", m.status());
        for name in ["リトライ", "設定に戻る", "ログ出力"] {
            check!("エラー", name, m.button(name));
        }
    }

    assert!(
        failures.is_empty(),
        "高さ 500 のウィンドウで届かない要素がある:\n  {}",
        failures.join("\n  ")
    );
}

/// UI-017: 同じ行に並ぶウィジェットの縦位置がそろっていること
///
/// (a) タブ、(b) 設定画面のボタン、(c) 進捗画面のボタン、(d) エラー画面のボタンは、
/// 上端と高さが同じであること。(e) 録画リストの検索行（From / 入力欄 / To / 入力欄 / 検索実行）は、
/// 縦方向の中心が同じ（許容 1.0 px）であること。
#[test]
fn ui017_row_widgets_are_aligned() {
    // (a) 4つのタブ
    let mut app = all_tabs_app();
    let (_, m) = measure(&mut app);
    let tabs: Vec<(&str, egui::Rect)> = ["設定", "認証", "録画リスト", "ダウンロード"]
        .into_iter()
        .map(|name| (name, m.button(name)))
        .collect();
    assert_same_top_and_height("(a) タブ", &tabs);

    // (b) 設定画面のボタン
    let m = measure(&mut config_app()).1;
    assert_same_top_and_height(
        "(b) 設定画面",
        &[
            ("設定を保存", m.button("設定を保存")),
            ("設定を読込", m.button("設定を読込")),
        ],
    );

    // (c) 進捗画面のボタン
    let m = measure(&mut progress_app()).1;
    assert_same_top_and_height(
        "(c) 進捗画面",
        &[
            ("一時停止", m.button("一時停止")),
            ("キャンセル", m.button("キャンセル")),
        ],
    );

    // (d) エラー画面のボタン
    let m = measure(&mut error_app()).1;
    assert_same_top_and_height(
        "(d) エラー画面",
        &[
            ("リトライ", m.button("リトライ")),
            ("設定に戻る", m.button("設定に戻る")),
            ("ログ出力", m.button("ログ出力")),
        ],
    );

    // (e) 録画リストの検索行
    let m = measure(&mut recordings_app()).1;
    let mut inputs: Vec<egui::Rect> = m.all(Role::TextInput).iter().map(|n| n.rect).collect();
    assert_eq!(inputs.len(), 2, "検索行の入力欄は From / To の2つのはず");
    inputs.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    let row = [
        ("From", m.label("From")),
        ("From 入力欄", inputs[0]),
        ("To", m.label("To")),
        ("To 入力欄", inputs[1]),
        ("検索実行", m.button("検索実行")),
    ];
    let base = row[0].1.center().y;
    for (name, rect) in &row[1..] {
        assert!(
            (rect.center().y - base).abs() <= 1.0,
            "(e) 検索行: {name} の縦中心 {} が From の縦中心 {base} とそろっていない",
            rect.center().y
        );
    }
}

/// UI-018(1): 認証待ちの画面で `認証完了` を押すと認証が完了すること
///
/// ボタンがウィンドウの外にあると押せないので、まず収まっていることを確認する
/// （失敗したときに本当の原因がわかるように）。そのうえで、ボタンの中心にポインタを動かして
/// 押して離し、5 秒以内にアプリが認証済みになることを確認する。
#[test]
fn ui018_auth_complete_button_is_clickable() {
    let mut auth = MockAuthService::new();
    auth.expect_exchange_code_for_token()
        .returning(|_, _, _| Ok(test_session("diag_token")));
    let mut services = mock_services();
    services.auth_service = Arc::new(auth);
    let mut app = auth_app_with(super::fixtures::AUTH_URL, services);

    let (mut probe, m) = measure(&mut app);
    let button = m.button("認証完了");
    assert_inside(probe.window(), button, "認証完了 ボタン");

    probe.click(&mut app, button.center());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !app.is_authenticated() && Instant::now() < deadline {
        probe.frames(&mut app, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        app.is_authenticated(),
        "認証完了 を押しても認証済みにならない"
    );
}

/// UI-018(2): 録画を選んで `ダウンロード` を押すと進捗画面に移ること
///
/// ボタンがウィンドウの外にあると押せないので、まず収まっていることを確認する。
/// ダウンロード処理のモックは、テストが画面を確認するまで終わらない
/// （終わると録画リストへ戻ってしまうため）。
#[test]
fn ui018_download_button_is_clickable() {
    let release = Arc::new(AtomicBool::new(false));
    let worker_release = Arc::clone(&release);
    let mut download = MockDownloadService::new();
    download
        .expect_download_files()
        .returning(move |_, _, _, _, _, _| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !worker_release.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(DownloadOutcome::Completed(vec![]))
        });
    let mut services = mock_services();
    services.download_service = Arc::new(download);
    let mut app = recordings_app_with(services);
    app.select_recording(Selection::Meeting {
        uuid: "diagUuid1==".to_string(),
    });
    app.set_output_dir("unused-by-mock");

    let (mut probe, m) = measure(&mut app);
    let button = m.button("ダウンロード");
    assert_inside(probe.window(), button, "ダウンロード ボタン");

    probe.click(&mut app, button.center());
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.current_screen() != &AppScreen::Progress && Instant::now() < deadline {
        probe.frames(&mut app, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    let screen = app.current_screen();
    release.store(true, Ordering::SeqCst);
    assert!(
        screen == &AppScreen::Progress,
        "ダウンロード を押しても進捗画面に移らない（現在: {screen:?}）"
    );
}

/// UI-019: 進捗の百分率が、進捗バーの中ではなく Label の文字として読めること
///
/// 進捗バーの高さが小さいと、バーの中に描いた百分率は読めない。全体が 50%、現在のファイルが
/// 37% のとき、`Overall Progress ...` の Label に `50%`、`Current: ...` の Label に `37%` が含まれることを確認する。
#[test]
fn ui019_percentages_are_in_labels() {
    let mut app = progress_app();
    let (_, m) = measure(&mut app);

    let overall = m.label_text_starting_with("Overall Progress");
    let current = m.label_text_starting_with("Current: ");
    assert!(
        overall.contains("50%"),
        "Overall Progress の Label に 50% がない: {overall:?}"
    );
    assert!(
        current.contains("37%"),
        "Current の Label に 37% がない: {current:?}"
    );
}

/// 画面全体のスクロールが要らないことを、ScrollBar のノードで確かめる
///
/// ScrollBar のノードは、そのスクロール領域の内容が収まらないとき（スクロールバーを表示しているとき）だけ
/// 出力され、縦範囲はその領域の見えている範囲になる。`allowed` は、スクロールしてよい領域
/// （一覧・ログ・認可 URL の欄）の中にある縦位置。ScrollBar はちょうど `allowed` の数だけあり、
/// それぞれがどれか1つの縦位置を含み、画面の見出し（画面全体のスクロール領域の先頭）を含まないこと。
fn assert_only_lists_scroll(screen: &str, m: &Measured, heading: egui::Rect, allowed: &[f32]) {
    let bars: Vec<egui::Rect> = m.all(Role::ScrollBar).iter().map(|n| n.rect).collect();
    assert_eq!(
        bars.len(),
        allowed.len(),
        "{screen}: スクロールバーの数が {} 個（{} 個のはず）: {bars:?}",
        bars.len(),
        allowed.len()
    );
    for bar in &bars {
        assert!(
            !(bar.min.y <= heading.center().y && heading.center().y <= bar.max.y),
            "{screen}: 画面全体がスクロールしている（見出し {heading:?} を含むスクロールバー {bar:?}）"
        );
        assert!(
            allowed.iter().any(|&y| bar.min.y <= y && y <= bar.max.y),
            "{screen}: 想定外のスクロールバー {bar:?}（一覧などの縦位置 {allowed:?} を含まない）"
        );
    }
}

/// UI-020: 既定のウィンドウでは、どの画面も画面全体をスクロールせずに表示できること
///
/// スクロールするのは一覧・ログ・認可 URL の欄だけで、画面全体のスクロール領域にはスクロールバーが出ない
/// （設定 0 本、認証は URL の欄の 1 本、録画リストは一覧の 1 本、進捗はログの 1 本、エラー 0 本）。
/// 内容がちょうど収まる画面では、1 px の端数のはみ出しでもスクロールバーが出るので、それも検出できる。
/// スクロールバーの表示はアニメーションするので、通常より多くフレームを回してから数える。
#[test]
fn ui020_screens_do_not_scroll_in_default_window() {
    const SETTLE_FRAMES: usize = FRAMES + 30;
    let measure_settled = |app: &mut ZoomDownloaderApp| Probe::new().frames(app, SETTLE_FRAMES);

    let m = measure_settled(&mut config_app());
    assert_only_lists_scroll("設定", &m, m.label("設定"), &[]);

    let m = measure_settled(&mut auth_app(super::fixtures::AUTH_URL));
    let url = m.all(Role::MultilineTextInput);
    assert_eq!(url.len(), 1, "認可 URL の欄は1つのはず");
    // 欄の上端ちょうどではなく少し内側の位置で判定する（端数の丸めで境界から外れないように）
    let inside_url_box = url[0].rect.min.y + 10.0;
    assert_only_lists_scroll("認証", &m, m.label("認証"), &[inside_url_box]);

    let m = measure_settled(&mut recordings_app());
    let first = m.rect(Role::CheckBox, FIRST_MEETING_CHECKBOX);
    assert_only_lists_scroll("録画リスト", &m, m.label("録画リスト"), &[first.center().y]);

    let m = measure_settled(&mut progress_app());
    let row = m.label(&log_lines()[12]);
    assert_only_lists_scroll("進捗", &m, m.label("ダウンロード進捗"), &[row.center().y]);

    let m = measure_settled(&mut error_app());
    assert_only_lists_scroll("エラー", &m, m.label("エラー"), &[]);
}

/// UI-021: とても小さいウィンドウでも大きいウィンドウでもパニックせず、大きいウィンドウでは一覧が伸びること
///
/// 5つの状態を、240×160 と 1600×1200 のウィンドウで数フレームずつ描画する
/// （egui はデバッグビルドで、負の大きさの確保などをパニックで知らせる）。
/// 1600×1200 では、録画一覧が伸びて全行（チェックボックス 9 個）がスクロールせずにウィンドウに収まり、
/// スクロールバーが1本もないことを確認する。
#[test]
fn ui021_tiny_and_large_windows() {
    let tiny = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(240.0, 160.0));
    let large = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1200.0));
    let states: [MakeApp; 5] = [
        config_app,
        || auth_app(super::fixtures::AUTH_URL),
        recordings_app,
        progress_app,
        error_app,
    ];
    for window in [tiny, large] {
        for make in states {
            let mut app = make();
            Probe::with_window(window).frames(&mut app, FRAMES);
        }
    }

    let mut app = recordings_app();
    let m = Probe::with_window(large).frames(&mut app, FRAMES + 30);
    let checkboxes = m.all(Role::CheckBox);
    assert_eq!(
        checkboxes.len(),
        9,
        "録画一覧のチェックボックスは 3 会議 × 3 行のはず"
    );
    for checkbox in checkboxes {
        assert_inside(large, checkbox.rect, &format!("{:?}", checkbox.label));
    }
    let bars: Vec<egui::Rect> = m.all(Role::ScrollBar).iter().map(|n| n.rect).collect();
    assert!(
        bars.is_empty(),
        "1600×1200 で録画一覧または画面がスクロールしている: {bars:?}"
    );
}

/// UI-022: 表示倍率が整数でない画面でも、既定の大きさの付近で画面全体がスクロールしないこと
///
/// egui の ScrollArea は中身に渡す領域をピクセルの境界に丸める。一覧が残りの高さをちょうど使い切ると、
/// 表示倍率とウィンドウの高さの組み合わせによっては内容が半ピクセルはみ出し、画面全体にスクロールバーが出る
/// （150% では進捗画面、225% では録画リスト画面で実際に起きた。theme.rs の LIST_FIT_SLACK を 0 にすると失敗する）。
/// 一覧が残りの高さを使う2つの画面を、倍率 125%・150%・175%・225% で、既定の高さから 1 ピクセルずつ
/// 9 通りに高さを変えて確かめる（丸めの出方は高さの端数で決まり、どの倍率でも 9 ピクセル以内で一巡する）。
#[test]
fn ui022_screens_do_not_scroll_at_fractional_scales() {
    let default = Probe::new().window();
    // 画面の見出し（画面全体のスクロール領域の先頭にある Label）と、その画面を作る関数
    let screens: [(&str, MakeApp); 2] = [
        ("録画リスト", recordings_app),
        ("ダウンロード進捗", progress_app),
    ];
    let mut failures: Vec<String> = Vec::new();
    for pixels_per_point in [1.25_f32, 1.5, 1.75, 2.25] {
        for extra_pixels in 0..9_u8 {
            let height = default.height() + f32::from(extra_pixels) / pixels_per_point;
            let window =
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(default.width(), height));
            for (heading, make) in screens {
                let mut app = make();
                let m = Probe::with_window(window)
                    .with_pixels_per_point(pixels_per_point)
                    .frames(&mut app, FRAMES);
                // 見出しを縦範囲に含むスクロールバーは、画面全体のもの（一覧やログのものは見出しを含まない）
                let screen_bars = m.scroll_bars_around(m.label(heading).center().y);
                if !screen_bars.is_empty() {
                    failures.push(format!(
                        "{heading}: 倍率 {pixels_per_point}、高さ {height}: {screen_bars:?}"
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "画面全体がスクロールしている組み合わせがある:\n  {}",
        failures.join("\n  ")
    );
}

/// UI-023: 認可 URL がちょうど 2 行のとき、URL の欄がスクロールしないこと（表示倍率を変えて確かめる）
///
/// URL の欄は 2 行分の高さで、URL が 3 行以上のときだけ欄の中でスクロールする。文字の行の高さは
/// ピクセルの境界に丸められるので、欄の高さを丸める前の値で決めると、表示倍率によっては（175% で実際に起きた）
/// 2 行の URL がわずかにはみ出してスクロールバーが出る。幅 1400 のウィンドウでは 260 文字の URL が
/// 2 行になるので、その状態でスクロールバーが 1 本もないことを確認する。
#[test]
fn ui023_url_box_fits_two_rows_at_any_scale() {
    let default = Probe::new().window();
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, default.height()));
    for pixels_per_point in [1.0_f32, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5] {
        let mut app = auth_app(super::fixtures::AUTH_URL);
        let m = Probe::with_window(window)
            .with_pixels_per_point(pixels_per_point)
            .frames(&mut app, FRAMES);

        // 前提: URL は 2 行。この幅では 1 行に収まらず、3 行なら入力欄が 2 行分より高くなる
        // （`Auth URL` の Label が、同じ文字の大きさの 1 行分の高さ）
        let url = m.all(Role::MultilineTextInput);
        assert_eq!(url.len(), 1, "認可 URL の欄は1つのはず");
        let rows = url[0].rect.height() / m.label("Auth URL").height();
        assert!(
            (1.5..2.5).contains(&rows),
            "倍率 {pixels_per_point}: 前提が崩れている（URL が 2 行でない: {rows} 行分の高さ）"
        );

        let bars: Vec<egui::Rect> = m.all(Role::ScrollBar).iter().map(|n| n.rect).collect();
        assert!(
            bars.is_empty(),
            "倍率 {pixels_per_point}: URL が 2 行なのにスクロールバーが出ている: {bars:?}"
        );
    }
}

/// UI-024: ステータスバーのメッセージが複数行でも長くても、ステータスバーが1行のままであること
///
/// エラーのメッセージ（API の応答の本文を含むことがある）は、`Error: <メッセージ>` としてステータスバーにも出る。
/// ステータスバーはウィンドウの下端に固定した1行なので、メッセージが複数行になったり右へ伸びたりすると、
/// ウィンドウの外にはみ出す。改行を含むメッセージと、1行に収まらない長さのメッセージで、
/// ステータスバーの2つの Label が、短いメッセージのときと同じ縦位置・高さでウィンドウに収まることを確認する。
/// 省略されたメッセージの全文は、ポインタを重ねるとツールチップで読めること（同じ文字の Label が
/// ステータスバーとツールチップの2つになること）も確認する。
#[test]
fn ui024_status_bar_stays_one_row() {
    let (probe, base) = measure(&mut error_app());
    let window = probe.window();
    let base_status = base.status();
    let base_message = base.label_starting_with("Error: ");

    let cases = [
        (
            "改行を含むメッセージ",
            "diag line 1\ndiag line 2\ndiag line 3".to_string(),
        ),
        ("1行に収まらないメッセージ", "diag long message ".repeat(30)),
    ];
    for (case, text) in cases {
        let mut app = error_app_with_message(&text);
        let (mut probe, m) = measure(&mut app);
        let status = m.status();
        let message = m.label_starting_with("Error: ");
        assert_inside(window, status, &format!("{case}: Status ラベル"));
        assert_inside(window, message, &format!("{case}: ステータスのメッセージ"));
        assert!(
            (status.min.y - base_status.min.y).abs() <= TOLERANCE,
            "{case}: Status ラベルの縦位置が変わった: {status:?}（短いメッセージでは {base_status:?}）"
        );
        assert!(
            (message.min.y - base_message.min.y).abs() <= TOLERANCE
                && (message.height() - base_message.height()).abs() <= TOLERANCE,
            "{case}: ステータスのメッセージが1行でない: {message:?}（短いメッセージでは {base_message:?}）"
        );
        for name in ["リトライ", "設定に戻る", "ログ出力"] {
            let button = m.button(name);
            assert_inside(window, button, &format!("{case}: {name} ボタン"));
            assert_above(
                button,
                &format!("{case}: {name} ボタン"),
                status,
                "Status ラベル",
            );
        }

        let full_text = format!("Error: {text}");
        assert_eq!(
            m.count(Role::Label, &full_text),
            1,
            "{case}: 前提: ポインタを重ねる前は、全文を持つ Label はステータスバーの1つだけ"
        );
        let hovered = probe.hover(&mut app, message.center(), 60);
        assert_eq!(
            hovered.count(Role::Label, &full_text),
            2,
            "{case}: ポインタを重ねても、全文のツールチップが出ない"
        );
    }
}

/// UI-025: 長い会議名が、一覧の幅で折り返されること
///
/// 会議名が一覧の幅より長いとき、折り返さずに右へ伸びると、一覧（とそのスクロールバー）が
/// カードとウィンドウの外まで広がる。全角 63 文字の会議名で、そのチェックボックスが複数行になり、
/// 右端がカードの内側（ヘッダー行の右端にある `全解除` ボタンの右端）を越えないこと、
/// 一覧のスクロールバーもカードの内側にあることを確認する。
#[test]
fn ui025_long_meeting_topic_wraps() {
    let topic = "長い会議名のテスト".repeat(7);
    let mut recordings = fake_recordings();
    recordings.meetings[0].topic = topic.clone();
    let mut app = recordings_app();
    app.set_recordings(Some(recordings));
    let (probe, m) = measure(&mut app);
    let window = probe.window();

    let long = m.rect(Role::CheckBox, &format!("Meeting - {topic}"));
    let short = m.rect(Role::CheckBox, "Meeting - Diag Meeting 2");
    let card_right = m.button("全解除").max.x;
    assert!(
        long.max.x <= card_right + TOLERANCE,
        "長い会議名がカードの外まで伸びている: 右端 {}（カードの内側の右端 {card_right}）、{long:?}",
        long.max.x
    );
    assert!(
        long.height() >= short.height() * 1.5,
        "長い会議名が折り返されていない: 高さ {}（1行の会議名は {}）",
        long.height(),
        short.height()
    );

    let list = m.scroll_view_around(long.center().y);
    assert!(
        list.max.x <= card_right + TOLERANCE,
        "一覧のスクロールバーがカードの外にある: {list:?}（カードの内側の右端 {card_right}）"
    );
    assert_inside(window, m.button("ダウンロード"), "ダウンロード ボタン");
}

/// UI-026: とても低いウィンドウでも、画面のスクロール領域が下端に固定した行に重ならないこと
///
/// 画面のスクロール領域には、残りの高さだけを使わせる。egui の ScrollArea は既定で 64 px より
/// 低くならないので、残りが 64 px に満たないと下へはみ出して、下端に固定した行に重なる。
/// 高さ 320 のウィンドウ（残りは約 33 px）で、画面全体のスクロールバー（見出しを縦範囲に含むもの）の
/// 下端が、固定した行の先頭の要素の上端より上にあることを確認する。
#[test]
fn ui026_screen_scroll_does_not_overlap_pinned_rows_in_low_window() {
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 320.0));
    // 画面の見出し、その画面を作る関数、下端に固定した行の先頭の要素
    let screens: [(&str, MakeApp, FindRect); 3] = [
        ("録画リスト", recordings_app, |m| {
            m.button("ダウンロード")
        }),
        ("ダウンロード進捗", progress_app, |m| {
            m.label_starting_with("Completed: 2 / Skipped: 0 / Failed: 0")
        }),
        ("エラー", error_app, |m| m.button("リトライ")),
    ];
    for (heading, make, find_pinned) in screens {
        let mut app = make();
        let m = Probe::with_window(window).frames(&mut app, FRAMES);

        let pinned = find_pinned(&m);
        assert_inside(window, pinned, &format!("{heading}: 下端に固定した行"));

        // 前提: この高さでは内容が収まらないので、画面全体のスクロールバーが出ている
        let screen_bars = m.scroll_bars_around(m.label(heading).min.y + 5.0);
        assert_eq!(
            screen_bars.len(),
            1,
            "{heading}: 画面全体のスクロールバーが1本のはず: {screen_bars:?}"
        );
        assert!(
            screen_bars[0].max.y <= pinned.min.y + TOLERANCE,
            "{heading}: 画面のスクロール領域が下端に固定した行に重なっている: \
             スクロール領域の下端 {}、固定した行の上端 {}",
            screen_bars[0].max.y,
            pinned.min.y
        );
    }
}

/// UI-027: 検索結果が初めて届いても、入力中の日付の欄がフォーカスを失わないこと
///
/// 録画リスト画面は、録画があるときだけ下端に `ダウンロード` の行を固定する。録画の有無で Ui の階層や
/// 自動で振られる Id が変わると、検索中に日付の欄を編集していた場合に、結果が届いた瞬間にフォーカス
/// （カーソル）が外れる。録画がない状態で From の欄をクリックしてフォーカスを入れ、録画を設定した後も
/// 同じ欄がフォーカスを持っていることを確認する。
#[test]
fn ui027_date_field_keeps_focus_when_results_arrive() {
    let mut app = recordings_app();
    app.set_recordings(None);
    let (mut probe, m) = measure(&mut app);
    let mut inputs: Vec<egui::Rect> = m.all(Role::TextInput).iter().map(|n| n.rect).collect();
    assert_eq!(inputs.len(), 2, "検索行の入力欄は From / To の2つのはず");
    inputs.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    let from = inputs[0];
    let is_from = |rect: egui::Rect| (rect.min - from.min).abs().max_elem() <= TOLERANCE;

    probe.click(&mut app, from.center());
    let m = probe.frames(&mut app, 1);
    let focused = m.focused().map(|n| (n.role, n.rect));
    assert!(
        focused.is_some_and(|(role, rect)| role == Role::TextInput && is_from(rect)),
        "前提: From の欄をクリックしてもフォーカスが入らない（フォーカス: {focused:?}、From の欄: {from:?}）"
    );

    app.set_recordings(Some(fake_recordings()));
    let m = probe.frames(&mut app, FRAMES);
    let focused = m.focused().map(|n| (n.role, n.rect));
    assert!(
        focused.is_some_and(|(role, rect)| role == Role::TextInput && is_from(rect)),
        "録画が届いた後、From の欄がフォーカスを失った（フォーカス: {focused:?}、From の欄: {from:?}）"
    );
}

/// UI-028: 「ブラウザで開く」が失敗したら、URL を手でコピーするよう案内し、エラーの文を出さないこと
///
/// 失敗のとき: ステータスは決まった案内文でエラー扱いになり、起動エラーの文
/// （起動コマンドと認可 URL を含みうる）は出ない。アプリのログに 1 件残る（URL は含まない）。
/// 成功のとき: ステータスもログも変わらない。
/// 失敗してから成功したとき: ステータスは URL 生成後の案内に戻り（エラーでなくなり）、ログは 1 件のまま。
#[test]
fn ui028_browser_open_failure_is_reported_without_the_error_text() {
    use super::fixtures::AUTH_URL;
    use zoom_video_mover_lib::services::MockBrowserLauncher;

    // 失敗
    let mut launcher = MockBrowserLauncher::new();
    launcher
        .expect_open_url()
        .times(1)
        .returning(|_| Err(format!("Launcher \"explorer.exe\" \"{AUTH_URL}\" failed").into()));
    let mut services = mock_services();
    services.browser_launcher = Box::new(launcher);
    let mut app = auth_app_with(AUTH_URL, services);
    let (mut probe, m) = measure(&mut app);
    probe.click(&mut app, m.button("ブラウザで開く").center());
    probe.frames(&mut app, 2);
    assert_eq!(
        app.status_message(),
        "Failed to open the browser. Copy the URL and open it manually."
    );
    assert!(app.status_is_error());
    assert!(!app.status_message().contains("diag.invalid"));
    let opened: Vec<_> = app
        .log_entries()
        .iter()
        .filter(|e| e.message == "Failed to open the browser")
        .collect();
    assert_eq!(opened.len(), 1, "{:?}", app.log_entries());
    assert_eq!(opened[0].level, LogLevel::Error);
    assert_eq!(opened[0].details, None);
    for e in app.log_entries() {
        assert!(!e.message.contains("diag.invalid"), "{e:?}");
        assert!(
            !e.details.as_deref().unwrap_or("").contains("diag.invalid"),
            "{e:?}"
        );
    }

    // 成功
    let mut launcher = MockBrowserLauncher::new();
    launcher.expect_open_url().times(1).returning(|_| Ok(()));
    let mut services = mock_services();
    services.browser_launcher = Box::new(launcher);
    let mut app = auth_app_with(AUTH_URL, services);
    let (mut probe, m) = measure(&mut app);
    // URL 生成後の案内とは別の文にしておく（成功のたびに案内へ戻す実装と区別するため）
    app.sender()
        .send(AppMessage::SearchProgress("diag other status".into()))
        .unwrap();
    app.process_messages_for_test();
    let before = app.status_message().to_string();
    assert_eq!(before, "diag other status");
    probe.click(&mut app, m.button("ブラウザで開く").center());
    probe.frames(&mut app, 2);
    assert_eq!(app.status_message(), before);
    assert!(!app.status_is_error());
    assert!(!app
        .log_entries()
        .iter()
        .any(|e| e.message == "Failed to open the browser"));
}

/// UI-028（続き）: 「ブラウザで開く」が失敗した後で成功したら、失敗の案内を URL 生成後の案内に戻すこと
#[test]
fn ui028_browser_open_success_after_failure_clears_the_failure_notice() {
    use super::fixtures::AUTH_URL;
    use zoom_video_mover_lib::services::MockBrowserLauncher;

    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let mut launcher = MockBrowserLauncher::new();
    launcher.expect_open_url().times(2).returning(move |_| {
        if counter.fetch_add(1, Ordering::SeqCst) == 0 {
            Err("launcher failed".into())
        } else {
            Ok(())
        }
    });
    let mut services = mock_services();
    services.browser_launcher = Box::new(launcher);
    let mut app = auth_app_with(AUTH_URL, services);
    let (mut probe, m) = measure(&mut app);
    let button = m.button("ブラウザで開く");

    probe.click(&mut app, button.center());
    probe.frames(&mut app, 2);
    assert_eq!(
        app.status_message(),
        "Failed to open the browser. Copy the URL and open it manually."
    );
    assert!(app.status_is_error());

    probe.click(&mut app, button.center());
    probe.frames(&mut app, 2);
    assert_eq!(
        app.status_message(),
        "Auth URL generated. Please complete authentication in browser."
    );
    assert!(!app.status_is_error());
    let failures = app
        .log_entries()
        .iter()
        .filter(|e| e.message == "Failed to open the browser")
        .count();
    assert_eq!(failures, 1);
}

/// Windows の Ctrl（egui では `ctrl` と `command` の両方が立つ）
fn ctrl() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    }
}

/// 入力欄 `field` をクリックして、中身を全部消す（クリック → Ctrl+A → Backspace）
fn clear_field(probe: &mut Probe, app: &mut ZoomDownloaderApp, field: egui::Rect) -> Measured {
    probe.click(app, field.center());
    probe.key(app, egui::Key::A, ctrl());
    probe.key(app, egui::Key::Backspace, egui::Modifiers::NONE)
}

/// 左上の位置が `rect` と同じ TextInput の文字（ちょうど1個でなければパニック）
fn input_value(m: &Measured, rect: egui::Rect) -> String {
    let hits: Vec<_> = m
        .all(Role::TextInput)
        .into_iter()
        .filter(|n| (n.rect.min - rect.min).abs().max_elem() <= TOLERANCE)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "位置 {rect:?} の入力欄がちょうど1個ではない: {hits:?}"
    );
    hits[0].value.clone().unwrap_or_default()
}

/// フォーカスが、左上の位置が `rect` と同じ TextInput にあるか
fn input_has_focus(m: &Measured, rect: egui::Rect) -> bool {
    m.focused().is_some_and(|n| {
        n.role == Role::TextInput && (n.rect.min - rect.min).abs().max_elem() <= TOLERANCE
    })
}

/// 録画リスト画面の From / To の欄の矩形（左から順）
fn date_fields(m: &Measured) -> (egui::Rect, egui::Rect) {
    let mut inputs: Vec<egui::Rect> = m.all(Role::TextInput).iter().map(|n| n.rect).collect();
    assert_eq!(inputs.len(), 2, "検索行の入力欄は From / To の2つのはず");
    inputs.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    (inputs[0], inputs[1])
}

/// UI-029: From / To の欄は、入力中は空にでき、欄を離れると既定値に戻ること
///
/// (a) クリックして全部消すと、フレームを回しても空のまま（フォーカスは欄にある）
/// (b) そのまま打った文字が値になる
/// (c) もう一度空にして別の場所をクリックすると、既定値に戻り、欄はフォーカスを持たない
/// (d) もう一度空にして Tab を押すと、次の 1 フレーム目で既定値になっている
/// (e) 最初の 1 フレーム目から既定値が入っている
/// (f) 空にして Enter を押すと、次の 1 フレーム目で既定値になっている
/// (g) 空にして Shift+Tab を押すと、2 フレーム目までに既定値になっている
///     （Shift+Tab は次のフレームの先頭でフォーカスが移る）
/// (h) 空にして Escape を押すと、次の 1 フレーム目で既定値になっている
/// (i) 空白だけを打つと入力中はそのまま、別の場所をクリックすると既定値に戻る
#[test]
fn ui029_date_fields_can_be_emptied_while_editing() {
    let before = chrono::Local::now().date_naive();

    // (e)
    let mut app = recordings_app();
    let mut probe = Probe::new();
    let first = probe.frames(&mut app, 1);
    let (from, to) = date_fields(&first);
    for (name, rect, default) in [
        ("From", from, DateDefault::MonthStart),
        ("To", to, DateDefault::Today),
    ] {
        let value = input_value(&first, rect);
        assert!(
            default.accepts(&value, before),
            "(e) {name}: 最初のフレームで既定値が入っていない: {value:?}"
        );
    }

    let m = probe.frames(&mut app, FRAMES);
    let (from, to) = date_fields(&m);
    let elsewhere = m.label("検索期間").center();

    for (name, rect, default) in [
        ("From", from, DateDefault::MonthStart),
        ("To", to, DateDefault::Today),
    ] {
        // (a)
        clear_field(&mut probe, &mut app, rect);
        let m = probe.frames(&mut app, 3);
        assert_eq!(
            input_value(&m, rect),
            "",
            "(a) {name}: 入力中に全部消した欄が空のままにならない"
        );
        assert!(
            input_has_focus(&m, rect),
            "(a) {name}: 欄がフォーカスを持っていない（フォーカス: {:?}）",
            m.focused()
        );

        // (b)
        probe.type_text(&mut app, "2026-01-15");
        let m = probe.frames(&mut app, 1);
        assert_eq!(
            input_value(&m, rect),
            "2026-01-15",
            "(b) {name}: 打った文字が値にならない"
        );

        // (c)
        clear_field(&mut probe, &mut app, rect);
        probe.click(&mut app, elsewhere);
        let m = probe.frames(&mut app, 1);
        let value = input_value(&m, rect);
        assert!(
            default.accepts(&value, before),
            "(c) {name}: 別の場所をクリックした後、既定値に戻らない: {value:?}"
        );
        assert!(
            !input_has_focus(&m, rect),
            "(c) {name}: 別の場所をクリックした後も欄がフォーカスを持っている"
        );

        // (d)
        clear_field(&mut probe, &mut app, rect);
        probe.key(&mut app, egui::Key::Tab, egui::Modifiers::NONE);
        let m = probe.frames(&mut app, 1);
        let value = input_value(&m, rect);
        assert!(
            default.accepts(&value, before),
            "(d) {name}: Tab を押した次のフレームで既定値になっていない: {value:?}"
        );

        // (f)
        clear_field(&mut probe, &mut app, rect);
        probe.key(&mut app, egui::Key::Enter, egui::Modifiers::NONE);
        let m = probe.frames(&mut app, 1);
        let value = input_value(&m, rect);
        assert!(
            default.accepts(&value, before),
            "(f) {name}: Enter を押した次のフレームで既定値になっていない: {value:?}"
        );

        // (g)
        clear_field(&mut probe, &mut app, rect);
        probe.key(&mut app, egui::Key::Tab, egui::Modifiers::SHIFT);
        let mut filled_at = None;
        let mut value = String::new();
        for frame in 1..=2 {
            let m = probe.frames(&mut app, 1);
            value = input_value(&m, rect);
            if default.accepts(&value, before) {
                filled_at = Some(frame);
                break;
            }
        }
        eprintln!("(g) {name}: Shift+Tab の後、{filled_at:?} フレーム目で既定値になった");
        assert!(
            filled_at.is_some(),
            "(g) {name}: Shift+Tab を押した後 2 フレーム以内に既定値にならない: {value:?}"
        );

        // (h)
        clear_field(&mut probe, &mut app, rect);
        probe.key(&mut app, egui::Key::Escape, egui::Modifiers::NONE);
        let m = probe.frames(&mut app, 1);
        let value = input_value(&m, rect);
        assert!(
            default.accepts(&value, before),
            "(h) {name}: Escape を押した次のフレームで既定値になっていない: {value:?}"
        );

        // (i)
        clear_field(&mut probe, &mut app, rect);
        probe.type_text(&mut app, "   ");
        let m = probe.frames(&mut app, 1);
        assert_eq!(
            input_value(&m, rect),
            "   ",
            "(i) {name}: 入力中の空白だけの値が保たれない"
        );
        assert!(
            input_has_focus(&m, rect),
            "(i) {name}: 空白を打った後、欄がフォーカスを持っていない"
        );
        probe.click(&mut app, elsewhere);
        let m = probe.frames(&mut app, 1);
        let value = input_value(&m, rect);
        assert!(
            default.accepts(&value, before),
            "(i) {name}: 空白だけの値が、欄を離れた後に既定値に戻らない: {value:?}"
        );

        // 次の欄の確認の前に、フォーカスを外して落ち着かせる
        probe.click(&mut app, elsewhere);
        probe.frames(&mut app, 2);
    }
}

/// UI-030: Output Directory の欄は、入力中は空にでき、欄を離れると既定値に戻ること
///
/// UI-029 の (a)(b)(c) と同じ。既定値は、最初に表示されていた値と同じであること。
/// ダウンロードやログ出力は実行しない（ファイルを書かない）。
#[test]
fn ui030_output_dir_can_be_emptied_while_editing() {
    let mut app = config_app();
    let (mut probe, m) = measure(&mut app);
    let mut inputs: Vec<egui::Rect> = m.all(Role::TextInput).iter().map(|n| n.rect).collect();
    // Client Secret の欄は PasswordInput なので、TextInput は Client ID と Output Directory の2つ
    assert_eq!(
        inputs.len(),
        2,
        "設定画面の TextInput は Client ID / Output Directory の2つのはず"
    );
    inputs.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    let field = inputs[1];
    let initial = input_value(&m, field);
    assert!(
        !initial.is_empty(),
        "前提: 出力先の既定値が表示されていない"
    );
    let elsewhere = m.label("Zoom API接続の設定を行います").center();

    // (a)
    clear_field(&mut probe, &mut app, field);
    let m = probe.frames(&mut app, 3);
    assert_eq!(
        input_value(&m, field),
        "",
        "(a) 入力中に全部消した欄が空のままにならない"
    );
    assert!(
        input_has_focus(&m, field),
        "(a) 欄がフォーカスを持っていない（フォーカス: {:?}）",
        m.focused()
    );

    // (b)
    probe.type_text(&mut app, "diag_out");
    let m = probe.frames(&mut app, 1);
    assert_eq!(
        input_value(&m, field),
        "diag_out",
        "(b) 打った文字が値にならない"
    );

    // (c)
    clear_field(&mut probe, &mut app, field);
    probe.click(&mut app, elsewhere);
    let m = probe.frames(&mut app, 1);
    assert_eq!(
        input_value(&m, field),
        initial,
        "(c) 別の場所をクリックした後、既定値に戻らない"
    );
    assert!(
        !input_has_focus(&m, field),
        "(c) 別の場所をクリックした後も欄がフォーカスを持っている"
    );
}

/// UI-031: From を空にしたまま「検索実行」をクリックすると、既定値の開始日で検索されること
///
/// クリックしたフレームでは欄はまだ空なので（欄に既定値が入るのは次の描画の前）、
/// 検索の側（`fetch_recordings`）が、使う時点で空の日付を既定値にする。
#[test]
fn ui031_search_with_emptied_from_uses_the_default() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::Mutex;
    use zoom_video_mover_lib::services::MockRecordingService;

    let before = chrono::Local::now().date_naive();
    let calls = Arc::new(AtomicUsize::new(0));
    let from_seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut recording = MockRecordingService::new();
    {
        let calls = Arc::clone(&calls);
        let from_seen = Arc::clone(&from_seen);
        recording
            .expect_get_recordings()
            .times(1)
            .returning(move |_, _, from, _, _| {
                calls.fetch_add(1, Ordering::SeqCst);
                from_seen.lock().unwrap().push(from.to_string());
                Ok(fake_recordings())
            });
    }
    let mut services = mock_services();
    services.recording_service = Arc::new(recording);
    let mut app = recordings_app_with(services);
    let (mut probe, m) = measure(&mut app);
    let (from, _) = date_fields(&m);
    let search = m.button("検索実行");

    clear_field(&mut probe, &mut app, from);
    probe.click(&mut app, search.center());

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.is_searching() || calls.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "検索が終わらない");
        std::thread::sleep(Duration::from_millis(5));
        probe.frames(&mut app, 1);
    }
    probe.frames(&mut app, 2);

    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "検索が 1 回だけ呼ばれていない"
    );
    let seen = from_seen.lock().unwrap().clone();
    assert!(
        DateDefault::MonthStart.accepts(&seen[0], before),
        "検索に渡された開始日が既定値（当月 1 日）でない: {seen:?}"
    );
}

/// フォーカスを外してから Tab キーを `presses` 回押し、押すたびにフォーカスを持っていたノードを返す
///
/// Tab キーのほかには、フォーカスを外すための Escape だけを送る（フォーカスのあるボタンを押さない）。
fn tab_focus_order(probe: &mut Probe, app: &mut ZoomDownloaderApp, presses: usize) -> Vec<Node> {
    probe.key(app, egui::Key::Escape, egui::Modifiers::NONE);
    let mut order = Vec::new();
    for _ in 0..presses {
        let m = probe.key(app, egui::Key::Tab, egui::Modifiers::NONE);
        if let Some(node) = m.focused() {
            order.push(node.clone());
        }
    }
    order
}

/// `order` の中で、`hit` に当てはまるノードが最初にフォーカスを持った順番（なければパニック）
fn first_focus(order: &[Node], name: &str, hit: impl Fn(&Node) -> bool) -> usize {
    order.iter().position(hit).unwrap_or_else(|| {
        panic!(
            "{name} に Tab キーでフォーカスが来ない。フォーカスの順番:\n{}",
            order
                .iter()
                .map(|n| format!("    {:?} label={:?} value={:?}", n.role, n.label, n.value))
                .collect::<Vec<_>>()
                .join("\n")
        )
    })
}

/// UI-032: Tab キーで、下端に固定した行のボタンへは、その上の内容の後にフォーカスが移ること
///
/// 画面の上から下へ読む順番と、Tab キーでフォーカスが移る順番を合わせる。下端に固定した行を
/// 先に描画すると、そのボタンが上の内容の入力欄より先にフォーカスを受け取る。
/// (1) 録画リスト画面で 1 件選択した状態（`ダウンロード` が押せる状態）で、`ダウンロード` にフォーカスが
///     来るのが、From の欄・To の欄・`検索実行`・一覧の最初のチェックボックスより後であること
/// (2) エラー画面（リトライあり）で、`リトライ` にフォーカスが来るのが、2 つのテキスト欄
///     （エラーメッセージ、詳細情報）より後であること
#[test]
fn ui032_tab_reaches_pinned_row_after_contents() {
    // (1)
    let mut app = recordings_app();
    let (mut probe, m) = measure(&mut app);
    let (from, to) = date_fields(&m);
    probe.click(
        &mut app,
        m.rect(Role::CheckBox, FIRST_MEETING_CHECKBOX).center(),
    );
    let m = probe.frames(&mut app, FRAMES);
    assert_eq!(
        m.label_text_starting_with("Selected:"),
        "Selected: 1 items",
        "前提: 1 件選択されていない"
    );
    let order = tab_focus_order(&mut probe, &mut app, 40);
    let input_at = |rect: egui::Rect| {
        move |n: &Node| n.role == Role::TextInput && (n.rect.min.x - rect.min.x).abs() <= TOLERANCE
    };
    let download = first_focus(&order, "ダウンロード", |n| {
        n.role == Role::Button && n.label.as_deref() == Some("ダウンロード")
    });
    let earlier = [
        (
            "From の欄",
            first_focus(&order, "From の欄", input_at(from)),
        ),
        ("To の欄", first_focus(&order, "To の欄", input_at(to))),
        (
            "検索実行",
            first_focus(&order, "検索実行", |n| {
                n.role == Role::Button && n.label.as_deref() == Some("検索実行")
            }),
        ),
        (
            "最初のチェックボックス",
            first_focus(&order, "最初のチェックボックス", |n| {
                n.role == Role::CheckBox && n.label.as_deref() == Some(FIRST_MEETING_CHECKBOX)
            }),
        ),
    ];
    for (name, index) in earlier {
        assert!(
            index < download,
            "録画リスト: ダウンロード（{download} 番目）が {name}（{index} 番目）より先にフォーカスを受け取る"
        );
    }

    // (2)
    let mut app = error_app();
    let (mut probe, m) = measure(&mut app);
    let mut fields: Vec<egui::Rect> = m
        .all(Role::MultilineTextInput)
        .iter()
        .map(|n| n.rect)
        .collect();
    assert_eq!(fields.len(), 2, "前提: エラー画面のテキスト欄は2つのはず");
    fields.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    let order = tab_focus_order(&mut probe, &mut app, 20);
    let retry = first_focus(&order, "リトライ", |n| {
        n.role == Role::Button && n.label.as_deref() == Some("リトライ")
    });
    for (name, field) in [
        ("エラーメッセージの欄", fields[0]),
        ("詳細情報の欄", fields[1]),
    ] {
        let index = first_focus(&order, name, |n| {
            n.role == Role::MultilineTextInput && (n.rect.min.y - field.min.y).abs() <= TOLERANCE
        });
        assert!(
            index < retry,
            "エラー画面: リトライ（{retry} 番目）が {name}（{index} 番目）より先にフォーカスを受け取る"
        );
    }
}

/// UI-033: 録画のチェックボックスをクリックしたフレームで、下端の行の選択数が新しい数になっていること
///
/// 下端に固定した行を先に描画すると、そのフレームのクリックで変わった選択数が、次のフレームまで表示されない。
#[test]
fn ui033_selected_count_updates_in_the_click_frame() {
    let mut app = recordings_app();
    let (mut probe, m) = measure(&mut app);
    assert_eq!(
        m.label_text_starting_with("Selected:"),
        "Selected: 0 items",
        "前提: クリック前は何も選択していない"
    );
    let clicked = probe.click(
        &mut app,
        m.rect(Role::CheckBox, FIRST_MEETING_CHECKBOX).center(),
    );
    assert_eq!(
        clicked.label_text_starting_with("Selected:"),
        "Selected: 1 items",
        "クリックした（ボタンを離した）フレームで、選択数が更新されていない"
    );
}

/// UI-034: 進捗画面の下端の 2 行が、Status のメッセージがとても長くても 1 行ずつのままであること
///
/// 既定のウィンドウで 3 行以上に折り返す長さのメッセージ（約 500 文字）で、統計の行と `Status: ...` の行が、
/// 短いメッセージのときと同じ位置・高さ（1 行）にあり、ログの見える範囲に重ならないことを確認する。
/// メッセージはダウンロードの補足のイベントとして届け、ステータスとログの末尾の行になる。
#[test]
fn ui034_progress_pinned_rows_stay_one_row() {
    let stats_text = "Completed: 2 / Skipped: 0 / Failed: 0";
    let (probe, base) = measure(&mut progress_app_with_status("diag short status"));
    let window = probe.window();
    let base_stats = base.label_starting_with(stats_text);
    let base_status = base.label_starting_with("Status: ");

    let long = "diag long status message ".repeat(20);
    let mut app = progress_app_with_status(&long);
    let (_, m) = measure(&mut app);
    let stats = m.label_starting_with(stats_text);
    let status = m.label_starting_with("Status: ");
    for (name, rect, base_rect) in [
        ("統計の行", stats, base_stats),
        ("Status の行", status, base_status),
    ] {
        assert_inside(window, rect, name);
        assert!(
            (rect.min.y - base_rect.min.y).abs() <= TOLERANCE
                && (rect.height() - base_rect.height()).abs() <= TOLERANCE,
            "長いメッセージのとき {name} の位置か高さが変わった: {rect:?}（短いメッセージでは {base_rect:?}）"
        );
    }
    assert!(
        (status.height() - stats.height()).abs() <= TOLERANCE,
        "Status の行が 1 行の高さでない: {status:?}（統計の行は {stats:?}）"
    );

    // ログの末尾は長いメッセージの行なので、その 1 つ前の行でログの見える範囲を測る
    let row = m.label(&log_lines()[13]);
    let log = m.scroll_view_around(row.center().y);
    assert_above(log, "ログの見える範囲", stats, "統計の行");
}

/// UI-035: 検索結果が初めて届いても、`検索実行` ボタンがフォーカスを失わないこと
///
/// 録画リスト画面は、録画があるときだけ下端に `ダウンロード` の行を固定する。行の有無で、`rest` の中の
/// 名前（`id_salt`）を付けていないウィジェットの Id が変わると、Tab キーでボタンにフォーカスを入れた状態で
/// 最初の検索結果が届いた瞬間に、フォーカスが外れる（日付の欄は `id_salt` があるので UI-027 では外れない）。
/// 録画がない状態で、Tab キーだけで `検索実行` にフォーカスを入れ（Enter と Space は送らない）、
/// 録画を設定した後も同じボタンがフォーカスを持っていることを確認する。
#[test]
fn ui035_search_button_keeps_focus_when_results_arrive() {
    let is_search = |n: &Node| n.role == Role::Button && n.label.as_deref() == Some("検索実行");
    let mut app = recordings_app();
    app.set_recordings(None);
    let (mut probe, _) = measure(&mut app);

    // Escape でフォーカスを外し、Tab キーを繰り返して `検索実行` に来たところで止める
    probe.key(&mut app, egui::Key::Escape, egui::Modifiers::NONE);
    let mut order = Vec::new();
    for _ in 0..20 {
        let m = probe.key(&mut app, egui::Key::Tab, egui::Modifiers::NONE);
        if let Some(node) = m.focused() {
            order.push(node.clone());
            if is_search(node) {
                break;
            }
        }
    }
    first_focus(&order, "検索実行", is_search);

    app.set_recordings(Some(fake_recordings()));
    let m = probe.frames(&mut app, FRAMES);
    let focused = m.focused();
    assert!(
        focused.is_some_and(is_search),
        "録画が届いた後、検索実行 ボタンがフォーカスを失った（フォーカスを持つノード: {:?}）",
        focused.map(|n| (n.role, n.label.clone(), n.rect))
    );
}

/// UI-036: 画面のスクロール領域と、その下に固定した行との間隔が決まった値であること
///
/// 画面全体のスクロールバー（見出しを縦範囲に含むもの）の下端から、固定した要素の上端までの間隔を、
/// 5 つの状態で固定する。間隔をなくしたり、行がないのに余分な場所を確保したりすると変わる。
/// 期待値は `theme.rs` の `item_spacing.y = 10.0`、各画面の `pin_bottom` の間隔、`status_bar_frame` から計算する。
/// - 録画リスト（録画あり）: `ダウンロード` ボタン。間隔 8 + 項目間の間隔 10 = 18
/// - ダウンロード進捗: `Completed: ...` の Label。間隔 6 + 項目間の間隔 10 = 16
/// - エラー: `リトライ` ボタン。18
/// - 設定、録画リスト（録画なし）: ステータスバーの Label。18 + ステータスバーの枠の余白と線 11
///   + 行の高さ 20.25 と Label の高さ 20 の差の半分 0.125 = 29.125（行がないときは場所を確保しない）
#[test]
fn ui036_gap_between_screen_scroll_and_pinned_rows() {
    fn no_results() -> ZoomDownloaderApp {
        let mut app = recordings_app();
        app.set_recordings(None);
        app
    }
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 320.0));
    // 画面の見出し、その画面を作る関数、固定した要素、期待する間隔、状態の名前
    let cases: [(&str, MakeApp, FindRect, f32, &str); 5] = [
        (
            "録画リスト",
            recordings_app,
            |m| m.button("ダウンロード"),
            18.0,
            "録画あり",
        ),
        (
            "ダウンロード進捗",
            progress_app,
            |m| m.label_starting_with("Completed: 2 / Skipped: 0 / Failed: 0"),
            16.0,
            "進捗",
        ),
        (
            "エラー",
            error_app,
            |m| m.button("リトライ"),
            18.0,
            "エラー",
        ),
        ("設定", config_app, |m| m.status(), 29.125, "設定"),
        ("録画リスト", no_results, |m| m.status(), 29.125, "録画なし"),
    ];
    for (heading, make, find_pinned, expected, name) in cases {
        let mut app = make();
        let m = Probe::with_window(window).frames(&mut app, FRAMES);
        let pinned = find_pinned(&m);
        let bars = m.scroll_bars_around(m.label(heading).min.y + 5.0);
        assert_eq!(
            bars.len(),
            1,
            "{name}: 画面全体のスクロールバーが1本のはず: {bars:?}"
        );
        let gap = pinned.min.y - bars[0].max.y;
        assert!(
            (gap - expected).abs() <= TOLERANCE,
            "{name}: スクロール領域の下端と固定した要素の上端の間隔が違う: {gap}（期待値 {expected}）"
        );
    }
}

/// UI-037/038 の画面を作り、出力先を一時フォルダの下に設定する
///
/// 空の出力先は利用者の実際のダウンロードフォルダに落ちるので、空でなく一時フォルダの下であることを確かめてから設定する。
fn log_export_app(temp: &std::path::Path, folder: &std::path::Path) -> ZoomDownloaderApp {
    let dir = folder.to_str().unwrap();
    assert!(!dir.trim().is_empty() && dir.starts_with(temp.to_str().unwrap()));
    let mut app = error_app();
    app.set_output_dir(dir);
    app
}

/// `ログ出力` ボタンの中心をポインタでクリックし、さらに 2 フレーム回して最後のフレームを返す
fn click_log_export(app: &mut ZoomDownloaderApp) -> Measured {
    let (mut probe, measured) = measure(app);
    let pos = measured.button("ログ出力").center();
    probe.click(app, pos);
    probe.frames(app, 2)
}

/// UI-037: エラー画面の `ログ出力` は、まだない出力先のフォルダを作ってログを書き、エラー画面はそのままであること
///
/// 出力先は最初のダウンロードで初めて作られるので、ダウンロード前のエラーでもログを出せなければならない。
#[test]
fn ui037_log_export_creates_the_output_folder() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("not_yet").join("created");
    let mut app = log_export_app(temp.path(), &folder);

    let m = click_log_export(&mut app);

    let files: Vec<_> = std::fs::read_dir(&folder)
        .expect("出力先のフォルダが作られていない")
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "ログファイルが1つのはず: {files:?}");
    let name = files[0].file_name().unwrap().to_string_lossy().to_string();
    assert!(
        name.starts_with("zoom_video_mover_log_") && name.ends_with(".txt"),
        "{name}"
    );
    let content = std::fs::read_to_string(&files[0]).unwrap();
    assert!(content.starts_with("=== Zoom Video Mover Log Export ==="));
    assert!(
        app.status_message()
            .starts_with("Log exported successfully: ")
            && app.status_message().contains(&folder.display().to_string()),
        "ステータス: {}",
        app.status_message()
    );
    assert!(!app.status_is_error());
    // ステータスバーに、その種類の色で描画されている
    assert_eq!(m.text_color(app.status_message()), app.status_color());
    assert_eq!(*app.current_screen(), AppScreen::Error);
    assert_eq!(app.error_message(), "diag error message");
    assert_eq!(
        app.error_kind(),
        zoom_video_mover_lib::gui::ErrorKind::Network
    );
    assert_eq!(
        app.error_retry(),
        Some(zoom_video_mover_lib::gui::RetryAction::Download)
    );
    assert_eq!(m.count(Role::Button, "リトライ"), 1);
}

/// UI-038: `ログ出力` が失敗しても、エラー画面（メッセージ・種類・リトライ・詳細）は変わらず、
/// 理由がステータスバーとログに出ること
///
/// 出力先の親が通常のファイルなので、フォルダを作れない。
#[test]
fn ui038_failed_log_export_keeps_the_error_screen() {
    let temp = tempfile::tempdir().unwrap();
    let blocker = temp.path().join("blocker.txt");
    std::fs::write(&blocker, "original").unwrap();
    let mut app = log_export_app(temp.path(), &blocker.join("sub"));
    // fixture が送った Error を先に反映させてから目印を入れる（反映で詳細が上書きされるため）
    app.process_messages_for_test();
    app.set_error_details("sentinel details".to_string());
    let logs_before = app.log_entries().len();

    let m = click_log_export(&mut app);

    assert!(
        app.status_message().starts_with("Failed to export log: "),
        "ステータス: {}",
        app.status_message()
    );
    assert!(app.status_is_error());
    // ステータスバーに、エラーの色で描画されている（エラー画面でも、利用者に見える）
    assert_eq!(m.text_color(app.status_message()), app.status_color());
    assert_eq!(*app.current_screen(), AppScreen::Error);
    assert_eq!(app.error_message(), "diag error message");
    assert_eq!(
        app.error_kind(),
        zoom_video_mover_lib::gui::ErrorKind::Network
    );
    assert_eq!(
        app.error_retry(),
        Some(zoom_video_mover_lib::gui::RetryAction::Download)
    );
    assert_eq!(app.error_details(), "sentinel details");
    assert_eq!(m.count(Role::Button, "リトライ"), 1);
    let logs = app.log_entries();
    assert_eq!(logs.len(), logs_before + 1);
    let last = logs.last().unwrap();
    assert_eq!(last.level, LogLevel::Error);
    assert!(last.message.starts_with("Failed to export log: "));
    assert_eq!(std::fs::read_to_string(&blocker).unwrap(), "original");
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
}

/// UI-039: 自己スクリーンショットのプラグインを入れても、設定画面のレイアウトは変わらないこと
///
/// プラグインは UI を足さない・変えない・測らない（撮るものを変えないため）。同じ画面を、プラグインあり・なしの
/// 2 つの Context で 8 フレーム（プラグインが保存を要求する 5 フレーム目より後まで）回し、最後のフレームの
/// ノードと描画した図形がすべて一致することを確かめる。プラグインが実際に動いたことは、保存の要求の数
/// （ありは 1、なしは 0）で確かめる。保存の要求は誰も完了させないので、ファイルは書かれない。
#[cfg(feature = "self-screenshot")]
#[test]
fn ui039_self_screenshot_plugin_does_not_change_the_layout() {
    let temp = tempfile::tempdir().unwrap();
    let mut plain_probe = Probe::new();
    let mut plugin_probe = Probe::new();
    zoom_video_mover_lib::self_screenshot::install(
        plugin_probe.ctx(),
        temp.path().join("shot.png"),
    );
    let mut plain_app = config_app();
    let mut plugin_app = config_app();

    let plain_frame = plain_probe.frames(&mut plain_app, 8);
    let plugin_frame = plugin_probe.frames(&mut plugin_app, 8);

    assert_eq!(
        plugin_probe.screenshots(),
        1,
        "プラグインが保存を要求していない"
    );
    assert_eq!(plain_probe.screenshots(), 0);
    assert!(!plain_frame.shapes().is_empty(), "図形がない");
    assert!(
        plain_frame.shapes() == plugin_frame.shapes(),
        "プラグインで描画が変わった（図形 {} 個と {} 個）",
        plain_frame.shapes().len(),
        plugin_frame.shapes().len()
    );
    let plain = plain_frame.sorted_nodes();
    let with_plugin = plugin_frame.sorted_nodes();
    assert!(!plain.is_empty(), "ノードがない");
    assert_eq!(plain.len(), with_plugin.len(), "ノードの数が違う");
    for (a, b) in plain.iter().zip(&with_plugin) {
        assert!(
            a.role == b.role
                && a.label == b.label
                && a.value == b.value
                && (a.rect.min - b.rect.min).abs().max_elem() <= TOLERANCE
                && (a.rect.max - b.rect.max).abs().max_elem() <= TOLERANCE,
            "プラグインでノードが変わった:\n  なし: {a:?}\n  あり: {b:?}"
        );
    }
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
}
