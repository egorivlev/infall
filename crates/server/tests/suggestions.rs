mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use common::*;
use infall_server::store::{MemoryStore, SCHEMA_VERSION, SqliteStore, Store};
use serde_json::{Value, json};

const WEEK: i64 = 7 * 24 * 60 * 60 * 1000;

/// An Admin (whose token the AI uses), a Member, a Guest and two Cards on `main`.
struct World {
    app: TestApp,
    admin: String,
    bea: String,
    guest: String,
    admin_id: String,
    bea_id: String,
    main: String,
    token: String,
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
    let guest = app
        .join(&admin, "gus@example.org", "guest", Some(START + 100 * WEEK))
        .await;
    let main = app.main_branch(&admin).await;
    let token = app.access_token(&admin, "tools").await;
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
        app,
        admin,
        bea,
        guest,
        main,
        token,
        a,
        b,
    }
}

async fn world() -> World {
    world_on(Arc::new(MemoryStore::new())).await
}

fn stores() -> Vec<Arc<dyn Store>> {
    vec![
        Arc::new(MemoryStore::new()),
        Arc::new(SqliteStore::open_in_memory().unwrap()),
    ]
}

impl World {
    async fn suggest_source(&self, doi: &str) -> String {
        let made = self
            .app
            .tool_ok(
                &self.token,
                "suggest_source",
                json!({ "card": self.a, "doi": doi, "title": "A paper", "reason": "Relevant." }),
            )
            .await;
        made["id"].as_str().unwrap().to_string()
    }

    async fn suggest_connection(&self) -> String {
        let made = self
            .app
            .tool_ok(
                &self.token,
                "suggest_connection",
                json!({ "from": self.a, "to": self.b, "kind": "directed", "reason": "A leads to B." }),
            )
            .await;
        made["id"].as_str().unwrap().to_string()
    }

    async fn list(&self) -> Vec<Value> {
        let res = self
            .app
            .get(
                &format!("/api/suggestions?branch={}", self.main),
                Some(&self.admin),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        res.body["suggestions"].as_array().unwrap().clone()
    }

    async fn state_of(&self, id: &str) -> String {
        self.list()
            .await
            .iter()
            .find(|s| s["id"] == id)
            .expect("listed")["state"]
            .as_str()
            .unwrap()
            .to_string()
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

    async fn board(&self) -> Value {
        self.app
            .get(
                &format!("/api/branches/{}/board", self.main),
                Some(&self.admin),
            )
            .await
            .body
    }

    /// The ops the UI builds for a Source Suggestion: a new Source and its Attachment.
    fn source_ops(&self, source: &str, attachment: &str, doi: &str) -> Value {
        json!([
            create(
                source,
                "Source",
                json!({ "doi": { "Text": doi }, "title": { "Text": "A paper" } })
            ),
            create(
                attachment,
                "Attachment",
                json!({ "card": { "Ref": self.a }, "source": { "Ref": source } })
            ),
        ])
    }

    fn connection_ops(&self, id: &str) -> Value {
        json!([create(
            id,
            "Connection",
            json!({
                "from": { "Ref": self.a }, "to": { "Ref": self.b }, "kind": { "Text": "directed" }
            })
        )])
    }
}

// ---------------------------------------------------------------- accept

#[tokio::test]
async fn accepting_a_source_applies_the_ops_as_the_accepting_member() {
    for store in stores() {
        let w = world_on(store).await;
        let id = w.suggest_source("10.1/x").await;
        w.app.clock.advance(60_000);
        let (source, attachment) = (new_id(), new_id());

        let res = w
            .act(
                &w.bea,
                &id,
                "accept",
                json!({ "ops": w.source_ops(&source, &attachment, "10.1/x") }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        // Two Cards were there (seq 2); the Source and the Attachment make 4.
        assert_eq!(res.body["seq"], 4);
        let changes = res.body["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 2);
        for change in changes {
            assert_eq!(
                change["author"], w.bea_id,
                "authored by who accepted, not by the AI's Member"
            );
            assert_eq!(change["at"], START + 60_000);
            assert_eq!(change["origin"], "Edit");
        }
        assert_eq!(changes[0]["op"]["Create"]["entity"], source);
        assert_eq!(changes[1]["op"]["Create"]["kind"], "Attachment");
        let accepted = &res.body["suggestion"];
        assert_eq!(accepted["id"], id);
        assert_eq!(accepted["state"], "accepted");
        assert_eq!(accepted["decided_by"], w.bea_id);
        assert_eq!(accepted["decided_at"], START + 60_000);
        assert_eq!(accepted["created_by"], w.admin_id);
        assert_eq!(accepted["created_at"], START);

        // It is on the Board, in the Changes, and listed as accepted.
        let board = w.board().await;
        assert_eq!(board["seq"], 4);
        assert_eq!(board["entities"][&source]["kind"], "Source");
        assert_eq!(
            board["entities"][&attachment]["fields"]["card"],
            json!({ "Ref": w.a })
        );
        let since = w
            .app
            .get(
                &format!("/api/branches/{}/changes?after=2", w.main),
                Some(&w.admin),
            )
            .await;
        assert_eq!(since.body["changes"], res.body["changes"]);
        assert_eq!(w.list().await, vec![accepted.clone()]);
        // The AI sees the Source now, and no pending Suggestion.
        let card = w
            .app
            .tool_ok(&w.token, "get_card", json!({ "card": w.a }))
            .await;
        assert_eq!(
            card["sources"],
            json!([{ "title": "A paper", "doi": "10.1/x" }])
        );
        assert_eq!(
            w.app.tool_ok(&w.token, "list_suggestions", json!({})).await,
            json!([])
        );

        // Accepting twice: already decided, and nothing more is applied.
        let stored = w.app.workspace_bytes();
        let again = w
            .act(
                &w.admin,
                &id,
                "accept",
                json!({ "ops": w.source_ops(&new_id(), &new_id(), "10.1/x") }),
            )
            .await;
        assert_eq!(again.status, StatusCode::CONFLICT);
        assert_eq!(again.code(), "already_decided");
        assert_eq!(w.app.workspace_bytes(), stored);
        assert_eq!(w.board().await["seq"], 4);
        assert_eq!(w.list().await[0]["decided_by"], w.bea_id);
        for action in ["reject", "reopen"] {
            let res = w.act(&w.admin, &id, action, json!({})).await;
            assert_eq!(res.code(), "already_decided", "{action}");
        }
        assert_eq!(w.state_of(&id).await, "accepted");
    }
}

#[tokio::test]
async fn accepting_a_connection_creates_it() {
    for store in stores() {
        let w = world_on(store).await;
        let id = w.suggest_connection().await;
        let connection = new_id();
        let res = w
            .act(
                &w.admin,
                &id,
                "accept",
                json!({ "ops": w.connection_ops(&connection) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(res.body["seq"], 3);
        assert_eq!(res.body["changes"].as_array().unwrap().len(), 1);
        assert_eq!(res.body["changes"][0]["author"], w.admin_id);
        assert_eq!(res.body["suggestion"]["state"], "accepted");
        assert_eq!(res.body["suggestion"]["decided_by"], w.admin_id);
        assert_eq!(
            w.app.tool_ok(&w.token, "list_connections", json!({})).await["connections"],
            json!([{
                "from": { "id": w.a, "title": "Card A" },
                "to": { "id": w.b, "title": "Card B" },
                "kind": "directed"
            }])
        );
    }
}

#[tokio::test]
async fn an_accept_the_core_refuses_is_409_rejected_and_leaves_it_pending() {
    for store in stores() {
        let w = world_on(store).await;
        let id = w.suggest_source("10.1/x").await;
        let stored = w.app.workspace_bytes();
        let source = new_id();
        let refused: Vec<Value> = vec![
            // An Attachment to a Source that does not exist.
            json!([create(
                &new_id(),
                "Attachment",
                json!({
                    "card": { "Ref": w.a }, "source": { "Ref": new_id() }
                })
            )]),
            // The first op is fine, the second is not: all or nothing.
            json!([
                create(&source, "Source", json!({ "doi": { "Text": "10.1/x" } })),
                create(
                    &new_id(),
                    "Attachment",
                    json!({ "card": { "Ref": new_id() }, "source": { "Ref": source } })
                ),
            ]),
            // An entity that already exists.
            json!([create_card(&w.a, "Again")]),
            // A value of the wrong type.
            json!([create(
                &new_id(),
                "Source",
                json!({ "doi": { "Float": 1.0 } })
            )]),
        ];
        for ops in refused {
            let res = w.act(&w.bea, &id, "accept", json!({ "ops": ops })).await;
            assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
            assert_eq!(res.code(), "rejected");
            assert!(
                !res.body["error"]["detail"].is_null(),
                "the core error is the detail"
            );
            assert_eq!(w.app.workspace_bytes(), stored);
            assert_eq!(w.state_of(&id).await, "pending");
        }
        assert_eq!(w.board().await["seq"], 2);
        assert!(w.board().await["entities"].get(&source).is_none());
        let listed = w.list().await;
        assert!(listed[0].get("decided_by").is_none());
        // It can still be accepted properly.
        let res = w
            .act(
                &w.bea,
                &id,
                "accept",
                json!({ "ops": w.source_ops(&source, &new_id(), "10.1/x") }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    }
}

#[tokio::test]
async fn accepting_after_the_card_was_deleted_is_409_stale_and_leaves_it_pending() {
    for store in stores() {
        let w = world_on(store).await;
        let for_source = w.suggest_source("10.1/x").await;
        let for_connection = w.suggest_connection().await;
        // A Suggestion that does not involve Card A at all is not affected.
        let spare = new_id();
        w.app
            .ops(&w.admin, &w.main, json!([create_card(&spare, "Card C")]))
            .await;
        let untouched = w
            .app
            .tool_ok(
                &w.token,
                "suggest_connection",
                json!({ "from": w.b, "to": spare, "reason": "Unrelated to A." }),
            )
            .await["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Card A — the Source's Card and one end of the Connection — is deleted.
        w.app.ops(&w.admin, &w.main, json!([delete_op(&w.a)])).await;
        let stored = w.app.workspace_bytes();
        let seq = w.board().await["seq"].clone();

        let res = w
            .act(
                &w.bea,
                &for_source,
                "accept",
                json!({ "ops": w.source_ops(&new_id(), &new_id(), "10.1/x") }),
            )
            .await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
        assert_eq!(res.code(), "stale");
        assert_eq!(
            res.body["error"]["message"],
            "The Board changed after this was suggested, so it can no longer be accepted as it is."
        );
        let res = w
            .act(
                &w.bea,
                &for_connection,
                "accept",
                json!({ "ops": w.connection_ops(&new_id()) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
        assert_eq!(res.code(), "stale");
        // Whatever the ops are: even ones the core would take.
        let res = w
            .act(
                &w.bea,
                &for_source,
                "accept",
                json!({ "ops": [create_card(&new_id(), "Else")] }),
            )
            .await;
        assert_eq!(res.code(), "stale");

        assert_eq!(w.app.workspace_bytes(), stored, "nothing was applied");
        assert_eq!(w.board().await["seq"], seq);
        for id in [&for_source, &for_connection] {
            assert_eq!(w.state_of(id).await, "pending");
        }
        let listed = w.list().await;
        assert!(listed.iter().all(|s| s.get("decided_by").is_none()));

        // The other end of a Connection counts the same.
        let res = w
            .act(
                &w.bea,
                &untouched,
                "accept",
                json!({ "ops": [create(&new_id(), "Connection", json!({
                "from": { "Ref": w.b }, "to": { "Ref": spare }
            }))] }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        // A stale Suggestion can still be rejected...
        let res = w.act(&w.bea, &for_connection, "reject", json!({})).await;
        assert_eq!(res.status, StatusCode::OK);
        // ...and once the Card is back, accepted.
        w.app
            .ops(
                &w.admin,
                &w.main,
                json!([{ "Undelete": { "entity": w.a } }]),
            )
            .await;
        let res = w
            .act(
                &w.bea,
                &for_source,
                "accept",
                json!({ "ops": w.source_ops(&new_id(), &new_id(), "10.1/x") }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    }
}

#[tokio::test]
async fn a_connection_suggestion_is_stale_when_its_far_end_is_deleted() {
    let w = world().await;
    let id = w.suggest_connection().await;
    w.app.ops(&w.admin, &w.main, json!([delete_op(&w.b)])).await;
    let stored = w.app.workspace_bytes();
    let res = w
        .act(
            &w.admin,
            &id,
            "accept",
            json!({ "ops": w.connection_ops(&new_id()) }),
        )
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.code(), "stale");
    assert_eq!(w.app.workspace_bytes(), stored);
    assert_eq!(w.state_of(&id).await, "pending");
}

#[tokio::test]
async fn accept_takes_one_to_twenty_ops_of_ordinary_size() {
    let w = world().await;
    let id = w.suggest_source("10.1/x").await;
    let stored = w.app.workspace_bytes();
    let many: Vec<Value> = (0..21)
        .map(|i| create_card(&new_id(), &format!("c{i}")))
        .collect();
    let huge = json!([create(
        &new_id(),
        "Source",
        json!({ "title": { "Text": "x".repeat(100_001) } })
    )]);
    for body in [
        json!({ "ops": [] }),
        json!({ "ops": many }),
        json!({ "ops": huge }),
        json!({}),
        json!({ "ops": "nope" }),
        json!({ "ops": [{ "Explode": {} }] }),
    ] {
        let res = w.act(&w.admin, &id, "accept", body).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.text);
        assert_eq!(res.code(), "bad_request");
    }
    assert_eq!(w.app.workspace_bytes(), stored);
    assert_eq!(w.state_of(&id).await, "pending");
    // Twenty are fine.
    let twenty: Vec<Value> = (0..20)
        .map(|i| create_card(&new_id(), &format!("c{i}")))
        .collect();
    let res = w
        .act(&w.admin, &id, "accept", json!({ "ops": twenty }))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.body["changes"].as_array().unwrap().len(), 20);

    for action in ["accept", "reject", "reopen"] {
        for unknown in [new_id(), "nope".to_string()] {
            let res = w
                .act(
                    &w.admin,
                    &unknown,
                    action,
                    json!({ "ops": [create_card(&new_id(), "x")] }),
                )
                .await;
            assert_eq!(res.status, StatusCode::NOT_FOUND, "{action} {unknown}");
        }
    }
    assert_eq!(w.board().await["seq"], 22);
}

// ---------------------------------------------------------------- reject, reopen

#[tokio::test]
async fn a_suggestion_is_rejected_and_reopened() {
    for store in stores() {
        let w = world_on(store).await;
        let id = w.suggest_source("10.1/x").await;
        let stored = w.app.workspace_bytes();
        // Only a rejected one can be reopened.
        let res = w.act(&w.bea, &id, "reopen", json!({})).await;
        assert_eq!(
            (res.status, res.code()),
            (StatusCode::CONFLICT, "already_decided")
        );

        w.app.clock.advance(5_000);
        let res = w.act(&w.bea, &id, "reject", json!({})).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let rejected = res.body["suggestion"].clone();
        assert_eq!(rejected["state"], "rejected");
        assert_eq!(rejected["decided_by"], w.bea_id);
        assert_eq!(rejected["decided_at"], START + 5_000);
        assert_eq!(w.list().await, vec![rejected]);
        assert_eq!(
            w.app.tool_ok(&w.token, "list_suggestions", json!({})).await,
            json!([]),
            "the AI is shown only pending ones"
        );
        for (action, body) in [
            ("reject", json!({})),
            (
                "accept",
                json!({ "ops": w.source_ops(&new_id(), &new_id(), "10.1/x") }),
            ),
        ] {
            let res = w.act(&w.admin, &id, action, body).await;
            assert_eq!(
                (res.status, res.code()),
                (StatusCode::CONFLICT, "already_decided")
            );
        }

        // Undo, by anyone.
        let res = w.act(&w.admin, &id, "reopen", json!({})).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let reopened = res.body["suggestion"].clone();
        assert_eq!(reopened["state"], "pending");
        assert!(reopened.get("decided_by").is_none());
        assert!(reopened.get("decided_at").is_none());
        assert_eq!(w.list().await, vec![reopened]);
        assert_eq!(
            w.app.workspace_bytes(),
            stored,
            "none of this touches the Workspace"
        );

        // And then it can be accepted.
        let res = w
            .act(
                &w.bea,
                &id,
                "accept",
                json!({ "ops": w.source_ops(&new_id(), &new_id(), "10.1/x") }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    }
}

// ---------------------------------------------------------------- who may

#[tokio::test]
async fn guests_and_strangers_are_refused_on_every_suggestions_route() {
    let w = world().await;
    let id = w.suggest_source("10.1/x").await;
    let stored = w.app.workspace_bytes();
    let ops = json!({ "ops": w.source_ops(&new_id(), &new_id(), "10.1/x") });
    for (who, status, code) in [
        (Some(w.guest.as_str()), StatusCode::FORBIDDEN, "forbidden"),
        (None, StatusCode::UNAUTHORIZED, "not_signed_in"),
    ] {
        // Also for Branches and Suggestions that do not exist: nothing is revealed.
        for branch in [w.main.clone(), new_id()] {
            let res = w
                .app
                .get(&format!("/api/suggestions?branch={branch}"), who)
                .await;
            assert_eq!((res.status, res.code()), (status, code));
            assert!(res.body.get("suggestions").is_none());
        }
        let res = w.app.get("/api/suggestions", who).await;
        assert_eq!((res.status, res.code()), (status, code));
        for target in [id.clone(), new_id()] {
            for action in ["accept", "reject", "reopen"] {
                let res = w
                    .app
                    .post(
                        &format!("/api/suggestions/{target}/{action}"),
                        who,
                        ops.clone(),
                    )
                    .await;
                assert_eq!((res.status, res.code()), (status, code), "{action}");
            }
        }
    }
    assert_eq!(w.state_of(&id).await, "pending");
    assert_eq!(w.app.workspace_bytes(), stored);
    // There is no route that creates one.
    for path in [
        "/api/suggestions".to_string(),
        format!("/api/suggestions?branch={}", w.main),
    ] {
        let res = w
            .app
            .post(
                &path,
                Some(&w.admin),
                json!({ "kind": "source", "card": w.a, "reason": "r" }),
            )
            .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(w.list().await.len(), 1);
    // A Guest's Board reads show nothing of Suggestions either.
    let board = w
        .app
        .get(&format!("/api/branches/{}/board", w.main), Some(&w.guest))
        .await;
    assert!(!board.text.contains("10.1/x"));
}

// ---------------------------------------------------------------- listing

#[tokio::test]
async fn the_list_is_per_branch_newest_first_and_keeps_decided_ones_for_a_week() {
    for store in stores() {
        let w = world_on(store).await;
        let res = w.app.get("/api/suggestions", Some(&w.admin)).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST);
        for unknown in [new_id(), "nope".to_string()] {
            let res = w
                .app
                .get(
                    &format!("/api/suggestions?branch={unknown}"),
                    Some(&w.admin),
                )
                .await;
            assert_eq!(res.status, StatusCode::NOT_FOUND);
        }
        assert!(w.list().await.is_empty());

        let old = w.suggest_source("10.1/old").await;
        w.app.clock.advance(1_000);
        let rejected = w.suggest_source("10.1/rejected").await;
        w.app.clock.advance(1_000);
        let accepted = w.suggest_connection().await;
        w.app.clock.advance(1_000);
        let ids = |list: &[Value]| -> Vec<String> {
            list.iter()
                .map(|s| s["id"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(
            ids(&w.list().await),
            [accepted.clone(), rejected.clone(), old.clone()]
        );
        // Bea sees the same list.
        let beas = w
            .app
            .get(&format!("/api/suggestions?branch={}", w.main), Some(&w.bea))
            .await;
        assert_eq!(beas.body["suggestions"], json!(w.list().await));

        // Decided at START + 3 s.
        w.act(&w.admin, &rejected, "reject", json!({})).await;
        let res = w
            .act(
                &w.admin,
                &accepted,
                "accept",
                json!({ "ops": w.connection_ops(&new_id()) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        // Deciding does not reorder.
        assert_eq!(
            ids(&w.list().await),
            [accepted.clone(), rejected.clone(), old.clone()]
        );

        // Just inside the week they are still listed; at the week they are gone, and the
        // pending one stays however old it is.
        w.app.clock.advance(WEEK - 1);
        assert_eq!(w.list().await.len(), 3);
        w.app.clock.advance(1);
        assert_eq!(ids(&w.list().await), std::slice::from_ref(&old));
        w.app.clock.advance(2 * WEEK);
        assert_eq!(ids(&w.list().await), std::slice::from_ref(&old));
        // Out of the list is not out of existence: it is still decided.
        let res = w.act(&w.admin, &accepted, "reject", json!({})).await;
        assert_eq!(res.code(), "already_decided");
        // A rejected one reopened after the window is pending, so listed again.
        let res = w.act(&w.admin, &rejected, "reopen", json!({})).await;
        assert_eq!(res.status, StatusCode::OK);
        assert_eq!(ids(&w.list().await), [rejected.clone(), old.clone()]);
    }
}

#[tokio::test]
async fn removing_a_member_keeps_the_suggestions_their_ai_made() {
    for store in stores() {
        let w = world_on(store).await;
        let beas = w.app.access_token(&w.bea, "bea").await;
        let made = w
            .app
            .tool_ok(
                &beas,
                "suggest_source",
                json!({ "card": w.a, "doi": "10.1/bea", "reason": "Bea's AI says so." }),
            )
            .await;
        let res = w
            .app
            .delete(&format!("/api/members/{}", w.bea_id), Some(&w.admin))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let list = w.list().await;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], made["id"]);
        assert_eq!(list[0]["created_by"], w.bea_id);
        assert_eq!(list[0]["state"], "pending");
        // It can still be accepted.
        let id = made["id"].as_str().unwrap();
        let res = w
            .act(
                &w.admin,
                id,
                "accept",
                json!({ "ops": w.source_ops(&new_id(), &new_id(), "10.1/bea") }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    }
}

// ---------------------------------------------------------------- storage

#[tokio::test]
async fn tokens_and_suggestions_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("infall.db");
    let (token, a, main, pending, accepted, rejected, list, tokens) = {
        let w = world_on(Arc::new(SqliteStore::open(&path).unwrap())).await;
        let pending = w.suggest_source("10.1/pending").await;
        let rejected = w.suggest_source("10.1/rejected").await;
        let accepted = w.suggest_connection().await;
        w.act(&w.bea, &rejected, "reject", json!({})).await;
        let res = w
            .act(
                &w.bea,
                &accepted,
                "accept",
                json!({ "ops": w.connection_ops(&new_id()) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let list = w.list().await;
        let tokens = w.app.get("/api/tokens", Some(&w.admin)).await.body;
        (
            w.token.clone(),
            w.a.clone(),
            w.main.clone(),
            pending,
            accepted,
            rejected,
            list,
            tokens,
        )
    };

    let app = TestApp::with_store(Arc::new(SqliteStore::open(&path).unwrap()));
    let admin = app.login("admin@example.org", PASSWORD).await.cookie();
    assert_eq!(app.get("/api/tokens", Some(&admin)).await.body, tokens);
    let after = app
        .get(&format!("/api/suggestions?branch={main}"), Some(&admin))
        .await;
    assert_eq!(after.body["suggestions"], json!(list));
    let state = |id: &str| {
        list.iter().find(|s| s["id"] == id).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        (state(&pending), state(&accepted), state(&rejected)),
        ("pending".into(), "accepted".into(), "rejected".into())
    );
    // The old token still works, sees the accepted Connection and the pending Suggestion.
    let card = app.tool_ok(&token, "get_card", json!({ "card": a })).await;
    assert_eq!(card["connections"].as_array().unwrap().len(), 1);
    let waiting = app.tool_ok(&token, "list_suggestions", json!({})).await;
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    assert_eq!(waiting[0]["id"], pending);
    // The duplicate rule still knows the pending one.
    let again = app
        .tool_ok(
            &token,
            "suggest_source",
            json!({ "card": a, "doi": "10.1/pending", "reason": "Again." }),
        )
        .await;
    assert_eq!(again["id"], pending);
    let res = app
        .post(
            &format!("/api/suggestions/{rejected}/reopen"),
            Some(&admin),
            json!({}),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
}

/// The schema a database file had after M4 (`user_version` 2).
const M4_SCHEMA: &str = "
CREATE TABLE members (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    role TEXT NOT NULL,
    color TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    access_until INTEGER,
    created_at INTEGER NOT NULL
);
CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES members(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX sessions_member ON sessions(member_id);
CREATE TABLE invites (
    id TEXT PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE,
    email TEXT NOT NULL,
    role TEXT NOT NULL,
    access_until INTEGER,
    expires_at INTEGER NOT NULL,
    created_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    used_at INTEGER
);
CREATE TABLE workspace (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    json TEXT NOT NULL
);
CREATE TABLE todos (
    id TEXT PRIMARY KEY,
    owner TEXT NOT NULL REFERENCES members(id) ON DELETE CASCADE,
    text TEXT NOT NULL,
    done INTEGER NOT NULL,
    done_at INTEGER,
    created_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    card_id TEXT,
    card_title TEXT,
    card_branch TEXT
);
CREATE INDEX todos_owner ON todos(owner);
PRAGMA user_version = 2;
";

#[tokio::test]
async fn a_database_file_from_before_m5_upgrades_in_place_and_keeps_its_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("infall.db");

    // An M4 file with an account, a To-do and a Board holding one Card.
    let scratch = MemoryStore::new();
    let ada =
        infall_server::create_admin(&scratch, "admin@example.org", "Ada Admin", PASSWORD, START)
            .unwrap();
    let (mut ws, main) = infall_core::Workspace::new();
    let card = new_id();
    let ops: Vec<infall_core::Op> =
        serde_json::from_value(json!([create_card(&card, "From M4")])).unwrap();
    ws.record_all(main, ada.id, START, ops).unwrap();
    let todo_id = new_id();
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(M4_SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO members (id, email, name, role, color, password_hash, access_until, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                ada.id.0.to_string(),
                ada.email,
                ada.name,
                ada.role.as_str(),
                ada.color,
                ada.password_hash,
                ada.access_until,
                ada.created_at
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO workspace (id, json) VALUES (1, ?1)",
            rusqlite::params![serde_json::to_string(&ws).unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO todos (id, owner, text, done, created_by, created_at)
             VALUES (?1, ?2, 'Kept from M4', 0, ?2, ?3)",
            rusqlite::params![todo_id, ada.id.0.to_string(), START],
        )
        .unwrap();
        let new_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('access_tokens', 'suggestions')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(new_tables, 0);
    }
    let version = |path: &std::path::Path| -> i64 {
        rusqlite::Connection::open(path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(version(&path), 2);

    let (token, suggestion) = {
        let app = TestApp::with_store(Arc::new(SqliteStore::open(&path).unwrap()));
        let res = app.login("admin@example.org", PASSWORD).await;
        assert_eq!(res.status, StatusCode::OK, "the account is still there");
        let cookie = res.cookie();
        assert_eq!(app.main_branch(&cookie).await, main.0.to_string());
        let board = app
            .get(&format!("/api/branches/{}/board", main.0), Some(&cookie))
            .await;
        assert_eq!(board.body["seq"], 1);
        assert_eq!(
            board.body["entities"][&card]["fields"]["title"],
            json!({ "Text": "From M4" })
        );
        let todos = app.get("/api/todos", Some(&cookie)).await;
        assert_eq!(todos.body["todos"][0]["id"], todo_id);
        assert_eq!(todos.body["todos"][0]["text"], "Kept from M4");

        // The new tables are there and work.
        assert_eq!(
            app.get("/api/tokens", Some(&cookie)).await.body,
            json!({ "tokens": [] })
        );
        let list = app
            .get(
                &format!("/api/suggestions?branch={}", main.0),
                Some(&cookie),
            )
            .await;
        assert_eq!(list.body, json!({ "suggestions": [] }));
        let token = app.access_token(&cookie, "after the upgrade").await;
        let cards = app.tool_ok(&token, "list_cards", json!({})).await;
        assert_eq!(cards["cards"][0]["title"], "From M4");
        let made = app
            .tool_ok(
                &token,
                "suggest_source",
                json!({ "card": card, "doi": "10.1/m5", "reason": "After the upgrade." }),
            )
            .await;
        (token, made["id"].as_str().unwrap().to_string())
    };
    assert_eq!(version(&path), SCHEMA_VERSION);

    // Opening the upgraded file again changes nothing.
    let app = TestApp::with_store(Arc::new(SqliteStore::open(&path).unwrap()));
    let cookie = app.login("admin@example.org", PASSWORD).await.cookie();
    let list = app
        .get(
            &format!("/api/suggestions?branch={}", main.0),
            Some(&cookie),
        )
        .await;
    assert_eq!(list.body["suggestions"][0]["id"], suggestion);
    assert_eq!(
        app.rpc(&token, "ping", json!({})).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/api/todos", Some(&cookie)).await.body["todos"][0]["id"],
        todo_id
    );
    assert_eq!(version(&path), SCHEMA_VERSION);
}

#[tokio::test]
async fn accepting_is_one_transaction_with_the_workspace() {
    // The store marks the Suggestion and writes the snapshot together, or does neither.
    for store in stores() {
        let w = world_on(store).await;
        let id = w.suggest_source("10.1/x").await;
        let uuid: uuid::Uuid = id.parse().unwrap();
        let by = infall_core::MemberId(w.bea_id.parse().unwrap());
        let before = w.app.workspace_bytes();
        let mut next = w.app.store.load_workspace().unwrap().unwrap();
        let ops: Vec<infall_core::Op> =
            serde_json::from_value(json!([create_card(&new_id(), "Extra")])).unwrap();
        let main = infall_core::BranchId(w.main.parse().unwrap());
        next.record_all(main, by, START, ops).unwrap();

        // Not pending (here: unknown, then rejected): nothing is written.
        assert!(
            !w.app
                .store
                .save_workspace_accepting(&next, uuid::Uuid::new_v4(), by, START)
                .unwrap()
        );
        assert_eq!(w.app.workspace_bytes(), before);
        w.act(&w.admin, &id, "reject", json!({})).await;
        assert!(
            !w.app
                .store
                .save_workspace_accepting(&next, uuid, by, START)
                .unwrap()
        );
        assert_eq!(w.app.workspace_bytes(), before);
        assert_eq!(w.state_of(&id).await, "rejected");
        // Pending: both.
        w.act(&w.admin, &id, "reopen", json!({})).await;
        assert!(
            w.app
                .store
                .save_workspace_accepting(&next, uuid, by, START + 9)
                .unwrap()
        );
        assert_ne!(w.app.workspace_bytes(), before);
        let stored = w.app.store.suggestion(uuid).unwrap().unwrap();
        assert_eq!(stored.decided_by, Some(by));
        assert_eq!(stored.decided_at, Some(START + 9));
    }
}
// ---------------------------------------------------------------- new Cards and Page text

/// A Frame, and a text Block on Card A, on top of `world`: (frame, block).
async fn page_and_frame(w: &World) -> (String, String) {
    let (frame, block) = (new_id(), new_id());
    w.app
        .ops(
            &w.admin,
            &w.main,
            json!([
                create(&frame, "Frame", json!({
                    "title": { "Text": "Theory" }, "x": { "Float": 0.0 }, "y": { "Float": 0.0 },
                    "w": { "Float": 600.0 }, "h": { "Float": 400.0 }
                })),
                create(&block, "Block", json!({
                    "card": { "Ref": w.a }, "type": { "Text": "text" }, "order": { "Text": "m" },
                    "text": { "Text": "What a Member wrote." }
                })),
            ]),
        )
        .await;
    (frame, block)
}

impl World {
    async fn suggest(&self, tool: &str, arguments: Value) -> String {
        self.app.tool_ok(&self.token, tool, arguments).await["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// The ops the UI builds for a Card Suggestion related to Card A.
    fn card_ops(&self, card: &str, block: &str, connection: &str) -> Value {
        json!([
            create(
                card,
                "Card",
                json!({
                    "title": { "Text": "Parisi solution" }, "status": { "Text": "idea" },
                    "x": { "Float": 300.0 }, "y": { "Float": 0.0 }
                })
            ),
            create(
                block,
                "Block",
                json!({
                    "card": { "Ref": card }, "type": { "Text": "text" }, "order": { "Text": "a" },
                    "text": { "Text": "RSB." }, "ai_model": { "Text": "unknown" },
                    "ai_pinned_by": { "Text": self.bea_id }, "ai_pinned_at": { "Float": 1.0 }
                })
            ),
            create(
                connection,
                "Connection",
                json!({
                    "from": { "Ref": self.a }, "to": { "Ref": card }, "kind": { "Text": "related" }
                })
            ),
        ])
    }

    fn add_block_ops(&self, block: &str) -> Value {
        json!([create(
            block,
            "Block",
            json!({
                "card": { "Ref": self.a }, "type": { "Text": "text" }, "order": { "Text": "n" },
                "text": { "Text": "Added." }, "ai_model": { "Text": "unknown" },
                "ai_pinned_by": { "Text": self.bea_id }, "ai_pinned_at": { "Float": 1.0 }
            })
        )])
    }

    fn replace_ops(&self, block: &str) -> Value {
        json!([{ "Set": { "entity": block, "field": "text", "value": { "Text": "Rewritten." } } }])
    }
}

#[tokio::test]
async fn accepting_a_card_creates_the_card_its_page_and_its_connection() {
    for store in stores() {
        let w = world_on(store).await;
        let (frame, _) = page_and_frame(&w).await;
        let id = w
            .suggest(
                "suggest_card",
                json!({ "title": "Parisi solution", "frame": "Theory", "text": "RSB.",
                        "related_to": w.a, "reason": "A leads to it." }),
            )
            .await;
        // A Frame that has gone does not make it stale.
        w.app
            .ops(&w.admin, &w.main, json!([delete_op(&frame)]))
            .await;
        let (card, block, connection) = (new_id(), new_id(), new_id());
        let res = w
            .act(
                &w.bea,
                &id,
                "accept",
                json!({ "ops": w.card_ops(&card, &block, &connection) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(res.body["changes"].as_array().unwrap().len(), 3);
        assert_eq!(res.body["suggestion"]["state"], "accepted");
        assert_eq!(res.body["suggestion"]["decided_by"], w.bea_id);
        assert_eq!(res.body["suggestion"]["new_card"]["frame"], frame);
        let got = w
            .app
            .tool_ok(&w.token, "get_card", json!({ "card": card }))
            .await;
        assert_eq!(got["title"], "Parisi solution");
        assert_eq!(
            got["blocks"],
            json!([{ "id": block, "type": "text", "text": "RSB.", "ai": true }])
        );
        assert_eq!(got["connections"][0]["other"]["id"], w.a);
    }
}

#[tokio::test]
async fn accepting_a_block_adds_one_or_sets_the_text_of_one() {
    for store in stores() {
        let w = world_on(store).await;
        let (_, block) = page_and_frame(&w).await;
        let add = w
            .suggest(
                "suggest_block",
                json!({ "card": w.a, "text": "Added.", "after": block, "reason": "More." }),
            )
            .await;
        let replace = w
            .suggest(
                "suggest_block",
                json!({ "card": w.a, "text": "Rewritten.", "replace": block, "reason": "Clearer." }),
            )
            .await;
        let added = new_id();
        let res = w
            .act(
                &w.bea,
                &add,
                "accept",
                json!({ "ops": w.add_block_ops(&added) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let res = w
            .act(
                &w.bea,
                &replace,
                "accept",
                json!({ "ops": w.replace_ops(&block) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        assert_eq!(
            res.body["suggestion"]["block"]["base"],
            "What a Member wrote."
        );
        let got = w
            .app
            .tool_ok(&w.token, "get_card", json!({ "card": w.a }))
            .await;
        assert_eq!(
            got["blocks"],
            json!([
                { "id": block, "type": "text", "text": "Rewritten.", "ai": false },
                { "id": added, "type": "text", "text": "Added.", "ai": true },
            ])
        );
    }
}

#[tokio::test]
async fn a_card_or_block_suggestion_is_stale_when_what_it_builds_on_has_changed() {
    for store in stores() {
        let w = world_on(store).await;
        let (_, block) = page_and_frame(&w).await;
        let stale = |res: &Res| {
            assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
            assert_eq!(res.code(), "stale");
            // True whatever changed: a Card, a Block's text, its type or its place.
            assert_eq!(
                res.body["error"]["message"],
                "The Board changed after this was suggested, so it can no longer be accepted as it is."
            );
        };

        // card: the Card it is related to is deleted.
        let card = w
            .suggest(
                "suggest_card",
                json!({ "title": "Next to B", "related_to": w.b, "reason": "r" }),
            )
            .await;
        // block: its Card is deleted (Card B gets a Page of its own first).
        let on_b = w
            .suggest(
                "suggest_block",
                json!({ "card": w.b, "text": "On B.", "reason": "r" }),
            )
            .await;
        w.app.ops(&w.admin, &w.main, json!([delete_op(&w.b)])).await;
        let stored = w.app.workspace_bytes();
        let ops = json!({ "ops": [create_card(&new_id(), "Next to B")] });
        stale(&w.act(&w.bea, &card, "accept", ops.clone()).await);
        stale(&w.act(&w.bea, &on_b, "accept", ops.clone()).await);
        assert_eq!(w.app.workspace_bytes(), stored, "nothing was applied");
        for id in [&card, &on_b] {
            assert_eq!(w.state_of(id).await, "pending");
        }

        // replace: the target's text changed, it became another type, it moved to
        // another Card, or it was deleted. Each is undone before the next.
        let rewrite = w
            .suggest(
                "suggest_block",
                json!({ "card": w.a, "text": "Rewritten.", "replace": block, "reason": "r" }),
            )
            .await;
        let spare = new_id();
        w.app
            .ops(&w.admin, &w.main, json!([create_card(&spare, "Card C")]))
            .await;
        let set = |field: &str, value: Value| json!([{ "Set": { "entity": block, "field": field, "value": value } }]);
        for (change, undo) in [
            (
                set("text", json!({ "Text": "Changed by a Member." })),
                set("text", json!({ "Text": "What a Member wrote." })),
            ),
            (
                set("type", json!({ "Text": "visual" })),
                set("type", json!({ "Text": "text" })),
            ),
            (
                set("card", json!({ "Ref": spare })),
                set("card", json!({ "Ref": w.a })),
            ),
            (
                json!([delete_op(&block)]),
                json!([{ "Undelete": { "entity": block } }]),
            ),
        ] {
            w.app.ops(&w.admin, &w.main, change.clone()).await;
            let stored = w.app.workspace_bytes();
            stale(
                &w.act(
                    &w.bea,
                    &rewrite,
                    "accept",
                    json!({ "ops": w.replace_ops(&block) }),
                )
                .await,
            );
            assert_eq!(w.app.workspace_bytes(), stored, "{change}");
            assert_eq!(w.state_of(&rewrite).await, "pending");
            w.app.ops(&w.admin, &w.main, undo).await;
        }
        // With everything as it was, it is accepted.
        let res = w
            .act(
                &w.bea,
                &rewrite,
                "accept",
                json!({ "ops": w.replace_ops(&block) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);

        // add: the Block it was to follow has gone; it is not stale.
        let after = new_id();
        w.app
            .ops(
                &w.admin,
                &w.main,
                json!([create(&after, "Block", json!({
                    "card": { "Ref": w.a }, "type": { "Text": "text" }, "order": { "Text": "z" },
                    "text": { "Text": "Soon gone." }
                }))]),
            )
            .await;
        let add = w
            .suggest(
                "suggest_block",
                json!({ "card": w.a, "text": "Added.", "after": after, "reason": "r" }),
            )
            .await;
        w.app
            .ops(&w.admin, &w.main, json!([delete_op(&after)]))
            .await;
        let res = w
            .act(
                &w.bea,
                &add,
                "accept",
                json!({ "ops": w.add_block_ops(&new_id()) }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    }
}

#[tokio::test]
async fn guests_cannot_see_or_decide_card_and_block_suggestions() {
    let w = world().await;
    let (_, block) = page_and_frame(&w).await;
    let card = w
        .suggest(
            "suggest_card",
            json!({ "title": "Hidden idea", "reason": "r" }),
        )
        .await;
    let rewrite = w
        .suggest(
            "suggest_block",
            json!({ "card": w.a, "text": "Hidden text.", "replace": block, "reason": "r" }),
        )
        .await;
    let stored = w.app.workspace_bytes();
    for (id, ops) in [
        (&card, w.card_ops(&new_id(), &new_id(), &new_id())),
        (&rewrite, w.replace_ops(&block)),
    ] {
        for action in ["accept", "reject", "reopen"] {
            let res = w
                .act(&w.guest, id, action, json!({ "ops": ops.clone() }))
                .await;
            assert_eq!(
                (res.status, res.code()),
                (StatusCode::FORBIDDEN, "forbidden")
            );
        }
        assert_eq!(w.state_of(id).await, "pending");
    }
    let res = w
        .app
        .get(
            &format!("/api/suggestions?branch={}", w.main),
            Some(&w.guest),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert!(!res.text.contains("Hidden"));
    assert_eq!(w.app.workspace_bytes(), stored);
}

#[tokio::test]
async fn card_and_block_suggestions_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("infall.db");
    let (token, a, main, list) = {
        let w = world_on(Arc::new(SqliteStore::open(&path).unwrap())).await;
        let (frame, block) = page_and_frame(&w).await;
        w.suggest(
            "suggest_card",
            json!({ "title": "Kept", "summary": "S", "status": "reading", "frame": "Theory",
                    "text": "Line one\nLine two", "related_to": w.a, "reason": "r", "model": "m" }),
        )
        .await;
        w.app.clock.advance(1_000);
        w.suggest(
            "suggest_block",
            json!({ "card": w.a, "text": "Kept text.", "replace": block, "reason": "r" }),
        )
        .await;
        w.app.clock.advance(1_000);
        w.suggest(
            "suggest_block",
            json!({ "card": w.a, "text": "After.", "after": block, "reason": "r" }),
        )
        .await;
        let list = w.list().await;
        assert_eq!(list.len(), 3);
        assert_eq!(list[2]["new_card"]["frame"], frame);
        (w.token.clone(), w.a.clone(), w.main.clone(), list)
    };
    let app = TestApp::with_store(Arc::new(SqliteStore::open(&path).unwrap()));
    let admin = app.login("admin@example.org", PASSWORD).await.cookie();
    let after = app
        .get(&format!("/api/suggestions?branch={main}"), Some(&admin))
        .await;
    assert_eq!(after.body["suggestions"], json!(list));
    // The duplicate rules still know them.
    let again = app
        .tool_ok(
            &token,
            "suggest_card",
            json!({ "title": "kept", "reason": "Again." }),
        )
        .await;
    assert_eq!(again["id"], list[2]["id"]);
    let again = app
        .tool_ok(
            &token,
            "suggest_block",
            json!({ "card": a, "text": "After.", "after": list[0]["block"]["target"],
                    "reason": "Again." }),
        )
        .await;
    assert_eq!(again["id"], list[0]["id"]);
}

// ---------------------------------------------------------------- groups (contract §23)

impl World {
    /// Stores a pending group Suggestion as the tool layer would: Cards `p` and `q` in a new
    /// Frame, `p → q`, and `q` related to Card A. Made by the Member `by`, held for them
    /// when `held`.
    fn store_group(&self, by: &str, held: bool) -> String {
        use infall_server::store::{
            GroupCard, GroupConnection, GroupEnd, SuggestedGroup, SuggestedVisual, SuggestionKind,
            SuggestionRecord, SuggestionState,
        };
        let uuid = |s: &str| uuid::Uuid::parse_str(s).unwrap();
        let record = SuggestionRecord {
            id: uuid::Uuid::new_v4(),
            branch: infall_core::BranchId(uuid(&self.main)),
            kind: SuggestionKind::Group,
            card: None,
            source: None,
            connection: None,
            new_card: None,
            block: None,
            group: Some(SuggestedGroup {
                frame: None,
                new_frame: Some("Decoherence".into()),
                cards: vec![
                    GroupCard {
                        key: "p".into(),
                        title: "Pointer states".into(),
                        summary: Some("What survives.".into()),
                        status: Some("reading".into()),
                        text: Some("Einselection picks them.".into()),
                        visuals: vec![SuggestedVisual {
                            title: Some("Bloch sphere".into()),
                            source: "<canvas></canvas>".into(),
                        }],
                    },
                    GroupCard {
                        key: "q".into(),
                        title: "Quantum Darwinism".into(),
                        summary: None,
                        status: None,
                        text: Some("Records spread.".into()),
                        visuals: vec![],
                    },
                ],
                connections: vec![
                    GroupConnection {
                        from: GroupEnd::Key("p".into()),
                        to: GroupEnd::Key("q".into()),
                        kind: "directed".into(),
                        label: Some("leads to".into()),
                    },
                    GroupConnection {
                        from: GroupEnd::Key("q".into()),
                        to: GroupEnd::Card(uuid(&self.a)),
                        kind: "related".into(),
                        label: None,
                    },
                ],
            }),
            reason: "A cluster.".into(),
            created_by: infall_core::MemberId(uuid(by)),
            model: None,
            created_at: START,
            state: SuggestionState::Pending,
            decided_by: None,
            decided_at: None,
            held,
        };
        self.app.store.insert_suggestion(&record).unwrap();
        record.id.to_string()
    }

    async fn get_one(&self, cookie: &str, id: &str) -> Res {
        self.app
            .get(&format!("/api/suggestions/{id}"), Some(cookie))
            .await
    }

    /// The ops that accept Card `p` of `store_group`, with its text Block.
    fn group_card_ops(&self, card: &str) -> Vec<Value> {
        vec![
            create(
                card,
                "Card",
                json!({ "title": { "Text": "Pointer states" }, "x": { "Float": 0.0 },
                        "y": { "Float": 0.0 } }),
            ),
            create(
                &new_id(),
                "Block",
                json!({ "card": { "Ref": card }, "type": { "Text": "text" },
                        "order": { "Text": "a" }, "text": { "Text": "Einselection picks them." } }),
            ),
        ]
    }
}

#[tokio::test]
async fn a_group_is_listed_as_an_outline_and_read_in_full_by_id() {
    for store in stores() {
        let w = world_on(store).await;
        let id = w.store_group(&w.admin_id, false);

        let listed = w.list().await;
        let item = listed.iter().find(|s| s["id"] == id).expect("listed");
        assert_eq!(item["kind"], "group");
        assert!(item.get("group").is_none(), "{item}");
        assert_eq!(
            item["group_outline"],
            json!({
                "new_frame": "Decoherence",
                "cards": [
                    { "key": "p", "title": "Pointer states", "status": "reading" },
                    { "key": "q", "title": "Quantum Darwinism" },
                ],
                "connections": [
                    { "from": "p", "to": "q", "kind": "directed", "label": "leads to" },
                    { "from": "q", "to": w.a, "kind": "related" },
                ],
            })
        );
        assert!(!item.to_string().contains("Einselection"));
        assert!(!item.to_string().contains("canvas"));

        let res = w.get_one(&w.bea, &id).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let full = &res.body["suggestion"];
        assert_eq!(full["id"], id);
        assert!(full.get("group_outline").is_none());
        assert_eq!(
            full["group"]["cards"][0]["text"],
            "Einselection picks them."
        );
        assert_eq!(full["group"]["cards"][0]["summary"], "What survives.");
        assert_eq!(
            full["group"]["cards"][0]["visuals"],
            json!([{ "title": "Bloch sphere", "source": "<canvas></canvas>" }])
        );
        assert_eq!(full["group"]["connections"][0]["from"], "p");
        assert_eq!(full["group"]["connections"][1]["to"], w.a);

        // Other kinds come in full, by id as in the list.
        let source = w.suggest_source("10.1/x").await;
        let res = w.get_one(&w.admin, &source).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let listed = w.list().await;
        let item = listed.iter().find(|s| s["id"] == source).unwrap();
        assert_eq!(&res.body["suggestion"], item);

        for unknown in [new_id(), "nope".to_string()] {
            let res = w.get_one(&w.admin, &unknown).await;
            assert_eq!(res.status, StatusCode::NOT_FOUND, "{unknown}");
        }
        for (who, status) in [
            (Some(w.guest.as_str()), StatusCode::FORBIDDEN),
            (None, StatusCode::UNAUTHORIZED),
        ] {
            let res = w.app.get(&format!("/api/suggestions/{id}"), who).await;
            assert_eq!(res.status, status);
            assert!(!res.text.contains("Pointer"));
        }
    }
}

#[tokio::test]
async fn a_group_accept_takes_up_to_200_ops() {
    let w = world().await;
    let id = w.store_group(&w.admin_id, false);
    let stored = w.app.workspace_bytes();

    let too_many: Vec<Value> = (0..201)
        .map(|i| create_card(&new_id(), &format!("c{i}")))
        .collect();
    let res = w
        .act(&w.bea, &id, "accept", json!({ "ops": too_many }))
        .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.text);
    assert_eq!(res.code(), "bad_request");
    assert_eq!(w.app.workspace_bytes(), stored);
    assert_eq!(w.state_of(&id).await, "pending");

    // 150 ops in a body over the usual 1 MiB: twenty Blocks of 60 000 characters.
    let mut ops: Vec<Value> = (0..130)
        .map(|i| create_card(&new_id(), &format!("c{i}")))
        .collect();
    ops.extend((0..20).map(|i| {
        create(
            &new_id(),
            "Block",
            json!({ "card": { "Ref": w.a }, "type": { "Text": "text" },
                    "order": { "Text": format!("b{i:02}") }, "text": { "Text": "x".repeat(60_000) } }),
        )
    }));
    let body = json!({ "ops": ops });
    assert!(body.to_string().len() > 1024 * 1024);
    let res = w.act(&w.bea, &id, "accept", body).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.body["changes"].as_array().unwrap().len(), 150);
    assert_eq!(res.body["suggestion"]["state"], "accepted");

    // Other kinds still take at most 20.
    let card = w
        .suggest("suggest_card", json!({ "title": "Lone", "reason": "r" }))
        .await;
    let many: Vec<Value> = (0..21)
        .map(|i| create_card(&new_id(), &format!("d{i}")))
        .collect();
    let res = w.act(&w.bea, &card, "accept", json!({ "ops": many })).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.text);
    assert_eq!(w.state_of(&card).await, "pending");
}

#[tokio::test]
async fn a_group_accept_referring_to_a_removed_card_is_stale() {
    for store in stores() {
        let w = world_on(store).await;
        let id = w.store_group(&w.admin_id, false);
        // Card A, which `q` is to be related to, is removed after the proposal.
        w.app.ops(&w.admin, &w.main, json!([delete_op(&w.a)])).await;
        let stored = w.app.workspace_bytes();
        let seq = w.board().await["seq"].clone();

        let q = new_id();
        let connection = create(
            &new_id(),
            "Connection",
            json!({ "from": { "Ref": q }, "to": { "Ref": w.a }, "kind": { "Text": "related" } }),
        );
        let set_on_gone =
            json!({ "Set": { "entity": w.a, "field": "title", "value": { "Text": "Back" } } });
        for last in [connection, set_on_gone] {
            let mut ops = w.group_card_ops(&new_id());
            ops.push(create_card(&q, "Quantum Darwinism"));
            ops.push(last);
            let res = w.act(&w.bea, &id, "accept", json!({ "ops": ops })).await;
            assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
            assert_eq!(res.code(), "stale");
        }
        assert_eq!(w.app.workspace_bytes(), stored, "nothing was applied");
        assert_eq!(w.board().await["seq"], seq);
        assert_eq!(w.state_of(&id).await, "pending");

        // Leaving that Connection out, the rest is accepted.
        let mut ops = w.group_card_ops(&new_id());
        ops.push(create_card(&q, "Quantum Darwinism"));
        let res = w.act(&w.bea, &id, "accept", json!({ "ops": ops })).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    }
}

#[tokio::test]
async fn a_group_accept_may_leave_parts_out() {
    let w = world().await;
    let id = w.store_group(&w.admin_id, false);
    // Only Card `p`: `q` and both Connections are left out.
    let res = w
        .act(
            &w.bea,
            &id,
            "accept",
            json!({ "ops": w.group_card_ops(&new_id()) }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.body["changes"].as_array().unwrap().len(), 2);
    let suggestion = &res.body["suggestion"];
    assert_eq!(suggestion["state"], "accepted");
    assert_eq!(suggestion["decided_by"], w.bea_id);
    // The answer carries the Suggestion in full, each end a plain string.
    assert_eq!(suggestion["group"]["connections"][1]["from"], "q");
    assert_eq!(suggestion["group"]["connections"][1]["to"], w.a);
    assert_eq!(w.state_of(&id).await, "accepted");
}

#[tokio::test]
async fn a_held_group_is_seen_only_by_its_creator() {
    let w = world().await;
    let id = w.store_group(&w.bea_id, true);

    let res = w
        .app
        .get(&format!("/api/suggestions?branch={}", w.main), Some(&w.bea))
        .await;
    let theirs = res.body["suggestions"].as_array().unwrap();
    assert_eq!(theirs.len(), 1);
    assert_eq!(theirs[0]["id"], id);
    assert_eq!(theirs[0]["held"], true);
    assert_eq!(theirs[0]["group_outline"]["cards"][1]["key"], "q");
    let res = w.get_one(&w.bea, &id).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.body["suggestion"]["held"], true);
    assert_eq!(
        res.body["suggestion"]["group"]["cards"][1]["text"],
        "Records spread."
    );

    // For the Admin it does not exist.
    assert!(w.list().await.is_empty());
    let res = w.get_one(&w.admin, &id).await;
    assert_eq!(
        (res.status, res.code()),
        (StatusCode::NOT_FOUND, "not_found")
    );
    assert!(!res.text.contains("Pointer"));
    let res = w
        .act(
            &w.admin,
            &id,
            "accept",
            json!({ "ops": w.group_card_ops(&new_id()) }),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Its creator accepts it.
    let res = w
        .act(
            &w.bea,
            &id,
            "accept",
            json!({ "ops": w.group_card_ops(&new_id()) }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
}
