//! 各画面（SC002〜SC006）の描画
//!
//! 画面ごとに1ファイルで `ZoomDownloaderApp` の `render_*` メソッドを定義する。
//! 描画中のユーザー操作は `actions` のメソッドを呼び出して処理する。

mod auth;
mod config;
mod error;
mod progress;
mod recordings;
