//! ヘッドレスwgpuレンダラーによるスクリーンショット生成
//!
//! egui::Context + egui_wgpu::Renderer でオフスクリーンレンダリングし、
//! PNG画像として保存する（目視確認用の成果物生成であり、基準画像との比較は行わない）。
//! ウィンドウは不要だが、wgpu アダプタ（ソフトウェアラスタライザを含む）が
//! 見つからない環境（GPUなしのCIランナー等）では描画をスキップする。
use super::helpers::run_frame;
use egui::epaint::ClippedPrimitive;
use std::path::Path;
use zoom_video_mover_lib::gui::{setup_gui_appearance, ZoomDownloaderApp, DEFAULT_WINDOW_SIZE};

/// スクリーンショットのサイズ（本番ウィンドウの初期サイズ `DEFAULT_WINDOW_SIZE`。src/main.rs も同じ定数を使う）
const SCREENSHOT_WIDTH: u32 = DEFAULT_WINDOW_SIZE[0] as u32;
const SCREENSHOT_HEIGHT: u32 = DEFAULT_WINDOW_SIZE[1] as u32;

/// 本番ウィンドウの初期サイズの矩形（egui の論理座標）
pub fn default_window_rect() -> egui::Rect {
    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::from(DEFAULT_WINDOW_SIZE))
}

/// wgpuデバイスとキューをヘッドレスで作成する
///
/// 事後条件:
/// - アダプタまたはデバイスが得られない環境では理由を出力して `None` を返す（パニックしない）
fn create_headless_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: true,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .or_else(|_| {
                // フォールバック: force_fallback_adapter なしで再試行
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    force_fallback_adapter: false,
                    compatible_surface: None,
                    apply_limit_buckets: false,
                }))
            });
        let adapter = match adapter {
            Ok(adapter) => adapter,
            Err(e) => {
                eprintln!("スクリーンショット生成をスキップ: wgpu アダプタが見つかりません ({e})");
                return None;
            }
        };

        let device = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("screenshot_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
            })
            .await;
        match device {
            Ok(device_and_queue) => Some(device_and_queue),
            Err(e) => {
                eprintln!("スクリーンショット生成をスキップ: wgpu デバイスを作成できません ({e})");
                None
            }
        }
    })
}

/// egui UIをオフスクリーンレンダリングしてPNGに保存する
///
/// 事前条件:
/// - app は適切な画面状態に設定済み
/// - output_path の親ディレクトリが存在する（なければ自動作成）
///
/// 事後条件:
/// - wgpu アダプタが利用可能なら指定パスにPNG画像が保存され、`true` を返す
/// - 利用できない環境では何も書き込まず `false` を返す（スキップ扱い）
pub fn render_app_to_png(app: &mut ZoomDownloaderApp, output_path: &Path) -> bool {
    let Some((device, queue)) = create_headless_device() else {
        return false;
    };

    let ctx = egui::Context::default();
    setup_gui_appearance(&ctx);

    // wgpuレンダラーを先に作成（全フレームのテクスチャデルタを適用するため）
    // 描画先は sRGB でない形式にする。sRGB 形式だと egui-wgpu がリニア空間で合成し、
    // 実際のウィンドウ（glow はガンマ空間で合成する）より文字が細く薄く写るため。
    let format = wgpu::TextureFormat::Rgba8Unorm;
    // ディザリングは eframe の既定値（NativeOptions::dithering = true）に合わせ、MSAA と深度バッファは使わない
    let mut renderer = egui_wgpu::Renderer::new(
        &device,
        format,
        egui_wgpu::RendererOptions {
            msaa_samples: 1,
            depth_stencil_format: None,
            dithering: true,
            ..Default::default()
        },
    );

    let raw_input = egui::RawInput {
        screen_rect: Some(default_window_rect()),
        ..Default::default()
    };

    // ウォームアップフレーム（フォントアトラス生成 + レイアウト安定化）
    // eguiは最初のフレームでフォントテクスチャを生成し、2回目以降は差分だけを送る。
    // 全フレームのテクスチャデルタをレンダラーに適用する必要がある
    // （eframe と同じく drain で取り出す。差分を残したまま捨てるとデバッグビルドでパニックする）。
    for _ in 0..2 {
        let mut warmup_output = run_frame(&ctx, app, raw_input.clone());
        for (id, deltas) in warmup_output.textures_delta.set.drain() {
            for delta in &deltas {
                renderer.update_texture(&device, &queue, id, delta);
            }
        }
        for id in warmup_output.textures_delta.free.drain() {
            renderer.free_texture(&id);
        }
    }

    // 本番フレーム実行
    let mut full_output = run_frame(&ctx, app, raw_input);

    // 本番フレームのテクスチャデルタも適用
    for (id, deltas) in full_output.textures_delta.set.drain() {
        for delta in &deltas {
            renderer.update_texture(&device, &queue, id, delta);
        }
    }
    // 解放するテクスチャは描画後まで必要なので、ここで取り出しておく。差分を full_output に残すと、
    // 以降の処理が失敗してパニックしたときに未適用のまま捨てられ、二重パニックでテスト全体が止まる。
    let textures_to_free: Vec<egui::TextureId> = full_output.textures_delta.free.drain().collect();

    let clipped_primitives: Vec<ClippedPrimitive> =
        ctx.tessellate(full_output.shapes, full_output.pixels_per_point);

    // オフスクリーンテクスチャを作成
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("screenshot_texture"),
        size: wgpu::Extent3d {
            width: SCREENSHOT_WIDTH,
            height: SCREENSHOT_HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    // バッファを用意（テクスチャ→CPUコピー用）
    let bytes_per_row = 4 * SCREENSHOT_WIDTH;
    let aligned_bytes_per_row = (bytes_per_row + 255) & !255; // 256バイトアラインメント
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("screenshot_buffer"),
        size: (aligned_bytes_per_row * SCREENSHOT_HEIGHT) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    // レンダリングコマンド作成
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("screenshot_encoder"),
    });

    // egui描画データのGPUバッファアップロード
    let screen_descriptor = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [SCREENSHOT_WIDTH, SCREENSHOT_HEIGHT],
        pixels_per_point: full_output.pixels_per_point,
    };

    renderer.update_buffers(
        &device,
        &queue,
        &mut encoder,
        &clipped_primitives,
        &screen_descriptor,
    );

    // レンダーパスで描画
    // （egui_wgpu::Renderer::render は 'static ライフタイムのレンダーパスを要求するため forget_lifetime する）
    {
        let mut render_pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("screenshot_render_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.97,
                            g: 0.97,
                            b: 0.97,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime();

        renderer.render(&mut render_pass, &clipped_primitives, &screen_descriptor);
    }

    // テクスチャ→バッファコピー
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(aligned_bytes_per_row),
                rows_per_image: Some(SCREENSHOT_HEIGHT),
            },
        },
        wgpu::Extent3d {
            width: SCREENSHOT_WIDTH,
            height: SCREENSHOT_HEIGHT,
            depth_or_array_layers: 1,
        },
    );

    queue.submit(std::iter::once(encoder.finish()));

    // バッファからCPUに読み取り
    let buffer_slice = buffer.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
        sender.send(result).unwrap();
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("Failed to poll wgpu device");
    receiver.recv().unwrap().expect("Failed to map buffer");

    let data = buffer_slice
        .get_mapped_range()
        .expect("Failed to read mapped buffer");

    // アラインメント分のパディングを除去してRGBA画像を構築
    let mut img_data = Vec::with_capacity((4 * SCREENSHOT_WIDTH * SCREENSHOT_HEIGHT) as usize);
    for row in 0..SCREENSHOT_HEIGHT {
        let start = (row * aligned_bytes_per_row) as usize;
        let end = start + (4 * SCREENSHOT_WIDTH) as usize;
        img_data.extend_from_slice(&data[start..end]);
    }

    drop(data);
    buffer.unmap();

    // 描画で使い終えたテクスチャを解放
    for id in &textures_to_free {
        renderer.free_texture(id);
    }

    // PNG保存
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent).expect("Failed to create snapshot directory");
    }

    let img: image::RgbaImage =
        image::ImageBuffer::from_raw(SCREENSHOT_WIDTH, SCREENSHOT_HEIGHT, img_data)
            .expect("Failed to create image buffer");
    img.save(output_path)
        .expect("Failed to save screenshot PNG");

    println!("Screenshot saved: {}", output_path.display());
    true
}
