# Group Suggestions and suggested Visuals — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An AI proposes a whole cluster (new Cards, an optional new Frame, Connections among them, Visuals) as one Suggestion that a Member accepts in one step, leaving out any part.

**Architecture:** A fifth Suggestion kind, `group`, stored as JSON in the existing `payload` column; `suggest_block` gains a Visual. The server checks the proposal at creation and applies client-built ops at accept, as for every kind. The web client builds the ops from the checked parts and places Cards in a grid (new Frame, or a grown existing Frame).

**Tech Stack:** Rust (axum, rusqlite, serde) in `crates/server`; TypeScript/React (Vitest) in `web/`.

**Spec:** [docs/specs/api.md §23](../specs/api.md#23-m22--group-suggestions-and-suggested-visuals) (with §12, §13, §21, §22), [core.md §1](../specs/core.md) (AI marks on a Visual), [CONTEXT.md](../../CONTEXT.md) (Suggestion).

## Global Constraints

- Words from CONTEXT.md in every string a person or model reads: Card, Frame, Connection, Visual, Member, Suggestion, Branch. Never "widget", "node", "user".
- Group: 1–30 Cards, 0–60 Connections, 0–3 Visuals per Card; `key` 1–40 of `a–z 0–9 - _`; title 1–500 one line; summary/label/new_frame/visual title ≤ 500 one line; `text` 1–20 000; Visual `source` 1–50 000; the whole group's text ≤ 400 000 characters.
- Accept: 1–200 ops for a group (20 for other kinds, unchanged); accept body ≤ 4 MiB. Op count at creation: 1 per new Frame, Card, Block and Connection, +2 when `frame` is given.
- `/mcp` body and the OpenRouter tool-argument limit: 4 MiB.
- Schema version 10, no new column; 9 → 10 changes only the version.
- Runs: no tool creates one. Nothing in this plan may add a path for that.
- A behaviour change comes with a test that fails without it. No new dependency.
- Subagents never write to git. The main session commits only when the person directing the work asks; each "Commit" step below is for then.

## Review Focus

- A group whose existing-Card Connection target is removed between proposal and accept: the review shows it unavailable and unchecked; accepting the rest works (Task 5 test `a_connection_to_a_removed_card_is_left_out`).
- A Member unchecks a Card that two Connections use: both Connections uncheck and cannot be checked; accept sends no op referring to the missing Card (Task 5 test `unchecking_a_card_unchecks_its_connections`).
- A group with non-Latin text and HTML near the 400 000-character limit: arrives through `/mcp` (not a bare 413) and is stored (Task 4 test `a_large_group_fits_through_mcp`).
- A held group (§22): only its creator sees it in the list, the outline route and the full route (Task 3 test `a_held_group_is_seen_only_by_its_creator`).
- Accept ops referring to a Card deleted after the review opened: `409 stale`, nothing applied, Suggestion stays pending (Task 3 test `a_group_accept_referring_to_a_removed_card_is_stale`).

---

### Task 1: Store the kind `group` and Visual blocks; schema version 10

**Files:**
- Modify: `crates/server/src/store.rs` (`SuggestionKind` ~168, `SuggestedBlock` ~285, `suggestion_row` ~1290, insert ~2262, `SCHEMA_VERSION` 599, `MIGRATIONS`)
- Test: `crates/server/src/store.rs` tests module (and the existing migration tests there)

**Interfaces:**
- Produces:
  - `SuggestionKind::Group` (`"group"`).
  - `pub struct SuggestedGroup { frame: Option<Uuid>, new_frame: Option<String>, cards: Vec<GroupCard>, connections: Vec<GroupConnection> }`
  - `pub struct GroupCard { key: String, title: String, summary: Option<String>, status: Option<String>, text: Option<String>, visuals: Vec<SuggestedVisual> }`
  - `pub struct SuggestedVisual { title: Option<String>, source: String }`
  - `pub struct GroupConnection { from: GroupEnd, to: GroupEnd, kind: String, label: Option<String> }`, `pub enum GroupEnd { Key(String), Card(Uuid) }`, stored in `payload` as `{ "key": … }` / `{ "card": … }`. (The wire shape to clients, plain strings, is built in Task 3.)
  - `SuggestedBlock` gains `#[serde(rename = "type", default, skip_serializing_if = "Option::is_none")] pub block_type: Option<String>` (`"visual"` or absent) and `#[serde(default, skip_serializing_if = "Option::is_none")] pub title: Option<String>` (the caption).
  - `SuggestionRecord.group: Option<SuggestedGroup>`, serialized as `group`.
  - `SCHEMA_VERSION = 10`; `MIGRATIONS` gets an empty `Step::Sql("")` for 10.

- [ ] **Step 1: Write failing tests**
  - `a_group_suggestion_round_trips_through_its_payload`: insert a record with `kind: Group`, two `GroupCard`s (one with a Visual), a `GroupConnection` key→key and key→Card; read back with `suggestion(id)`; `assert_eq!` to the inserted record.
  - `a_visual_block_suggestion_keeps_its_type_and_caption`: `SuggestedBlock { block_type: Some("visual"), title: Some("Bloch sphere"), .. }` round-trips.
  - `a_version_9_database_is_brought_to_10_unchanged`: make a v9 database with one `card` Suggestion (use the existing v9 fixture helpers), open it, assert `PRAGMA user_version == 10` and the Suggestion reads back equal.
- [ ] **Step 2:** `cargo test -p infall-server store::` → the three fail (no `Group`, version 9).
- [ ] **Step 3:** Implement the types, `parse`/`as_str` for `"group"`, payload write/read for `Group` (`(SuggestionKind::Group, Some(json)) => group: Some(payload_of(json)?)`), the block fields, `SCHEMA_VERSION = 10` and the empty step. Check `local::port` and Workspace-file checks use `SCHEMA_VERSION` and need nothing else; existing tests asserting `9` move to `10`.
- [ ] **Step 4:** `cargo test -p infall-server` → pass.
- [ ] **Step 5: Commit** `feat(server): store group Suggestions and suggested Visuals (schema 10)`

### Task 2: Creation rules — `draft_group`, Visual in `draft_block`

**Files:**
- Modify: `crates/server/src/suggestions.rs` (inputs ~40–100, `draft_block` 319, `same_proposal` 379, `is_stale` 433)
- Test: same file, tests module

**Interfaces:**
- Consumes: Task 1 types.
- Produces:
  - `pub struct GroupInput { frame: Option<String> /* title */, new_frame: Option<String>, cards: Vec<GroupCardInput>, connections: Vec<GroupConnectionInput>, reason: String, model: Option<String> }`; `GroupCardInput { key, title, summary, status, text, visuals: Vec<VisualInput> }`; `VisualInput { title: Option<String>, source: String }`; `GroupConnectionInput { from: String, to: String, kind: Option<String>, label: Option<String> }`.
  - `pub fn draft_group(board: &Board, input: &GroupInput) -> Result<Draft, String>`; `Draft.group: Option<SuggestedGroup>`.
  - `BlockInput` gains `visual: Option<VisualInput>`; with it `text` must be empty and `replace` absent.
  - `pub const MAX_GROUP_ACCEPT_OPS: usize = 200;` `pub fn group_accept_ops(g: &SuggestedGroup) -> usize` (1 per new Frame, Card, text Block, Visual, Connection; +2 with `frame`).
  - Constants: `MAX_GROUP_CARDS = 30`, `MAX_GROUP_CONNECTIONS = 60`, `MAX_VISUALS_PER_CARD = 3`, `MAX_VISUAL_SOURCE_CHARS = 50_000`, `MAX_GROUP_TEXT_CHARS = 400_000`.
- A `from`/`to` resolves to `GroupEnd::Key` if it equals a key of the group, else must parse as a live Card id (`tools::live_card`); otherwise the sentence names it.

- [ ] **Step 1: Write failing tests** (sentences need not be asserted word for word; assert `is_err()` plus one key word):
  - `a_group_draft_resolves_keys_and_card_ids`: keys `a`,`b`, existing Card `c`; connections `a→b`, `b→c` → `GroupEnd::Key("a")…`, `GroupEnd::Card(c)`; default kind `related`.
  - `a_group_needs_one_to_thirty_cards_with_unique_keys_and_titles` (0 cards, 31 cards, duplicate key, duplicate title ignoring case, bad key `"A b"` → all `Err`).
  - `a_group_refuses_a_title_already_on_the_board_naming_that_card` (`Err` contains the Card's id).
  - `a_connection_needs_a_new_end_and_two_different_ends` (`c→c`, existing→existing, unknown `zz` → `Err`; `a→b` twice or `a→b` + `b→a` → `Err`).
  - `frame_names_a_live_frame_and_new_frame_a_title_not_taken` (`frame` stored as id; `new_frame` equal to a live Frame's title → `Err` mentioning `frame`; both given → `Err`).
  - `a_group_over_200_accept_ops_or_400000_characters_is_refused` (30 Cards × 3 Visuals + text + 60 Connections → `Err` saying to split; a group of text over 400 000 → `Err`).
  - `the_same_group_is_the_same_new_frame_and_set_of_titles` (`same_proposal`: titles reordered/case-changed → same; different `new_frame` → not).
  - `a_visual_block_is_added_never_a_replacement` (`visual` + `replace` → `Err`; `visual` with `after` → `SuggestedBlock { action: Add, block_type: Some("visual"), .. }`; same Card/target/title/source → `same_proposal`).
- [ ] **Step 2:** `cargo test -p infall-server suggestions::` → fail.
- [ ] **Step 3:** Implement. Reuse `clean`, `clean_page_text`, `same_title`, `CONNECTION_KINDS`, `CARD_STATUSES`; Visual `source` uses the page-text control-character rule with its own limit. `is_stale` returns false for `Group` (the accept check is Task 3's).
- [ ] **Step 4:** `cargo test -p infall-server` → pass.
- [ ] **Step 5: Commit** `feat(server): rules for proposing a group and a Visual`

### Task 3: Accept, the outline in the list, `GET /api/suggestions/{id}`

**Files:**
- Modify: `crates/server/src/suggestions.rs` (`accept` 600, `list_suggestions` 580), `crates/server/src/live.rs` (`suggestions_frame` 178, `broadcast_suggestions` 255, catch-up), `crates/server/src/app.rs` (routes 155–159)
- Test: `crates/server/tests/suggestions.rs`, `crates/server/tests/suggestions_live.rs`

**Interfaces:**
- Consumes: Tasks 1–2.
- Produces:
  - `pub fn listed_json(s: &SuggestionRecord) -> serde_json::Value` — the record's JSON, but for `Group` the key `group` replaced by `group_outline` (`frame?`, `new_frame?`, `cards: [{ key, title, status? }]`, `connections: [{ from, to, kind, label? }]`, where an end is the key string or the Card id string). Used by `list_suggestions`, `suggestions_frame` and every catch-up that sends the list.
  - The full JSON (wire `group`) has `connections[].from/to` as plain strings too (key or Card id); `frame` the Frame id.
  - Route `GET /api/suggestions/{id}` → `suggestions::get_suggestion` → `{ suggestion }` full; `404` unless `visible_to`; Guests `403` as the other routes.
  - `accept`: limit `MAX_GROUP_ACCEPT_OPS` for `Group`, else `MAX_ACCEPT_OPS`; route layer `DefaultBodyLimit::max(ACCEPT_BODY_LIMIT)` with `pub const ACCEPT_BODY_LIMIT: usize = 4 * 1024 * 1024`. For `Group`: `409 stale` if any op's entity references (`Ref` field values, and `Set`/`Delete` targets) point at an entity not live at the head and not created by an earlier op in the same batch.

- [ ] **Step 1: Write failing tests** (integration, following the helpers already in `tests/suggestions.rs`):
  - `a_group_is_listed_as_an_outline_and_read_in_full_by_id` (list item has `group_outline` with titles and no `text`; `GET /api/suggestions/{id}` has `group.cards[0].text`).
  - `a_group_accept_takes_up_to_200_ops` (150 ops accepted; 201 → 400; a `card` Suggestion with 21 ops still 400).
  - `a_group_accept_referring_to_a_removed_card_is_stale` (Connection op to a Card deleted after proposal → 409 `stale`, Suggestion still pending, head unchanged).
  - `a_group_accept_may_leave_parts_out` (ops for 1 of 2 Cards → 200, state `accepted`).
  - `a_held_group_is_seen_only_by_its_creator` (list, broadcast, `GET /{id}`: other Member 404/absent).
  - In `suggestions_live.rs`: `the_suggestions_frame_carries_the_outline` (frame JSON has `group_outline`, not `group`).
- [ ] **Step 2:** `cargo test -p infall-server --test suggestions --test suggestions_live` → fail.
- [ ] **Step 3:** Implement as in Interfaces.
- [ ] **Step 4:** `cargo test --workspace` → pass.
- [ ] **Step 5: Commit** `feat(server): accept a group, list its outline, read one Suggestion in full`

### Task 4: The tools — `suggest_group`, Visual in `suggest_block`, limits, prompts

**Files:**
- Modify: `crates/server/src/mcp.rs` (`definitions` 250–390, `run` 488–592, body read 111), `crates/server/src/app.rs` (`/mcp` route limit), `crates/server/src/tools.rs` (`list_suggestions` 690), `crates/server/src/chat.rs` (`MAX_ARGUMENT_BYTES` 45, system prompt 190, tool list test 1057), `web/src/lib/ai-providers.ts` (sidebar system prompt naming the tools)
- Test: `crates/server/src/mcp.rs` tests, `crates/server/tests/mcp.rs`, `crates/server/src/chat.rs` tests, `web/src/lib/ai-providers.test.ts`

**Interfaces:**
- Consumes: `GroupInput`, `draft_group`, `BlockInput.visual` (Task 2).
- Produces: tool `suggest_group` (`branch?`, `frame?`, `new_frame?`, `cards`, `connections?`, `reason`, `model?`), JSON Schema with the Global Constraints' limits as `maxItems`/`maxLength`; `suggest_block` gains `visual: { title?, source }` and `text` becomes not required (the tool refuses neither-or-both with a sentence). `pub const MCP_BODY_LIMIT: usize = 4 * 1024 * 1024` used for `/mcp`; `MAX_ARGUMENT_BYTES = 4 * 1024 * 1024`.
- Descriptions carry every point of §23 "Tools" paragraph 3 (accept/leave out, one reason, keys vs ids, Markdown with TeX, Visual: self-contained, no network, `--q-*` colours, prefer one group over many `suggest_card`); `suggest_card` points to `suggest_group`.
- `list_suggestions` summary: `Group: {n} Cards, {m} Connections, in new Frame "{t}"` / `in Frame "{t}"` / no Frame part; `1 Card`, `1 Connection` singular.

- [ ] **Step 1: Write failing tests:**
  - `every_tool_has_a_description_a_schema_and_the_right_annotation`: expected names gain `suggest_group` (11 tools).
  - `suggest_group_proposes_one_pending_suggestion` (`tests/mcp.rs`: call over `/mcp`, result `state: "pending"`; `list_suggestions` text starts `Group: 2 Cards, 1 Connection`).
  - `a_large_group_fits_through_mcp`: 30 Cards of Cyrillic + TeX text and Visuals with quoted HTML totalling ~390 000 characters (> 1 MiB encoded) → pending, not 413; one over 400 000 → tool result `isError: true` with a sentence.
  - `suggest_block_proposes_a_visual` and `suggest_block_needs_text_or_a_visual_not_both`.
  - `chat.rs`: the system prompt and tool list mention `suggest_group`; an argument stream of 2 MiB is not `overlong`.
  - `ai-providers.test.ts`: the sidebar prompt names `suggest_group`.
- [ ] **Step 2:** `cargo test -p infall-server mcp chat --test mcp` and `npm --prefix web test -- ai-providers` → fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Root checks and `web` checks (AGENTS.md "Checks") → pass.
- [ ] **Step 5: Commit** `feat(server): the suggest_group tool and Visuals in suggest_block`

### Task 5: Web — types, full fetch, group placement and accept ops

**Files:**
- Modify: `web/src/lib/types.ts` (Suggestion 285–300, SuggestionVM 309), `web/src/lib/suggestions.ts` (`resolve` 99, `acceptOps` 200, `createSuggestions` 280), `web/src/lib/place-card.ts`, `web/src/lib/ops.ts` (`pinBlock` 110)
- Test: `web/src/lib/suggestions.test.ts`, `web/src/lib/place-card.test.ts` (create if absent)

**Interfaces:**
- Consumes: wire shapes of Task 3.
- Produces:
  - `Suggestion.kind` adds `'group'`; `Suggestion.group?: GroupFull`; `Suggestion.group_outline?: GroupOutline`; `block` gains `type?: 'visual'; title?: string`.
  - `type GroupChoice = { cards: ReadonlySet<string> /* keys */; connections: ReadonlySet<number> /* indices */ }`.
  - `export function groupStart(full: GroupFull, world: SuggestionWorld): { choice: GroupChoice; unavailable: ReadonlyMap<number, string>; taken: ReadonlyMap<string, string> }` — initial checks and reasons per §23 ("A Card with this title is on the Board now.", "That Card was removed.").
  - `export function toggleCard(choice, full, key): GroupChoice` — unchecking a Card unchecks its Connections; `export function canCheckConnection(choice, full, index, unavailable): boolean`.
  - `export function placeGroup(input: { cards: readonly Rect[]; frames: readonly FrameVM[]; count: number; frame?: string; newFrame: boolean }): { frame?: { x; y; w; h; grow?: { w; h } }; at: { x: number; y: number }[] }` in `place-card.ts`: grid with `CARD_W`, `CARD_H`, `NEW_CARD_GAP`, columns `ceil(sqrt(count))`; a new Frame beside all live Cards and Frames overlapping none; an existing Frame's free grid cells first, grown right/down (`grow`) when short.
  - `acceptOps(vm, ctx, choice?)`: for `group` requires `choice` and the full Suggestion; returns ops in order: Frame create (or `ops.resize` with the grown size), per checked Card `createCard` + text `pinBlock` + one Visual block per visual, then Connections with keys mapped to the new ids. `pinBlock` gains `type?: 'text' | 'visual'` and `title?: string`; a Visual block carries the same AI marks.
  - `suggestions.full(id): Promise<Suggestion>` — `GET /api/suggestions/{id}`, cached per id until the list changes that Suggestion.
  - Block Suggestion with `type: 'visual'` accepts as an added Block with `type: 'visual'`, `title`, AI marks.

- [ ] **Step 1: Write failing tests:**
  - `groupStart_unchecks_a_taken_title_and_a_removed_card` (assert the two reason strings above).
  - `unchecking_a_card_unchecks_its_connections` (and `canCheckConnection` false until re-checked).
  - `a_connection_to_a_removed_card_is_left_out` (`acceptOps` has no Connection op for it; other ops present).
  - `a_group_accept_creates_frame_cards_blocks_then_connections` (op kinds in order; Connection `from`/`to` equal the created Card ids; Visual block fields `type: visual`, `ai_pinned_by: me`, `ai_reviewed_by: Null`).
  - `placeGroup_puts_a_new_frame_where_nothing_is` and `placeGroup_grows_an_existing_frame_right_and_down` (never smaller, `x`,`y` unchanged).
  - `a_visual_block_suggestion_accepts_as_a_marked_visual`.
  - `the_review_fetches_a_group_in_full_once`.
- [ ] **Step 2:** `npm --prefix web test -- suggestions place-card` → fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `web` checks → pass.
- [ ] **Step 5: Commit** `feat(web): accept a group Suggestion with any part left out`

### Task 6: Web — the review and the Page

**Files:**
- Create: `web/src/ui/suggestions/GroupReview.tsx`
- Modify: `web/src/ui/suggestions/SuggestionBlock.tsx`, `web/src/ui/suggestions/words.ts`, `web/src/ui/suggestions/suggestions.css`, `web/src/ui/page/visuals/VisualBlock.tsx` (AI mark)
- Test: `web/src/ui/suggestions/SuggestionsPanel.test.tsx`, `web/src/ui/page/Visuals.test.tsx`

**Interfaces:**
- Consumes: Task 5 (`groupStart`, `toggleCard`, `canCheckConnection`, `acceptOps`, `suggestions.full`).
- Produces: `GroupReview({ vm, ... })`: collapsed — reason, Frame line (`New Frame "{t}"` / `In Frame "{t}"`), counts; opened — loads full, Card rows (checkbox, title via the existing title renderer, status word, summary, first lines of text), Visual rows (caption + **Show** that mounts `VisualFrame` with the source), Connection rows `"{a} → {b}"` (directed) / `"{a} — {b}"`, kind word and label, disabled with reason when unavailable. Accept button text `Accept {i} of {n} Cards and {j} of {m} Connections` (just `Accept {n} Cards…` when all are checked is fine; held: prefix per §22's wording), disabled when nothing is checked.

- [ ] **Step 1: Write failing tests:**
  - `a_group_shows_its_outline_and_opens_to_its_parts`.
  - `the_accept_button_counts_what_is_checked` (`"Accept 1 of 2 Cards and 0 of 1 Connections"` after unchecking).
  - `a_visual_runs_only_after_show` (no iframe before clicking **Show**).
  - `accept_is_disabled_when_nothing_is_checked`.
  - `Visuals.test.tsx`: `an_accepted_visual_is_marked_ai_generated_and_not_reviewed`.
- [ ] **Step 2:** `npm --prefix web test -- SuggestionsPanel Visuals` → fail.
- [ ] **Step 3:** Implement; follow `vectorlab-ux-skills` verbs/labels for the button and checkboxes (visible labels, verb-first).
- [ ] **Step 4:** `web` checks → pass.
- [ ] **Step 5: Commit** `feat(web): review a group Suggestion part by part`

### Task 7: Docs and the whole branch

**Files:**
- Modify: `CHANGELOG.md` (Unreleased → Added), `docs/specs/desktop.md` (only if it lists the tools by name), `docs/specs/api.md` §21 "ten in all" stays historical (no edit)

- [ ] **Step 1:** CHANGELOG line: an AI can propose a group of Cards with a new Frame, Connections among them and Visuals, accepted in one step with any part left out; `suggest_group`; Visuals through `suggest_block`; schema version 10; link §23. Mark *Seen as tests only.* until checked by hand.
- [ ] **Step 2:** All three parts' checks (AGENTS.md); desktop only if `desktop/` changed (it should not).
- [ ] **Step 3:** `reviewer` on the whole branch diff against §23 (touches the server's contract and stored data).
- [ ] **Step 4:** Hand check: `sh scripts/dev-server.sh` + `npm --prefix web run dev`, propose a group over `/mcp` with a token, review, uncheck a Card, accept, Undo.
- [ ] **Step 5: Commit** `docs: changelog for group Suggestions`
