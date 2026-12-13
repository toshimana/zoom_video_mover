//! SC003: 認証画面

use crate::gui::theme::{
    card_frame, PRIMARY, SUCCESS_BG, SUCCESS_TEXT, TEXT_EDIT_MARGIN, TEXT_ON_PRIMARY, TEXT_PRIMARY,
    TEXT_SECONDARY, WARNING_BG, WARNING_TEXT,
};
use crate::gui::ZoomDownloaderApp;
use eframe::egui;
use egui::Color32;

impl ZoomDownloaderApp {
    /// SC003: 認証画面をレンダリングする
    ///
    /// # 副作用
    /// - 認証開始・サインアウトのボタン操作を処理する
    pub(in crate::gui) fn render_auth(&mut self, ui: &mut egui::Ui) {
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
            let (badge_text, badge_bg, badge_fg) = if self.auth_session.is_some() {
                ("Authenticated", SUCCESS_BG, SUCCESS_TEXT)
            } else if self.is_authenticating {
                ("Waiting for Code", WARNING_BG, WARNING_TEXT)
            } else if self.auth_url.is_some() {
                ("Auth URL Generated", WARNING_BG, WARNING_TEXT)
            } else {
                ("Ready", Color32::from_gray(240), TEXT_SECONDARY)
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

            if self.auth_session.is_none() {
                if !self.is_authenticating {
                    // AU001: 認証開始ボタン
                    let btn =
                        egui::Button::new(egui::RichText::new("認証開始").color(TEXT_ON_PRIMARY))
                            .fill(PRIMARY)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui.add_sized([140.0, 40.0], btn).clicked() {
                        self.start_authentication();
                    }
                } else {
                    self.render_auth_in_progress(ui);
                }
            } else {
                ui.add(egui::Label::new(
                    egui::RichText::new("Authenticated").color(SUCCESS_TEXT),
                ));
                let btn = egui::Button::new("Reset Authentication")
                    .corner_radius(egui::CornerRadius::same(8));
                if ui.add(btn).clicked() {
                    self.sign_out();
                }
            }
        });
    }

    /// SC003: 認証進行中の詳細UIをレンダリングする
    ///
    /// # 副作用
    /// - URLコピー・ブラウザ起動・認証完了のボタン操作を処理する
    fn render_auth_in_progress(&mut self, ui: &mut egui::Ui) {
        if let Some(url) = &self.auth_url {
            // AU002: Auth URL表示
            ui.add(egui::Label::new(
                egui::RichText::new("Auth URL").color(TEXT_SECONDARY),
            ));
            let mut url_display = url.clone();
            ui.add_sized(
                [ui.available_width(), 60.0],
                egui::TextEdit::multiline(&mut url_display).margin(TEXT_EDIT_MARGIN),
            );

            let url_for_open = url.clone();
            ui.horizontal(|ui| {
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
                    let _ = self.services.browser_launcher.open_url(&url_for_open);
                }
            });

            ui.add_space(12.0);

            // AU005: 認証コード入力（リダイレクト先URL全体の貼り付けも可）
            ui.add(egui::Label::new(
                egui::RichText::new("Authorization Code (or the full redirect URL)")
                    .color(TEXT_SECONDARY),
            ));
            ui.add_sized(
                [ui.available_width(), 30.0],
                egui::TextEdit::singleline(&mut self.auth_code).margin(TEXT_EDIT_MARGIN),
            );

            ui.add_space(10.0);

            // AU006: 認証完了ボタン
            let complete_btn =
                egui::Button::new(egui::RichText::new("認証完了").color(TEXT_ON_PRIMARY))
                    .fill(PRIMARY)
                    .corner_radius(egui::CornerRadius::same(8));
            if ui
                .add_enabled(!self.auth_code.is_empty(), complete_btn)
                .clicked()
            {
                self.complete_authentication();
            }
        }
    }
}
