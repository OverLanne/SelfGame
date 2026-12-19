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
        Arc, Mutex,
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

#[derive(Clone)]
pub struct Operation(Arc<OperationLog>);

struct OperationLog {
    log: Logger,
    id: Uuid,
    route: String,
    started: Instant,
    last: Mutex<(&'static str, Value)>,
}

impl Operation {
    pub fn id(&self) -> Uuid {
        self.0.id
    }

    pub fn stage(&self, stage: &'static str, details: Value) {
        self.checkpoint(stage, details.clone());
        self.0.log.event(
            "operation.stage",
            json!({
                "operationId":self.0.id, "route":self.0.route, "stage":stage,
                "elapsedMs":self.0.started.elapsed().as_millis(), "details":details
            }),
        );
    }

    pub fn checkpoint(&self, stage: &'static str, details: Value) {
        *self.0.last.lock().unwrap() = (stage, details);
    }

    pub fn progress(&self) -> (&'static str, Value) {
        self.0.last.lock().unwrap().clone()
    }

    pub fn background(&self, event: &str, details: Value) {
        self.0.log.event(event, json!({"operationId":self.0.id,"elapsedMs":self.0.started.elapsed().as_millis(),"details":details}));
    }

    fn end(&self, outcome: &str, status: Option<u16>, code: Option<&&'static str>) {
        let last = self.0.last.lock().unwrap();
        self.0.log.event(
            "operation.end",
            json!({
                "operationId":self.0.id, "route":self.0.route, "outcome":outcome,
                "status":status, "code":code, "stage":last.0, "details":last.1,
                "elapsedMs":self.0.started.elapsed().as_millis()
            }),
        );
    }
}

struct RequestOperation(Option<Operation>);

impl Drop for RequestOperation {
    fn drop(&mut self) {
        if let Some(operation) = &self.0 {
            operation.end("interrupted", None, None);
        }
    }
}

pub async fn request(State(log): State<Logger>, mut request: Request, next: Next) -> Response {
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
    let tracked = matches!(
        (&method, route.as_str()),
        (
            &Method::POST,
            "/api/v1/rooms"
                | "/api/v1/rooms/{room}/check"
                | "/api/v1/drafts/import"
                | "/api/v1/drafts/{id}/play"
                | "/api/v1/drafts/{id}/assets"
                | "/api/v1/drafts/{id}/exports"
        ) | (
            &Method::GET,
            "/api/v1/drafts/{id}" | "/api/v1/drafts/{id}/exports/{ticket}"
        ) | (&Method::DELETE, "/api/v1/rooms/import/{id}")
    );
    let mut operation = RequestOperation(tracked.then(|| {
        let id = ["x-selfgame-operation", "x-selfgame-import"].into_iter().find_map(|name| {
            page_id(request.headers().get(name).and_then(|value| value.to_str().ok()))
        }).unwrap_or_else(Uuid::new_v4);
        let op = Operation(Arc::new(OperationLog {
            log: log.clone(), id, route: route.clone(), started,
            last: Mutex::new(("accepted", Value::Null)),
        }));
        op.stage("accepted", json!({"method":method.as_str(),"pageId":page,"bytes":request.headers()
            .get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok())}));
        request.extensions_mut().insert(op.clone());
        op
    }));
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
    let operation_id = operation.0.take().map(|op| {
        op.end(
            if status.is_success() {
                "response"
            } else {
                "failed"
            },
            Some(status.as_u16()),
            response.extensions().get::<&'static str>(),
        );
        op.id()
    });
    if !route.contains("/media/") || status.is_client_error() || status.is_server_error() {
        log.event(
            "http.response",
            json!({"peer":peer,"method":method.as_str(),"route":route,
            "pageId":page,"operationId":operation_id,"navigationId":navigation,"userNavigation":user_navigation,"status":status.as_u16(),"elapsedMs":started.elapsed().as_millis(),
            "code":response.extensions().get::<&'static str>()}),
        );
    }
    response
}
