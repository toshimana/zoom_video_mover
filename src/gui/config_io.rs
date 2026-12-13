//! 設定ファイルの読み書き（サービス経由）
//!
//! 設定画面の「設定を保存」「設定を読込」、旧設定ファイルの移行、既定の出力ディレクトリを扱う。

use super::state::StatusLine;
use super::{LogLevel, ZoomDownloaderApp};
use crate::Config;

impl ZoomDownloaderApp {
    /// 設定ファイルのパス（`<config_dir>/ZoomVideoMover/config.toml`、取得できなければ ./config.toml）
    fn config_path() -> String {
        crate::default_config_path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| crate::LEGACY_CONFIG_PATH.to_string())
    }

    /// 設定ファイルを読み込み、GUI状態を更新する（サービス経由）
    ///
    /// # 副作用
    /// - 新しい場所に設定がなく ./config.toml がある場合はコピーして移行する（旧ファイルは残す）
    ///
    /// # 事後条件
    /// - 移行した場合は旧ファイル削除を促すメッセージがステータス・ログに表示される
    pub(in crate::gui) fn load_config(&mut self) {
        let path = Self::config_path();
        let migrated = if path != crate::LEGACY_CONFIG_PATH {
            match self
                .services
                .config_service
                .migrate_legacy_config(crate::LEGACY_CONFIG_PATH, &path)
            {
                Ok(migrated) => migrated,
                Err(e) => {
                    self.add_log_entry(
                        LogLevel::Warning,
                        format!("Failed to migrate ./config.toml to {}: {}", path, e),
                        None,
                    );
                    false
                }
            }
        } else {
            false
        };

        self.load_config_from(&path);

        if migrated {
            let message = format!(
                "Settings were migrated from ./config.toml to {}. The old file ./config.toml still contains the client secret in plain text and can be deleted.",
                path
            );
            self.status.message = format!("{} {}", self.status.message, message);
            self.add_log_entry(LogLevel::Warning, message, None);
        }
    }

    /// 指定パスの設定ファイルを読み込み、GUI状態を更新する（サービス経由）
    ///
    /// # 副作用
    /// - ファイルが存在しない場合のみサンプル設定ファイルを作成する
    /// - status / ログを更新する
    ///
    /// # 事後条件
    /// - 読込成功時: client_id / client_secret が更新され config_loaded = true
    /// - ファイルが存在しない場合: サンプル設定ファイルが作成される
    /// - 読込・パースに失敗した場合: 既存ファイルは一切変更されず、エラーが表示される
    fn load_config_from(&mut self, path: &str) {
        match self.services.config_service.load_config(path) {
            Ok(config) => {
                self.client_id = config.client_id;
                self.client_secret = config.client_secret;
                self.config_loaded = true;
                self.status = StatusLine::info("Configuration loaded");
                self.restore_session();
            }
            Err(e) => {
                let not_found = e
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound);
                if not_found {
                    match self.services.config_service.create_sample_config(path) {
                        Ok(()) => {
                            self.status = StatusLine::info(format!(
                                "Configuration file not found. Created {}.",
                                path
                            ));
                        }
                        Err(create_err) => {
                            self.status = StatusLine::error(format!(
                                "Configuration file not found and failed to create {}: {}",
                                path, create_err
                            ));
                        }
                    }
                } else {
                    // パースエラー等: ユーザーの設定（client_secret等）を上書きしない。
                    // TOMLエラーのDisplayは該当行の抜粋（秘密情報を含みうる）を含むため、
                    // メッセージ部分のみを表示する。
                    let detail = match e.downcast_ref::<toml::de::Error>() {
                        Some(toml_err) => toml_err.message().trim().to_string(),
                        None => e.to_string(),
                    };
                    let message = format!(
                        "Failed to load configuration ({}): {}. The file was left unchanged; please fix it manually.",
                        path, detail
                    );
                    self.status = StatusLine::error(message.clone());
                    self.add_log_entry(LogLevel::Error, message, None);
                }
            }
        }
    }

    /// 現在のGUI設定をファイルに保存する（サービス経由）
    ///
    /// # 事後条件
    /// - 結果（成功・失敗）がステータスに表示される
    pub(in crate::gui) fn save_config(&mut self) {
        let config = Config {
            client_id: self.client_id.clone(),
            client_secret: self.client_secret.clone(),
            redirect_uri: Some("http://localhost:8080/callback".to_string()),
        };

        match self
            .services
            .config_service
            .save_config(&config, &Self::config_path())
        {
            Ok(_) => {
                self.status = StatusLine::info("Configuration saved");
            }
            Err(e) => {
                self.status = StatusLine::error(format!("Failed to save configuration: {}", e));
            }
        }
    }

    /// 既定の出力ディレクトリ（Windows はダウンロードフォルダ配下の ZoomRecordings）
    pub(in crate::gui) fn get_default_downloads_dir(&self) -> String {
        if cfg!(windows) {
            match dirs::download_dir() {
                Some(path) => path.join("ZoomRecordings").to_string_lossy().to_string(),
                None => ".\\downloads".to_string(),
            }
        } else {
            "./downloads".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services_impl::AppServices;

    /// 回帰テスト: 不正な設定ファイルは読込時に上書きされず、バイト単位で保持されること
    #[test]
    fn test_load_config_leaves_malformed_file_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let original = b"client_id = \"abc\"\nclient_secret = \"SECRET_VALUE\nbroken = [\n";
        std::fs::write(&path, original).unwrap();

        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());
        app.load_config_from(path.to_str().unwrap());

        assert_eq!(std::fs::read(&path).unwrap(), original.to_vec());
        assert!(!app.config_loaded());
        assert!(
            app.status_message()
                .contains("Failed to load configuration"),
            "{}",
            app.status_message()
        );
        assert!(!app.status_message().contains("SECRET_VALUE"));
    }

    #[test]
    fn test_load_config_creates_sample_only_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");

        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());
        app.load_config_from(path.to_str().unwrap());

        assert!(path.exists());
        assert!(app.status_message().contains("Created"));
    }
}
