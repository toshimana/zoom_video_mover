//! Windows環境でのコンソールエンコーディングを設定する
//!
//! 事前条件:
//! - Windows環境で実行されている
//! - Windows API が利用可能である
//!
//! 事後条件:
//! - 成功時: コンソールのコードページがUTF-8(65001)に設定される
//! - 失敗時: 何もしない（エラーは無視される）
//!
//! 不変条件:
//! - この関数はWindows以外の環境では何もしない

#[cfg(windows)]
pub fn setup_console_encoding() {
    use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows::Win32::System::Console::{
        GetStdHandle, SetConsoleCP, SetConsoleOutputCP, STD_OUTPUT_HANDLE,
    };

    unsafe {
        // UTF-8 code page (65001) を設定
        let _ = SetConsoleOutputCP(65001);
        let _ = SetConsoleCP(65001);

        // コンソールハンドルを取得してUTF-8モードを有効化
        match GetStdHandle(STD_OUTPUT_HANDLE) {
            Ok(handle) => {
                if handle != INVALID_HANDLE_VALUE {
                    // Windows 10 version 1903以降でサポートされているUTF-8モード
                    // コンソールの出力をUTF-8として処理するように設定
                    // 現在は基本的なコードページ設定のみ実装
                }
            }
            Err(_) => {
                // ハンドル取得に失敗した場合は何もしない
                // コードページ設定は既に実行済み
            }
        }
    }
}

/// Windows以外の環境でのコンソールエンコーディング設定（何もしない）
///
/// 事前条件:
/// - Windows以外の環境で実行されている
///
/// 事後条件:
/// - 何もしない（通常、Unix系システムはUTF-8がデフォルト）
#[cfg(not(windows))]
pub fn setup_console_encoding() {
    // Windows以外では何もしない
}

/// Windows環境での日本語コンソール出力をサポートする関数（改行付き）
///
/// 事前条件:
/// - text は有効なUTF-8文字列である
/// - setup_console_encoding() が事前に呼び出されている（推奨）
///
/// 事後条件:
/// - 成功時: テキストが改行付きで適切にコンソールに出力される
/// - Windows環境では標準出力バッファがフラッシュされる
/// - 失敗時: 出力は部分的に行われる可能性がある
pub fn println_japanese(text: &str) {
    #[cfg(windows)]
    {
        // Windows環境では、UTF-8エンコーディングで出力
        // flush()を追加してバッファリング問題を回避
        use std::io::{self, Write};
        println!("{}", text);
        let _ = io::stdout().flush();
    }

    #[cfg(not(windows))]
    {
        // その他の環境では通常通り出力
        println!("{}", text);
    }
}
