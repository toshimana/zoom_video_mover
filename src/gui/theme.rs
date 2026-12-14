//! GUIのテーマ（カラーパレット・フォント・スタイル・共通フレーム）

use eframe::egui;
use egui::Color32;

// === Modern Color Palette ===
// Primary
pub(in crate::gui) const PRIMARY: Color32 = Color32::from_rgb(59, 130, 246); // Blue-500
pub(in crate::gui) const PRIMARY_HOVER: Color32 = Color32::from_rgb(37, 99, 235); // Blue-600

// Semantic
pub(in crate::gui) const SUCCESS_BG: Color32 = Color32::from_rgb(220, 252, 231); // Green-100
pub(in crate::gui) const SUCCESS_TEXT: Color32 = Color32::from_rgb(22, 101, 52); // Green-800
pub(in crate::gui) const WARNING_BG: Color32 = Color32::from_rgb(254, 243, 199); // Amber-100
pub(in crate::gui) const WARNING_TEXT: Color32 = Color32::from_rgb(146, 64, 14); // Amber-800
pub(in crate::gui) const ERROR: Color32 = Color32::from_rgb(239, 68, 68); // Red-500
pub(in crate::gui) const ERROR_BG: Color32 = Color32::from_rgb(254, 226, 226); // Red-100
pub(in crate::gui) const ERROR_TEXT: Color32 = Color32::from_rgb(153, 27, 27); // Red-800

// Button
pub(in crate::gui) const BTN_SAVE: Color32 = Color32::from_rgb(34, 197, 94); // Green
pub(in crate::gui) const BTN_LOAD: Color32 = Color32::from_rgb(59, 130, 246); // Blue
pub(in crate::gui) const BTN_PAUSE: Color32 = Color32::from_rgb(245, 158, 11); // Amber
pub(in crate::gui) const BTN_CANCEL: Color32 = Color32::from_rgb(239, 68, 68); // Red

// Neutral / Background
pub(in crate::gui) const BG_BASE: Color32 = Color32::from_rgb(241, 245, 249); // Slate-100
pub(in crate::gui) const BG_CARD: Color32 = Color32::from_rgb(255, 255, 255); // White
pub(in crate::gui) const BORDER_DEFAULT: Color32 = Color32::from_rgb(226, 232, 240); // Slate-200

// Text
pub(in crate::gui) const TEXT_PRIMARY: Color32 = Color32::from_rgb(15, 23, 42); // Slate-900
pub(in crate::gui) const TEXT_SECONDARY: Color32 = Color32::from_rgb(100, 116, 139); // Slate-500
pub(in crate::gui) const TEXT_ON_PRIMARY: Color32 = Color32::from_rgb(255, 255, 255); // White

// Progress
pub(in crate::gui) const PROGRESS_FILL: Color32 = Color32::from_rgb(59, 130, 246); // Blue
/// 進捗バーの未到達部分（トラック）。白いカード上でも見えるよう枠線と同じ Slate-200 を使う
pub(in crate::gui) const PROGRESS_TRACK: Color32 = BORDER_DEFAULT;

/// 入力欄（TextEdit）の内側の余白。すべての入力欄で `.margin(TEXT_EDIT_MARGIN)` を指定する
///
/// egui 0.38 の TextEdit は、指定がなければ余白を `spacing.button_padding` から取る
/// （ボタンと高さを揃えるため）。このアプリはボタンの余白を 20×10 に広げているので、
/// 指定しないと入力欄が 1 つにつき約 16px 高くなり、設定画面がウィンドウに収まらなくなる。
/// 値は egui 0.32 までの TextEdit の既定値。
pub(in crate::gui) const TEXT_EDIT_MARGIN: egui::Margin = egui::Margin::symmetric(4, 2);

/// 埋め込みの日本語フォントの名前
const JAPANESE_FONT: &str = "NotoSansJP";

/// アプリが使うフォント定義を作る
///
/// egui の既定フォント（欧文・絵文字）に、埋め込みの日本語フォント（NotoSansJP）を加える。
/// 既定フォントは Cargo.toml の `egui` の機能指定（`default_fonts`・`monochrome_emoji_fonts`）で組み込まれる。
///
/// # 事後条件
/// - プロポーショナル体は日本語フォントが先頭で、既定フォントと絵文字フォントが代替として続く
/// - 等幅体は既定の等幅フォントの次に日本語フォントが入る
///
/// # パニック
/// - 既定フォントが組み込まれていない場合（機能指定が外れている。テストで検出する）
fn font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        JAPANESE_FONT.to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/NotoSansJP-Regular.ttf"
        ))),
    );
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, JAPANESE_FONT.to_owned());
    fonts
        .families
        .get_mut(&egui::FontFamily::Monospace)
        .unwrap()
        .insert(1, JAPANESE_FONT.to_owned());
    fonts
}

/// GUI表示設定（フォント・テーマ・スタイル）
/// テストのスクリーンショット生成でも使用
///
/// 事前条件:
/// - ctx は有効なegui::Contextである
///
/// 事後条件:
/// - 日本語フォント（NotoSansJP）が設定される
/// - OS のテーマ設定（ライト／ダーク）によらず、ライトテーマが適用される
/// - フォントサイズ・スペーシング・色が読みやすく調整される
pub fn setup_gui_appearance(ctx: &egui::Context) {
    // 日本語フォント（NotoSansJP）を埋め込み設定
    ctx.set_fonts(font_definitions());

    // テーマとスタイルの設定。
    // egui はダーク用とライト用のスタイルを別々に持ち、OS のテーマ設定に合わせて切り替える。
    // この関数が呼ばれる時点（最初のフレームより前）では egui は OS のテーマを知らないので、
    // 両方に同じ設定を入れる。片方だけだと、OS がもう片方のテーマのときに egui の既定の見た目になる。
    ctx.all_styles_mut(|style| {
        // ライトテーマを明示的に設定（カラーパレット適用）
        style.visuals = egui::Visuals::light();

        // フォントサイズを大幅に拡大（日本語の可読性向上）
        for font_id in style.text_styles.values_mut() {
            font_id.size = (font_id.size * 1.5).max(20.0);
        }

        // 文字のアンチエイリアスを濃くする（alpha = coverage^0.55。egui 0.28 までの既定と同じ式）。
        // egui のライトモード既定値（0.32 は Linear、0.38 は Off。どちらも補正なし）では
        // 文字が細く薄くなり、色付きボタン上の白文字などが読みにくくなるため。
        // egui 0.38 への更新時に実機（glow）の描画で比べた結果、補正ありは更新前とほぼ同じ濃さで、
        // 補正なしは文字のインク量が 24〜38% 少なかった。
        style.visuals.text_options.color_transfer_function =
            egui::epaint::FontColorTransferFunction::Gamma(0.55);

        // スペーシングの改善
        style.spacing.item_spacing.x = 12.0;
        style.spacing.item_spacing.y = 10.0;
        style.spacing.button_padding.x = 20.0;
        style.spacing.button_padding.y = 10.0;

        let rounding = egui::CornerRadius::same(8);

        // noninteractive
        style.visuals.widgets.noninteractive.bg_fill = BG_CARD;
        style.visuals.widgets.noninteractive.corner_radius = rounding;
        style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);

        // inactive
        style.visuals.widgets.inactive.bg_fill = Color32::from_gray(245);
        style.visuals.widgets.inactive.weak_bg_fill = Color32::from_gray(240);
        style.visuals.widgets.inactive.corner_radius = rounding;
        style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
        style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER_DEFAULT);

        // hovered
        style.visuals.widgets.hovered.bg_fill = Color32::from_gray(230);
        style.visuals.widgets.hovered.weak_bg_fill = Color32::from_gray(225);
        style.visuals.widgets.hovered.corner_radius = rounding;
        style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);

        // active
        style.visuals.widgets.active.bg_fill = PRIMARY;
        style.visuals.widgets.active.weak_bg_fill = PRIMARY_HOVER;
        style.visuals.widgets.active.corner_radius = rounding;
        style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, TEXT_ON_PRIMARY);

        // パネル・ウィンドウ背景
        style.visuals.panel_fill = BG_BASE;
        style.visuals.window_fill = BG_CARD;
        style.visuals.window_shadow = egui::Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(20),
        };

        // 選択色
        style.visuals.selection.bg_fill = PRIMARY.gamma_multiply(0.3);
    });
}

/// カード型フレーム（各セクションの囲み用）
///
/// # 不変条件
/// - 純粋関数
pub(in crate::gui) fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_CARD)
        .corner_radius(egui::CornerRadius::same(12))
        .shadow(egui::Shadow {
            offset: [0, 2],
            blur: 8,
            spread: 0,
            color: Color32::from_black_alpha(15),
        })
        .stroke(egui::Stroke::new(1.0, BORDER_DEFAULT))
        .inner_margin(egui::Margin::same(20))
        .outer_margin(egui::Margin::symmetric(0, 6))
}

/// エラー表示用カードフレーム
///
/// # 不変条件
/// - 純粋関数
pub(in crate::gui) fn error_card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(ERROR_BG)
        .corner_radius(egui::CornerRadius::same(12))
        .stroke(egui::Stroke::new(2.0, ERROR))
        .inner_margin(egui::Margin::same(20))
        .outer_margin(egui::Margin::symmetric(0, 6))
}

/// テーマ付きの進捗バーを追加する
///
/// egui の ProgressBar（0.38 で確認）はトラックを `extreme_bg_color`（ライトテーマでは白）で塗るため、
/// 白いカード上では 0% のバーが見えない。トラック色だけを PROGRESS_TRACK に差し替えて描画する。
///
/// # 副作用
/// - ui に進捗バーを1つ追加する（ui 自体のスタイルは変更しない）
///
/// # 事後条件
/// - 塗り色 PROGRESS_FILL・角丸6・高さ12で描画され、そのレスポンスを返す
/// - 高さ12ではバーの中の文字が切れるので、百分率などはバーに入れず見出しの文字に入れること
pub(in crate::gui) fn add_progress_bar(
    ui: &mut egui::Ui,
    bar: egui::ProgressBar,
) -> egui::Response {
    ui.scope(|ui| {
        ui.visuals_mut().extreme_bg_color = PROGRESS_TRACK;
        ui.add(
            bar.fill(PROGRESS_FILL)
                .corner_radius(egui::CornerRadius::same(6))
                .desired_height(12.0),
        )
    })
    .inner
}

/// 既定値つきの1行の入力欄を追加する（入力中は空にでき、欄を離れると既定値に戻る）
///
/// 欄が空（空白だけを含む）で、かつ欄がフォーカスを持っていなければ、欄を描画する前に
/// `default()` を入れる。入力中（フォーカスあり）は空のままにできる。
/// 欄を離れると、次に描画されるフレームで既定値に戻る。フォーカスが外れる時点は操作によって違うが
/// （クリック・Enter・Tab は欄の追加の中、Shift+Tab は次のフレームの先頭、Escape はフレームの先頭）、
/// どの場合も次のフレームの描画の前までに外れている。
///
/// **値を使う処理は、欄が空のまま呼ばれることがある**（入力中のまま AccessKit でボタンが押された場合、
/// 欄が描画されない画面に移った場合）。値を使う側で、使う時点で空なら既定値を使うこと
/// （`fetch_recordings`、`effective_output_dir`）。
///
/// Id は `id_salt` から作る（描画の順番から自動で決まる Id は、Ui の階層が変わると変わり、
/// 入力中のフォーカスが外れるため）。
///
/// # 副作用
/// - ui に入力欄を1つ追加する
/// - 上の条件のとき、描画の前に `*text` に `default()` を入れる
///
/// # 事後条件
/// - この呼び出しの開始時に欄がフォーカスを持っていなければ、欄には空でない値が描画される
///   （`default()` が空でない場合）
/// - 欄がフォーカスを持っている（入力中の）間は、`*text` は空（空白だけ）のままでもよい
/// - 戻り値の時点では `*text` が空のことがある（この呼び出しの中で欄を離れた場合。次の描画で既定値になる）
pub(in crate::gui) fn text_edit_with_default(
    ui: &mut egui::Ui,
    text: &mut String,
    id_salt: &str,
    desired_width: f32,
    default: impl Fn() -> String,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    if text.trim().is_empty() && !ui.memory(|m| m.has_focus(id)) {
        *text = default();
    }
    ui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .margin(TEXT_EDIT_MARGIN)
            .desired_width(desired_width),
    )
}

/// ボタン1個の高さ（ボタンの文字の行の高さ + 上下の余白）
///
/// # 不変条件
/// - ui を変更しない（スタイルから計算するだけ）
pub(in crate::gui) fn button_height(ui: &egui::Ui) -> f32 {
    ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y
}

/// 高さ `height` の横並びの行を追加し、その中に `add_contents` で要素を並べる
///
/// `ui.horizontal` の行は最初 `interact_size.y` の高さしかなく、高い要素が来るたびに伸びて
/// 後の要素だけがその中央にそろうため、右へ行くほど要素が下がる。高さを最初から決めておけば、
/// どの要素も同じ中心にそろう。横並びのレイアウトでは、`min_size` で広げたボタンの文字も中央に置かれる。
///
/// # 副作用
/// - ui に行を1つ追加する（実際に使った範囲だけを確保する）
///
/// # 事後条件
/// - 行の中の要素は縦方向の中央にそろう
fn fixed_row<R>(
    ui: &mut egui::Ui,
    height: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let size = egui::vec2(ui.available_width().max(0.0), height.max(0.0));
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        add_contents,
    )
    .inner
}

/// ボタンを含む横並びの行を追加する（行の高さはボタンの高さ）
///
/// 固定幅のボタン（`Button::min_size`）は、文字を中央に置くために1個だけでもこの行に入れる。
///
/// # 副作用
/// - ui に行を1つ追加する
pub(in crate::gui) fn button_row<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let height = button_height(ui);
    fixed_row(ui, height, add_contents)
}

/// 大きさ `size` の文字だけの横並びの行を追加する（行の高さはその文字の行の高さ）
///
/// # 副作用
/// - ui に行を1つ追加する
pub(in crate::gui) fn text_row<R>(
    ui: &mut egui::Ui,
    size: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let height = text_row_height(ui, size);
    fixed_row(ui, height, add_contents)
}

/// 大きさ `size` の文字の行の高さ（`text_row` の行の高さ。格子には丸めていない値）
///
/// # 不変条件
/// - ui の配置を変更しない（フォントから計算するだけ）
pub(in crate::gui) fn text_row_height(ui: &egui::Ui, size: f32) -> f32 {
    ui.fonts_mut(|f| f.row_height(&egui::FontId::proportional(size)))
}

/// 大きさ `size` の文字の、1 行の Label の高さ（行に入れずに置いた Label の高さ）
///
/// Label の高さは、文字を並べた結果（galley）の行の高さで、egui（epaint 0.38 の `galley_from_rows`）は
/// それをピクセルの境界に丸める。そのため `text_row_height`（丸める前の値）とは違うことがある
/// （大きさ 14、表示倍率 100% では 20.25 と 20.0）。ここでは空の文字を同じ方法で並べて高さを得る。
///
/// # 不変条件
/// - ui の配置を変更しない（フォントから計算するだけ）
pub(in crate::gui) fn label_row_height(ui: &egui::Ui, size: f32) -> f32 {
    ui.fonts_mut(|f| {
        f.layout_no_wrap(
            String::new(),
            egui::FontId::proportional(size),
            Color32::PLACEHOLDER,
        )
        .size()
        .y
    })
}

/// 画面全体の縦スクロール領域（内容が収まらないときだけスクロールする）
///
/// 高さは、残りの領域がどれだけ低くてもそれに合わせる。egui の ScrollArea は既定で 64 px より
/// 低くならず、残りがそれに満たないと下へはみ出して、下端に固定した行やステータスバーに重なるため、
/// 下限を 0 にしている（UI-026 で確認している）。
///
/// # 副作用
/// - ui の残りの領域いっぱいにスクロール領域を追加する
pub(in crate::gui) fn screen_scroll<R>(
    ui: &mut egui::Ui,
    id_salt: &str,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .min_scrolled_height(0.0)
        .show(ui, add_contents)
        .inner
}

/// 下端に固定する要素と、その上の残りの領域に置く要素を描画する
///
/// 下端に高さ `bottom_height` の場所を確保し、その上に `gap` の間隔を空け、残りの領域を上から下へ並ぶ
/// レイアウトで `rest` に渡す。その後で、確保した場所に `bottom` を下から上へ並ぶレイアウトで描画する
/// （最初に追加した要素が一番下になる）。同じフレームで残りの高さが決まるので、前のフレームの大きさには依存しない。
/// 2つの描画関数がどちらも状態を変更できるよう、状態は引数 `state` で渡す。
///
/// `rest` を先に描画するので、Tab キーのフォーカスは上の内容から下端の行へ移り、`rest` の中の操作
/// （チェックボックスのクリックなど）で変わった状態は、同じフレームの `bottom` に表示される。
///
/// # 副作用
/// - ui の残りの領域をすべて使う
///
/// # 事前条件
/// - `bottom_height` は `bottom` が描画する行の高さの合計（行と同じ式から計算した値。2 行以上を積むときは
///   行ごとに `round_ui()` した高さと、行の間の `item_spacing.y` を足す）。`bottom` が何も描画しないときは 0
/// - `bottom` の中の要素は高さが決まっているものにすること（`ui.horizontal` は下へはみ出す。
///   横並びには `button_row` / `text_row` を使う）
///
/// # 事後条件
/// - `bottom` の上端は、確保した場所の上端と同じ（デバッグビルドでは違えばパニックする）
pub(in crate::gui) fn pin_bottom<T: ?Sized>(
    ui: &mut egui::Ui,
    state: &mut T,
    bottom_height: f32,
    gap: f32,
    rest: impl FnOnce(&mut egui::Ui, &mut T),
    bottom: impl FnOnce(&mut egui::Ui, &mut T),
) {
    let bottom_up = egui::Layout::bottom_up(egui::Align::Min);
    ui.with_layout(bottom_up, |ui| {
        let full = ui.max_rect();
        // 下端の行の場所だけを先に確保する（描画は rest の後）。下から上へ並ぶレイアウトでは、
        // 高さ 0 の確保でも項目間の間隔の分だけ位置が動くので、行がないときは確保しない。
        // ただし、確保すると自動で振られる Id の番号が 1 つ進み、その後に作る rest の子 Ui の Id が変わる。
        // 行の有無で rest の中の Id が変わると、行が現れたフレームでフォーカスが外れるので、
        // 確保しないときも番号を同じだけ進める（位置は変わらない）
        let reserved = if bottom_height > 0.0 {
            Some(ui.allocate_space(egui::vec2(0.0, bottom_height)).1)
        } else {
            ui.skip_ahead_auto_ids(1);
            None
        };
        ui.add_space(gap);
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            rest(ui, state)
        });

        // 確保の前の ui と同じ領域・同じレイアウトの子 Ui に描画する（同じ位置になる）。
        // 場所は確保済みなので、ui では min_rect を広げるだけにする
        let mut bottom_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("pin_bottom")
                .max_rect(full)
                .layout(bottom_up),
        );
        bottom(&mut bottom_ui, state);
        let drawn = bottom_ui.min_rect();
        debug_assert_bottom_fits(reserved, drawn);
        ui.expand_to_include_rect(drawn);
    });
}

/// `pin_bottom` で、描画した下端の行が確保した場所と合っていることを確かめる（デバッグビルドのみ）
///
/// 高さではなく上端で比べる。横並びの行の中身が行より高いと egui は行を下へ広げるので、
/// とても狭いウィンドウでは `drawn` が下へ伸びることがあるが、上端は変わらない。
///
/// # 事前条件
/// - `reserved` は確保した場所（確保しなかったときは None）、`drawn` は `bottom` を描画した子 Ui の min_rect
///
/// # パニック
/// - デバッグビルドで、確保した場所の上端と描画した行の上端が 0.5 より離れているとき、
///   または確保しなかったのに `bottom` が高さのあるものを描画したとき
fn debug_assert_bottom_fits(reserved: Option<egui::Rect>, drawn: egui::Rect) {
    match reserved {
        Some(reserved) => debug_assert!(
            (drawn.min.y - reserved.min.y).abs() <= 0.5,
            "下端の行の上端 {} が、確保した場所の上端 {} と合っていない（bottom_height の計算が行と違う）",
            drawn.min.y,
            reserved.min.y
        ),
        None => debug_assert!(
            drawn.height() <= 0.5,
            "bottom_height が 0 なのに、下端の行が描画された: {drawn:?}"
        ),
    }
}

/// 一覧の下に残す余裕（ポイント）
///
/// 画面のスクロール領域（egui の ScrollArea）は、中身に渡す領域をピクセルの境界に丸める。
/// 表示倍率が整数でない画面（150% など）では、この丸めで中身の領域が最大で半ピクセル大きくなる。
/// 一覧が残りの高さをちょうど使い切ると、その分だけ内容がはみ出し、画面全体がわずかに
/// スクロールできる状態になる（UI-022 で確認している）。半ピクセルは1ポイントを超えない。
const LIST_FIT_SLACK: f32 = 1.0;

/// 一覧（スクロール領域）の高さ: 残りの高さから `LIST_FIT_SLACK` を引いた値。ただし `min_height` を下回らない
///
/// `available_height` は一覧を置く位置での `ui.available_height()`。画面のスクロール領域の中では
/// 「見えている範囲の高さ − 一覧より上にあるもの」になり、カードの中ではカードの下の余白も
/// すでに除かれている（`Frame::show` は余白を引いた領域を中身に渡す）ので、ここでは引かない。
///
/// # 事後条件
/// - 戻り値 >= min_height（`available_height` が負・NaN でも）
///
/// # 不変条件
/// - 純粋関数
pub(in crate::gui) fn list_height(available_height: f32, min_height: f32) -> f32 {
    (available_height - LIST_FIT_SLACK).max(min_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 十分な高さがあれば、一覧は残りの高さ（余裕の分を除く）をすべて使うこと
    #[test]
    fn list_height_uses_remaining_height() {
        assert_eq!(list_height(178.0, 120.0), 178.0 - LIST_FIT_SLACK);
        assert_eq!(
            list_height(120.0 + LIST_FIT_SLACK, 120.0),
            120.0,
            "余裕を引いた値がちょうど下限になる境界"
        );
    }

    /// 残りが足りない・負・NaN のときは、下限の高さになること
    #[test]
    fn list_height_never_goes_below_minimum() {
        assert_eq!(list_height(120.0, 120.0), 120.0);
        assert_eq!(list_height(30.0, 120.0), 120.0);
        assert_eq!(list_height(-50.0, 64.0), 64.0);
        assert_eq!(list_height(f32::NAN, 64.0), 64.0);
    }

    /// OS のテーマ設定（ライト／ダーク／不明）によらず、アプリのテーマが適用されること
    ///
    /// egui はダーク用とライト用のスタイルを別々に持ち、OS のテーマに合わせて切り替える。
    /// `setup_gui_appearance` が呼ばれるのは egui が OS のテーマを知る前（最初のフレームより前）
    /// なので、片方だけに設定すると、OS がもう片方のテーマのときに egui の既定の見た目になる。
    #[test]
    fn appearance_is_applied_under_any_system_theme() {
        for system_theme in [None, Some(egui::Theme::Dark), Some(egui::Theme::Light)] {
            let ctx = egui::Context::default();
            setup_gui_appearance(&ctx);

            // 最初のフレームで、egui は OS のテーマを受け取る
            let raw_input = egui::RawInput {
                system_theme,
                ..Default::default()
            };
            let mut style = None;
            ctx.run_ui(raw_input, |ui| style = Some(ui.ctx().global_style()))
                .drop_without_applying_deltas();
            let style = style.expect("フレームが実行されていない");

            assert!(
                !style.visuals.dark_mode,
                "OS のテーマが {system_theme:?} のとき、ライトテーマになっていない"
            );
            assert_eq!(
                style.visuals.panel_fill, BG_BASE,
                "OS のテーマが {system_theme:?} のとき、配色が適用されていない"
            );
            assert_eq!(
                style.spacing.button_padding,
                egui::vec2(20.0, 10.0),
                "OS のテーマが {system_theme:?} のとき、余白が適用されていない"
            );
            assert_eq!(
                style.visuals.text_options.color_transfer_function,
                egui::epaint::FontColorTransferFunction::Gamma(0.55),
                "OS のテーマが {system_theme:?} のとき、文字の濃さの補正が適用されていない"
            );
        }
    }

    /// フォントの構成が Cargo.toml の機能指定どおりであること
    ///
    /// egui 0.37 以降、既定フォントと絵文字フォントは既定では組み込まれない
    /// （`default_fonts`・`monochrome_emoji_fonts`）。指定が外れると、欧文の代替や
    /// 録画名に含まれる絵文字が表示されなくなるが、画面のテストでは検出できないため、ここで固定する。
    #[test]
    fn font_definitions_embed_japanese_default_and_emoji_fonts() {
        let fonts = font_definitions();
        let proportional = &fonts.families[&egui::FontFamily::Proportional];

        assert_eq!(
            proportional.first().map(String::as_str),
            Some(JAPANESE_FONT),
            "日本語フォントがプロポーショナル体の先頭にない"
        );
        for name in ["Ubuntu-Light", "NotoEmoji-Regular", "emoji-icon-font"] {
            assert!(
                fonts.font_data.contains_key(name),
                "{name} が組み込まれていない"
            );
            assert!(
                proportional.iter().any(|font| font == name),
                "{name} がプロポーショナル体の代替に入っていない"
            );
        }
    }
}
