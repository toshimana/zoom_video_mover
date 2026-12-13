//! SC006: エラー表示画面

use crate::gui::theme::{
    card_frame, error_card_frame, BTN_LOAD, ERROR, ERROR_TEXT, PRIMARY, TEXT_EDIT_MARGIN,
    TEXT_ON_PRIMARY, TEXT_PRIMARY,
};
use crate::gui::{AppScreen, ZoomDownloaderApp};
use crate::messages::ErrorKind;
use eframe::egui;

impl ZoomDownloaderApp {
    /// SC006: エラー表示画面をレンダリングする
    ///
    /// # 副作用
    /// - リトライ・設定に戻る・ログ出力のボタン操作を処理する
    pub(in crate::gui) fn render_error(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("エラー")
                .size(26.0)
                .strong()
                .color(ERROR_TEXT),
        ));
        ui.add_space(8.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // エラー種別（エラー発生元の型から判定済み）
            let error_kind = self.error_kind;
            let error_type = error_kind.label();

            // エラー詳細カード（赤枠）
            error_card_frame().show(ui, |ui| {
                // エラー種別バッジ
                egui::Frame::new()
                    .fill(ERROR)
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(
                            egui::RichText::new(error_type)
                                .color(TEXT_ON_PRIMARY)
                                .size(13.0),
                        ));
                    });

                ui.add_space(8.0);

                // エラーメッセージ
                ui.add(egui::Label::new(
                    egui::RichText::new("エラーメッセージ")
                        .color(ERROR_TEXT)
                        .size(14.0),
                ));
                let error_width = ui.available_width();
                ui.add_sized(
                    [error_width, 40.0],
                    egui::TextEdit::multiline(&mut self.error_message.clone())
                        .margin(TEXT_EDIT_MARGIN)
                        .desired_width(f32::INFINITY),
                );

                ui.add_space(6.0);

                // 詳細情報
                ui.add(egui::Label::new(
                    egui::RichText::new("詳細情報").color(ERROR_TEXT).size(14.0),
                ));
                ui.add_sized(
                    [error_width, 50.0],
                    egui::TextEdit::multiline(&mut self.error_details.clone())
                        .margin(TEXT_EDIT_MARGIN)
                        .desired_width(f32::INFINITY),
                );
            });

            // 推奨アクション（通常カード）
            card_frame().show(ui, |ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new("推奨アクション")
                        .strong()
                        .color(TEXT_PRIMARY),
                ));
                ui.add_space(4.0);
                match error_kind {
                    ErrorKind::Authentication => {
                        ui.label("・設定画面でClient IDとClient Secretを確認してください");
                        ui.label("・Zoom Developer Appの設定を確認してください");
                    }
                    ErrorKind::Network => {
                        ui.label("・インターネット接続を確認してください");
                        ui.label("・ファイアウォール設定を確認してください");
                    }
                    ErrorKind::FileSystem => {
                        ui.label("・ディスク容量を確認してください");
                        ui.label("・出力ディレクトリの権限を確認してください");
                    }
                    ErrorKind::General => {
                        ui.label("・設定を確認してからリトライしてください");
                    }
                }
            });

            ui.add_space(8.0);

            // アクションボタン
            ui.horizontal(|ui| {
                // 失敗した操作を再実行できる場合のみ表示する
                if self.error_retry.is_some() {
                    let retry_btn =
                        egui::Button::new(egui::RichText::new("リトライ").color(TEXT_ON_PRIMARY))
                            .fill(PRIMARY)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui.add_sized([120.0, 40.0], retry_btn).clicked() {
                        self.retry_last_operation();
                    }
                }

                let back_btn = egui::Button::new("設定に戻る")
                    .corner_radius(egui::CornerRadius::same(8))
                    .stroke(egui::Stroke::new(1.0, PRIMARY));
                if ui.add_sized([120.0, 40.0], back_btn).clicked() {
                    self.error_message.clear();
                    self.error_details.clear();
                    self.current_screen = AppScreen::Config;
                }

                let log_button =
                    egui::Button::new(egui::RichText::new("ログ出力").color(TEXT_ON_PRIMARY))
                        .fill(BTN_LOAD)
                        .corner_radius(egui::CornerRadius::same(8));
                if ui.add_sized([120.0, 40.0], log_button).clicked() {
                    self.export_logs_and_notify();
                }
            });
        });
    }
}
