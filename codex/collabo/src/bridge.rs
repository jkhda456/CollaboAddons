//! HTTP(S) through the host: the request API on vsock port 1080 (collaboCore's
//! `engine/src/http.rs`, the one `hfetch` speaks). The guest has no TLS of its own for this: the
//! host makes the request under the app's network policy, adds the app's API keys (replacing a
//! header of the same name, so the placeholder key codex sends becomes the real one), and
//! streams the answer back.
//!
//!   request   METHOD URL\n  name: value\n  content-length: N\n  \n  <N bytes>
//!   response  STATUS TEXT\n  name: value\n  \n  <hex-length>\n<bytes>…  0\n  OK\n
//!   failure   ERROR kind: message\n    (instead of the status line, or as the trailer)
//!
//! `COLLABO_BRIDGE` picks the way: unset, it is vsock port 1080 in the guest (`HFETCH_PORT` names
//! another port) and off elsewhere; `tcp:HOST:PORT` speaks the protocol over TCP (the add-on's
//! tests on a development machine); `off` sends requests codex's usual way, over the guest's own
//! network and TLS.
//!
//! The host lets the guest set only some request headers (the defaults and the add-on's
//! `extraAllowedHeaders`) and refuses a request carrying another; such a header is left out and
//! the request sent again, and left out of later requests too.
//!
//! A failure the host reports instead of an answer (the policy refused the host, it could not be
//! reached, it timed out) becomes an HTTP error response with an OpenAI-style error body, which
//! codex shows, and retries when the status says it may.

use std::collections::HashSet;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::io::{self};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::task::Context;
use std::task::Poll;

use bytes::Bytes;
use futures::Stream;
use http::HeaderMap;
use http::HeaderName;
use http::HeaderValue;
use http::StatusCode;
use reqwest::ResponseBuilderExt;
use tokio::sync::mpsc;
use tokio::sync::oneshot;

const DEFAULT_PORT: u32 = 1080;

/// Request headers that are not the guest's to set: framing (the host frames the request), the
/// answer's compression (the host decodes it) and hop-by-hop ones.
const NOT_SENT: [&str; 11] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "upgrade",
    "te",
    "trailer",
    "accept-encoding",
    "proxy-authorization",
    "proxy-connection",
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Endpoint {
    Vsock(u32),
    Tcp(String),
}

fn endpoint() -> Option<&'static Endpoint> {
    static ENDPOINT: OnceLock<Option<Endpoint>> = OnceLock::new();
    ENDPOINT
        .get_or_init(|| {
            let port = std::env::var("HFETCH_PORT")
                .ok()
                .and_then(|port| port.parse().ok())
                .unwrap_or(DEFAULT_PORT);
            parse_endpoint(
                std::env::var("COLLABO_BRIDGE").ok().as_deref(),
                cfg!(all(target_arch = "wasm32", target_os = "linux")),
                port,
            )
        })
        .as_ref()
}

fn parse_endpoint(spec: Option<&str>, in_guest: bool, port: u32) -> Option<Endpoint> {
    match spec.map(str::trim) {
        None | Some("") => in_guest.then_some(Endpoint::Vsock(port)),
        Some("off" | "0" | "no" | "false") => None,
        Some(spec) => {
            if let Some(address) = spec.strip_prefix("tcp:") {
                Some(Endpoint::Tcp(address.to_string()))
            } else if let Some(port) = spec.strip_prefix("vsock:") {
                port.parse().ok().map(Endpoint::Vsock)
            } else {
                Some(Endpoint::Vsock(port))
            }
        }
    }
}

/// Does codex send its HTTP requests through the host?
pub fn enabled() -> bool {
    endpoint().is_some()
}

/// Headers the host refused in this process, left out from then on.
fn refused() -> &'static Mutex<HashSet<String>> {
    static REFUSED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    REFUSED.get_or_init(Default::default)
}

/// A failure the host (or the way to it) reported instead of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure {
    /// The host's kind (denied, timeout, network, bad-request, header-not-allowed), or "io".
    kind: String,
    message: String,
}

impl Failure {
    fn new(kind: &str, message: impl Into<String>) -> Self {
        Self {
            kind: kind.to_string(),
            message: message.into(),
        }
    }

    fn io(error: io::Error) -> Self {
        Self::new("io", error.to_string())
    }
}

/// What goes to the host: everything but the body is plain text.
struct Outgoing {
    method: String,
    url: String,
    headers: HeaderMap,
    body: Bytes,
}

type Head = (StatusCode, HeaderMap);

/// Sends `request` through the host and returns its answer, the body streamed as it arrives.
///
/// The `Err` case is only a failure to read a streamed request body (reqwest's own error); a
/// failure on the host's side is an error response (see the module's documentation).
pub async fn execute(request: reqwest::Request) -> Result<reqwest::Response, reqwest::Error> {
    let endpoint = endpoint()
        .cloned()
        .unwrap_or(Endpoint::Vsock(DEFAULT_PORT));
    send(endpoint, request).await
}

async fn send(
    endpoint: Endpoint,
    mut request: reqwest::Request,
) -> Result<reqwest::Response, reqwest::Error> {
    let url = request.url().clone();
    let body = match request.body_mut().take() {
        None => Bytes::new(),
        Some(body) => collect(body).await?,
    };
    let outgoing = Outgoing {
        method: request.method().as_str().to_string(),
        url: url.to_string(),
        headers: request.headers().clone(),
        body,
    };
    let timeout = request.timeout().copied();

    let socket = Arc::new(Socket::default());
    let (head_sender, head) = oneshot::channel();
    let (chunk_sender, chunks) = mpsc::channel(16);
    let worker_socket = Arc::clone(&socket);
    let spawned = std::thread::Builder::new()
        .name("collabo-http".to_string())
        .spawn(move || exchange(&endpoint, &outgoing, head_sender, chunk_sender, &worker_socket));
    if let Err(error) = spawned {
        return Ok(failure_response(&url, &Failure::io(error)));
    }

    let placeholder_key = outgoing_carries_placeholder(&request);
    let head = match timeout {
        Some(timeout) => match tokio::time::timeout(timeout, head).await {
            Ok(head) => head,
            Err(_) => {
                socket.shutdown();
                let failure = Failure::new("timeout", "no answer within the request's timeout");
                return Ok(failure_response(&url, &failure));
            }
        },
        None => head.await,
    };
    match head.unwrap_or_else(|_| Err(Failure::new("io", "the request API connection ended"))) {
        Ok((status, _)) if status == StatusCode::UNAUTHORIZED && placeholder_key => {
            socket.shutdown();
            let failure = Failure::new(
                "no-api-key",
                "the API refused the key because there is none: the app gave no API key for this \
                 host. Give the add-on an apiKey (it stays on the host), or sign in with a \
                 ChatGPT account: codex login --device-auth",
            );
            Ok(failure_response(&url, &failure))
        }
        Ok((status, headers)) => {
            let mut builder = http::Response::builder().status(status).url(url);
            if let Some(map) = builder.headers_mut() {
                *map = headers;
            }
            let body = reqwest::Body::wrap_stream(Answer { chunks, socket });
            Ok(builder
                .body(body)
                .map(reqwest::Response::from)
                .unwrap_or_else(|error| {
                    failure_response(request.url(), &Failure::new("protocol", error.to_string()))
                }))
        }
        Err(failure) => {
            tracing::warn!(kind = %failure.kind, message = %failure.message, %url, "the host's request API failed");
            Ok(failure_response(&url, &failure))
        }
    }
}

/// Does the request carry the placeholder key (the host was to replace it with the app's)?
fn outgoing_carries_placeholder(request: &reqwest::Request) -> bool {
    request
        .headers()
        .get(http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.ends_with(crate::settings::HOST_KEY_PLACEHOLDER))
}

/// The request body, whole: the request API takes a length up front.
async fn collect(body: reqwest::Body) -> Result<Bytes, reqwest::Error> {
    if let Some(bytes) = body.as_bytes() {
        return Ok(Bytes::copy_from_slice(bytes));
    }
    let mut body = Box::pin(body);
    let mut collected = Vec::new();
    while let Some(frame) =
        futures::future::poll_fn(|cx| http_body::Body::poll_frame(body.as_mut(), cx)).await
    {
        if let Ok(data) = frame?.into_data() {
            collected.extend_from_slice(&data);
        }
    }
    Ok(Bytes::from(collected))
}

/// An error response for a failure on the host's side, in the shape of the OpenAI API's errors.
fn failure_response(url: &reqwest::Url, failure: &Failure) -> reqwest::Response {
    let status = match failure.kind.as_str() {
        "denied" => StatusCode::FORBIDDEN,
        "no-api-key" => StatusCode::UNAUTHORIZED,
        "bad-request" | "header-not-allowed" => StatusCode::BAD_REQUEST,
        "timeout" => StatusCode::GATEWAY_TIMEOUT,
        _ => StatusCode::BAD_GATEWAY,
    };
    let body = serde_json::json!({
        "error": {
            "message": format!("collaboCore host ({}): {}", failure.kind, failure.message),
            "type": format!("collabo_{}", failure.kind.replace('-', "_")),
            "code": format!("collabo_{}", failure.kind.replace('-', "_")),
        }
    });
    let response = http::Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "application/json")
        .url(url.clone())
        .body(body.to_string())
        .unwrap_or_else(|_| http::Response::new(String::new()));
    reqwest::Response::from(response)
}

/// The descriptor of the connection in use, so that dropping the answer can end a read that is
/// waiting for more (an idle event stream) instead of leaving its thread behind.
#[derive(Default)]
struct Socket(Mutex<Option<i32>>);

impl Socket {
    fn set(&self, fd: i32) {
        *self.lock() = Some(fd);
    }

    /// Called by the worker before it closes the descriptor.
    fn clear(&self) {
        *self.lock() = None;
    }

    fn shutdown(&self) {
        if let Some(fd) = *self.lock() {
            // SAFETY: the descriptor is open: the worker clears it, under this lock, before it
            // closes it.
            unsafe { libc::shutdown(fd, libc::SHUT_RDWR) };
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<i32>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The streamed body of an answer.
struct Answer {
    chunks: mpsc::Receiver<io::Result<Bytes>>,
    socket: Arc<Socket>,
}

impl Stream for Answer {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.chunks.poll_recv(cx)
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.socket.shutdown();
    }
}

trait Connection: Read + Write + Send {}
impl<T: Read + Write + Send> Connection for T {}

/// One exchange with the host, on its own thread (the connection is blocking I/O).
fn exchange(
    endpoint: &Endpoint,
    outgoing: &Outgoing,
    head_sender: oneshot::Sender<Result<Head, Failure>>,
    chunk_sender: mpsc::Sender<io::Result<Bytes>>,
    socket: &Socket,
) {
    let mut reader = loop {
        let left_out = refused()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let attempt = encode(outgoing, &left_out).and_then(|wire| {
            let (mut connection, fd) = connect(endpoint).map_err(Failure::io)?;
            socket.set(fd);
            connection
                .write_all(&wire)
                .and_then(|()| connection.write_all(&outgoing.body))
                .and_then(|()| connection.flush())
                .map_err(Failure::io)?;
            let mut reader = BufReader::with_capacity(64 * 1024, connection);
            read_head(&mut reader).map(|head| (head, reader))
        });
        match attempt {
            Ok((head, reader)) => {
                if head_sender.send(Ok(head)).is_err() {
                    socket.clear();
                    return;
                }
                break reader;
            }
            Err(failure) => {
                socket.clear();
                if failure.kind == "header-not-allowed"
                    && let Some(name) = refused_header(&failure.message)
                    && refused()
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(name.clone())
                {
                    tracing::debug!(header = %name, "the host refuses this request header; leaving it out");
                    continue;
                }
                let _ = head_sender.send(Err(failure));
                return;
            }
        }
    };
    loop {
        match read_chunk(&mut reader) {
            Ok(Some(chunk)) => {
                if chunk_sender.blocking_send(Ok(chunk)).is_err() {
                    break; // the answer was dropped
                }
            }
            Ok(None) => break,
            Err(error) => {
                let _ = chunk_sender.blocking_send(Err(error));
                break;
            }
        }
    }
    socket.clear();
}

/// The request head, less the headers that may not or cannot go.
fn encode(outgoing: &Outgoing, refused: &HashSet<String>) -> Result<Vec<u8>, Failure> {
    if outgoing.url.contains([' ', '\r', '\n']) {
        return Err(Failure::new("bad-request", "the URL contains whitespace"));
    }
    let mut head = format!("{} {}\n", outgoing.method, outgoing.url);
    for (name, value) in &outgoing.headers {
        let name = name.as_str();
        if NOT_SENT.contains(&name) || refused.contains(name) {
            continue;
        }
        let Ok(value) = value.to_str() else { continue };
        if value.contains(['\r', '\n']) {
            continue;
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push('\n');
    }
    if !outgoing.body.is_empty() {
        head.push_str(&format!("content-length: {}\n", outgoing.body.len()));
    }
    head.push('\n');
    Ok(head.into_bytes())
}

/// The header a `header-not-allowed` failure names: `request header "x-foo" is not allowed`.
fn refused_header(message: &str) -> Option<String> {
    let start = message.find('"')? + 1;
    let length = message[start..].find('"')?;
    let name = message[start..start + length].trim().to_ascii_lowercase();
    (!name.is_empty()).then_some(name)
}

fn read_line(reader: &mut impl BufRead) -> io::Result<String> {
    let mut line = Vec::new();
    if reader.read_until(b'\n', &mut line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the host closed the connection",
        ));
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    Ok(String::from_utf8_lossy(&line).into_owned())
}

fn read_head(reader: &mut impl BufRead) -> Result<Head, Failure> {
    let status_line = read_line(reader).map_err(Failure::io)?;
    if let Some(failure) = status_line.strip_prefix("ERROR ") {
        let (kind, message) = failure.split_once(": ").unwrap_or(("error", failure));
        return Err(Failure::new(kind, message));
    }
    let status = status_line
        .split(' ')
        .next()
        .and_then(|code| code.parse::<u16>().ok())
        .and_then(|code| StatusCode::from_u16(code).ok())
        .ok_or_else(|| Failure::new("protocol", format!("malformed answer: {status_line}")))?;
    let mut headers = HeaderMap::new();
    loop {
        let line = read_line(reader).map_err(Failure::io)?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && let Ok(name) = HeaderName::from_bytes(name.trim().to_ascii_lowercase().as_bytes())
            && let Ok(value) = HeaderValue::from_str(value.trim())
        {
            headers.append(name, value);
        }
    }
    Ok((status, headers))
}

/// The next chunk of the body; `None` at its end. A failure the host reports in the trailer (the
/// upstream connection broke, the policy changed) is an error carrying its message.
fn read_chunk(reader: &mut impl BufRead) -> io::Result<Option<Bytes>> {
    let line = read_line(reader)?;
    let length = usize::from_str_radix(line.trim(), 16).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("malformed chunk length: {line}"),
        )
    })?;
    if length == 0 {
        let trailer = read_line(reader)?;
        return match trailer.strip_prefix("ERROR ") {
            None if trailer == "OK" => Ok(None),
            Some(failure) => Err(io::Error::other(format!("collaboCore host: {failure}"))),
            None => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("malformed trailer: {trailer}"),
            )),
        };
    }
    let mut chunk = vec![0; length];
    reader.read_exact(&mut chunk)?;
    Ok(Some(Bytes::from(chunk)))
}

fn connect(endpoint: &Endpoint) -> io::Result<(Box<dyn Connection>, i32)> {
    match endpoint {
        Endpoint::Tcp(address) => {
            let stream = std::net::TcpStream::connect(address)?;
            let fd = std::os::fd::AsRawFd::as_raw_fd(&stream);
            Ok((Box::new(stream), fd))
        }
        Endpoint::Vsock(port) => connect_vsock(*port)
            .map(|(file, fd)| (Box::new(file) as Box<dyn Connection>, fd))
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("cannot reach the host's request API on vsock port {port}: {error}"),
                )
            }),
    }
}

#[cfg(target_os = "linux")]
fn connect_vsock(port: u32) -> io::Result<(std::fs::File, i32)> {
    use std::os::fd::FromRawFd;
    const AF_VSOCK: libc::c_int = 40;
    const VMADDR_CID_HOST: u32 = 2;
    // <linux/vm_sockets.h>'s sockaddr_vm.
    #[repr(C)]
    struct SockaddrVm {
        family: libc::sa_family_t,
        reserved1: u16,
        port: u32,
        cid: u32,
        flags: u8,
        zero: [u8; 3],
    }
    let address = SockaddrVm {
        family: AF_VSOCK as libc::sa_family_t,
        reserved1: 0,
        port,
        cid: VMADDR_CID_HOST,
        flags: 0,
        zero: [0; 3],
    };
    // SAFETY: plain socket calls; the descriptor is owned by the File on success and closed here
    // on failure.
    unsafe {
        let fd = libc::socket(AF_VSOCK, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let result = libc::connect(
            fd,
            (&raw const address).cast::<libc::sockaddr>(),
            std::mem::size_of::<SockaddrVm>() as libc::socklen_t,
        );
        if result < 0 {
            let error = io::Error::last_os_error();
            libc::close(fd);
            return Err(error);
        }
        Ok((std::fs::File::from_raw_fd(fd), fd))
    }
}

#[cfg(not(target_os = "linux"))]
fn connect_vsock(_port: u32) -> io::Result<(std::fs::File, i32)> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "no vsock here; set COLLABO_BRIDGE=tcp:HOST:PORT",
    ))
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
