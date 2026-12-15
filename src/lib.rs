//! Zoom Video Mover ライブラリ - レイヤードアーキテクチャ実装
//!
//! # アーキテクチャ構成
//! - components: ビジネスロジック・コンポーネント層
//! - errors: 統一エラーハンドリング層
//! - messages: GUIとサービス層の間でやり取りするメッセージ型（中立層）
//! - services / services_impl: サービス層（外部依存の抽象と本番実装）
//! - gui: プレゼンテーション層
//! - windows_console: プラットフォーム固有処理層
//! - window_placement: プラットフォーム固有処理層（起動時にウィンドウを作業領域に収める）
//! - self_screenshot: 診断機能（自分の描画結果を PNG に保存する。`self-screenshot` 機能のときだけ含まれる）
//!
//! 依存方向は gui -> services -> components。services は gui に依存しない
//! （両者が使うメッセージ型は messages に置く）。

pub mod components;
pub mod errors;
pub mod gui;
pub mod messages;
#[cfg(feature = "self-screenshot")]
pub mod self_screenshot;
pub mod services;
pub mod services_impl;
pub mod window_placement;
pub mod windows_console;

// 公開API
pub use components::api::{
    MeetingRecording, MeetingSummaryResponse, RecordingFile, RecordingFileType,
    RecordingSearchResponse, SummaryDetail,
};
pub use components::auth::{AuthToken, OAuthConfig};
pub use errors::{AppError, AppResult};
pub use gui::ZoomDownloaderApp;
pub use messages::AppMessage;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// 文字列を最大 `max_bytes` バイト以内で、UTF-8の文字境界に沿って切り詰める
///
/// ログ出力用に長いレスポンス本文を短縮する際など、マルチバイト文字
/// （日本語等）を含む文字列をバイト位置で切ってもパニックしないための共通ヘルパー。
///
/// # 事前条件
/// - なし（空文字列・`max_bytes == 0` も許可）
///
/// # 事後条件
/// - 返り値は `s` の先頭部分文字列であり、バイト長は `max_bytes` 以下
/// - `s.len() <= max_bytes` の場合は `s` 全体を返す
///
/// # 不変条件
/// - 入力文字列は変更されない（純粋関数）
pub fn truncate_at_char_boundary(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// 末尾の「空白（`char::is_whitespace`）または `.`」をまとめて取り除く（Windows で無効なため）
fn trim_end_whitespace_and_dots(s: &str) -> &str {
    s.trim_end_matches(|c: char| c.is_whitespace() || c == '.')
}

/// ファイル名のサニタイズ
///
/// 手順（この順）:
/// 1. 制御文字（`char::is_control`）を取り除く
/// 2. `/ \ : * ? " < > |` を `_` に置き換える
/// 3. 連続する ASCII の空白（U+0020）を、すべて 1 個に詰める
/// 4. 先頭の空白（`char::is_whitespace`）を取り除く
/// 5. 末尾の「空白（`char::is_whitespace`）または `.`」をまとめて取り除く
/// 6. 200 バイトを超えるなら、文字の境界で 200 バイト以下に切り詰め、5 をもう一度行う
/// 7. 空なら `"unnamed"`
/// 8. Windows の予約名と ASCII の大文字・小文字を無視して一致するなら、先頭に `_` を付ける
///
/// # 事前条件
/// - なし（空文字列も許可）
///
/// # 事後条件
/// - 返り値は空でなく、200 バイト以下
/// - 返り値は制御文字と `/ \ : * ? " < > |` を含まない
/// - 返り値は ASCII の空白（U+0020）を 2 つ以上続けて含まない
/// - 返り値の先頭は空白（`char::is_whitespace`）でない
/// - 返り値の末尾は空白（`char::is_whitespace`）でも `.` でもない
/// - 返り値は Windows の予約名と（ASCII の大文字・小文字を無視して）一致しない。
///   予約名の確認は切り詰めの後に行うので、入力の長さによらない
/// - 冪等: `sanitize_filename(&sanitize_filename(x)) == sanitize_filename(x)`
///   （Lean: `Paths.sanitize_idempotent`、`Paths.sanitize_not_reserved`）
///
/// # 不変条件
/// - 入力は変更されない（純粋関数）
pub fn sanitize_filename(input: &str) -> String {
    // 空文字列の早期処理（手順 7 と同じ結果）
    if input.is_empty() {
        return "unnamed".to_string();
    }

    // 1・2
    let without_control: String = input.chars().filter(|c| !c.is_control()).collect();
    let replaced = without_control.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");

    // 3. 連続する ASCII の空白を 1 個に詰める
    let mut collapsed = String::with_capacity(replaced.len());
    let mut prev_space = false;
    for c in replaced.chars() {
        if c == ' ' {
            if prev_space {
                continue;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
        collapsed.push(c);
    }

    // 4・5
    let mut result = trim_end_whitespace_and_dots(collapsed.trim_start()).to_string();

    // 6. 長すぎる場合の切り詰め（文字境界を考慮）と、末尾の除去のやり直し
    if result.len() > 200 {
        result = trim_end_whitespace_and_dots(truncate_at_char_boundary(&result, 200)).to_string();
    }

    // 7. 空の場合のフォールバック
    if result.is_empty() {
        result = "unnamed".to_string();
    }

    // 8. Windows予約名の回避（切り詰めの後に確認する）
    let reserved_names = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if reserved_names
        .iter()
        .any(|name| result.eq_ignore_ascii_case(name))
    {
        result = format!("_{}", result);
    }

    debug_assert!(!result.is_empty(), "sanitized filename must not be empty");
    debug_assert!(
        result.len() <= 200,
        "sanitized filename must be <= 200 bytes"
    );
    debug_assert!(
        !result.contains('/'),
        "sanitized filename must not contain /"
    );

    result
}

/// API由来の短い識別子（拡張子・recording_type等）をファイル名部品として安全な形にする
///
/// # 事前条件
/// - なし
///
/// # 事後条件
/// - ASCII英数字・`_`・`-` のみからなる小文字の文字列（最大 `max_len` 文字）が返される
/// - 該当文字がない場合は空文字列が返される
///
/// # 不変条件
/// - 入力文字列は変更されない（純粋関数）
fn sanitize_component(input: &str, max_len: usize) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(max_len)
        .collect::<String>()
        .to_lowercase()
}

/// 会議録画ファイルの保存パスの部品（ステム, 拡張子）を作る（内部実装）
///
/// # 事後条件
/// - ステムは `"YYYY-MM-DD/YYYY-MM-DD_HH-MM_topic_filetype[_recordingtype]"`、拡張子は `.` を含まない
/// - [`assemble_file_path`] で組み立てると、保存パスになる
///
/// # 不変条件
/// - 入力は変更されない（純粋関数）
fn file_path_parts(meeting: &MeetingRecording, recording_file: &RecordingFile) -> (String, String) {
    // 日付フォルダ: 数字とハイフンのみ許可（パス区切り・".." 等の混入を防ぐ）
    let date_raw = meeting.start_time.split('T').next().unwrap_or("");
    let date_str: String = date_raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    let date_str = if date_str.is_empty() {
        "unknown-date".to_string()
    } else {
        date_str
    };
    let topic_safe = sanitize_filename(&meeting.topic);
    let file_type_label = recording_file.file_type.to_string().to_lowercase();
    let extension = match sanitize_component(&recording_file.file_extension, 16) {
        ext if !ext.is_empty() => ext,
        _ => recording_file.file_type.extension().to_string(),
    };

    // start_timeからHH-MMを抽出（数字以外は除去）
    let time_str = meeting.start_time.split('T').nth(1).unwrap_or("00:00:00");
    let time_clean = time_str
        .split('Z')
        .next()
        .unwrap_or(time_str)
        .split('+')
        .next()
        .unwrap_or(time_str);
    let mut time_parts = time_clean.split(':').map(|part| {
        let digits: String = part.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            "00".to_string()
        } else {
            digits
        }
    });
    let hh = time_parts.next().unwrap_or_else(|| "00".to_string());
    let mm = time_parts.next().unwrap_or_else(|| "00".to_string());

    let mut file_name = format!(
        "{}_{}-{}_{}_{}",
        date_str, hh, mm, topic_safe, file_type_label
    );
    let recording_type = sanitize_component(&recording_file.recording_type, 64);
    if !recording_type.is_empty() {
        file_name.push('_');
        file_name.push_str(&recording_type);
    }

    (format!("{}/{}", date_str, file_name), extension)
}

/// ステムと拡張子から保存パスを組み立てる（内部実装）
///
/// `disambiguator` が指定された場合、拡張子の直前に `_<disambiguator>` を付与する。
///
/// # 事後条件
/// - `"<stem>[_<disambiguator>].<extension>"` を返す
fn assemble_file_path(stem: &str, extension: &str, disambiguator: Option<&str>) -> String {
    match disambiguator {
        Some(tag) => format!("{}_{}.{}", stem, tag, extension),
        None => format!("{}.{}", stem, extension),
    }
}

/// 会議録画ファイルの保存パスを生成する
///
/// # 事前条件
/// - meeting.start_time はISO 8601形式の文字列である
///
/// # 事後条件
/// - "YYYY-MM-DD/YYYY-MM-DD_HH-MM_topic_filetype[_recordingtype].ext" 形式のパスが返される
///   （recording_type が空の場合は `_recordingtype` を省略）
/// - 拡張子は1つだけ付与される
/// - 日付フォルダ・拡張子・recording_type はサニタイズ済み
///
/// # 注意
/// - 同一バッチ内での一意性は保証しない。複数ファイルを保存する場合は
///   [`generate_unique_file_paths`] を使用すること
pub fn generate_file_path(meeting: &MeetingRecording, recording_file: &RecordingFile) -> String {
    let (stem, extension) = file_path_parts(meeting, recording_file);
    assemble_file_path(&stem, &extension, None)
}

/// ダウンロード対象ファイル群に対し、互いに衝突しない保存パスを生成する
///
/// 名前付けに使う情報は、各ファイルのキー `(ステム, 拡張子, stable_id)` だけ。
/// 衝突の判定は、小文字化したパスで行う。
/// 1. 基本パス（[`generate_file_path`]）が他と衝突しないファイルは、基本パスで確定し、
///    そのパスを先に「使用済み」に入れる
/// 2. 基本パスが衝突するファイルを、`(ステム, 拡張子, stable_id, 入力の位置)` の辞書式順に 1 つずつ処理する。
///    `_<ファイルID先頭8文字>`（ID が空なら `_dup`）を付けたパスが使用済みでなければ、それに決める
/// 3. 使用済みなら `_<ファイルID先頭8文字>_<連番>`（連番は 2 から）のうち、最初に使用済みでないものに決める
///
/// # 事前条件
/// - なし（空スライスも許可）
///
/// # 事後条件
/// - 返り値の長さは `files` と同じで、順序も対応する
/// - 返り値の全パスは互いに異なる（Windowsを考慮し大文字小文字を区別せず比較）
/// - 基本パスが他と衝突しないファイルは基本パスのまま
/// - どのファイルがどのパスになるかは入力の順序によらない（キーがまったく同じファイルどうしの入れ替わりを除く）
///   （Lean: `Paths.generateUniqueFilePaths_nodup`、`Paths.generateUniqueFilePaths_base`、
///   `Paths.generateUniqueFilePaths_perm`）
///
/// # 不変条件
/// - 入力は変更されない（純粋関数）
pub fn generate_unique_file_paths(files: &[(&MeetingRecording, &RecordingFile)]) -> Vec<String> {
    // 各ファイルのキー（ステム, 拡張子, stable_id）
    let keys: Vec<(String, String, String)> = files
        .iter()
        .map(|(meeting, file)| {
            let (stem, extension) = file_path_parts(meeting, file);
            (stem, extension, file.stable_id())
        })
        .collect();
    let base_keys: Vec<String> = keys
        .iter()
        .map(|(stem, extension, _)| assemble_file_path(stem, extension, None).to_lowercase())
        .collect();

    let mut base_counts: HashMap<&str, usize> = HashMap::new();
    for key in &base_keys {
        *base_counts.entry(key.as_str()).or_insert(0) += 1;
    }
    let collides = |i: usize| base_counts[base_keys[i].as_str()] > 1;

    // 1. 衝突しないファイルの基本パスを、先に使用済みに入れる
    let mut used: HashSet<String> = (0..files.len())
        .filter(|&i| !collides(i))
        .map(|i| base_keys[i].clone())
        .collect();

    // 位置を (キー, 位置) の順に並べて処理し、結果は入力の位置に書く
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by(|&a, &b| (&keys[a], a).cmp(&(&keys[b], b)));

    let mut result = vec![String::new(); files.len()];
    for i in order {
        let (stem, extension, stable_id) = &keys[i];
        if !collides(i) {
            result[i] = assemble_file_path(stem, extension, None);
            continue;
        }

        // 2. `_<ファイルID先頭8文字>` を付ける
        let short_id = sanitize_component(stable_id, 8);
        let first_tag = if short_id.is_empty() {
            "dup"
        } else {
            short_id.as_str()
        };
        let mut path = assemble_file_path(stem, extension, Some(first_tag));

        // 3. それでも衝突する稀なケースは連番で回避
        if used.contains(&path.to_lowercase()) {
            let mut n = 2usize;
            loop {
                let tag = format!("{}_{}", short_id, n)
                    .trim_start_matches('_')
                    .to_string();
                let candidate = assemble_file_path(stem, extension, Some(&tag));
                if !used.contains(&candidate.to_lowercase()) {
                    path = candidate;
                    break;
                }
                n += 1;
            }
        }

        used.insert(path.to_lowercase());
        result[i] = path;
    }

    debug_assert_eq!(result.len(), files.len());
    result
}

/// 旧バージョンが使用していた設定ファイルパス（カレントディレクトリ相対）
pub const LEGACY_CONFIG_PATH: &str = "config.toml";

/// アプリケーションのユーザーデータディレクトリ（`<config_dir>/ZoomVideoMover`）を返す
///
/// 設定ファイル・暗号化キー・暗号化トークンを保存する。
///
/// # 事後条件
/// - OSのユーザー設定ディレクトリが取得できれば `Some(<config_dir>/ZoomVideoMover)`
/// - 取得できなければ None
///
/// # 不変条件
/// - ファイルシステムは変更しない
pub fn default_app_data_dir() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|dir| dir.join("ZoomVideoMover"))
}

/// 既定の設定ファイルパス（`<config_dir>/ZoomVideoMover/config.toml`）を返す
///
/// # 事後条件
/// - [`default_app_data_dir`] が取得できれば `Some(<dir>/config.toml)`、できなければ None
pub fn default_config_path() -> Option<std::path::PathBuf> {
    default_app_data_dir().map(|dir| dir.join("config.toml"))
}

/// 旧設定ファイル（カレントディレクトリの config.toml）を新しい場所へ移行する
///
/// # 副作用
/// - 移行が必要な場合、`target` の親ディレクトリを作成し `legacy` を `target` にコピーする
/// - `legacy` は削除・変更しない（ユーザーファイルを消さない）
///
/// # 事前条件
/// - なし
///
/// # 事後条件
/// - `target` が存在せず `legacy` が通常ファイルの場合: コピーして `Ok(true)`
/// - それ以外: 何もせず `Ok(false)`
pub fn migrate_legacy_config(
    legacy: &std::path::Path,
    target: &std::path::Path,
) -> std::io::Result<bool> {
    if target.exists() || !legacy.is_file() {
        return Ok(false);
    }
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::copy(legacy, target)?;
    debug_assert!(legacy.exists(), "legacy config must be left in place");
    Ok(true)
}

/// 設定（メモリ上は復号済み）
///
/// ディスク上では client_secret を暗号化して保存する（[`Config::save_to_file`]）。
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: Option<String>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("client_id", &self.client_id)
            .field("client_secret", &"***REDACTED***")
            .field("redirect_uri", &self.redirect_uri)
            .finish()
    }
}

/// 設定ファイルのディスク上の表現
///
/// - 新形式: `client_secret_encrypted` = base64(JSON(EncryptedData))（AES-256-GCM、キーはDPAPI保護）
/// - 旧形式: `client_secret` = 平文（読み込みのみ対応。読み込み時に新形式へ書き換える）
#[derive(Serialize, Deserialize)]
struct StoredConfig {
    client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_secret_encrypted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    redirect_uri: Option<String>,
}

impl Config {
    /// 設定ファイルと同じディレクトリのキーを使う暗号化コンポーネントを初期化する
    fn crypto_for(path: &str) -> AppResult<components::crypto::CryptoComponent> {
        let dir = std::path::Path::new(path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        let mut crypto = components::crypto::CryptoComponent::with_storage_dir(dir);
        crypto.initialize_master_key_blocking()?;
        Ok(crypto)
    }

    /// 設定ファイルを読み込む
    ///
    /// # 副作用
    /// - ファイル読み込み、暗号化キーの読み込み（存在しなければ作成）
    /// - 平文の client_secret を含む旧形式ファイルの場合、暗号化形式で上書き保存する
    ///   （失敗しても読み込み自体は成功させる）
    ///
    /// # 事後条件
    /// - 成功時: client_secret は復号済みの平文
    /// - 平文 `client_secret` がある場合はそれを優先する（手編集を尊重）
    /// - 暗号化された secret を復号できない場合は client_secret を空にして警告ログを出す
    /// - 読み込み・TOMLパースに失敗した場合はファイルを変更せずエラーを返す
    pub fn load_from_file(path: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let content = std::fs::read_to_string(path)?;
        let stored: StoredConfig = toml::from_str(&content)?;

        let (client_secret, plaintext_on_disk) = match (
            stored.client_secret,
            stored.client_secret_encrypted,
        ) {
            (Some(plain), _) => (plain, true),
            (None, Some(encrypted)) => match Self::decrypt_secret(path, &encrypted) {
                Ok(secret) => (secret, false),
                Err(e) => {
                    log::warn!(
                            "Stored client secret could not be decrypted ({}); please re-enter it and save",
                            e
                        );
                    (String::new(), false)
                }
            },
            (None, None) => (String::new(), false),
        };

        let config = Config {
            client_id: stored.client_id,
            client_secret,
            redirect_uri: stored.redirect_uri,
        };

        if plaintext_on_disk {
            match config.save_to_file(path) {
                Ok(()) => log::info!("Plain-text client secret re-saved in encrypted form"),
                Err(e) => log::warn!("Failed to re-save config with encrypted secret: {}", e),
            }
        }

        Ok(config)
    }

    /// base64(JSON(EncryptedData)) を復号する
    fn decrypt_secret(path: &str, encoded: &str) -> AppResult<String> {
        use base64::Engine as _;
        let json = base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .map_err(|e| AppError::serialization("Invalid encrypted secret encoding", Some(e)))?;
        let json = String::from_utf8(json)
            .map_err(|e| AppError::serialization("Invalid encrypted secret encoding", Some(e)))?;
        let secret = Self::crypto_for(path)?.decrypt_from_json(&json)?;
        let secret = secret
            .expose_secret_string()
            .map_err(|e| AppError::serialization("Decrypted secret is not valid UTF-8", Some(e)))?
            .to_string();
        Ok(secret)
    }

    /// サンプル設定ファイルを作成する
    ///
    /// # 副作用
    /// - 親ディレクトリを作成し、プレースホルダ値の設定ファイルを書き込む
    ///   （プレースホルダは秘密ではないため平文。ユーザーが手編集した値は次回読み込み時に暗号化される）
    pub fn create_sample_file(path: &str) -> Result<(), Box<dyn std::error::Error>> {
        let sample_config = StoredConfig {
            client_id: "your_zoom_client_id".to_string(),
            client_secret: Some("your_zoom_client_secret".to_string()),
            client_secret_encrypted: None,
            redirect_uri: Some("http://localhost:8080/callback".to_string()),
        };
        let content = toml::to_string_pretty(&sample_config)?;
        Self::write_file(path, &content)?;
        Ok(())
    }

    /// 設定ファイルを保存する（client_secret は暗号化）
    ///
    /// # 副作用
    /// - 親ディレクトリの作成、暗号化キーの読み込み/作成、一時ファイル経由の置き換え書き込み
    ///
    /// # 事後条件
    /// - 成功時: ファイルに平文の client_secret は含まれない
    /// - 暗号化に失敗した場合は平文で保存せずエラーを返す
    pub fn save_to_file(&self, path: &str) -> Result<(), Box<dyn std::error::Error>> {
        let client_secret_encrypted = if self.client_secret.is_empty() {
            None
        } else {
            use base64::Engine as _;
            let crypto = Self::crypto_for(path)?;
            let json = crypto.encrypt_to_json(&components::crypto::SecretData::from_string(
                self.client_secret.clone(),
            ))?;
            Some(base64::engine::general_purpose::STANDARD.encode(json))
        };
        let stored = StoredConfig {
            client_id: self.client_id.clone(),
            client_secret: None,
            client_secret_encrypted,
            redirect_uri: self.redirect_uri.clone(),
        };
        let content = toml::to_string_pretty(&stored)?;
        Self::write_file(path, &content)?;
        Ok(())
    }

    /// 親ディレクトリを作成し、一時ファイルに書いてから置き換える
    fn write_file(path: &str, content: &str) -> std::io::Result<()> {
        let path = std::path::Path::new(path);
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        std::fs::write(&tmp, content)?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_filename() {
        assert_eq!(sanitize_filename("test"), "test");
        assert_eq!(sanitize_filename("test/file"), "test_file");
        assert_eq!(sanitize_filename("CON"), "_CON");
    }

    fn make_test_meeting(start_time: &str, topic: &str) -> MeetingRecording {
        MeetingRecording {
            uuid: "test-uuid".to_string(),
            id: 1234567890,
            account_id: String::new(),
            host_id: "host".to_string(),
            topic: topic.to_string(),
            meeting_type: 2,
            start_time: start_time.to_string(),
            timezone: "UTC".to_string(),
            duration: 3600,
            total_size: 0,
            recording_count: 0,
            recording_files: vec![],
        }
    }

    fn make_test_file(file_type: RecordingFileType, file_extension: &str) -> RecordingFile {
        RecordingFile {
            id: "file1".to_string(),
            meeting_id: String::new(),
            recording_start: String::new(),
            recording_end: String::new(),
            file_type,
            file_extension: file_extension.to_string(),
            file_size: 0,
            play_url: None,
            download_url: "https://example.com/dl".to_string(),
            status: String::new(),
            recording_type: String::new(),
        }
    }

    #[test]
    fn test_generate_file_path_mp4() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Project Discussion");
        let file = make_test_file(RecordingFileType::MP4, "MP4");
        let path = generate_file_path(&meeting, &file);
        assert_eq!(
            path,
            "2025-02-24/2025-02-24_10-30_Project Discussion_mp4.mp4"
        );
    }

    #[test]
    fn test_generate_file_path_summary_empty_extension() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Project Discussion");
        let file = make_test_file(RecordingFileType::Summary, "");
        let path = generate_file_path(&meeting, &file);
        assert_eq!(
            path,
            "2025-02-24/2025-02-24_10-30_Project Discussion_summary.json"
        );
    }

    #[test]
    fn test_generate_file_path_no_double_extension() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Test");
        let file = make_test_file(RecordingFileType::MP4, "MP4");
        let path = generate_file_path(&meeting, &file);
        // ファイル名に拡張子が1つだけであること
        assert!(path.ends_with(".mp4"));
        assert!(!path.ends_with(".mp4.mp4"));
    }

    #[test]
    fn test_generate_file_path_folder_is_date_only() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Test");
        let file = make_test_file(RecordingFileType::MP4, "MP4");
        let path = generate_file_path(&meeting, &file);
        let folder = path.split('/').next().unwrap();
        assert_eq!(folder, "2025-02-24");
    }

    fn make_typed_file(id: &str, recording_type: &str) -> RecordingFile {
        RecordingFile {
            id: id.to_string(),
            recording_type: recording_type.to_string(),
            ..make_test_file(RecordingFileType::MP4, "MP4")
        }
    }

    #[test]
    fn test_generate_file_path_includes_recording_type() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Project Discussion");
        let file = make_typed_file("file1", "shared_screen_with_speaker_view");
        assert_eq!(
            generate_file_path(&meeting, &file),
            "2025-02-24/2025-02-24_10-30_Project Discussion_mp4_shared_screen_with_speaker_view.mp4"
        );
    }

    /// 回帰テスト: 同一会議の複数MP4（ビュー違い）が同じパスにならないこと
    #[test]
    fn test_unique_paths_two_mp4_of_one_meeting_differ_by_recording_type() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Weekly");
        let speaker = make_typed_file("aaaa1111-x", "active_speaker");
        let gallery = make_typed_file("bbbb2222-y", "gallery_view");
        let paths = generate_unique_file_paths(&[(&meeting, &speaker), (&meeting, &gallery)]);
        assert_ne!(paths[0], paths[1]);
        // recording_type で区別できる場合はIDを付与しない
        assert!(
            paths[0].ends_with("_mp4_active_speaker.mp4"),
            "{}",
            paths[0]
        );
        assert!(paths[1].ends_with("_mp4_gallery_view.mp4"), "{}", paths[1]);
    }

    /// 回帰テスト: recording_type も同じ（途中停止・再開で分割された録画等）でも衝突しないこと
    #[test]
    fn test_unique_paths_same_recording_type_get_id_suffix_order_independent() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Weekly");
        let first = make_typed_file("aaaa1111-x", "active_speaker");
        let second = make_typed_file("bbbb2222-y", "active_speaker");
        let without_type = make_typed_file("cccc3333-z", "");

        let paths = generate_unique_file_paths(&[
            (&meeting, &first),
            (&meeting, &second),
            (&meeting, &without_type),
        ]);
        assert_eq!(
            paths[0],
            "2025-02-24/2025-02-24_10-30_Weekly_mp4_active_speaker_aaaa1111.mp4"
        );
        assert_eq!(
            paths[1],
            "2025-02-24/2025-02-24_10-30_Weekly_mp4_active_speaker_bbbb2222.mp4"
        );
        assert_eq!(paths[2], "2025-02-24/2025-02-24_10-30_Weekly_mp4.mp4");

        // 入力順を入れ替えても同じファイルは同じパスになる
        let reversed = generate_unique_file_paths(&[(&meeting, &second), (&meeting, &first)]);
        assert_eq!(reversed[0], paths[1]);
        assert_eq!(reversed[1], paths[0]);
    }

    #[test]
    fn test_unique_paths_never_collide_even_with_identical_ids() {
        let meeting = make_test_meeting("2025-02-24T10:30:00Z", "Weekly");
        let a = make_typed_file("same", "active_speaker");
        let b = make_typed_file("same", "active_speaker");
        let c = make_typed_file("SAME", "Active_Speaker");
        let paths = generate_unique_file_paths(&[(&meeting, &a), (&meeting, &b), (&meeting, &c)]);
        let lowered: HashSet<String> = paths.iter().map(|p| p.to_lowercase()).collect();
        assert_eq!(lowered.len(), 3, "{:?}", paths);
    }

    #[test]
    fn test_generate_file_path_sanitizes_api_fields() {
        let meeting = make_test_meeting("../..\\x:T1/0:3.0", "Topic");
        let mut file = make_typed_file("id", "../type\\x");
        file.file_extension = "../MP4 \u{0007}".to_string();
        let path = generate_file_path(&meeting, &file);
        let (folder, name) = path.split_once('/').unwrap();
        assert!(!folder.contains('.') && !folder.contains('\\'), "{}", path);
        assert!(!name.contains('/') && !name.contains('\\'), "{}", path);
        assert!(!name.contains(".."), "{}", path);
        assert!(name.ends_with(".mp4"), "{}", path);
    }

    #[test]
    fn test_sanitize_filename_strips_control_chars_and_trailing_dots() {
        assert_eq!(sanitize_filename("a\u{0007}b\tc\n"), "abc");
        assert_eq!(sanitize_filename("meeting..."), "meeting");
        assert_eq!(sanitize_filename("meeting. . "), "meeting");
        assert_eq!(sanitize_filename("CON."), "_CON");
        assert_eq!(sanitize_filename("..."), "unnamed");
        assert_eq!(sanitize_filename("会議。"), "会議。");
    }

    /// 回帰テスト: 日本語文字の途中で切ってもパニックしないこと
    #[test]
    fn test_truncate_at_char_boundary_japanese_mid_character() {
        let s = "日本語のテキスト"; // 各文字3バイト
        for max in 0..=s.len() + 2 {
            let t = truncate_at_char_boundary(s, max);
            assert!(t.len() <= max);
            assert!(s.starts_with(t));
        }
        assert_eq!(truncate_at_char_boundary(s, 4), "日");
        assert_eq!(truncate_at_char_boundary(s, 2), "");
        assert_eq!(truncate_at_char_boundary("abc", 10), "abc");
    }

    /// 新バージョンで保存した設定ファイルに平文の client_secret が残らず、読み戻せること
    /// （非Windowsではキーが永続化されないためWindowsのみ）
    #[cfg(target_os = "windows")]
    #[test]
    fn test_config_roundtrip_does_not_store_plain_secret() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let path_str = path.to_str().unwrap();
        let config = Config {
            client_id: "my-client".to_string(),
            client_secret: "SUPER_SECRET_VALUE_123".to_string(),
            redirect_uri: Some("http://localhost:8080/callback".to_string()),
        };
        config.save_to_file(path_str).unwrap();

        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("SUPER_SECRET_VALUE_123"), "{}", on_disk);
        assert!(on_disk.contains("client_secret_encrypted"));
        assert!(!on_disk.contains("\nclient_secret ="));
        assert!(dir.path().join("encryption.key").exists());

        let loaded = Config::load_from_file(path_str).unwrap();
        assert_eq!(loaded.client_id, "my-client");
        assert_eq!(loaded.client_secret, "SUPER_SECRET_VALUE_123");
        assert!(!format!("{:?}", loaded).contains("SUPER_SECRET_VALUE_123"));
    }

    /// 旧形式（平文 client_secret）の設定ファイルを読み込めて、読み込み後は暗号化形式になること
    #[cfg(target_os = "windows")]
    #[test]
    fn test_old_plaintext_config_loads_and_is_upgraded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "client_id = \"old-id\"\nclient_secret = \"OLD_PLAIN_SECRET\"\nredirect_uri = \"http://localhost:8080/callback\"\n",
        )
        .unwrap();

        let loaded = Config::load_from_file(path.to_str().unwrap()).unwrap();
        assert_eq!(loaded.client_id, "old-id");
        assert_eq!(loaded.client_secret, "OLD_PLAIN_SECRET");

        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("OLD_PLAIN_SECRET"), "{}", on_disk);
        let reloaded = Config::load_from_file(path.to_str().unwrap()).unwrap();
        assert_eq!(reloaded.client_secret, "OLD_PLAIN_SECRET");
    }

    /// 旧形式ファイルは（暗号化できない環境でも）読み込みは成功すること
    #[test]
    fn test_old_plaintext_config_without_redirect_uri_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "client_id = \"id\"\nclient_secret = \"plain\"\n").unwrap();
        let loaded = Config::load_from_file(path.to_str().unwrap()).unwrap();
        assert_eq!(loaded.client_id, "id");
        assert_eq!(loaded.client_secret, "plain");
        assert_eq!(loaded.redirect_uri, None);
    }

    /// ./config.toml からの移行はコピーのみで、旧ファイルを削除・変更しないこと
    #[test]
    fn test_migrate_legacy_config_copies_without_deleting() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("config.toml");
        let target = dir
            .path()
            .join("appdata")
            .join("ZoomVideoMover")
            .join("config.toml");
        let original = b"client_id = \"a\"\nclient_secret = \"b\"\n";
        std::fs::write(&legacy, original).unwrap();

        assert!(migrate_legacy_config(&legacy, &target).unwrap());
        assert_eq!(std::fs::read(&target).unwrap(), original.to_vec());
        assert_eq!(std::fs::read(&legacy).unwrap(), original.to_vec());

        // 既に新しい場所にある場合は何もしない
        std::fs::write(&target, b"client_id = \"new\"\n").unwrap();
        assert!(!migrate_legacy_config(&legacy, &target).unwrap());
        assert_eq!(
            std::fs::read(&target).unwrap(),
            b"client_id = \"new\"\n".to_vec()
        );

        // 旧ファイルがなければ何もしない
        let other_target = dir.path().join("other").join("config.toml");
        assert!(!migrate_legacy_config(&dir.path().join("missing.toml"), &other_target).unwrap());
        assert!(!other_target.exists());
    }
}
