use eframe::egui;
use zoom_video_mover_lib::gui::{setup_gui_appearance, DEFAULT_WINDOW_SIZE};
use zoom_video_mover_lib::{window_placement, windows_console};

use zoom_video_mover_lib::ZoomDownloaderApp;

/// GUIアプリケーションのエントリーポイント
///
/// 事前条件:
/// - eframe ライブラリが正常にリンクされている
/// - GUI環境が利用可能である
///
/// 事後条件:
/// - 成功時: Zoom録画ダウンローダーGUIアプリケーションが起動される
/// - Windows環境では日本語コンソール出力が適切に設定される
/// - 失敗時: 適切なエラーを返す
fn main() -> Result<(), eframe::Error> {
    // Windows環境でのコンソール文字化け対策
    windows_console::setup_console_encoding();

    // Application startup notification
    #[cfg(windows)]
    {
        windows_console::println_japanese("Starting GUI application...");
    }

    env_logger::init(); // Log to stderr (if you run with `RUST_LOG=debug`).

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(DEFAULT_WINDOW_SIZE)
            .with_title("Zoom Recording Downloader"),
        // 描画は glow（OpenGL）に固定する。eframe 0.34 以降の既定は wgpu だが、
        // このアプリは glow だけを有効にしている（Cargo.toml）。
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "Zoom Recording Downloader",
        options,
        Box::new(|cc| {
            windows_console::println_japanese("Setting up GUI appearance...");
            // GUI appearance configuration for better visibility
            setup_gui_appearance(&cc.egui_ctx);
            windows_console::println_japanese(
                "GUI appearance setup completed - using default fonts with enhanced visibility",
            );

            // 既定の大きさが画面に収まらない環境（小さい画面・表示倍率の大きい画面）では、
            // 表示する前に、タスクバーを除いた範囲（作業領域）に収める。Windows のみ。
            window_placement::fit_to_work_area(cc);

            // 診断用: 環境変数で指定されたファイルに、自分の描画結果を一度だけ保存する。
            #[cfg(feature = "self-screenshot")]
            zoom_video_mover_lib::self_screenshot::install_from_env(&cc.egui_ctx);

            Ok(Box::new(ZoomDownloaderApp::default()))
        }),
    )
}
