//! SC006: エラー表示画面

use crate::gui::theme::{
    button_height, button_row, card_frame, error_card_frame, pin_bottom, screen_scroll, BTN_LOAD,
    ERROR, ERROR_TEXT, PRIMARY, TEXT_EDIT_MARGIN, TEXT_ON_PRIMARY, TEXT_PRIMARY,
};
use crate::gui::view::Screen;
use crate::gui::ZoomDownloaderApp;
use crate::messages::ErrorKind;
use eframe::egui;

impl ZoomDownloaderApp {
    /// SC006: エラー表示画面をレンダリングする
    ///
    /// # 副作用
    /// - リトライ・設定に戻る・ログ出力のボタン操作を処理する
    pub(in crate::gui) fn render_error(&mut self, ui: &mut egui::Ui) {
        // ボタンの行は、画面の下端に固定する（内容の後に描画するので、Tab キーでも内容の後に来る）
        let row_height = button_height(ui);
        pin_bottom(
            ui,
            self,
            row_height,
            8.0,
            |ui, app| screen_scroll(ui, "error_screen", |ui| app.render_error_contents(ui)),
            |ui, app| app.render_error_actions(ui),
        );
    }

    /// SC006: エラー表示画面の中身（画面のスクロール領域の中に置く）
    fn render_error_contents(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("エラー")
                .size(26.0)
                .strong()
                .color(ERROR_TEXT),
        ));
        ui.add_space(8.0);

        // エラー画面はエラーの内容を持つ（型で保証。エラー画面のときだけ呼ばれる）
        let Some(error) = self.view.error() else {
            return;
        };
        // エラー種別（エラー発生元の型から判定済み）
        let error_kind = error.kind;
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
            // 1行の高さから始め、内容に合わせて伸びる
            ui.add(
                egui::TextEdit::multiline(&mut error.message.clone())
                    .margin(TEXT_EDIT_MARGIN)
                    .desired_width(f32::INFINITY)
                    .desired_rows(1),
            );

            ui.add_space(6.0);

            // 詳細情報
            ui.add(egui::Label::new(
                egui::RichText::new("詳細情報").color(ERROR_TEXT).size(14.0),
            ));
            ui.add(
                egui::TextEdit::multiline(&mut error.details.clone())
                    .margin(TEXT_EDIT_MARGIN)
                    .desired_width(f32::INFINITY)
                    .desired_rows(1),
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
    }

    /// SC006: アクションボタンの行（画面の下端に固定する）
    ///
    /// # 副作用
    /// - リトライ・設定に戻る・ログ出力のボタン操作を処理する
    fn render_error_actions(&mut self, ui: &mut egui::Ui) {
        button_row(ui, |ui| {
            // 失敗した操作を再実行できる場合のみ表示する
            if self.view.error().is_some_and(|e| e.retry.is_some()) {
                let retry_btn =
                    egui::Button::new(egui::RichText::new("リトライ").color(TEXT_ON_PRIMARY))
                        .fill(PRIMARY)
                        .corner_radius(egui::CornerRadius::same(8))
                        .min_size(egui::vec2(120.0, 0.0));
                if ui.add(retry_btn).clicked() {
                    self.retry_last_operation();
                }
            }

            let back_btn = egui::Button::new("設定に戻る")
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, PRIMARY))
                .min_size(egui::vec2(120.0, 0.0));
            if ui.add(back_btn).clicked() {
                // エラーの内容はエラー画面と一緒に消える
                self.view.set_screen(Screen::Config);
            }

            let log_button =
                egui::Button::new(egui::RichText::new("ログ出力").color(TEXT_ON_PRIMARY))
                    .fill(BTN_LOAD)
                    .corner_radius(egui::CornerRadius::same(8))
                    .min_size(egui::vec2(120.0, 0.0));
            if ui.add(log_button).clicked() {
                self.export_logs_and_notify();
            }
        });
    }
}
