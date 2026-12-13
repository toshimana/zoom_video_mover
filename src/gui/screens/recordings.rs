//! SC004: 録画リスト画面

use crate::gui::theme::{
    card_frame, BORDER_DEFAULT, PRIMARY, TEXT_EDIT_MARGIN, TEXT_ON_PRIMARY, TEXT_PRIMARY,
    TEXT_SECONDARY, WARNING_BG, WARNING_TEXT,
};
use crate::gui::ZoomDownloaderApp;
use chrono::{Datelike, Local};
use eframe::egui;

impl ZoomDownloaderApp {
    /// SC004: 録画リスト画面をレンダリングする
    ///
    /// # 副作用
    /// - 検索期間が未入力なら既定値（当月1日〜今日）を設定する
    /// - 検索・選択・ダウンロード開始の操作を処理する
    pub(in crate::gui) fn render_recordings(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(
            egui::RichText::new("録画リスト")
                .size(26.0)
                .strong()
                .color(TEXT_PRIMARY),
        ));
        ui.add_space(8.0);

        // 検索期間設定（カード内）
        card_frame().show(ui, |ui| {
            ui.add(egui::Label::new(
                egui::RichText::new("検索期間").color(TEXT_SECONDARY),
            ));
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new("From").color(TEXT_SECONDARY),
                ));
                if self.from_date.is_empty() {
                    let today = Local::now().date_naive();
                    let month_start = today.with_day(1).unwrap();
                    self.from_date = month_start.format("%Y-%m-%d").to_string();
                }
                ui.add_sized(
                    [150.0, 30.0],
                    egui::TextEdit::singleline(&mut self.from_date).margin(TEXT_EDIT_MARGIN),
                );

                ui.add(egui::Label::new(
                    egui::RichText::new("To").color(TEXT_SECONDARY),
                ));
                if self.to_date.is_empty() {
                    self.to_date = Local::now().date_naive().format("%Y-%m-%d").to_string();
                }
                ui.add_sized(
                    [150.0, 30.0],
                    egui::TextEdit::singleline(&mut self.to_date).margin(TEXT_EDIT_MARGIN),
                );

                // RL003: 検索実行ボタン
                if self.is_searching {
                    ui.add(egui::Spinner::new().size(20.0));
                    let disabled_btn =
                        egui::Button::new(egui::RichText::new("検索中...").color(TEXT_SECONDARY))
                            .fill(BORDER_DEFAULT)
                            .corner_radius(egui::CornerRadius::same(8));
                    ui.add_sized([120.0, 36.0], disabled_btn);
                } else {
                    let search_btn =
                        egui::Button::new(egui::RichText::new("検索実行").color(TEXT_ON_PRIMARY))
                            .fill(PRIMARY)
                            .corner_radius(egui::CornerRadius::same(8));
                    if ui.add_sized([120.0, 36.0], search_btn).clicked() {
                        self.fetch_recordings();
                    }
                }
            });
        });

        // 検索時の警告（AI要約の権限不足など）
        if let Some(warning) = &self.search_warning {
            egui::Frame::new()
                .fill(WARNING_BG)
                .corner_radius(egui::CornerRadius::same(8))
                .stroke(egui::Stroke::new(1.0, WARNING_TEXT))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new(warning).color(WARNING_TEXT),
                    ));
                });
        }

        // 録画リスト表示
        if let Some(recordings) = &self.recordings {
            let meeting_uuids: Vec<String> =
                recordings.meetings.iter().map(|m| m.uuid.clone()).collect();

            card_frame().show(ui, |ui| {
                // ヘッダー行: 選択数バッジ + 全選択/全解除
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("録画一覧").strong().color(TEXT_PRIMARY),
                    ));

                    // 選択数バッジ
                    egui::Frame::new()
                        .fill(PRIMARY)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(10, 3))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(
                                egui::RichText::new(format!("{}", self.selected_recordings.len()))
                                    .color(TEXT_ON_PRIMARY)
                                    .size(13.0),
                            ));
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let deselect_btn =
                            egui::Button::new("全解除").corner_radius(egui::CornerRadius::same(8));
                        if ui.add(deselect_btn).clicked() {
                            self.selected_recordings.clear();
                        }
                        let select_btn =
                            egui::Button::new("全選択").corner_radius(egui::CornerRadius::same(8));
                        if ui.add(select_btn).clicked() {
                            for uuid in &meeting_uuids {
                                self.selected_recordings.insert(uuid.clone());
                            }
                        }
                    });
                });

                ui.add_space(6.0);

                // 録画リスト
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for meeting in &recordings.meetings {
                            ui.horizontal(|ui| {
                                let mut meeting_selected =
                                    self.selected_recordings.contains(&meeting.uuid);
                                if ui
                                    .checkbox(
                                        &mut meeting_selected,
                                        format!("Meeting - {}", meeting.topic),
                                    )
                                    .changed()
                                {
                                    if meeting_selected {
                                        self.selected_recordings.insert(meeting.uuid.clone());
                                    } else {
                                        self.selected_recordings.remove(&meeting.uuid);
                                    }
                                }
                            });

                            for file in &meeting.recording_files {
                                ui.horizontal(|ui| {
                                    ui.add_space(20.0);
                                    let file_id = format!("{}-{}", meeting.uuid, file.stable_id());
                                    let mut file_selected =
                                        self.selected_recordings.contains(&file_id);
                                    let ext_display = if file.file_extension.is_empty() {
                                        file.file_type.to_string()
                                    } else {
                                        file.file_extension.clone()
                                    };
                                    if ui
                                        .checkbox(
                                            &mut file_selected,
                                            format!(
                                                "{} ({}) - {}MB",
                                                file.file_type,
                                                ext_display,
                                                file.file_size / 1024 / 1024
                                            ),
                                        )
                                        .changed()
                                    {
                                        if file_selected {
                                            self.selected_recordings.insert(file_id);
                                        } else {
                                            self.selected_recordings.remove(&file_id);
                                        }
                                    }
                                });
                            }
                            ui.add_space(5.0);
                        }
                    });
            });

            ui.add_space(8.0);

            // ダウンロードボタン
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new(format!(
                        "Selected: {} items",
                        self.selected_recordings.len()
                    ))
                    .color(TEXT_SECONDARY),
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let dl_btn = egui::Button::new(
                        egui::RichText::new("ダウンロード").color(TEXT_ON_PRIMARY),
                    )
                    .fill(PRIMARY)
                    .corner_radius(egui::CornerRadius::same(8));
                    if ui
                        .add_enabled(
                            !self.selected_recordings.is_empty() && !self.is_downloading,
                            dl_btn,
                        )
                        .clicked()
                    {
                        self.start_download();
                    }
                });
            });
        } else {
            // 空状態
            card_frame().show(ui, |ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new(
                        "録画データを読み込むには検索実行ボタンをクリックしてください。",
                    )
                    .color(TEXT_SECONDARY),
                ));
            });
        }
    }
}
