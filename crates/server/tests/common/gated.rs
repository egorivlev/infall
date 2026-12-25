//! The SQLite store with gates that a test closes, to hold a call of it for as long as it
//! likes.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use infall_core::{BranchId, MemberId, Workspace};
use infall_server::store::{
    AccessTokenRecord, AiKeyRecord, AiSettingsRecord, CommentRecord, ForYouRecord, ImportOutcome,
    InviteRecord, MemberRecord, PdfFile, SqliteStore, Store, StoreError, StoreResult,
    SuggestionRecord, SuggestionState, TextOutcome, TodoRecord,
};
use uuid::Uuid;

/// How long anything may take before a test fails.
pub const SOON: Duration = Duration::from_secs(10);

/// Where calls of the store wait while the gate is closed.
#[derive(Default)]
pub struct Gate {
    state: Mutex<GateState>,
    opened: Condvar,
}

#[derive(Default, Clone, Copy)]
pub struct GateState {
    closed: bool,
    pub waiting: usize,
    /// Calls that have passed and returned.
    pub saved: usize,
    /// Reads of the whole Workspace that have returned.
    pub loaded: usize,
    /// Whether the To-dos and the Suggestions can no longer be read after the next save.
    pub breaks_lists: bool,
    lists_broken: bool,
}

impl Gate {
    pub fn state(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap()
    }

    pub fn close(&self) {
        self.state().closed = true;
    }

    pub fn open(&self) {
        self.state().closed = false;
        self.opened.notify_all();
    }

    /// Runs `save` once the gate is open (or after `SOON`, so that a failed test ends).
    fn pass<T>(&self, save: impl FnOnce() -> T) -> T {
        let mut state = self.state();
        state.waiting += 1;
        let (mut state, _) = self
            .opened
            .wait_timeout_while(state, SOON, |s| s.closed)
            .unwrap();
        state.waiting -= 1;
        drop(state);
        let out = save();
        let mut state = self.state();
        state.saved += 1;
        state.lists_broken |= state.breaks_lists;
        out
    }

    fn list<T>(&self, read: impl FnOnce() -> StoreResult<T>) -> StoreResult<T> {
        if self.state().lists_broken {
            return Err(StoreError::Backend("cannot read".to_string()));
        }
        read()
    }

    pub async fn until(&self, what: &str, is: impl Fn(GateState) -> bool) {
        eventually(what, || is(*self.state())).await;
    }
}

pub async fn eventually(what: &str, is: impl Fn() -> bool) {
    let waited = tokio::time::timeout(SOON, async {
        while !is() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    });
    assert!(waited.await.is_ok(), "never happened: {what}");
}

/// The SQLite store with the saves these tests interrupt behind a `Gate`: the Workspace, a
/// Workspace file, a removed Member, a PDF, and every write of To-dos, Comments, For you
/// lists and Suggestions.
pub struct GatedStore {
    inner: SqliteStore,
    pub saves: Arc<Gate>,
    /// Where a search waits at each page.
    pub pages: Arc<Gate>,
    /// How many searches have reached the store.
    pub searches: Arc<AtomicUsize>,
}

impl GatedStore {
    pub fn open(db: &Path) -> GatedStore {
        GatedStore {
            inner: SqliteStore::open(db).unwrap(),
            saves: Arc::default(),
            pages: Arc::default(),
            searches: Arc::default(),
        }
    }
}

/// Store methods that are the inner store's, behind the gate of the saves.
macro_rules! as_inner_gated {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)*) => {
        $(fn $name(&self, $($arg: $ty),*) -> StoreResult<$out> {
            self.saves.pass(|| self.inner.$name($($arg),*))
        })*
    };
}

/// Store methods that are the inner store's, unchanged.
macro_rules! as_inner {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)*) => {
        $(fn $name(&self, $($arg: $ty),*) -> StoreResult<$out> {
            self.inner.$name($($arg),*)
        })*
    };
}

impl Store for GatedStore {
    fn load_workspace(&self) -> StoreResult<Option<Workspace>> {
        let ws = self.inner.load_workspace();
        self.saves.state().loaded += 1;
        ws
    }
    fn save_workspace(&self, ws: &Workspace) -> StoreResult<()> {
        self.saves.pass(|| self.inner.save_workspace(ws))
    }
    fn save_workspace_accepting(
        &self,
        ws: &Workspace,
        suggestion: Uuid,
        by: MemberId,
        at: i64,
    ) -> StoreResult<bool> {
        self.saves
            .pass(|| self.inner.save_workspace_accepting(ws, suggestion, by, at))
    }
    fn import_prepared(&self, file: &Path) -> StoreResult<ImportOutcome> {
        self.saves.pass(|| self.inner.import_prepared(file))
    }
    fn todos(&self) -> StoreResult<Vec<TodoRecord>> {
        self.saves.list(|| self.inner.todos())
    }
    fn suggestions(&self, branch: BranchId, after: i64) -> StoreResult<Vec<SuggestionRecord>> {
        self.saves.list(|| self.inner.suggestions(branch, after))
    }
    fn delete_member(&self, id: MemberId) -> StoreResult<bool> {
        self.saves.pass(|| self.inner.delete_member(id))
    }
    fn insert_pdf(&self, hash: &str, size: u64, from: &Path, at: i64) -> StoreResult<bool> {
        self.saves
            .pass(|| self.inner.insert_pdf(hash, size, from, at))
    }

    fn scan_pdf_text(&self, visit: &mut dyn FnMut(&str, u32, &str) -> bool) -> StoreResult<()> {
        self.searches.fetch_add(1, Ordering::SeqCst);
        self.inner
            .scan_pdf_text(&mut |hash, page, text| self.pages.pass(|| visit(hash, page, text)))
    }

    as_inner_gated! {
        insert_todo(todo: &TodoRecord) -> bool;
        update_todo(todo: &TodoRecord) -> bool;
        delete_todo(id: Uuid) -> bool;
        insert_comment(comment: &CommentRecord, notify: &[MemberId], keep: usize) -> ();
        update_comment(comment: &CommentRecord, notify: &[MemberId], keep: usize) -> bool;
        delete_comment(id: Uuid) -> Option<Vec<MemberId>>;
        set_thread_resolved(card: Uuid, resolved: bool, by: MemberId, at: i64) -> ();
        mark_for_you_seen(member: MemberId, up_to: Uuid) -> bool;
        insert_suggestion(suggestion: &SuggestionRecord) -> ();
        decide_suggestion(
            id: Uuid,
            from: SuggestionState,
            to: SuggestionState,
            decided: Option<(MemberId, i64)>
        ) -> bool;
        share_suggestion(id: Uuid) -> bool;
    }

    as_inner! {
        settled() -> ();
        insert_member(m: &MemberRecord) -> ();
        member(id: MemberId) -> Option<MemberRecord>;
        member_by_email(email: &str) -> Option<MemberRecord>;
        members() -> Vec<MemberRecord>;
        member_count() -> usize;
        set_password(id: MemberId, hash: &str) -> bool;
        insert_session(token: &str, member: MemberId, expires_at: i64, now: i64) -> ();
        session(token: &str, now: i64) -> Option<(MemberRecord, i64)>;
        extend_session(token: &str, expires_at: i64) -> ();
        delete_session(token: &str) -> ();
        insert_invite(invite: &InviteRecord) -> ();
        invite_by_token_hash(token: &str) -> Option<InviteRecord>;
        pending_invites(now: i64) -> Vec<InviteRecord>;
        delete_invite(id: Uuid, now: i64) -> bool;
        accept_invite(invite: Uuid, member: &MemberRecord, now: i64) -> ();
        todo(id: Uuid) -> Option<TodoRecord>;
        access_tokens(member: MemberId) -> Vec<AccessTokenRecord>;
        insert_access_token(token: &AccessTokenRecord, max: usize) -> bool;
        delete_access_token(member: MemberId, id: Uuid) -> bool;
        access_token_by_hash(token: &str) -> Option<(AccessTokenRecord, MemberRecord)>;
        touch_access_token(id: Uuid, now: i64) -> ();
        suggestion(id: Uuid) -> Option<SuggestionRecord>;
        ai_settings(member: MemberId) -> AiSettingsRecord;
        set_ai_key(member: MemberId, key: Option<&AiKeyRecord>) -> bool;
        set_ai_model(member: MemberId, model: &str) -> bool;
        set_member_name(id: MemberId, name: &str) -> bool;
        setting(name: &str) -> Option<String>;
        set_setting(name: &str, value: &str) -> ();
        comments(card: Uuid) -> (bool, Vec<CommentRecord>);
        comment(id: Uuid) -> Option<CommentRecord>;
        comment_counts() -> Vec<(Uuid, usize, bool)>;
        comment_total() -> usize;
        for_you(member: MemberId) -> Vec<ForYouRecord>;
        pdf_file(hash: &str) -> Option<PdfFile>;
        pdf_chunk(hash: &str, n: u64) -> Option<Vec<u8>>;
        pdf_text(hash: &str) -> Option<Vec<String>>;
        set_pdf_text(hash: &str, pages: &[String]) -> TextOutcome;
    }
}
