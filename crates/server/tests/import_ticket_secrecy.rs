//! An import ticket never reaches the logs or an answer other than its own. This file holds
//! one test because it installs a process-wide log subscriber.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use common::*;
use infall_server::store::SqliteStore;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_ticket_never_reaches_the_logs_or_another_answer() {
    let captured = Captured::default();
    let writer = captured.clone();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .init();

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("team.db");
    let app = TestApp::with_config(Arc::new(SqliteStore::open(&db).unwrap()), |c| {
        c.db = db.clone();
    });
    let admin = app.admin().await;
    // Over a real connection, so that what the HTTP library logs is captured too.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let send = async |path: &str, ticket: &str, body: &str| {
        let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "POST {path} HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\norigin: {ORIGIN}\r\n\
             x-infall-request: 1\r\nx-infall-import-ticket: {ticket}\r\n\
             content-length: {}\r\n\r\n{body}",
            body.len()
        );
        tcp.write_all(req.as_bytes()).await.unwrap();
        let mut answer = String::new();
        tcp.read_to_string(&mut answer).await.unwrap();
        answer
    };
    let ask = async || {
        let ask = "/api/workspace/import-ticket";
        let res = app.post(ask, Some(&admin), Value::Null).await;
        res.body["ticket"].as_str().expect("a ticket").to_string()
    };

    // Used well, badly, twice, in the wrong place, and into a fault.
    let mut tickets = Vec::new();
    let mut answers = Vec::new();
    let first = ask().await;
    for (status, path, body) in [
        ("401", "/api/workspace/import-ticket", ""),
        ("401", "/mcp", "{}"),
        ("404", "/api/nothing", ""),
        ("400", "/api/workspace/import", "no Workspace file"),
        ("401", "/api/workspace/import", "no Workspace file"),
    ] {
        let answer = send(path, &first, body).await;
        let expected = format!("HTTP/1.1 {status}");
        assert!(answer.starts_with(&expected), "{path}: {answer}");
        answers.push(answer);
    }
    tickets.push(first);
    let unknown = "W".repeat(43);
    answers.push(send("/api/workspace/import", &unknown, "").await);
    tickets.push(unknown);
    let last = ask().await;
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE sessions")
        .unwrap();
    let answer = send("/api/workspace/import", &last, "").await;
    assert!(answer.starts_with("HTTP/1.1 500"), "{answer}");
    answers.push(answer);
    tickets.push(last);

    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    // The capture works...
    assert!(logs.contains("no such table"), "{logs}");
    assert!(logs.contains("import ticket made"), "{logs}");
    // ...and nothing holds a ticket, nor what it is kept as.
    for ticket in tickets {
        let hash = infall_server::auth::token_hash(&ticket);
        for secret in [ticket.as_str(), hash.as_str()] {
            assert!(!logs.contains(secret), "in the logs");
            assert!(!json!(answers).to_string().contains(secret), "in an answer");
        }
    }
}
