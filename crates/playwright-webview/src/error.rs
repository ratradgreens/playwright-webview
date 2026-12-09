/// Errors returned by [`crate::attach`].
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// Binding the loopback listener failed (for example, the port in `PLAYWRIGHT_WEBVIEW_PORT` is in use).
    Bind(std::io::Error),
    /// The webview is not supported on this platform or build.
    Unsupported(&'static str),
    /// The agent is already attached to a webview in this process.
    AlreadyAttached,
    /// Writing the endpoint file failed.
    EndpointFile(std::io::Error),
    /// The webview refused a call the agent needs to attach.
    Webview(String),
    /// Another client is already connected to this agent.
    Busy,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Bind(e) => write!(f, "playwright-webview: cannot bind 127.0.0.1: {e}"),
            Error::Unsupported(what) => write!(f, "playwright-webview: not supported: {what}"),
            Error::AlreadyAttached => write!(f, "playwright-webview: already attached to a webview in this process"),
            Error::EndpointFile(e) => write!(f, "playwright-webview: cannot write the endpoint file: {e}"),
            Error::Webview(e) => write!(f, "playwright-webview: the webview refused a setup call: {e}"),
            Error::Busy => write!(f, "playwright-webview: another client is already connected to this agent"),
        }
    }
}

impl std::error::Error for Error {}
