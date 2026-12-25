//! A client that goes away while its write is being saved (docs/specs/api.md §2 and §7): the
//! write is finished all the same, so what the server has in memory, what the database holds
//! and what the subscribers were sent never part, a removed Member is disconnected, stopping
//! the server waits for it, and no scratch file is left.

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::Poll;
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{Method, Request, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::Response;
use common::gated::{Gate, GatedStore, SOON, eventually};
use common::*;
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use infall_server::config::Config;
use infall_server::store::{SqliteStore, Store};
use infall_server::{Clock, build_app_with, serve_until};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tower::ServiceExt;

// ---------------------------------------------------------------- the server under test

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A Team Workspace on a database file, served on a real port, with a Member subscribed to
/// `main` from its first Change on.
struct World {
    app: TestApp,
    gate: Arc<Gate>,
    addr: SocketAddr,
    /// Requests whose handling was dropped before there was a response.
    dropped: Arc<AtomicUsize>,
    admin: String,
    main: String,
    live: Socket,
    dir: tempfile::TempDir,
    stop: Option<oneshot::Sender<()>>,
    served: JoinHandle<Result<(), String>>,
}

/// Counts a request dropped before its response was ready.
struct Unanswered(Option<Arc<AtomicUsize>>);

impl Drop for Unanswered {
    fn drop(&mut self) {
        if let Some(dropped) = &self.0 {
            dropped.fetch_add(1, Ordering::SeqCst);
        }
    }
}

async fn count_dropped(
    State(dropped): State<Arc<AtomicUsize>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let mut unanswered = Unanswered(Some(dropped));
    let res = next.run(req).await;
    unanswered.0 = None;
    res
}

fn team_on(store: Arc<dyn Store>, db: &Path) -> TestApp {
    TestApp::with_config(store, |c| c.db = db.to_path_buf())
}

async fn connect(addr: SocketAddr, cookie: &str) -> Socket {
    let mut req = format!("ws://{addr}/api/ws").into_client_request().unwrap();
    req.headers_mut()
        .insert("cookie", HeaderValue::from_str(cookie).unwrap());
    req.headers_mut()
        .insert("origin", HeaderValue::from_static(ORIGIN));
    tokio_tungstenite::connect_async(req).await.unwrap().0
}

async fn world() -> World {
    world_stopping_within(SOON).await
}

/// `grace` is what stopping the server gives the work under way.
async fn world_stopping_within(grace: Duration) -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("team.db");
    let store = GatedStore::open(&db);
    let gate = store.saves.clone();
    let store: Arc<dyn Store> = Arc::new(store);
    let web = web_dir();
    let mut config = Config::for_tests(web.path());
    config.db = db;
    let clock = Clock::manual(START);
    let (router, shutdown) = build_app_with(config, store.clone(), clock.clone()).unwrap();
    let app = TestApp {
        router,
        clock,
        store,
        web,
    };
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;

    let dropped = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app
        .router
        .clone()
        .layer(from_fn_with_state(dropped.clone(), count_dropped));
    let (stop, stopped) = oneshot::channel::<()>();
    let stopped = async {
        let _ = stopped.await;
    };
    let served = tokio::spawn(serve_until(listener, router, shutdown, stopped, grace));

    let live = connect(addr, &admin).await;
    let mut w = World {
        app,
        gate,
        addr,
        dropped,
        admin,
        main,
        live,
        dir,
        stop: Some(stop),
        served,
    };
    let subscribe = json!({ "type": "subscribe", "branch": w.main, "after": 0 });
    w.live
        .send(Message::Text(subscribe.to_string().into()))
        .await
        .unwrap();
    for kind in ["subscribed", "presence", "editing"] {
        assert_eq!(w.frame().await["type"], kind);
    }
    w
}

impl World {
    async fn frame(&mut self) -> Value {
        next_frame(&mut self.live).await
    }

    /// A Member who has joined and is connected: their cookie, id and connection.
    async fn joined(&self, email: &str) -> (String, String, Socket) {
        let cookie = self.app.join(&self.admin, email, "member", None).await;
        let me = self.app.get("/api/me", Some(&cookie)).await.body;
        let id = me["member"]["id"].as_str().unwrap().to_string();
        let mut live = connect(self.addr, &cookie).await;
        // Answered with an error frame, so it is there before anything else happens.
        live.send(Message::Text("ping?".into())).await.unwrap();
        assert_eq!(next_frame(&mut live).await["type"], "error");
        (cookie, id, live)
    }

    fn ops_path(&self) -> String {
        format!("/api/branches/{}/ops", self.main)
    }

    fn request(&self, method: Method, path: &str, body: impl Into<Body>) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(path)
            .header(header::ORIGIN, ORIGIN)
            .header("x-infall-request", "1")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, &self.admin)
            .body(body.into())
            .unwrap()
    }

    /// Sends a write whose handling is dropped while the store is saving it, then lets the
    /// save go on and waits for it to be over.
    async fn dropped_mid_save(&self, method: Method, path: &str, body: Vec<u8>) {
        self.dropped(self.request(method, path, body)).await;
    }

    async fn dropped(&self, req: Request<Body>) {
        self.gate.close();
        let handling = tokio::spawn(self.app.router.clone().oneshot(req));
        self.gate.until("the save starts", |s| s.waiting == 1).await;
        handling.abort();
        assert!(handling.await.unwrap_err().is_cancelled());
        self.let_through().await;
    }

    async fn let_through(&self) {
        let before = *self.gate.state();
        self.gate.open();
        self.gate
            .until("the save is over", |s| s.saved == before.saved + 1)
            .await;
    }

    /// The same over a real connection, which the client closes while the store is saving.
    async fn hung_up_mid_save(&self, method: Method, path: &str, body: Vec<u8>) {
        self.hang_up(method, path, body).await;
        self.let_through().await;
    }

    /// Sends a write and closes the connection once the store is about to save it, for which
    /// it then waits until the gate is opened.
    async fn hang_up(&self, method: Method, path: &str, body: Vec<u8>) {
        self.gate.close();
        let mut tcp = TcpStream::connect(self.addr).await.unwrap();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nhost: {}\r\norigin: {ORIGIN}\r\nx-infall-request: 1\r\n\
             content-type: application/json\r\ncookie: {}\r\ncontent-length: {}\r\n\r\n",
            self.addr,
            self.admin,
            body.len()
        );
        tcp.write_all(head.as_bytes()).await.unwrap();
        tcp.write_all(&body).await.unwrap();
        self.gate.until("the save starts", |s| s.waiting == 1).await;
        assert_eq!(self.dropped.load(Ordering::SeqCst), 0);
        drop(tcp);
        eventually(
            "the server drops the request of a closed connection",
            || self.dropped.load(Ordering::SeqCst) == 1,
        )
        .await;
    }

    /// The titles of the Cards made on `main`, as a server started now would read them.
    fn stored_titles(&self) -> Vec<String> {
        let store = SqliteStore::open(&self.dir.path().join("team.db")).unwrap();
        let ws = store.load_workspace().unwrap().unwrap();
        let changes = ws.branch_by_name("main").unwrap().changes().iter();
        changes
            .map(|c| json!(c.op)["Create"]["fields"]["title"]["Text"].to_string())
            .collect()
    }

    /// Adds a Card to `main`; returns the answer.
    async fn add_card(&self, title: &str) -> Value {
        let ops = json!([create_card(&new_id(), title)]);
        self.app.ops(&self.admin, &self.main, ops).await.body
    }

    /// What the server answers from memory is what one started on the same database reads.
    async fn assert_memory_is_the_database(&self) -> Value {
        let db = self.dir.path().join("team.db");
        let restarted = team_on(Arc::new(SqliteStore::open(&db).unwrap()), &db);
        let memory = content(&self.app, &self.admin).await;
        assert_eq!(memory, content(&restarted, &self.admin).await);
        memory
    }
}

async fn next_frame(ws: &mut Socket) -> Value {
    loop {
        let msg = tokio::time::timeout(SOON, ws.next())
            .await
            .expect("a frame in time")
            .expect("the socket is open")
            .unwrap();
        if let Message::Text(t) = msg {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

/// The Research Content as the API gives it: every Branch with its Changes, Checkpoints and
/// Board, and the Branch Graph (which shows the Merges).
async fn content(app: &TestApp, cookie: &str) -> Value {
    let get = async |path: String| {
        let res = app.get(&path, Some(cookie)).await;
        assert_eq!(res.status, StatusCode::OK, "{path}: {}", res.text);
        res.body
    };
    let branches = get("/api/branches".into()).await;
    let mut out = json!({ "graph": get("/api/graph".into()).await });
    for b in branches["branches"].as_array().unwrap() {
        let id = b["id"].as_str().unwrap();
        out[b["name"].as_str().unwrap()] = json!({
            "branch": b,
            "changes": get(format!("/api/branches/{id}/changes")).await["changes"],
            "checkpoints": get(format!("/api/branches/{id}/checkpoints")).await["checkpoints"],
            "board": get(format!("/api/branches/{id}/board")).await,
        });
    }
    out
}

fn bytes(body: &Value) -> Vec<u8> {
    body.to_string().into_bytes()
}

// ---------------------------------------------------------------- the tests

#[tokio::test]
async fn an_edit_whose_client_hangs_up_mid_save_reaches_disk_memory_and_subscribers() {
    let mut w = world().await;
    let first = json!([create_card(&new_id(), "First")]);
    let body = bytes(&json!({ "ops": first }));
    w.hung_up_mid_save(Method::POST, &w.ops_path(), body).await;
    let second = w.add_card("Second").await;
    assert_eq!(second["seq"], 2, "the second edit comes after the first");

    let all = w.assert_memory_is_the_database().await;
    let changes = all["main"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["op"], first[0]);
    assert_eq!(changes[1], second["changes"][0]);
    for (i, change) in changes.iter().enumerate() {
        let frame = w.frame().await;
        assert_eq!(frame["type"], "changes");
        assert_eq!(frame["seq"], i + 1);
        assert_eq!(frame["changes"], json!([change]));
    }
}

#[tokio::test]
async fn every_write_of_research_content_is_finished_when_its_client_is_gone() {
    for what in ["edit", "Checkpoint", "Restore", "Branch", "Merge"] {
        let mut w = world().await;
        // Two Changes on `main`, then a Branch with one of its own.
        w.add_card("A").await;
        w.add_card("B").await;
        let res = w
            .app
            .post(
                "/api/branches",
                Some(&w.admin),
                json!({ "name": "side", "from": { "branch": w.main, "seq": 2 } }),
            )
            .await;
        let side = res.body["branch"]["id"].as_str().unwrap().to_string();
        let ops = json!([create_card(&new_id(), "On side")]);
        w.app.ops(&w.admin, &side, ops).await;
        for kind in ["changes", "changes", "branches"] {
            assert_eq!(w.frame().await["type"], kind);
        }

        // What is sent, how many Changes it adds to `main`, and the frames it causes.
        let main = &w.main;
        let (path, body, added, frames): (_, _, _, &[&str]) = match what {
            "edit" => (
                w.ops_path(),
                json!({ "ops": [create_card(&new_id(), "C")] }),
                1,
                &["changes"],
            ),
            "Checkpoint" => (
                format!("/api/branches/{main}/checkpoints"),
                json!({ "name": "v1" }),
                0,
                &["checkpoint"],
            ),
            "Restore" => (
                format!("/api/branches/{main}/restore"),
                json!({ "to_seq": 1 }),
                1,
                &["changes"],
            ),
            "Branch" => (
                "/api/branches".to_string(),
                json!({ "name": "other", "from": { "branch": main, "seq": 1 } }),
                0,
                &["branches"],
            ),
            _ => {
                let plan = format!("/api/merges/plan?source={side}&target={main}");
                let plan = w.app.get(&plan, Some(&w.admin)).await.body["plan"].clone();
                (
                    "/api/merges".to_string(),
                    json!({ "plan": plan, "decisions": [], "checkpoint": "before" }),
                    1,
                    &["changes", "checkpoint", "branches"],
                )
            }
        };
        w.dropped_mid_save(Method::POST, &path, bytes(&body)).await;
        let second = w.add_card("Second").await;
        assert_eq!(second["seq"], 2 + added + 1, "{what}");

        let all = w.assert_memory_is_the_database().await;
        let checkpoints = all["main"]["checkpoints"].as_array().unwrap();
        match what {
            "Checkpoint" => assert_eq!(checkpoints[0]["name"], "v1"),
            "Branch" => assert_eq!(all["other"]["branch"]["parent"]["seq"], 1),
            "Merge" => assert_eq!(checkpoints[0]["name"], "before"),
            _ => assert!(checkpoints.is_empty()),
        }
        for kind in frames {
            assert_eq!(w.frame().await["type"], *kind, "{what}");
        }
        let frame = w.frame().await;
        assert_eq!(frame["type"], "changes", "{what}");
        assert_eq!(frame["changes"], second["changes"], "{what}");
    }
}

#[tokio::test]
async fn an_edit_waits_for_one_whose_client_is_gone_and_comes_after_it() {
    let mut w = world().await;
    w.gate.close();
    let first = bytes(&json!({ "ops": [create_card(&new_id(), "First")] }));
    let first = tokio::spawn(w.app.router.clone().oneshot(w.request(
        Method::POST,
        &w.ops_path(),
        first,
    )));
    w.gate.until("the first save", |s| s.waiting == 1).await;
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());

    let second = bytes(&json!({ "ops": [create_card(&new_id(), "Second")] }));
    let mut second = tokio::spawn(w.app.router.clone().oneshot(w.request(
        Method::POST,
        &w.ops_path(),
        second,
    )));
    let early = tokio::time::timeout(Duration::from_millis(100), &mut second).await;
    assert!(early.is_err(), "answered before the first was saved");
    let waiting = w.gate.state().waiting;
    assert_eq!(waiting, 1, "two saves at once");
    w.gate.open();
    let res = second.await.unwrap().unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = res.into_body().collect().await.unwrap().to_bytes();
    let res: Value = serde_json::from_slice(&res).unwrap();
    assert_eq!(res["seq"], 2);

    let all = w.assert_memory_is_the_database().await;
    for title in ["First", "Second"] {
        let frame = w.frame().await;
        let change = &frame["changes"][0];
        assert_eq!(
            change["op"]["Create"]["fields"]["title"],
            json!({ "Text": title })
        );
        let at = frame["seq"].as_u64().unwrap() as usize - 1;
        assert_eq!(*change, all["main"]["changes"][at]);
    }
}

#[tokio::test]
async fn an_accepted_suggestion_is_finished_when_its_client_is_gone() {
    let mut w = world().await;
    let (a, b) = (new_id(), new_id());
    let cards = json!([create_card(&a, "A"), create_card(&b, "B")]);
    w.app.ops(&w.admin, &w.main, cards).await;
    let token = w.app.access_token(&w.admin, "tools").await;
    let made = w
        .app
        .tool_ok(
            &token,
            "suggest_connection",
            json!({ "from": a, "to": b, "reason": "Linked." }),
        )
        .await;
    let id = made["id"].as_str().unwrap();
    for kind in ["changes", "suggestions"] {
        assert_eq!(w.frame().await["type"], kind);
    }

    let connection = new_id();
    let ops = json!([create(
        &connection,
        "Connection",
        json!({ "from": { "Ref": a }, "to": { "Ref": b } }),
    )]);
    w.dropped_mid_save(
        Method::POST,
        &format!("/api/suggestions/{id}/accept"),
        bytes(&json!({ "ops": ops })),
    )
    .await;
    let second = w.add_card("Second").await;
    assert_eq!(second["seq"], 4);

    let all = w.assert_memory_is_the_database().await;
    assert_eq!(all["main"]["changes"][2]["op"], ops[0]);
    let list = format!("/api/suggestions?branch={}", w.main);
    let list = w.app.get(&list, Some(&w.admin)).await.body;
    assert_eq!(list["suggestions"][0]["state"], "accepted");

    let frame = w.frame().await;
    assert_eq!(frame["type"], "changes");
    assert_eq!(frame["changes"][0]["op"], ops[0]);
    let frame = w.frame().await;
    assert_eq!(frame["type"], "suggestions");
    assert_eq!(frame["suggestions"], list["suggestions"]);
    assert_eq!(w.frame().await["changes"], second["changes"]);
}

/// The Workspace file of another Team Workspace, with one Card on `main` and a Branch.
async fn workspace_file(dir: &Path) -> Vec<u8> {
    let db = dir.join("other.db");
    let other = team_on(Arc::new(SqliteStore::open(&db).unwrap()), &db);
    let admin = other.admin().await;
    let main = other.main_branch(&admin).await;
    let card = json!([create_card(&new_id(), "Brought in")]);
    other.ops(&admin, &main, card).await;
    let side = json!({ "name": "side", "from": { "branch": main, "seq": 1 } });
    let res = other.post("/api/branches", Some(&admin), side).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let req = Request::get("/api/workspace/export")
        .header(header::COOKIE, admin)
        .body(Body::empty())
        .unwrap();
    let res = other.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    res.into_body().collect().await.unwrap().to_bytes().to_vec()
}

#[tokio::test]
async fn a_workspace_file_whose_client_hangs_up_mid_save_is_brought_in_whole() {
    let mut w = world().await;
    let elsewhere = tempfile::tempdir().unwrap();
    let file = workspace_file(elsewhere.path()).await;
    let loaded = w.gate.state().loaded;
    w.hung_up_mid_save(Method::POST, "/api/workspace/import", file)
        .await;
    w.gate
        .until("the new Workspace is read", |s| s.loaded == loaded + 1)
        .await;
    let second = w.add_card("Second").await;
    assert_eq!(second["seq"], 2, "the edit comes after what was brought in");

    let all = w.assert_memory_is_the_database().await;
    let changes = all["main"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(
        changes[0]["op"]["Create"]["fields"]["title"],
        json!({ "Text": "Brought in" })
    );
    assert_eq!(all["side"]["branch"]["parent"]["seq"], 1);

    // Everyone connected catches up: the Branch list first, then all of `main`, in which
    // the second edit may already be.
    let frame = w.frame().await;
    assert_eq!(frame["type"], "branches");
    assert!(frame.to_string().contains("side"));
    let frame = w.frame().await;
    assert_eq!(frame["type"], "changes");
    assert_eq!(frame["changes"][0], changes[0]);

    // And the server's copy of the file is gone.
    eventually("no scratch file is left", || !scratch_in(w.dir.path())).await;
}

#[tokio::test]
async fn an_admin_is_removed_only_after_the_file_they_are_bringing_in() {
    let w = world().await;
    let me = w.app.get("/api/me", Some(&w.admin)).await.body["member"]["id"].clone();
    let elsewhere = tempfile::tempdir().unwrap();
    let file = workspace_file(elsewhere.path()).await;
    let store = &*w.app.store;
    infall_server::create_admin(store, "bo@example.org", "Bo", PASSWORD, START).unwrap();
    let bo = w.app.login("bo@example.org", PASSWORD).await.cookie();

    // The file is being brought in when the other Admin removes its sender.
    w.gate.close();
    let import = w.request(Method::POST, "/api/workspace/import", file);
    let import = tokio::spawn(w.app.router.clone().oneshot(import));
    w.gate.until("the save starts", |s| s.waiting == 1).await;
    let mut removal = w.request(
        Method::DELETE,
        &format!("/api/members/{}", me.as_str().unwrap()),
        Vec::new(),
    );
    let cookie = HeaderValue::from_str(&bo).unwrap();
    removal.headers_mut().insert(header::COOKIE, cookie);
    let removal = tokio::spawn(w.app.router.clone().oneshot(removal));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(w.gate.state().waiting, 1, "both are writing");
    assert!(!removal.is_finished());

    w.gate.open();
    assert_eq!(import.await.unwrap().unwrap().status(), StatusCode::OK);
    assert_eq!(removal.await.unwrap().unwrap().status(), StatusCode::OK);
    let main = format!("/api/branches/{}/changes", w.main);
    assert_eq!(w.app.get(&main, Some(&bo)).await.body["seq"], 1);
}

/// Whether a scratch file of the server is in `dir`, which holds its database.
fn scratch_in(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .unwrap()
        .any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".tmp"))
}

/// Whether the server closes `ws` well before it next looks at the session, every 30 s.
async fn closes(ws: &mut Socket) -> bool {
    let closed = tokio::time::timeout(SOON, async {
        while let Some(Ok(msg)) = ws.next().await {
            if matches!(msg, Message::Close(_)) {
                break;
            }
        }
    });
    closed.await.is_ok()
}

#[tokio::test]
async fn a_removed_member_is_disconnected_though_the_admins_client_is_gone() {
    let mut w = world().await;
    let bea = w
        .app
        .join(&w.admin, "bea@example.org", "member", None)
        .await;
    let id = w.app.get("/api/me", Some(&bea)).await.body["member"]["id"].clone();
    let todo = json!({ "owner": id, "text": "Read it" });
    let res = w.app.post("/api/todos", Some(&bea), todo).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let mut hers = connect(w.addr, &bea).await;
    // Answered with an error frame: the connection is up before the removal.
    hers.send(Message::Text("ping?".into())).await.unwrap();
    assert!(matches!(hers.next().await, Some(Ok(Message::Text(_)))));

    let path = format!("/api/members/{}", id.as_str().unwrap());
    w.dropped_mid_save(Method::DELETE, &path, Vec::new()).await;
    assert!(closes(&mut hers).await, "her connection is still open");
    // The To-dos went with the account, and the others are told.
    assert_eq!(w.frame().await["todos"][0]["text"], "Read it");
    let frame = w.frame().await;
    assert_eq!(frame["type"], "todos");
    assert_eq!(frame["todos"], json!([]));
}

#[tokio::test]
async fn a_pdf_whose_client_hangs_up_while_it_is_stored_leaves_no_scratch_file() {
    let w = world().await;
    let pdf = b"%PDF-1.4 a small one".to_vec();
    let hash = infall_server::auth::token_hash(std::str::from_utf8(&pdf).unwrap());
    w.hung_up_mid_save(Method::PUT, "/api/files/pdf", pdf).await;
    eventually("no scratch file is left", || !scratch_in(w.dir.path())).await;
    // What had arrived whole is stored.
    let stored = w.app.store.pdf_file(&hash).unwrap();
    assert_eq!(stored.map(|f| f.size), Some(20));
}

#[tokio::test]
async fn a_pdf_whose_client_is_gone_while_it_is_fetched_leaves_no_scratch_file() {
    // An arXiv that sends the start of a PDF and then nothing.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let arxiv = format!("http://{}", listener.local_addr().unwrap());
    let start = async || {
        let start = futures_util::stream::iter([Ok::<_, std::io::Error>("%PDF-1.4 the start")]);
        Body::from_stream(start.chain(futures_util::stream::pending()))
    };
    let router = axum::Router::new().fallback(start);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let mut w = world().await;
    let db = w.dir.path().join("team.db");
    w.app = TestApp::with_config(Arc::new(SqliteStore::open(&db).unwrap()), |c| {
        c.db = db.clone();
        c.arxiv_url = arxiv;
    });
    let body = bytes(&json!({ "arxiv": "2103.05577" }));
    let req = w.request(Method::POST, "/api/sources/fetch-pdf", body);
    let handling = tokio::spawn(w.app.router.clone().oneshot(req));
    eventually("the PDF is coming in", || scratch_in(w.dir.path())).await;
    handling.abort();
    assert!(handling.await.unwrap_err().is_cancelled());
    eventually("no scratch file is left", || !scratch_in(w.dir.path())).await;
}

/// A body, and whether its end has been read.
fn noticed(body: Vec<u8>) -> (Body, Arc<AtomicBool>) {
    let read = Arc::new(AtomicBool::new(false));
    let end = {
        let read = read.clone();
        futures_util::stream::poll_fn(move |_| {
            read.store(true, Ordering::SeqCst);
            Poll::Ready(None)
        })
    };
    let body = futures_util::stream::iter([Ok::<_, std::io::Error>(body)]).chain(end);
    (Body::from_stream(body), read)
}

/// Polls `handling` until `now` is true, and then drops it, as the server does when the
/// client goes away; `now` is looked at before each poll.
async fn dropped_when(handling: impl Future, now: impl Fn() -> bool) {
    let mut handling = Box::pin(handling);
    let waited = tokio::time::timeout(SOON, async {
        while !now() {
            assert!(futures_util::poll!(&mut handling).is_pending(), "answered");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    assert!(waited.await.is_ok(), "the moment never came");
}

#[tokio::test]
async fn a_workspace_file_that_arrived_whole_is_brought_in_when_its_client_leaves_at_once() {
    let w = world().await;
    let elsewhere = tempfile::tempdir().unwrap();
    let file = workspace_file(elsewhere.path()).await;
    let loaded = w.gate.state().loaded;
    // The client is gone as soon as the end of the file was read, before it is on the disk.
    let (body, read) = noticed(file);
    let req = w.request(Method::POST, "/api/workspace/import", body);
    let handling = w.app.router.clone().oneshot(req);
    dropped_when(handling, || read.load(Ordering::SeqCst)).await;

    w.gate
        .until("the new Workspace is read", |s| s.loaded == loaded + 1)
        .await;
    assert_eq!(w.add_card("Second").await["seq"], 2);
    w.assert_memory_is_the_database().await;
    eventually("no scratch file is left", || !scratch_in(w.dir.path())).await;
}

#[tokio::test]
async fn a_workspace_file_whose_client_leaves_while_sending_it_leaves_nothing() {
    let w = world().await;
    let elsewhere = tempfile::tempdir().unwrap();
    let mut file = workspace_file(elsewhere.path()).await;
    file.truncate(file.len() / 2);
    let start = futures_util::stream::iter([Ok::<_, std::io::Error>(file)]);
    let body = Body::from_stream(start.chain(futures_util::stream::pending()));
    let req = w.request(Method::POST, "/api/workspace/import", body);
    let handling = w.app.router.clone().oneshot(req);
    dropped_when(handling, || scratch_in(w.dir.path())).await;
    eventually("no scratch file is left", || !scratch_in(w.dir.path())).await;
    assert_eq!(w.add_card("First").await["seq"], 1, "nothing came in");
}

#[tokio::test]
async fn an_export_whose_client_is_gone_leaves_no_file() {
    let w = world().await;
    let req = w.request(Method::GET, "/api/workspace/export", Vec::new());
    let handling = w.app.router.clone().oneshot(req);
    dropped_when(handling, || scratch_in(w.dir.path())).await;
    eventually("no scratch file is left", || !scratch_in(w.dir.path())).await;
}

#[tokio::test]
async fn a_removed_member_is_disconnected_though_the_to_dos_cannot_be_read() {
    let w = world().await;
    let bea = w
        .app
        .join(&w.admin, "bea@example.org", "member", None)
        .await;
    let id = w.app.get("/api/me", Some(&bea)).await.body["member"]["id"].clone();
    let mut hers = connect(w.addr, &bea).await;
    hers.send(Message::Text("ping?".into())).await.unwrap();
    assert!(matches!(hers.next().await, Some(Ok(Message::Text(_)))));
    w.gate.state().breaks_lists = true;
    let path = format!("/api/members/{}", id.as_str().unwrap());
    let res = w.app.delete(&path, Some(&w.admin)).await;
    assert_eq!(res.status, StatusCode::OK, "she is removed: {}", res.text);
    assert!(closes(&mut hers).await, "her connection is still open");
}

#[tokio::test]
async fn an_accepted_suggestion_is_answered_though_the_list_cannot_be_read() {
    let mut w = world().await;
    let (a, b) = (new_id(), new_id());
    let cards = json!([create_card(&a, "A"), create_card(&b, "B")]);
    w.app.ops(&w.admin, &w.main, cards).await;
    let token = w.app.access_token(&w.admin, "tools").await;
    let ends = json!({ "from": a, "to": b, "reason": "Linked." });
    let made = w.app.tool_ok(&token, "suggest_connection", ends).await;
    let path = format!("/api/suggestions/{}/accept", made["id"].as_str().unwrap());
    let ends = json!({ "from": { "Ref": a }, "to": { "Ref": b } });
    let ops = json!({ "ops": [create(&new_id(), "Connection", ends)] });

    w.gate.state().breaks_lists = true;
    let res = w.app.post(&path, Some(&w.admin), ops).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.body["suggestion"]["state"], "accepted");
    assert_eq!(res.body["seq"], 3);
    for kind in ["changes", "suggestions", "changes"] {
        assert_eq!(w.frame().await["type"], kind);
    }
    w.assert_memory_is_the_database().await;
}

#[tokio::test]
async fn stopping_waits_for_a_write_whose_client_is_gone() {
    let mut w = world().await;
    let ops = json!({ "ops": [create_card(&new_id(), "First")] });
    w.hang_up(Method::POST, &w.ops_path(), bytes(&ops)).await;
    w.stop.take().unwrap().send(()).unwrap();
    let early = tokio::time::timeout(Duration::from_millis(200), &mut w.served).await;
    assert!(early.is_err(), "stopped in the middle of a write");
    w.gate.open();
    let served = tokio::time::timeout(SOON, &mut w.served).await;
    assert_eq!(served.expect("the server stops").unwrap(), Ok(()));
    // At this very moment, when the process may end.
    assert_eq!(w.stored_titles(), ["\"First\""]);
}

#[tokio::test]
async fn stopping_waits_for_nothing_else_and_never_longer_than_its_grace() {
    // Nothing under way, and all the time there is.
    let mut w = world_stopping_within(Duration::from_secs(60)).await;
    w.add_card("First").await;
    w.stop.take().unwrap().send(()).unwrap();
    let served = tokio::time::timeout(Duration::from_secs(5), &mut w.served).await;
    assert_eq!(served.expect("the server stops at once").unwrap(), Ok(()));

    // A write that does not end.
    let mut w = world_stopping_within(Duration::from_millis(100)).await;
    let ops = json!({ "ops": [create_card(&new_id(), "First")] });
    w.hang_up(Method::POST, &w.ops_path(), bytes(&ops)).await;
    w.stop.take().unwrap().send(()).unwrap();
    let served = tokio::time::timeout(Duration::from_secs(5), &mut w.served).await;
    assert_eq!(served.expect("the server gives up").unwrap(), Ok(()));
    w.gate.open();
}

#[tokio::test]
async fn a_to_do_is_changed_as_a_client_that_is_gone_left_it() {
    let w = world().await;
    let me = w.app.get("/api/me", Some(&w.admin)).await.body["member"]["id"].clone();
    let todo = json!({ "owner": me, "text": "Old words" });
    let made = w.app.post("/api/todos", Some(&w.admin), todo).await.body;
    let path = format!("/api/todos/{}", made["todo"]["id"].as_str().unwrap());

    // Another process writes, so the store cannot, and its client does not wait for it.
    let other = rusqlite::Connection::open(w.dir.path().join("team.db")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let body = bytes(&json!({ "text": "New words" }));
    let req = w.request(Method::PATCH, &path, body);
    let first = tokio::spawn(w.app.router.clone().oneshot(req));
    loop {
        let store = w.app.store.clone();
        let settled = tokio::task::spawn_blocking(move || store.settled());
        let settled = tokio::time::timeout(Duration::from_secs(1), settled).await;
        if settled.is_err() {
            break;
        }
    }
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());

    // The next change is made to what that one leaves, not to what was there before it.
    let body = bytes(&json!({ "done": true }));
    let req = w.request(Method::PATCH, &path, body);
    let second = tokio::spawn(w.app.router.clone().oneshot(req));
    tokio::time::sleep(Duration::from_millis(300)).await;
    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(second.await.unwrap().unwrap().status(), StatusCode::OK);
    let list = w.app.get("/api/todos", Some(&w.admin)).await.body;
    assert_eq!(list["todos"][0]["text"], "New words");
    assert_eq!(list["todos"][0]["done"], true);
}

// ---------------------------------------------------------------- To-dos, Comments, Suggestions

#[tokio::test]
async fn a_to_do_written_by_a_client_that_is_gone_is_told_to_the_others() {
    for what in ["added", "changed", "deleted"] {
        let mut w = world().await;
        let me = w.app.get("/api/me", Some(&w.admin)).await.body["member"]["id"].clone();
        let todo = |text: &str| json!({ "owner": me, "text": text });
        let first = w.app.post("/api/todos", Some(&w.admin), todo("First"));
        let first = first.await.body["todo"]["id"].clone();
        let of_first = format!("/api/todos/{}", first.as_str().unwrap());
        assert_eq!(w.frame().await["todos"][0]["text"], "First");
        // To-dos are listed by when they were made.
        w.app.clock.advance(1);

        let (method, path, body) = match what {
            "added" => (Method::POST, "/api/todos", bytes(&todo("Second"))),
            "changed" => (Method::PATCH, &*of_first, bytes(&json!({ "done": true }))),
            _ => (Method::DELETE, &*of_first, Vec::new()),
        };
        // Over a real connection for one of them, as `hung_up_mid_save` says.
        if what == "added" {
            w.hung_up_mid_save(method, path, body).await;
        } else {
            w.dropped_mid_save(method, path, body).await;
        }
        let frame = w.frame().await;
        assert_eq!(frame["type"], "todos", "{what}");
        let list = w.app.get("/api/todos", Some(&w.admin)).await.body["todos"].clone();
        assert_eq!(frame["todos"], list, "{what}");
        match what {
            "added" => assert_eq!(list[1]["text"], "Second"),
            "changed" => assert_eq!(list[0]["done"], true),
            _ => assert_eq!(list, json!([])),
        }
        // The next write comes after it, once.
        w.app.clock.advance(1);
        let res = w.app.post("/api/todos", Some(&w.admin), todo("Last"));
        let last = res.await.body["todo"].clone();
        let todos = w.frame().await["todos"].as_array().unwrap().clone();
        assert_eq!(todos.last(), Some(&last), "{what}");
        assert_eq!(todos.len(), list.as_array().unwrap().len() + 1, "{what}");
    }
}

#[tokio::test]
async fn a_to_do_whose_client_leaves_while_it_waits_for_its_turn_is_written_and_told() {
    let mut w = world().await;
    let me = w.app.get("/api/me", Some(&w.admin)).await.body["member"]["id"].clone();
    let todo = |text: &str| bytes(&json!({ "owner": me, "text": text }));
    // The first is being saved, and has the turn.
    w.gate.close();
    let first = w.request(Method::POST, "/api/todos", todo("First"));
    let first = tokio::spawn(w.app.router.clone().oneshot(first));
    w.gate.until("the first is saved", |s| s.waiting == 1).await;

    // The second goes as far as it can in the moment its body is there, which is to the
    // place where it waits, and its client leaves.
    w.app.clock.advance(1);
    let (body, read) = noticed(todo("Second"));
    let second = w.request(Method::POST, "/api/todos", body);
    let second = w.app.router.clone().oneshot(second);
    dropped_when(second, || read.load(Ordering::SeqCst)).await;
    assert_eq!(w.gate.state().waiting, 1, "it did not wait");

    w.gate.open();
    assert_eq!(first.await.unwrap().unwrap().status(), StatusCode::OK);
    let texts = |frame: Value| -> Vec<String> {
        assert_eq!(frame["type"], "todos");
        let todos = frame["todos"].as_array().unwrap().iter();
        todos
            .map(|t| t["text"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(texts(w.frame().await), ["First"]);
    assert_eq!(texts(w.frame().await), ["First", "Second"]);
}

#[tokio::test]
async fn a_suggestion_is_stored_before_the_board_it_was_checked_against_changes() {
    let mut w = world().await;
    let card = new_id();
    let cards = json!([create_card(&card, "A")]);
    w.app.ops(&w.admin, &w.main, cards).await;
    let token = w.app.access_token(&w.admin, "tools").await;
    let source = json!({ "card": card, "doi": "10.1/a", "reason": "Read it." });

    // It is being stored, its client gone, when its Card is deleted.
    w.gate.close();
    let call = tool_call(&token, "suggest_source", source, false);
    let call = tokio::spawn(w.app.router.clone().oneshot(call));
    w.gate.until("it is being stored", |s| s.waiting == 1).await;
    call.abort();
    assert!(call.await.unwrap_err().is_cancelled());
    let body = bytes(&json!({ "ops": [delete_op(&card)] }));
    let edit = w.request(Method::POST, &w.ops_path(), body);
    let edit = tokio::spawn(w.app.router.clone().oneshot(edit));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let waiting = w.gate.state().waiting;
    assert_eq!(waiting, 1, "the edit did not wait for it");
    assert!(!edit.is_finished());

    w.gate.open();
    assert_eq!(edit.await.unwrap().unwrap().status(), StatusCode::OK);
    for (kind, seq) in [("changes", 1), ("suggestions", 0), ("changes", 2)] {
        let frame = w.frame().await;
        assert_eq!(frame["type"], kind);
        if seq > 0 {
            assert_eq!(frame["seq"], seq);
        }
    }
}

#[tokio::test]
async fn a_comment_written_by_a_client_that_is_gone_is_told_to_the_others() {
    for what in ["written", "edited", "deleted", "resolved"] {
        let mut w = world().await;
        let (_, bea, mut hers) = w.joined("bea@example.org").await;
        let card = new_id();
        let thread = format!("/api/cards/{card}/comments");
        // Bea is mentioned in what is deleted, and by what is written and edited.
        let mentions = |now: bool| json!({ "text": "Look", "mentions": if now { vec![&bea] } else { vec![] } });
        let first = w
            .app
            .post(&thread, Some(&w.admin), mentions(what == "deleted"))
            .await;
        assert_eq!(first.status, StatusCode::CREATED, "{}", first.text);
        let of_first = format!("/api/comments/{}", first.body["id"].as_str().unwrap());
        let about_card = json!({ "type": "comments", "card": card });
        assert_eq!(w.frame().await, about_card);
        assert_eq!(next_frame(&mut hers).await, about_card);
        if what == "deleted" {
            assert_eq!(next_frame(&mut hers).await["count"], 1);
        }

        let resolved = format!("{thread}/resolved");
        let (method, path, body, count) = match what {
            "written" => (Method::POST, &thread, bytes(&mentions(true)), Some(1)),
            "edited" => (Method::PATCH, &of_first, bytes(&mentions(true)), Some(1)),
            "deleted" => (Method::DELETE, &of_first, Vec::new(), Some(0)),
            _ => {
                let body = bytes(&json!({ "resolved": true }));
                (Method::PUT, &resolved, body, None)
            }
        };
        w.dropped_mid_save(method, path, body).await;
        assert_eq!(w.frame().await, about_card, "{what}");
        assert_eq!(next_frame(&mut hers).await, about_card, "{what}");
        if let Some(count) = count {
            let told = json!({ "type": "for_you", "count": count });
            assert_eq!(next_frame(&mut hers).await, told, "{what}");
        }
        let now = w.app.get(&thread, Some(&w.admin)).await.body;
        let comments = now["comments"].as_array().unwrap();
        match what {
            "written" => assert_eq!(comments.len(), 2),
            "edited" => assert_eq!(comments[0]["mentions"], json!([bea])),
            "deleted" => assert!(comments.is_empty()),
            _ => assert_eq!(now["resolved"], true),
        }
        // Told once: what comes next is about the next write.
        let other = new_id();
        let elsewhere = format!("/api/cards/{other}/comments");
        w.app
            .post(&elsewhere, Some(&w.admin), mentions(false))
            .await;
        assert_eq!(w.frame().await["card"], other, "{what}");
        assert_eq!(next_frame(&mut hers).await["card"], other, "{what}");
    }
}

#[tokio::test]
async fn what_a_client_that_is_gone_marked_seen_is_told_to_the_members_other_windows() {
    let mut w = world().await;
    let (bea, ..) = w.joined("bea@example.org").await;
    let me = w.app.get("/api/me", Some(&w.admin)).await.body["member"]["id"].clone();
    let thread = format!("/api/cards/{}/comments", new_id());
    let comment = json!({ "text": "Look", "mentions": [me] });
    let made = w.app.post(&thread, Some(&bea), comment).await.body;
    assert_eq!(w.frame().await["type"], "comments");
    assert_eq!(w.frame().await, json!({ "type": "for_you", "count": 1 }));

    let seen = bytes(&json!({ "up_to": made["id"] }));
    w.dropped_mid_save(Method::POST, "/api/for-you/seen", seen)
        .await;
    assert_eq!(w.frame().await, json!({ "type": "for_you", "count": 0 }));
}

/// A `tools/call` as an AI's client sends it, `held` for its Member or not.
fn tool_call(token: &str, name: &str, arguments: Value, held: bool) -> Request<Body> {
    let call = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": arguments },
    });
    Request::post("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-infall-hold", if held { "1" } else { "0" })
        .body(Body::from(call.to_string()))
        .unwrap()
}

#[tokio::test]
async fn a_suggestion_written_by_a_client_that_is_gone_is_told_to_the_others() {
    for what in ["proposed", "held", "rejected", "reopened", "shared"] {
        let mut w = world().await;
        let card = new_id();
        let cards = json!([create_card(&card, "A")]);
        w.app.ops(&w.admin, &w.main, cards).await;
        assert_eq!(w.frame().await["type"], "changes");
        // Bea looks at `main` too.
        let (_, _, mut hers) = w.joined("bea@example.org").await;
        let subscribe = json!({ "type": "subscribe", "branch": w.main, "after": 1 });
        hers.send(Message::Text(subscribe.to_string().into()))
            .await
            .unwrap();
        for kind in ["subscribed", "presence", "editing"] {
            assert_eq!(next_frame(&mut hers).await["type"], kind);
        }
        assert_eq!(w.frame().await["type"], "presence");
        let token = w.app.access_token(&w.admin, "tools").await;
        let source = |doi: &str| json!({ "card": card, "doi": doi, "reason": "Read it." });
        let listed = format!("/api/suggestions?branch={}", w.main);

        // What there is before the write that is interrupted.
        let decision = ["rejected", "reopened", "shared"].contains(&what);
        let mut of_first = String::new();
        if decision {
            let call = tool_call(&token, "suggest_source", source("10.1/a"), what == "shared");
            assert_eq!(w.app.send(call).await.status, StatusCode::OK);
            let first = w.frame().await["suggestions"][0]["id"].clone();
            of_first = format!("/api/suggestions/{}", first.as_str().unwrap());
            if what != "shared" {
                assert_eq!(next_frame(&mut hers).await["type"], "suggestions");
            }
            if what == "reopened" {
                let path = format!("{of_first}/reject");
                w.app.post(&path, Some(&w.admin), json!({})).await;
                assert_eq!(w.frame().await["suggestions"][0]["state"], "rejected");
                assert_eq!(next_frame(&mut hers).await["type"], "suggestions");
            }
        }

        let act = |name: &str| {
            let path = format!("{of_first}/{name}");
            w.request(Method::POST, &path, Vec::new())
        };
        let req = match what {
            "rejected" => act("reject"),
            "reopened" => act("reopen"),
            "shared" => act("share"),
            _ => tool_call(&token, "suggest_source", source("10.1/a"), what == "held"),
        };
        w.dropped(req).await;

        let frame = w.frame().await;
        assert_eq!(frame["type"], "suggestions", "{what}");
        let list = w.app.get(&listed, Some(&w.admin)).await.body;
        assert_eq!(frame["suggestions"], list["suggestions"], "{what}");
        let one = &list["suggestions"][0];
        let state = if what == "rejected" {
            "rejected"
        } else {
            "pending"
        };
        assert_eq!(one["state"], state, "{what}");
        assert_eq!(one["held"] == true, what == "held", "{what}");
        if what != "held" {
            assert_eq!(next_frame(&mut hers).await, frame, "{what}");
        }

        // Told once, and the next one comes after it. Bea learns nothing of the held one.
        let call = tool_call(&token, "suggest_source", source("10.1/b"), false);
        assert_eq!(w.app.send(call).await.status, StatusCode::OK);
        let next = w.frame().await;
        assert_eq!(next["suggestions"].as_array().unwrap().len(), 2, "{what}");
        let seen = next_frame(&mut hers).await["suggestions"].clone();
        let known = if what == "held" { 1 } else { 2 };
        assert_eq!(seen.as_array().unwrap().len(), known, "{what}");
    }
}
