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

/// GUI表示設定（フォント・テーマ・スタイル）
/// テストのスクリーンショット生成でも使用
///
/// 事前条件:
/// - ctx は有効なegui::Contextである
///
/// 事後条件:
/// - 日本語フォント（NotoSansJP）が設定される
/// - ライトテーマが適用される
/// - フォントサイズ・スペーシング・色が読みやすく調整される
pub fn setup_gui_appearance(ctx: &egui::Context) {
    // 日本語フォント（NotoSansJP）を埋め込み設定
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "NotoSansJP".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/NotoSansJP-Regular.ttf"
        ))),
    );
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, "NotoSansJP".to_owned());
    fonts
        .families
        .get_mut(&egui::FontFamily::Monospace)
        .unwrap()
        .insert(1, "NotoSansJP".to_owned());
    ctx.set_fonts(fonts);

    // ライトテーマを明示的に設定（カラーパレット適用）
    ctx.set_visuals(egui::Visuals::light());

    // フォントとスタイルの設定
    ctx.style_mut(|style| {
        // フォントサイズを大幅に拡大（日本語の可読性向上）
        for font_id in style.text_styles.values_mut() {
            font_id.size = (font_id.size * 1.5).max(20.0);
        }

        // 文字のアンチエイリアス濃度を egui 0.28 と同じ（alpha = coverage^0.55）に保つ。
        // egui 0.32 のライトモード既定値（Linear）では文字が細く薄くなり、
        // 色付きボタン上の白文字などが読みにくくなるため。
        style.visuals.text_alpha_from_coverage = egui::epaint::AlphaFromCoverage::Gamma(0.55);

        // スペーシングの改善
        style.spacing.item_spacing.x = 12.0;
        style.spacing.item_spacing.y = 10.0;
        style.spacing.button_padding.x = 20.0;
        style.spacing.button_padding.y = 10.0;

        let rounding = egui::CornerRadius::same(8);

        // noninteractive
        style.visuals.widgets.noninteractive.bg_fill = BG_CARD;
        style.visuals.widgets.noninteractive.corner_radius = rounding;
        style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);

        // inactive
        style.visuals.widgets.inactive.bg_fill = Color32::from_gray(245);
        style.visuals.widgets.inactive.weak_bg_fill = Color32::from_gray(240);
        style.visuals.widgets.inactive.corner_radius = rounding;
        style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);
        style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_DEFAULT);

        // hovered
        style.visuals.widgets.hovered.bg_fill = Color32::from_gray(230);
        style.visuals.widgets.hovered.weak_bg_fill = Color32::from_gray(225);
        style.visuals.widgets.hovered.corner_radius = rounding;
        style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);

        // active
        style.visuals.widgets.active.bg_fill = PRIMARY;
        style.visuals.widgets.active.weak_bg_fill = PRIMARY_HOVER;
        style.visuals.widgets.active.corner_radius = rounding;
        style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_ON_PRIMARY);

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
        .stroke(egui::Stroke::new(1.0_f32, BORDER_DEFAULT))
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
        .stroke(egui::Stroke::new(2.0_f32, ERROR))
        .inner_margin(egui::Margin::same(20))
        .outer_margin(egui::Margin::symmetric(0, 6))
}

/// テーマ付きの進捗バーを追加する
///
/// egui 0.32 の ProgressBar はトラックを `extreme_bg_color`（ライトテーマでは白）で塗るため、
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
