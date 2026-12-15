//! SC004: 録画リスト画面

use crate::gui::theme::{
    button_height, button_row, card_frame, list_height, pin_bottom, screen_scroll,
    text_edit_with_default, BORDER_DEFAULT, PRIMARY, TEXT_ON_PRIMARY, TEXT_PRIMARY, TEXT_SECONDARY,
    WARNING_BG, WARNING_TEXT,
};
use crate::gui::ZoomDownloaderApp;
use crate::services::Selection;
use eframe::egui;

/// 録画一覧の見える範囲の最小の高さ（ウィンドウが低いときは、画面全体をスクロールして見る）
const RECORDINGS_LIST_MIN_HEIGHT: f32 = 120.0;

/// 選択数バッジの文字の大きさ
const BADGE_TEXT_SIZE: f32 = 13.0;

impl ZoomDownloaderApp {
    /// SC004: 録画リスト画面をレンダリングする
    ///
    /// # 副作用
    /// - 検索期間の欄が空で、入力中でなければ既定値（当月1日〜今日）を設定する
    /// - 検索・選択・ダウンロード開始の操作を処理する
    pub(in crate::gui) fn render_recordings(&mut self, ui: &mut egui::Ui) {
        // 選択数とダウンロードボタンの行は、録画があるときだけ画面の下端に固定する
        // （一覧などの内容を先に描画するので、同じフレームの選択数が表示される）。
        // 録画がないときも同じ `pin_bottom` を通して、Ui の階層を変えない（階層が変わると、
        // 画面のスクロール位置と入力欄のフォーカスが、検索結果が届いたときに失われる）。
        let has_recordings = self.recordings.is_some();
        let (row_height, gap) = if has_recordings {
            (button_height(ui), 8.0)
        } else {
            (0.0, 0.0)
        };
        pin_bottom(
            ui,
            self,
            row_height,
            gap,
            |ui, app| {
                screen_scroll(ui, "recordings_screen", |ui| {
                    app.render_recordings_contents(ui)
                })
            },
            |ui, app| {
                if has_recordings {
                    app.render_download_row(ui);
                }
            },
        );
    }

    /// SC004: 録画リスト画面の中身（画面のスクロール領域の中に置く）
    fn render_recordings_contents(&mut self, ui: &mut egui::Ui) {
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
            button_row(ui, |ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new("From").color(TEXT_SECONDARY),
                ));
                // 日付の欄には名前（id_salt）を付ける。付けないと Id が描画の順番から自動で決まり、
                // 下端の行が現れたとき（検索結果が届いたとき）に Id が変わって、入力中のフォーカスが外れる
                text_edit_with_default(
                    ui,
                    &mut self.from_date,
                    "recordings_from_date",
                    150.0,
                    Self::default_from_date,
                );

                ui.add(egui::Label::new(
                    egui::RichText::new("To").color(TEXT_SECONDARY),
                ));
                text_edit_with_default(
                    ui,
                    &mut self.to_date,
                    "recordings_to_date",
                    150.0,
                    Self::default_to_date,
                );

                // RL003: 検索実行ボタン
                if self.is_searching {
                    ui.add(egui::Spinner::new().size(20.0));
                    let disabled_btn =
                        egui::Button::new(egui::RichText::new("検索中...").color(TEXT_SECONDARY))
                            .fill(BORDER_DEFAULT)
                            .corner_radius(egui::CornerRadius::same(8))
                            .min_size(egui::vec2(120.0, 0.0));
                    ui.add(disabled_btn);
                } else {
                    let search_btn =
                        egui::Button::new(egui::RichText::new("検索実行").color(TEXT_ON_PRIMARY))
                            .fill(PRIMARY)
                            .corner_radius(egui::CornerRadius::same(8))
                            .min_size(egui::vec2(120.0, 0.0));
                    if ui.add(search_btn).clicked() {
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
                button_row(ui, |ui| {
                    ui.add(egui::Label::new(
                        egui::RichText::new("録画一覧").strong().color(TEXT_PRIMARY),
                    ));

                    // 選択数バッジ。横並びの行の中の Frame は行の高さいっぱいに伸びるので、
                    // バッジの高さ（文字の行の高さ + 上下の余白）の帯を行の中央に確保して、その中に描く
                    let badge_margin = egui::Margin::symmetric(10, 3);
                    let badge_height = ui
                        .fonts_mut(|f| f.row_height(&egui::FontId::proportional(BADGE_TEXT_SIZE)))
                        + badge_margin.sum().y;
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), badge_height),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            egui::Frame::new()
                                .fill(PRIMARY)
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(badge_margin)
                                .show(ui, |ui| {
                                    ui.add(egui::Label::new(
                                        egui::RichText::new(format!(
                                            "{}",
                                            self.selected_recordings.len()
                                        ))
                                        .color(TEXT_ON_PRIMARY)
                                        .size(BADGE_TEXT_SIZE),
                                    ));
                                });
                        },
                    );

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
                                self.selected_recordings
                                    .insert(Selection::Meeting { uuid: uuid.clone() });
                            }
                        }
                    });
                });

                ui.add_space(6.0);

                // 録画リスト（カードの残りの高さをすべて使う。ウィンドウを大きくすると伸びる）
                let height = list_height(ui.available_height(), RECORDINGS_LIST_MIN_HEIGHT);
                egui::ScrollArea::vertical()
                    .id_salt("recordings_list")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for meeting in &recordings.meetings {
                            // 会議名は長さが決まっていないので、横並びの行に入れず、一覧の幅で折り返す
                            // （横並びの行の中では折り返されず、一覧がカードの外まで広がる）
                            let meeting_selection = Selection::Meeting {
                                uuid: meeting.uuid.clone(),
                            };
                            let mut meeting_selected =
                                self.selected_recordings.contains(&meeting_selection);
                            if ui
                                .checkbox(
                                    &mut meeting_selected,
                                    format!("Meeting - {}", meeting.topic),
                                )
                                .changed()
                            {
                                if meeting_selected {
                                    self.selected_recordings.insert(meeting_selection);
                                } else {
                                    self.selected_recordings.remove(&meeting_selection);
                                }
                            }

                            for file in &meeting.recording_files {
                                ui.horizontal(|ui| {
                                    ui.add_space(20.0);
                                    let file_selection = Selection::File {
                                        meeting_uuid: meeting.uuid.clone(),
                                        file_id: file.stable_id(),
                                    };
                                    let mut file_selected =
                                        self.selected_recordings.contains(&file_selection);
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
                                            self.selected_recordings.insert(file_selection);
                                        } else {
                                            self.selected_recordings.remove(&file_selection);
                                        }
                                    }
                                });
                            }
                            ui.add_space(5.0);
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

    /// SC004: 選択数とダウンロードボタンの行（画面の下端に固定する）
    ///
    /// # 副作用
    /// - ダウンロードボタンでダウンロードを開始する
    fn render_download_row(&mut self, ui: &mut egui::Ui) {
        button_row(ui, |ui| {
            ui.add(egui::Label::new(
                egui::RichText::new(format!(
                    "Selected: {} items",
                    self.selected_recordings.len()
                ))
                .color(TEXT_SECONDARY),
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dl_btn =
                    egui::Button::new(egui::RichText::new("ダウンロード").color(TEXT_ON_PRIMARY))
                        .fill(PRIMARY)
                        .corner_radius(egui::CornerRadius::same(8));
                if ui
                    .add_enabled(
                        !self.selected_recordings.is_empty() && !self.download.is_downloading(),
                        dl_btn,
                    )
                    .clicked()
                {
                    self.start_download();
                }
            });
        });
    }
}
