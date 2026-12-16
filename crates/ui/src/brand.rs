//! The app's name in one place. Changing the product name should touch this file (plus the
//! theme file and the extension SDK), not the code that uses it.

/// Shown in the title bar and the window title.
pub const APP_NAME: &str = "claude-ide";

/// Folder name under the user's data directory (chats, accounts, extensions).
pub const DATA_DIR_NAME: &str = "claude-ide";

/// Reverse-DNS style id the window system uses to match the window to its desktop entry
/// and icon (the Linux `StartupWMClass`).
pub const APP_ID: &str = "claude-ide";

const LOGO_PNG: &[u8] = include_bytes!("../assets/icon-64.png");

/// The app logo, decoded once.
pub fn logo() -> std::sync::Arc<gpui_kit::Image> {
    static LOGO: std::sync::OnceLock<std::sync::Arc<gpui_kit::Image>> = std::sync::OnceLock::new();
    LOGO.get_or_init(|| {
        std::sync::Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            LOGO_PNG.to_vec(),
        ))
    })
    .clone()
}

/// The GitHub repository releases are published to (`owner/name`). Update this with the name.
pub const REPO: &str = "NotExenis/Claude-IDE";
