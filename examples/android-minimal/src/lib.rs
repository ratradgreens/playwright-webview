//! The app's native library. Linking playwright-webview is all it takes: the agent's JNI entry points
//! (`dev.pwwv.Pwwv`) come with it.

#[cfg(target_os = "android")]
extern crate playwright_webview;
