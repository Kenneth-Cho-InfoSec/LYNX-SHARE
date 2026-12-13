//! The live link's connection model. Port of the queue and state of `src/engine/LiveLink.{h,cpp}`.
//!
//! One WebSocket to the LYNX SHARE relay: a reader pushes events, a writer takes queued messages,
//! and the message thread drains what happened. Boundary: the socket, the TLS and the HTTP
//! upgrade are the `Transport` trait (WinHTTP / system libcurl in the C++). A fake transport
//! stands in for the relay in tests.
//!
//! The one small HTTP(S) request (`http`, for opening a room on Linux) is [`http_with`] over an
//! [`HttpTransport`]: the same fake stands in for libcurl in tests, and the helper applies the
//! C++ rules (unavailable → status 0, the 1 MiB body cap aborts the transfer). The production
//! transport is the system libcurl / WinHTTP binding in the app crate.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What happened on the link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The WebSocket is up (the relay's "welcome" text follows).
    Opened,
    /// A control message from the relay (JSON).
    Text(String),
    /// `[source peer][payload]`.
    Binary(Vec<u8>),
    /// The connection ended (`code`: the WebSocket close code, 0 = it could not connect / dropped).
    Closed { code: i32, why: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Connecting,
    Open,
    Closed,
}

impl State {
    fn from_i32(v: i32) -> State {
        match v {
            1 => State::Connecting,
            2 => State::Open,
            3 => State::Closed,
            _ => State::Idle,
        }
    }
}

#[derive(Default)]
struct Queue {
    outgoing: VecDeque<(bool, Vec<u8>)>,
    outgoing_bytes: usize,
    incoming: Vec<Event>,
    stopping: bool,
}

#[derive(Default)]
struct Inner {
    state: AtomicI32,
    queue: Mutex<Queue>,
    wake: Condvar,
}

/// The shared half of a connection: what the network side and the message thread both touch.
#[derive(Clone, Default)]
pub struct Link {
    inner: Arc<Inner>,
}

impl Link {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.inner.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn state(&self) -> State {
        State::from_i32(self.inner.state.load(Ordering::Relaxed))
    }

    /// Set by the transport as the connection advances.
    pub fn set_state(&self, state: State) {
        let value = match state {
            State::Idle => 0,
            State::Connecting => 1,
            State::Open => 2,
            State::Closed => 3,
        };
        self.inner.state.store(value, Ordering::Relaxed);
    }

    pub fn is_open(&self) -> bool {
        self.state() == State::Open
    }

    /// A reader's event (also for a fake transport).
    pub fn push(&self, event: Event) {
        self.lock().incoming.push(event);
    }

    /// What happened since the last call.
    pub fn events(&self) -> Vec<Event> {
        std::mem::take(&mut self.lock().incoming)
    }

    fn enqueue(&self, binary: bool, message: Vec<u8>) {
        let mut queue = self.lock();
        queue.outgoing_bytes += message.len();
        queue.outgoing.push_back((binary, message));
        drop(queue);
        self.inner.wake.notify_all();
    }

    /// Queues one binary message. Messages are sent in order.
    pub fn send(&self, message: Vec<u8>) {
        self.enqueue(true, message);
    }

    pub fn send_text(&self, text: &str) {
        self.enqueue(false, text.as_bytes().to_vec());
    }

    /// Bytes queued and not yet written (the media upload backs off on this).
    pub fn queued_bytes(&self) -> usize {
        self.lock().outgoing_bytes
    }

    /// The writer's next message: waits up to `wait_ms` for one (0: only what is queued now).
    pub fn next(&self, wait_ms: u64) -> Option<(bool, Vec<u8>)> {
        let mut queue = self.lock();
        if wait_ms > 0 {
            let deadline = Instant::now() + Duration::from_millis(wait_ms);
            while queue.outgoing.is_empty() && !queue.stopping {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (guard, _) = self.inner.wake.wait_timeout(queue, deadline - now).unwrap_or_else(|e| e.into_inner());
                queue = guard;
            }
        }
        let message = queue.outgoing.pop_front();
        if let Some((_, bytes)) = &message {
            queue.outgoing_bytes -= bytes.len();
        }
        message
    }

    /// Asks the writer to stop and wakes it.
    pub fn stop(&self) {
        self.lock().stopping = true;
        self.inner.wake.notify_all();
    }

    pub fn is_stopping(&self) -> bool {
        self.lock().stopping
    }

    fn reset(&self) {
        let mut queue = self.lock();
        queue.incoming.clear();
        queue.stopping = false;
    }
}

/// The network side (WinHTTP / system libcurl in the C++): it opens the WebSocket and drives
/// `link` from its own threads. `close` stops them and returns when they have stopped.
pub trait Transport: Send + Sync {
    fn open(&self, link: Link, url: &str, token: &str, user_agent: &str);
    fn close(&self);
}

/// The message thread's handle to the link.
pub struct Connection<T: Transport> {
    link: Link,
    transport: T,
}

impl<T: Transport> Connection<T> {
    pub fn new(transport: T) -> Self {
        Self { link: Link::new(), transport }
    }

    pub fn link(&self) -> Link {
        self.link.clone()
    }

    /// Connects in the background (`events()` tells how it went). A previous connection is closed
    /// first and what it still had to say is dropped.
    pub fn open(&self, url: &str, token: &str, user_agent: &str) {
        self.close();
        self.link.reset();
        self.link.set_state(State::Connecting);
        self.transport.open(self.link.clone(), url, token, user_agent);
    }

    pub fn send(&self, message: Vec<u8>) {
        self.link.send(message);
    }

    pub fn send_text(&self, text: &str) {
        self.link.send_text(text);
    }

    /// What happened since the last call.
    pub fn events(&self) -> Vec<Event> {
        self.link.events()
    }

    /// Closes (normal close 1000) and waits for the transport's threads.
    pub fn close(&self) {
        self.link.stop();
        self.transport.close();
        self.link.set_state(State::Closed);
    }

    pub fn is_open(&self) -> bool {
        self.link.is_open()
    }

    pub fn queued_bytes(&self) -> usize {
        self.link.queued_bytes()
    }
}

impl<T: Transport> Drop for Connection<T> {
    fn drop(&mut self) {
        self.link.stop();
        self.transport.close();
    }
}

// --- one small HTTP(S) request (the room opening) ---------------------------------------------------------------------

/// How much of a reply body is kept (the relay's answers are a few hundred bytes; more aborts).
pub const HTTP_BODY_LIMIT: usize = 1 << 20;

/// One small HTTP request, as the C++ `livelink::http` sends it (the system libcurl's options:
/// custom method, headers, url, user agent, connect timeout = `timeout_seconds`, total timeout
/// = twice that, body as POST fields when non-empty or the method is POST).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<String>,
    pub body: String,
    pub user_agent: String,
    pub timeout_seconds: i32,
}

/// The answer: `status` 0 = no connection (or the body cap aborted the transfer).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpAnswer {
    pub status: i32,
    pub body: String,
}

/// The network side of one HTTP request (system libcurl / WinHTTP in the C++): performs the
/// request and returns the HTTP status with the full body, or `None` when no connection came up.
pub trait HttpTransport: Send + Sync {
    /// Whether this computer can make HTTP(S) requests at all (curl too old or missing: false).
    fn available(&self) -> bool {
        true
    }

    fn perform(&self, request: &HttpRequest) -> Option<(i32, String)>;
}

/// Whether the transport can make HTTP requests (the C++ `httpAvailable()`).
pub fn http_available<T: HttpTransport>(transport: &T) -> bool {
    transport.available()
}

/// One small HTTP request through `transport`, with the C++ `http` rules: unavailable or no
/// connection → status 0 and an empty body; a body over [`HTTP_BODY_LIMIT`] keeps the first
/// 1 MiB and counts as no connection (the transfer aborts on overflow in the C++).
pub fn http_with<T: HttpTransport>(transport: &T, method: &str, url: &str, headers: &[String], body: &str, user_agent: &str, timeout_seconds: i32) -> HttpAnswer {
    if !transport.available() {
        return HttpAnswer::default();
    }
    let request = HttpRequest {
        method: method.to_string(),
        url: url.to_string(),
        headers: headers.to_vec(),
        body: body.to_string(),
        user_agent: user_agent.to_string(),
        timeout_seconds,
    };
    match transport.perform(&request) {
        None => HttpAnswer::default(),
        Some((status, answer_body)) => {
            if answer_body.len() > HTTP_BODY_LIMIT {
                let mut cut = HTTP_BODY_LIMIT;
                while cut > 0 && !answer_body.is_char_boundary(cut) {
                    cut -= 1;
                }
                HttpAnswer { status: 0, body: answer_body[..cut].to_string() }
            } else {
                HttpAnswer { status, body: answer_body }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::thread;

    #[derive(Default)]
    struct Opened {
        args: Mutex<Vec<(String, String, String)>>,
        closes: AtomicUsize,
    }

    struct Fake {
        opened: Arc<Opened>,
        auto_open: bool,
    }

    impl Transport for Fake {
        fn open(&self, link: Link, url: &str, token: &str, user_agent: &str) {
            self.opened.args.lock().unwrap().push((url.into(), token.into(), user_agent.into()));
            if self.auto_open {
                link.set_state(State::Open);
                link.push(Event::Opened);
            }
        }

        fn close(&self) {
            self.opened.closes.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn open_send_and_events() {
        let opened = Arc::new(Opened::default());
        let connection = Connection::new(Fake { opened: opened.clone(), auto_open: true });
        connection.open("ws://relay/v1/rooms/1/ws", "token", "LYNX/1");
        assert!(connection.is_open());
        assert_eq!(connection.events(), vec![Event::Opened]);
        assert_eq!(
            *opened.args.lock().unwrap(),
            vec![("ws://relay/v1/rooms/1/ws".to_string(), "token".to_string(), "LYNX/1".to_string())]
        );

        connection.send_text("hello");
        connection.send(vec![1, 2, 3]);
        assert_eq!(connection.queued_bytes(), 8);
        let link = connection.link();
        assert_eq!(link.next(0), Some((false, b"hello".to_vec())));
        assert_eq!(link.next(0), Some((true, vec![1, 2, 3])));
        assert_eq!(link.next(0), None);
        assert_eq!(connection.queued_bytes(), 0);

        link.push(Event::Binary(vec![9]));
        link.push(Event::Closed { code: 1000, why: "bye".into() });
        assert_eq!(connection.events(), vec![Event::Binary(vec![9]), Event::Closed { code: 1000, why: "bye".into() }]);
        connection.close();
        assert_eq!(opened.closes.load(Ordering::Relaxed), 2, "open closed the previous connection once, close once more");
        assert_eq!(connection.link().state(), State::Closed);
    }

    #[test]
    fn the_writer_waits_for_a_message() {
        let opened = Arc::new(Opened::default());
        let connection = Arc::new(Connection::new(Fake { opened, auto_open: false }));
        connection.open("ws://x", "t", "u");
        let link = connection.link();
        let sender = link.clone();
        let thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            sender.send(vec![7]);
        });
        assert_eq!(link.next(1000), Some((true, vec![7])), "next should wait for the queued message");
        thread.join().unwrap();
    }

    #[test]
    fn reopening_drops_the_old_connection_events() {
        let opened = Arc::new(Opened::default());
        let connection = Connection::new(Fake { opened: opened.clone(), auto_open: true });
        connection.open("ws://first", "t", "u");
        let _ = connection.events();
        connection.open("ws://second", "t", "u");
        assert_eq!(opened.closes.load(Ordering::Relaxed), 2, "open closes the previous connection (and drop closes again)");
        assert_eq!(connection.events(), vec![Event::Opened]);
        assert_eq!(opened.args.lock().unwrap().last().unwrap().0, "ws://second");
    }
}
