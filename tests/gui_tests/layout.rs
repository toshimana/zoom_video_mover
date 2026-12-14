//! ウィジェットの位置を測る補助（レイアウトのテスト用）
//!
//! GPU を使わずに、egui が出力する accesskit のツリーから各ウィジェットの矩形
//! （ウィンドウ座標、単位はポイント）を読み取る。ボタン・チェックボックスの文字は
//! `label`、ラベル・テキスト入力の文字は `value` に入る。
//! クリップされたりウィンドウの外にあるウィジェットもノードとして存在するため、
//! 「見えているか」は矩形で判定する（`window.contains_rect(rect)`）。
//! 文字の色は accesskit にはないので、フレームが出力する図形（Shape）の文字から読む（`text_color`）。

use super::helpers::run_frame;
use super::screenshot::default_window_rect;
use egui::accesskit::Role;
use zoom_video_mover_lib::gui::{setup_gui_appearance, ZoomDownloaderApp};

/// 「同じ位置」とみなす許容誤差（ポイント）
pub const TOLERANCE: f32 = 0.5;

/// accesskit ツリーの1ノード（矩形を持つもののみ）
#[derive(Debug, Clone)]
pub struct Node {
    pub role: Role,
    pub label: Option<String>,
    pub value: Option<String>,
    pub rect: egui::Rect,
    /// 無効（押せない）として出力されたか（accesskit の `is_disabled()`）
    pub disabled: bool,
}

impl Node {
    fn text_is(&self, text: &str) -> bool {
        self.label.as_deref() == Some(text) || self.value.as_deref() == Some(text)
    }

    fn text_starts_with(&self, prefix: &str) -> bool {
        self.label.as_deref().is_some_and(|t| t.starts_with(prefix))
            || self.value.as_deref().is_some_and(|t| t.starts_with(prefix))
    }

    fn describe(&self) -> String {
        format!(
            "{:?} label={:?} value={:?} rect={:?}",
            self.role, self.label, self.value, self.rect
        )
    }
}

/// あるフレームの測定結果
pub struct Measured {
    nodes: Vec<Node>,
    focused: Option<Node>,
    /// 描画された文字（全文）と色
    texts: Vec<(String, egui::Color32)>,
    /// そのフレームで描画したもの（図形すべて）
    #[cfg(feature = "self-screenshot")]
    shapes: Vec<egui::epaint::ClippedShape>,
}

/// 図形から文字と色を集める（`Shape::Vec` は再帰でたどる）
///
/// 色の決め方は epaint の tessellator と同じ: `override_text_color`、なければ先頭セクションの色、
/// それが `PLACEHOLDER` なら `fallback_color`（セクションが空のときも `fallback_color`）。
fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Color32)>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_texts(s, out)),
        egui::Shape::Text(t) => {
            let color = t.override_text_color.unwrap_or_else(|| {
                match t.galley.job.sections.first().map(|s| s.format.color) {
                    Some(c) if c != egui::Color32::PLACEHOLDER => c,
                    _ => t.fallback_color,
                }
            });
            out.push((t.galley.text().to_string(), color));
        }
        _ => {}
    }
}

/// 2つの測定結果を比べるための口（自己スクリーンショットのテスト UI-039 用）
#[cfg(feature = "self-screenshot")]
impl Measured {
    /// 矩形を持つすべてのノード（ロール・文字・位置の順に並べたもの）
    ///
    /// 2つのフレームの測定結果をノード単位で比べるために使う。並び順は、ツリーの出力順に依らず決まる。
    pub fn sorted_nodes(&self) -> Vec<Node> {
        let mut nodes = self.nodes.clone();
        nodes.sort_by(|a, b| {
            format!("{:?}", a.role)
                .cmp(&format!("{:?}", b.role))
                .then_with(|| a.label.cmp(&b.label))
                .then_with(|| a.value.cmp(&b.value))
                .then_with(|| a.rect.min.y.total_cmp(&b.rect.min.y))
                .then_with(|| a.rect.min.x.total_cmp(&b.rect.min.x))
        });
        nodes
    }

    /// そのフレームで描画した図形すべて（出力の順）
    pub fn shapes(&self) -> &[egui::epaint::ClippedShape] {
        &self.shapes
    }
}

impl Measured {
    /// 指定ロールのノードをすべて返す
    pub fn all(&self, role: Role) -> Vec<&Node> {
        self.nodes.iter().filter(|n| n.role == role).collect()
    }

    /// キーボードのフォーカスを持つウィジェットのノード（どのウィジェットにもなければ None）
    pub fn focused(&self) -> Option<&Node> {
        self.focused.as_ref()
    }

    /// 指定ロールで、文字が完全一致するノードの数
    pub fn count(&self, role: Role, text: &str) -> usize {
        self.nodes
            .iter()
            .filter(|n| n.role == role && n.text_is(text))
            .count()
    }

    fn unique(&self, role: Role, query: &str, hit: impl Fn(&Node) -> bool) -> egui::Rect {
        let hits: Vec<&Node> = self
            .nodes
            .iter()
            .filter(|n| n.role == role && hit(n))
            .collect();
        match hits.as_slice() {
            [one] => one.rect,
            _ => {
                let same_role: Vec<String> = self
                    .all(role)
                    .iter()
                    .map(|n| format!("    {}", n.describe()))
                    .collect();
                panic!(
                    "{role:?} {query:?} に一致するノードが {} 個ある（ちょうど1個のはず）。\n  一致: {:#?}\n  同じロールのノード:\n{}",
                    hits.len(),
                    hits.iter().map(|n| n.describe()).collect::<Vec<_>>(),
                    same_role.join("\n")
                );
            }
        }
    }

    /// 文字が完全一致するノードの矩形（ちょうど1個でなければパニック）
    pub fn rect(&self, role: Role, text: &str) -> egui::Rect {
        self.unique(role, text, |n| n.text_is(text))
    }

    /// 文字が `prefix` で始まるノードの矩形（ちょうど1個でなければパニック）
    pub fn rect_starting_with(&self, role: Role, prefix: &str) -> egui::Rect {
        self.unique(role, &format!("{prefix}…"), |n| {
            n.text_starts_with(prefix)
        })
    }

    pub fn button(&self, text: &str) -> egui::Rect {
        self.rect(Role::Button, text)
    }

    pub fn label(&self, text: &str) -> egui::Rect {
        self.rect(Role::Label, text)
    }

    pub fn label_starting_with(&self, prefix: &str) -> egui::Rect {
        self.rect_starting_with(Role::Label, prefix)
    }

    /// 文字が `prefix` で始まる Label の文字全体（ちょうど1個でなければパニック）
    pub fn label_text_starting_with(&self, prefix: &str) -> String {
        let hits: Vec<&Node> = self
            .nodes
            .iter()
            .filter(|n| n.role == Role::Label && n.text_starts_with(prefix))
            .collect();
        match hits.as_slice() {
            [one] => one
                .value
                .clone()
                .or_else(|| one.label.clone())
                .unwrap_or_default(),
            _ => panic!(
                "Label {prefix:?}… に一致するノードが {} 個ある。Label 一覧:\n{}",
                hits.len(),
                self.all(Role::Label)
                    .iter()
                    .map(|n| format!("    {}", n.describe()))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        }
    }

    /// 文字が完全一致する描画テキストの色（ちょうど1個でなければパニック）
    pub fn text_color(&self, text: &str) -> egui::Color32 {
        let hits: Vec<egui::Color32> = self
            .texts
            .iter()
            .filter(|(t, _)| t == text)
            .map(|(_, c)| *c)
            .collect();
        match hits.as_slice() {
            [one] => *one,
            _ => panic!(
                "描画テキスト {text:?} に一致するものが {} 個ある（ちょうど1個のはず）。\n  描画されたテキスト一覧:\n{}",
                hits.len(),
                self.texts
                    .iter()
                    .map(|(t, c)| format!("    {t:?} color={c:?}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        }
    }

    /// ステータスバーの Label（文字がちょうど `Status:`）
    ///
    /// 進捗画面にある `Status: <メッセージ>` の Label とは別物。
    pub fn status(&self) -> egui::Rect {
        self.label("Status:")
    }

    /// 縦位置 `y` を縦範囲に含む ScrollBar の矩形すべて
    ///
    /// ScrollBar のノードは、スクロール領域の見えている範囲と同じ高さを持つ。
    /// 内容が収まらずスクロールバーを表示している領域にしかノードはない。
    pub fn scroll_bars_around(&self, y: f32) -> Vec<egui::Rect> {
        self.all(Role::ScrollBar)
            .into_iter()
            .map(|n| n.rect)
            .filter(|r| r.min.y <= y && y <= r.max.y)
            .collect()
    }

    /// 縦位置 `y` を縦範囲に含む ScrollBar のうち、高さが最小のものの矩形（なければパニック）
    pub fn scroll_view_around(&self, y: f32) -> egui::Rect {
        self.scroll_bars_around(y)
            .into_iter()
            .min_by(|a, b| a.height().total_cmp(&b.height()))
            .unwrap_or_else(|| {
                panic!(
                    "縦位置 {y} を含む ScrollBar がない。ScrollBar 一覧:\n{}",
                    self.all(Role::ScrollBar)
                        .iter()
                        .map(|n| format!("    {}", n.describe()))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            })
    }
}

/// 1つの egui::Context とウィンドウ矩形を持つ測定器
pub struct Probe {
    ctx: egui::Context,
    window: egui::Rect,
    /// これまでのフレームが出した、ルートのビューポートへの画面の保存要求の数
    #[cfg(feature = "self-screenshot")]
    screenshots: usize,
}

impl Probe {
    /// 本番ウィンドウの初期サイズ（`default_window_rect()`）の測定器
    pub fn new() -> Self {
        Self::with_window(default_window_rect())
    }

    pub fn with_window(window: egui::Rect) -> Self {
        let ctx = egui::Context::default();
        setup_gui_appearance(&ctx);
        ctx.enable_accesskit();
        Self {
            ctx,
            window,
            #[cfg(feature = "self-screenshot")]
            screenshots: 0,
        }
    }

    /// 表示倍率（1 ポイントあたりのピクセル数。既定は 1.0）を指定する
    ///
    /// ウィンドウ矩形や測定値の単位（ポイント）は変わらない。変わるのは、egui が位置を
    /// ピクセルの境界に丸めるときの刻みで、ちょうど収まる配置では端数の出方が変わる。
    pub fn with_pixels_per_point(self, pixels_per_point: f32) -> Self {
        self.ctx.set_pixels_per_point(pixels_per_point);
        self
    }

    /// 測定器のウィンドウ矩形
    pub fn window(&self) -> egui::Rect {
        self.window
    }

    /// 1フレーム実行し、そのフレームのノードを返す（描画しないのでテクスチャ差分は捨てる）
    fn run(&mut self, app: &mut ZoomDownloaderApp, events: Vec<egui::Event>) -> Measured {
        let raw_input = egui::RawInput {
            screen_rect: Some(self.window),
            events,
            ..Default::default()
        };
        let output = run_frame(&self.ctx, app, raw_input);
        let update = output
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("accesskit の更新がない（enable_accesskit が効いていない）");
        let to_node = |n: &egui::accesskit::Node| {
            let b = n.bounds()?;
            Some(Node {
                role: n.role(),
                label: n.label().map(str::to_string),
                value: n.value().map(str::to_string),
                rect: egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                ),
                disabled: n.is_disabled(),
            })
        };
        let nodes = update
            .nodes
            .iter()
            .filter_map(|(_, n)| to_node(n))
            .collect();
        // どのウィジェットにもフォーカスがないとき、egui はツリーの根をフォーカスの持ち主として報告する
        let root = update.tree.as_ref().map(|tree| tree.root);
        let focused = update
            .nodes
            .iter()
            .find(|(id, _)| *id == update.focus && Some(*id) != root)
            .and_then(|(_, n)| to_node(n));
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        #[cfg(feature = "self-screenshot")]
        self.count_screenshots(&output);
        let measured = Measured {
            nodes,
            focused,
            texts,
            #[cfg(feature = "self-screenshot")]
            shapes: output.shapes.clone(),
        };
        output.drop_without_applying_deltas();
        measured
    }

    /// `n` フレーム実行して、最後のフレームのノードを返す
    ///
    /// スクロール位置（ログの末尾への追従）とスクロールバーの表示のアニメーションは前のフレームに
    /// 依存するので、状態ごとに4フレーム以上回すこと。
    pub fn frames(&mut self, app: &mut ZoomDownloaderApp, n: usize) -> Measured {
        assert!(n >= 1);
        for _ in 0..n - 1 {
            self.run(app, vec![]);
        }
        self.run(app, vec![])
    }

    /// ポインタを `pos` に置いて押し、離す（各操作を別フレームで送る）。離したフレームのノードを返す
    pub fn click(&mut self, app: &mut ZoomDownloaderApp, pos: egui::Pos2) -> Measured {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.run(app, vec![egui::Event::PointerMoved(pos)]);
        self.run(app, vec![button(true)]);
        self.run(app, vec![button(false)])
    }

    /// 1フレームの中でキー `key` を押して離し、そのフレームのノードを返す
    ///
    /// Windows の Ctrl は、egui では `ctrl` と `command` の両方が立った `modifiers` になる。
    pub fn key(
        &mut self,
        app: &mut ZoomDownloaderApp,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) -> Measured {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.run(app, vec![event(true), event(false)])
    }

    /// 文字 `text` を1フレームで入力し（`Event::Text`）、そのフレームのノードを返す
    pub fn type_text(&mut self, app: &mut ZoomDownloaderApp, text: &str) -> Measured {
        self.run(app, vec![egui::Event::Text(text.to_string())])
    }

    /// ポインタを `pos` に置いたまま `frames` フレーム進め、最後のフレームのノードを返す
    ///
    /// 時刻は1フレームにつき 1/60 秒進む（入力に時刻を指定していないため）。ツールチップは
    /// ポインタが止まってから 0.5 秒ほどで出るので、それを見るには 30 フレームより多く進める。
    pub fn hover(
        &mut self,
        app: &mut ZoomDownloaderApp,
        pos: egui::Pos2,
        frames: usize,
    ) -> Measured {
        self.run(app, vec![egui::Event::PointerMoved(pos)]);
        self.frames(app, frames)
    }

    /// ポインタを `pos` に置き、ホイールで下へスクロールするフレームを `steps` 回送る
    pub fn scroll_down(
        &mut self,
        app: &mut ZoomDownloaderApp,
        pos: egui::Pos2,
        steps: usize,
    ) -> Measured {
        self.run(app, vec![egui::Event::PointerMoved(pos)]);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        for _ in 0..steps {
            self.run(app, vec![wheel.clone()]);
        }
        self.frames(app, 4)
    }
}

/// 自己スクリーンショットのプラグインを測定器の Context に入れて確かめるための口（UI-039 用）
#[cfg(feature = "self-screenshot")]
impl Probe {
    /// 測定に使う egui::Context（プラグインの登録など、最初のフレームの前に設定するため）
    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// これまでのフレームが出した、ルートのビューポートへの画面の保存要求の数
    pub fn screenshots(&self) -> usize {
        self.screenshots
    }

    fn count_screenshots(&mut self, output: &egui::FullOutput) {
        if let Some(root) = output.viewport_output.get(&egui::ViewportId::ROOT) {
            self.screenshots += root
                .commands
                .iter()
                .filter(|c| matches!(c, egui::ViewportCommand::Screenshot(_)))
                .count();
        }
    }
}

/// ウィンドウの中に収まっていることを検証する
pub fn assert_inside(window: egui::Rect, rect: egui::Rect, name: &str) {
    assert!(
        window.contains_rect(rect),
        "{name} がウィンドウの外にはみ出している: {name} = {rect:?}、ウィンドウ = {window:?}"
    );
}

/// `upper` の下端が `lower` の上端以上に上にあること（重ならないこと）を検証する
pub fn assert_above(upper: egui::Rect, upper_name: &str, lower: egui::Rect, lower_name: &str) {
    assert!(
        upper.max.y <= lower.min.y,
        "{upper_name} が {lower_name} に重なっている: {upper_name} の下端 {} > {lower_name} の上端 {}",
        upper.max.y,
        lower.min.y
    );
}
