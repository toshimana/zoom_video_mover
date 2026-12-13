//! 暗号化コンポーネント - AES-256-GCM + Windows DPAPI統合
//!
//! # セキュリティ要件
//! - AES-256-GCM暗号化による機密データ保護
//! - Windows DPAPI統合によるキー管理
//! - メモリゼロ化による機密情報消去
//! - 暗号学的に安全な乱数生成

use crate::errors::{AppError, AppResult};
use aes_gcm::{
    aead::{Aead, Generate, KeyInit},
    Aes256Gcm, Key, Nonce,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// 暗号化されたデータ構造
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedData {
    /// 暗号化されたデータ
    pub ciphertext: Vec<u8>,
    /// ナンス（初期化ベクトル）
    pub nonce: Vec<u8>,
    /// 暗号化アルゴリズム識別子
    pub algorithm: String,
    /// 作成日時（監査用）
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// 機密データ保持構造体（自動ゼロ化対応）
#[derive(Clone, ZeroizeOnDrop)]
pub struct SecretData {
    data: Vec<u8>,
}

impl SecretData {
    /// 新しい機密データを作成
    ///
    /// # 事前条件
    /// - data は空でない
    ///
    /// # 事後条件
    /// - SecretDataインスタンスが作成される
    /// - 内部データが適切に保護される
    pub fn new(data: Vec<u8>) -> Self {
        assert!(!data.is_empty(), "Secret data must not be empty");
        Self { data }
    }

    /// 文字列から機密データを作成
    pub fn from_string(s: String) -> Self {
        Self::new(s.into_bytes())
    }

    /// データへの読み取り専用アクセス
    pub fn expose_secret(&self) -> &[u8] {
        &self.data
    }

    /// 文字列として取得（UTF-8前提）
    pub fn expose_secret_string(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.data)
    }

    /// データ長を取得
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// 空かどうか確認
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

impl fmt::Debug for SecretData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretData[***REDACTED*** {} bytes]", self.data.len())
    }
}

/// 暗号化コンポーネント
#[derive(Clone)]
pub struct CryptoComponent {
    /// マスターキー（Windows DPAPI保護下）
    master_key: Option<Key<Aes256Gcm>>,
    /// キーファイルを保存するディレクトリ（None の場合は既定のユーザーデータディレクトリ）
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    storage_dir: Option<PathBuf>,
}

impl CryptoComponent {
    /// 新しい暗号化コンポーネントを作成（キーは既定のユーザーデータディレクトリに保存）
    ///
    /// # 事後条件
    /// - マスターキー未初期化のインスタンスが返される
    pub fn new() -> Self {
        Self {
            master_key: None,
            storage_dir: None,
        }
    }

    /// キー保存ディレクトリを指定して暗号化コンポーネントを作成
    ///
    /// テストではtempdirを渡し、実ユーザーの %APPDATA% に触れないようにする。
    ///
    /// # 事前条件
    /// - storage_dir は書き込み可能なディレクトリ（存在しない場合は初期化時に作成される）
    ///
    /// # 事後条件
    /// - キーファイルは `<storage_dir>/encryption.key` に保存される
    pub fn with_storage_dir(storage_dir: impl Into<PathBuf>) -> Self {
        Self {
            master_key: None,
            storage_dir: Some(storage_dir.into()),
        }
    }

    /// マスターキーを初期化
    ///
    /// # セキュリティ要件
    /// - Windows DPAPI使用時はユーザープロファイル保護
    /// - キーが存在しない場合は新規生成
    /// - キーは暗号学的に安全な乱数で生成
    ///
    /// # 事前条件
    /// - Windows環境またはフォールバック環境
    ///
    /// # 事後条件
    /// - マスターキーが初期化される
    /// - DPAPIでキーが保護される（Windows）
    pub async fn initialize_master_key(&mut self) -> AppResult<()> {
        self.initialize_master_key_blocking()
    }

    /// マスターキーを初期化する（同期版）
    ///
    /// 非同期ランタイム外（GUIスレッドでの設定ファイル読み書き等）から使用する。
    ///
    /// # 副作用
    /// - Windows: `<storage_dir>/encryption.key` の読み込み、または新規作成
    ///
    /// # 事前条件
    /// - Windows環境またはフォールバック環境
    ///
    /// # 事後条件
    /// - 成功時: マスターキーが初期化される
    /// - 既存キーファイルが存在する場合は必ずそれを使用する（並行初期化でも上書きしない）
    pub fn initialize_master_key_blocking(&mut self) -> AppResult<()> {
        log::info!("Initializing master encryption key");

        // Windows DPAPI使用時の実装
        #[cfg(target_os = "windows")]
        {
            self.initialize_master_key_windows()
        }

        // 非Windows環境のフォールバック実装
        #[cfg(not(target_os = "windows"))]
        {
            self.initialize_master_key_generic()
        }
    }

    /// Windows DPAPI使用のマスターキー初期化
    #[cfg(target_os = "windows")]
    fn initialize_master_key_windows(&mut self) -> AppResult<()> {
        // キー保存パス
        let key_path = self.get_key_storage_path()?;

        // 既存キーの読み込み試行
        if key_path.exists() {
            match self.load_master_key_from_dpapi(&key_path) {
                Ok(key) => {
                    self.master_key = Some(key);
                    log::info!("Master key loaded from DPAPI storage");
                    return Ok(());
                }
                Err(e) => {
                    log::warn!("Failed to load existing key from DPAPI: {:?}", e);
                    // 破損等で読めない既存キーは新規キーで置き換える（従来動作）
                    let new_key = Key::<Aes256Gcm>::generate();
                    self.save_master_key_with_dpapi(&key_path, &new_key, true)?;
                    self.master_key = Some(new_key);
                    log::info!("Unreadable master key replaced with a new DPAPI-protected key");
                    return Ok(());
                }
            }
        }

        // 新規キー生成（既存ファイルは上書きしない）
        let new_key = Key::<Aes256Gcm>::generate();
        match self.save_master_key_with_dpapi(&key_path, &new_key, false) {
            Ok(()) => {
                self.master_key = Some(new_key);
                log::info!("New master key generated and saved with DPAPI protection");
                Ok(())
            }
            Err(e) if key_path.exists() => {
                // 並行して別のインスタンスがキーを作成した場合はそちらを使う
                log::info!("Master key was created concurrently, loading it: {:?}", e);
                self.master_key = Some(self.load_master_key_from_dpapi(&key_path)?);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// 汎用実装のマスターキー初期化
    #[cfg(not(target_os = "windows"))]
    fn initialize_master_key_generic(&mut self) -> AppResult<()> {
        log::warn!("Running on non-Windows platform - using generic key storage");

        // WARNING: この実装はWindows DPAPI相当の保護を提供しない
        // 本格運用時はプラットフォーム固有のキーストア統合が必要

        let new_key = Key::<Aes256Gcm>::generate();
        self.master_key = Some(new_key);

        log::info!("Master key generated (generic mode - less secure)");
        Ok(())
    }

    /// Windows DPAPI使用のキー読み込み
    #[cfg(target_os = "windows")]
    fn load_master_key_from_dpapi(&self, key_path: &std::path::Path) -> AppResult<Key<Aes256Gcm>> {
        use std::fs;

        // DPAPI暗号化されたキーデータを読み込み
        let encrypted_key_data = fs::read(key_path)
            .map_err(|e| AppError::file_system("Failed to read encrypted key file", Some(e)))?;

        // Windows DPAPI復号化
        let decrypted_key_data = Self::dpapi_decrypt(&encrypted_key_data)?;

        // キーサイズ検証（AES-256 = 32バイト）
        if decrypted_key_data.len() != 32 {
            return Err(AppError::authentication(
                "Invalid key size after DPAPI decryption",
                None::<std::io::Error>,
            ));
        }

        let key = Key::<Aes256Gcm>::try_from(decrypted_key_data.as_slice()).map_err(|_| {
            AppError::authentication(
                "Invalid key size after DPAPI decryption",
                None::<std::io::Error>,
            )
        })?;
        Ok(key)
    }

    /// Windows DPAPI使用のキー保存
    ///
    /// `overwrite` が false の場合、既存ファイルがあれば上書きせずエラーを返す。
    #[cfg(target_os = "windows")]
    fn save_master_key_with_dpapi(
        &self,
        key_path: &std::path::Path,
        key: &Key<Aes256Gcm>,
        overwrite: bool,
    ) -> AppResult<()> {
        use std::fs;
        use std::io::Write;

        // DPAPIで暗号化
        let encrypted_key_data = Self::dpapi_encrypt(key.as_slice())?;

        // ディレクトリ作成
        if let Some(parent) = key_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| AppError::file_system("Failed to create key directory", Some(e)))?;
        }

        // 暗号化されたキーを保存
        if overwrite {
            fs::write(key_path, encrypted_key_data)
                .map_err(|e| AppError::file_system("Failed to save encrypted key", Some(e)))?;
        } else {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(key_path)
                .map_err(|e| {
                    AppError::file_system("Failed to create encrypted key file", Some(e))
                })?;
            file.write_all(&encrypted_key_data)
                .map_err(|e| AppError::file_system("Failed to save encrypted key", Some(e)))?;
        }

        log::info!("Master key saved with DPAPI protection: {:?}", key_path);
        Ok(())
    }

    /// キー保存パスを取得（`<storage_dir>/encryption.key`）
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    fn get_key_storage_path(&self) -> AppResult<PathBuf> {
        let dir = match &self.storage_dir {
            Some(dir) => dir.clone(),
            None => crate::default_app_data_dir().ok_or_else(|| {
                AppError::file_system(
                    "Could not determine config directory",
                    None::<std::io::Error>,
                )
            })?,
        };
        Ok(dir.join("encryption.key"))
    }

    /// Windows DPAPI暗号化（CryptProtectData）
    ///
    /// # 副作用
    /// - DPAPIが確保した出力バッファを LocalFree で解放する
    ///
    /// # 事後条件
    /// - 成功時: 現在のユーザープロファイルで保護されたDPAPIブロブが返される
    /// - 説明文字列・追加エントロピーなし、フラグは CRYPTPROTECT_UI_FORBIDDEN のみ
    ///   （既存の encryption.key と同一の呼び出し条件）
    #[cfg(target_os = "windows")]
    fn dpapi_encrypt(data: &[u8]) -> AppResult<Vec<u8>> {
        use windows::core::PCWSTR;
        use windows::Win32::Security::Cryptography::{
            CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let data_in = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut data_out = CRYPT_INTEGER_BLOB::default();

        unsafe {
            CryptProtectData(
                &data_in,
                PCWSTR::null(),            // 説明文字列なし
                None,                      // 追加エントロピーなし
                None,                      // 予約済み
                None,                      // プロンプト構造体なし
                CRYPTPROTECT_UI_FORBIDDEN, // UIプロンプトを禁止
                &mut data_out,
            )
        }
        .map_err(|_| AppError::authentication("DPAPI encryption failed", None::<std::io::Error>))?;

        // 出力バッファをコピーして解放
        Ok(unsafe { Self::take_dpapi_output(data_out) })
    }

    /// Windows DPAPI復号化（CryptUnprotectData）
    ///
    /// # 副作用
    /// - DPAPIが確保した出力バッファを LocalFree で解放する
    ///
    /// # 事後条件
    /// - 成功時: 復号された平文が返される
    /// - 説明文字列出力・追加エントロピーなし、フラグなし（0）
    #[cfg(target_os = "windows")]
    fn dpapi_decrypt(encrypted_data: &[u8]) -> AppResult<Vec<u8>> {
        use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};

        let data_in = CRYPT_INTEGER_BLOB {
            cbData: encrypted_data.len() as u32,
            pbData: encrypted_data.as_ptr() as *mut u8,
        };
        let mut data_out = CRYPT_INTEGER_BLOB::default();

        unsafe {
            CryptUnprotectData(
                &data_in,
                None, // 説明文字列出力なし
                None, // 追加エントロピーなし
                None, // 予約済み
                None, // プロンプト構造体なし
                0,    // フラグなし
                &mut data_out,
            )
        }
        .map_err(|_| AppError::authentication("DPAPI decryption failed", None::<std::io::Error>))?;

        // 出力バッファをコピーして解放
        Ok(unsafe { Self::take_dpapi_output(data_out) })
    }

    /// DPAPIの出力ブロブを Vec<u8> にコピーし、元のバッファを LocalFree で解放する
    ///
    /// # Safety
    /// - `blob` は CryptProtectData / CryptUnprotectData が成功時に返した出力であること
    ///   （pbData は LocalAlloc で確保された cbData バイトの領域）
    /// - 呼び出し後に `blob.pbData` を再利用してはならない
    #[cfg(target_os = "windows")]
    unsafe fn take_dpapi_output(
        blob: windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB,
    ) -> Vec<u8> {
        use windows::Win32::Foundation::{LocalFree, HLOCAL};

        if blob.pbData.is_null() {
            return Vec::new();
        }
        let data = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(blob.pbData.cast())));
        data
    }

    /// データを暗号化
    ///
    /// # セキュリティ要件
    /// - AES-256-GCM使用
    /// - 暗号学的に安全なナンス生成
    /// - 認証付き暗号化による改ざん検出
    ///
    /// # 事前条件
    /// - マスターキーが初期化済み
    /// - data は空でない
    ///
    /// # 事後条件
    /// - 暗号化されたデータが返される
    /// - ナンスが含まれる
    pub fn encrypt(&self, data: &SecretData) -> AppResult<EncryptedData> {
        let master_key = self.master_key.as_ref().ok_or_else(|| {
            AppError::authentication("Master key not initialized", None::<std::io::Error>)
        })?;

        // AES-GCMクライアント作成
        let cipher = Aes256Gcm::new(master_key);

        // ナンス生成（96ビット、OSの暗号論的乱数源を使用）
        let nonce = Nonce::generate();

        // 暗号化実行
        let ciphertext = cipher
            .encrypt(&nonce, data.expose_secret())
            .map_err(|_| AppError::authentication("Encryption failed", None::<std::io::Error>))?;

        let encrypted_data = EncryptedData {
            ciphertext,
            nonce: nonce.to_vec(),
            algorithm: "AES-256-GCM".to_string(),
            created_at: chrono::Utc::now(),
        };

        log::debug!(
            "Data encrypted successfully ({} bytes -> {} bytes)",
            data.len(),
            encrypted_data.ciphertext.len()
        );

        Ok(encrypted_data)
    }

    /// データを復号化
    ///
    /// # セキュリティ要件
    /// - 認証タグ検証による改ざん検出
    /// - 復号化後のデータを自動ゼロ化対象に
    ///
    /// # 事前条件
    /// - マスターキーが初期化済み
    /// - encrypted_data は有効なEncryptedData
    ///
    /// # 事後条件
    /// - 復号化されたデータが返される
    /// - 改ざんが検出された場合はエラー
    pub fn decrypt(&self, encrypted_data: &EncryptedData) -> AppResult<SecretData> {
        let master_key = self.master_key.as_ref().ok_or_else(|| {
            AppError::authentication("Master key not initialized", None::<std::io::Error>)
        })?;

        // アルゴリズム確認
        if encrypted_data.algorithm != "AES-256-GCM" {
            return Err(AppError::authentication(
                "Unsupported encryption algorithm",
                None::<std::io::Error>,
            ));
        }

        // ナンス長確認（AES-GCM: 96ビット = 12バイト）
        if encrypted_data.nonce.len() != 12 {
            return Err(AppError::authentication(
                "Invalid nonce length",
                None::<std::io::Error>,
            ));
        }

        let cipher = Aes256Gcm::new(master_key);
        let nonce = Nonce::try_from(encrypted_data.nonce.as_slice()).map_err(|_| {
            AppError::authentication("Invalid nonce length", None::<std::io::Error>)
        })?;

        // 復号化実行（認証タグ検証込み）
        let plaintext = cipher
            .decrypt(&nonce, encrypted_data.ciphertext.as_ref())
            .map_err(|_| {
                AppError::authentication(
                    "Decryption failed (data may be corrupted)",
                    None::<std::io::Error>,
                )
            })?;

        log::debug!(
            "Data decrypted successfully ({} bytes -> {} bytes)",
            encrypted_data.ciphertext.len(),
            plaintext.len()
        );

        Ok(SecretData::new(plaintext))
    }

    /// 暗号化データをJSONとしてシリアライズ
    pub fn encrypt_to_json(&self, data: &SecretData) -> AppResult<String> {
        let encrypted_data = self.encrypt(data)?;
        let json = serde_json::to_string(&encrypted_data)
            .map_err(|e| AppError::serialization("Failed to serialize encrypted data", Some(e)))?;
        Ok(json)
    }

    /// JSONから暗号化データをデシリアライズして復号化
    pub fn decrypt_from_json(&self, json: &str) -> AppResult<SecretData> {
        let encrypted_data: EncryptedData = serde_json::from_str(json).map_err(|e| {
            AppError::serialization("Failed to deserialize encrypted data", Some(e))
        })?;
        self.decrypt(&encrypted_data)
    }

    /// コンポーネントの安全な初期化チェック
    pub fn is_initialized(&self) -> bool {
        self.master_key.is_some()
    }

    /// セキュアなメモリクリア
    pub fn clear_master_key(&mut self) {
        if let Some(mut key) = self.master_key.take() {
            key.zeroize();
        }
        log::info!("Master key cleared from memory");
    }
}

impl Default for CryptoComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for CryptoComponent {
    fn drop(&mut self) {
        self.clear_master_key();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_encryption_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut crypto = CryptoComponent::with_storage_dir(dir.path());
        assert!(crypto.initialize_master_key().await.is_ok());

        let test_data = SecretData::from_string("sensitive test data".to_string());

        // 暗号化
        let encrypted = crypto.encrypt(&test_data).unwrap();
        assert_eq!(encrypted.algorithm, "AES-256-GCM");
        assert_eq!(encrypted.nonce.len(), 12);

        // 復号化
        let decrypted = crypto.decrypt(&encrypted).unwrap();
        assert_eq!(
            decrypted.expose_secret_string().unwrap(),
            "sensitive test data"
        );
    }

    #[tokio::test]
    async fn test_json_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut crypto = CryptoComponent::with_storage_dir(dir.path());
        assert!(crypto.initialize_master_key().await.is_ok());

        let test_data = SecretData::from_string("JSON serialization test".to_string());

        // JSON暗号化
        let encrypted_json = crypto.encrypt_to_json(&test_data).unwrap();
        assert!(encrypted_json.contains("AES-256-GCM"));

        // JSON復号化
        let decrypted = crypto.decrypt_from_json(&encrypted_json).unwrap();
        assert_eq!(
            decrypted.expose_secret_string().unwrap(),
            "JSON serialization test"
        );
    }

    #[tokio::test]
    async fn test_tampered_data_detection() {
        let dir = tempfile::tempdir().unwrap();
        let mut crypto = CryptoComponent::with_storage_dir(dir.path());
        assert!(crypto.initialize_master_key().await.is_ok());

        let test_data = SecretData::from_string("tamper detection test".to_string());
        let mut encrypted = crypto.encrypt(&test_data).unwrap();

        // 暗号文を改ざん
        if !encrypted.ciphertext.is_empty() {
            encrypted.ciphertext[0] ^= 0xFF;
        }

        // 復号化失敗を確認（認証タグ検証失敗）
        let result = crypto.decrypt(&encrypted);
        assert!(result.is_err());
    }

    /// 同じディレクトリのキーは再利用され、別インスタンスでも復号できること（Windowsのみ永続化）
    #[cfg(target_os = "windows")]
    #[test]
    fn test_master_key_persisted_in_storage_dir() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = CryptoComponent::with_storage_dir(dir.path());
        first.initialize_master_key_blocking().unwrap();
        assert!(dir.path().join("encryption.key").exists());
        let json = first
            .encrypt_to_json(&SecretData::from_string("persisted".to_string()))
            .unwrap();

        let mut second = CryptoComponent::with_storage_dir(dir.path());
        second.initialize_master_key_blocking().unwrap();
        let decrypted = second.decrypt_from_json(&json).unwrap();
        assert_eq!(decrypted.expose_secret_string().unwrap(), "persisted");
    }

    /// DPAPIで保護したデータが復号で元に戻り、保護後のブロブは平文と異なること（Windowsのみ）
    #[cfg(target_os = "windows")]
    #[test]
    fn test_dpapi_protect_unprotect_roundtrip() {
        let plaintext: Vec<u8> = (0u8..32).collect();

        let protected = CryptoComponent::dpapi_encrypt(&plaintext).unwrap();
        assert!(!protected.is_empty());
        assert_ne!(protected, plaintext);

        let unprotected = CryptoComponent::dpapi_decrypt(&protected).unwrap();
        assert_eq!(unprotected, plaintext);

        // 改ざんされたブロブは復号に失敗する
        let mut tampered = protected.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(CryptoComponent::dpapi_decrypt(&tampered).is_err());
    }
}
