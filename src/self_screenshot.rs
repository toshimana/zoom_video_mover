//! 自分の描画結果を PNG に保存する診断機能
//!
//! 実際の実行ファイルが描画した内容を、そのまま画像ファイルに保存する。モニターが消えていると
//! Windows の合成（コンポジター）経由のキャプチャには何も写らない（この PC では真っ白になった）が、
//! アプリ自身のフレームバッファーには描画されているので、それを読み出して保存すれば描画を確かめられる。
//!
//! # 有効にする方法
//! - Cargo の機能 `self-screenshot` を有効にしてビルドしたときだけ、このモジュールが含まれる
//!   （既定のビルドには含まれない）。
//! - `src/main.rs` が起動時に [`install_from_env`] を呼ぶ。環境変数 [`ENV_VAR`] に保存先のパスが
//!   入っていれば、それを保存先として [`install`] でプラグインを登録する（ないか空なら何もしない）。
//!
//! # 制限
//! - 保存するのは、起動後 5 フレーム描画した後に描画された 1 枚だけ。アプリはその後も動き続ける。
//!   数えるのはフレームで、egui が捨ててやり直すパス（`request_discard`）は数えない。
//! - 画像はクライアント領域（タイトルバーを除く）を物理ピクセルで写したもの。
//! - 最小化中は描画されないので保存されない。コンポジターが実際に画面に出したものではなく、
//!   アプリの描画結果である。
//! - 一時ファイルの名前は、保存先のパスの後ろに `.tmp` を付けたもの。同じ名前のファイルが既にあると、
//!   上書きされ、保存の後には残らない。
//! - 保存を要求してから次の描画までの間（1 フレーム）にウィンドウが最小化されると、eframe 0.38 は
//!   大きさ 0 の画面を読み出そうとしてパニックする可能性がある（eframe のソースを読んだ結果で、
//!   再現は確かめていない）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 保存先のパスを指定する環境変数の名前
pub const ENV_VAR: &str = "ZOOM_VIDEO_MOVER_SCREENSHOT_TO";

/// 何フレーム目の終わりに画面の保存を要求するか
///
/// 値は経験的なもの（これまで使っていた一時的な仕組みと同じ）。最初の数フレームは
/// レイアウトが落ち着いていないことがあるので、少し待ってから撮る。
const CAPTURE_AFTER_FRAMES: u32 = 5;

/// 描画結果の保存を一度だけ要求するプラグインを登録する
///
/// # 事前条件
/// - `path` の親フォルダが存在すること（作らない。なければ保存に失敗してエラーをログに出す）
///
/// # 事後条件
/// - ルートのビューポートの 1〜4 フレーム目の終わりに再描画を要求し、5 フレーム目の終わりに
///   画面の保存を一度だけ要求する。それ以降は何もしない。捨てられるパスは数えない。
/// - 同じ `ctx` に 2 回呼んでも、プラグインは 1 つだけ（egui が同じ型の 2 つ目を無視する）。
///
/// # 副作用
/// - `ctx` にプラグインを登録する。保存が完了すると `path` にファイルを書き、ログを 1 行出す。
pub fn install(ctx: &egui::Context, path: PathBuf) {
    ctx.add_plugin(SelfScreenshot { path, frames: 0 });
}

/// 環境変数 [`ENV_VAR`] に保存先があれば、[`install`] でプラグインを登録する
///
/// # 事後条件
/// - 環境変数がないか空のとき: 何もしない。
/// - それ以外のとき: その値をそのままパスとして [`install`] を呼んだのと同じ。
///
/// # 副作用
/// - プロセスの環境変数を読む。保存先があれば `ctx` にプラグインを登録する（[`install`] を参照）。
pub fn install_from_env(ctx: &egui::Context) {
    if let Some(path) = target_path(std::env::var_os(ENV_VAR)) {
        install(ctx, path);
    }
}

/// 環境変数の値から保存先のパスを決める
///
/// # 事後条件
/// - 値がないか空のとき: `None`。
/// - それ以外のとき: 値そのもの（前後の空白を削るなどの解釈はしない）。
///
/// # 不変条件
/// - 純粋関数（環境変数やファイルシステムに触れない）。
fn target_path(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    value.filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// 画面の保存を要求するプラグイン
///
/// # 不変条件
/// - UI を足さない・変えない・測らない（`ui` は `ui.ctx()` を得るためだけに使う）。撮るものを変えないため。
/// - 保存の要求は高々 1 回（`frames` が [`CAPTURE_AFTER_FRAMES`] に達した後は何もしない）。
struct SelfScreenshot {
    path: PathBuf,
    /// ルートのビューポートで描画されたフレームの数（[`CAPTURE_AFTER_FRAMES`] で止まる）
    frames: u32,
}

impl egui::Plugin for SelfScreenshot {
    fn debug_name(&self) -> &'static str {
        "SelfScreenshot"
    }

    /// パスごとに呼ばれる。egui は 1 フレームを複数のパス（既定では最大 2）で実行することがあり
    /// （`request_discard`）、描画するのは最後のパスだけなので、捨てられるパス（`will_discard`）は
    /// 数えずに、やり直したパスで数える。
    ///
    /// # 副作用
    /// - 1〜4 フレーム目の終わりに再描画を要求する（何も起きないとアプリは再描画しないため）。
    /// - 5 フレーム目の終わりに画面の保存を一度だけ要求する。
    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        if ctx.viewport_id() != egui::ViewportId::ROOT
            || ctx.will_discard()
            || self.frames >= CAPTURE_AFTER_FRAMES
        {
            return;
        }
        self.frames += 1;
        if self.frames < CAPTURE_AFTER_FRAMES {
            ctx.request_repaint();
            return;
        }
        let path = self.path.clone();
        ctx.request_screenshot(move |image: Arc<egui::ColorImage>| save_and_log(&path, &image));
    }
}

/// 保存が完了したときに呼ばれる。結果をログに 1 行出す（アプリはどちらでも動き続ける）
///
/// # 副作用
/// - `path` にファイルを書く。成功は info、失敗は error でログに出す。
fn save_and_log(path: &Path, image: &egui::ColorImage) {
    match save_png(path, image) {
        Ok(()) => log::info!(
            "self screenshot: saved {} ({}x{})",
            path.display(),
            image.width(),
            image.height()
        ),
        Err(reason) => log::error!(
            "self screenshot: failed to save {}: {}",
            path.display(),
            reason
        ),
    }
}

/// 画素の R, G, B を行順に並べる（アルファは捨てる）
///
/// 不透明なウィンドウでは、画面に出る色は RGB だけで決まる。フレームバッファーのアルファを残すと、
/// この PC では透明な画像になった（eframe 自身の `__screenshot` 機能で確認）。保存された値を
/// そのまま使い、乗算済みアルファを戻す計算はしない。
///
/// # 事後条件
/// - 長さは `width * height * 3`。
fn opaque_rgb(image: &egui::ColorImage) -> Vec<u8> {
    image
        .pixels()
        .iter()
        .flat_map(|c| [c.r(), c.g(), c.b()])
        .collect()
}

/// 画像を PNG として `path` に保存する（拡張子に関係なく常に PNG）
///
/// 隣に一時ファイル（`path` の後ろに `.tmp` を付けたもの）を書いてから、`path` へ名前を変える。
///
/// # 事前条件
/// - `path` の親フォルダが存在すること（作らない）
///
/// # 事後条件
/// - `Ok` のとき: `path` は完全な PNG（既にあったファイルは置き換わる）。
/// - `Err` のとき: 理由を返し、一時ファイルは残さない（削除は可能な範囲で行う）。
///
/// # 副作用
/// - ファイルシステムに書き込む。
fn save_png(path: &Path, image: &egui::ColorImage) -> Result<(), String> {
    let rgb = opaque_rgb(image);
    let width = u32::try_from(image.width()).map_err(|e| e.to_string())?;
    let height = u32::try_from(image.height()).map_err(|e| e.to_string())?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let result = image::save_buffer_with_format(
        &tmp,
        &rgb,
        width,
        height,
        image::ColorType::Rgb8,
        image::ImageFormat::Png,
    )
    .map_err(|e| e.to_string())
    .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| e.to_string()));
    if result.is_err() {
        // 失敗の理由は result にある。一時ファイルがなければ削除も失敗するが、それは問題ない
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, ColorImage};
    use std::time::Duration;

    /// 3x2 の画像。アルファ 0・128・255 の画素を含み、どの画素もチャンネルの値が異なる
    fn sample_image() -> ColorImage {
        let pixels = vec![
            Color32::from_rgba_premultiplied(10, 20, 30, 255),
            Color32::from_rgba_premultiplied(40, 50, 60, 0),
            Color32::from_rgba_premultiplied(70, 80, 90, 128),
            Color32::from_rgba_premultiplied(100, 110, 120, 255),
            Color32::from_rgba_premultiplied(130, 140, 150, 0),
            Color32::from_rgba_premultiplied(160, 170, 180, 128),
        ];
        ColorImage::new([3, 2], pixels)
    }

    /// 2x3 の別の画像（上書きの確認用）
    fn other_image() -> ColorImage {
        let pixels = (0..6u8)
            .map(|i| Color32::from_rgba_premultiplied(200 + i, 5 * i, 100 - i, 255))
            .collect();
        ColorImage::new([2, 3], pixels)
    }

    /// `path` の PNG を読み、大きさと RGB の画素が `expected` と同じで、アルファを持たないことを確かめる
    fn assert_png_equals(path: &Path, expected: &ColorImage) {
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG の署名がない");
        let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).unwrap();
        assert_eq!(decoded.color(), image::ColorType::Rgb8);
        assert_eq!(
            (decoded.width() as usize, decoded.height() as usize),
            (expected.width(), expected.height())
        );
        assert_eq!(decoded.to_rgb8().into_raw(), opaque_rgb(expected));
    }

    fn file_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// B1: アルファを捨て、保存された値のまま R, G, B を行順に並べる
    #[test]
    fn b1_opaque_rgb_drops_alpha_in_row_order() {
        let rgb = opaque_rgb(&sample_image());
        assert_eq!(rgb.len(), 3 * 2 * 3);
        assert_eq!(
            rgb,
            vec![
                10, 20, 30, 40, 50, 60, 70, 80, 90, //
                100, 110, 120, 130, 140, 150, 160, 170, 180,
            ]
        );
    }

    /// B2: 書いた PNG を読み戻すと同じ画素で、一時ファイルは残らず、2 回目は上書きされる
    #[test]
    fn b2_save_png_round_trip_and_replace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");

        save_png(&path, &sample_image()).unwrap();
        assert_png_equals(&path, &sample_image());
        assert_eq!(file_names(dir.path()), vec!["shot.png"]);

        save_png(&path, &other_image()).unwrap();
        assert_png_equals(&path, &other_image());
        assert_eq!(file_names(dir.path()), vec!["shot.png"]);

        // 拡張子が .png でなくても PNG で書く
        let no_ext = dir.path().join("shot.bmp");
        save_png(&no_ext, &sample_image()).unwrap();
        assert_png_equals(&no_ext, &sample_image());
        assert_eq!(file_names(dir.path()), vec!["shot.bmp", "shot.png"]);
    }

    /// B3: 親フォルダがなければ失敗し、何も作らない
    #[test]
    fn b3_save_png_into_missing_folder_fails_without_creating_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join("shot.png");

        let result = save_png(&path, &sample_image());

        assert!(result.is_err(), "存在しないフォルダへの保存が成功した");
        assert!(file_names(dir.path()).is_empty());
    }

    /// 1 フレーム実行し、ルートのビューポートの保存要求と再描画の待ち時間を返す
    fn run_frame(ctx: &egui::Context) -> (Vec<egui::ScreenshotCallback>, Duration) {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.label("x");
        });
        let root = output
            .viewport_output
            .remove(&egui::ViewportId::ROOT)
            .expect("ルートのビューポートの出力がない");
        output.drop_without_applying_deltas();
        let shots = root
            .commands
            .into_iter()
            .filter_map(|c| match c {
                egui::ViewportCommand::Screenshot(cb) => Some(cb),
                _ => None,
            })
            .collect();
        (shots, root.repaint_delay)
    }

    /// 8 フレーム回し、5 フレーム目の保存要求を返す（各フレームの要求と再描画を確かめる）
    ///
    /// egui は即時の再描画の要求 1 回につき 2 回描画する（要求したフレームと、その次のフレーム）。
    /// 5 フレーム目の保存の要求も再描画を要求するので、6 フレーム目までは即時の再描画になる。
    /// プラグインが 6 フレーム目以降に再描画を要求すれば 7 フレーム目か 8 フレーム目が即時になるので、
    /// 7・8 フレーム目が待ち（`Duration::MAX`、何も起きなければ再描画しない）であることで、それがないと分かる。
    fn run_eight_frames(ctx: &egui::Context) -> egui::ScreenshotCallback {
        let mut requested = None;
        for frame in 1..=8 {
            let (mut shots, delay) = run_frame(ctx);
            if frame == 5 {
                assert_eq!(shots.len(), 1, "フレーム 5 の保存要求の数");
                requested = shots.pop();
            } else {
                assert!(shots.is_empty(), "フレーム {frame} で保存を要求した");
            }
            let expected = if frame <= 6 {
                Duration::ZERO
            } else {
                Duration::MAX
            };
            assert_eq!(delay, expected, "フレーム {frame} の再描画の待ち時間");
        }
        requested.expect("保存の要求がない")
    }

    /// B4: 5 フレーム目に一度だけ保存を要求し、完了すると PNG が書かれる
    #[test]
    fn b4_plugin_requests_one_screenshot_after_fifth_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        let ctx = egui::Context::default();
        install(&ctx, path.clone());

        let callback = run_eight_frames(&ctx);
        assert!(!path.exists(), "完了する前にファイルがある");

        callback.complete(Arc::new(sample_image()));
        assert_png_equals(&path, &sample_image());
        assert_eq!(file_names(dir.path()), vec!["shot.png"]);
    }

    /// 同じ Context に 2 回登録しても、保存の要求は 1 回だけ
    #[test]
    fn b4_install_twice_still_requests_once() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        install(&ctx, dir.path().join("a.png"));
        install(&ctx, dir.path().join("b.png"));

        let callback = run_eight_frames(&ctx);
        callback.complete(Arc::new(sample_image()));
        // 先に登録したものが使われる（2 つ目は egui が無視する）
        assert_eq!(file_names(dir.path()), vec!["a.png"]);
    }

    /// フレームの出力に含まれる保存要求の数（すべてのビューポートの分。テクスチャ差分は捨てる）
    fn count_screenshots(output: egui::FullOutput) -> usize {
        let count = output
            .viewport_output
            .values()
            .flat_map(|v| &v.commands)
            .filter(|c| matches!(c, egui::ViewportCommand::Screenshot(_)))
            .count();
        output.drop_without_applying_deltas();
        count
    }

    /// B5: 1 フレームが 2 パスになっても（1 パス目を捨てる）、数えるのはフレームで、
    /// 保存の要求は 5 フレーム目に 1 回だけ
    #[test]
    fn b5_discarded_passes_are_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        install(&ctx, dir.path().join("shot.png"));

        for frame in 1..=8 {
            let mut calls = 0;
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                if ui.output(|o| o.num_completed_passes) == 0 {
                    ui.ctx().request_discard("b5: 1 フレームを 2 パスにする");
                }
                calls += 1;
                ui.label("x");
            });
            assert_eq!(calls, 2, "フレーム {frame} のパスの数");
            assert_eq!(
                count_screenshots(output),
                usize::from(frame == 5),
                "フレーム {frame} の保存要求の数"
            );
        }
        assert!(file_names(dir.path()).is_empty());
    }

    /// 名前の変更に失敗しても（保存先が既にフォルダ）、エラーを返し、一時ファイルを残さない
    #[test]
    fn b6_save_png_rename_failure_removes_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::create_dir(&path).unwrap();

        let result = save_png(&path, &sample_image());

        assert!(result.is_err(), "フォルダへの名前の変更が成功した");
        assert_eq!(file_names(dir.path()), vec!["shot.png"]);
        assert!(path.is_dir());
    }

    /// ルート以外のビューポートのフレームは数えない（保存も要求しない）
    #[test]
    fn b7_frames_of_other_viewports_are_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        install(&ctx, dir.path().join("shot.png"));
        let other = egui::ViewportId::from_hash_of("other");

        for frame in 1..=6 {
            let mut input = egui::RawInput {
                viewport_id: other,
                ..Default::default()
            };
            // 現在のビューポートの情報がないと egui はパニックする（eframe も各ビューポートの情報を渡す）
            let info = egui::ViewportInfo {
                parent: Some(egui::ViewportId::ROOT),
                ..Default::default()
            };
            input.viewports.insert(other, info);
            let output = ctx.run_ui(input, |ui| {
                ui.label("y");
            });
            // そのビューポートの出力（要求があればここに入る）が、出力の中にあること
            let keys: Vec<egui::ViewportId> = output.viewport_output.keys().copied().collect();
            assert!(keys.contains(&other), "出力のビューポート: {keys:?}");
            assert_eq!(
                count_screenshots(output),
                0,
                "別のビューポートのフレーム {frame} で保存を要求した"
            );
        }
        for frame in 1..=8 {
            let (shots, _) = run_frame(&ctx);
            assert_eq!(
                shots.len(),
                usize::from(frame == 5),
                "ルートのフレーム {frame} の保存要求の数"
            );
        }
    }

    /// 保存に失敗しても（フォルダがない）、完了の呼び出しはパニックせず、何も作らない
    #[test]
    fn b8_failed_save_in_callback_does_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        install(&ctx, dir.path().join("missing").join("shot.png"));

        let callback = run_eight_frames(&ctx);
        callback.complete(Arc::new(sample_image()));

        assert!(file_names(dir.path()).is_empty());
    }

    /// B9: 環境変数がないか空なら保存先なし。それ以外は値をそのまま保存先にする
    ///
    /// プロセスの環境変数は変えない（テストは並列に動くため）。純粋関数だけを確かめる。
    #[test]
    fn b9_target_path_from_env_value() {
        use std::ffi::OsString;
        assert_eq!(target_path(None), None, "環境変数がない");
        assert_eq!(target_path(Some(OsString::new())), None, "空の値");
        for value in [
            r"C:\work\shot.png",
            "shot.png",
            r"C:\my work\shot 1.png",
            " shot.png ",
            r"C:\作業\画面.png",
        ] {
            assert_eq!(
                target_path(Some(OsString::from(value))),
                Some(PathBuf::from(value)),
                "値 {value:?} がそのまま保存先にならない"
            );
        }
    }
}
