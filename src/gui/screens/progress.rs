//! SC005: ダウンロード進捗画面

use crate::gui::theme::{
    add_progress_bar, card_frame, BTN_CANCEL, BTN_PAUSE, BTN_SAVE, TEXT_ON_PRIMARY, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::gui::ZoomDownloaderApp;
use eframe::egui;

impl ZoomDownloaderApp {
    /// SC005: ダウンロード進捗画面をレンダリングする
    ///
    /// # 副作用
    /// - 一時停止・再開・キャンセルのボタン操作を処理する
    pub(in crate::gui) fn render_progress(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("ダウンロード進捗")
                .size(26.0)
                .strong()
                .color(TEXT_PRIMARY),
        ));
        ui.add_space(8.0);

        // 進捗カード
        card_frame().show(ui, |ui| {
            // PR001: 全体進捗バー
            let overall = &self.download_view.overall;
            ui.add(egui::Label::new(
                egui::RichText::new(format!(
                    "Overall Progress ({}/{} files)",
                    overall.finished_files(),
                    overall.total_files
                ))
                .color(TEXT_SECONDARY),
            ));
            add_progress_bar(
                ui,
                egui::ProgressBar::new(overall.fraction()).show_percentage(),
            );

            ui.add_space(10.0);

            // PR002: 現在ファイル名
            if let Some(current_file) = &self.download_view.current_file {
                ui.add(egui::Label::new(
                    egui::RichText::new(format!("Current: {}", current_file)).color(TEXT_PRIMARY),
                ));

                // PR003: ファイル進捗バー（総サイズ不明時は受信量のみ表示）
                let bytes = self
                    .download_view
                    .current_entry()
                    .map(|(bytes, _)| bytes)
                    .unwrap_or(0);
                let bar = match self.download_view.current_fraction() {
                    Some(fraction) => egui::ProgressBar::new(fraction).show_percentage(),
                    None => egui::ProgressBar::new(0.0)
                        .text(format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)),
                };
                add_progress_bar(ui, bar);
            }

            ui.add_space(12.0);

            // PR004 & PR005: 制御ボタン
            ui.horizontal(|ui| {
                let controls_enabled = self.is_downloading && !self.is_cancelling;
                if self.is_download_paused {
                    let resume_button =
                        egui::Button::new(egui::RichText::new("再開").color(TEXT_ON_PRIMARY))
                            .fill(BTN_SAVE)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui
                        .add_enabled_ui(controls_enabled, |ui| {
                            ui.add_sized([120.0, 40.0], resume_button)
                        })
                        .inner
                        .clicked()
                    {
                        self.resume_download();
                    }
                } else {
                    let pause_button =
                        egui::Button::new(egui::RichText::new("一時停止").color(TEXT_ON_PRIMARY))
                            .fill(BTN_PAUSE)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui
                        .add_enabled_ui(controls_enabled, |ui| {
                            ui.add_sized([120.0, 40.0], pause_button)
                        })
                        .inner
                        .clicked()
                    {
                        self.pause_download();
                    }
                }

                ui.add_space(8.0);

                let cancel_label = if self.is_cancelling {
                    "キャンセル中..."
                } else {
                    "キャンセル"
                };
                let cancel_button =
                    egui::Button::new(egui::RichText::new(cancel_label).color(TEXT_ON_PRIMARY))
                        .fill(BTN_CANCEL)
                        .corner_radius(egui::CornerRadius::same(8));
                if ui
                    .add_enabled_ui(controls_enabled, |ui| {
                        ui.add_sized([120.0, 40.0], cancel_button)
                    })
                    .inner
                    .clicked()
                {
                    self.cancel_download();
                }
            });
        });

        // ログカード（表示行のみ描画する）
        card_frame().show(ui, |ui| {
            ui.add(egui::Label::new(
                egui::RichText::new("Download Log")
                    .strong()
                    .color(TEXT_PRIMARY),
            ));
            ui.add_space(4.0);
            let font = egui::FontId::proportional(13.0);
            let row_height = ui.fonts_mut(|f| f.row_height(&font));
            egui::ScrollArea::vertical()
                .max_height(200.0)
                .auto_shrink([false, true])
                .stick_to_bottom(true)
                .show_rows(ui, row_height, self.download_log.len(), |ui, row_range| {
                    for msg in self.download_log.range(row_range) {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(msg)
                                    .font(font.clone())
                                    .color(TEXT_SECONDARY),
                            )
                            .truncate(),
                        );
                    }
                });
        });

        ui.add_space(6.0);

        // PR007: 統計情報
        let overall = &self.download_view.overall;
        ui.add(egui::Label::new(
            egui::RichText::new(format!(
                "Completed: {} / Skipped: {} / Failed: {}",
                overall.completed_files, overall.skipped_files, overall.failed_files
            ))
            .size(14.0)
            .color(TEXT_SECONDARY),
        ));
        ui.add(egui::Label::new(
            egui::RichText::new(format!("Status: {}", self.status_message))
                .size(14.0)
                .color(TEXT_SECONDARY),
        ));
    }
}
