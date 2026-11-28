//! Suggestions (contract §12, §21): what an AI proposes through the tool layer, and a Member
//! accepts, rejects or reopens. Not Research Content, not versioned; never for Guests.
//!
//! There is no HTTP route that creates one: `propose` is called only by the tools.

use axum::Json;
use axum::extract::{Path, State};
use infall_core::{Board, BranchId, Change, EntityId, EntityKind, MemberId, Op, Workspace};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::app::{Shared, blocking};
use crate::auth::MemberOrAdmin;
use crate::boards::{CheckedOps, changes_after, rejected};
use crate::error::{ApiError, ApiJson, ApiQuery};
use crate::live::Hub;
use crate::store::{
    BlockAction, SuggestedBlock, SuggestedCard, SuggestedConnection, SuggestedSource,
    SuggestionKind, SuggestionRecord, SuggestionState,
};
use crate::tools::{block_type, live_card, live_frame, reference, same_title, shown, text};

/// The most ops accepting one Suggestion may carry.
pub const MAX_ACCEPT_OPS: usize = 20;
/// The most pending Suggestions one Branch may have.
pub const MAX_PENDING_PER_BRANCH: usize = 100;
/// Decided Suggestions stay listed this long.
pub const DECIDED_WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_TEXT_CHARS: usize = 500;
const MAX_URL_CHARS: usize = 2000;
const MAX_MODEL_CHARS: usize = 80;
/// The most characters of Page text one Suggestion may propose, and of a Block it rewrites.
const MAX_PAGE_TEXT_CHARS: usize = 20_000;
const CONNECTION_KINDS: [&str; 3] = ["related", "directed", "contradicts"];
const CARD_STATUSES: [&str; 5] = ["idea", "reading", "understood", "open_question", "dead_end"];

// ---------------------------------------------------------------- creation rules

/// What `suggest_source` was called with, as sent.
#[derive(Debug, Clone, Default)]
pub struct SourceInput {
    pub card: String,
    pub url: Option<String>,
    pub doi: Option<String>,
    pub title: Option<String>,
    pub authors: Option<String>,
    pub year: Option<String>,
    pub reason: String,
    pub model: Option<String>,
}

/// What `suggest_connection` was called with, as sent.
#[derive(Debug, Clone, Default)]
pub struct ConnectionInput {
    pub from: String,
    pub to: String,
    pub kind: Option<String>,
    pub label: Option<String>,
    pub reason: String,
    pub model: Option<String>,
}

/// What `suggest_card` was called with, as sent. `frame` is a Frame's title.
#[derive(Debug, Clone, Default)]
pub struct CardInput {
    pub title: String,
    pub summary: Option<String>,
    pub status: Option<String>,
    pub frame: Option<String>,
    pub text: Option<String>,
    pub related_to: Option<String>,
    pub reason: String,
    pub model: Option<String>,
}

/// What `suggest_block` was called with, as sent. `replace` and `after` are Block ids.
#[derive(Debug, Clone, Default)]
pub struct BlockInput {
    pub card: String,
    pub text: String,
    pub replace: Option<String>,
    pub after: Option<String>,
    pub reason: String,
    pub model: Option<String>,
}

/// A checked proposal, not yet stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub kind: SuggestionKind,
    pub card: Option<Uuid>,
    pub source: Option<SuggestedSource>,
    pub connection: Option<SuggestedConnection>,
    pub new_card: Option<SuggestedCard>,
    pub block: Option<SuggestedBlock>,
    pub reason: String,
    pub model: Option<String>,
}

/// Trims an optional text; empty counts as absent. Refuses one over `max` characters or
/// with control characters, in a sentence naming the argument.
fn clean(name: &str, value: Option<&str>, max: usize) -> Result<Option<String>, String> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if value.chars().count() > max {
        return Err(format!("`{name}` may be at most {max} characters."));
    }
    if value.chars().any(char::is_control) {
        return Err(format!(
            "`{name}` must be one line without control characters."
        ));
    }
    Ok(Some(value.to_string()))
}

/// Page text, which may span lines (contract §21): `\r\n` and a lone `\r` become `\n`,
/// blank lines at the start and white space at the end are dropped, and what is left is
/// refused if it is over `MAX_PAGE_TEXT_CHARS` characters or holds a control character other
/// than a line break or a tab. Nothing but white space counts as absent.
fn clean_page_text(name: &str, value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let normal = value.replace("\r\n", "\n").replace('\r', "\n");
    let normal = normal.trim_end();
    let Some(first) = normal.find(|c: char| !c.is_whitespace()) else {
        return Ok(None);
    };
    // From the start of the line the text begins on, so its indentation is kept.
    let start = normal[..first].rfind('\n').map_or(0, |n| n + 1);
    let body = &normal[start..];
    if body.chars().count() > MAX_PAGE_TEXT_CHARS {
        return Err(format!(
            "`{name}` may be at most {MAX_PAGE_TEXT_CHARS} characters."
        ));
    }
    if body
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(format!(
            "`{name}` may hold line breaks and tabs but no other control characters."
        ));
    }
    Ok(Some(body.to_string()))
}

fn clean_reason(reason: &str) -> Result<String, String> {
    clean("reason", Some(reason), MAX_TEXT_CHARS)?.ok_or_else(|| {
        "`reason` is required: say concretely why this belongs on the Board.".to_string()
    })
}

/// An `http://` or `https://` address with something after the scheme and no spaces.
fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'))
        && !url.chars().any(char::is_whitespace)
}

/// Checks a Source proposal against the Board at the Branch head.
pub fn draft_source(board: &Board, input: &SourceInput) -> Result<Draft, String> {
    let card = live_card(board, &input.card)?;
    let url = clean("url", input.url.as_deref(), MAX_URL_CHARS)?;
    if let Some(u) = &url
        && !is_web_url(u)
    {
        return Err("`url` must be an http:// or https:// address.".to_string());
    }
    let doi = clean("doi", input.doi.as_deref(), MAX_TEXT_CHARS)?;
    if url.is_none() && doi.is_none() {
        return Err("A Source needs a `url` or a `doi`.".to_string());
    }
    Ok(Draft {
        kind: SuggestionKind::Source,
        card: Some(card.0),
        source: Some(SuggestedSource {
            url,
            doi,
            title: clean("title", input.title.as_deref(), MAX_TEXT_CHARS)?,
            authors: clean("authors", input.authors.as_deref(), MAX_TEXT_CHARS)?,
            year: clean("year", input.year.as_deref(), MAX_TEXT_CHARS)?,
        }),
        connection: None,
        new_card: None,
        block: None,
        reason: clean_reason(&input.reason)?,
        model: clean("model", input.model.as_deref(), MAX_MODEL_CHARS)?,
    })
}

/// Checks a Connection proposal against the Board at the Branch head.
pub fn draft_connection(board: &Board, input: &ConnectionInput) -> Result<Draft, String> {
    let from = live_card(board, &input.from)?;
    let to = live_card(board, &input.to)?;
    if from == to {
        return Err("`from` and `to` must be two different Cards.".to_string());
    }
    let kind = match input.kind.as_deref().map(str::trim) {
        None | Some("") => "related",
        Some(k) => CONNECTION_KINDS
            .iter()
            .copied()
            .find(|known| *known == k)
            .ok_or_else(|| {
                format!(
                    "`kind` must be one of related, directed or contradicts, not \"{}\".",
                    shown(k)
                )
            })?,
    };
    Ok(Draft {
        kind: SuggestionKind::Connection,
        card: None,
        source: None,
        connection: Some(SuggestedConnection {
            from: from.0,
            to: to.0,
            kind: kind.to_string(),
            label: clean("label", input.label.as_deref(), MAX_TEXT_CHARS)?,
        }),
        new_card: None,
        block: None,
        reason: clean_reason(&input.reason)?,
        model: clean("model", input.model.as_deref(), MAX_MODEL_CHARS)?,
    })
}

/// Checks a new Card proposal against the Board at the Branch head (contract §21).
pub fn draft_card(board: &Board, input: &CardInput) -> Result<Draft, String> {
    let title = clean("title", Some(&input.title), MAX_TEXT_CHARS)?
        .ok_or_else(|| "`title` is required: the title of the new Card.".to_string())?;
    let clash = board.entities().find(|(_, e)| {
        e.kind == EntityKind::Card && !e.deleted && same_title(text(e, "title"), &title)
    });
    if let Some((id, e)) = clash {
        return Err(format!(
            "A Card titled \"{}\" is already on this Branch (id {}). Suggest Page text, a Source or a Connection for it instead.",
            shown(text(e, "title").trim()),
            id.0
        ));
    }
    let summary = clean("summary", input.summary.as_deref(), MAX_TEXT_CHARS)?;
    let status = match input.status.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(st) => Some(
            CARD_STATUSES
                .iter()
                .copied()
                .find(|known| *known == st)
                .ok_or_else(|| {
                    format!(
                        "`status` must be one of idea, reading, understood, open_question or dead_end, not \"{}\".",
                        shown(st)
                    )
                })?
                .to_string(),
        ),
    };
    let frame = match input.frame.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(title) => Some(live_frame(board, title)?.0),
    };
    let page = clean_page_text("text", input.text.as_deref())?;
    let related_to = match input.related_to.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(card) => Some(live_card(board, card)?.0),
    };
    Ok(Draft {
        kind: SuggestionKind::Card,
        card: None,
        source: None,
        connection: None,
        new_card: Some(SuggestedCard {
            title,
            summary,
            status,
            frame,
            text: page,
            related_to,
        }),
        block: None,
        reason: clean_reason(&input.reason)?,
        model: clean("model", input.model.as_deref(), MAX_MODEL_CHARS)?,
    })
}

/// The live Block with that id on the Page of `card`.
fn block_of<'a>(
    board: &'a Board,
    card: EntityId,
    raw: &str,
) -> Result<(EntityId, &'a infall_core::Entity), String> {
    let id = Uuid::parse_str(raw.trim()).ok().map(EntityId);
    match id.and_then(|id| board.get(id).map(|e| (id, e))) {
        Some((id, e))
            if e.kind == EntityKind::Block && !e.deleted && reference(e, "card") == Some(card) =>
        {
            Ok((id, e))
        }
        _ => Err(format!(
            "There is no Block with id \"{}\" on the Page of this Card. Use get_card to find Block ids.",
            shown(raw)
        )),
    }
}

/// A trimmed optional argument; empty counts as absent.
fn given(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// Checks a Page text proposal against the Board at the Branch head (contract §21).
pub fn draft_block(board: &Board, input: &BlockInput) -> Result<Draft, String> {
    let card = live_card(board, &input.card)?;
    let body = clean_page_text("text", Some(&input.text))?
        .ok_or_else(|| "`text` is required: the Markdown of the Block.".to_string())?;
    let block = match (
        given(input.replace.as_deref()),
        given(input.after.as_deref()),
    ) {
        (Some(_), Some(_)) => {
            return Err("Give `replace` or `after`, not both.".to_string());
        }
        (Some(raw), None) => {
            let (id, target) = block_of(board, card, raw)?;
            let kind = block_type(target);
            if kind != "text" {
                return Err(format!(
                    "Only a text Block can be rewritten; this one is a {} Block. Propose an added Block instead.",
                    shown(kind)
                ));
            }
            let base = text(target, "text");
            if base.chars().count() > MAX_PAGE_TEXT_CHARS {
                return Err(format!(
                    "This Block's text is longer than {MAX_PAGE_TEXT_CHARS} characters, too long to rewrite here. Propose an added Block instead."
                ));
            }
            if base == body {
                return Err("The proposed `text` is the same as the Block's text now.".to_string());
            }
            SuggestedBlock {
                action: BlockAction::Replace,
                text: body,
                target: Some(id.0),
                base: Some(base.to_string()),
            }
        }
        (None, after) => SuggestedBlock {
            action: BlockAction::Add,
            text: body,
            target: after
                .map(|raw| block_of(board, card, raw).map(|(id, _)| id.0))
                .transpose()?,
            base: None,
        },
    };
    Ok(Draft {
        kind: SuggestionKind::Block,
        card: Some(card.0),
        source: None,
        connection: None,
        new_card: None,
        block: Some(block),
        reason: clean_reason(&input.reason)?,
        model: clean("model", input.model.as_deref(), MAX_MODEL_CHARS)?,
    })
}

/// Whether `existing` (a Suggestion of the same Branch) proposes the same thing as
/// `draft`: the same Card and the same doi or url; the same two Cards in either
/// direction; a new Card of the same title; or the same Page text at the same place.
pub fn same_proposal(existing: &SuggestionRecord, draft: &Draft) -> bool {
    if existing.kind != draft.kind {
        return false;
    }
    match draft.kind {
        SuggestionKind::Source => {
            let (Some(a), Some(b)) = (&existing.source, &draft.source) else {
                return false;
            };
            let same_doi =
                matches!((&a.doi, &b.doi), (Some(x), Some(y)) if x.eq_ignore_ascii_case(y));
            let same_url = matches!((&a.url, &b.url), (Some(x), Some(y)) if x == y);
            existing.card == draft.card && (same_doi || same_url)
        }
        SuggestionKind::Connection => {
            let (Some(a), Some(b)) = (&existing.connection, &draft.connection) else {
                return false;
            };
            (a.from == b.from && a.to == b.to) || (a.from == b.to && a.to == b.from)
        }
        SuggestionKind::Card => {
            let (Some(a), Some(b)) = (&existing.new_card, &draft.new_card) else {
                return false;
            };
            same_title(&a.title, &b.title)
        }
        SuggestionKind::Block => {
            let (Some(a), Some(b)) = (&existing.block, &draft.block) else {
                return false;
            };
            existing.card == draft.card
                && a.action == b.action
                && a.target == b.target
                && a.text == b.text
        }
    }
}

/// The Card a Source or Block Suggestion is for, or both Cards of a Connection Suggestion.
fn cards_of(s: &SuggestionRecord) -> impl Iterator<Item = Uuid> {
    let ends = s.connection.as_ref().map(|c| [c.from, c.to]);
    s.card.into_iter().chain(ends.into_iter().flatten())
}

fn is_live_card(board: &Board, id: Uuid) -> bool {
    board
        .get(EntityId(id))
        .is_some_and(|e| e.kind == EntityKind::Card && !e.deleted)
}

/// Whether what a Suggestion builds on has changed at the head so that it cannot be
/// accepted (contract §12, §21): a Card it is for is gone; for a new Card, the Card it is to
/// be related to; for a rewrite, the Block is gone, on another Card, no longer a text Block,
/// or its text is no longer `base`. A Frame or an `after` Block that has gone does not count.
fn is_stale(board: &Board, s: &SuggestionRecord) -> bool {
    if !cards_of(s).all(|card| is_live_card(board, card)) {
        return true;
    }
    match s.kind {
        SuggestionKind::Source | SuggestionKind::Connection => false,
        SuggestionKind::Card => s
            .new_card
            .as_ref()
            .and_then(|c| c.related_to)
            .is_some_and(|other| !is_live_card(board, other)),
        SuggestionKind::Block => match &s.block {
            Some(b) if b.action == BlockAction::Replace => {
                let target = b.target.and_then(|t| board.get(EntityId(t)));
                !target.is_some_and(|e| {
                    e.kind == EntityKind::Block
                        && !e.deleted
                        && reference(e, "card").map(|c| c.0) == s.card
                        && block_type(e) == "text"
                        && Some(text(e, "text")) == b.base.as_deref()
                })
            }
            _ => false,
        },
    }
}

/// Whether `who` may know of the Suggestion: every one that is not held, and their own
/// held ones (contract §22). For everyone else a held one does not exist.
pub fn visible_to(s: &SuggestionRecord, who: MemberId) -> bool {
    !s.held || s.created_by == who
}

/// The Suggestions of a Branch as listed: all pending, plus those decided in the last
/// seven days; newest first. Held ones of every Member are in it: see `listed_for`.
pub async fn listed(st: &Shared, branch: BranchId) -> Result<Vec<SuggestionRecord>, ApiError> {
    let since = st.clock.now() - DECIDED_WINDOW_MS;
    blocking(st, move |s| s.suggestions(branch, since)).await
}

/// `listed` as `who` sees it: without the held ones of others.
pub async fn listed_for(
    st: &Shared,
    branch: BranchId,
    who: MemberId,
) -> Result<Vec<SuggestionRecord>, ApiError> {
    let mut list = listed(st, branch).await?;
    list.retain(|s| visible_to(s, who));
    Ok(list)
}

/// The pending Suggestions of a Branch, newest first.
pub async fn pending(st: &Shared, branch: BranchId) -> Result<Vec<SuggestionRecord>, ApiError> {
    blocking(st, move |s| s.suggestions(branch, i64::MAX)).await
}

/// Sends the Branch's list to its Member and Admin subscribers, each without the held
/// ones of others; to `only` alone when the change was to that Member's held Suggestion,
/// so that no one else learns even that something changed. Callers hold
/// `Hub::suggestion_order`.
async fn broadcast(st: &Shared, branch: BranchId, only: Option<MemberId>) -> Result<(), ApiError> {
    let list = listed(st, branch).await?;
    Hub::broadcast_suggestions(st, branch, &list, only);
    Ok(())
}

/// Who alone is told of a change to `s`: its creator when it is held.
fn told(s: &SuggestionRecord) -> Option<MemberId> {
    s.held.then_some(s.created_by)
}

/// Stores the Suggestion that `draft` makes of the Board at the head of `branch`, for the
/// Member `who`, held for them when `hold` (contract §22); an identical pending one that
/// `who` may see (not held, or their own) is returned instead. The inner `Err` is a
/// sentence for the model. Reads the Workspace and never changes it.
///
/// `ws` is the caller's read guard: holding it means the Board the draft is checked
/// against is still the head when the Suggestion is stored.
pub async fn propose(
    st: &Shared,
    ws: &Workspace,
    branch: BranchId,
    who: MemberId,
    hold: bool,
    draft: impl FnOnce(&Board) -> Result<Draft, String>,
) -> Result<Result<SuggestionRecord, String>, ApiError> {
    // A moved Workspace takes no Suggestion either (docs/specs/team-move.md, decision 3).
    if crate::local::is_read_only(st) {
        return Ok(Err(crate::local::MOVED_SENTENCE.to_string()));
    }
    let head = ws.head(branch).map_err(ApiError::internal)?;
    let board = ws.board_at(head).map_err(ApiError::internal)?;
    let draft = match draft(&board) {
        Ok(d) => d,
        Err(sentence) => return Ok(Err(sentence)),
    };
    let _order = st.hub.suggestion_order.lock().await;
    let waiting = pending(st, branch).await?;
    if let Some(existing) = waiting
        .iter()
        .find(|s| visible_to(s, who) && same_proposal(s, &draft))
    {
        return Ok(Ok(existing.clone()));
    }
    if waiting.len() >= MAX_PENDING_PER_BRANCH {
        return Ok(Err(format!(
            "This Branch already has {MAX_PENDING_PER_BRANCH} pending Suggestions. A Member has to review some before more can be added."
        )));
    }
    let suggestion = SuggestionRecord {
        id: Uuid::new_v4(),
        branch,
        kind: draft.kind,
        card: draft.card,
        source: draft.source,
        connection: draft.connection,
        new_card: draft.new_card,
        block: draft.block,
        reason: draft.reason,
        created_by: who,
        model: draft.model,
        created_at: st.clock.now(),
        state: SuggestionState::Pending,
        decided_by: None,
        decided_at: None,
        held: hold,
    };
    blocking(st, {
        let suggestion = suggestion.clone();
        move |s| s.insert_suggestion(&suggestion)
    })
    .await?;
    broadcast(st, branch, told(&suggestion)).await?;
    Ok(Ok(suggestion))
}

// ---------------------------------------------------------------- handlers

fn parse_id(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw).map_err(|_| ApiError::NotFound)
}

#[derive(Deserialize)]
pub struct ListQuery {
    branch: String,
}

pub async fn list_suggestions(
    State(st): State<Shared>,
    MemberOrAdmin(who): MemberOrAdmin,
    ApiQuery(q): ApiQuery<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let branch = BranchId(parse_id(&q.branch)?);
    if st.workspace.read().await.branch(branch).is_none() {
        return Err(ApiError::NotFound);
    }
    let suggestions = listed_for(&st, branch, who.id()).await?;
    Ok(Json(json!({ "suggestions": suggestions })))
}

#[derive(Deserialize)]
pub struct AcceptBody {
    ops: Vec<Op>,
}

/// Applies the ops as an ordinary edit by the caller and marks the Suggestion accepted,
/// in one store transaction: both happen or neither does.
pub async fn accept(
    State(st): State<Shared>,
    MemberOrAdmin(who): MemberOrAdmin,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<AcceptBody>,
) -> Result<Json<Value>, ApiError> {
    let id = parse_id(&id)?;
    if body.ops.is_empty() || body.ops.len() > MAX_ACCEPT_OPS {
        return Err(ApiError::BadRequest(format!(
            "Send between 1 and {MAX_ACCEPT_OPS} ops."
        )));
    }
    // The same checks as `post_ops`: these ops are built by the client.
    let ops = CheckedOps::new(body.ops, who.id())?;

    // As in `post_ops`: the write lock is held through persisting and broadcasting.
    let mut ws = st.workspace.write().await;
    let _order = st.hub.suggestion_order.lock().await;
    let mut suggestion = blocking(&st, move |s| s.suggestion(id))
        .await?
        .filter(|s| visible_to(s, who.id()))
        .ok_or(ApiError::NotFound)?;
    if suggestion.state != SuggestionState::Pending {
        return Err(ApiError::AlreadyDecided);
    }
    let branch = suggestion.branch;
    let before = ws.head(branch).map_err(|_| ApiError::NotFound)?;
    // The core accepts references to deleted Cards, so this is checked here.
    let board = ws.board_at(before).map_err(ApiError::internal)?;
    if is_stale(&board, &suggestion) {
        return Err(ApiError::SuggestionStale);
    }
    let ops = ops.on_board(&ws, before)?;
    let mut next = ws.clone();
    let at = st.clock.now();
    let head = next
        .record_all(branch, who.id(), at, ops)
        .map_err(rejected)?;
    let by = who.id();
    let store = st.store.clone();
    let (next, accepted) = tokio::task::spawn_blocking(move || {
        let accepted = store.save_workspace_accepting(&next, id, by, at);
        (next, accepted)
    })
    .await
    .map_err(|e| ApiError::internal(format!("store task failed: {e}")))?;
    if !accepted? {
        return Err(ApiError::AlreadyDecided);
    }
    *ws = next;
    suggestion.state = SuggestionState::Accepted;
    suggestion.decided_by = Some(by);
    suggestion.decided_at = Some(at);
    let changes = ws
        .branch(branch)
        .and_then(|b| changes_after(b, before.seq))
        .map(<[Change]>::to_vec)
        .unwrap_or_default();
    Hub::broadcast_changes(&st, branch, head.seq, &changes);
    broadcast(&st, branch, told(&suggestion)).await?;
    drop(ws);
    Ok(Json(
        json!({ "suggestion": suggestion, "seq": head.seq, "changes": changes }),
    ))
}

/// The Suggestion `raw_id` if `who` may know of it; `404` otherwise, as for one that does
/// not exist.
async fn seen_by(st: &Shared, raw_id: &str, who: MemberId) -> Result<SuggestionRecord, ApiError> {
    let id = parse_id(raw_id)?;
    blocking(st, move |s| s.suggestion(id))
        .await?
        .filter(|s| visible_to(s, who))
        .ok_or(ApiError::NotFound)
}

/// Moves a Suggestion from `from` to `to` and tells the Branch's subscribers.
async fn decide(
    st: &Shared,
    raw_id: &str,
    who: MemberId,
    from: SuggestionState,
    to: SuggestionState,
    by: Option<MemberId>,
) -> Result<Json<Value>, ApiError> {
    let _order = st.hub.suggestion_order.lock().await;
    let id = seen_by(st, raw_id, who).await?.id;
    let decided = by.map(|by| (by, st.clock.now()));
    let moved = blocking(st, move |s| s.decide_suggestion(id, from, to, decided)).await?;
    let suggestion = blocking(st, move |s| s.suggestion(id))
        .await?
        .ok_or(ApiError::NotFound)?;
    if !moved {
        return Err(ApiError::AlreadyDecided);
    }
    broadcast(st, suggestion.branch, told(&suggestion)).await?;
    Ok(Json(json!({ "suggestion": suggestion })))
}

pub async fn reject(
    State(st): State<Shared>,
    MemberOrAdmin(who): MemberOrAdmin,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    decide(
        &st,
        &id,
        who.id(),
        SuggestionState::Pending,
        SuggestionState::Rejected,
        Some(who.id()),
    )
    .await
}

/// Undo of a rejection: a rejected Suggestion becomes pending again.
pub async fn reopen(
    State(st): State<Shared>,
    MemberOrAdmin(who): MemberOrAdmin,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    decide(
        &st,
        &id,
        who.id(),
        SuggestionState::Rejected,
        SuggestionState::Pending,
        None,
    )
    .await
}

/// A held Suggestion's creator shares it with the team (contract §22): `404` unless it is
/// held and theirs, `409 already_decided` unless it is pending.
pub async fn share(
    State(st): State<Shared>,
    MemberOrAdmin(who): MemberOrAdmin,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let _order = st.hub.suggestion_order.lock().await;
    let found = seen_by(&st, &id, who.id()).await?;
    if !found.held {
        return Err(ApiError::NotFound);
    }
    if found.state != SuggestionState::Pending {
        return Err(ApiError::AlreadyDecided);
    }
    let id = found.id;
    if !blocking(&st, move |s| s.share_suggestion(id)).await? {
        return Err(ApiError::AlreadyDecided);
    }
    let suggestion = blocking(&st, move |s| s.suggestion(id))
        .await?
        .ok_or(ApiError::NotFound)?;
    broadcast(&st, suggestion.branch, None).await?;
    Ok(Json(json!({ "suggestion": suggestion })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use infall_core::{Fields, Value as FieldValue};

    fn card(board: &mut Board, title: &str) -> String {
        let entity = EntityId(Uuid::new_v4());
        let mut fields = Fields::new();
        fields.insert("title".into(), FieldValue::Text(title.into()));
        board
            .apply(&Op::Create {
                entity,
                kind: EntityKind::Card,
                fields,
            })
            .unwrap();
        entity.0.to_string()
    }

    fn source(card: &str) -> SourceInput {
        SourceInput {
            card: card.to_string(),
            doi: Some("10.1000/xyz".into()),
            reason: "It is the original derivation.".into(),
            ..SourceInput::default()
        }
    }

    fn stored(draft: &Draft) -> SuggestionRecord {
        SuggestionRecord {
            id: Uuid::new_v4(),
            branch: BranchId(Uuid::new_v4()),
            kind: draft.kind,
            card: draft.card,
            source: draft.source.clone(),
            connection: draft.connection.clone(),
            new_card: draft.new_card.clone(),
            block: draft.block.clone(),
            reason: draft.reason.clone(),
            created_by: MemberId(Uuid::new_v4()),
            model: None,
            created_at: 0,
            state: SuggestionState::Pending,
            decided_by: None,
            decided_at: None,
            held: false,
        }
    }

    #[test]
    fn a_source_draft_is_trimmed_and_keeps_only_what_was_given() {
        let mut b = Board::new();
        let c = card(&mut b, "A");
        let draft = draft_source(
            &b,
            &SourceInput {
                card: format!(" {c} "),
                url: Some(" https://example.org/paper ".into()),
                doi: Some(String::new()),
                title: Some("  A paper ".into()),
                authors: None,
                year: Some("1999".into()),
                reason: "  Because.  ".into(),
                model: Some(" claude ".into()),
            },
        )
        .unwrap();
        assert_eq!(draft.kind, SuggestionKind::Source);
        assert_eq!(draft.card.unwrap().to_string(), c);
        assert_eq!(
            draft.source,
            Some(SuggestedSource {
                url: Some("https://example.org/paper".into()),
                doi: None,
                title: Some("A paper".into()),
                authors: None,
                year: Some("1999".into()),
            })
        );
        assert_eq!(draft.reason, "Because.");
        assert_eq!(draft.model.as_deref(), Some("claude"));
    }

    #[test]
    fn a_source_needs_a_live_card_a_url_or_doi_and_a_reason() {
        let mut b = Board::new();
        let c = card(&mut b, "A");
        let gone = card(&mut b, "Gone");
        b.apply(&Op::Delete {
            entity: EntityId(Uuid::parse_str(&gone).unwrap()),
        })
        .unwrap();
        let bad = |change: &dyn Fn(&mut SourceInput)| {
            let mut input = source(&c);
            change(&mut input);
            draft_source(&b, &input).unwrap_err()
        };
        assert!(bad(&|i| i.card = gone.clone()).contains("no Card"));
        assert!(bad(&|i| i.card = Uuid::new_v4().to_string()).contains("no Card"));
        assert!(bad(&|i| i.card = "nope".into()).contains("no Card"));
        assert!(bad(&|i| i.doi = None).contains("`url` or a `doi`"));
        assert!(bad(&|i| i.doi = Some("  ".into())).contains("`url` or a `doi`"));
        for url in [
            "ftp://example.org/x",
            "example.org",
            "javascript:alert(1)",
            "https://",
            "http:///x",
            "https://exa mple.org",
        ] {
            assert!(
                bad(&|i| i.url = Some(url.into())).contains("http:// or https://"),
                "{url}"
            );
        }
        let long_url = format!("https://example.org/{}", "x".repeat(MAX_URL_CHARS));
        assert!(bad(&|i| i.url = Some(long_url.clone())).contains("at most 2000"));
        assert!(bad(&|i| i.reason = "   ".into()).contains("`reason` is required"));
        assert!(bad(&|i| i.reason = "x".repeat(501)).contains("`reason` may be at most 500"));
        assert!(bad(&|i| i.reason = "a\nb".into()).contains("`reason` must be one line"));
        assert!(bad(&|i| i.title = Some("x".repeat(501))).contains("`title`"));
        assert!(bad(&|i| i.authors = Some("a\u{0007}b".into())).contains("`authors`"));
        assert!(bad(&|i| i.year = Some("x".repeat(501))).contains("`year`"));
        assert!(bad(&|i| i.doi = Some("x".repeat(501))).contains("`doi`"));
        assert!(bad(&|i| i.model = Some("x".repeat(81))).contains("`model` may be at most 80"));
        // The limits themselves are fine.
        let mut input = source(&c);
        input.reason = "é".repeat(500);
        input.title = Some("x".repeat(500));
        input.model = Some("m".repeat(80));
        input.url = Some(format!("HTTPS://e.org/{}", "x".repeat(MAX_URL_CHARS - 14)));
        assert!(draft_source(&b, &input).is_ok());
    }

    #[test]
    fn a_connection_needs_two_different_live_cards_and_a_known_kind() {
        let mut b = Board::new();
        let a = card(&mut b, "A");
        let c = card(&mut b, "B");
        let input = |from: &str, to: &str| ConnectionInput {
            from: from.into(),
            to: to.into(),
            reason: "B refines A.".into(),
            ..ConnectionInput::default()
        };
        let draft = draft_connection(&b, &input(&a, &c)).unwrap();
        let conn = draft.connection.clone().unwrap();
        assert_eq!(
            (
                conn.from.to_string(),
                conn.to.to_string(),
                conn.kind.as_str()
            ),
            (a.clone(), c.clone(), "related")
        );
        assert_eq!(conn.label, None);
        assert_eq!(draft.card, None);

        let mut directed = input(&a, &c);
        directed.kind = Some("directed".into());
        directed.label = Some(" leads to ".into());
        let conn = draft_connection(&b, &directed).unwrap().connection.unwrap();
        assert_eq!(conn.kind, "directed");
        assert_eq!(conn.label.as_deref(), Some("leads to"));

        assert!(
            draft_connection(&b, &input(&a, &a))
                .unwrap_err()
                .contains("two different Cards")
        );
        assert!(
            draft_connection(&b, &input(&a, &Uuid::new_v4().to_string()))
                .unwrap_err()
                .contains("no Card")
        );
        let mut odd = input(&a, &c);
        odd.kind = Some("causes".into());
        assert!(
            draft_connection(&b, &odd)
                .unwrap_err()
                .contains("related, directed or contradicts")
        );
        let mut long = input(&a, &c);
        long.label = Some("x".repeat(501));
        assert!(draft_connection(&b, &long).unwrap_err().contains("`label`"));
        let mut silent = input(&a, &c);
        silent.reason = String::new();
        assert!(
            draft_connection(&b, &silent)
                .unwrap_err()
                .contains("`reason` is required")
        );
    }

    #[test]
    fn the_same_proposal_is_the_same_card_and_doi_or_url_or_the_same_pair_of_cards() {
        let mut b = Board::new();
        let a = card(&mut b, "A");
        let c = card(&mut b, "B");
        let d = card(&mut b, "C");
        let first = stored(&draft_source(&b, &source(&a)).unwrap());

        let mut upper = source(&a);
        upper.doi = Some("10.1000/XYZ".into());
        upper.title = Some("Another title".into());
        assert!(same_proposal(&first, &draft_source(&b, &upper).unwrap()));
        assert!(!same_proposal(
            &first,
            &draft_source(&b, &source(&c)).unwrap()
        ));
        let mut other_doi = source(&a);
        other_doi.doi = Some("10.1000/abc".into());
        assert!(!same_proposal(
            &first,
            &draft_source(&b, &other_doi).unwrap()
        ));

        let mut by_url = source(&a);
        by_url.doi = None;
        by_url.url = Some("https://example.org/p".into());
        let with_url = stored(&draft_source(&b, &by_url).unwrap());
        assert!(!same_proposal(&first, &draft_source(&b, &by_url).unwrap()));
        assert!(same_proposal(
            &with_url,
            &draft_source(&b, &by_url).unwrap()
        ));
        by_url.url = Some("https://example.org/q".into());
        assert!(!same_proposal(
            &with_url,
            &draft_source(&b, &by_url).unwrap()
        ));

        let pair = |from: &str, to: &str, kind: &str| {
            draft_connection(
                &b,
                &ConnectionInput {
                    from: from.into(),
                    to: to.into(),
                    kind: Some(kind.into()),
                    reason: "r".into(),
                    ..ConnectionInput::default()
                },
            )
            .unwrap()
        };
        let link = stored(&pair(&a, &c, "related"));
        assert!(same_proposal(&link, &pair(&a, &c, "directed")));
        assert!(same_proposal(&link, &pair(&c, &a, "related")));
        assert!(!same_proposal(&link, &pair(&a, &d, "related")));
        assert!(!same_proposal(
            &link,
            &draft_source(&b, &source(&a)).unwrap()
        ));
        assert!(!same_proposal(&first, &pair(&a, &c, "related")));
    }

    fn entity(board: &mut Board, kind: EntityKind, fields: &[(&str, FieldValue)]) -> EntityId {
        let entity = EntityId(Uuid::new_v4());
        let fields: Fields = fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        board
            .apply(&Op::Create {
                entity,
                kind,
                fields,
            })
            .unwrap();
        entity
    }

    fn text_block(board: &mut Board, card: &str, body: &str) -> String {
        let card = EntityId(Uuid::parse_str(card).unwrap());
        entity(
            board,
            EntityKind::Block,
            &[
                ("card", FieldValue::Ref(card)),
                ("type", FieldValue::Text("text".into())),
                ("text", FieldValue::Text(body.into())),
            ],
        )
        .0
        .to_string()
    }

    fn new_card(title: &str) -> CardInput {
        CardInput {
            title: title.into(),
            reason: "It is missing.".into(),
            ..CardInput::default()
        }
    }

    fn page_text(card: &str, body: &str) -> BlockInput {
        BlockInput {
            card: card.into(),
            text: body.into(),
            reason: "Clearer.".into(),
            ..BlockInput::default()
        }
    }

    fn delete(board: &mut Board, id: &str) {
        board
            .apply(&Op::Delete {
                entity: EntityId(Uuid::parse_str(id).unwrap()),
            })
            .unwrap();
    }

    #[test]
    fn page_text_keeps_lines_and_tabs_and_refuses_other_control_characters() {
        let clean = |s: &str| clean_page_text("text", Some(s));
        assert_eq!(
            clean("a\r\nb\rc\n\td").unwrap().as_deref(),
            Some("a\nb\nc\n\td")
        );
        // Blank lines before and white space after go; the first line's indentation stays.
        assert_eq!(
            clean("\n \n    code\n\n  ").unwrap().as_deref(),
            Some("    code")
        );
        assert_eq!(clean(" \r\n\t ").unwrap(), None);
        assert_eq!(clean_page_text("text", None).unwrap(), None);
        for bad in [
            "a\u{0}b",
            "bell\u{7}",
            "esc\u{1b}[0m",
            "del\u{7f}",
            "c1\u{85}x",
        ] {
            assert!(
                clean(bad).unwrap_err().contains("line breaks and tabs"),
                "{bad:?}"
            );
        }
        assert_eq!(
            clean(&"é".repeat(20_000)).unwrap().unwrap().chars().count(),
            20_000
        );
        assert!(
            clean(&"é".repeat(20_001))
                .unwrap_err()
                .contains("at most 20000")
        );
        // `\r\n` counts once.
        assert!(clean(&"a\r\n".repeat(9_999)).is_ok());
    }

    #[test]
    fn a_card_draft_names_its_frame_by_id_and_refuses_a_title_already_there() {
        let mut b = Board::new();
        let a = card(&mut b, "Spin glasses");
        let gone = card(&mut b, "Old idea");
        delete(&mut b, &gone);
        let frame = entity(
            &mut b,
            EntityKind::Frame,
            &[("title", FieldValue::Text("Mean field".into()))],
        );
        let draft = draft_card(
            &b,
            &CardInput {
                title: " Parisi ".into(),
                summary: Some(" RSB ".into()),
                status: Some("reading".into()),
                frame: Some("MEAN field".into()),
                text: Some("$q(x)$\r\n".into()),
                related_to: Some(a.clone()),
                reason: "r".into(),
                model: Some("m".into()),
            },
        )
        .unwrap();
        assert_eq!(draft.kind, SuggestionKind::Card);
        assert_eq!(draft.card, None);
        assert_eq!(
            draft.new_card,
            Some(SuggestedCard {
                title: "Parisi".into(),
                summary: Some("RSB".into()),
                status: Some("reading".into()),
                frame: Some(frame.0),
                text: Some("$q(x)$".into()),
                related_to: Some(Uuid::parse_str(&a).unwrap()),
            })
        );
        let err = draft_card(&b, &new_card("  SPIN glasses")).unwrap_err();
        assert!(err.contains(&a), "{err}");
        assert!(
            draft_card(&b, &new_card("Old idea")).is_ok(),
            "a deleted Card's title is free"
        );
        let mut odd = new_card("New");
        odd.status = Some("finished".into());
        assert!(
            draft_card(&b, &odd)
                .unwrap_err()
                .contains("`status` must be one of")
        );
        let mut lost = new_card("New");
        lost.frame = Some("Nowhere".into());
        assert!(
            draft_card(&b, &lost)
                .unwrap_err()
                .contains("no Frame titled")
        );
        let mut far = new_card("New");
        far.related_to = Some(gone.clone());
        assert!(draft_card(&b, &far).unwrap_err().contains("no Card"));
        assert!(
            draft_card(&b, &new_card(" "))
                .unwrap_err()
                .contains("`title` is required")
        );
    }

    #[test]
    fn a_block_draft_rewrites_only_a_live_text_block_of_that_card() {
        let mut b = Board::new();
        let a = card(&mut b, "A");
        let other = card(&mut b, "B");
        let mine = text_block(&mut b, &a, "Old text.");
        let theirs = text_block(&mut b, &other, "B's text.");
        let gone = text_block(&mut b, &a, "Gone.");
        delete(&mut b, &gone);
        let visual = entity(
            &mut b,
            EntityKind::Block,
            &[
                (
                    "card",
                    FieldValue::Ref(EntityId(Uuid::parse_str(&a).unwrap())),
                ),
                ("type", FieldValue::Text("visual".into())),
            ],
        )
        .0
        .to_string();

        let mut rewrite = page_text(&a, "New text.");
        rewrite.replace = Some(mine.clone());
        let draft = draft_block(&b, &rewrite).unwrap();
        assert_eq!(draft.card.unwrap().to_string(), a);
        assert_eq!(
            draft.block,
            Some(SuggestedBlock {
                action: BlockAction::Replace,
                text: "New text.".into(),
                target: Some(Uuid::parse_str(&mine).unwrap()),
                base: Some("Old text.".into()),
            })
        );
        let mut add = page_text(&a, "More.");
        add.after = Some(format!(" {mine} "));
        let added = draft_block(&b, &add).unwrap().block.unwrap();
        assert_eq!(
            (added.action, added.target),
            (BlockAction::Add, Some(Uuid::parse_str(&mine).unwrap()))
        );
        assert_eq!(added.base, None);
        let at_end = draft_block(&b, &page_text(&a, "More."))
            .unwrap()
            .block
            .unwrap();
        assert_eq!(at_end.target, None);

        let refused = |replace: Option<&str>, after: Option<&str>, body: &str| {
            let mut input = page_text(&a, body);
            input.replace = replace.map(str::to_string);
            input.after = after.map(str::to_string);
            draft_block(&b, &input).unwrap_err()
        };
        for id in [&theirs, &gone, &a] {
            assert!(
                refused(Some(id), None, "x").contains("no Block with id"),
                "{id}"
            );
            assert!(
                refused(None, Some(id), "x").contains("no Block with id"),
                "{id}"
            );
        }
        assert!(refused(Some(&visual), None, "x").contains("Only a text Block"));
        assert!(refused(Some(&mine), None, "Old text.").contains("the same as"));
        assert!(refused(Some(&mine), Some(&mine), "x").contains("not both"));
        assert!(refused(None, None, "  ").contains("`text` is required"));
        let lost = page_text(&other, "x");
        delete(&mut b, &other);
        assert!(draft_block(&b, &lost).unwrap_err().contains("no Card"));
    }

    #[test]
    fn the_same_card_is_the_same_title_and_the_same_block_is_the_same_text_at_the_same_place() {
        let mut b = Board::new();
        let a = card(&mut b, "A");
        let block = text_block(&mut b, &a, "Old.");
        let first = stored(&draft_card(&b, &new_card("Parisi")).unwrap());
        let mut other_details = new_card(" PARISI ");
        other_details.summary = Some("Different".into());
        assert!(same_proposal(
            &first,
            &draft_card(&b, &other_details).unwrap()
        ));
        assert!(!same_proposal(
            &first,
            &draft_card(&b, &new_card("Parisi 2")).unwrap()
        ));

        let add = stored(&draft_block(&b, &page_text(&a, "New.")).unwrap());
        assert!(same_proposal(
            &add,
            &draft_block(&b, &page_text(&a, "New.\n")).unwrap()
        ));
        assert!(!same_proposal(
            &add,
            &draft_block(&b, &page_text(&a, "Other.")).unwrap()
        ));
        let mut after = page_text(&a, "New.");
        after.after = Some(block.clone());
        assert!(!same_proposal(&add, &draft_block(&b, &after).unwrap()));
        let mut replace = page_text(&a, "New.");
        replace.replace = Some(block.clone());
        assert!(!same_proposal(&add, &draft_block(&b, &replace).unwrap()));
        assert!(!same_proposal(
            &add,
            &draft_card(&b, &new_card("New.")).unwrap()
        ));
        assert!(!same_proposal(
            &first,
            &draft_block(&b, &page_text(&a, "Parisi")).unwrap()
        ));
    }

    #[test]
    fn staleness_follows_what_each_kind_builds_on() {
        let mut b = Board::new();
        let a = card(&mut b, "A");
        let near = card(&mut b, "Near");
        let frame = entity(
            &mut b,
            EntityKind::Frame,
            &[("title", FieldValue::Text("F".into()))],
        );
        let block = text_block(&mut b, &a, "Old.");
        let after = text_block(&mut b, &a, "Soon gone.");
        let mut related = new_card("New");
        related.related_to = Some(near.clone());
        related.frame = Some("F".into());
        let card_suggestion = stored(&draft_card(&b, &related).unwrap());
        let mut rewrite = page_text(&a, "New.");
        rewrite.replace = Some(block.clone());
        let rewrite = stored(&draft_block(&b, &rewrite).unwrap());
        let mut add = page_text(&a, "New.");
        add.after = Some(after.clone());
        let add = stored(&draft_block(&b, &add).unwrap());
        for s in [&card_suggestion, &rewrite, &add] {
            assert!(!is_stale(&b, s));
        }

        // The Frame and the `after` Block going make nothing stale.
        b.apply(&Op::Delete { entity: frame }).unwrap();
        delete(&mut b, &after);
        assert!(!is_stale(&b, &card_suggestion));
        assert!(!is_stale(&b, &add));

        let set = |b: &mut Board, field: &str, value: FieldValue| {
            b.apply(&Op::Set {
                entity: EntityId(Uuid::parse_str(&block).unwrap()),
                field: field.into(),
                value,
            })
            .unwrap();
        };
        set(&mut b, "text", FieldValue::Text("Changed.".into()));
        assert!(is_stale(&b, &rewrite));
        assert!(!is_stale(&b, &add), "only a rewrite depends on the text");
        set(&mut b, "text", FieldValue::Text("Old.".into()));
        set(&mut b, "type", FieldValue::Null);
        assert!(!is_stale(&b, &rewrite), "an unset type is text");
        set(&mut b, "type", FieldValue::Text("run".into()));
        assert!(is_stale(&b, &rewrite));
        set(&mut b, "type", FieldValue::Text("text".into()));
        let elsewhere = EntityId(Uuid::parse_str(&near).unwrap());
        set(&mut b, "card", FieldValue::Ref(elsewhere));
        assert!(is_stale(&b, &rewrite));
        set(
            &mut b,
            "card",
            FieldValue::Ref(EntityId(Uuid::parse_str(&a).unwrap())),
        );
        assert!(!is_stale(&b, &rewrite));
        delete(&mut b, &block);
        assert!(is_stale(&b, &rewrite));

        delete(&mut b, &near);
        assert!(is_stale(&b, &card_suggestion));
        delete(&mut b, &a);
        assert!(is_stale(&b, &add));
    }
}
