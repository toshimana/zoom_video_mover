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

#[cfg(test)]
mod tests {
    use super::*;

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
