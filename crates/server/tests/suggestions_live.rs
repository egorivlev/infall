mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn serve(app: &TestApp) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    addr
}

async fn next_frame(ws: &mut Socket) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a frame within 5 s")
            .expect("the socket is open")
            .unwrap();
        if let Message::Text(t) = msg {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

/// Reads frames until one that is not `presence`.
async fn next_news(ws: &mut Socket) -> Value {
    loop {
        let frame = next_frame(ws).await;
        if frame["type"] != "presence" {
            return frame;
        }
    }
}

/// Asserts nothing but `presence` arrives for a short while.
async fn quiet(ws: &mut Socket) {
    let until = tokio::time::Instant::now() + Duration::from_millis(200);
    while let Ok(Some(Ok(msg))) = tokio::time::timeout_at(until, ws.next()).await {
        if let Message::Text(t) = msg {
            let frame: Value = serde_json::from_str(&t).unwrap();
            assert_eq!(frame["type"], "presence", "unexpected frame {t}");
        }
    }
}

/// A connection whose server task is known to be running, subscribed to nothing.
async fn connected(addr: SocketAddr, cookie: &str) -> Socket {
    let mut req = format!("ws://{addr}/api/ws").into_client_request().unwrap();
    req.headers_mut()
        .insert("cookie", HeaderValue::from_str(cookie).unwrap());
    req.headers_mut()
        .insert("origin", HeaderValue::from_static(ORIGIN));
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    ws.send(Message::Text("ping?".into())).await.unwrap();
    assert_eq!(next_frame(&mut ws).await["type"], "error");
    ws
}

async fn subscribed(addr: SocketAddr, cookie: &str, branch: &str) -> Socket {
    let mut ws = connected(addr, cookie).await;
    let msg = json!({ "type": "subscribe", "branch": branch, "after": u32::MAX });
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
    assert_eq!(next_news(&mut ws).await["type"], "subscribed");
    assert_eq!(next_frame(&mut ws).await["type"], "presence");
    assert_eq!(next_frame(&mut ws).await["type"], "editing");
    ws
}

/// A Guest's connection subscribed to `branch` at its head: `subscribed` and nothing more.
async fn guest_subscribed(addr: SocketAddr, cookie: &str, branch: &str) -> Socket {
    // The head is learnt on a connection of its own, so that this one is owed no `refresh`.
    let mut probe = connected(addr, cookie).await;
    let msg = json!({ "type": "subscribe", "branch": branch, "after": u32::MAX }).to_string();
    probe.send(Message::Text(msg.into())).await.unwrap();
    let head = next_frame(&mut probe).await["seq"].as_u64().unwrap();
    drop(probe);
    let mut ws = connected(addr, cookie).await;
    let msg = json!({ "type": "subscribe", "branch": branch, "after": head }).to_string();
    ws.send(Message::Text(msg.into())).await.unwrap();
    assert_eq!(
        next_frame(&mut ws).await,
        json!({ "type": "subscribed", "branch": branch, "seq": head })
    );
    ws
}

/// An Admin, two Members and a Guest; `main` with two Cards and `side` forked from it.
struct World {
    app: TestApp,
    addr: SocketAddr,
    main: String,
    side: String,
    admin: String,
    bea: String,
    cal: String,
    guest: String,
    token: String,
    a: String,
    b: String,
}

async fn world() -> World {
    let app = TestApp::with_store(Arc::new(infall_server::store::MemoryStore::new()));
    let admin = app.admin().await;
    let bea = app.join(&admin, "bea@example.org", "member", None).await;
    let cal = app.join(&admin, "cal@example.org", "member", None).await;
    let guest = app
        .join(
            &admin,
            "gus@example.org",
            "guest",
            Some(START + 100_000_000),
        )
        .await;
    let main = app.main_branch(&admin).await;
    let (a, b) = (new_id(), new_id());
    app.ops(
        &admin,
        &main,
        json!([create_card(&a, "Card A"), create_card(&b, "Card B")]),
    )
    .await;
    let res = app
        .post(
            "/api/branches",
            Some(&admin),
            json!({ "name": "side", "from": { "branch": main, "seq": 2 } }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let side = res.body["branch"]["id"].as_str().unwrap().to_string();
    let token = app.access_token(&admin, "tools").await;
    let addr = serve(&app).await;
    World {
        app,
        addr,
        main,
        side,
        admin,
        bea,
        cal,
        guest,
        token,
        a,
        b,
    }
}

impl World {
    /// The `suggestions` frame a subscriber of `branch` should get now.
    async fn frame(&self, branch: &str) -> Value {
        let res = self
            .app
            .get(
                &format!("/api/suggestions?branch={branch}"),
                Some(&self.admin),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        json!({ "type": "suggestions", "branch": branch, "suggestions": res.body["suggestions"] })
    }
}

#[tokio::test]
async fn every_suggestion_change_goes_to_the_members_subscribed_to_that_branch() {
    let w = world().await;
    let mut bea = subscribed(w.addr, &w.bea, &w.main).await;
    let mut admin = subscribed(w.addr, &w.admin, &w.main).await;
    let mut cal = subscribed(w.addr, &w.cal, &w.side).await;
    let mut guest = guest_subscribed(w.addr, &w.guest, &w.main).await;
    let mut idle = connected(w.addr, &w.bea).await;

    // Proposed through the tool layer.
    let made = w
        .app
        .tool_ok(
            &w.token,
            "suggest_source",
            json!({ "card": w.a, "doi": "10.1/x", "reason": "Relevant." }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_string();
    let expected = w.frame(&w.main).await;
    assert_eq!(expected["suggestions"].as_array().unwrap().len(), 1);
    assert_eq!(expected["suggestions"][0]["id"], id);
    for ws in [&mut bea, &mut admin] {
        assert_eq!(next_news(ws).await, expected);
    }
    // A duplicate and a refused proposal change nothing, so send nothing.
    w.app
        .tool_ok(
            &w.token,
            "suggest_source",
            json!({ "card": w.a, "doi": "10.1/x", "reason": "Again." }),
        )
        .await;
    w.app
        .tool_err(
            &w.token,
            "suggest_source",
            json!({ "card": w.a, "reason": "No source." }),
        )
        .await;

    // Rejected, then reopened.
    for (action, state) in [("reject", "rejected"), ("reopen", "pending")] {
        let res = w
            .app
            .post(
                &format!("/api/suggestions/{id}/{action}"),
                Some(&w.bea),
                json!({}),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let expected = w.frame(&w.main).await;
        assert_eq!(expected["suggestions"][0]["state"], state);
        for ws in [&mut bea, &mut admin] {
            assert_eq!(next_news(ws).await, expected);
        }
    }
    // A refused action sends nothing.
    let res = w
        .app
        .post(
            &format!("/api/suggestions/{id}/reopen"),
            Some(&w.bea),
            json!({}),
        )
        .await;
    assert_eq!(res.code(), "already_decided");

    // Accepted: the `changes` frame, then the `suggestions` frame. The Guest is only told
    // to read the Board again.
    let (source, attachment) = (new_id(), new_id());
    let res = w
        .app
        .post(
            &format!("/api/suggestions/{id}/accept"),
            Some(&w.bea),
            json!({ "ops": [
                create(&source, "Source", json!({ "doi": { "Text": "10.1/x" } })),
                create(&attachment, "Attachment", json!({ "card": { "Ref": w.a }, "source": { "Ref": source } })),
            ] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let changes = json!({
        "type": "changes", "branch": w.main, "seq": res.body["seq"], "changes": res.body["changes"]
    });
    assert_eq!(changes["seq"], 4);
    let expected = w.frame(&w.main).await;
    assert_eq!(expected["suggestions"][0], res.body["suggestion"]);
    assert_eq!(expected["suggestions"][0]["state"], "accepted");
    for ws in [&mut bea, &mut admin] {
        assert_eq!(next_news(ws).await, changes);
        assert_eq!(next_news(ws).await, expected);
    }
    assert_eq!(
        next_frame(&mut guest).await,
        json!({ "type": "refresh", "branch": w.main, "seq": 4 })
    );

    // Nobody else heard any of it: not the Member on another Branch, not the Guest on
    // this one, not a connection subscribed to nothing.
    quiet(&mut cal).await;
    quiet(&mut guest).await;
    quiet(&mut idle).await;
    quiet(&mut bea).await;

    // A Suggestion on `side` goes to Cal only.
    w.app
        .tool_ok(
            &w.token,
            "suggest_connection",
            json!({ "branch": "side", "from": w.a, "to": w.b, "reason": "Linked." }),
        )
        .await;
    let expected = w.frame(&w.side).await;
    assert_eq!(expected["suggestions"].as_array().unwrap().len(), 1);
    assert_eq!(next_news(&mut cal).await, expected);
    quiet(&mut bea).await;
    quiet(&mut admin).await;
    quiet(&mut guest).await;

    // After moving to `side`, Bea hears about `side` and no longer about `main`.
    let msg = json!({ "type": "subscribe", "branch": w.side, "after": u32::MAX });
    bea.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
    assert_eq!(next_news(&mut bea).await["type"], "subscribed");
    assert_eq!(next_news(&mut bea).await["type"], "editing");
    w.app
        .tool_ok(
            &w.token,
            "suggest_source",
            json!({ "card": w.b, "doi": "10.1/y", "reason": "On main." }),
        )
        .await;
    assert_eq!(next_news(&mut admin).await, w.frame(&w.main).await);
    w.app
        .tool_ok(
            &w.token,
            "suggest_source",
            json!({ "branch": "side", "card": w.b, "doi": "10.1/z", "reason": "On side." }),
        )
        .await;
    let expected = w.frame(&w.side).await;
    assert_eq!(next_news(&mut bea).await, expected);
    assert_eq!(next_news(&mut cal).await, expected);
    quiet(&mut guest).await;
}

#[tokio::test]
async fn a_stale_or_refused_accept_sends_no_frame() {
    let w = world().await;
    let made = w
        .app
        .tool_ok(
            &w.token,
            "suggest_connection",
            json!({ "from": w.a, "to": w.b, "reason": "Linked." }),
        )
        .await;
    let id = made["id"].as_str().unwrap();
    let mut bea = subscribed(w.addr, &w.bea, &w.main).await;

    // Refused by the core.
    let res = w
        .app
        .post(
            &format!("/api/suggestions/{id}/accept"),
            Some(&w.bea),
            json!({ "ops": [create_card(&w.a, "Exists already")] }),
        )
        .await;
    assert_eq!(res.code(), "rejected");
    quiet(&mut bea).await;

    // Stale: one end is deleted (that edit itself is a `changes` frame).
    w.app.ops(&w.admin, &w.main, json!([delete_op(&w.b)])).await;
    assert_eq!(next_news(&mut bea).await["type"], "changes");
    let res = w
        .app
        .post(
            &format!("/api/suggestions/{id}/accept"),
            Some(&w.bea),
            json!({ "ops": [create(&new_id(), "Connection", json!({
                "from": { "Ref": w.a }, "to": { "Ref": w.b }
            }))] }),
        )
        .await;
    assert_eq!(res.code(), "stale");
    quiet(&mut bea).await;
    assert_eq!(w.frame(&w.main).await["suggestions"][0]["state"], "pending");
}

#[tokio::test]
async fn card_and_block_suggestions_go_out_in_their_own_shapes_and_not_to_guests() {
    let w = world().await;
    let mut bea = subscribed(w.addr, &w.bea, &w.main).await;
    let mut guest = guest_subscribed(w.addr, &w.guest, &w.main).await;

    let card = w
        .app
        .tool_ok(
            &w.token,
            "suggest_card",
            json!({ "title": "A new idea", "text": "Its Page.", "related_to": w.a,
                    "reason": "Missing." }),
        )
        .await;
    let expected = w.frame(&w.main).await;
    assert_eq!(next_news(&mut bea).await, expected);
    assert_eq!(expected["suggestions"][0]["id"], card["id"]);
    assert_eq!(
        expected["suggestions"][0]["new_card"],
        json!({ "title": "A new idea", "text": "Its Page.", "related_to": w.a })
    );

    w.app.clock.advance(1_000);
    let block = w
        .app
        .tool_ok(
            &w.token,
            "suggest_block",
            json!({ "card": w.b, "text": "More on B.", "reason": "Missing." }),
        )
        .await;
    let expected = w.frame(&w.main).await;
    assert_eq!(next_news(&mut bea).await, expected);
    assert_eq!(expected["suggestions"][0]["id"], block["id"]);
    assert_eq!(expected["suggestions"][0]["card"], w.b);
    assert_eq!(
        expected["suggestions"][0]["block"],
        json!({ "action": "add", "text": "More on B." })
    );
    quiet(&mut guest).await;
}

/// A tool call over `/mcp` with `X-Infall-Hold: 1`.
async fn held_call(app: &TestApp, token: &str, tool: &str, arguments: Value) -> Value {
    use axum::body::Body;
    use axum::http::{Method, Request, header};
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments }
    });
    let req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-infall-hold", "1")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.send(req).await;
    assert_eq!(res.body["result"]["isError"], false, "{}", res.text);
    serde_json::from_str(res.body["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn a_held_suggestion_reaches_only_its_creators_sockets_until_it_is_shared() {
    let w = world().await;
    let beas = w.app.access_token(&w.bea, "bea's").await;
    let mut bea = subscribed(w.addr, &w.bea, &w.main).await;
    let mut admin = subscribed(w.addr, &w.admin, &w.main).await;
    let mut guest = guest_subscribed(w.addr, &w.guest, &w.main).await;

    let made = held_call(
        &w.app,
        &beas,
        "suggest_connection",
        json!({ "from": w.a, "to": w.b, "reason": "From my files." }),
    )
    .await;
    let id = made["id"].as_str().unwrap().to_string();
    let frame = next_news(&mut bea).await;
    assert_eq!(frame["type"], "suggestions");
    assert_eq!(frame["suggestions"][0]["id"], id);
    assert_eq!(frame["suggestions"][0]["held"], true);
    // Nobody else hears anything of it, not even that something happened.
    quiet(&mut admin).await;
    quiet(&mut guest).await;

    // Rejected and reopened: still only Bea.
    for action in ["reject", "reopen"] {
        let res = w
            .app
            .post(
                &format!("/api/suggestions/{id}/{action}"),
                Some(&w.bea),
                json!({}),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(next_news(&mut bea).await["suggestions"][0]["id"], id);
        quiet(&mut admin).await;
    }
    // A public change goes to everyone, each with their own list.
    w.app
        .tool_ok(
            &w.token,
            "suggest_source",
            json!({ "card": w.a, "doi": "10.1/public", "reason": "Public." }),
        )
        .await;
    let to_bea = next_news(&mut bea).await;
    let to_admin = next_news(&mut admin).await;
    assert_eq!(to_bea["suggestions"].as_array().unwrap().len(), 2);
    assert_eq!(to_admin["suggestions"].as_array().unwrap().len(), 1);
    assert!(!to_admin.to_string().contains(&id));

    // Shared: everyone hears of it.
    let res = w
        .app
        .post(
            &format!("/api/suggestions/{id}/share"),
            Some(&w.bea),
            json!({}),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let to_admin = next_news(&mut admin).await;
    assert_eq!(to_admin, w.frame(&w.main).await);
    assert!(to_admin.to_string().contains(&id));
    assert_eq!(next_news(&mut bea).await, to_admin);
    quiet(&mut guest).await;
}

/// Stores a pending group Suggestion of the Member `by` as the tool layer would, whose
/// Card `p` has a Page text; held for them when `held`.
async fn store_group(w: &World, by: &str, held: bool, frame: &str) -> String {
    use infall_server::store::{
        GroupCard, GroupConnection, GroupEnd, SuggestedGroup, SuggestionKind, SuggestionRecord,
        SuggestionState,
    };
    let me = w.app.get("/api/me", Some(by)).await.body["member"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let uuid = |s: &str| uuid::Uuid::parse_str(s).unwrap();
    let record = SuggestionRecord {
        id: uuid::Uuid::new_v4(),
        branch: infall_core::BranchId(uuid(&w.main)),
        kind: SuggestionKind::Group,
        card: None,
        source: None,
        connection: None,
        new_card: None,
        block: None,
        group: Some(SuggestedGroup {
            frame: None,
            new_frame: Some(frame.into()),
            cards: vec![GroupCard {
                key: "p".into(),
                title: format!("{frame} card"),
                summary: Some("A summary.".into()),
                status: None,
                text: Some("Long Page text.".into()),
                visuals: vec![],
            }],
            connections: vec![GroupConnection {
                from: GroupEnd::Key("p".into()),
                to: GroupEnd::Card(uuid(&w.a)),
                kind: "related".into(),
                label: None,
            }],
        }),
        reason: "A cluster.".into(),
        created_by: infall_core::MemberId(uuid(&me)),
        model: None,
        created_at: START,
        state: SuggestionState::Pending,
        decided_by: None,
        decided_at: None,
        held,
    };
    w.app.store.insert_suggestion(&record).unwrap();
    record.id.to_string()
}

#[tokio::test]
async fn the_suggestions_frame_carries_the_outline() {
    let w = world().await;
    let mut bea = subscribed(w.addr, &w.bea, &w.main).await;
    let mut admin = subscribed(w.addr, &w.admin, &w.main).await;
    let mut guest = guest_subscribed(w.addr, &w.guest, &w.main).await;
    let shared = store_group(&w, &w.admin, false, "Shared").await;
    let held = store_group(&w, &w.bea, true, "Held").await;

    // Any change sends the list: here a new Suggestion through the tool layer.
    w.app
        .tool_ok(
            &w.token,
            "suggest_source",
            json!({ "card": w.a, "doi": "10.1/x", "reason": "Relevant." }),
        )
        .await;
    let to_admin = next_news(&mut admin).await;
    assert_eq!(to_admin, w.frame(&w.main).await);
    let group = to_admin["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == shared)
        .expect("the shared group is listed")
        .clone();
    assert!(group.get("group").is_none(), "{group}");
    assert_eq!(
        group["group_outline"],
        json!({
            "new_frame": "Shared",
            "cards": [{ "key": "p", "title": "Shared card" }],
            "connections": [{ "from": "p", "to": w.a, "kind": "related" }],
        })
    );
    assert!(!to_admin.to_string().contains("Long Page text"));
    assert!(!to_admin.to_string().contains(&held), "held for Bea only");

    let to_bea = next_news(&mut bea).await;
    let list = to_bea["suggestions"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    let theirs = list.iter().find(|s| s["id"] == held).expect("Bea's own");
    assert_eq!(theirs["group_outline"]["cards"][0]["title"], "Held card");
    assert!(theirs.get("group").is_none());
    assert!(!to_bea.to_string().contains("Long Page text"));
    quiet(&mut guest).await;
}
