//! SC003: 認証画面

use crate::gui::state::{StatusLine, STATUS_AUTH_URL_READY, STATUS_BROWSER_OPEN_FAILED};
use crate::gui::theme::{
    button_row, card_frame, screen_scroll, PRIMARY, SUCCESS_BG, SUCCESS_TEXT, TEXT_EDIT_MARGIN,
    TEXT_ON_PRIMARY, TEXT_PRIMARY, TEXT_SECONDARY, WARNING_BG, WARNING_TEXT,
};
use crate::gui::view::View;
use crate::gui::{LogLevel, ZoomDownloaderApp};
use eframe::egui;
use egui::emath::GuiRounding as _;
use egui::Color32;

/// 認可 URL の欄に表示する行数（URL が長いときは欄の中でスクロールする）
const AUTH_URL_ROWS: usize = 2;

impl ZoomDownloaderApp {
    /// SC003: 認証画面をレンダリングする
    ///
    /// # 副作用
    /// - 認証開始・サインアウトのボタン操作を処理する
    pub(in crate::gui) fn render_auth(&mut self, ui: &mut egui::Ui) {
        screen_scroll(ui, "auth_screen", |ui| self.render_auth_contents(ui));
    }

    /// SC003: 認証画面の中身（画面のスクロール領域の中に置く）
    fn render_auth_contents(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("認証")
                .size(26.0)
                .strong()
                .color(TEXT_PRIMARY),
        ));
        ui.add(egui::Label::new(
            egui::RichText::new("Zoom OAuthで接続します")
                .size(14.0)
                .color(TEXT_SECONDARY),
        ));
        ui.add_space(8.0);

        // 認証状態バッジ
        card_frame().show(ui, |ui| {
            let (badge_text, badge_bg, badge_fg) = match &self.view {
                View::SignedIn { .. } => ("Authenticated", SUCCESS_BG, SUCCESS_TEXT),
                View::AwaitingCode { .. } => ("Waiting for Code", WARNING_BG, WARNING_TEXT),
                View::SignedOut { .. } => ("Ready", Color32::from_gray(240), TEXT_SECONDARY),
            };

            egui::Frame::new()
                .fill(badge_bg)
                .corner_radius(egui::CornerRadius::same(16))
                .inner_margin(egui::Margin::symmetric(14, 6))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new(badge_text).color(badge_fg).size(14.0),
                    ));
                });

            ui.add_space(12.0);

            match &self.view {
                View::SignedOut { .. } => {
                    // AU001: 認証開始ボタン。認証 URL の生成中は押せない
                    // （Lean: `AppState.enabled` の `.startAuth`。関数の入口でも確かめる）
                    let btn =
                        egui::Button::new(egui::RichText::new("認証開始").color(TEXT_ON_PRIMARY))
                            .fill(PRIMARY)
                            .corner_radius(egui::CornerRadius::same(8))
                            .min_size(egui::vec2(140.0, 0.0));
                    let can_start = self.can_request_auth_url();
                    if button_row(ui, |ui| ui.add_enabled(can_start, btn)).clicked() {
                        self.start_authentication();
                    }
                }
                View::AwaitingCode { .. } => self.render_auth_in_progress(ui),
                View::SignedIn { .. } => {
                    ui.add(egui::Label::new(
                        egui::RichText::new("Authenticated").color(SUCCESS_TEXT),
                    ));
                    let btn = egui::Button::new("Reset Authentication")
                        .corner_radius(egui::CornerRadius::same(8));
                    if button_row(ui, |ui| ui.add(btn)).clicked() {
                        self.sign_out();
                    }
                }
            }
        });
    }

    /// SC003: 認証進行中の詳細UIをレンダリングする
    ///
    /// # 副作用
    /// - URLコピー・ブラウザ起動・URL の再生成・認証完了のボタン操作を処理する
    fn render_auth_in_progress(&mut self, ui: &mut egui::Ui) {
        if let View::AwaitingCode { url, .. } = &self.view {
            // AU002: Auth URL表示
            ui.add(egui::Label::new(
                egui::RichText::new("Auth URL").color(TEXT_SECONDARY),
            ));
            let mut url_display = url.clone();
            url_box(ui, &mut url_display);

            let url_for_open = url.clone();
            button_row(ui, |ui| {
                // AU003: URLコピーボタン
                let copy_btn =
                    egui::Button::new("コピー").corner_radius(egui::CornerRadius::same(8));
                if ui.add(copy_btn).clicked() {
                    ui.ctx().copy_text(url_for_open.clone());
                }

                // AU004: ブラウザ起動ボタン（サービス経由）
                let open_btn =
                    egui::Button::new(egui::RichText::new("ブラウザで開く").color(TEXT_ON_PRIMARY))
                        .fill(PRIMARY)
                        .corner_radius(egui::CornerRadius::same(8));
                if ui.add(open_btn).clicked() {
                    match self.services.browser_launcher.open_url(&url_for_open) {
                        Ok(()) => {
                            // 前回の失敗の案内が残っていたら、URL 生成後の案内に戻す。
                            // それ以外のときはステータスを変えない
                            if self.status.message == STATUS_BROWSER_OPEN_FAILED {
                                self.status = StatusLine::info(STATUS_AUTH_URL_READY);
                            }
                        }
                        // 起動エラーの文には起動コマンド（認可 URL を含みうる）が入るので、表示もログもしない
                        Err(_) => {
                            self.status = StatusLine::error(STATUS_BROWSER_OPEN_FAILED);
                            self.add_log_entry(
                                LogLevel::Error,
                                "Failed to open the browser".to_string(),
                                None,
                            );
                        }
                    }
                }

                // AU007: URL を再生成するボタン（「認証開始」と同じ操作。新しい URL が届くと、認可コードの欄は空になる）。
                // 認証 URL の生成中は押せない。交換中でも押せる
                // （Lean: `AppState.enabled` の `.startAuth`。関数の入口でも確かめる）
                let regenerate_btn =
                    egui::Button::new("URL を再生成").corner_radius(egui::CornerRadius::same(8));
                if ui
                    .add_enabled(self.can_request_auth_url(), regenerate_btn)
                    .clicked()
                {
                    self.start_authentication();
                }
            });

            ui.add_space(12.0);

            // AU005: 認証コード入力（リダイレクト先URL全体の貼り付けも可）
            ui.add(egui::Label::new(
                egui::RichText::new("Authorization Code (or the full redirect URL)")
                    .color(TEXT_SECONDARY),
            ));
            if let View::AwaitingCode { code, .. } = &mut self.view {
                ui.add(
                    egui::TextEdit::singleline(code)
                        .margin(TEXT_EDIT_MARGIN)
                        .desired_width(f32::INFINITY),
                );
            }

            ui.add_space(10.0);

            // AU006: 認証完了ボタン。認可コードが空のときと、交換中は押せない
            // （Lean: `AppState.enabled` の `.completeAuth`。関数の入口でも確かめる）
            let complete_btn =
                egui::Button::new(egui::RichText::new("認証完了").color(TEXT_ON_PRIMARY))
                    .fill(PRIMARY)
                    .corner_radius(egui::CornerRadius::same(8));
            let can_complete = self.can_start_exchange();
            if button_row(ui, |ui| ui.add_enabled(can_complete, complete_btn)).clicked() {
                self.complete_authentication();
            }
        }
    }
}

/// 認可 URL の欄（常に AUTH_URL_ROWS 行の高さで、長い URL は欄の中でスクロールする）
///
/// 欄の高さが URL の長さによらないので、下にあるボタンの位置も変わらない。
/// 枠と背景は外側の Frame が描くので、スクロールしても欄そのものは動かない
/// （TextEdit 自身の枠を使うと、枠ごとスクロールしてしまう）。
/// 見た目は他の入力欄（`TEXT_EDIT_MARGIN` を指定した TextEdit）と同じ余白・背景・枠線にする。
///
/// # 副作用
/// - ui に欄を1つ追加する。`url` は編集できるが、呼び出し側は編集結果を使わない（表示用の複製を渡す）
fn url_box(ui: &mut egui::Ui, url: &mut String) {
    let visuals = &ui.visuals().widgets.inactive;
    let stroke = visuals.bg_stroke;
    let corner_radius = visuals.corner_radius;
    // 行の高さは、文字のレイアウトと同じくピクセルの境界に丸める。丸める前の値を使うと、
    // 表示倍率によっては（175% など）ちょうど AUTH_URL_ROWS 行の URL が欄からわずかにはみ出し、
    // スクロールバーが出る（UI-023 で確認している）
    let row_height = ui
        .text_style_height(&egui::TextStyle::Body)
        .round_to_pixels(ui.pixels_per_point());
    let height = row_height * AUTH_URL_ROWS as f32;
    egui::Frame::new()
        .fill(ui.visuals().text_edit_bg_color())
        .stroke(stroke)
        .corner_radius(corner_radius)
        // TextEdit と同じく、枠線の太さを余白の内側に含める
        .inner_margin(TEXT_EDIT_MARGIN - egui::Margin::from(stroke.width))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("auth_url")
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(url)
                            .frame(egui::Frame::NONE)
                            .desired_rows(AUTH_URL_ROWS)
                            .desired_width(f32::INFINITY),
                    );
                });
        });
}
