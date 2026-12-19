//! GUI の状態の型（Lean の `formal/ZvmSpec/AppDesign.lean` の `DApp` と同じ形の和型）
//!
//! 矛盾した組合せを値として書けないようにする。
//! - ダウンロードの状態は `DownloadPhase` 1 つ。ダウンロード中・一時停止中・キャンセル中と制御のハンドルは、ここから決まる
//!   （ダウンロード中なのにハンドルがない、一時停止中かつキャンセル中、などは書けない）。Lean: `DownloadPhase`
//! - 認証の状態と表示中の画面は `View` 1 つ。Lean の「認証の状態で添字づけた画面」（`ScreenD`）を、
//!   依存型のない Rust では、認証の状態ごとの枝に画面を持たせて表す。
//!   - 認証中かつ認証済み、は書けない（枝が 1 つ）
//!   - 認証 URL と認可コードは、コード待ちの枝（`View::AwaitingCode`）にしかない
//!     （未認証や認証済みに、古い URL やコードが残ることはない）
//!   - 録画リストの画面は、認証済みの枝（`SignedInScreen::Recordings`）にしかない
//!   - エラー画面は、エラーの内容（`ErrorView`）を持つ。リトライできる操作も、ここが持つ
//! - 「設定を読み込んだか」は持たない（「認証」タブは、資格情報が揃っているかどうかで出す）
//!
//! 描画は行わない。

use super::AppScreen;
use crate::components::auth::TokenProvider;
use crate::components::download::DownloadControl;
use crate::messages::{ErrorKind, RetryAction};
use std::sync::Arc;

/// ダウンロードの状態（3 つの bool と制御のハンドルの代わり）。Lean: `AppDesign.DownloadPhase`
///
/// # 不変条件
/// - 枝が持つハンドルの制御状態は、枝と対応する（`Running` ↔ `ControlState::Running`、
///   `Paused` ↔ `Paused`、`Cancelling` ↔ `Cancelled`）。状態を変える関数（`actions.rs` の
///   `pause_download` など）が、ハンドルの操作と枝の付け替えを同時に行って保つ
pub(in crate::gui) enum DownloadPhase {
    /// ダウンロードしていない
    Idle,
    /// ダウンロード中
    Running(DownloadControl),
    /// 一時停止中
    Paused(DownloadControl),
    /// キャンセルを頼んで、バッチが終わるのを待っている。バッチが終わるまでハンドルを持つ
    /// （ハンドルを読むのはテスト用のアクセサだけなので、本番のビルドでは読まれない）
    Cancelling(
        #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))] DownloadControl,
    ),
}

impl DownloadPhase {
    /// 制御のハンドル（ダウンロードしていなければ None）
    ///
    /// # 不変条件
    /// - 純粋関数
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::gui) fn control(&self) -> Option<&DownloadControl> {
        match self {
            DownloadPhase::Idle => None,
            DownloadPhase::Running(c) | DownloadPhase::Paused(c) | DownloadPhase::Cancelling(c) => {
                Some(c)
            }
        }
    }

    /// ダウンロード中（一時停止中・キャンセル待ちを含む）
    pub(in crate::gui) fn is_downloading(&self) -> bool {
        !matches!(self, DownloadPhase::Idle)
    }

    /// 一時停止中
    pub(in crate::gui) fn is_paused(&self) -> bool {
        matches!(self, DownloadPhase::Paused(_))
    }

    /// キャンセル待ち
    pub(in crate::gui) fn is_cancelling(&self) -> bool {
        matches!(self, DownloadPhase::Cancelling(_))
    }
}

/// エラー画面の内容
pub(in crate::gui) struct ErrorView {
    /// エラーメッセージ
    pub(in crate::gui) message: String,
    /// 詳細情報（発生時刻）
    pub(in crate::gui) details: String,
    /// エラーの種類（推奨アクションの表示に使う）
    pub(in crate::gui) kind: ErrorKind,
    /// 「リトライ」でやり直す操作（なければリトライのボタンを出さない）。Lean: `ScreenD.error retry`
    pub(in crate::gui) retry: Option<RetryAction>,
}

/// 認証の状態によらずに出せる画面
pub(in crate::gui) enum Screen {
    Config,
    Auth,
    Progress,
    Error(ErrorView),
}

impl Screen {
    /// 画面の種類
    fn kind(&self) -> AppScreen {
        match self {
            Screen::Config => AppScreen::Config,
            Screen::Auth => AppScreen::Auth,
            Screen::Progress => AppScreen::Progress,
            Screen::Error(_) => AppScreen::Error,
        }
    }
}

/// 認証済みのときの画面（録画リストの画面は、ここにしかない）
pub(in crate::gui) enum SignedInScreen {
    Common(Screen),
    Recordings,
}

impl SignedInScreen {
    /// 認証済みでなくなるときの画面の移し替え。録画リストは認証画面にする。Lean: `ScreenD.cast`
    fn without_session(self) -> Screen {
        match self {
            SignedInScreen::Common(screen) => screen,
            SignedInScreen::Recordings => Screen::Auth,
        }
    }
}

/// 認証の状態と、表示中の画面の組。Lean: `AuthPhase` と `ScreenD`
///
/// 認証 URL と認可コードを持つのは、コード待ち（`AwaitingCode`）のときだけ。
pub(in crate::gui) enum View {
    /// 未認証（認証 URL も認可コードも持たない）。Lean: `AuthPhase.signedOut`
    SignedOut { screen: Screen },
    /// 認証 URL を表示して、認可コードの入力を待っている。`code` は認可コードの欄。
    /// Lean: `AuthPhase.awaitingCode code`
    AwaitingCode {
        url: String,
        code: String,
        screen: Screen,
    },
    /// 認証済み。API 呼び出しとダウンロードは、都度このセッションから有効なトークンを取得する。
    /// Lean: `AuthPhase.signedIn`
    SignedIn {
        session: Arc<dyn TokenProvider>,
        screen: SignedInScreen,
    },
}

/// 認証の状態（画面を除いた部分。`View::set_auth` に渡す）。Lean: `AuthPhase`
pub(in crate::gui) enum AuthPhase {
    SignedOut,
    AwaitingCode { url: String, code: String },
    SignedIn(Arc<dyn TokenProvider>),
}

impl View {
    /// 起動直後: 未認証で、設定画面
    pub(in crate::gui) fn initial() -> Self {
        View::SignedOut {
            screen: Screen::Config,
        }
    }

    /// 表示中の画面の種類
    ///
    /// # 不変条件
    /// - 純粋関数
    pub(in crate::gui) fn screen_kind(&self) -> AppScreen {
        match self {
            View::SignedOut { screen, .. } | View::AwaitingCode { screen, .. } => screen.kind(),
            View::SignedIn { screen, .. } => match screen {
                SignedInScreen::Common(screen) => screen.kind(),
                SignedInScreen::Recordings => AppScreen::Recordings,
            },
        }
    }

    /// 認証の状態によらない画面（録画リストの画面なら None）
    fn common_screen(&self) -> Option<&Screen> {
        match self {
            View::SignedOut { screen, .. } | View::AwaitingCode { screen, .. } => Some(screen),
            View::SignedIn { screen, .. } => match screen {
                SignedInScreen::Common(screen) => Some(screen),
                SignedInScreen::Recordings => None,
            },
        }
    }

    /// エラー画面の内容（エラー画面でなければ None）
    pub(in crate::gui) fn error(&self) -> Option<&ErrorView> {
        match self.common_screen() {
            Some(Screen::Error(error)) => Some(error),
            _ => None,
        }
    }

    /// エラー画面の内容（書き換え用。エラー画面でなければ None）
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::gui) fn error_mut(&mut self) -> Option<&mut ErrorView> {
        let screen = match self {
            View::SignedOut { screen, .. } | View::AwaitingCode { screen, .. } => screen,
            View::SignedIn {
                screen: SignedInScreen::Common(screen),
                ..
            } => screen,
            View::SignedIn {
                screen: SignedInScreen::Recordings,
                ..
            } => return None,
        };
        match screen {
            Screen::Error(error) => Some(error),
            _ => None,
        }
    }

    /// 認証済みならセッション
    pub(in crate::gui) fn session(&self) -> Option<&Arc<dyn TokenProvider>> {
        match self {
            View::SignedIn { session, .. } => Some(session),
            _ => None,
        }
    }

    /// 認可コードの欄（コード待ちでなければ空。欄はコード待ちのときだけある）
    ///
    /// # 不変条件
    /// - 純粋関数
    pub(in crate::gui) fn auth_code(&self) -> &str {
        match self {
            View::AwaitingCode { code, .. } => code,
            View::SignedOut { .. } | View::SignedIn { .. } => "",
        }
    }

    /// 認可コードの入力を待っている
    pub(in crate::gui) fn is_awaiting_code(&self) -> bool {
        matches!(self, View::AwaitingCode { .. })
    }

    /// 画面を変える（認証の状態は変えない）。Lean: `DApp.setScreen`
    pub(in crate::gui) fn set_screen(&mut self, new: Screen) {
        match self {
            View::SignedOut { screen, .. } | View::AwaitingCode { screen, .. } => *screen = new,
            View::SignedIn { screen, .. } => *screen = SignedInScreen::Common(new),
        }
    }

    /// 録画リストの画面へ。認証済みでなければ認証画面へ。Lean: `ScreenD.recordingsOrAuth`
    pub(in crate::gui) fn show_recordings_or_auth(&mut self) {
        match self {
            View::SignedIn { screen, .. } => *screen = SignedInScreen::Recordings,
            _ => self.set_screen(Screen::Auth),
        }
    }

    /// 認証の状態を変える（画面は移し替える。録画リストは、認証済みでなくなるなら認証画面）。
    /// Lean: `DApp.setAuth`（`ScreenD.cast`）
    pub(in crate::gui) fn set_auth(&mut self, auth: AuthPhase) {
        let screen = match std::mem::replace(self, View::initial()) {
            View::SignedOut { screen, .. } | View::AwaitingCode { screen, .. } => {
                SignedInScreen::Common(screen)
            }
            View::SignedIn { screen, .. } => screen,
        };
        *self = match auth {
            AuthPhase::SignedOut => View::SignedOut {
                screen: screen.without_session(),
            },
            AuthPhase::AwaitingCode { url, code } => View::AwaitingCode {
                url,
                code,
                screen: screen.without_session(),
            },
            AuthPhase::SignedIn(session) => View::SignedIn { session, screen },
        };
    }
}
