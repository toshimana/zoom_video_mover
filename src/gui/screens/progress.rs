//! SC005: ダウンロード進捗画面

use crate::gui::theme::{
    add_progress_bar, button_row, card_frame, label_row_height, list_height, pin_bottom,
    screen_scroll, BTN_CANCEL, BTN_PAUSE, BTN_SAVE, TEXT_ON_PRIMARY, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::gui::ZoomDownloaderApp;
use eframe::egui;
use egui::emath::GuiRounding;

/// ダウンロードログの見える範囲の最小の高さ（egui の ScrollArea の既定の最小値と同じ）
///
/// 既定のウィンドウでは、現在のファイルを表示していてもログに 94 px 残るので、画面全体はスクロールしない
/// （UI-020 で確認している）。
const DOWNLOAD_LOG_MIN_HEIGHT: f32 = 64.0;

/// 下端に固定する統計と Status の行の文字の大きさ
const SUMMARY_TEXT_SIZE: f32 = 14.0;

/// 進捗率の表示（例: `50%`）。egui の ProgressBar が表示していたのと同じく、小数点以下は切り捨てる
///
/// # 不変条件
/// - 純粋関数
fn percent_text(fraction: f32) -> String {
    format!("{}%", (fraction * 100.0) as usize)
}

/// 受信量の表示（例: `12.3 MB`）。総サイズが不明なときに進捗率の代わりに使う
///
/// # 不変条件
/// - 純粋関数
fn received_text(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
}

impl ZoomDownloaderApp {
    /// SC005: ダウンロード進捗画面をレンダリングする
    ///
    /// # 副作用
    /// - 一時停止・再開・キャンセルのボタン操作を処理する
    pub(in crate::gui) fn render_progress(&mut self, ui: &mut egui::Ui) {
        // 統計と Status の行は、画面の下端に固定する（内容の後に描画する）。
        // egui は行の矩形を格子に丸めるので、高さは行ごとに丸めてから足す（行と同じ計算になる）
        let rows_height =
            2.0 * label_row_height(ui, SUMMARY_TEXT_SIZE).round_ui() + ui.spacing().item_spacing.y;
        pin_bottom(
            ui,
            self,
            rows_height,
            6.0,
            |ui, app| screen_scroll(ui, "progress_screen", |ui| app.render_progress_contents(ui)),
            |ui, app| app.render_progress_summary(ui),
        );
    }

    /// SC005: ダウンロード進捗画面の中身（画面のスクロール領域の中に置く）
    fn render_progress_contents(&mut self, ui: &mut egui::Ui) {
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
                    "Overall Progress ({}/{} files) - {}",
                    overall.finished_files(),
                    overall.total_files,
                    percent_text(overall.fraction())
                ))
                .color(TEXT_SECONDARY),
            ));
            add_progress_bar(ui, egui::ProgressBar::new(overall.fraction()));

            ui.add_space(10.0);

            // PR002: 現在ファイル名
            if let Some(current_file) = &self.download_view.current_file {
                // PR003: ファイル進捗（総サイズ不明時は、進捗率の代わりに受信量を表示する）
                let fraction = self.download_view.current_fraction();
                let amount = match fraction {
                    Some(fraction) => percent_text(fraction),
                    None => received_text(
                        self.download_view
                            .current_entry()
                            .map(|(bytes, _)| bytes)
                            .unwrap_or(0),
                    ),
                };
                ui.add(egui::Label::new(
                    egui::RichText::new(format!("Current: {} - {}", current_file, amount))
                        .color(TEXT_PRIMARY),
                ));
                add_progress_bar(ui, egui::ProgressBar::new(fraction.unwrap_or(0.0)));
            }

            ui.add_space(12.0);

            // PR004 & PR005: 制御ボタン
            button_row(ui, |ui| {
                let controls_enabled =
                    self.download.is_downloading() && !self.download.is_cancelling();
                if self.download.is_paused() {
                    let resume_button =
                        egui::Button::new(egui::RichText::new("再開").color(TEXT_ON_PRIMARY))
                            .fill(BTN_SAVE)
                            .corner_radius(egui::CornerRadius::same(8))
                            .min_size(egui::vec2(120.0, 0.0));
                    if ui.add_enabled(controls_enabled, resume_button).clicked() {
                        self.resume_download();
                    }
                } else {
                    let pause_button =
                        egui::Button::new(egui::RichText::new("一時停止").color(TEXT_ON_PRIMARY))
                            .fill(BTN_PAUSE)
                            .corner_radius(egui::CornerRadius::same(8))
                            .min_size(egui::vec2(120.0, 0.0));
                    if ui.add_enabled(controls_enabled, pause_button).clicked() {
                        self.pause_download();
                    }
                }

                ui.add_space(8.0);

                let cancel_label = if self.download.is_cancelling() {
                    "キャンセル中..."
                } else {
                    "キャンセル"
                };
                let cancel_button =
                    egui::Button::new(egui::RichText::new(cancel_label).color(TEXT_ON_PRIMARY))
                        .fill(BTN_CANCEL)
                        .corner_radius(egui::CornerRadius::same(8))
                        .min_size(egui::vec2(120.0, 0.0));
                if ui.add_enabled(controls_enabled, cancel_button).clicked() {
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
            // カードの残りの高さをすべて使う（ウィンドウを大きくすると伸びる）
            let height = list_height(ui.available_height(), DOWNLOAD_LOG_MIN_HEIGHT);
            egui::ScrollArea::vertical()
                .id_salt("download_log")
                .max_height(height)
                .min_scrolled_height(height)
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
    }

    /// SC005: 統計と状態の行（画面の下端に固定する。下から上へ並ぶので、下の行を先に追加する）
    ///
    /// どちらも1行に収める（ステータスバーと同じ）。長いメッセージは末尾を省略し、全文はポインタを
    /// 重ねると表示される。行の高さは `render_progress` が `pin_bottom` に渡す高さと同じ式で決まる。
    ///
    /// # 副作用
    /// - ui に文字の行を2つ追加する
    fn render_progress_summary(&self, ui: &mut egui::Ui) {
        Self::summary_row(ui, format!("Status: {}", self.status.message));
        // PR007: 統計情報
        let overall = &self.download_view.overall;
        Self::summary_row(
            ui,
            format!(
                "Completed: {} / Skipped: {} / Failed: {}",
                overall.completed_files, overall.skipped_files, overall.failed_files
            ),
        );
    }

    /// SC005: 下端に固定する1行（文字が入りきらなければ末尾を省略する）
    ///
    /// 省略する Label は常に1行なので、行（`text_row`）に入れずにそのまま置く。行に入れると、行の高さ
    /// （丸める前の文字の行の高さ）が Label の高さ（ピクセルに丸めた高さ）と違うことがあり、位置が変わる。
    ///
    /// # 副作用
    /// - ui に高さ `label_row_height(ui, SUMMARY_TEXT_SIZE)` の Label を1つ追加する
    fn summary_row(ui: &mut egui::Ui, text: String) {
        ui.add(
            egui::Label::new(
                egui::RichText::new(text)
                    .size(SUMMARY_TEXT_SIZE)
                    .color(TEXT_SECONDARY),
            )
            .truncate(),
        );
    }
}
