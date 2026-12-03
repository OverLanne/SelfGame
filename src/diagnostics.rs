use axum::{
    extract::{MatchedPath, Request, State},
    http::{HeaderValue, Method, header},
    middleware::Next,
    response::Response,
};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct Logger {
    queue: mpsc::Sender<Record>,
    run: Uuid,
    dropped: Arc<AtomicUsize>,
}

enum Record {
    Event(Value),
    Flush(oneshot::Sender<()>),
}

impl Logger {
    pub fn new(path: PathBuf) -> Self {
        let (queue, mut records) = mpsc::channel(256);
        let dropped = Arc::new(AtomicUsize::new(0));
        let dropped_events = dropped.clone();
        std::thread::spawn(move || {
            let mut file = open_log(&path).ok();
            let mut size = file
                .as_ref()
                .and_then(|f| f.metadata().ok())
                .map_or(0, |metadata| metadata.len());
            while let Some(record) = records.blocking_recv() {
                match record {
                    Record::Event(mut value) => {
                        let dropped = dropped_events.swap(0, Ordering::Relaxed);
                        if dropped > 0 {
                            value["droppedEvents"] = json!(dropped);
                        }
                        let line = value.to_string() + "\n";
                        if size + line.len() as u64 > MAX_LOG_BYTES {
                            file = rotate(&path).ok();
                            size = 0;
                        }
                        if let Some(output) = &mut file {
                            if output.write_all(line.as_bytes()).is_ok() {
                                size += line.len() as u64;
                                continue;
                            }
                            file = None;
                        }
                        eprint!("{line}");
                    }
                    Record::Flush(ack) => {
                        if let Some(output) = &mut file {
                            let _ = output.flush();
                        }
                        let _ = ack.send(());
                    }
                }
            }
        });
        Self {
            queue,
            run: Uuid::new_v4(),
            dropped,
        }
    }

    pub fn event(&self, name: &str, data: Value) {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let line = json!({"timeMs":time,"runId":self.run,"pid":std::process::id(),"event":name,"data":data});
        if self.queue.try_send(Record::Event(line)).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub async fn flush(&self) {
        let (send, receive) = oneshot::channel();
        if self.queue.send(Record::Flush(send)).await.is_ok() {
            let _ = receive.await;
        }
    }
}

fn open_log(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

fn rotate(path: &Path) -> io::Result<File> {
    let backup = path.with_extension("jsonl.1");
    match std::fs::remove_file(&backup) {
        Ok(()) => (),
        Err(err) if err.kind() == io::ErrorKind::NotFound => (),
        Err(err) => return Err(err),
    }
    std::fs::rename(path, backup)?;
    open_log(path)
}

pub fn page_id(raw: Option<&str>) -> Option<Uuid> {
    raw.filter(|value| value.len() == 36)
        .and_then(|value| Uuid::parse_str(value).ok())
}

pub async fn request(State(log): State<Logger>, request: Request, next: Next) -> Response {
    let peer = request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|info| info.0);
    let path = request.uri().path();
    let document_route = path == "/" || path.starts_with("/join/") || path.starts_with("/display/");
    let route = if path == "/" {
        "/".to_owned()
    } else if path.starts_with("/join/") {
        "/join/{room}".to_owned()
    } else if path.starts_with("/display/") {
        "/display/{room}".to_owned()
    } else if path.starts_with("/assets/") {
        "/assets/{file}".to_owned()
    } else if let Some(matched) = request.extensions().get::<MatchedPath>() {
        matched.as_str().to_owned()
    } else {
        return next.run(request).await;
    };
    let started = Instant::now();
    let method = request.method().clone();
    let page = page_id(
        request
            .headers()
            .get("x-selfgame-page")
            .and_then(|value| value.to_str().ok()),
    );
    let page = page.or_else(|| {
        if !route.ends_with("/live") {
            return None;
        }
        let value = request
            .uri()
            .query()?
            .split('&')
            .find_map(|pair| pair.strip_prefix("diag="));
        page_id(value)
    });
    let user_navigation = request
        .headers()
        .get("sec-fetch-user")
        .is_some_and(|value| value == "?1");
    let navigation = (document_route && method == Method::GET).then(Uuid::new_v4);
    if document_route || route.ends_with("/join") || route.ends_with("/live") {
        log.event(
            "http.request",
            json!({"peer":peer,"route":route,"navigationId":navigation,"pageId":page}),
        );
    }
    let mut response = next.run(request).await;
    if let Some(nav) = navigation
        && let Ok(timing) = HeaderValue::from_str(&format!("sg-nav;desc=\"{nav}\""))
    {
        response.headers_mut().append("server-timing", timing);
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    let status = response.status();
    if !route.contains("/media/") || status.is_client_error() || status.is_server_error() {
        log.event(
            "http.response",
            json!({"peer":peer,"method":method.as_str(),"route":route,
            "pageId":page,"navigationId":navigation,"userNavigation":user_navigation,"status":status.as_u16(),"elapsedMs":started.elapsed().as_millis(),
            "code":response.extensions().get::<&'static str>()}),
        );
    }
    response
}
