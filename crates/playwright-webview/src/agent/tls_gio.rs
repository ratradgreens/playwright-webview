//! TLS for `context.request` on Linux through GIO (glib-networking), the TLS stack WebKitGTK itself
//! uses. It is already loaded by every Linux webview, verifies against the system trust store, and has a
//! stable ABI, unlike linking OpenSSL directly (distros ship different major versions: Fedora 45 has
//! libssl.so.4, Debian 13 libssl.so.3), and it adds no TLS code to the binary, unlike rustls.

use gio::prelude::*;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A ureq TLS connector. `timeout` (whole seconds, rounded up; none = wait forever) bounds every
/// blocking read and write, since GIO's sockets ignore the socket timeouts ureq sets.
pub(crate) struct GioTls {
    timeout: u32,
}

impl GioTls {
    pub fn new(timeout: Option<Duration>) -> Arc<GioTls> {
        let timeout = timeout.map(|d| d.as_secs_f64().ceil().clamp(1.0, u32::MAX as f64) as u32).unwrap_or(0);
        Arc::new(GioTls { timeout })
    }
}

impl ureq::TlsConnector for GioTls {
    fn connect(&self, dns_name: &str, io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        let fail = |what: &str, e: &dyn std::fmt::Display| ureq::Error::from(io::Error::other(format!("TLS {what}: {e}")));
        let tcp = io.socket().ok_or_else(|| fail("setup", &"no socket"))?.try_clone().map_err(|e| fail("setup", &e))?;
        let port = tcp.peer_addr().map(|a| a.port()).unwrap_or(443);
        // The GSocket owns a duplicate of the descriptor; `tcp` keeps the original for ureq.
        let dup = tcp.try_clone().map_err(|e| fail("setup", &e))?;
        let socket = gio::Socket::from_fd(OwnedFd::from(dup)).map_err(|e| fail("setup", &e))?;
        socket.set_timeout(self.timeout);
        let conn = socket.connection_factory_create_connection();
        let identity = gio::NetworkAddress::new(dns_name, port);
        let tls =
            gio::TlsClientConnection::new(&conn, Some(&identity)).map_err(|e| fail("is not available (install glib-networking)", &e))?;
        tls.handshake(None::<&gio::Cancellable>).map_err(|e| fail("handshake", &e))?;
        let stream: gio::IOStream = tls.upcast();
        Ok(Box::new(GioStream {
            inner: Mutex::new(Inner { input: stream.input_stream(), output: stream.output_stream(), _stream: stream }),
            tcp,
        }))
    }
}

struct Inner {
    input: gio::InputStream,
    output: gio::OutputStream,
    _stream: gio::IOStream,
}

// SAFETY: the GIO streams are only used through the mutex, one call at a time; GObject reference counting
// is atomic, and GIO streams may be used from any thread as long as calls do not overlap.
unsafe impl Send for Inner {}

struct GioStream {
    inner: Mutex<Inner>,
    tcp: TcpStream,
}

impl std::fmt::Debug for GioStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GioStream").field("tcp", &self.tcp).finish()
    }
}

fn io_err(e: glib::Error) -> io::Error {
    match e.kind::<gio::IOErrorEnum>() {
        Some(gio::IOErrorEnum::TimedOut) => io::Error::new(io::ErrorKind::TimedOut, e.to_string()),
        Some(k) => io::Error::new(k.into(), e.to_string()),
        None => io::Error::other(e.to_string()),
    }
}

impl Read for GioStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let inner = self.inner.get_mut().map_err(|_| io::Error::other("TLS stream poisoned"))?;
        inner.input.read(buf, None::<&gio::Cancellable>).map_err(io_err)
    }
}

impl Write for GioStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let inner = self.inner.get_mut().map_err(|_| io::Error::other("TLS stream poisoned"))?;
        inner.output.write(buf, None::<&gio::Cancellable>).map(|n| n as usize).map_err(io_err)
    }

    fn flush(&mut self) -> io::Result<()> {
        let inner = self.inner.get_mut().map_err(|_| io::Error::other("TLS stream poisoned"))?;
        inner.output.flush(None::<&gio::Cancellable>).map_err(io_err)
    }
}

impl ureq::ReadWrite for GioStream {
    fn socket(&self) -> Option<&TcpStream> {
        Some(&self.tcp)
    }
}
