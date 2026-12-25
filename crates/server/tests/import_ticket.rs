//! An import ticket (docs/specs/api.md §19): a Workspace file sent by the desktop app instead
//! of the page, in the name of the Admin who asked for the ticket, once and for a short time.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

use axum::body::{Body, Bytes};
use axum::http::{HeaderName, HeaderValue, Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::gated::eventually;
use common::{ORIGIN, PASSWORD, Res, START, TestApp, create_card, new_id, web_dir};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use infall_server::Clock;
use infall_server::local::{Preset, build_local_app_with, local_config};
use infall_server::store::{MemoryStore, SqliteStore, Store};
use serde_json::{Value, json};
use tower::ServiceExt;

const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;
const IMPORT: &str = "/api/workspace/import";
const ASK: &str = "/api/workspace/import-ticket";
const TICKET: HeaderName = HeaderName::from_static("x-infall-import-ticket");

// ---------------------------------------------------------------- harness

/// A Team Workspace on a database file in `dir`.
fn team(dir: &Path) -> TestApp {
    team_with(dir, |_| {})
}

fn team_with(dir: &Path, tweak: impl FnOnce(&mut infall_server::config::Config)) -> TestApp {
    let db = dir.join("team.db");
    TestApp::with_config(Arc::new(SqliteStore::open(&db).unwrap()), |c| {
        c.db = db;
        tweak(c);
    })
}

/// Another Admin, signed in.
async fn admin_as(app: &TestApp, email: &str) -> String {
    infall_server::create_admin(&*app.store, email, "Bo Boss", PASSWORD, START).unwrap();
    app.login(email, PASSWORD).await.cookie()
}

/// The Workspace file of another Team Workspace, with one Card on `main`.
async fn workspace_file() -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let other = team(dir.path());
    let admin = other.admin().await;
    let main = other.main_branch(&admin).await;
    let card = json!([create_card(&new_id(), "Brought in")]);
    other.ops(&admin, &main, card).await;
    let dest = dir.path().join("Other.infall");
    infall_server::local::export_workspace(&dir.path().join("team.db"), &dest).unwrap();
    std::fs::read(dest).unwrap()
}

/// Asks for an import ticket; it must be given.
async fn ticket(app: &TestApp, cookie: &str) -> String {
    let res = app.post(ASK, Some(cookie), Value::Null).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    res.body["ticket"].as_str().unwrap().to_string()
}

/// The import as the desktop app sends it, with `headers` besides those of every write.
fn sending(headers: &[(HeaderName, &str)], body: impl Into<Body>) -> Request<Body> {
    let mut b = Request::post(IMPORT)
        .header(header::ORIGIN, ORIGIN)
        .header("x-infall-request", "1")
        .header(header::CONTENT_TYPE, "application/octet-stream");
    for (name, value) in headers {
        b = b.header(name, *value);
    }
    b.body(body.into()).unwrap()
}

/// Sends `body` with this ticket and no session.
async fn bring_in(app: &TestApp, ticket: &str, body: impl Into<Body>) -> Res {
    app.send(sending(&[(TICKET, ticket)], body)).await
}

/// Brings in what is no Workspace file: `400` says that the ticket was good, and leaves the
/// Workspace empty.
async fn is_good(app: &TestApp, ticket: &str) -> bool {
    let res = bring_in(app, ticket, "no Workspace file").await;
    match res.status {
        StatusCode::BAD_REQUEST => {
            assert_eq!(res.code(), "not_a_workspace_file");
            true
        }
        _ => {
            assert_refused(&res, "");
            false
        }
    }
}

#[track_caller]
fn assert_refused(res: &Res, what: &str) {
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{what}: {}", res.text);
    assert_eq!(res.code(), "not_signed_in", "{what}");
}

/// An import of which the server has half of the file.
struct HalfSent {
    handling: tokio::task::JoinHandle<axum::response::Response>,
    rest: Bytes,
    more: tokio::sync::oneshot::Sender<Bytes>,
}

/// Begins an import with this header, on a server whose database is in `dir`.
async fn half_sent(app: &TestApp, dir: &Path, header: (HeaderName, &str), file: &[u8]) -> HalfSent {
    let (half, rest) = file.split_at(file.len() / 2);
    let (more, rest_comes) = tokio::sync::oneshot::channel::<Bytes>();
    let start = futures_util::stream::iter([Ok::<_, std::io::Error>(Bytes::copy_from_slice(half))]);
    let end = futures_util::stream::once(async { Ok(rest_comes.await.unwrap()) });
    let req = sending(&[header], Body::from_stream(start.chain(end)));
    let router = app.router.clone();
    let handling = tokio::spawn(async move { router.oneshot(req).await.unwrap() });
    eventually("half of the file is there", || scratch_in(dir)).await;
    HalfSent {
        handling,
        rest: Bytes::copy_from_slice(rest),
        more,
    }
}

impl HalfSent {
    /// Sends the rest and gives the answer.
    async fn finish(self) -> Res {
        self.more.send(self.rest).unwrap();
        let res = self.handling.await.unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        Res {
            status,
            headers,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            text: String::from_utf8_lossy(&bytes).to_string(),
        }
    }
}

fn scratch_in(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .unwrap()
        .any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".tmp"))
}

async fn is_empty(app: &TestApp, cookie: &str) -> bool {
    let res = app.get("/api/workspace", Some(cookie)).await;
    res.body["empty"].as_bool().unwrap()
}

// ---------------------------------------------------------------- what it is for

#[tokio::test]
async fn a_ticket_brings_a_workspace_file_in_as_the_admins_who_asked_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = team_with(dir.path(), |c| c.max_import_bytes = 7 * 1024 * 1024);
    let admin = app.admin().await;
    let bo = admin_as(&app, "bo@example.org").await;

    let given = app.post(ASK, Some(&admin), Value::Null).await;
    assert_eq!(given.status, StatusCode::OK, "{}", given.text);
    let ticket = given.body["ticket"].as_str().unwrap();
    assert_eq!(
        given.body,
        json!({
            "ticket": ticket,
            "expires_at": START + 2 * HOUR,
            "max_bytes": 7 * 1024 * 1024,
        })
    );
    assert_eq!(URL_SAFE_NO_PAD.decode(ticket).unwrap().len(), 32);
    assert_eq!(given.headers[header::CACHE_CONTROL], "no-store");

    let res = bring_in(&app, ticket, workspace_file().await).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.body["you_were"], "Ada Admin");
    assert_eq!(res.body["members"].as_array().unwrap().len(), 2);
    assert!(!res.text.contains(ticket));
    // The app gets no session out of it.
    assert!(res.set_cookie().is_none());
    let me = app.get("/api/me", Some(&admin)).await.body["member"]["id"].clone();
    let main = app.main_branch(&bo).await;
    let changes = app
        .get(&format!("/api/branches/{main}/changes"), Some(&bo))
        .await;
    assert_eq!(changes.body["seq"], 1);
    assert_eq!(changes.body["changes"][0]["author"], me);
}

#[tokio::test]
async fn a_ticket_is_given_to_whom_the_import_is_open() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let bea = app.join(&admin, "bea@example.org", "member", None).await;
    let guest = app
        .join(&admin, "g@example.org", "guest", Some(START + MINUTE))
        .await;
    for (who, cookie, status, code) in [
        ("a Member", Some(&bea), 403, "forbidden"),
        ("a Guest", Some(&guest), 403, "forbidden"),
        ("nobody", None, 401, "not_signed_in"),
    ] {
        let res = app.post(ASK, cookie.map(String::as_str), Value::Null).await;
        assert_eq!(res.status.as_u16(), status, "{who}: {}", res.text);
        assert_eq!(res.code(), code, "{who}");
    }
    // The rules of every write.
    for (origin, marked) in [
        (Some("https://evil.example.org"), true),
        (None, true),
        (Some(ORIGIN), false),
    ] {
        let mut b = Request::post(ASK).header(header::COOKIE, &admin);
        if let Some(origin) = origin {
            b = b.header(header::ORIGIN, origin);
        }
        if marked {
            b = b.header("x-infall-request", "1");
        }
        let res = app.send(b.body(Body::empty()).unwrap()).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{origin:?} {marked}");
        assert_eq!(res.code(), "forbidden_origin");
    }
    // A Workspace with work in it takes no file, so there is nothing to give a ticket for.
    let main = app.main_branch(&admin).await;
    app.ops(&bea, &main, json!([create_card(&new_id(), "A")]))
        .await;
    let res = app.post(ASK, Some(&admin), Value::Null).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.code(), "not_empty");
}

#[tokio::test]
async fn a_local_workspace_gives_no_ticket() {
    for (moved, code) in [(false, "forbidden"), (true, "moved")] {
        let web = web_dir();
        let mut config = local_config(([127, 0, 0, 1], 4321).into(), web.path().to_path_buf());
        config.dev_origin = Some(ORIGIN.to_string());
        let store: Arc<dyn Store> = Arc::new(MemoryStore::new());
        let clock = Clock::manual(START);
        let (preset, name) = (Preset::Blank, "Ada");
        let built = build_local_app_with(
            config,
            store.clone(),
            clock.clone(),
            preset,
            name,
            moved,
            None,
        )
        .unwrap();
        let app = TestApp {
            router: built.router,
            clock,
            store,
            web,
        };
        let enter = format!("/api/local/enter?key={}", built.entry_key);
        let cookie = app.get(&enter, None).await.cookie();
        let res = app.post(ASK, Some(&cookie), Value::Null).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.text);
        assert_eq!(res.code(), code);
    }
}

// ---------------------------------------------------------------- once

#[tokio::test]
async fn a_ticket_is_used_up_by_one_request_whatever_came_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = team_with(dir.path(), |c| c.max_import_bytes = 1024 * 1024);
    let admin = app.admin().await;

    let used = ticket(&app, &admin).await;
    let res = bring_in(&app, &used, "no Workspace file").await;
    assert_eq!(res.code(), "not_a_workspace_file");
    let file = workspace_file().await;
    assert_refused(&bring_in(&app, &used, file.clone()).await, "a second use");

    let used = ticket(&app, &admin).await;
    let res = bring_in(&app, &used, vec![0; 1024 * 1024 + 1]).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(res.code(), "too_large");
    assert_refused(&bring_in(&app, &used, file.clone()).await, "after 413");
    assert!(is_empty(&app, &admin).await);

    let used = ticket(&app, &admin).await;
    let waiting = ticket(&app, &admin_as(&app, "bo@example.org").await).await;
    assert_eq!(
        bring_in(&app, &used, file.clone()).await.status,
        StatusCode::OK
    );
    assert_refused(&bring_in(&app, &used, file.clone()).await, "after 200");
    // Another Admin's is good, but the Workspace is not empty any more.
    let res = bring_in(&app, &waiting, file).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.code(), "not_empty");
    assert!(!scratch_in(dir.path()));
}

#[tokio::test]
async fn a_ticket_in_use_is_refused_to_another_request() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let ticket = ticket(&app, &admin).await;
    let file = workspace_file().await;

    let first = half_sent(&app, dir.path(), (TICKET, &ticket), &file).await;

    assert_refused(&bring_in(&app, &ticket, file.clone()).await, "meanwhile");
    assert_eq!(first.finish().await.status, StatusCode::OK);
    assert!(!is_empty(&app, &admin).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn of_many_requests_at_once_one_ticket_lets_one_through() {
    let dir = tempfile::tempdir().unwrap();
    let app = Arc::new(team(dir.path()));
    let admin = app.admin().await;
    for round in 0..10 {
        let ticket = ticket(&app, &admin).await;
        let together = Arc::new(tokio::sync::Barrier::new(16));
        let sent: Vec<_> = (0..16)
            .map(|_| {
                let (app, ticket, together) = (app.clone(), ticket.clone(), together.clone());
                tokio::spawn(async move {
                    together.wait().await;
                    is_good(&app, &ticket).await
                })
            })
            .collect();
        let mut through = 0;
        for one in sent {
            through += usize::from(one.await.unwrap());
        }
        assert_eq!(through, 1, "round {round}");
    }
}

// ---------------------------------------------------------------- its end

#[tokio::test]
async fn a_ticket_is_good_for_two_hours_until_its_request_begins() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let late = ticket(&app, &admin).await;
    app.clock.advance(2 * HOUR);
    assert_refused(&bring_in(&app, &late, "file").await, "at two hours");

    // Begun in time, and still being sent long after: however large the file is.
    let in_time = ticket(&app, &admin).await;
    app.clock.advance(2 * HOUR - 1);
    let file = workspace_file().await;
    let clock = app.clock.clone();
    let slow = futures_util::stream::iter(
        file.chunks(64 * 1024)
            .map(<[u8]>::to_vec)
            .collect::<Vec<_>>(),
    )
    .map(move |chunk| {
        clock.advance(MINUTE);
        Ok::<_, std::io::Error>(chunk)
    });
    let res = bring_in(&app, &in_time, Body::from_stream(slow)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
}

#[tokio::test]
async fn asking_for_another_ticket_ends_the_admins_earlier_one_and_no_one_elses() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let bo = admin_as(&app, "bo@example.org").await;
    let bos = ticket(&app, &bo).await;
    let first = ticket(&app, &admin).await;
    let second = ticket(&app, &admin).await;
    assert_ne!(first, second);
    assert!(!is_good(&app, &first).await);
    // The refused one did not take the newer one with it.
    assert!(is_good(&app, &second).await);

    // Asked for in another window of the same Admin, signed in on its own.
    let first = ticket(&app, &admin).await;
    let elsewhere = app.login("admin@example.org", PASSWORD).await.cookie();
    let second = ticket(&app, &elsewhere).await;
    assert!(!is_good(&app, &first).await);
    assert!(is_good(&app, &second).await);
    assert!(is_good(&app, &bos).await);
}

#[tokio::test]
async fn a_ticket_ends_with_the_session_it_was_asked_for_in() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let elsewhere = app.login("admin@example.org", PASSWORD).await.cookie();

    // Signing out elsewhere is nothing to it.
    let kept = ticket(&app, &admin).await;
    app.post("/api/auth/logout", Some(&elsewhere), Value::Null)
        .await;
    assert!(is_good(&app, &kept).await);

    // Signed out where it was asked for, though the Admin is signed in elsewhere.
    let elsewhere = app.login("admin@example.org", PASSWORD).await.cookie();
    let ended = ticket(&app, &admin).await;
    let res = app
        .post("/api/auth/logout", Some(&admin), Value::Null)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(!is_good(&app, &ended).await);

    // A new password ends every session.
    let ended = ticket(&app, &elsewhere).await;
    infall_server::reset_password(&*app.store, "admin@example.org", PASSWORD).unwrap();
    assert!(!is_good(&app, &ended).await);
    // And it does not come back with the next one.
    app.login("admin@example.org", PASSWORD).await;
    assert!(!is_good(&app, &ended).await);
}

#[tokio::test]
async fn a_ticket_ends_when_its_admin_is_removed_or_an_admin_no_more() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let bo = admin_as(&app, "bo@example.org").await;
    let id = app.get("/api/me", Some(&bo)).await.body["member"]["id"].clone();
    let id = id.as_str().unwrap();
    let role = |role: &str| {
        let db = rusqlite::Connection::open(dir.path().join("team.db")).unwrap();
        let done = db.execute("UPDATE members SET role = ?1 WHERE id = ?2", [role, id]);
        assert_eq!(done.unwrap(), 1);
    };

    let ended = ticket(&app, &bo).await;
    role("member");
    assert!(!is_good(&app, &ended).await);
    role("admin");
    assert!(!is_good(&app, &ended).await, "it was used");

    let ended = ticket(&app, &bo).await;
    let res = app
        .delete(&format!("/api/members/{id}"), Some(&admin))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert!(!is_good(&app, &ended).await);
}

#[tokio::test]
async fn a_ticket_does_not_survive_a_restart_and_is_nowhere_on_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let ticket = ticket(&app, &admin).await;
    let hash = infall_server::auth::token_hash(&ticket);
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let file = file.unwrap().path();
        let held = std::fs::read(&file).unwrap();
        for secret in [ticket.as_bytes(), hash.as_bytes()] {
            let there = held.windows(secret.len()).any(|w| w == secret);
            assert!(!there, "in {}", file.display());
        }
    }
    let again = team(dir.path());
    // The session is still there, the ticket is not.
    assert_eq!(
        again.get("/api/me", Some(&admin)).await.status,
        StatusCode::OK
    );
    assert!(!is_good(&again, &ticket).await);
}

/// What happens to an Admin while the file they are bringing in is being sent.
#[derive(Debug, Clone, Copy)]
enum Meanwhile {
    SignedOut,
    NewPassword,
    Removed,
    MadeAMember,
    /// Signed out in another window: nothing to this one.
    SignedOutElsewhere,
}

#[tokio::test]
async fn the_sender_must_still_be_an_admin_when_the_file_is_brought_in() {
    use Meanwhile::*;
    let file = workspace_file().await;
    for by_ticket in [false, true] {
        for what in [
            SignedOut,
            NewPassword,
            Removed,
            MadeAMember,
            SignedOutElsewhere,
        ] {
            let about = format!("{what:?}, by ticket: {by_ticket}");
            let dir = tempfile::tempdir().unwrap();
            let app = team(dir.path());
            let admin = app.admin().await;
            let bo = admin_as(&app, "bo@example.org").await;
            let elsewhere = app.login("bo@example.org", PASSWORD).await.cookie();
            let id = app.get("/api/me", Some(&bo)).await.body["member"]["id"].clone();
            let id = id.as_str().unwrap();
            let before = app.workspace_bytes();

            let sent = if by_ticket {
                let ticket = ticket(&app, &bo).await;
                half_sent(&app, dir.path(), (TICKET, &ticket), &file).await
            } else {
                half_sent(&app, dir.path(), (header::COOKIE, &bo), &file).await
            };
            let sign_out = async |cookie: &str| {
                let res = app
                    .post("/api/auth/logout", Some(cookie), Value::Null)
                    .await;
                assert_eq!(res.status, StatusCode::OK, "{}", res.text);
            };
            match what {
                SignedOut => sign_out(&bo).await,
                SignedOutElsewhere => sign_out(&elsewhere).await,
                NewPassword => {
                    infall_server::reset_password(&*app.store, "bo@example.org", PASSWORD).unwrap();
                }
                Removed => {
                    let path = format!("/api/members/{id}");
                    let res = app.delete(&path, Some(&admin)).await;
                    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
                }
                MadeAMember => {
                    let db = rusqlite::Connection::open(dir.path().join("team.db")).unwrap();
                    let sql = "UPDATE members SET role = 'member' WHERE id = ?1";
                    assert_eq!(db.execute(sql, [id]).unwrap(), 1);
                }
            }
            let res = sent.finish().await;

            assert!(!scratch_in(dir.path()), "{about}");
            if matches!(what, SignedOutElsewhere) {
                assert_eq!(res.status, StatusCode::OK, "{about}: {}", res.text);
                continue;
            }
            // What the request would be told if it began now.
            let (status, code) = match (what, by_ticket) {
                (MadeAMember, false) => (StatusCode::FORBIDDEN, "forbidden"),
                _ => (StatusCode::UNAUTHORIZED, "not_signed_in"),
            };
            assert_eq!(res.status, status, "{about}: {}", res.text);
            assert_eq!(res.code(), code, "{about}");
            assert!(is_empty(&app, &admin).await, "{about}");
            assert_eq!(app.workspace_bytes(), before, "{about}");
            // And the Workspace takes a file as before.
            let next = ticket(&app, &admin).await;
            let res = bring_in(&app, &next, file.clone()).await;
            assert_eq!(res.status, StatusCode::OK, "{about}: {}", res.text);
        }
    }
}

// ---------------------------------------------------------------- nothing else

#[tokio::test]
async fn what_is_not_exactly_a_good_ticket_is_refused_and_leaves_the_good_one() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let ticket = ticket(&app, &admin).await;
    let session = admin.split_once('=').unwrap().1.to_string();
    let access = app.access_token(&admin, "tools").await;
    let hash = infall_server::auth::token_hash(&ticket);
    let hash_of_nothing = infall_server::auth::token_hash("");
    for bad in [
        String::new(),
        " ".to_string(),
        "A".repeat(43),
        ticket[..42].to_string(),
        format!("{ticket}A"),
        format!("{ticket}="),
        format!("{ticket} {ticket}"),
        // Two headers, as a proxy may join them.
        format!("{ticket}, {ticket}"),
        format!("\"{ticket}\""),
        format!("Infall-Import {ticket}"),
        format!("Bearer {ticket}"),
        hash,
        hash_of_nothing,
        session,
        access,
    ] {
        let res = bring_in(&app, &bad, "file").await;
        assert_refused(&res, &bad);
        assert!(!scratch_in(dir.path()), "{bad}");
    }
    // No text at all.
    let mut req = sending(&[], "file");
    let no_text = HeaderValue::from_bytes(b"\xff\xfe").unwrap();
    req.headers_mut().insert(TICKET, no_text);
    assert_refused(&app.send(req).await, "no text");
    // Two of them: neither is chosen.
    for other in ["", "other", ticket.as_str()] {
        for pair in [[ticket.as_str(), other], [other, ticket.as_str()]] {
            let res = app.send(sending(&pair.map(|v| (TICKET, v)), "file"));
            assert_refused(&res.await, &format!("beside {other:?}"));
        }
    }
    assert!(is_good(&app, &ticket).await);
}

#[tokio::test]
async fn a_ticket_opens_nothing_but_the_import() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let ticket = ticket(&app, &admin).await;
    let main = app.main_branch(&admin).await;
    let ops = format!("/api/branches/{main}/ops");
    for (method, path) in [
        (Method::GET, "/api/me"),
        (Method::GET, "/api/workspace"),
        (Method::GET, "/api/workspace/export"),
        (Method::GET, "/api/members"),
        (Method::GET, "/api/ws"),
        (Method::POST, ASK),
        (Method::POST, "/api/invites"),
        (Method::POST, "/api/tokens"),
        (Method::POST, "/api/auth/logout"),
        (Method::POST, ops.as_str()),
        (Method::POST, "/mcp"),
    ] {
        for (header, value) in [
            (TICKET, ticket.clone()),
            (header::AUTHORIZATION, format!("Bearer {ticket}")),
        ] {
            let req = Request::builder()
                .method(method.clone())
                .uri(path)
                .header(header::ORIGIN, ORIGIN)
                .header("x-infall-request", "1")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header, value)
                .body(Body::from("{}"))
                .unwrap();
            let res = app.send(req).await;
            assert_eq!(
                res.status,
                StatusCode::UNAUTHORIZED,
                "{method} {path}: {}",
                res.text
            );
        }
    }
    let as_session = format!("infall_session={ticket}");
    assert_eq!(
        app.get("/api/me", Some(&as_session)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_refused(
        &app.send(sending(&[(header::COOKIE, &as_session)], "file"))
            .await,
        "as a cookie",
    );
    // Where it is no ticket, also for the import.
    for scheme in ["Infall-Import", "Bearer", "Basic"] {
        let value = format!("{scheme} {ticket}");
        let req = sending(&[(header::AUTHORIZATION, &value)], "file");
        assert_refused(&app.send(req).await, &value);
    }
    // None of these used it.
    assert!(is_good(&app, &ticket).await);
}

#[tokio::test]
async fn an_import_with_a_ticket_keeps_the_rules_of_every_write() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let ticket = ticket(&app, &admin).await;
    for (origin, mark) in [
        (Some("https://evil.example.org"), Some("1")),
        (Some("null"), Some("1")),
        (None, Some("1")),
        (Some(ORIGIN), Some("0")),
        (Some(ORIGIN), None),
    ] {
        let mut b = Request::post(IMPORT).header(TICKET, &ticket);
        if let Some(origin) = origin {
            b = b.header(header::ORIGIN, origin);
        }
        if let Some(mark) = mark {
            b = b.header("x-infall-request", mark);
        }
        let res = app.send(b.body(Body::from("file")).unwrap()).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{origin:?} {mark:?}");
        assert_eq!(res.code(), "forbidden_origin");
    }
    // Refused before it was looked at, so it is still good.
    assert!(is_good(&app, &ticket).await);
}

#[tokio::test]
async fn with_a_ticket_and_a_session_the_ticket_alone_counts() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let bo = admin_as(&app, "bo@example.org").await;
    let both = async |cookie: &str, ticket: &str, file: Vec<u8>| {
        let headers = [(header::COOKIE, cookie), (TICKET, ticket)];
        app.send(sending(&headers, file)).await
    };
    // A ticket that is not good is not made good by the session beside it.
    let used = ticket(&app, &admin).await;
    assert!(is_good(&app, &used).await);
    let file = workspace_file().await;
    assert_refused(&both(&admin, &used, file.clone()).await, "a used one");
    assert_refused(&both(&admin, "other", file.clone()).await, "an unknown one");
    assert!(is_empty(&app, &admin).await);

    // A good one brings the file in as its Admin's, whoever's session is beside it.
    let bos = ticket(&app, &bo).await;
    let res = both(&admin, &bos, file).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let bo_id = app.get("/api/me", Some(&bo)).await.body["member"]["id"].clone();
    let main = app.main_branch(&admin).await;
    let changes = format!("/api/branches/{main}/changes");
    let changes = app.get(&changes, Some(&admin)).await.body;
    assert_eq!(changes["changes"][0]["author"], bo_id);
}

#[tokio::test]
async fn an_authorization_header_says_nothing_to_the_import() {
    // A proxy in front of the server may ask for a password or a token of its own, and pass it
    // on with every request.
    let file = workspace_file().await;
    for authorization in ["Basic YTpi", "Bearer a.b.c", "Infall-Import other"] {
        for by_ticket in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let app = team(dir.path());
            let admin = app.admin().await;
            let ticket = ticket(&app, &admin).await;
            let who = match by_ticket {
                true => (TICKET, ticket.as_str()),
                false => (header::COOKIE, admin.as_str()),
            };
            let headers = [(header::AUTHORIZATION, authorization), who];
            let res = app.send(sending(&headers, file.clone())).await;
            let about = format!("{authorization}, by ticket: {by_ticket}");
            assert_eq!(res.status, StatusCode::OK, "{about}: {}", res.text);
        }
    }
}

// ---------------------------------------------------------------- the client goes away

#[tokio::test]
async fn an_import_with_a_ticket_ends_or_is_finished_as_any_other_when_the_app_goes_away() {
    let dir = tempfile::tempdir().unwrap();
    let app = team(dir.path());
    let admin = app.admin().await;
    let file = workspace_file().await;

    // While the file is being sent: nothing is left, and the ticket is used.
    let first = ticket(&app, &admin).await;
    let half = file[..file.len() / 2].to_vec();
    let start = futures_util::stream::iter([Ok::<_, std::io::Error>(half)]);
    let body = Body::from_stream(start.chain(futures_util::stream::pending()));
    let req = sending(&[(TICKET, &first)], body);
    let handling = tokio::spawn(app.router.clone().oneshot(req));
    eventually("the file is coming in", || scratch_in(dir.path())).await;
    handling.abort();
    assert!(handling.await.unwrap_err().is_cancelled());
    eventually("no scratch file is left", || !scratch_in(dir.path())).await;
    assert!(is_empty(&app, &admin).await);
    assert!(!is_good(&app, &first).await);

    // Once it was sent whole, it is brought in.
    let second = ticket(&app, &admin).await;
    let read = Arc::new(AtomicBool::new(false));
    let end = {
        let read = read.clone();
        futures_util::stream::poll_fn(move |_| {
            read.store(true, Ordering::SeqCst);
            Poll::Ready(None)
        })
    };
    let body = futures_util::stream::iter([Ok::<_, std::io::Error>(file)]).chain(end);
    let req = sending(&[(TICKET, &second)], Body::from_stream(body));
    let mut handling = Box::pin(app.router.clone().oneshot(req));
    while !read.load(Ordering::SeqCst) {
        assert!(futures_util::poll!(&mut handling).is_pending(), "answered");
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    drop(handling);
    let main = app.main_branch(&admin).await;
    let changes = format!("/api/branches/{main}/changes");
    let brought_in = async {
        while app.get(&changes, Some(&admin)).await.body["seq"] != 1 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let waited = tokio::time::timeout(common::gated::SOON, brought_in).await;
    assert!(waited.is_ok(), "the file was not brought in");
}
