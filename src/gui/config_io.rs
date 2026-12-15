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
    /// - 読込成功時: client_id / client_secret が更新される（「認証」タブは、両方が空でないときだけ出る）。
    ///   未認証（コード待ちでない）で資格情報が揃っていれば、保存済みセッションの復元を 1 つ起動する
    ///   （Lean: `dstep` の `.loadConfig`）
    /// - ファイルが存在しない場合: サンプル設定ファイルが作成される
    /// - 読込・パースに失敗した場合: 既存ファイルは一切変更されず、エラーが表示される
    fn load_config_from(&mut self, path: &str) {
        match self.services.config_service.load_config(path) {
            Ok(config) => {
                self.client_id = config.client_id;
                self.client_secret = config.client_secret;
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

    /// 使う出力ディレクトリ: `output_dir` が空（空白だけを含む）なら既定の出力ディレクトリ、
    /// そうでなければその値（前後の空白も削らずにそのまま）
    ///
    /// 設定画面の欄を空にしたまま画面を離れると、欄が描画されないので `output_dir` は空のまま残る。
    /// 空の出力先はカレントディレクトリからの相対パスとして扱われてしまうため、使う時点でこれを通す。
    ///
    /// # 事後条件
    /// - 戻り値は空白だけではない（既定の出力ディレクトリが空でないため）
    ///
    /// # 不変条件
    /// - 状態を変更しない
    pub(in crate::gui) fn effective_output_dir(&self) -> String {
        if self.output_dir.trim().is_empty() {
            Self::get_default_downloads_dir()
        } else {
            self.output_dir.clone()
        }
    }

    /// 既定の出力ディレクトリ（Windows はダウンロードフォルダ配下の ZoomRecordings）
    pub(in crate::gui) fn get_default_downloads_dir() -> String {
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
        assert!(!app.credentials_filled());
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

    /// 出力先が空（空白だけを含む）なら既定の出力ディレクトリ、そうでなければその値をそのまま返し、
    /// どの場合も状態を変えないこと
    #[test]
    fn test_effective_output_dir_falls_back_to_default_only_when_empty() {
        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());

        app.output_dir = String::new();
        let effective = app.effective_output_dir();
        assert!(!effective.is_empty());
        assert_eq!(effective, ZoomDownloaderApp::get_default_downloads_dir());
        assert_eq!(app.output_dir, "", "空の出力先が書き換えられた");

        app.output_dir = "   ".to_string();
        assert_eq!(
            app.effective_output_dir(),
            ZoomDownloaderApp::get_default_downloads_dir()
        );
        assert_eq!(app.output_dir, "   ", "空白だけの出力先が書き換えられた");

        app.output_dir = "diag_out".to_string();
        assert_eq!(app.effective_output_dir(), "diag_out");
        assert_eq!(app.output_dir, "diag_out");

        app.output_dir = " diag_out ".to_string();
        assert_eq!(
            app.effective_output_dir(),
            " diag_out ",
            "空でない値が削られた"
        );
    }

    /// 項目 8 の回帰テスト: Secret が空の設定を読み込んでも、「認証」タブは出ない。
    /// 資格情報を編集して揃えると出て、また空にすると消える（読込でも編集でも、同じ条件で決まる）。
    ///
    /// - 元の反例: 同じ読込で `config_loaded` が真になり、「認証」タブが出た。`load_config_from` が
    ///   `config_loaded = true` を無条件に設定し、`on_credentials_edited` の事後条件
    ///   「config_loaded == (client_id と client_secret がともに空でない)」と食い違っていた。
    ///   直す前の Lean の定理は `Findings.lean` の `config_loaded_without_credentials`（削除した）。
    /// - 直した箇所: `config_loaded`（と `on_credentials_edited`）をなくした。「認証」タブの表示は、
    ///   `src/gui/mod.rs` の `visible_tabs` が、資格情報がともに空でないかどうかだけで決める。
    /// - Lean: `AppState.lean` の `enabled` の `.clickTab .auth`、`AppDesign.lean` の
    ///   `flat_authTab_iff_credsFilled`、`emptyConfigTrace_hides_auth_tab`（照合の表の歩行 4）
    /// - 公開の入口は設定画面の「設定を読込」ボタンの描画中だけなので、同じモジュール内から `load_config_from` を呼ぶ。
    ///   実サービス（`AppServices::default()`）が、Secret が空の実ファイルを読む経路で確かめる
    ///   （Secret が空なら `restore_session` は何もしないので、保存済みトークンには触れない）。
    #[test]
    fn fixed_auth_tab_needs_credentials_after_load() {
        let has_auth_tab = |app: &ZoomDownloaderApp| {
            app.visible_tabs()
                .iter()
                .any(|(_, screen)| *screen == crate::gui::AppScreen::Auth)
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "client_id = \"abc\"\nclient_secret = \"\"\n").unwrap();

        let mut app = ZoomDownloaderApp::new_with_services(AppServices::default());
        app.load_config_from(path.to_str().unwrap());

        assert_eq!(app.client_id, "abc");
        assert_eq!(app.client_secret, "");
        assert_eq!(app.status_message(), "Configuration loaded");
        assert!(!has_auth_tab(&app), "Secret が空なのに「認証」タブが出た");

        // 資格情報を編集して揃えると出る。片方を空にすると消える
        app.client_secret = "secret".to_string();
        assert!(has_auth_tab(&app));
        app.client_id.clear();
        assert!(!has_auth_tab(&app));
    }
}
