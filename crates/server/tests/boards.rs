mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use common::*;
use infall_core::{BranchId, MemberId, Moment, Workspace};
use infall_server::store::{MemoryStore, SqliteStore, Store};
use serde_json::{Value, json};

#[tokio::test]
async fn branches_lists_main_with_its_head() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let res = app.get("/api/branches", Some(&admin)).await;
    assert_eq!(res.status, StatusCode::OK);
    let branches = res.body["branches"].as_array().unwrap();
    assert_eq!(branches.len(), 1);
    assert_eq!(branches[0]["name"], "main");
    assert_eq!(branches[0]["seq"], 0);
    assert!(branches[0].get("parent").is_none());
    assert_eq!(
        app.get("/api/branches", None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn posting_ops_applies_a_batch_authored_by_the_caller() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let me = app.get("/api/me", Some(&admin)).await.body["member"]["id"].clone();
    let main = app.main_branch(&admin).await;
    let (a, b) = (new_id(), new_id());
    let res = app
        .post(
            &format!("/api/branches/{main}/ops"),
            Some(&admin),
            json!({ "ops": [create_card(&a, "A"), create_card(&b, "B"), set_title(&a, "A2")] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.body["seq"], 3);
    let changes = res.body["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 3);
    for c in changes {
        assert_eq!(c["author"], me);
        assert_eq!(c["at"], START);
        assert_eq!(c["origin"], "Edit");
    }
    assert_eq!(changes[2]["op"], set_title(&a, "A2"));

    let board = app
        .get(&format!("/api/branches/{main}/board"), Some(&admin))
        .await;
    assert_eq!(board.status, StatusCode::OK);
    assert_eq!(board.body["branch"], main.as_str());
    assert_eq!(board.body["seq"], 3);
    assert_eq!(
        board.body["entities"][&a],
        json!({ "kind": "Card", "fields": { "title": { "Text": "A2" } }, "deleted": false })
    );
    assert_eq!(
        app.get("/api/branches", Some(&admin)).await.body["branches"][0]["seq"],
        3
    );
}

#[tokio::test]
async fn the_board_includes_deleted_entities() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let a = new_id();
    let res = app
        .post(
            &format!("/api/branches/{main}/ops"),
            Some(&admin),
            json!({ "ops": [create_card(&a, "A"), { "Delete": { "entity": a } }] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let board = app
        .get(&format!("/api/branches/{main}/board"), Some(&admin))
        .await;
    assert_eq!(board.body["entities"][&a]["deleted"], true);
}

#[tokio::test]
async fn the_board_names_the_change_it_ends_with() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let board = async |branch: &str, at: &str| {
        let path = format!("/api/branches/{branch}/board{at}");
        let res = app.get(&path, Some(&admin)).await;
        assert_eq!(res.status, StatusCode::OK, "{path}: {}", res.text);
        assert!(res.body.as_object().unwrap().contains_key("last"), "{path}");
        res.body
    };
    // No Change of its own yet: said, not left out.
    assert_eq!(board(&main, "").await["last"], Value::Null);

    let ops = json!([create_card(&new_id(), "A"), create_card(&new_id(), "B")]);
    let made = app.ops(&admin, &main, ops).await.body["changes"].clone();
    let head = board(&main, "").await;
    assert_eq!(head["seq"], 2);
    assert_eq!(head["last"], made[1]["id"]);
    // At an earlier moment, the Change at that moment.
    assert_eq!(board(&main, "?at=2").await["last"], made[1]["id"]);
    assert_eq!(board(&main, "?at=1").await["last"], made[0]["id"]);
    assert_eq!(board(&main, "?at=0").await["last"], Value::Null);

    // What a Branch has from its parent is not its own.
    let fork = json!({ "name": "side", "from": { "branch": main, "seq": 2 } });
    let res = app.post("/api/branches", Some(&admin), fork).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let side = res.body["branch"]["id"].as_str().unwrap().to_string();
    let forked = board(&side, "").await;
    assert_eq!(forked["entities"].as_object().unwrap().len(), 2);
    assert_eq!(forked["last"], Value::Null);
    let ops = json!([create_card(&new_id(), "C")]);
    let own = app.ops(&admin, &side, ops).await.body["changes"][0]["id"].clone();
    assert_eq!(board(&side, "").await["last"], own);
    assert_eq!(board(&side, "?at=0").await["last"], Value::Null);
    assert_eq!(board(&main, "").await["last"], made[1]["id"]);

    // A Guest has no history, and is not given the id of a Change.
    let guest = app
        .join(&admin, "g@example.org", "guest", Some(START + 1000))
        .await;
    let path = format!("/api/branches/{main}/board");
    let seen = app.get(&path, Some(&guest)).await.body;
    assert_eq!(seen["seq"], 2);
    assert!(seen.get("last").is_none(), "{seen}");
}

#[tokio::test]
async fn the_board_names_the_change_a_restore_or_a_merge_ends_with() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let post = async |path: String, body: Value| {
        let res = app.post(&path, Some(&admin), body).await;
        assert_eq!(res.status, StatusCode::OK, "{path}: {}", res.text);
        res.body
    };
    // The id at the head of `branch`, after checking that `changes` are what it ends with.
    let ends_with = async |branch: &str, changes: &Value| {
        let path = format!("/api/branches/{branch}/board");
        let board = app.get(&path, Some(&admin)).await.body;
        let made = changes.as_array().unwrap();
        assert!(made.len() > 1, "{changes}");
        assert_eq!(board["last"], made.last().unwrap()["id"]);
        let log = format!(
            "/api/branches/{branch}/changes?after={}",
            board["seq"].as_u64().unwrap() - 1
        );
        let log = app.get(&log, Some(&admin)).await.body;
        assert_eq!(board["last"], log["changes"][0]["id"]);
        board["last"].clone()
    };
    let cards = |titles: [&str; 2]| json!(titles.map(|t| create_card(&new_id(), t)));
    app.ops(&admin, &main, cards(["A", "B"])).await;

    let restored = post(
        format!("/api/branches/{main}/restore"),
        json!({ "to_seq": 0 }),
    )
    .await;
    let restored = ends_with(&main, &restored["changes"]).await;

    let fork = json!({ "name": "side", "from": { "branch": main, "seq": 4 } });
    let side = post("/api/branches".to_string(), fork).await["branch"]["id"].clone();
    let side = side.as_str().unwrap();
    app.ops(&admin, side, cards(["C", "D"])).await;
    let plan = format!("/api/merges/plan?source={side}&target={main}");
    let plan = app.get(&plan, Some(&admin)).await.body["plan"].clone();
    let merge = json!({ "plan": plan, "decisions": [] });
    let merged = post("/api/merges".to_string(), merge).await;
    let merged = ends_with(&main, &merged["changes"]).await;
    assert_ne!(merged, restored);
}

#[tokio::test]
async fn a_rejected_op_applies_nothing_and_reports_the_core_error() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let (a, b) = (new_id(), new_id());
    let ops = format!("/api/branches/{main}/ops");
    app.post(&ops, Some(&admin), json!({ "ops": [create_card(&a, "A")] }))
        .await;
    let res = app
        .post(
            &ops,
            Some(&admin),
            json!({ "ops": [create_card(&b, "B"), create_card(&a, "again")] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.code(), "rejected");
    assert_eq!(res.body["error"]["detail"], json!({ "AlreadyExists": a }));
    let board = app
        .get(&format!("/api/branches/{main}/board"), Some(&admin))
        .await;
    assert_eq!(board.body["seq"], 1);
    assert!(board.body["entities"].get(&b).is_none());

    // Schema violations are core refusals too.
    let res = app
        .post(&ops, Some(&admin), json!({ "ops": [{ "Set": { "entity": a, "field": "colour", "value": { "Text": "red" } } }] }))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert!(
        res.body["error"]["detail"]["Schema"].is_object(),
        "{}",
        res.text
    );
}

#[tokio::test]
async fn ops_must_number_between_one_and_two_hundred() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let ops = format!("/api/branches/{main}/ops");
    let res = app.post(&ops, Some(&admin), json!({ "ops": [] })).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(res.code(), "bad_request");
    let many: Vec<Value> = (0..201)
        .map(|i| create_card(&new_id(), &format!("{i}")))
        .collect();
    let res = app.post(&ops, Some(&admin), json!({ "ops": many })).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let many: Vec<Value> = (0..200)
        .map(|i| create_card(&new_id(), &format!("{i}")))
        .collect();
    let res = app.post(&ops, Some(&admin), json!({ "ops": many })).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body["seq"], 200);
    // An op the wire format does not know is a 400, not a 409.
    let res = app
        .post(&ops, Some(&admin), json!({ "ops": [{ "Explode": {} }] }))
        .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn unknown_branches_are_404() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let other = new_id();
    for path in [
        format!("/api/branches/{other}/board"),
        format!("/api/branches/{other}/changes"),
        "/api/branches/not-a-uuid/board".to_string(),
    ] {
        let res = app.get(&path, Some(&admin)).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(res.code(), "not_found");
    }
    let res = app
        .post(
            &format!("/api/branches/{other}/ops"),
            Some(&admin),
            json!({ "ops": [create_card(&new_id(), "A")] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn changes_after_returns_the_tail_and_the_head() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let a = new_id();
    app.post(
        &format!("/api/branches/{main}/ops"),
        Some(&admin),
        json!({ "ops": [create_card(&a, "A"), set_title(&a, "B"), set_title(&a, "C")] }),
    )
    .await;
    let res = app
        .get(
            &format!("/api/branches/{main}/changes?after=1"),
            Some(&admin),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body["seq"], 3);
    let changes = res.body["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["op"], set_title(&a, "B"));
    let all = app
        .get(&format!("/api/branches/{main}/changes"), Some(&admin))
        .await;
    assert_eq!(all.body["changes"].as_array().unwrap().len(), 3);
    let none = app
        .get(
            &format!("/api/branches/{main}/changes?after=3"),
            Some(&admin),
        )
        .await;
    assert_eq!(none.body, json!({ "seq": 3, "changes": [] }));
    let past = app
        .get(
            &format!("/api/branches/{main}/changes?after=4"),
            Some(&admin),
        )
        .await;
    assert_eq!(past.status, StatusCode::BAD_REQUEST);
    let junk = app
        .get(
            &format!("/api/branches/{main}/changes?after=x"),
            Some(&admin),
        )
        .await;
    assert_eq!(junk.status, StatusCode::BAD_REQUEST);
    assert_eq!(junk.code(), "bad_request");
}

/// A store whose Workspace holds `main` and a second Branch `side`.
fn store_with_a_side_branch() -> (Arc<dyn Store>, BranchId) {
    let (mut ws, main) = Workspace::new();
    let side = ws
        .fork(
            "side",
            Moment {
                branch: main,
                seq: 0,
            },
            MemberId::new(),
            1,
        )
        .unwrap();
    let store = MemoryStore::new();
    store.save_workspace(&ws).unwrap();
    (Arc::new(store), side)
}

#[tokio::test]
async fn guests_read_only_main_and_cannot_post_ops() {
    let (store, side) = store_with_a_side_branch();
    let app = TestApp::with_store(store);
    let admin = app.admin().await;
    let guest = app
        .join(&admin, "g@example.org", "guest", Some(START + 1_000_000))
        .await;
    let main = app.main_branch(&admin).await;
    let side = side.0.to_string();

    let branches = app.get("/api/branches", Some(&guest)).await;
    let names: Vec<&str> = branches.body["branches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["main"]);
    assert_eq!(
        app.get("/api/branches", Some(&admin)).await.body["branches"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    assert_eq!(
        app.get(&format!("/api/branches/{main}/board"), Some(&guest))
            .await
            .status,
        StatusCode::OK
    );
    for path in [
        format!("/api/branches/{main}/changes"),
        format!("/api/branches/{main}/changes?after=0"),
        format!("/api/branches/{side}/board"),
        format!("/api/branches/{side}/changes"),
        format!("/api/branches/{}/board", new_id()),
    ] {
        let res = app.get(&path, Some(&guest)).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(res.code(), "forbidden");
    }
    assert_eq!(
        app.get(&format!("/api/branches/{side}/board"), Some(&admin))
            .await
            .status,
        StatusCode::OK
    );

    let res = app
        .post(
            &format!("/api/branches/{main}/ops"),
            Some(&guest),
            json!({ "ops": [create_card(&new_id(), "A")] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(res.code(), "forbidden");
    assert_eq!(
        app.get(&format!("/api/branches/{main}/board"), Some(&admin))
            .await
            .body["seq"],
        0
    );
}

#[tokio::test]
async fn members_can_post_ops() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let member = app.join(&admin, "bea@example.org", "member", None).await;
    let main = app.main_branch(&member).await;
    let res = app
        .post(
            &format!("/api/branches/{main}/ops"),
            Some(&member),
            json!({ "ops": [create_card(&new_id(), "A")] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
}

#[tokio::test]
async fn the_board_survives_a_restart_on_the_same_sqlite_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("infall.db");
    let a = new_id();
    let (main, board_before) = {
        let app = TestApp::with_store(Arc::new(SqliteStore::open(&path).unwrap()));
        let admin = app.admin().await;
        let main = app.main_branch(&admin).await;
        let res = app
            .post(
                &format!("/api/branches/{main}/ops"),
                Some(&admin),
                json!({ "ops": [create_card(&a, "Persisted"), set_title(&a, "Persisted 2")] }),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK);
        let board = app
            .get(&format!("/api/branches/{main}/board"), Some(&admin))
            .await;
        (main, board.body)
    };
    let app = TestApp::with_store(Arc::new(SqliteStore::open(&path).unwrap()));
    let res = app.login("admin@example.org", PASSWORD).await;
    assert_eq!(res.status, StatusCode::OK);
    let cookie = res.cookie();
    assert_eq!(app.main_branch(&cookie).await, main, "main keeps its id");
    let board = app
        .get(&format!("/api/branches/{main}/board"), Some(&cookie))
        .await;
    assert_eq!(board.body, board_before);
    assert_eq!(
        board.body["entities"][&a]["fields"]["title"]["Text"],
        "Persisted 2"
    );
}

#[tokio::test]
async fn the_branch_id_is_stable_across_restarts_before_any_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("infall.db");
    let first = {
        let app = TestApp::with_store(Arc::new(SqliteStore::open(&path).unwrap()));
        let admin = app.admin().await;
        app.main_branch(&admin).await
    };
    let app = TestApp::with_store(Arc::new(SqliteStore::open(&path).unwrap()));
    let cookie = app.login("admin@example.org", PASSWORD).await.cookie();
    assert_eq!(app.main_branch(&cookie).await, first);
}

#[test]
fn the_sqlite_schema_is_versioned_and_in_wal_mode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("infall.db");
    drop(SqliteStore::open(&path).unwrap());
    // Opening again runs no migration twice.
    drop(SqliteStore::open(&path).unwrap());
    let conn = rusqlite::Connection::open(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, infall_server::store::SCHEMA_VERSION);
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    // A file from a newer binary is refused rather than misread.
    conn.execute_batch("PRAGMA user_version = 99").unwrap();
    drop(conn);
    assert!(SqliteStore::open(&path).is_err());
}

/// A store whose snapshot writes always fail.
struct FailingStore(MemoryStore);

impl Store for FailingStore {
    fn load_workspace(&self) -> infall_server::store::StoreResult<Option<Workspace>> {
        self.0.load_workspace()
    }
    fn save_workspace(&self, ws: &Workspace) -> infall_server::store::StoreResult<()> {
        if self.0.load_workspace()?.is_none() {
            return self.0.save_workspace(ws);
        }
        Err(infall_server::store::StoreError::Backend(
            "disk full at /secret/path".to_string(),
        ))
    }
    fn insert_member(
        &self,
        m: &infall_server::store::MemberRecord,
    ) -> infall_server::store::StoreResult<()> {
        self.0.insert_member(m)
    }
    fn member(
        &self,
        id: MemberId,
    ) -> infall_server::store::StoreResult<Option<infall_server::store::MemberRecord>> {
        self.0.member(id)
    }
    fn member_by_email(
        &self,
        e: &str,
    ) -> infall_server::store::StoreResult<Option<infall_server::store::MemberRecord>> {
        self.0.member_by_email(e)
    }
    fn members(
        &self,
    ) -> infall_server::store::StoreResult<Vec<infall_server::store::MemberRecord>> {
        self.0.members()
    }
    fn member_count(&self) -> infall_server::store::StoreResult<usize> {
        self.0.member_count()
    }
    fn delete_member(&self, id: MemberId) -> infall_server::store::StoreResult<bool> {
        self.0.delete_member(id)
    }
    fn set_password(&self, id: MemberId, h: &str) -> infall_server::store::StoreResult<bool> {
        self.0.set_password(id, h)
    }
    fn insert_session(
        &self,
        t: &str,
        m: MemberId,
        e: i64,
        n: i64,
    ) -> infall_server::store::StoreResult<()> {
        self.0.insert_session(t, m, e, n)
    }
    fn session(
        &self,
        t: &str,
        n: i64,
    ) -> infall_server::store::StoreResult<Option<(infall_server::store::MemberRecord, i64)>> {
        self.0.session(t, n)
    }
    fn extend_session(&self, t: &str, e: i64) -> infall_server::store::StoreResult<()> {
        self.0.extend_session(t, e)
    }
    fn delete_session(&self, t: &str) -> infall_server::store::StoreResult<()> {
        self.0.delete_session(t)
    }
    fn insert_invite(
        &self,
        i: &infall_server::store::InviteRecord,
    ) -> infall_server::store::StoreResult<()> {
        self.0.insert_invite(i)
    }
    fn invite_by_token_hash(
        &self,
        t: &str,
    ) -> infall_server::store::StoreResult<Option<infall_server::store::InviteRecord>> {
        self.0.invite_by_token_hash(t)
    }
    fn pending_invites(
        &self,
        n: i64,
    ) -> infall_server::store::StoreResult<Vec<infall_server::store::InviteRecord>> {
        self.0.pending_invites(n)
    }
    fn delete_invite(&self, id: uuid::Uuid, n: i64) -> infall_server::store::StoreResult<bool> {
        self.0.delete_invite(id, n)
    }
    fn accept_invite(
        &self,
        i: uuid::Uuid,
        m: &infall_server::store::MemberRecord,
        n: i64,
    ) -> infall_server::store::StoreResult<()> {
        self.0.accept_invite(i, m, n)
    }

    fn todos(&self) -> infall_server::store::StoreResult<Vec<infall_server::store::TodoRecord>> {
        self.0.todos()
    }
    fn todo(
        &self,
        id: uuid::Uuid,
    ) -> infall_server::store::StoreResult<Option<infall_server::store::TodoRecord>> {
        self.0.todo(id)
    }
    fn insert_todo(
        &self,
        t: &infall_server::store::TodoRecord,
    ) -> infall_server::store::StoreResult<bool> {
        self.0.insert_todo(t)
    }
    fn update_todo(
        &self,
        t: &infall_server::store::TodoRecord,
    ) -> infall_server::store::StoreResult<bool> {
        self.0.update_todo(t)
    }
    fn delete_todo(&self, id: uuid::Uuid) -> infall_server::store::StoreResult<bool> {
        self.0.delete_todo(id)
    }

    fn access_tokens(
        &self,
        member: infall_core::MemberId,
    ) -> infall_server::store::StoreResult<Vec<infall_server::store::AccessTokenRecord>> {
        self.0.access_tokens(member)
    }
    fn insert_access_token(
        &self,
        token: &infall_server::store::AccessTokenRecord,
        max: usize,
    ) -> infall_server::store::StoreResult<bool> {
        self.0.insert_access_token(token, max)
    }
    fn delete_access_token(
        &self,
        member: infall_core::MemberId,
        id: uuid::Uuid,
    ) -> infall_server::store::StoreResult<bool> {
        self.0.delete_access_token(member, id)
    }
    fn access_token_by_hash(
        &self,
        token_hash: &str,
    ) -> infall_server::store::StoreResult<
        Option<(
            infall_server::store::AccessTokenRecord,
            infall_server::store::MemberRecord,
        )>,
    > {
        self.0.access_token_by_hash(token_hash)
    }
    fn touch_access_token(
        &self,
        id: uuid::Uuid,
        now: i64,
    ) -> infall_server::store::StoreResult<()> {
        self.0.touch_access_token(id, now)
    }
    fn suggestions(
        &self,
        branch: infall_core::BranchId,
        decided_after: i64,
    ) -> infall_server::store::StoreResult<Vec<infall_server::store::SuggestionRecord>> {
        self.0.suggestions(branch, decided_after)
    }
    fn suggestion(
        &self,
        id: uuid::Uuid,
    ) -> infall_server::store::StoreResult<Option<infall_server::store::SuggestionRecord>> {
        self.0.suggestion(id)
    }
    fn insert_suggestion(
        &self,
        suggestion: &infall_server::store::SuggestionRecord,
    ) -> infall_server::store::StoreResult<()> {
        self.0.insert_suggestion(suggestion)
    }
    fn decide_suggestion(
        &self,
        id: uuid::Uuid,
        from: infall_server::store::SuggestionState,
        to: infall_server::store::SuggestionState,
        decided: Option<(infall_core::MemberId, i64)>,
    ) -> infall_server::store::StoreResult<bool> {
        self.0.decide_suggestion(id, from, to, decided)
    }
    fn share_suggestion(&self, id: uuid::Uuid) -> infall_server::store::StoreResult<bool> {
        self.0.share_suggestion(id)
    }
    fn save_workspace_accepting(
        &self,
        ws: &Workspace,
        suggestion: uuid::Uuid,
        by: infall_core::MemberId,
        at: i64,
    ) -> infall_server::store::StoreResult<bool> {
        let _ = (ws, suggestion, by, at);
        Err(infall_server::store::StoreError::Backend(
            "disk full at /secret/path".to_string(),
        ))
    }
    fn ai_settings(
        &self,
        m: MemberId,
    ) -> infall_server::store::StoreResult<infall_server::store::AiSettingsRecord> {
        self.0.ai_settings(m)
    }
    fn set_ai_key(
        &self,
        m: MemberId,
        k: Option<&infall_server::store::AiKeyRecord>,
    ) -> infall_server::store::StoreResult<bool> {
        self.0.set_ai_key(m, k)
    }
    fn set_ai_model(&self, m: MemberId, model: &str) -> infall_server::store::StoreResult<bool> {
        self.0.set_ai_model(m, model)
    }
    fn set_member_name(&self, id: MemberId, name: &str) -> infall_server::store::StoreResult<bool> {
        self.0.set_member_name(id, name)
    }
    fn setting(&self, name: &str) -> infall_server::store::StoreResult<Option<String>> {
        self.0.setting(name)
    }
    fn set_setting(&self, name: &str, value: &str) -> infall_server::store::StoreResult<()> {
        self.0.set_setting(name, value)
    }
}

#[tokio::test]
async fn a_failed_persist_leaves_memory_unchanged_and_hides_the_cause() {
    let app = TestApp::with_store(Arc::new(FailingStore(MemoryStore::new())));
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let res = app
        .post(
            &format!("/api/branches/{main}/ops"),
            Some(&admin),
            json!({ "ops": [create_card(&new_id(), "A")] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(res.code(), "internal");
    assert!(!res.text.contains("secret"), "{}", res.text);
    assert!(!res.text.contains("disk full"));
    let board = app
        .get(&format!("/api/branches/{main}/board"), Some(&admin))
        .await;
    assert_eq!(board.body["seq"], 0);
}

#[tokio::test]
async fn a_failed_persist_leaves_history_unchanged() {
    let app = TestApp::with_store(Arc::new(FailingStore(MemoryStore::new())));
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    for (path, body) in [
        (
            format!("/api/branches/{main}/checkpoints"),
            json!({ "name": "v1" }),
        ),
        (
            format!("/api/branches/{main}/restore"),
            json!({ "to_seq": 0 }),
        ),
        (
            "/api/branches".to_string(),
            json!({ "name": "side", "from": { "branch": main, "seq": 0 } }),
        ),
    ] {
        let res = app.post(&path, Some(&admin), body).await;
        assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR, "{path}");
        assert_eq!(res.code(), "internal");
        assert!(!res.text.contains("secret"), "{}", res.text);
    }
    let branches = app.get("/api/branches", Some(&admin)).await;
    assert_eq!(branches.body["branches"].as_array().unwrap().len(), 1);
    assert_eq!(branches.body["branches"][0]["checkpoints"], 0);
}

#[tokio::test]
async fn a_text_value_may_hold_at_most_100_000_characters() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let ops = format!("/api/branches/{main}/ops");
    let at_limit = "x".repeat(100_000);
    let over = "x".repeat(100_001);

    // `Create` fields.
    let a = new_id();
    let res = app
        .post(
            &ops,
            Some(&admin),
            json!({ "ops": [create_card(&a, &over)] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(res.code(), "bad_request");
    let res = app
        .post(
            &ops,
            Some(&admin),
            json!({ "ops": [create_card(&a, &at_limit)] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.code());
    assert_eq!(res.body["seq"], 1);

    // `Set` values; one long value refuses the whole request.
    let res = app
        .post(
            &ops,
            Some(&admin),
            json!({ "ops": [set_title(&a, "short"), set_title(&a, &over)] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(res.code(), "bad_request");
    let res = app
        .post(
            &ops,
            Some(&admin),
            json!({ "ops": [{ "Set": { "entity": a, "field": "summary", "value": { "Text": at_limit } } }] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.code());
    assert_eq!(res.body["seq"], 2);

    // Characters are counted, not bytes; and every kind is covered.
    let wide_ok = "й".repeat(100_000);
    let wide_over = "й".repeat(100_001);
    let block = |id: &str, text: &str| {
        json!({ "Create": { "entity": id, "kind": "Block", "fields": {
            "card": { "Ref": a }, "type": { "Text": "text" }, "text": { "Text": text }, "order": { "Text": "a" }
        } } })
    };
    let b = new_id();
    let res = app
        .post(
            &ops,
            Some(&admin),
            json!({ "ops": [block(&b, &wide_over)] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(res.code(), "bad_request");
    let res = app
        .post(&ops, Some(&admin), json!({ "ops": [block(&b, &wide_ok)] }))
        .await;
    assert_eq!(
        res.status,
        StatusCode::OK,
        "{} {}",
        res.code(),
        res.body["error"]["detail"]
    );
    assert_eq!(res.body["seq"], 3);
    let s = new_id();
    let res = app
        .post(
            &ops,
            Some(&admin),
            json!({ "ops": [{ "Create": { "entity": s, "kind": "Source", "fields": { "note": { "Text": wide_over } } } }] }),
        )
        .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);

    // Nothing refused was applied.
    let changes = app
        .get(&format!("/api/branches/{main}/changes"), Some(&admin))
        .await;
    assert_eq!(changes.body["seq"], 3);
}
