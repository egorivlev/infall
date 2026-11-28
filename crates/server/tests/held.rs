//! Held Suggestions (contract §22): made over `/mcp` with `X-Infall-Hold: 1`, seen only by
//! the Member whose token made them until that Member shares them.

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::*;
use infall_server::store::{MemoryStore, SqliteStore, Store};
use serde_json::{Value, json};

/// An Admin and a Member, each with a token, and two Cards on `main`.
struct World {
    app: TestApp,
    admin: String,
    bea: String,
    admin_id: String,
    bea_id: String,
    main: String,
    admins: String,
    beas: String,
    a: String,
    b: String,
}

async fn member_id(app: &TestApp, cookie: &str) -> String {
    app.get("/api/me", Some(cookie)).await.body["member"]["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn world_on(store: Arc<dyn Store>) -> World {
    let app = TestApp::with_store(store);
    let admin = app.admin().await;
    let bea = app.join(&admin, "bea@example.org", "member", None).await;
    let main = app.main_branch(&admin).await;
    let (a, b) = (new_id(), new_id());
    app.ops(
        &admin,
        &main,
        json!([create_card(&a, "Card A"), create_card(&b, "Card B")]),
    )
    .await;
    World {
        admin_id: member_id(&app, &admin).await,
        bea_id: member_id(&app, &bea).await,
        admins: app.access_token(&admin, "admin's").await,
        beas: app.access_token(&bea, "bea's").await,
        app,
        admin,
        bea,
        main,
        a,
        b,
    }
}

fn stores() -> Vec<Arc<dyn Store>> {
    vec![
        Arc::new(MemoryStore::new()),
        Arc::new(SqliteStore::open_in_memory().unwrap()),
    ]
}

impl World {
    /// A tool call with the given `X-Infall-Hold` value (none: no header).
    async fn call(&self, token: &str, hold: Option<&str>, tool: &str, arguments: Value) -> Value {
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments }
        });
        let mut req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        if let Some(h) = hold {
            req = req.header("x-infall-hold", h);
        }
        let res = self
            .app
            .send(req.body(Body::from(body.to_string())).unwrap())
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let result = &res.body["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_eq!(result["isError"], false, "{text}");
        serde_json::from_str(text).unwrap()
    }

    /// A held Connection from A to B, by the token's Member: its id.
    async fn held_connection(&self, token: &str) -> String {
        self.call(
            token,
            Some("1"),
            "suggest_connection",
            json!({ "from": self.a, "to": self.b, "reason": "From my files." }),
        )
        .await["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn list(&self, cookie: &str) -> Vec<Value> {
        let res = self
            .app
            .get(
                &format!("/api/suggestions?branch={}", self.main),
                Some(cookie),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        res.body["suggestions"].as_array().unwrap().clone()
    }

    async fn act(&self, cookie: &str, id: &str, action: &str, body: Value) -> Res {
        self.app
            .post(
                &format!("/api/suggestions/{id}/{action}"),
                Some(cookie),
                body,
            )
            .await
    }

    fn connection_ops(&self) -> Value {
        json!({ "ops": [create(&new_id(), "Connection", json!({
            "from": { "Ref": self.a }, "to": { "Ref": self.b }
        }))] })
    }
}

#[tokio::test]
async fn a_held_suggestion_exists_only_for_the_member_who_made_it() {
    for store in stores() {
        let w = world_on(store).await;
        let held = w.held_connection(&w.beas).await;
        // Any other value, or none, is not held.
        for hold in [None, Some("0"), Some("true"), Some("yes")] {
            let made = w
                .call(
                    &w.beas,
                    hold,
                    "suggest_source",
                    json!({ "card": w.a, "doi": format!("10.1/{hold:?}"), "reason": "r" }),
                )
                .await;
            let theirs = w.list(&w.admin).await;
            assert!(theirs.iter().any(|s| s["id"] == made["id"]), "{hold:?}");
            assert!(theirs.iter().all(|s| s.get("held").is_none()));
        }

        let mine = w.list(&w.bea).await;
        let it = mine
            .iter()
            .find(|s| s["id"] == held)
            .expect("listed for Bea");
        assert_eq!(it["held"], true);
        assert_eq!(it["created_by"], w.bea_id);
        assert_eq!(it["state"], "pending");
        let theirs = w.list(&w.admin).await;
        assert_eq!(theirs.len(), 4);
        assert!(theirs.iter().all(|s| s["id"] != held));

        // For everyone else it does not exist: the same answer as for an unknown id.
        let stored = w.app.workspace_bytes();
        for (action, body) in [
            ("accept", w.connection_ops()),
            ("reject", json!({})),
            ("reopen", json!({})),
            ("share", json!({})),
        ] {
            let res = w.act(&w.admin, &held, action, body.clone()).await;
            assert_eq!(
                (res.status, res.code()),
                (StatusCode::NOT_FOUND, "not_found"),
                "{action}"
            );
            assert!(!res.text.contains(&held));
            let unknown = w.act(&w.admin, &new_id(), action, body).await;
            assert_eq!(unknown.body, res.body, "{action}");
        }
        assert_eq!(w.app.workspace_bytes(), stored);
        // Over /mcp: the Admin's AI is not shown it either.
        let listed = w.call(&w.admins, None, "list_suggestions", json!({})).await;
        assert!(!listed.to_string().contains(&held));
        let listed = w.call(&w.beas, None, "list_suggestions", json!({})).await;
        assert!(listed.as_array().unwrap().iter().any(|s| s["id"] == held));
        assert_eq!(listed.as_array().unwrap().len(), 5);
    }
}

#[tokio::test]
async fn the_creator_shares_accepts_rejects_and_reopens_a_held_suggestion() {
    for store in stores() {
        let w = world_on(store).await;
        let held = w.held_connection(&w.beas).await;
        // Rejected, it stays held; reopened, too.
        let res = w.act(&w.bea, &held, "reject", json!({})).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(res.body["suggestion"]["held"], true);
        assert!(w.list(&w.admin).await.is_empty());
        let res = w.act(&w.bea, &held, "share", json!({})).await;
        assert_eq!(
            (res.status, res.code()),
            (StatusCode::CONFLICT, "already_decided")
        );
        let res = w.act(&w.bea, &held, "reopen", json!({})).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(res.body["suggestion"]["held"], true);

        // Shared: no longer held, and there for everyone.
        let res = w.act(&w.bea, &held, "share", json!({})).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert!(res.body["suggestion"].get("held").is_none());
        assert_eq!(res.body["suggestion"]["state"], "pending");
        let theirs = w.list(&w.admin).await;
        assert_eq!(theirs.len(), 1);
        assert_eq!(theirs[0]["id"], held);
        assert!(theirs[0].get("held").is_none());
        // Sharing what is not held is not found, for the creator too.
        let res = w.act(&w.bea, &held, "share", json!({})).await;
        assert_eq!(
            (res.status, res.code()),
            (StatusCode::NOT_FOUND, "not_found")
        );
        let res = w.act(&w.admin, &held, "share", json!({})).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND);

        // The creator accepts a held one like any other; it becomes Research Content.
        let other = w
            .call(
                &w.beas,
                Some("1"),
                "suggest_source",
                json!({ "card": w.b, "doi": "10.1/private", "reason": "r" }),
            )
            .await["id"]
            .as_str()
            .unwrap()
            .to_string();
        let (source, attachment) = (new_id(), new_id());
        let res = w
            .act(
                &w.bea,
                &other,
                "accept",
                json!({ "ops": [
                    create(&source, "Source", json!({ "doi": { "Text": "10.1/private" } })),
                    create(&attachment, "Attachment", json!({
                        "card": { "Ref": w.b }, "source": { "Ref": source }
                    })),
                ] }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(res.body["suggestion"]["state"], "accepted");
        let sources = w.call(&w.admins, None, "list_sources", json!({})).await;
        assert_eq!(sources["sources"][0]["doi"], "10.1/private");
        let res = w.act(&w.bea, &other, "share", json!({})).await;
        assert_eq!(
            (res.status, res.code()),
            (StatusCode::CONFLICT, "already_decided")
        );
        let _ = &w.admin_id;
    }
}

#[tokio::test]
async fn duplicates_are_matched_against_the_callers_held_ones_and_the_shared_ones_only() {
    let w = world_on(Arc::new(MemoryStore::new())).await;
    let beas_held = w.held_connection(&w.beas).await;
    // Bea again, held: her own held one.
    assert_eq!(w.held_connection(&w.beas).await, beas_held);
    // The same Connection from the Admin, held or not: never Bea's held one.
    let admins_held = w.held_connection(&w.admins).await;
    assert_ne!(admins_held, beas_held);
    let admins_shared = w
        .call(
            &w.admins,
            None,
            "suggest_connection",
            json!({ "from": w.b, "to": w.a, "reason": "Public." }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(admins_shared, beas_held);
    assert_eq!(
        admins_shared, admins_held,
        "the caller's own held one is returned as it is"
    );
    // Now a shared one exists; a held request from Bea for something not held by her yet
    // finds it (it is public already).
    let src = |doi: &str| json!({ "card": w.a, "doi": doi, "reason": "r" });
    let public = w
        .call(&w.admins, None, "suggest_source", src("10.1/p"))
        .await;
    let again = w
        .call(&w.beas, Some("1"), "suggest_source", src("10.1/p"))
        .await;
    assert_eq!(again["id"], public["id"]);
    // The Admin sees their held one and the public one; Bea her held one and the public one.
    assert_eq!(w.list(&w.admin).await.len(), 2);
    assert_eq!(w.list(&w.bea).await.len(), 2);
}

#[tokio::test]
async fn held_suggestions_count_toward_the_hundred_pending() {
    let w = world_on(Arc::new(MemoryStore::new())).await;
    for i in 0..100 {
        w.call(
            &w.beas,
            Some("1"),
            "suggest_source",
            json!({ "card": w.a, "doi": format!("10.1/{i}"), "reason": "r" }),
        )
        .await;
        w.app.clock.advance(1_000);
    }
    let err = w
        .app
        .tool_err(
            &w.admins,
            "suggest_connection",
            json!({ "from": w.a, "to": w.b, "reason": "r" }),
        )
        .await;
    assert!(
        err.starts_with("This Branch already has 100 pending Suggestions."),
        "{err}"
    );
    assert!(w.list(&w.admin).await.is_empty());
}

#[tokio::test]
async fn removing_a_member_deletes_their_held_suggestions_and_keeps_the_shared_ones() {
    for store in stores() {
        let w = world_on(store).await;
        let held = w.held_connection(&w.beas).await;
        let shared = w
            .call(
                &w.beas,
                None,
                "suggest_source",
                json!({ "card": w.a, "doi": "10.1/kept", "reason": "r" }),
            )
            .await;
        let res = w
            .app
            .delete(&format!("/api/members/{}", w.bea_id), Some(&w.admin))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let list = w.list(&w.admin).await;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], shared["id"]);
        assert_eq!(w.app.store.suggestion(held.parse().unwrap()).unwrap(), None);
    }
}

/// The held ones in a Workspace file at `file`, by id, with their creators.
fn held_in(file: &std::path::Path) -> Vec<(String, String)> {
    let conn = rusqlite::Connection::open(file).unwrap();
    let mut stmt = conn
        .prepare("SELECT id, created_by FROM suggestions WHERE held = 1 ORDER BY id")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn ids_in(file: &std::path::Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(file).unwrap();
    let mut stmt = conn
        .prepare("SELECT id FROM suggestions ORDER BY id")
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// A Team Workspace on a database file, the Admin and Bea each with a held Suggestion and
/// Bea with a shared one: (world, admin's held, Bea's held, Bea's shared).
async fn team_on_file(db: &std::path::Path) -> (World, String, String, String) {
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open(db).unwrap());
    let path = db.to_path_buf();
    let app = TestApp::with_config(store, move |c| c.db = path);
    let admin = app.admin().await;
    let bea = app.join(&admin, "bea@example.org", "member", None).await;
    let main = app.main_branch(&admin).await;
    let (a, b) = (new_id(), new_id());
    app.ops(
        &admin,
        &main,
        json!([create_card(&a, "Card A"), create_card(&b, "Card B")]),
    )
    .await;
    let w = World {
        admin_id: member_id(&app, &admin).await,
        bea_id: member_id(&app, &bea).await,
        admins: app.access_token(&admin, "admin's").await,
        beas: app.access_token(&bea, "bea's").await,
        app,
        admin,
        bea,
        main,
        a,
        b,
    };
    let admins_held = w.held_connection(&w.admins).await;
    let beas_held = w
        .call(
            &w.beas,
            Some("1"),
            "suggest_source",
            json!({ "card": w.a, "doi": "10.1/bea", "reason": "r" }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let shared = w
        .call(
            &w.beas,
            None,
            "suggest_source",
            json!({ "card": w.b, "doi": "10.1/kept", "reason": "r" }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    (w, admins_held, beas_held, shared)
}

#[tokio::test]
async fn held_suggestions_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("infall.db");
    let (w, admins_held, beas_held, shared) = team_on_file(&db).await;
    drop(w);
    let store = SqliteStore::open(&db).unwrap();
    for id in [&admins_held, &beas_held] {
        assert!(store.suggestion(id.parse().unwrap()).unwrap().unwrap().held);
    }
    assert!(
        !store
            .suggestion(shared.parse().unwrap())
            .unwrap()
            .unwrap()
            .held
    );
}

#[tokio::test]
async fn an_admins_export_keeps_only_their_own_held_suggestions() {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("infall.db");
    let (w, admins_held, beas_held, shared) = team_on_file(&db).await;
    let req = Request::builder()
        .method(Method::GET)
        .uri("/api/workspace/export")
        .header(header::ORIGIN, ORIGIN)
        .header("x-infall-request", "1")
        .header(header::COOKIE, &w.admin)
        .body(Body::empty())
        .unwrap();
    let res = w.app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let file = dir.path().join("admin.infall");
    std::fs::write(&file, &bytes).unwrap();
    // The Admin's own held one stays held, with its creator; Bea's is not in the file at all.
    assert_eq!(
        held_in(&file),
        vec![(admins_held.clone(), w.admin_id.clone())]
    );
    let ids = ids_in(&file);
    assert!(!ids.contains(&beas_held));
    assert!(ids.contains(&shared));
    // The server's own database still has every one.
    assert!(
        w.app
            .store
            .suggestion(beas_held.parse().unwrap())
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn the_command_line_export_leaves_out_every_held_suggestion() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("infall.db");
    let (w, admins_held, beas_held, shared) = team_on_file(&db).await;
    drop(w);
    let file = dir.path().join("cli.infall");
    infall_server::transfer::export_from_command_line(&db, &file).unwrap();
    assert!(held_in(&file).is_empty());
    let ids = ids_in(&file);
    assert!(!ids.contains(&admins_held) && !ids.contains(&beas_held));
    assert_eq!(ids, vec![shared.clone()]);
    // And brought back, the shared one is all there is.
    let target = dir.path().join("back").join("workspace.db");
    infall_server::local::import_workspace(&file, &target).unwrap();
    let store = SqliteStore::open(&target).unwrap();
    assert!(store.suggestion(shared.parse().unwrap()).unwrap().is_some());
    assert!(
        store
            .suggestion(beas_held.parse().unwrap())
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_local_workspaces_export_keeps_its_members_held_suggestions() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.db");
    let (w, admins_held, beas_held, shared) = team_on_file(&db).await;
    let _ = &w.bea_id;
    drop(w);
    // As a Local Workspace: a Preset, its one Member with an email, the other a name only
    // (as one made from a Team file has).
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "INSERT INTO settings (name, value) VALUES ('preset', 'blank');
             UPDATE members SET email = NULL WHERE email = 'bea@example.org';",
        )
        .unwrap();
    }
    let file = dir.path().join("local.infall");
    infall_server::local::export_workspace(&db, &file).unwrap();
    let held: Vec<String> = held_in(&file).into_iter().map(|(id, _)| id).collect();
    assert_eq!(held, vec![admins_held]);
    let ids = ids_in(&file);
    assert!(!ids.contains(&beas_held));
    assert!(ids.contains(&shared));
}
