//! Small HTTP client for map services: timeouts, retries with back-off, cancellation, and error
//! texts that name the server but never the address, because addresses can carry API keys.

use std::time::Duration;

use crate::cancel::Job;

pub const USER_AGENT: &str = concat!("uyuflow/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum HttpError {
    #[error("Cancelled.")]
    Cancelled,
    #[error("Could not connect to {host}. Check the internet connection, or work from a local file.")]
    Offline { host: String },
    #[error("{host} did not answer in time. Try again later or choose a smaller area.")]
    Timeout { host: String },
    #[error("{host} is limiting requests{}. Wait and try again.", wait_text(*.wait))]
    RateLimited { host: String, wait: Option<Duration> },
    #[error("{host} answered with HTTP status {status}{}", detail_text(.detail))]
    Status { host: String, status: u16, detail: String },
    /// The answer arrived but reports a problem or cannot be used.
    #[error("{host}: {detail}")]
    Answer { host: String, detail: String },
    #[error("The server address is not valid. It must look like https://server/path.")]
    BadAddress,
}

fn wait_text(wait: Option<Duration>) -> String {
    wait.map_or_else(String::new, |w| format!(" for another {} s", w.as_secs().max(1)))
}

fn detail_text(d: &str) -> String {
    if d.is_empty() { ".".into() } else { format!(": {d}") }
}

/// One request: `form` makes it a POST.
#[derive(Clone, Default)]
pub struct Request {
    pub url: String,
    pub query: Vec<(&'static str, String)>,
    pub form: Option<Vec<(&'static str, String)>>,
    pub headers: Vec<(&'static str, String)>,
    /// Keys used by this request; they are blanked in every message.
    pub secrets: Vec<String>,
    pub timeout: Duration,
    pub max_bytes: u64,
}

impl Request {
    pub fn new(url: impl Into<String>, timeout: Duration) -> Self {
        Self { url: url.into(), timeout, max_bytes: 64 << 20, ..Self::default() }
    }

    /// Host name without scheme, credentials, port or path.
    pub fn host(&self) -> &str {
        let rest = self.url.split_once("://").map_or("", |(_, r)| r);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.rsplit('@').next().unwrap_or("");
        if host.starts_with('[') {
            host.split_inclusive(']').next().unwrap_or("")
        } else {
            host.split(':').next().unwrap_or("")
        }
    }

    fn is_local(&self) -> bool {
        matches!(self.host(), "localhost" | "127.0.0.1" | "[::1]")
    }

    fn redact(&self, text: &str) -> String {
        self.secrets.iter().filter(|s| !s.is_empty()).fold(text.to_owned(), |t, s| t.replace(s.as_str(), "***"))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Response {
    pub status: u16,
    /// `Retry-After` header.
    pub retry_after: Option<Duration>,
    pub body: String,
}

/// Why an answer with status 200 cannot be used.
#[derive(Debug, Clone, PartialEq)]
pub enum Reject {
    /// Temporary: ask again.
    Retry(String),
    /// Quota used up for the moment: wait longer, then ask again.
    RateLimited,
    Fatal(String),
}

#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    pub attempts: u32,
    /// Wait after the first failure; doubles each time.
    pub delay: Duration,
    /// The same after "too many requests" without a `Retry-After` header.
    pub rate_limit_delay: Duration,
    /// A server asking for a longer pause than this is given up on.
    pub max_wait: Duration,
}

type Transport = dyn Fn(&Request) -> Result<Response, HttpError> + Send + Sync;

pub struct Http {
    send: Box<Transport>,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Http {
    pub fn new() -> Self {
        let agent: ureq::Agent =
            ureq::Agent::config_builder().http_status_as_error(false).user_agent(USER_AGENT).build().into();
        Self { send: Box::new(move |r| send(&agent, r)) }
    }

    /// Client that answers from `f` instead of the network.
    pub fn with_transport(f: impl Fn(&Request) -> Result<Response, HttpError> + Send + Sync + 'static) -> Self {
        Self { send: Box::new(f) }
    }

    /// Sends the request and hands a successful body to `read`. Timeouts, dropped connections,
    /// 429 and 5xx answers are repeated according to `retry`.
    pub fn call<T>(
        &self,
        request: &Request,
        retry: RetryPolicy,
        job: &Job,
        mut read: impl FnMut(&str) -> Result<T, Reject>,
    ) -> Result<T, HttpError> {
        let host = || request.host().to_owned();
        if request.host().is_empty() {
            return Err(HttpError::BadAddress);
        }
        let mut attempt = 0;
        loop {
            if job.is_cancelled() {
                return Err(HttpError::Cancelled);
            }
            let step = 2u32.saturating_pow(attempt);
            // (error to report if this was the last attempt, wait before the next one)
            let (error, wait) = match (self.send)(request) {
                Ok(r) if r.status == 429 => {
                    let wait = r.retry_after.unwrap_or(retry.rate_limit_delay.saturating_mul(step).min(retry.max_wait));
                    (HttpError::RateLimited { host: host(), wait: r.retry_after }, Some(wait))
                }
                Ok(r) if (200..300).contains(&r.status) => match read(&r.body) {
                    Ok(v) => return Ok(v),
                    Err(Reject::Fatal(d)) => {
                        return Err(HttpError::Answer { host: host(), detail: request.redact(&d) });
                    }
                    Err(Reject::Retry(d)) => (
                        HttpError::Answer { host: host(), detail: request.redact(&d) },
                        Some(retry.delay.saturating_mul(step)),
                    ),
                    Err(Reject::RateLimited) => (
                        HttpError::RateLimited { host: host(), wait: None },
                        Some(retry.rate_limit_delay.saturating_mul(step).min(retry.max_wait)),
                    ),
                },
                Ok(r) => {
                    let wait = r.retry_after.unwrap_or(retry.delay.saturating_mul(step));
                    let detail = request.redact(&readable(&r.body));
                    (HttpError::Status { host: host(), status: r.status, detail }, (r.status >= 500).then_some(wait))
                }
                Err(e @ HttpError::Timeout { .. }) => (e, Some(retry.delay.saturating_mul(step))),
                Err(e) => return Err(e),
            };
            attempt += 1;
            match wait {
                Some(w) if attempt < retry.attempts && w <= retry.max_wait => pause(w, job)?,
                _ => return Err(error),
            }
        }
    }
}

/// Sleeps in short steps so that a cancelled job ends promptly.
fn pause(total: Duration, job: &Job) -> Result<(), HttpError> {
    let end = std::time::Instant::now() + total;
    loop {
        if job.is_cancelled() {
            return Err(HttpError::Cancelled);
        }
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}

/// First readable words of an error page: the `reason` of a JSON body, or the text of an HTML page.
fn readable(body: &str) -> String {
    let json = serde_json::from_str::<serde_json::Value>(body).ok();
    let field = |k: &str| json.as_ref()?.get(k)?.as_str().map(str::to_owned);
    if let Some(t) = field("reason").or_else(|| field("error_message")).or_else(|| field("message")) {
        return t;
    }
    let mut text = String::new();
    let mut tag = false;
    for c in body.chars().take(20_000) {
        match c {
            '<' => tag = true,
            '>' => {
                tag = false;
                text.push(' ');
            }
            _ if !tag => text.push(c),
            _ => {}
        }
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ").replace("&quot;", "\"");
    // Overpass explains the problem after its standard preamble.
    let from = text.find("Error").unwrap_or(0);
    text[from..].chars().take(200).collect()
}

fn retry_after(value: &str) -> Option<Duration> {
    if let Ok(s) = value.trim().parse::<u64>() {
        return Some(Duration::from_secs(s));
    }
    let at = time::OffsetDateTime::parse(value.trim(), &time::format_description::well_known::Rfc2822).ok()?;
    Some((at - time::OffsetDateTime::now_utc()).try_into().unwrap_or(Duration::ZERO))
}

fn send(agent: &ureq::Agent, r: &Request) -> Result<Response, HttpError> {
    let https = r.url.starts_with("https://");
    if !https && !(r.url.starts_with("http://") && (r.secrets.is_empty() || r.is_local())) {
        return Err(if r.secrets.is_empty() {
            HttpError::BadAddress
        } else {
            HttpError::Answer {
                host: r.host().into(),
                detail: "an access key is only sent over https://. Correct the address.".into(),
            }
        });
    }
    let query = r.query.iter().map(|(k, v)| (*k, v.as_str()));
    // A redirect could carry a key to another server.
    let redirects = if r.secrets.is_empty() { 3 } else { 0 };
    macro_rules! prepared {
        ($b:expr) => {{
            let mut b = $b
                .query_pairs(query)
                .config()
                .timeout_global(Some(r.timeout))
                .max_redirects(redirects)
                .max_redirects_will_error(false)
                .build();
            for (k, v) in &r.headers {
                b = b.header(*k, v.as_str());
            }
            b
        }};
    }
    let sent = match &r.form {
        Some(form) => prepared!(agent.post(&r.url)).send_form(form.iter().map(|(k, v)| (*k, v.as_str()))),
        None => prepared!(agent.get(&r.url)).call(),
    };
    let mut res = sent.map_err(|e| explain(&e, r))?;
    let retry_after = res.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(retry_after);
    let status = res.status().as_u16();
    let body = res.body_mut().with_config().limit(r.max_bytes).lossy_utf8(true).read_to_string();
    Ok(Response { status, retry_after, body: body.map_err(|e| explain(&e, r))? })
}

/// The library's own texts may quote the full address, so they are not passed on.
fn explain(e: &ureq::Error, r: &Request) -> HttpError {
    use std::io::ErrorKind as K;
    let host = r.host().to_owned();
    let answer = |detail: &str| HttpError::Answer { host: host.clone(), detail: detail.into() };
    match e {
        ureq::Error::Timeout(_) => HttpError::Timeout { host },
        ureq::Error::Io(io) => match io.kind() {
            K::TimedOut
            | K::WouldBlock
            | K::ConnectionReset
            | K::ConnectionAborted
            | K::UnexpectedEof
            | K::BrokenPipe => HttpError::Timeout { host },
            _ => HttpError::Offline { host },
        },
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => HttpError::Offline { host },
        ureq::Error::BodyExceedsLimit(_) => {
            answer(&format!("the answer is larger than {} MB. Choose a smaller area.", r.max_bytes >> 20))
        }
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
            answer("the secure connection failed. A proxy or an outdated system clock can cause this.")
        }
        ureq::Error::BadUri(_) => HttpError::BadAddress,
        ureq::Error::Http(_) => answer("the address or the key contains characters that cannot be sent."),
        _ => answer("the request failed."),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    pub(crate) const FAST: RetryPolicy = RetryPolicy {
        attempts: 3,
        delay: Duration::ZERO,
        rate_limit_delay: Duration::ZERO,
        max_wait: Duration::from_secs(1),
    };

    pub(crate) fn ok(body: impl Into<String>) -> Result<Response, HttpError> {
        Ok(Response { status: 200, retry_after: None, body: body.into() })
    }

    /// Client that plays back `answers` in order and counts the calls.
    fn script(answers: Vec<Result<Response, HttpError>>) -> (Http, Arc<Mutex<usize>>) {
        let (n, answers) = (Arc::new(Mutex::new(0)), Mutex::new(answers.into_iter()));
        let count = n.clone();
        let http = Http::with_transport(move |_| {
            *count.lock().unwrap() += 1;
            answers.lock().unwrap().next().expect("one call too many")
        });
        (http, n)
    }

    fn status(status: u16, body: &str) -> Result<Response, HttpError> {
        Ok(Response { status, retry_after: None, body: body.into() })
    }

    fn request() -> Request {
        let mut r = Request::new("https://user@maps.example.org:8443/key/SECRET/api?x=1", Duration::from_secs(1));
        r.secrets = vec!["SECRET".into()];
        r
    }

    fn text(b: &str) -> Result<String, Reject> {
        Ok(b.to_owned())
    }

    #[test]
    fn temporary_failures_are_repeated_and_permanent_ones_are_not() {
        let timeout = Err(HttpError::Timeout { host: "h".into() });
        let (http, n) = script(vec![status(503, ""), timeout, ok("fine")]);
        assert_eq!(http.call(&request(), FAST, &Job::default(), text), Ok("fine".into()));
        assert_eq!(*n.lock().unwrap(), 3);

        let (http, n) = script(vec![status(400, r#"{"error":true,"reason":"bad SECRET value"}"#)]);
        let e = http.call(&request(), FAST, &Job::default(), text).unwrap_err();
        assert_eq!(e.to_string(), "maps.example.org answered with HTTP status 400: bad *** value");
        assert_eq!(*n.lock().unwrap(), 1);

        let (http, n) = script(vec![Err(HttpError::Offline { host: "h".into() })]);
        assert!(matches!(http.call(&request(), FAST, &Job::default(), text), Err(HttpError::Offline { .. })));
        assert_eq!(*n.lock().unwrap(), 1);
    }

    #[test]
    fn rate_limits_honour_the_servers_wait() {
        let limited = |s| Ok(Response { status: 429, retry_after: Some(Duration::from_secs(s)), body: String::new() });
        let (http, _) = script(vec![limited(1), ok("later")]);
        let t = std::time::Instant::now();
        assert_eq!(http.call(&request(), FAST, &Job::default(), text), Ok("later".into()));
        assert!(t.elapsed() >= Duration::from_secs(1));
        // Longer than max_wait: report instead of blocking.
        let (http, n) = script(vec![limited(90)]);
        let e = http.call(&request(), FAST, &Job::default(), text).unwrap_err();
        assert!(e.to_string().contains("for another 90 s"), "{e}");
        assert_eq!(*n.lock().unwrap(), 1);
    }

    #[test]
    fn cancelling_interrupts_the_wait() {
        let job = Job::default();
        let j = job.clone();
        let http = Http::with_transport(move |_| {
            j.cancel();
            status(503, "")
        });
        let slow = RetryPolicy { delay: Duration::from_secs(30), max_wait: Duration::from_secs(60), ..FAST };
        let t = std::time::Instant::now();
        assert_eq!(http.call(&request(), slow, &job, text), Err(HttpError::Cancelled));
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn hosts_and_headers_are_parsed() {
        assert_eq!(request().host(), "maps.example.org");
        assert_eq!(Request::new("http://[::1]:80/x", Duration::ZERO).host(), "[::1]");
        assert_eq!(Request::new("no address", Duration::ZERO).host(), "");
        assert_eq!(retry_after("120"), Some(Duration::from_secs(120)));
        assert_eq!(retry_after("Wed, 21 Oct 2015 07:28:00 GMT"), Some(Duration::ZERO));
        assert_eq!(retry_after("soon"), None);
        let page =
            "<html><body><p>The data is from OSM.</p><p><strong>Error</strong>: line 1: parse error</p></body></html>";
        assert_eq!(readable(page), "Error : line 1: parse error");
    }

    #[test]
    fn keys_never_travel_unencrypted() {
        let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
        let mut r = request();
        r.url = "http://maps.example.org/SECRET".into();
        let e = send(&agent, &r).unwrap_err().to_string();
        assert!(e.contains("https://") && !e.contains("SECRET"), "{e}");
        assert_eq!(send(&agent, &Request::new("ftp://x/y", Duration::ZERO)).unwrap_err(), HttpError::BadAddress);
    }

    #[test]
    fn a_real_socket_round_trip() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let seen = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let (mut buf, mut n) = ([0u8; 4096], 0);
            while !String::from_utf8_lossy(&buf[..n]).contains("data=") {
                n += s.read(&mut buf[n..]).unwrap();
            }
            s.write_all(b"HTTP/1.1 429 Too Many\r\nRetry-After: 7\r\nContent-Length: 2\r\n\r\nno").unwrap();
            String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase()
        });
        let mut r = Request::new(format!("http://127.0.0.1:{port}/api"), Duration::from_secs(5));
        r.form = Some(vec![("data", "a b&c".into())]);
        let once = RetryPolicy { attempts: 1, ..FAST };
        let e = Http::new().call(&r, once, &Job::default(), text).unwrap_err();
        assert_eq!(e, HttpError::RateLimited { host: "127.0.0.1".into(), wait: Some(Duration::from_secs(7)) });
        let seen = seen.join().unwrap();
        assert!(seen.starts_with("post /api") && seen.contains(&format!("user-agent: {USER_AGENT}")), "{seen}");
        assert!(seen.contains("data=a+b%26c") || seen.contains("data=a%20b%26c"), "{seen}");
    }
}
