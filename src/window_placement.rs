//! 起動時にウィンドウをモニターの作業領域（タスクバーを除いた範囲）に収める
//!
//! 既定のウィンドウの大きさ（[`crate::gui::DEFAULT_WINDOW_SIZE`]）は、小さい画面や
//! 表示倍率の大きい画面では下端がタスクバーに隠れる。eframe は大きさをモニター全体までしか
//! 縮めず、タスクバーの分を引かないため、ウィンドウを作った直後（表示する前）に直す。
//!
//! - [`fit_rect`] は、直した後の矩形を計算する純粋関数（物理ピクセル）
//! - [`fit_to_work_area`] は、Windows でウィンドウの大きさと位置を直す（Windows 以外では何もしない）

/// 画面上の矩形（物理ピクセル。`right` と `bottom` は含まない）
///
/// 不変条件:
/// - なし（幅や高さが 0 以下の値も表せる。扱いは各関数の事前条件に従う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// ウィンドウの矩形を作業領域に収めた矩形を計算する
///
/// 各軸で、長さを `min(ウィンドウの長さ, 作業領域の長さ)` にし、開始位置を
/// `[作業領域の開始, 作業領域の終了 − 長さ]` に収める。はみ出した分だけ動かし、
/// 収まっている軸は動かさない。
///
/// 副作用:
/// - なし（純粋関数）
///
/// 事前条件:
/// - なし（どんな値でもパニック・オーバーフローしない。内部は i64 で計算する）
///
/// 事後条件:
/// - `work` または `window` の幅か高さが 0 以下なら `None`（何もしない）
/// - `window` が `work` の中に収まっていれば `None`
/// - それ以外は `Some(r)`。`r` は `work` の中にあり、`fit_rect(r, work) == None`
///
/// 不変条件:
/// - 入力は変更されない
pub fn fit_rect(window: PixelRect, work: PixelRect) -> Option<PixelRect> {
    let (left, right) = fit_axis(window.left, window.right, work.left, work.right)?;
    let (top, bottom) = fit_axis(window.top, window.bottom, work.top, work.bottom)?;
    let fitted = PixelRect {
        left,
        top,
        right,
        bottom,
    };
    if fitted == window {
        return None;
    }
    debug_assert!(
        fitted.left >= work.left
            && fitted.top >= work.top
            && fitted.right <= work.right
            && fitted.bottom <= work.bottom,
        "fitted rect must be inside the work area"
    );
    Some(fitted)
}

/// 1 つの軸で、区間 `[start, end)` を `[work_start, work_end)` に収める
///
/// 副作用:
/// - なし（純粋関数）
///
/// 事前条件:
/// - なし（どんな値でもオーバーフローしない。i64 で計算する）
///
/// 事後条件:
/// - どちらかの長さが 0 以下なら `None`
/// - それ以外は `Some((s, e))`。`e − s = min(長さ, 作業領域の長さ)`、
///   `s` は `start` を `[work_start, work_end − (e − s)]` に収めた値で、結果は作業領域の中にある
///   （作業領域の中の値なので i32 に収まる）
fn fit_axis(start: i32, end: i32, work_start: i32, work_end: i32) -> Option<(i32, i32)> {
    let (start, end) = (i64::from(start), i64::from(end));
    let (work_start, work_end) = (i64::from(work_start), i64::from(work_end));
    let len = end - start;
    let work_len = work_end - work_start;
    if len <= 0 || work_len <= 0 {
        return None;
    }
    let new_len = len.min(work_len);
    let new_start = start.clamp(work_start, work_end - new_len);
    let new_end = new_start + new_len;
    // 結果は [work_start, work_end] の中にあるので、i32 への変換は失敗しない
    Some((i32::try_from(new_start).ok()?, i32::try_from(new_end).ok()?))
}

/// ウィンドウをそのモニターの作業領域に収める（Windows のみ）
///
/// 副作用:
/// - Windows: ウィンドウの外枠が作業領域からはみ出していれば、`SetWindowPos` で大きさと位置を
///   変える（Z オーダーとアクティブ状態は変えず、表示もしない）。結果を `log` に出す
/// - Windows 以外: なし
///
/// 事前条件:
/// - `window` はこのスレッドで作られたウィンドウのハンドルを返す（eframe の `CreationContext` 等）
/// - 全画面表示（枠なし）のウィンドウには呼ばない（判定しないので、作業領域の大きさに縮めてしまう）
///
/// 事後条件:
/// - Win32 のハンドルが取れない、最大化・最小化されている、または API が失敗したときは何もしない
/// - それ以外で、はみ出していれば外枠が [`fit_rect`] の結果になる
/// - 外枠（`GetWindowRect` の矩形）は見えないリサイズ枠（左右と下に数 px）を含み、これを補正しない。
///   そのため、収めた後の見える枠は作業領域の端より数 px 内側になり、見える枠が収まっていても
///   見えない枠が作業領域を越えていれば数 px 動く（控えめな側に倒れるだけ）
///
/// 不変条件:
/// - パニックしない（失敗しても起動を止めない）
pub fn fit_to_work_area(window: &impl raw_window_handle::HasWindowHandle) {
    #[cfg(windows)]
    {
        use raw_window_handle::RawWindowHandle;
        use windows::Win32::Foundation::HWND;

        let hwnd = match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as *mut core::ffi::c_void),
            _ => {
                log::debug!("window placement: skipped (no Win32 window handle)");
                return;
            }
        };
        if let Err(e) = fit_hwnd(hwnd) {
            log::warn!("window placement: failed: {}", e);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
    }
}

/// HWND のウィンドウを、最も近いモニターの作業領域に収める（[`fit_to_work_area`] の Win32 部分）
///
/// 副作用:
/// - はみ出していれば `SetWindowPos` で大きさと位置を変える（Z オーダー・アクティブ状態・表示は変えない）
/// - 結果を `log::debug!` に出す
///
/// 事前条件:
/// - `hwnd` は有効なトップレベルのウィンドウ
///
/// 事後条件:
/// - 最大化・最小化されていれば何もせず `Ok(None)`
/// - はみ出していなければ何もせず `Ok(None)`
/// - はみ出していれば外枠を [`fit_rect`] の結果にして `Ok(Some(その矩形))`
/// - API が失敗したら `Err`（それまでに変更はしていない。`SetWindowPos` 自体の失敗を除く）
#[cfg(windows)]
fn fit_hwnd(hwnd: windows::Win32::Foundation::HWND) -> windows::core::Result<Option<PixelRect>> {
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsZoomed, SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
    };

    // SAFETY: hwnd は呼び出し元が渡す有効なウィンドウ。状態を読むだけ。
    let (zoomed, iconic) = unsafe { (IsZoomed(hwnd).as_bool(), IsIconic(hwnd).as_bool()) };
    if zoomed || iconic {
        log::debug!("window placement: skipped (maximized or minimized)");
        return Ok(None);
    }

    let (window, work) = window_and_work_rects(hwnd)?;
    let Some(fitted) = fit_rect(window, work) else {
        log::debug!(
            "window placement: no change (window {:?}, work area {:?})",
            window,
            work
        );
        return Ok(None);
    };

    // SAFETY: hwnd は有効なウィンドウ。fitted は作業領域の中の矩形なので幅・高さは正で i32 に収まる。
    // SWP_NOZORDER 等で Z オーダーとアクティブ状態を変えない。SWP_SHOWWINDOW は付けないので表示しない。
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            fitted.left,
            fitted.top,
            fitted.right.saturating_sub(fitted.left),
            fitted.bottom.saturating_sub(fitted.top),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )
    }?;
    log::debug!(
        "window placement: fitted {:?} -> {:?} (work area {:?})",
        window,
        fitted,
        work
    );
    Ok(Some(fitted))
}

/// ウィンドウの外枠の矩形と、そのウィンドウに最も近いモニターの作業領域を読む
///
/// 副作用:
/// - なし（Win32 の状態を読むだけ）
///
/// 事前条件:
/// - `hwnd` は有効なトップレベルのウィンドウ
///
/// 事後条件:
/// - 成功時: `Ok((ウィンドウの外枠, 作業領域))`（どちらも物理ピクセル。モニターは
///   `MONITOR_DEFAULTTONEAREST` で選ぶ）。外枠は見えないリサイズ枠（左右と下に数 px）を含む
/// - `GetWindowRect` が失敗したらそのエラー、`GetMonitorInfoW` が失敗したら `E_FAIL` の `Err`
#[cfg(windows)]
fn window_and_work_rects(
    hwnd: windows::Win32::Foundation::HWND,
) -> windows::core::Result<(PixelRect, PixelRect)> {
    use windows::Win32::Foundation::{E_FAIL, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let mut window_rect = RECT::default();
    // GetWindowRect の矩形は、見えないリサイズ枠（左右と下に数 px）を含む。補正しない
    // （収めた後の見える枠が作業領域の端より数 px 内側になるだけで、控えめな側に倒れる）。
    // SAFETY: hwnd は有効なウィンドウ。window_rect は書き込み可能な RECT。
    unsafe { GetWindowRect(hwnd, &mut window_rect) }?;

    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: hwnd は有効なウィンドウ。MONITOR_DEFAULTTONEAREST なので常にモニターが返る
    // （返らなくても GetMonitorInfoW が失敗するだけ）。info は cbSize を設定済みで書き込み可能。
    let ok = unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info)
    };
    // GetMonitorInfoW は失敗時に last error を設定すると文書化されていないため、
    // GetLastError からではなく、明示的なエラーを作る。
    if !ok.as_bool() {
        return Err(windows::core::Error::new(E_FAIL, "GetMonitorInfoW failed"));
    }
    Ok((to_pixel_rect(window_rect), to_pixel_rect(info.rcWork)))
}

/// Win32 の `RECT` を [`PixelRect`] に変換する
///
/// 副作用:
/// - なし（純粋関数）
///
/// 事前条件:
/// - なし
///
/// 事後条件:
/// - 4 辺の値がそのまま写される
#[cfg(windows)]
fn to_pixel_rect(r: windows::Win32::Foundation::RECT) -> PixelRect {
    PixelRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> PixelRect {
        PixelRect {
            left,
            top,
            right,
            bottom,
        }
    }

    /// `inner` が `outer` の中にあるか（テスト用。fit_rect とは独立に判定する）
    fn contains(outer: PixelRect, inner: PixelRect) -> bool {
        inner.left >= outer.left
            && inner.top >= outer.top
            && inner.right <= outer.right
            && inner.bottom <= outer.bottom
    }

    fn width(r: PixelRect) -> i64 {
        i64::from(r.right) - i64::from(r.left)
    }

    fn height(r: PixelRect) -> i64 {
        i64::from(r.bottom) - i64::from(r.top)
    }

    const WORK: PixelRect = PixelRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    // ---- A. fit_rect の単体テスト ----

    #[test]
    fn inside_returns_none() {
        assert_eq!(fit_rect(rect(100, 100, 920, 900), WORK), None);
    }

    #[test]
    fn equal_to_work_area_returns_none() {
        assert_eq!(fit_rect(WORK, WORK), None);
    }

    #[test]
    fn overflow_bottom_moves_up_keeping_size() {
        let w = rect(100, 500, 920, 1300);
        assert_eq!(fit_rect(w, WORK), Some(rect(100, 240, 920, 1040)));
    }

    #[test]
    fn overflow_right_moves_left_keeping_size() {
        let w = rect(1500, 100, 2320, 900);
        assert_eq!(fit_rect(w, WORK), Some(rect(1100, 100, 1920, 900)));
    }

    #[test]
    fn overflow_top_left_moves_down_right_keeping_size() {
        let w = rect(-50, -30, 770, 770);
        assert_eq!(fit_rect(w, WORK), Some(rect(0, 0, 820, 800)));
    }

    #[test]
    fn taller_than_work_area_shrinks_height_to_work_area() {
        let w = rect(100, 50, 920, 1250);
        assert_eq!(fit_rect(w, WORK), Some(rect(100, 0, 920, 1040)));
    }

    #[test]
    fn wider_than_work_area_shrinks_width_to_work_area() {
        let w = rect(-100, 100, 2100, 900);
        assert_eq!(fit_rect(w, WORK), Some(rect(0, 100, 1920, 900)));
    }

    #[test]
    fn larger_than_work_area_in_both_axes_becomes_work_area() {
        let w = rect(-100, -100, 3000, 3000);
        assert_eq!(fit_rect(w, WORK), Some(WORK));
    }

    #[test]
    fn negative_origin_monitor() {
        let work = rect(-1920, 0, 0, 1040);
        // 収まっている
        assert_eq!(fit_rect(rect(-1800, 100, -980, 900), work), None);
        // 右（原点側）と下にはみ出す
        assert_eq!(
            fit_rect(rect(-500, 600, 320, 1400), work),
            Some(rect(-820, 240, 0, 1040))
        );
        // 左にはみ出す
        assert_eq!(
            fit_rect(rect(-2000, 100, -1180, 900), work),
            Some(rect(-1920, 100, -1100, 900))
        );
    }

    #[test]
    fn empty_work_area_returns_none() {
        let w = rect(100, 100, 920, 900);
        assert_eq!(fit_rect(w, rect(0, 0, 0, 1040)), None);
        assert_eq!(fit_rect(w, rect(0, 0, 1920, 0)), None);
        assert_eq!(fit_rect(w, rect(1920, 0, 0, 1040)), None);
        assert_eq!(fit_rect(w, rect(0, 1040, 1920, 0)), None);
    }

    #[test]
    fn empty_window_returns_none() {
        assert_eq!(fit_rect(rect(100, 100, 100, 5000), WORK), None);
        assert_eq!(fit_rect(rect(100, 100, 5000, 100), WORK), None);
        assert_eq!(fit_rect(rect(5000, 100, 100, 900), WORK), None);
        assert_eq!(fit_rect(rect(100, 5000, 900, 100), WORK), None);
    }

    #[test]
    fn extreme_values_do_not_panic() {
        let full = rect(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert_eq!(fit_rect(full, WORK), Some(WORK));
        assert_eq!(fit_rect(WORK, full), None);
        assert_eq!(fit_rect(full, full), None);
        assert_eq!(
            fit_rect(rect(i32::MAX - 10, i32::MAX - 10, i32::MAX, i32::MAX), WORK),
            Some(rect(1910, 1030, 1920, 1040))
        );
        assert_eq!(
            fit_rect(rect(i32::MIN, i32::MIN, i32::MIN + 10, i32::MIN + 10), WORK),
            Some(rect(0, 0, 10, 10))
        );
        assert_eq!(
            fit_rect(WORK, rect(i32::MAX - 10, i32::MAX - 10, i32::MAX, i32::MAX)),
            Some(rect(i32::MAX - 10, i32::MAX - 10, i32::MAX, i32::MAX))
        );
        let inverted = rect(i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        assert_eq!(fit_rect(inverted, WORK), None);
        assert_eq!(fit_rect(WORK, inverted), None);
        assert_eq!(fit_rect(inverted, inverted), None);
    }

    /// フル HD・150% の想定: 高さ 1030 は作業領域（1032）に収まるので、上へ 48 動く
    #[test]
    fn full_hd_150_percent_example() {
        let work = rect(0, 0, 1920, 1032);
        let w = rect(100, 50, 1346, 1080);
        assert_eq!(fit_rect(w, work), Some(rect(100, 2, 1346, 1032)));
    }

    /// 作業領域より高いウィンドウは、高さが作業領域の高さになり、上端が作業領域の上端になる
    #[test]
    fn taller_window_on_4k_example() {
        let work = rect(0, 0, 3840, 2112);
        let w = rect(200, 100, 1036, 2500);
        assert_eq!(fit_rect(w, work), Some(rect(200, 0, 1036, 2112)));
    }

    // ---- B. 性質テスト ----

    /// 長さが正の区間 (start, end)。小さい範囲と i32 の全域を混ぜる
    fn positive_axis() -> impl Strategy<Value = (i32, i32)> {
        prop_oneof![
            (-5000i32..5000, 1i32..5000).prop_map(|(s, len)| (s, s + len)),
            (any::<i32>(), any::<i32>())
                .prop_filter("length must be positive", |(a, b)| a != b)
                .prop_map(|(a, b)| (a.min(b), a.max(b))),
        ]
    }

    fn positive_rect() -> impl Strategy<Value = PixelRect> {
        (positive_axis(), positive_axis()).prop_map(|((l, r), (t, b))| rect(l, t, r, b))
    }

    fn any_rect() -> impl Strategy<Value = PixelRect> {
        (any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>())
            .prop_map(|(l, t, r, b)| rect(l, t, r, b))
    }

    proptest! {
        #[test]
        fn prop_result_fits_in_work_area(w in positive_rect(), work in positive_rect()) {
            let fitted = fit_rect(w, work);
            let r = fitted.unwrap_or(w);

            prop_assert!(contains(work, r), "r={:?} work={:?}", r, work);
            prop_assert_eq!(fit_rect(r, work), None);
            prop_assert_eq!(width(r), width(w).min(width(work)));
            prop_assert_eq!(height(r), height(w).min(height(work)));
            if w.left >= work.left && w.right <= work.right {
                prop_assert_eq!(r.left, w.left);
            }
            if w.top >= work.top && w.bottom <= work.bottom {
                prop_assert_eq!(r.top, w.top);
            }
            prop_assert_eq!(fitted.is_none(), contains(work, w));
        }

        #[test]
        fn prop_never_panics(w in any_rect(), work in any_rect()) {
            let _ = fit_rect(w, work);
        }
    }

    // ---- C. Windows の実ウィンドウ（非表示）での確認 ----

    #[cfg(windows)]
    mod win32 {
        use super::super::*;
        use super::contains;
        use raw_window_handle::{
            HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
        };
        use std::num::NonZeroIsize;
        use windows::core::w;
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetWindowRect, IsIconic, IsZoomed, WINDOW_EX_STYLE,
            WINDOW_STYLE, WS_MAXIMIZE, WS_MINIMIZE, WS_OVERLAPPEDWINDOW,
        };

        /// テスト用の非表示のウィンドウ。Drop で必ず破棄する
        struct TestWindow(HWND);

        impl TestWindow {
            /// 非表示のウィンドウを作る（`WS_VISIBLE` を付けず、`ShowWindow` も呼ばない）
            fn create(style: WINDOW_STYLE, x: i32, y: i32, w: i32, h: i32) -> Option<Self> {
                // SAFETY: 引数はすべて有効な値（システムクラス "STATIC"、親・メニューなし）。
                // 作ったウィンドウは Drop で破棄する。
                let hwnd = unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        w!("STATIC"),
                        w!("window_placement test"),
                        style,
                        x,
                        y,
                        w,
                        h,
                        None,
                        None,
                        None,
                        None,
                    )
                };
                match hwnd {
                    Ok(hwnd) if !hwnd.0.is_null() => Some(Self(hwnd)),
                    Ok(_) => {
                        eprintln!("skip: CreateWindowExW returned a null handle");
                        None
                    }
                    Err(e) => {
                        eprintln!("skip: CreateWindowExW failed: {}", e);
                        None
                    }
                }
            }

            fn rect(&self) -> PixelRect {
                let mut r = RECT::default();
                // SAFETY: self.0 はこのテストで作った有効なウィンドウ。r は書き込み可能。
                unsafe { GetWindowRect(self.0, &mut r) }.expect("GetWindowRect");
                to_pixel_rect(r)
            }

            fn work_area(&self) -> PixelRect {
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                // SAFETY: self.0 は有効なウィンドウ。info は cbSize を設定済みで書き込み可能。
                let ok = unsafe {
                    let monitor = MonitorFromWindow(self.0, MONITOR_DEFAULTTONEAREST);
                    GetMonitorInfoW(monitor, &mut info)
                };
                assert!(ok.as_bool(), "GetMonitorInfoW");
                to_pixel_rect(info.rcWork)
            }
        }

        impl Drop for TestWindow {
            fn drop(&mut self) {
                // SAFETY: self.0 はこのテストで作り、まだ破棄していないウィンドウ。
                let _ = unsafe { DestroyWindow(self.0) };
            }
        }

        impl HasWindowHandle for TestWindow {
            fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
                let hwnd = NonZeroIsize::new(self.0 .0 as isize).ok_or(HandleError::Unavailable)?;
                let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
                // SAFETY: ハンドルは self が生きている間（Drop で破棄するまで）有効。
                Ok(unsafe { WindowHandle::borrow_raw(raw) })
            }
        }

        /// 主モニター（(0,0) を含む）の作業領域を、小さな仮のウィンドウで調べる
        fn primary_work_area() -> Option<PixelRect> {
            TestWindow::create(WS_OVERLAPPEDWINDOW, 0, 0, 100, 100).map(|w| w.work_area())
        }

        /// (1) 作業領域より高いウィンドウは、作業領域の中に収まり、fit_rect の結果と同じになる
        #[test]
        fn taller_than_work_area_is_fitted() {
            let Some(work) = primary_work_area() else {
                return;
            };
            let requested_h = (work.bottom - work.top) + 500;
            let Some(window) = TestWindow::create(
                WS_OVERLAPPEDWINDOW,
                work.left + 10,
                work.top + 10,
                400,
                requested_h,
            ) else {
                return;
            };
            let work = window.work_area();
            let before = window.rect();
            if contains(work, before) {
                eprintln!(
                    "skip: created window {:?} does not overflow work area {:?}",
                    before, work
                );
                return;
            }

            fit_to_work_area(&window);

            let after = window.rect();
            assert!(
                contains(work, after),
                "after={:?} work={:?} before={:?}",
                after,
                work,
                before
            );
            assert_eq!(fit_rect(before, work), Some(after));
        }

        /// (2) 作業領域より小さく、右下にはみ出しているウィンドウは、大きさを保って中に動く
        #[test]
        fn overflowing_bottom_right_is_moved_inside() {
            let Some(work) = primary_work_area() else {
                return;
            };
            let (w, h) = (400, 300);
            let Some(window) = TestWindow::create(
                WS_OVERLAPPEDWINDOW,
                work.right - 200,
                work.bottom - 150,
                w,
                h,
            ) else {
                return;
            };
            let work = window.work_area();
            let before = window.rect();
            if contains(work, before)
                || i64::from(before.right - before.left) > i64::from(work.right - work.left)
                || i64::from(before.bottom - before.top) > i64::from(work.bottom - work.top)
            {
                eprintln!(
                    "skip: precondition not met (window {:?}, work area {:?})",
                    before, work
                );
                return;
            }

            fit_to_work_area(&window);

            let after = window.rect();
            assert!(
                contains(work, after),
                "after={:?} work={:?} before={:?}",
                after,
                work,
                before
            );
            assert_eq!(after.right - after.left, before.right - before.left);
            assert_eq!(after.bottom - after.top, before.bottom - before.top);
            assert_eq!(fit_rect(before, work), Some(after));
        }

        /// (3) 収まっているウィンドウは変わらない
        #[test]
        fn window_inside_work_area_is_unchanged() {
            let Some(work) = primary_work_area() else {
                return;
            };
            let Some(window) =
                TestWindow::create(WS_OVERLAPPEDWINDOW, work.left + 50, work.top + 50, 400, 300)
            else {
                return;
            };
            let work = window.work_area();
            let before = window.rect();
            if !contains(work, before) {
                eprintln!(
                    "skip: created window {:?} is not inside work area {:?}",
                    before, work
                );
                return;
            }

            fit_to_work_area(&window);

            assert_eq!(window.rect(), before);
        }

        /// (4) 最大化されたウィンドウは、はみ出していても変えない
        #[test]
        fn maximized_window_is_unchanged() {
            let Some(work) = primary_work_area() else {
                return;
            };
            let Some(window) = TestWindow::create(
                WS_OVERLAPPEDWINDOW | WS_MAXIMIZE,
                work.right - 200,
                work.bottom - 150,
                400,
                300,
            ) else {
                return;
            };
            // SAFETY: window.0 はこのテストで作った有効なウィンドウ。
            if !unsafe { IsZoomed(window.0) }.as_bool() {
                eprintln!("skip: IsZoomed is false for a hidden WS_MAXIMIZE window");
                return;
            }
            let work = window.work_area();
            let before = window.rect();
            if fit_rect(before, work).is_none() {
                eprintln!(
                    "skip: created window {:?} does not overflow work area {:?}",
                    before, work
                );
                return;
            }

            // 最大化されたウィンドウには、OS が SetWindowPos を成功で返しながら矩形を変えないので、
            // 矩形の比較だけでは判定を外しても検出できない。判定で打ち切られたこと
            // （SetWindowPos まで進めば Ok(Some(_)) になる）を戻り値で確かめる。
            let result = fit_hwnd(window.0);
            assert!(matches!(result, Ok(None)), "fit_hwnd returned {:?}", result);

            fit_to_work_area(&window);

            assert_eq!(window.rect(), before);
        }

        /// (5) 最小化されたウィンドウは、はみ出していても変えない
        #[test]
        fn minimized_window_is_unchanged() {
            let Some(work) = primary_work_area() else {
                return;
            };
            let Some(window) = TestWindow::create(
                WS_OVERLAPPEDWINDOW | WS_MINIMIZE,
                work.right - 200,
                work.bottom - 150,
                400,
                300,
            ) else {
                return;
            };
            // SAFETY: window.0 はこのテストで作った有効なウィンドウ。
            if !unsafe { IsIconic(window.0) }.as_bool() {
                eprintln!("skip: IsIconic is false for a hidden WS_MINIMIZE window");
                return;
            }
            let work = window.work_area();
            let before = window.rect();
            if fit_rect(before, work).is_none() {
                eprintln!(
                    "skip: minimized window {:?} does not overflow work area {:?}",
                    before, work
                );
                return;
            }

            // 最小化されたウィンドウの矩形は OS が SetWindowPos で変えないので、
            // 矩形の比較だけでは判定を外しても検出できない。判定で打ち切られたことを戻り値で確かめる。
            let result = fit_hwnd(window.0);
            assert!(matches!(result, Ok(None)), "fit_hwnd returned {:?}", result);

            fit_to_work_area(&window);

            assert_eq!(window.rect(), before);
        }
    }
}
