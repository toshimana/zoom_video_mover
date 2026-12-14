//! GUI自動テスト エントリーポイント

#[path = "gui_tests/app_trace_tests.rs"]
mod app_trace_tests;
#[path = "gui_tests/fixtures.rs"]
mod fixtures;
#[path = "gui_tests/helpers.rs"]
mod helpers;
#[path = "gui_tests/layout.rs"]
mod layout;
#[path = "gui_tests/layout_tests.rs"]
mod layout_tests;
#[path = "gui_tests/screen_tests.rs"]
mod screen_tests;
#[path = "gui_tests/screenshot.rs"]
mod screenshot;
#[path = "gui_tests/screenshot_tests.rs"]
mod screenshot_tests;
#[path = "gui_tests/state_tests.rs"]
mod state_tests;
