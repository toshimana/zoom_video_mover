//! SC002: 設定画面

use crate::gui::theme::{
    button_row, card_frame, screen_scroll, BTN_LOAD, BTN_SAVE, SUCCESS_BG, SUCCESS_TEXT,
    TEXT_EDIT_MARGIN, TEXT_ON_PRIMARY, TEXT_PRIMARY, TEXT_SECONDARY, WARNING_BG, WARNING_TEXT,
};
use crate::gui::ZoomDownloaderApp;
use eframe::egui;

impl ZoomDownloaderApp {
    /// SC002: 設定画面をレンダリングする
    ///
    /// # 副作用
    /// - 出力ディレクトリが未入力なら既定値を設定する
    /// - 保存・読込ボタンで設定ファイルを読み書きする
    pub(in crate::gui) fn render_config(&mut self, ui: &mut egui::Ui) {
        screen_scroll(ui, "config_screen", |ui| self.render_config_contents(ui));
    }

    /// SC002: 設定画面の中身（画面のスクロール領域の中に置く）
    fn render_config_contents(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("設定")
                .size(26.0)
                .strong()
                .color(TEXT_PRIMARY),
        ));
        ui.add(egui::Label::new(
            egui::RichText::new("Zoom API接続の設定を行います")
                .size(14.0)
                .color(TEXT_SECONDARY),
        ));
        ui.add_space(8.0);

        // 設定フォーム（カード内）
        card_frame().show(ui, |ui| {
            let field_width = (ui.available_width() - 180.0 - 20.0).max(300.0);
            egui::Grid::new("config_grid")
                .num_columns(2)
                .spacing([20.0, 12.0])
                .show(ui, |ui| {
                    // CF001: Client ID入力
                    ui.add(egui::Label::new(
                        egui::RichText::new("Client ID").color(TEXT_SECONDARY),
                    ));
                    let id_changed = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.client_id)
                                .margin(TEXT_EDIT_MARGIN)
                                .desired_width(field_width),
                        )
                        .changed();
                    ui.end_row();

                    // CF002: Client Secret入力 (パスワード形式)
                    ui.add(egui::Label::new(
                        egui::RichText::new("Client Secret").color(TEXT_SECONDARY),
                    ));
                    let secret_changed = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.client_secret)
                                .password(true)
                                .margin(TEXT_EDIT_MARGIN)
                                .desired_width(field_width),
                        )
                        .changed();
                    ui.end_row();
                    if id_changed || secret_changed {
                        self.on_credentials_edited();
                    }

                    // CF003: 出力ディレクトリ入力
                    ui.add(egui::Label::new(
                        egui::RichText::new("Output Directory").color(TEXT_SECONDARY),
                    ));
                    if self.output_dir.is_empty() {
                        self.output_dir = self.get_default_downloads_dir();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.output_dir)
                            .margin(TEXT_EDIT_MARGIN)
                            .desired_width(field_width),
                    );
                    ui.end_row();
                });
        });

        ui.add_space(12.0);

        // CF004 & CF005: 設定保存・読込ボタン
        button_row(ui, |ui| {
            let save_button =
                egui::Button::new(egui::RichText::new("設定を保存").color(TEXT_ON_PRIMARY))
                    .fill(BTN_SAVE)
                    .corner_radius(egui::CornerRadius::same(8))
                    .min_size(egui::vec2(140.0, 0.0));
            if ui.add(save_button).clicked() {
                self.save_config();
            }

            ui.add_space(12.0);

            let load_button =
                egui::Button::new(egui::RichText::new("設定を読込").color(TEXT_ON_PRIMARY))
                    .fill(BTN_LOAD)
                    .corner_radius(egui::CornerRadius::same(8))
                    .min_size(egui::vec2(140.0, 0.0));
            if ui.add(load_button).clicked() {
                self.load_config();
            }
        });

        ui.add_space(12.0);

        // 入力検証とバリデーションメッセージ（色付きフレーム）
        if self.client_id.is_empty() {
            egui::Frame::new()
                .fill(WARNING_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, WARNING_TEXT))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("Client ID is required").color(WARNING_TEXT),
                    ));
                });
        } else if self.client_secret.is_empty() {
            egui::Frame::new()
                .fill(WARNING_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, WARNING_TEXT))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("Client Secret is required").color(WARNING_TEXT),
                    ));
                });
        } else {
            egui::Frame::new()
                .fill(SUCCESS_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, SUCCESS_TEXT))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("設定が有効です").color(SUCCESS_TEXT),
                    ));
                });
        }
    }
}
