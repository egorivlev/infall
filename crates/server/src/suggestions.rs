//! Suggestions (contract §12, §21): what an AI proposes through the tool layer, and a Member
//! accepts, rejects or reopens. Not Research Content, not versioned; never for Guests.
//!
//! There is no HTTP route that creates one: `propose` is called only by the tools.

use std::collections::HashSet;

use axum::Json;
use axum::extract::{Path, State};
use infall_core::{
    Board, BranchId, Change, EntityId, EntityKind, MemberId, Op, Value as FieldValue, Workspace,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OwnedRwLockReadGuard;
use uuid::Uuid;

use crate::app::{Shared, blocking, in_order, to_its_end};
use crate::auth::{MemberOrAdmin, SignedIn};
use crate::boards::{CheckedOps, changes_after, rejected};
use crate::error::{ApiError, ApiJson, ApiQuery};
use crate::live::Hub;
use crate::store::{
    BlockAction, GroupCard, GroupConnection, GroupEnd, SuggestedBlock, SuggestedCard,
    SuggestedConnection, SuggestedGroup, SuggestedSource, SuggestedVisual, SuggestionKind,
    SuggestionRecord, SuggestionState, WireConnection,
};
use crate::tools::{block_type, live_card, live_frame, reference, same_title, shown, text};

/// The most ops accepting one Suggestion may carry; a group takes `MAX_GROUP_ACCEPT_OPS`.
pub const MAX_ACCEPT_OPS: usize = 20;
/// The request body limit of `POST /api/suggestions/{id}/accept`: room for the ops of a
/// whole group (contract §23).
pub const ACCEPT_BODY_LIMIT: usize = 4 * 1024 * 1024;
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
/// The most ops accepting a group Suggestion may take (contract §23).
pub const MAX_GROUP_ACCEPT_OPS: usize = 200;
/// The most new Cards one group may propose.
pub const MAX_GROUP_CARDS: usize = 30;
/// The most Connections one group may propose.
pub const MAX_GROUP_CONNECTIONS: usize = 60;
/// The most Visuals one Card of a group may carry.
pub const MAX_VISUALS_PER_CARD: usize = 3;
/// The most characters of a Visual's source.
pub const MAX_VISUAL_SOURCE_CHARS: usize = 50_000;
/// The most characters of all the text of one group together.
pub const MAX_GROUP_TEXT_CHARS: usize = 400_000;
/// The most characters of a group Card's `key`.
const MAX_KEY_CHARS: usize = 40;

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
/// With `visual` the Block is a Visual: `text` is empty and `replace` absent (contract §23).
#[derive(Debug, Clone, Default)]
pub struct BlockInput {
    pub card: String,
    pub text: String,
    pub replace: Option<String>,
    pub after: Option<String>,
    pub visual: Option<VisualInput>,
    pub reason: String,
    pub model: Option<String>,
}

/// A proposed Visual, as sent: an optional caption and its HTML/JavaScript source.
#[derive(Debug, Clone, Default)]
pub struct VisualInput {
    pub title: Option<String>,
    pub source: String,
}

/// One new Card of `suggest_group`, as sent.
#[derive(Debug, Clone, Default)]
pub struct GroupCardInput {
    pub key: String,
    pub title: String,
    pub summary: Option<String>,
    pub status: Option<String>,
    pub text: Option<String>,
    pub visuals: Vec<VisualInput>,
}

/// One Connection of `suggest_group`, as sent: each end a key of the group or a Card id.
#[derive(Debug, Clone, Default)]
pub struct GroupConnectionInput {
    pub from: String,
    pub to: String,
    pub kind: Option<String>,
    pub label: Option<String>,
}

/// What `suggest_group` was called with, as sent. `frame` is a Frame's title.
#[derive(Debug, Clone, Default)]
pub struct GroupInput {
    pub frame: Option<String>,
    pub new_frame: Option<String>,
    pub cards: Vec<GroupCardInput>,
    pub connections: Vec<GroupConnectionInput>,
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
    pub group: Option<SuggestedGroup>,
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
    clean_lines(name, value, MAX_PAGE_TEXT_CHARS)
}

/// Text that may span lines, as `clean_page_text`, with at most `max` characters: also a
/// Visual's source (contract §23).
fn clean_lines(name: &str, value: Option<&str>, max: usize) -> Result<Option<String>, String> {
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
    if body.chars().count() > max {
        return Err(format!("`{name}` may be at most {max} characters."));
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
        group: None,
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
    let kind = connection_kind("kind", input.kind.as_deref())?;
    Ok(Draft {
        kind: SuggestionKind::Connection,
        card: None,
        source: None,
        connection: Some(SuggestedConnection {
            from: from.0,
            to: to.0,
            kind,
            label: clean("label", input.label.as_deref(), MAX_TEXT_CHARS)?,
        }),
        new_card: None,
        block: None,
        group: None,
        reason: clean_reason(&input.reason)?,
        model: clean("model", input.model.as_deref(), MAX_MODEL_CHARS)?,
    })
}

/// A Card's `status`, one of `CARD_STATUSES`; empty counts as absent.
fn card_status(name: &str, value: Option<&str>) -> Result<Option<String>, String> {
    match given(value) {
        None => Ok(None),
        Some(st) => CARD_STATUSES
            .iter()
            .find(|known| **known == st)
            .map(|known| Some(known.to_string()))
            .ok_or_else(|| {
                format!(
                    "`{name}` must be one of idea, reading, understood, open_question or dead_end, not \"{}\".",
                    shown(st)
                )
            }),
    }
}

/// A Connection's `kind`, one of `CONNECTION_KINDS`; absent or empty: `related`.
fn connection_kind(name: &str, value: Option<&str>) -> Result<String, String> {
    match given(value) {
        None => Ok("related".to_string()),
        Some(k) => CONNECTION_KINDS
            .iter()
            .find(|known| **known == k)
            .map(|known| known.to_string())
            .ok_or_else(|| {
                format!(
                    "`{name}` must be one of related, directed or contradicts, not \"{}\".",
                    shown(k)
                )
            }),
    }
}

/// The live Card on the Board whose title is `title` (trimmed, ignoring case), refused in a
/// sentence naming its id.
fn title_free(board: &Board, title: &str) -> Result<(), String> {
    let clash = board.entities().find(|(_, e)| {
        e.kind == EntityKind::Card && !e.deleted && same_title(text(e, "title"), title)
    });
    match clash {
        Some((id, e)) => Err(format!(
            "A Card titled \"{}\" is already on this Branch (id {}). Suggest Page text, a Source or a Connection for it instead.",
            shown(text(e, "title").trim()),
            id.0
        )),
        None => Ok(()),
    }
}

/// Checks a new Card proposal against the Board at the Branch head (contract §21).
pub fn draft_card(board: &Board, input: &CardInput) -> Result<Draft, String> {
    let title = clean("title", Some(&input.title), MAX_TEXT_CHARS)?
        .ok_or_else(|| "`title` is required: the title of the new Card.".to_string())?;
    title_free(board, &title)?;
    let summary = clean("summary", input.summary.as_deref(), MAX_TEXT_CHARS)?;
    let status = card_status("status", input.status.as_deref())?;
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
        group: None,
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
    if let Some(visual) = &input.visual {
        return draft_visual_block(board, card, input, visual);
    }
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
                block_type: None,
                title: None,
            }
        }
        (None, after) => SuggestedBlock {
            action: BlockAction::Add,
            text: body,
            target: after
                .map(|raw| block_of(board, card, raw).map(|(id, _)| id.0))
                .transpose()?,
            base: None,
            block_type: None,
            title: None,
        },
    };
    Ok(Draft {
        kind: SuggestionKind::Block,
        card: Some(card.0),
        source: None,
        connection: None,
        new_card: None,
        block: Some(block),
        group: None,
        reason: clean_reason(&input.reason)?,
        model: clean("model", input.model.as_deref(), MAX_MODEL_CHARS)?,
    })
}

/// A proposed Visual: an added Block, never a replacement (contract §23).
fn draft_visual_block(
    board: &Board,
    card: EntityId,
    input: &BlockInput,
    visual: &VisualInput,
) -> Result<Draft, String> {
    if given(input.replace.as_deref()).is_some() {
        return Err(
            "A Visual can only be added, not replace a Block: leave out `replace`.".to_string(),
        );
    }
    if !input.text.trim().is_empty() {
        return Err(
            "Give `text` or `visual`, not both: a Visual's HTML goes in `visual.source`."
                .to_string(),
        );
    }
    let visual = clean_visual("visual", visual)?;
    let block = SuggestedBlock {
        action: BlockAction::Add,
        text: visual.source,
        target: given(input.after.as_deref())
            .map(|raw| block_of(board, card, raw).map(|(id, _)| id.0))
            .transpose()?,
        base: None,
        block_type: Some("visual".to_string()),
        title: visual.title,
    };
    Ok(Draft {
        kind: SuggestionKind::Block,
        card: Some(card.0),
        source: None,
        connection: None,
        new_card: None,
        block: Some(block),
        group: None,
        reason: clean_reason(&input.reason)?,
        model: clean("model", input.model.as_deref(), MAX_MODEL_CHARS)?,
    })
}

/// A Visual's caption and source, checked; `name` is the argument it came in.
fn clean_visual(name: &str, visual: &VisualInput) -> Result<SuggestedVisual, String> {
    let source = clean_lines(
        &format!("{name}.source"),
        Some(&visual.source),
        MAX_VISUAL_SOURCE_CHARS,
    )?
    .ok_or_else(|| format!("`{name}.source` is required: the HTML/JavaScript of the Visual."))?;
    Ok(SuggestedVisual {
        title: clean(
            &format!("{name}.title"),
            visual.title.as_deref(),
            MAX_TEXT_CHARS,
        )?,
        source,
    })
}

/// Whether a group Card's key is 1–40 of a–z, 0–9, `-` and `_`.
fn is_key(key: &str) -> bool {
    (1..=MAX_KEY_CHARS).contains(&key.chars().count())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// How many ops accepting all of a group takes (contract §23): one per new Frame, Card,
/// text Block, Visual and Connection, and two more with `frame` for growing that Frame.
pub fn group_accept_ops(g: &SuggestedGroup) -> usize {
    let frame = if g.frame.is_some() { 2 } else { 0 };
    let new_frame = usize::from(g.new_frame.is_some());
    let cards: usize = g
        .cards
        .iter()
        .map(|c| 1 + usize::from(c.text.is_some()) + c.visuals.len())
        .sum();
    frame + new_frame + cards + g.connections.len()
}

/// How many characters of text a group holds: every title, summary, text, source and label.
fn group_text_chars(g: &SuggestedGroup) -> usize {
    let count = |t: Option<&String>| t.map_or(0, |t| t.chars().count());
    let cards: usize = g
        .cards
        .iter()
        .map(|c| {
            c.title.chars().count()
                + count(c.summary.as_ref())
                + count(c.text.as_ref())
                + c.visuals
                    .iter()
                    .map(|v| count(v.title.as_ref()) + v.source.chars().count())
                    .sum::<usize>()
        })
        .sum();
    let labels: usize = g.connections.iter().map(|c| count(c.label.as_ref())).sum();
    count(g.new_frame.as_ref()) + cards + labels
}

/// One end of a group's Connection: a key of the group, else a live Card's id.
fn group_end(board: &Board, keys: &[String], name: &str, raw: &str) -> Result<GroupEnd, String> {
    let raw = raw.trim();
    if keys.iter().any(|k| k == raw) {
        return Ok(GroupEnd::Key(raw.to_string()));
    }
    live_card(board, raw).map(|id| GroupEnd::Card(id.0)).map_err(|_| {
        format!(
            "`{name}` is \"{}\", which is neither a key of a Card in this group nor the id of a Card on this Branch. Use list_cards to find Card ids.",
            shown(raw)
        )
    })
}

/// Checks a group proposal against the Board at the Branch head (contract §23).
pub fn draft_group(board: &Board, input: &GroupInput) -> Result<Draft, String> {
    let frame = given(input.frame.as_deref());
    let new_frame = clean("new_frame", input.new_frame.as_deref(), MAX_TEXT_CHARS)?;
    if frame.is_some() && new_frame.is_some() {
        return Err("Give `frame` or `new_frame`, not both.".to_string());
    }
    let frame = frame.map(|title| live_frame(board, title)).transpose()?;
    if let Some(title) = &new_frame
        && let Some((_, f)) = board.entities().find(|(_, e)| {
            e.kind == EntityKind::Frame && !e.deleted && same_title(text(e, "title"), title)
        })
    {
        return Err(format!(
            "A Frame titled \"{}\" is already on this Branch: use `frame` to put the Cards inside it.",
            shown(text(f, "title").trim())
        ));
    }

    if input.cards.is_empty() || input.cards.len() > MAX_GROUP_CARDS {
        return Err(format!(
            "A group proposes 1 to {MAX_GROUP_CARDS} new Cards in `cards`, not {}.",
            input.cards.len()
        ));
    }
    let mut cards: Vec<GroupCard> = Vec::with_capacity(input.cards.len());
    for (i, c) in input.cards.iter().enumerate() {
        let key = c.key.trim();
        if !is_key(key) {
            return Err(format!(
                "`cards[{i}].key` must be 1 to {MAX_KEY_CHARS} of a–z, 0–9, - and _, not \"{}\".",
                shown(key)
            ));
        }
        // A key is tried before a Card id when a Connection's end is read, so one that is
        // an id could hide a live Card.
        if Uuid::parse_str(key).is_ok() {
            return Err(format!(
                "`cards[{i}].key` is \"{key}\", which is written like a Card id: give the new Card a short name of your own, such as \"decoherence\"."
            ));
        }
        if cards.iter().any(|other| other.key == key) {
            return Err(format!(
                "Two Cards of this group have the key \"{key}\": each key names one Card."
            ));
        }
        let title = clean(&format!("cards[{i}].title"), Some(&c.title), MAX_TEXT_CHARS)?
            .ok_or_else(|| format!("`cards[{i}].title` is required: the title of the new Card."))?;
        if let Some(other) = cards.iter().find(|other| same_title(&other.title, &title)) {
            return Err(format!(
                "Two Cards of this group have the title \"{}\" (keys {} and {key}): each title must differ.",
                shown(&title),
                other.key
            ));
        }
        title_free(board, &title)?;
        if c.visuals.len() > MAX_VISUALS_PER_CARD {
            return Err(format!(
                "A Card may carry at most {MAX_VISUALS_PER_CARD} Visuals; `cards[{i}].visuals` has {}.",
                c.visuals.len()
            ));
        }
        let visuals = c
            .visuals
            .iter()
            .enumerate()
            .map(|(j, v)| clean_visual(&format!("cards[{i}].visuals[{j}]"), v))
            .collect::<Result<_, _>>()?;
        cards.push(GroupCard {
            key: key.to_string(),
            title,
            summary: clean(
                &format!("cards[{i}].summary"),
                c.summary.as_deref(),
                MAX_TEXT_CHARS,
            )?,
            status: card_status(&format!("cards[{i}].status"), c.status.as_deref())?,
            text: clean_page_text(&format!("cards[{i}].text"), c.text.as_deref())?,
            visuals,
        });
    }

    if input.connections.len() > MAX_GROUP_CONNECTIONS {
        return Err(format!(
            "A group proposes at most {MAX_GROUP_CONNECTIONS} Connections; `connections` has {}.",
            input.connections.len()
        ));
    }
    let keys: Vec<String> = cards.iter().map(|c| c.key.clone()).collect();
    let mut connections: Vec<GroupConnection> = Vec::with_capacity(input.connections.len());
    for (i, c) in input.connections.iter().enumerate() {
        let from = group_end(board, &keys, &format!("connections[{i}].from"), &c.from)?;
        let to = group_end(board, &keys, &format!("connections[{i}].to"), &c.to)?;
        if !matches!(from, GroupEnd::Key(_)) && !matches!(to, GroupEnd::Key(_)) {
            return Err(format!(
                "`connections[{i}]` joins two Cards already on the Board: at least one end must be the key of a new Card. Use suggest_connection for the other."
            ));
        }
        if from == to {
            return Err(format!("`connections[{i}]` must join two different Cards."));
        }
        if connections
            .iter()
            .any(|o| (o.from == from && o.to == to) || (o.from == to && o.to == from))
        {
            return Err(format!(
                "`connections[{i}]` joins the same two Cards as an earlier Connection: no two Cards may be joined twice in one group."
            ));
        }
        connections.push(GroupConnection {
            from,
            to,
            kind: connection_kind(&format!("connections[{i}].kind"), c.kind.as_deref())?,
            label: clean(
                &format!("connections[{i}].label"),
                c.label.as_deref(),
                MAX_TEXT_CHARS,
            )?,
        });
    }

    let group = SuggestedGroup {
        frame: frame.map(|f| f.0),
        new_frame,
        cards,
        connections,
    };
    let chars = group_text_chars(&group);
    if chars > MAX_GROUP_TEXT_CHARS {
        return Err(format!(
            "This group holds {chars} characters of text, more than {MAX_GROUP_TEXT_CHARS}. Split it into several smaller groups."
        ));
    }
    let ops = group_accept_ops(&group);
    if ops > MAX_GROUP_ACCEPT_OPS {
        return Err(format!(
            "Accepting this group would take {ops} operations, more than {MAX_GROUP_ACCEPT_OPS}. Split it into several smaller groups."
        ));
    }
    Ok(Draft {
        kind: SuggestionKind::Group,
        card: None,
        source: None,
        connection: None,
        new_card: None,
        block: None,
        group: Some(group),
        reason: clean_reason(&input.reason)?,
        model: clean("model", input.model.as_deref(), MAX_MODEL_CHARS)?,
    })
}

/// Whether `existing` (a Suggestion of the same Branch) proposes the same thing as
/// `draft`: the same Card and the same doi or url; the same two Cards in either
/// direction; a new Card of the same title; the same Page text or Visual at the same place;
/// or a group with the same `new_frame` and the same set of Card titles (contract §23).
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
                && a.block_type == b.block_type
                && a.title == b.title
        }
        SuggestionKind::Group => {
            let (Some(a), Some(b)) = (&existing.group, &draft.group) else {
                return false;
            };
            let titles = |g: &SuggestedGroup| {
                g.cards
                    .iter()
                    .map(|c| c.title.trim().to_lowercase())
                    .collect::<std::collections::BTreeSet<_>>()
            };
            let same_frame = match (&a.new_frame, &b.new_frame) {
                (None, None) => true,
                (Some(x), Some(y)) => same_title(x, y),
                _ => false,
            };
            same_frame && titles(a) == titles(b)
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
        // A group's Connections to live Cards are checked when it is accepted (§23).
        SuggestionKind::Source | SuggestionKind::Connection | SuggestionKind::Group => false,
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

/// Whether the ops accepting a group refer to an entity that is not live at the head and
/// is not created by an earlier op of the same ops (contract §23): by a `Ref` value, or as
/// what a `Set`, `Delete` or `Undelete` changes. Which parts of the group they carry is not
/// checked: leaving parts out is the Member's choice.
fn refers_to_gone(board: &Board, ops: &[Op]) -> bool {
    let live = |id: &EntityId| board.get(*id).is_some_and(|e| !e.deleted);
    let as_ref = |v: &FieldValue| match v {
        FieldValue::Ref(id) => Some(*id),
        _ => None,
    };
    let mut created: HashSet<EntityId> = HashSet::new();
    for op in ops {
        let referred: Vec<EntityId> = match op {
            Op::Create { fields, .. } => fields.values().filter_map(as_ref).collect(),
            Op::Set { entity, value, .. } => {
                std::iter::once(*entity).chain(as_ref(value)).collect()
            }
            Op::Delete { entity } | Op::Undelete { entity } => vec![*entity],
        };
        if referred.iter().any(|id| !live(id) && !created.contains(id)) {
            return true;
        }
        if let Op::Create { entity, .. } = op {
            created.insert(*entity);
        }
    }
    false
}

/// Whether `who` may know of the Suggestion: every one that is not held, and their own
/// held ones (contract §22). For everyone else a held one does not exist.
pub fn visible_to(s: &SuggestionRecord, who: MemberId) -> bool {
    !s.held || s.created_by == who
}

/// One Card of a group's outline: what the list shows of it.
#[derive(Serialize)]
struct OutlineCard<'a> {
    key: &'a str,
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'a str>,
}

/// A group as the list carries it (contract §23): without any Card's summary, text or
/// Visuals, which `GET /api/suggestions/{id}` gives.
#[derive(Serialize)]
struct GroupOutline<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    frame: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_frame: Option<&'a str>,
    cards: Vec<OutlineCard<'a>>,
    connections: Vec<WireConnection<'a>>,
}

/// A Suggestion as the list and `suggestions` frames carry it: in full, except that a
/// group's `group` is replaced by its `group_outline` (contract §23).
pub fn listed_json(s: &SuggestionRecord) -> Value {
    let mut listed = json!(s);
    if let (Some(g), Some(fields)) = (&s.group, listed.as_object_mut()) {
        fields.remove("group");
        let outline = GroupOutline {
            frame: g.frame,
            new_frame: g.new_frame.as_deref(),
            cards: g
                .cards
                .iter()
                .map(|c| OutlineCard {
                    key: &c.key,
                    title: &c.title,
                    status: c.status.as_deref(),
                })
                .collect(),
            connections: g.connections.iter().map(WireConnection::from).collect(),
        };
        fields.insert("group_outline".to_string(), json!(outline));
    }
    listed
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
/// `ws` is the caller's read guard: holding it until the Suggestion is stored means the Board
/// the draft was checked against is still the head then. Storing it and telling the others
/// run `to_its_end`.
pub async fn propose(
    st: &Shared,
    ws: OwnedRwLockReadGuard<Workspace>,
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
    let own = st.clone();
    to_its_end(st, async move {
        let (st, _head) = (&own, ws);
        let _order = in_order(st, &st.hub.suggestion_order).await?;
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
            group: draft.group,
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
    })
    .await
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
    let suggestions: Vec<Value> = listed_for(&st, branch, who.id())
        .await?
        .iter()
        .map(listed_json)
        .collect();
    Ok(Json(json!({ "suggestions": suggestions })))
}

/// One Suggestion in full, a group's content included (contract §23); `404` for one the
/// caller may not know of (§22).
pub async fn get_suggestion(
    State(st): State<Shared>,
    MemberOrAdmin(who): MemberOrAdmin,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let suggestion = seen_by(&st, &id, who.id()).await?;
    Ok(Json(json!({ "suggestion": suggestion })))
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
    // No kind takes more; the limit of this one's kind is checked once it is read.
    let sent = body.ops.len();
    if sent == 0 || sent > MAX_GROUP_ACCEPT_OPS {
        return Err(ApiError::BadRequest(format!(
            "Send between 1 and {MAX_GROUP_ACCEPT_OPS} ops."
        )));
    }
    // The same checks as `post_ops`: these ops are built by the client.
    let ops = CheckedOps::new(body.ops, who.id())?;
    to_its_end(&st, accept_checked(st.clone(), who, id, sent, ops)).await
}

/// The part of `accept` that runs to its end: `ops` (`sent` of them) have passed the checks
/// that need no Workspace. As in `write_content`, the write lock is held through persisting
/// and broadcasting, and memory follows the save at once.
async fn accept_checked(
    st: Shared,
    who: SignedIn,
    id: Uuid,
    sent: usize,
    ops: CheckedOps,
) -> Result<Json<Value>, ApiError> {
    let mut ws = st.workspace.write().await;
    let _order = in_order(&st, &st.hub.suggestion_order).await?;
    let mut suggestion = blocking(&st, move |s| s.suggestion(id))
        .await?
        .filter(|s| visible_to(s, who.id()))
        .ok_or(ApiError::NotFound)?;
    let most = match suggestion.kind {
        SuggestionKind::Group => MAX_GROUP_ACCEPT_OPS,
        _ => MAX_ACCEPT_OPS,
    };
    if sent > most {
        return Err(ApiError::BadRequest(format!(
            "Send between 1 and {most} ops."
        )));
    }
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
    if suggestion.kind == SuggestionKind::Group && refers_to_gone(&board, &ops) {
        return Err(ApiError::SuggestionStale);
    }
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
    // It is accepted, whether or not the others can be sent the list that says so.
    if let Err(e) = broadcast(&st, branch, told(&suggestion)).await {
        tracing::warn!("the Suggestions could not be sent after one was accepted: {e}");
    }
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
    raw_id: String,
    who: MemberId,
    from: SuggestionState,
    to: SuggestionState,
    by: Option<MemberId>,
) -> Result<Json<Value>, ApiError> {
    let own = st.clone();
    to_its_end(st, async move {
        let st = own;
        let _order = in_order(&st, &st.hub.suggestion_order).await?;
        let id = seen_by(&st, &raw_id, who).await?.id;
        let decided = by.map(|by| (by, st.clock.now()));
        let moved = blocking(&st, move |s| s.decide_suggestion(id, from, to, decided)).await?;
        let suggestion = blocking(&st, move |s| s.suggestion(id))
            .await?
            .ok_or(ApiError::NotFound)?;
        if !moved {
            return Err(ApiError::AlreadyDecided);
        }
        broadcast(&st, suggestion.branch, told(&suggestion)).await?;
        Ok(Json(json!({ "suggestion": suggestion })))
    })
    .await
}

pub async fn reject(
    State(st): State<Shared>,
    MemberOrAdmin(who): MemberOrAdmin,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    decide(
        &st,
        id,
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
        id,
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
    let own = st.clone();
    to_its_end(&st, async move {
        let st = own;
        let _order = in_order(&st, &st.hub.suggestion_order).await?;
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
    })
    .await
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
            group: draft.group.clone(),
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
                block_type: None,
                title: None,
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

    fn group_card(key: &str, title: &str) -> GroupCardInput {
        GroupCardInput {
            key: key.into(),
            title: title.into(),
            ..GroupCardInput::default()
        }
    }

    fn link(from: &str, to: &str) -> GroupConnectionInput {
        GroupConnectionInput {
            from: from.into(),
            to: to.into(),
            ..GroupConnectionInput::default()
        }
    }

    fn group(cards: Vec<GroupCardInput>, connections: Vec<GroupConnectionInput>) -> GroupInput {
        GroupInput {
            cards,
            connections,
            reason: "They belong together.".into(),
            ..GroupInput::default()
        }
    }

    fn many(n: usize) -> Vec<GroupCardInput> {
        (0..n)
            .map(|i| group_card(&format!("k{i}"), &format!("Card {i}")))
            .collect()
    }

    #[test]
    fn a_group_draft_resolves_keys_and_card_ids() {
        let mut b = Board::new();
        let c = card(&mut b, "Existing");
        let mut directed = link("b", &format!(" {c} "));
        directed.kind = Some("directed".into());
        directed.label = Some(" leads to ".into());
        let mut first = group_card("a", " Alpha ");
        first.summary = Some(" first ".into());
        first.status = Some("reading".into());
        first.text = Some("$x$\r\n".into());
        first.visuals = vec![VisualInput {
            title: Some(" Plot ".into()),
            source: "<p>hi</p>\r\n".into(),
        }];
        let draft = draft_group(
            &b,
            &group(
                vec![first, group_card("b", "Beta")],
                vec![link("a", "b"), directed],
            ),
        )
        .unwrap();
        assert_eq!(draft.kind, SuggestionKind::Group);
        assert_eq!(draft.card, None);
        let g = draft.group.unwrap();
        assert_eq!((g.frame, g.new_frame.as_deref()), (None, None));
        assert_eq!(
            g.cards[0],
            GroupCard {
                key: "a".into(),
                title: "Alpha".into(),
                summary: Some("first".into()),
                status: Some("reading".into()),
                text: Some("$x$".into()),
                visuals: vec![SuggestedVisual {
                    title: Some("Plot".into()),
                    source: "<p>hi</p>".into(),
                }],
            }
        );
        assert_eq!(
            g.connections,
            vec![
                GroupConnection {
                    from: GroupEnd::Key("a".into()),
                    to: GroupEnd::Key("b".into()),
                    kind: "related".into(),
                    label: None,
                },
                GroupConnection {
                    from: GroupEnd::Key("b".into()),
                    to: GroupEnd::Card(Uuid::parse_str(&c).unwrap()),
                    kind: "directed".into(),
                    label: Some("leads to".into()),
                },
            ]
        );
        assert_eq!(group_accept_ops(&g), 2 + 1 + 1 + 2);
    }

    #[test]
    fn a_group_needs_one_to_thirty_cards_with_unique_keys_and_titles() {
        let b = Board::new();
        let refused = |cards: Vec<GroupCardInput>| draft_group(&b, &group(cards, vec![]));
        assert!(refused(vec![]).unwrap_err().contains("Card"));
        assert!(refused(many(31)).unwrap_err().contains("30"));
        assert!(refused(many(30)).is_ok());
        assert!(
            refused(vec![group_card("a", "One"), group_card("a", "Two")])
                .unwrap_err()
                .contains("key")
        );
        assert!(
            refused(vec![group_card("a", "One"), group_card("b", " ONE ")])
                .unwrap_err()
                .contains("title")
        );
        for key in ["A b", "", "a.b", &"k".repeat(41)] {
            assert!(
                refused(vec![group_card(key, "One")])
                    .unwrap_err()
                    .contains("key"),
                "{key:?}"
            );
        }
        assert!(refused(vec![group_card(&"k".repeat(40), "One")]).is_ok());
        let mut odd = group_card("a", "One");
        odd.status = Some("done".into());
        assert!(refused(vec![odd]).unwrap_err().contains("status"));
        let mut crowded = group_card("a", "One");
        crowded.visuals = (0..4)
            .map(|_| VisualInput {
                title: None,
                source: "<p>x</p>".into(),
            })
            .collect();
        assert!(refused(vec![crowded]).unwrap_err().contains("Visual"));
        let mut empty = group_card("a", "One");
        empty.visuals = vec![VisualInput {
            title: None,
            source: " \n ".into(),
        }];
        assert!(refused(vec![empty]).unwrap_err().contains("source"));
        let mut huge = group_card("a", "One");
        huge.visuals = vec![VisualInput {
            title: None,
            source: "x".repeat(MAX_VISUAL_SOURCE_CHARS + 1),
        }];
        assert!(refused(vec![huge]).unwrap_err().contains("50000"));
        let mut bell = group_card("a", "One");
        bell.visuals = vec![VisualInput {
            title: None,
            source: "a\u{7}".into(),
        }];
        assert!(refused(vec![bell]).unwrap_err().contains("control"));
        let mut silent = group(many(1), vec![]);
        silent.reason = " ".into();
        assert!(draft_group(&b, &silent).unwrap_err().contains("`reason`"));
    }

    #[test]
    fn a_group_key_may_not_be_a_card_id() {
        let mut b = Board::new();
        let live = card(&mut b, "Live");
        let simple = Uuid::new_v4().simple().to_string();
        for key in [live, Uuid::new_v4().to_string(), simple] {
            let refused = draft_group(&b, &group(vec![group_card(&key, "One")], vec![]));
            let sentence = refused.unwrap_err();
            assert!(sentence.contains("`cards[0].key`"), "{sentence}");
            assert!(sentence.contains("id"), "{sentence}");
        }
        // A key that only looks a little like an id is fine.
        let fine = draft_group(&b, &group(vec![group_card("abc-123", "One")], vec![]));
        assert!(fine.is_ok());
    }

    #[test]
    fn a_group_refuses_a_title_already_on_the_board_naming_that_card() {
        let mut b = Board::new();
        let c = card(&mut b, "Spin glasses");
        let gone = card(&mut b, "Old idea");
        delete(&mut b, &gone);
        let err = draft_group(
            &b,
            &group(
                vec![group_card("a", "New"), group_card("b", " SPIN GLASSES ")],
                vec![],
            ),
        )
        .unwrap_err();
        assert!(err.contains(&c), "{err}");
        assert!(draft_group(&b, &group(vec![group_card("a", "Old idea")], vec![])).is_ok());
    }

    #[test]
    fn a_connection_needs_a_new_end_and_two_different_ends() {
        let mut b = Board::new();
        let c = card(&mut b, "C");
        let d = card(&mut b, "D");
        let refused = |connections: Vec<GroupConnectionInput>| {
            draft_group(
                &b,
                &group(
                    vec![group_card("a", "A"), group_card("b", "B")],
                    connections,
                ),
            )
            .unwrap_err()
        };
        assert!(refused(vec![link(&c, &c)]).contains("key"));
        assert!(refused(vec![link(&c, &d)]).contains("key"));
        assert!(refused(vec![link("a", "a")]).contains("different"));
        assert!(refused(vec![link("a", "zz")]).contains("zz"));
        assert!(refused(vec![link("a", "b"), link("a", "b")]).contains("twice"));
        assert!(refused(vec![link("a", "b"), link("b", "a")]).contains("twice"));
        assert!(refused(vec![link(&c, "a"), link("a", &c)]).contains("twice"));
        let mut odd = link("a", "b");
        odd.kind = Some("causes".into());
        assert!(refused(vec![odd]).contains("related, directed or contradicts"));
        let mut long = link("a", "b");
        long.label = Some("x".repeat(501));
        assert!(refused(vec![long]).contains("label"));
        let too_many = (0..61).map(|_| link("a", "b")).collect();
        assert!(refused(too_many).contains("60"));
    }

    #[test]
    fn frame_names_a_live_frame_and_new_frame_a_title_not_taken() {
        let mut b = Board::new();
        let frame = entity(
            &mut b,
            EntityKind::Frame,
            &[("title", FieldValue::Text("Mean field".into()))],
        );
        let mut inside = group(many(1), vec![]);
        inside.frame = Some(" MEAN FIELD ".into());
        let g = draft_group(&b, &inside).unwrap().group.unwrap();
        assert_eq!((g.frame, g.new_frame.clone()), (Some(frame.0), None));
        assert_eq!(group_accept_ops(&g), 1 + 2);

        let mut lost = group(many(1), vec![]);
        lost.frame = Some("Nowhere".into());
        assert!(draft_group(&b, &lost).unwrap_err().contains("Frame"));

        let mut taken = group(many(1), vec![]);
        taken.new_frame = Some(" mean field".into());
        assert!(draft_group(&b, &taken).unwrap_err().contains("`frame`"));

        let mut fresh = group(many(1), vec![]);
        fresh.new_frame = Some(" Decoherence ".into());
        let g = draft_group(&b, &fresh).unwrap().group.unwrap();
        assert_eq!(
            (g.frame, g.new_frame.as_deref()),
            (None, Some("Decoherence"))
        );
        assert_eq!(group_accept_ops(&g), 1 + 1);

        let mut both = group(many(1), vec![]);
        both.frame = Some("Mean field".into());
        both.new_frame = Some("Decoherence".into());
        assert!(draft_group(&b, &both).unwrap_err().contains("not both"));
    }

    #[test]
    fn a_group_over_200_accept_ops_or_400000_characters_is_refused() {
        let b = Board::new();
        let mut cards = many(30);
        for c in &mut cards {
            c.text = Some("Some text.".into());
            c.visuals = (0..3)
                .map(|_| VisualInput {
                    title: None,
                    source: "<p>x</p>".into(),
                })
                .collect();
        }
        let connections: Vec<_> = (0..60)
            .map(|i| {
                link(
                    &format!("k{}", i % 30),
                    &format!("k{}", (i % 30 + 1 + i / 30) % 30),
                )
            })
            .collect();
        let err = draft_group(&b, &group(cards.clone(), connections)).unwrap_err();
        assert!(err.contains("split") || err.contains("Split"), "{err}");
        // Without the Connections it fits: 30 × (1 + 1 + 3) = 150.
        assert!(draft_group(&b, &group(cards, vec![])).is_ok());

        let mut wordy = many(30);
        for c in &mut wordy {
            c.text = Some("x".repeat(MAX_PAGE_TEXT_CHARS));
        }
        let err = draft_group(&b, &group(wordy, vec![])).unwrap_err();
        assert!(err.contains("400000"), "{err}");
    }

    #[test]
    fn the_same_group_is_the_same_new_frame_and_set_of_titles() {
        let b = Board::new();
        let mut first = group(
            vec![group_card("a", "Alpha"), group_card("b", "Beta")],
            vec![],
        );
        first.new_frame = Some("Decoherence".into());
        let existing = stored(&draft_group(&b, &first).unwrap());

        let mut reordered = group(
            vec![group_card("x", " beta "), group_card("y", "ALPHA")],
            vec![link("x", "y")],
        );
        reordered.new_frame = Some("Decoherence".into());
        assert!(same_proposal(
            &existing,
            &draft_group(&b, &reordered).unwrap()
        ));

        let mut elsewhere = reordered.clone();
        elsewhere.new_frame = Some("Other".into());
        assert!(!same_proposal(
            &existing,
            &draft_group(&b, &elsewhere).unwrap()
        ));
        let mut unframed = reordered.clone();
        unframed.new_frame = None;
        assert!(!same_proposal(
            &existing,
            &draft_group(&b, &unframed).unwrap()
        ));
        let mut more = reordered.clone();
        more.cards.push(group_card("z", "Gamma"));
        assert!(!same_proposal(&existing, &draft_group(&b, &more).unwrap()));
        assert!(!same_proposal(
            &existing,
            &draft_card(&b, &new_card("Alpha")).unwrap()
        ));
    }

    #[test]
    fn a_visual_block_is_added_never_a_replacement() {
        let mut b = Board::new();
        let a = card(&mut b, "A");
        let block = text_block(&mut b, &a, "Old.");
        let visual = |title: Option<&str>, source: &str| BlockInput {
            card: a.clone(),
            visual: Some(VisualInput {
                title: title.map(str::to_string),
                source: source.into(),
            }),
            reason: "It shows it.".into(),
            ..BlockInput::default()
        };

        let mut replacing = visual(None, "<p>x</p>");
        replacing.replace = Some(block.clone());
        assert!(draft_block(&b, &replacing).unwrap_err().contains("replace"));
        let mut with_text = visual(None, "<p>x</p>");
        with_text.text = "Words.".into();
        assert!(draft_block(&b, &with_text).unwrap_err().contains("text"));
        assert!(
            draft_block(&b, &visual(None, "  "))
                .unwrap_err()
                .contains("source")
        );
        assert!(
            draft_block(&b, &visual(None, &"x".repeat(MAX_VISUAL_SOURCE_CHARS + 1)))
                .unwrap_err()
                .contains("50000")
        );
        assert!(
            draft_block(&b, &visual(Some(&"t".repeat(501)), "<p>x</p>"))
                .unwrap_err()
                .contains("title")
        );

        let mut after = visual(Some(" Plot "), "<p>x</p>\n");
        after.after = Some(block.clone());
        let draft = draft_block(&b, &after).unwrap();
        assert_eq!(draft.kind, SuggestionKind::Block);
        assert_eq!(
            draft.block,
            Some(SuggestedBlock {
                action: BlockAction::Add,
                text: "<p>x</p>".into(),
                target: Some(Uuid::parse_str(&block).unwrap()),
                base: None,
                block_type: Some("visual".into()),
                title: Some("Plot".into()),
            })
        );
        let existing = stored(&draft);
        assert!(same_proposal(&existing, &draft_block(&b, &after).unwrap()));
        let mut other_title = after.clone();
        other_title.visual.as_mut().unwrap().title = Some("Other".into());
        assert!(!same_proposal(
            &existing,
            &draft_block(&b, &other_title).unwrap()
        ));
        let mut other_source = after.clone();
        other_source.visual.as_mut().unwrap().source = "<p>y</p>".into();
        assert!(!same_proposal(
            &existing,
            &draft_block(&b, &other_source).unwrap()
        ));
        let mut at_end = after.clone();
        at_end.after = None;
        assert!(!same_proposal(
            &existing,
            &draft_block(&b, &at_end).unwrap()
        ));
        // A text Block of the same text is another proposal.
        let mut as_text = page_text(&a, "<p>x</p>");
        as_text.after = Some(block.clone());
        assert!(!same_proposal(
            &existing,
            &draft_block(&b, &as_text).unwrap()
        ));
    }
}
