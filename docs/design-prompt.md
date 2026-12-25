# Infall: full redesign prompt for Claude Design

## 1. The task

Redesign the whole interface of Infall: every window, page, panel, dialog, menu, message and state. This file is the complete list of what exists. Part 1 (sections 1–11) says what to do and in what order. Part 2 (References A, B and C) lists every element, exact text and state of every screen.

**The visual style is mine to choose.** This is it:

> STYLE: [write the style here: mood, references, colours, fonts, density, what to avoid]

If the line above is still in brackets, do not pick a style yourself. Show three clearly different directions first, each on the same two screens (the Board with an open Page, and the start screen), and wait for my choice.

**You may change:** colours, type, shapes, spacing, density, icons, illustration, motion, the layout inside a screen, how things are grouped, and where a control sits.

**You may not change without asking:** what the product does, the words in section 3, and the set of elements and states. Nothing may disappear. If you merge, move or hide something, list it. If a text should be reworded, propose it as "today → proposed"; do not swap it silently.

The existing design (tokens, fonts, `DESIGN.md`, earlier mock-ups in `design/`) describes today's look. Use it to understand behaviour, not as a style to follow. Keep the name Infall. Keep the black-hole mark unless my style says otherwise; adapting its colour and weight is fine.

## 2. The product

Infall is a shared research workspace for small teams and for researchers working alone. A team maps a topic as **Cards** on a spatial **Board**, joins them with **Connections** and groups them in **Frames**. Each Card opens into a **Page** with text, mathematics, interactive Visuals, code Runs with their captured output, and Sources with PDFs. The work is versioned: **Branches**, **History**, **Restore**, **Merge**. An AI can read the Workspace and propose **Suggestions**, which count only once a Member accepts them.

It comes as a desktop app (macOS, Windows, Linux) and as a web page served by the team's own server. Both show the same interface; the desktop app adds the start screen, the Runner windows and native menus.

People spend hours in it, reading and thinking. The Board and the Page carry the work; everything else supports them.

**Who sees it**

| Role | What they get |
|---|---|
| Member | Everything about the research |
| Admin | A Member who also invites and removes people and manages the server |
| Guest | Reads the Board and Pages of the main Branch until a date; no History, Branches, To-dos, Comments or AI |
| Alone, in a Local Workspace | One Member, on their own computer, no sign-in and no Members screen |
| Moved copy | A Local Workspace already moved to a Team server: readable, not changeable |

## 3. The words

Use these exactly, capitalised as shown.

| Word | Meaning | Never say |
|---|---|---|
| Workspace (Team or Local) | One team's whole Infall | project, instance |
| Preset | What a new Local Workspace starts with | template, sample |
| Board | The spatial surface | canvas, map, whiteboard |
| Card | One unit of research: title, summary, status | node, note, item |
| Frame | A named region that groups Cards | group, section, area |
| Connection | A line between two Cards: related, directed or contradicts | link, edge, arrow |
| Page | The write-up inside a Card | article, document |
| Visual | An interactive block anyone can use | animation, widget |
| Run | Code with its captured output | notebook, job, cell |
| Runner | The part of the desktop app that executes Runs | kernel, agent |
| Source | A paper or web page; may carry one PDF | link, reference, citation |
| Suggestion | What an AI proposes until a Member accepts it | recommendation, proposal |
| Branch, Merge, Conflict | A line of work; joining two; where they disagree | version, clash |
| Change, Activity | One recorded edit; one person's edits close together in time | commit, session |
| Checkpoint | A named moment in History | save, tag, snapshot |
| Restore, Undo | Going back by adding Changes; taking back your own last step | revert, rollback |
| To-do, Comment | A task with one owner; a remark in a Card's thread | ticket, note, message |
| Conversation, Pin | A private exchange with the AI; copying an answer into a Page | chat, share |
| Member, Admin, Guest | People | user, viewer |

Button labels start with a verb. Errors say what happened and what to do next, and never blame the reader. No emoji.

## 4. Fixed conditions

**Windows**

| Window | Default | Smallest |
|---|---|---|
| Start screen | 920 × 640 | 720 × 560 |
| Workspace | 1280 × 860 | 900 × 600 |
| Runner settings | 680 × 760 | 520 × 460 |
| Approval of a Run | 820 × 760 | 560 × 480 |

- On macOS the Workspace window has no title bar: the traffic lights sit in the top bar, so leave room for them there, and empty parts of that row drag the window.
- The browser version also opens in small windows. There is no phone layout.
- **Scales the person sets:** interface scale 80–150 %, text size 85–130 %, Board scale 60–200 %. Layout follows window width divided by interface scale: wide from 1100, medium 900–1099, narrow below 900. At 150 % a 1280 window is therefore narrow. Every screen must hold at all three widths.
- **Light and dark themes**, both complete. Start screen and Runner windows follow the system.
- **Nothing from the network.** Fonts and images ship with the app, so choose fonts whose licence allows bundling (SIL OFL or similar). They need Latin, Cyrillic and Greek, a monospaced companion for code, and a face that sits well beside KaTeX mathematics.
- **It must stay fast** with 2,000 Cards and 6,000 Connections on one Board: no blur, backdrop filters, or heavy shadows on Cards, Frames or Connections, and no constant animation there.
- **Built with** React, plain CSS and CSS custom properties. The start screen and the two Runner windows are plain HTML, CSS and JavaScript. No CSS framework, no inline scripts.
- **Board pictures:** the Board is also exported as SVG and PNG, so a Card, Frame and Connection must be drawable as simple vector shapes.
- **Visuals** run in a sandbox and receive the theme only as colour variables; name the colours they need.
- **Print:** a Page prints black on white.

**Accessibility**
- Text contrast at least 4.5 : 1, and 3 : 1 for control outlines and marks, in both themes.
- Colour is never the only signal. The five Card statuses, three Connection kinds, Branch lines, sync states and added/removed marks each need a shape, pattern or word as well.
- Visible keyboard focus on everything that can be pressed; a complete keyboard path on every screen.
- A visible label on every field. A tooltip on every icon-only button.
- Reduced motion: every animation has a still version.
- Pointer targets at least 24 × 24.

## 5. Foundations to define first

1. **Colour roles**, light and dark: surfaces (sunken, Board, panel, raised, hover, Page), lines (strong, soft, Board grid), text (three strengths), accent with its text and soft fill, scrim, danger, warning, success, added, removed.
2. **Meaning colours:** five Card statuses; the tint of the chrome on any Branch but main; seven Branch Graph lines (main neutral, six repeating); Member colours for avatars, readable with initials on them.
3. **Type:** families and their use (interface, reading text, code and data), sizes, weights, line heights; headings on a Page (title and three levels); numbers in tables.
4. **Space, corner radii, borders, shadows or their absence, control heights** (small, medium, large).
5. **Icons:** one set, one grid, one stroke. The full list is in section 8.
6. **Motion:** durations and easing for menus, panels, messages, and moving the view on the Board.
7. **Layers:** Board, docked panels, bars, messages, menus and popovers, Tour and Tutorial ring, dialogs.

## 6. Every screen, window and panel

Each line is something to draw. The letter and number point to its full description in Part 2.

**Before a Workspace is open (desktop)**
- [ ] Start screen, first time: no Workspaces yet (A1)
- [ ] Start screen with a list of Workspaces: Local, Team, moved copy (A1)
- [ ] Start screen: row menu, Rename, Export, Move to a Team server, Delete, Forget (A1)
- [ ] Start screen: creating, importing, signing in, progress, errors, notices, update ready (A1)
- [ ] Start screen, narrow and short (A1)
- [ ] Native menus and system messages: check the wording only, the system draws them (A2)
- [ ] Runner settings: Python, Environments, Languages, Approvals (A3)
- [ ] Runner settings when a Run opened it with a question; dialog "Add a language" (A3)
- [ ] Approval window: "Run this code on your computer?", with each warning (A4)

**Signed out**
- [ ] Sign in (A6)
- [ ] Accept an invite: new person, taking over a name, Guest, invalid invite (A6)
- [ ] "This Workspace is closed" (A6)

**The frame around every page**
- [ ] Top bar for a Member, a Guest, a Local Workspace, on main and on another Branch (A7)
- [ ] Search with results from Cards and from PDFs (A7)
- [ ] Branch switcher menu, Checkpoint popover, account menu, theme button, who is here (A7)
- [ ] Runner monitor, closed and open (A7)
- [ ] Rail: full, folded to icons, unfolded over the page; with the Tutorial in it (A8, C12)
- [ ] Bars across the top: moved copy, pending move (A9)
- [ ] Floating messages and their order (A9)

**Pages**
- [ ] Board (B1–B12)
- [ ] Empty Board; loading; could not be loaded; unknown Branch (B10, A5)
- [ ] First screen of an empty Team server, with sending, failure and success (A10)
- [ ] Branches: the Branch Graph with its detail column (B17)
- [ ] Merge review: with Conflicts, without, merged, out of date (B18)
- [ ] To-dos (C9)
- [ ] For you (C10)
- [ ] Members and invites (A11)
- [ ] Settings: Appearance, Board, AI access, Runs, Workspace, About (A12)

**Panels beside or over the Board**
- [ ] Inspector of one Card (B9)
- [ ] Page panel, docked and full width; empty; being edited by someone else; read-only; Card removed (C1)
- [ ] PDF reader in the Page's place, with Find (C7)
- [ ] Suggestions panel, all five kinds, held, out of date, decided; the group review (B19)
- [ ] History panel under the Board, and the Board previewing an earlier moment (B10, B16)
- [ ] AI sidebar: empty, answering, answered, pinned, with files, error, no AI set up (C8)

**Dialogs and popovers**
- [ ] Export the Board as SVG or PNG (B13)
- [ ] Import BibTeX, from the first step to the report (B14)
- [ ] Connection popover, status menu, toolbar menus (B2, B5, B7)
- [ ] Clear the output of a Run (C2)

**Guidance**
- [ ] Tour: the offer, a step beside a control, the ring (C11)
- [ ] Tutorial in the rail: a step, folded, the list of all 18 steps, something missing on this computer, the end (C12)

**Paper**
- [ ] A printed Page (C6)

## 7. The Board and the Page in detail

These two decide whether the redesign works, so draw them first and most carefully.

**Card.** Three levels by zoom: full (55 % and more), compact (30–55 %), tile (below 30 %). At each level show all five statuses, and these states: default, hover with four connect handles, keyboard focus, selected, several selected, dragging, title being edited, summary being edited, read-only, ringed by a Suggestion. Footer marks in any mix: blocks on the Page, Sources, Comments, Comments resolved. A dead end is kept on purpose: it must look deliberate, neither broken nor deleted.

**Frame.** Default, selected with corner handles, dragging, resizing, title being edited, read-only; its title stays readable when zoomed out.

**Connection.** Three kinds, with and without a label, in five states: default, emphasised because its Card is selected, selected, being drawn, suggested. Below 55 % on Boards with 300 or more Connections they turn into one quiet picture without labels.

**Page.** One reading column holding: title, meta line, blocks, Sources, To-dos on this Card, Comments, Connections. Block types: Text, Visual, Run. Text and Visual also exist marked as AI-generated, reviewed or not. Show each as read, hovered with its tools, and being edited. Text needs headings, lists, quotes, code, links, and inline and displayed mathematics.

**Run.** The most complex block: draw every row of the "Main action by situation" table in C2, plus the result with figures, text output, runtime line and record line.

## 8. Every component

Draw each once, with all its states, and build the screens only from these.

**Actions:** button (primary, soft, ghost, quiet, destructive, icon only; three sizes; full width) · toggle button · segmented control · link · copy button that turns into "Copied" · disclosure ("Show all 212 lines")

**Input:** text field · multi-line field · code field with line numbers · password · search with key hint · select · editable text in place · checkbox · radio list · radio card (Merge options) · switch · scale stepper (− value +) · date · file and folder choice · drop target · mention list for "@"

**Choice and overlay:** menu (heading, item with icon, key hint, second line, current mark, disabled with a reason, separator, destructive) · popover · tooltip with keys · dialog, normal and wide · confirmation inside a row

**Showing things:** avatar and overlapping avatars · chip (neutral, data, with icon, on, dimmed) · count pill, neutral and for attention · status glyph in five shapes and three sizes · table · card of rows · settings row with pictogram · list row with a menu · tab · empty state · label and value list · key cap · tag for a Branch · AI-generated frame with its head and foot · code with line numbers · quoted excerpt with marked words

**Feedback:** message with an action (toast) · short note · notice line, neutral and warning · bar across the page · banner on the Board · mention notice · inline error · progress line, measured and unmeasured · meter, normal and warning · spinner · loading text · sync state in five forms

**Infall's own:** Card · Frame · Connection with label · suggested Connection · Board toolbar · zoom control · counts · connect and resize handles · marquee · inspector · add slot between blocks · block tools · Text, Visual and Run blocks · Source row with PDF line · Source form · Comment and its write box · To-do row · Card chip that leads to a Card · Suggestion block, five kinds · Conflict block · Activity row · Branch line, fork, Merge, dot, diamond · timeline with lanes and playhead · Conversation message, question and answer · Preset tile · Workspace row · Tutorial step · Tour step and ring

**Icons needed:** Board, To-dos, For you, Suggestions, Branch, Members, Frame, Card, Page, Checkpoint, History, AI, Guest, search, sun, moon, monitor, chevron, plus, minus, close, more (three dots), fold and unfold, full width and back, undo, redo, move up, move down, delete, edit, copy, pin, private (lock), read-only (padlock), play, stop, clock, warning, information, Visual, Run, Source, PDF, attach, folder, file, link out, zoom in, zoom out, fit, previous, next, find, three Connection kinds, five statuses, four Preset pictograms, three scale pictograms, conversation list, new Conversation

## 9. States to show

For every screen in section 6, show each of these that applies. Part 2 says which exist and gives their text.

- default, with realistic content
- empty, loading, busy, partly loaded
- error with its text, and the way out
- success, and confirmation before something is lost
- read-only: Guest, moved copy, preview of an earlier moment, someone else is editing
- on a Branch other than main
- reconnecting and offline
- keyboard focus
- long content: a 90-character title, a Workspace with 60 Branches, 40 Frames in the rail, 12 Members, names in Cyrillic
- light and dark; wide, medium and narrow; 100 % and 150 % interface scale

**Newer than version 0.9.3** (in the next version; Part 2 does not have them yet, so design them from this list. Where they differ from Part 2, this list wins)

*Text that could not be saved*
- The editor opens again with the words, and a message says why: "Infall could not reach the server, so that Change was not saved." / "That Change could not be applied — the Board was updated meanwhile." / "That Change was not saved. `<reason>`", then "What you typed is back in the editor."
- When the editor cannot open again, the message holds the words themselves: "What you typed is below.", the text in a small read-only field, **Copy** ("Copied"; "Press ⌘C to copy"), "×". It stays until dismissed, on every screen.
- The same when an editor goes away: "What you were typing was not saved. …", or "`<Name>` is editing this Page now, so what you were typing was not saved. …"
- Several of them become one box: "3 texts were not saved", newest first, with its own scroll.

*Connections in the inspector, without the pointer*
- **Edit** on each Connection row opens the three kinds, the Label field and **Delete Connection** in place.
- **Connect to a Card…** under the list opens a search field (placeholder "Search by title") with matching Cards under it. "No Cards match." / "There is no other Card on this Board."

*The Board from the keyboard*
- A Card or Frame can be **kept** selected with Space while the focus moves on: show focus (a ring) and "kept" (a tick at the corner) as two different things, together and apart, at all three zoom levels. A Frame has a focus state too.
- Settings → Board has a card "Keys on the Board": a list of keys, each with what it does.

*Search Cards:* a list that is cut ends with "22 more. Type more to narrow it.", for Cards and for "In PDFs" ("At least 44 more.").

*Page*
- A Source row can show a note (up to three lines); the Source form has a "Note" field.
- "Add Comment" has an unavailable look while the field is empty.

*Suggestions:* a suggested Connection names its kind ("contradicts · at large depth"); a suggested Card shows its first lines formatted, with mathematics.

*Merge review in a small window:* the progress and the buttons on a line of their own, the options of a Conflict stacked.

*Settings → About:* a row "Server" with the Team server's version.

*Questions before leaving:* the browser's own, and in the desktop app a native one, when an unfinished Visual, Run, Source or Comment would be lost.

*Page header:* the sync text also reads "Reconnecting…" or "Offline".

*Moving a Workspace to a Team server*
- Start screen row: "Waiting to move to `<host>`"; its menu has "Cancel the move" in place of "Move to a Team server…".
- First screen of an empty Team server: **Stop** only while the file is being sent. After that: "The connection was lost after the file was sent. Asking the server whether it is in…"; "Looking for `<name>`…"; "Is the Workspace in?" with **Look again**; a row "The Workspace from this computer" with the app's reason and **Try again**.
- Bar on a server that is not empty: "It is not known whether `<name>` from this computer arrived on this server. If you confirm that it is here, the copy on this computer becomes read-only." with **Confirm it is here** and **Cancel the move**.

- A Workspace too large for the server is not sent: "`<name>` is 1.4 GB, and this server takes a Workspace file of at most 512 MB. An Admin of the server can raise that with the setting INFALL_MAX_IMPORT_MB and restart the server."

*Start screen notices:* the list of Workspaces cannot be read (with **Try again**); a damaged list was set aside, and Workspaces found on this computer are listed as "Recovered workspace".

*System messages:* "Infall is already open": "Infall is already open on this computer. Use the window that is open."; and "Infall could not start", with the folder and the reason.

## 10. Example content

Use one consistent example, so that screens can be compared. All of it is made up.

- **Workspace:** "Surface code decoders", Team Workspace at infall.example.org
- **Members:** Ana Petrova (Admin), Ben Okafor, Мария Соколова, Chen Wei; Guest: Lena Fischer, access until 14 March
- **Branches:** main, decoder-rewrite, noise-model
- **Frames:** Background (4 Cards), Decoders (6), Experiments (5), Open questions (3)
- **Cards:** "Surface code threshold" (Understood), "Union-find decoder" (Reading), "Does correlated noise lower the threshold?" (Open question), "Neural decoder on small lattices" (Dead end), "Reuse syndrome history between rounds" (Idea)
- **Connections:** "Union-find decoder" builds on "Surface code threshold" (directed); "Neural decoder on small lattices" contradicts "Union-find decoder"
- **A Page:** two paragraphs with inline mathematics, one displayed formula, a Visual "Threshold curve", a Run "decoder_benchmark.py" in Python with one figure, two Sources, one of them with a 12-page PDF, three Comments
- **Suggestion:** a Connection proposed by Ana's AI, with its reason
- **Checkpoint:** "Before decoder rewrite"

## 11. How to work and what to hand over

Work in this order, and stop for my approval after each step.

1. **Direction.** The style on two screens: the Board with an open Page, and the start screen. Light and dark.
2. **Foundations** (section 5) as named tokens with values for both themes.
3. **Components** (section 8), each with all its states.
4. **The core:** Board, Card at three levels, Page with every block, top bar, rail.
5. **Everything else** in section 6, one group at a time.
6. **Check:** go through section 6 and section 9 and list what is not drawn yet.

Hand over, for every screen: the components and tokens used; sizes and spacing; what happens at medium and narrow width and at 150 %; every state; the keyboard order; what moved compared with today; texts you propose to change, as "today → proposed".

Hand over, for the whole: one CSS file with all tokens as custom properties for both themes, the icons as SVG, and the fonts with their licences.

It is done when every box in section 6 is ticked, every component in section 8 exists once with its states, and nothing from Part 2 is missing or silently changed.

---

# Part 2: what exists today

Taken from the code of version 0.9.3. Texts in quotes are exact. `<x>` stands for a value that is filled in, `n` for a number. "Tooltip" is the text shown on hover. "Desktop" means the desktop app; "Members" includes Admins unless said otherwise.

## Reference A: the desktop windows, the frame, Members, Settings

### A0. Windows, layout rules, roles

**Windows (all desktop only)**
- Start screen: title "Infall", 920×640, min 720×560. Shown at every start, except when the app restarts itself to open a Workspace. Follows the system light/dark setting; no theme control.
- Main window (an open Workspace): title "Infall", 1280×860, min 900×600. On macOS it has no title bar of its own: the traffic lights sit in the top bar's first row, empty parts of that row drag the window, and a double click zooms. In fullscreen the space kept for the lights goes away.
- Runner settings: title "Runner settings", 680×760, min 520×460. One at a time.
- Approval: title "Run this code on your computer?", 820×760, min 560×480, always on top, centred. Closing it means "Don't run".

**"Room" rule (web UI).** The window width is divided by the interface scale, so 150 % in a 1280 window counts as 853.
- wide ≥ 1100: the AI sidebar has its own column on every screen.
- medium 900–1099: the AI sidebar lies over the work area. Members: the invite form goes under the table. Settings list is narrower.
- narrow < 900: as medium, plus:
  - The rail folds to icons (names become tooltips; the Frames list and host are hidden; the sync state shows only its dot; only the "For you" count stays, on the icon's corner). A toggle unfolds it over the work area. It folds again on a choice, Esc, a press outside, or a change of screen, Branch or room.
  - The top bar drops the word "Infall", the account name and the "On <branch>" label.
  - The moved bar drops its hint. The scale pictograms in Settings are hidden.
  - Exception: while the hands-on Tutorial runs, the rail stays open.

**Shell frame:** top bar (two rows) across the top; rail at the left; work area; optional AI sidebar at the right. On any Branch other than main the chrome is tinted and a thin Branch stripe runs along the very top.

**Roles:** Admin, Member, Guest. A Local Workspace has exactly one Member, no sign-in and no Members screen. A "moved copy" is a Local Workspace moved to a Team server, now read-only.

### A1. Start screen (desktop)

Hidden page heading: "Open a Workspace".

**Side panel, in order**
- Infall mark + "Infall"
- Label "Create a workspace"
- Four Preset tiles, each a pictogram + name + description:
  - "Tutorial", chip "New to Infall": "A sample Board and eighteen hands-on steps through every part of Infall."
  - "Blank": "An empty Board, ready for your own Cards."
  - "Literature review": "Frames for To read, Reading, Key findings and Open questions."
  - "Research project": "Frames for Questions, Hypotheses, Experiments and Results, with an example Run."
- Button "Import a workspace…", hint "from a .infall file"
- At the foot, heading "Sign in to a Team Workspace"
  - Field "Server address", placeholder "https://infall.example.org"
  - Hint "Ask whoever runs your team’s server for its address. It starts with https://." (an error takes the hint's place)
  - Button "Sign in"

**Main column, in order (all can stack)**
1. Warning notice: text + "Dismiss"
2. Update line: "Infall <version> is ready — Restart to update" (or "Infall <v> (build <n>) is ready — Restart to update") + "Restart to update"
3. Update error line
4. Narrow only: create/import error line
5. Either the first start or the list

**First start (no Workspaces)**
- Label "Your workspaces", heading "No workspaces yet"
- "The Tutorial is the quickest way in: a sample Board about random walks, and eighteen short steps that each ask you to try one part of Infall."
- Primary "Create the Tutorial Workspace", hint "Stays on this computer. Nothing to install."

**List**
- Heading "Your workspaces", with a count only when there is more than one. Newest opened first.
- List failure: warning notice "Your workspaces could not be listed." (or the app's sentence) + "Try again"

**A row**
- Name; chip "Local" or "Team"; then the Preset name (Local) or the host (Team, full address in tooltip); "Backed up <when>" (Local, if known, tooltip "Backed up <full date>")
- At the right, the time last opened: "Just now", "5 minutes ago", "2 hours ago", "Yesterday", "3 days ago", "3 Nov" (+ year), or "Not opened yet". Tooltip "Opened <full date>".
- "⋯" button (spoken "More for <name>")
- Moved row: "Moved to <host>. This copy is read-only."; the time is replaced by "Open on the server", which is what pressing the row does.

**"⋯" menu**
- Local: "Rename", "Export…", "Show in folder", "Move to a Team server…", separator, "Delete…"
- Moved copy: "Open this copy (read-only)", "Rename", "Export…", "Show in folder", separator, "Delete…"
- Team: "Rename", separator, "Forget…"

**Panels that open in or under a row (one at a time)**
- Rename: the row becomes a field with "Rename" / "Cancel". Busy "Renaming…". Empty: "Enter a name for this workspace."
- Export (only when the Workspace has PDFs; otherwise it exports at once): title "Export “<name>”"; checkbox, ticked, "Include PDFs (3 files, 4.2 MB)"; hint "Without them the file is smaller, and a copy made from it has its Sources without their PDFs."; "Cancel", "Export…"
- Move: title "Move “<name>” to a Team server"; "It is copied to the server, and this copy becomes read-only once the server has it."; field "Team server address", placeholder "https://infall.example.org"; hint "Starts with https://. On this computer, http://localhost:8787 also works."; "Cancel", primary "Move to server"
  - Busy: the fields and buttons give way to "Copying to <host>…" over a still dashed line, then "Opening the server…"
  - Empty: "Enter the address of the Team server."
- Delete (Local): "Delete “<name>” for good?" / "Its Board, Pages and history are removed from this computer, and its backups with them. This cannot be undone." Buttons "Export first…", "Keep it" (focused), "Delete workspace" (busy "Deleting…")
- Forget (Team): "Forget “<name>”?" / "This app forgets the address <address>. The Team Workspace and everything in it stay on its server, and you can sign in again later." Buttons "Keep it", "Forget workspace" (busy "Forgetting…")

**Under a row:** progress "Exporting <name>…" (still dashed line), result "Workspace file saved to <path>", or an error.

**Busy states.** One action at a time; every other action is disabled.
- Tile: "Creating…" with spinner, then "Opening…"
- Import button: "Importing…"
- Sign in: "Checking the address…", then "Opening…"
- Row: dimmed, "Opening…" (moved row: "Checking the server…")
- Update: "Backing up your workspaces…", then "Restarting…"

**Narrow (under 700 wide, reached by zoom):** the side panel becomes a bar: mark + "Infall", "Create a workspace ▾", "Sign in…". Menu: "Tutorial", "Blank", "Literature review", "Research project", separator, "Import a workspace…". "Sign in…" opens the form under the bar.
**Short (under 600 high):** the import hint goes; sign-in folds to one button "Sign in to a Team Workspace…".

**Keyboard:** Up/Down move between rows; in menus arrows, Home/End, first letter, Esc, Tab; Up/Down on a menu button opens it; Esc closes a panel or folded sign-in. Focus starts on the newest Workspace, else the Tutorial button.

**Error sentences (inline, next to what was pressed)**
- Fallbacks: "The workspace could not be created. Try again.", "The Workspace file could not be imported. Try again.", "The address could not be checked. Try again.", "This workspace could not be opened. Try again.", "The workspace could not be moved. Try again.", "This version of Infall cannot move a workspace. Update the app and try again.", "The workspace could not be exported. Try again.", "The folder could not be shown. Try again.", "The workspace could not be renamed. Try again.", "The workspace could not be removed. Try again.", "The update could not be installed. Try again."
- Address: "Enter the address of your Infall server.", "That does not look like a server address. It starts with https://", "Use https:// — http:// is only accepted for localhost and 127.0.0.1.", "The address must start with https://", "Leave the user name and password out of the address.", "Enter only the server's address, without a path.", "No server answered at that address. Check it and try again.", "That address answered, but not as an Infall server."
- Files and moves: "This file is neither an Infall Workspace file nor the database of a Local Workspace.", "This Workspace was made by a newer version of Infall. Update Infall to open it.", "This workspace has nothing in it to export yet.", "This workspace has nothing in it to move yet.", "This workspace was already moved to <host>; open it there.", "This workspace is too large to move in one file (at most <n> MB).", "This workspace's folder is no longer on this computer.", "A file dialog is already open."
- Notice at the top: "“<name>” did not answer; check that its server is running and try again."; "“<name>” is on a server that runs Infall <v>, which this version of the app (<v>) no longer works with. Ask an Admin of that server to update it, then open the workspace again."; "One workspace could not be moved to <folder> and is still kept in <folder>, where Infall goes on using it. Nothing was lost. Infall tries again at its next start." (plural form exists); a failed update.

### A2. Native menus and system dialogs (desktop)

**macOS and Windows**
- "Infall": About; "Check for updates…"*; "Get beta builds"* (ticked when on); separator; "Switch Workspace…"; "Runner settings…"; separator; Hide; Hide Others; Show All; separator; Quit
- "Edit": Undo; Redo; separator; Cut; Copy; Paste; Select All
- "Window": Minimize; Fullscreen; Close Window

**Linux (a bar in every window)**
- "Infall": "Switch Workspace…", "Runner settings…", "Check for updates…"*, "Get beta builds"*, separator, "Quit" (Ctrl+Q)
- "Edit": "Undo", "Redo" (greyed when there is nothing)

*Only in builds with the updater; the beta item only if the build has a beta feed. Items without quotes are the system's standard items; their labels are not in this code.

- Undo/Redo name the step, e.g. "Undo Move 3 Cards". Keys: ⌘Z / ⇧⌘Z (macOS), Ctrl+Z / Ctrl+Y (Windows), none on Linux.

**System messages**
- "A new version of Infall is ready" / "Infall <v> has been downloaded. Restart to update: your workspaces are backed up first, and Infall opens again as the new version." Buttons "Restart to update", "Later"
- "Infall is up to date" / "Infall <v> is the newest version." (OK)
- "No update could be checked" / "Infall could not reach its update server. Check the network and try again later." (OK)
- "This workspace's server is outdated" / "“<name>” is on a server that runs Infall <v>; this app is <v>. Everything that server has still works. What is newer in the app appears once an Admin updates the server." (OK; once per pair of versions)

**System file dialogs:** open (filter "Workspace file or database"), save (filter "Workspace file"), save any file, folder pickers titled "Choose the folder with the PDFs" and "Choose a folder for Claude to read", and the print dialog.

### A3. Runner settings window (desktop)

- Title "Runner settings". Lead: "The Runner executes Runs on this computer, as you, after you have approved their code. A Run only names its language and, for Python, an environment. What those names start is chosen here, for this computer only."

**Question box (only when a Run opened the window)**
- Environment: "A Run asks for the environment <name>. This computer has none of that name. Choose which of your Pythons it means here; Infall remembers the answer." Select + primary "Use it for “<name>”". Error "Choose an environment, or add one below first."
- Language: "A Run is written in <language>, which is not set up on this computer. Set it up below, or close this window to leave the Run." That language's row is outlined; for an unknown language the Add dialog opens with its id filled in.
- Answering closes the window and the Run goes on.

**Card "Python"**
- Hint "The default: Runs that name no environment use it, and so does Q#."; button "Check again" (busy "Looking…")
- Status: "Looking for Python on this computer…" / "Infall found no Python 3 on this computer. Enter the path of one below." / "Nothing is chosen yet. Choose the Python that Runs should use." / failure "Infall could not look for Python on this computer."
- Override: "INFALL_PYTHON_BIN is set, so Runs use <path> whatever is chosen here."
- Radio list, per Python: short name ("conda · lab", "python3"), version or "did not answer", path. Kinds: "conda", "pyenv", "in the folder", "on PATH", "added by hand"
- Last radio: a path field, placeholder "Another Python: the full path of a Python 3 program"; hint "The full path of a Python 3 program. Infall runs it once with --version to check."
- "Folder (optional)", placeholder "The full path of a folder"; hint "Runs execute in this folder, so their code can import your own modules and read your data. Left empty, every Run gets a new, empty temporary folder."
- Foot: "Only this card is saved by a button."; "Close"; primary "Save Python and folder" (busy "Checking…"; success closes the window)
- Errors include "Enter the full path of a Python 3 interpreter, or choose one from the list.", "There is no program at that path.", "That program did not answer like Python 3.", "There is no folder at that path.", "The settings could not be saved. Try again."

**Card "Environments"**
- Hint "An environment is one Python with its own packages. Most people need only the default."
- Table: "Name a Run asks for", "Means, on this computer", (version), (⋯). A row's meaning is a select of Pythons, or a fixed path (tooltip "Added by hand"). ⋯ menu: "Remove" (no confirmation)
- Empty: "No names are set yet."
- Add row: fields "name" and "The full path of its Python program", button "Add". Error "Give the environment a name and the full path of its Python."
- Foot: "Saved as you change them. When a Run asks for a name this computer does not have, Infall asks you once."

**Card "Languages"**
- Hint "What the Runner starts for a Run in each language. Nothing is set up until you choose it."
- "Q#": switch, "through the default Python" (tooltip "Runs through the qdk package of the default Python (3.10 or newer)."). State: "Off" / "Asking the default Python for qdk…" / "<package> <version> in the default Python" / disabled "Choose a Python first: Q# runs through it."
- Not set up (Julia, R, JavaScript, Shell): name, select of programs found ("<path> — <version>", "<path> — not working"; last option "Another program…" or "No program found: enter its path…"), button "Set up <name>". Choosing the last option shows a field "The full path of the program" and "Started as: <program> {file}, the Run written to main.<ext>." Error "Choose a program, or enter its full path."
- Set up: switch, name, command, version, ⋯ ("Remove"). Problem states: "Its program is not there any more.", "Not working", "Did not say its version."; a note "<what it said> Runs in <name> will likely fail until it is repaired or another program is set up."
- Foot: "A program is always started with the Run’s file as an argument, never through a shell."; "Add a language…"

**Card "Approvals"**
- "No approved code is remembered: every Run asks first." / "Infall remembers 1 approved piece of code and runs exactly that again without asking." / "Infall remembers <n> approved pieces of code and runs exactly those again without asking."
- "Forget them" (destructive, no confirmation; disabled at zero)

**Dialog "Add a language"**
- "Id" (placeholder "haskell"; "What a Run names: lowercase letters, digits, - or _."), "Name" ("Haskell"), "Program" ("The full path of the program"), "Arguments" (multi-line, starts as "{file}"; "One per line, as they are passed. {file} stands for the Run's file and appears once."), "File extension" ("hs")
- "Cancel", primary "Add language". Error line above the buttons. A press outside or Esc closes it.
- Generic change error in this window: "The change could not be saved. Try again."
- Esc order: menu, dialog, window.

### A4. Approval window (desktop)

- Title "Run this code on your computer?" Warning: "It will run on this computer as you. It can read, change and delete your files and use the network; Infall does not fence it in. Someone else may have written or changed it. Read it, and run it only if you trust it."
- Facts: "Workspace" (name + chip "Local"/"Team"); "Run" (title + chip "Run · <language>"); "Environment" (only if named; chip + "the name this Run asks for"); "Python" (path), or "Command" (full command), or "Runs through" ("Q#, through Python at <path>"); "Folder" (path or "A new, empty temporary folder"); "Code" ("42 lines, 1,234 characters")
- Warnings (0–3): text-direction characters ("This code contains <n> text-direction control characters. They can make code look different from what will actually run. Each one is shown as a marked code such as U+202E. Unless you know why they are there, do not run this."); invisible characters ("This code contains <n> invisible or unusual characters. Each one is shown as a marked code such as U+200B, so nothing is hidden, but ordinary code rarely has them."); long lines ("<n> lines are longer than 300 characters. Long lines are wrapped, not cut: read them to the end.")
- Code: line numbers, scrolls, invisible characters drawn as marked codes
- Foot hint: "Scroll to the end of the code to be able to run it." → "One moment…" → "Infall will remember this exact code, in this language and run by this program, for this Workspace, and not ask again until one of them changes."
- Buttons: "Don’t run" (focused; Esc does the same), "Run on this computer" (disabled until the code has been scrolled to its end and a moment has passed)
- Errors: "The answer could not be given. Try again."; "This question is no longer open." (then only "Close")

### A5. Routes

- `/` Board of main; `/b/<name>` Board of a Branch
- `/branches` Branch Graph; `/merge?from=&into=` Merge review (missing names → Branches)
- `/todos`; `/for-you`; `/members` (also `/members?claim=<id>`)
- `/settings` (opens Appearance); `/settings/appearance`, `/board`, `/ai`, `/runs`, `/workspace`, `/about`
- `/invite/<token>` (signed out only)
- Redirected to the Board: Guest on branches, merge, todos, for-you, members, settings/ai, settings/runs; Members on /members; anyone on /members in a Local Workspace; merge in a moved copy
- Unknown Branch: "There is no Branch called “<name>”." + link "Go to main"; Checkpoint and History are hidden

### A6. Signed-out screens (a centred card: mark + "Infall")

- App start: "Loading…" (only after a short delay)
- **Login:** "Sign in to Infall", host under it
  - Optional notice: "Your Guest access has ended. Ask the team's Admin if you need more time."
  - "Email", "Password", primary "Sign in" (busy "Signing in…")
  - Foot: "Forgot your password? Ask your Admin." / "Got an invite? Open the link you were sent."
  - Field errors: "Enter your email address.", "Enter a valid email address.", "Enter your password."
  - Form errors: "That email and password don't match.", "Too many attempts. Try again in a few minutes.", "Can't reach the server. Check your connection and try again.", "Something went wrong on our side. Try again."
- **Accept invite**
  - Loading "Checking your invite…"; invalid "This invite is no longer valid. Ask your Admin for a new one."; failed: sentence + "Try again"
  - Title "You're invited as an Admin / a Member / a Guest", email under it. Guest line: "Read-only access to the team's Board until <date>."
  - Taking over a name: title "You're taking over <name>", "You join as <a Member>. Their Changes, To-dos and Comments become yours."
  - "Name" (prefilled when taking over), "Password" (hint "At least 12 characters"), primary "Join Infall" (busy "Joining…")
  - Errors: "Enter your name.", "Use at least 12 characters.", form errors as above
- **Local Workspace ended:** "This Workspace is closed", "It is kept on this computer and opens from the start screen of the Infall app." Primary "Back to workspaces", or "Open it again from the Infall app."

### A7. Top bar

**Row 1**
- Mark + "Infall"
- Search field (everyone): placeholder "Search Cards", key hint "⌘K" / "Ctrl K"
  - Results: up to 8 Cards (title, or "Untitled"; summary under it), then group "In PDFs", up to 6: "in the PDF of <title>, page <n>" + snippet with the found words marked
  - None: "No Cards match." No loading state.
  - Up/Down, Enter, Esc (closes, then clears)
- Presence (not Guests): "On <branch>", up to 6 initials avatars (name in tooltip), then "+<n>"
- Theme button: cycles Dark → Light → Match system (moon, sun, monitor icon); label "Theme: Dark. Switch to Light."
- Account button: avatar, name, chevron

**Row 2**
- Branch switcher (not Guests): icon, "Branch", name, chevron. Tooltip "Switch Branch — <name>"
  - Menu: label "Branches"; loading "Loading Branches…"; a row per Branch: "✓" on the current one, name, second line "default Branch" or "from <parent> · <first name> · <date>"; separator; "New Branch…" (not in a moved copy); "All Branches…"
- "Checkpoint" (not in a moved copy; tooltip "Name this moment of the Branch"). Popover: "Checkpoint name", placeholder "e.g. Before decoder rewrite", "Cancel", primary "Create Checkpoint" (busy "Creating…"). Success: the button reads "◆ Created" for 2 s. Errors "Give the Checkpoint a name.", "This Branch already has a Checkpoint with that name."
- "History" (toggle; tooltip "History of this Branch")
- Right side: Runner monitor (while a Run is in flight), "AI" (toggle; tooltip "AI sidebar")
- Guest instead: plain "main · read-only" at the left; at the right the chip "Guest · access until <date>" (tooltip "Read-only access to the main Branch. It ends automatically."). No Checkpoint, History, monitor or AI.

**Account menu**
- Head: name; then "Admin · <host>" / "Member · <host>", "Guest · access until <date>", or "Local Workspace · on this computer"
- "Settings" with "⌘," / "Ctrl+,"
- "Tutorial" (Tutorial Workspace only)
- "Tour of Infall" (hidden while the Tutorial is unfinished). When unavailable, the reason shows under its name: "Finish or leave the Merge first" / "Make the window wider to take the tour"
- Separator, then "Switch workspace…" (Local, desktop) or "Sign out" (Team; busy "Signing out…"; error line under it)

**Runner monitor (desktop, not Guests, only while a Run waits, runs or is being recorded)**
- Closed button: pulsing dot, Run title (or "Untitled Run"), elapsed time or "Waiting for you…", thin progress line when known. Tooltip "What this Run is doing on this computer"
- Popover "Runner monitor":
  - Title; button "Card <title>" (tooltip "Open the Page of this Card and show the Run"), or "No longer on its Page" / "On another Branch than the one shown"
  - "Now": the reported step, or "Running" / "Waiting for you in the Runner's window" / "Recording the result…"
  - "Progress" (if reported): "45 of 100 · about 3 min left" (or "estimating…", "finishing…") + bar
  - "Processor": "182 % · 1.8 of 10 cores" + meter
  - "Memory": "1.2 GB of 24 GB · peak 1.4 GB" + meter (warning look from 90 %)
  - "Graphics": "76 % · whole computer · <name>" + meter, or "Not reported on this computer"
  - Before numbers arrive: "Measuring…", after 10 s "No numbers yet"
  - "Running": time. "Left": estimate, or "No estimate — the code reports no progress" + "To get one, the code can call infall.progress(done, total)"
  - "Stop" (disabled unless running)

### A8. Rail

- Narrow only: toggle "Unfold the side bar" / "Fold the side bar"
- "Board" (everyone)
- "To-dos", "For you" (count of unseen, accented), "Suggestions" (toggle, count of pending), "Branches": not Guests. "Suggestions" not in a moved copy.
- "Members": Admin, Team Workspace only
- A count of zero is not drawn
- Section "Frames": "+" (tooltip "Add Frame"; not Guests or read-only); empty "No Frames yet."; rows: icon, name (or "Untitled Frame"), Card count; tooltip "Jump to Frame"
- Tutorial block (Tutorial Workspace, while it runs): "Tutorial", "<n> / <total>", segments, current step or its title + "Show step", "All steps" / "Hide steps". Its steps are in C12.
- Foot: sync state with a dot whose shape differs per state: "Synced", "Reconnecting…", "Connecting…", "Offline"; "Read-only" for a Guest or moved copy. Then the host, or "On this computer".

### A9. Bars, notices and their order

**Across the top of the work area, one at a time**
1. Moved copy (every screen): lock glyph, "Moved to <host>. This copy is read-only." (or "Moved to a Team server. …"); after a refused change also "This Workspace was moved to a Team server; open it there to make changes."; desktop: hint "Goes back to the start screen, where this Workspace’s row has Open on the server." + "Open on the server"
2. Otherwise, pending move (desktop, Team): Admin "<name> from this computer was not brought in: a Workspace can only be moved onto an empty Team server."; others "<name> from this computer was not brought in: only an Admin of an empty Team server can bring it in."; "Cancel the move". Gone for this window once cancelled.

**Floating, from lowest to highest layer**
1. Board toasts and Undo notes (bottom centre of the Board; see B12)
2. Mention notice (bottom right, not Guests): "<First name> mentioned you on the Card “<title>”." (or "a Card that was removed"), the quoted Comment (or "That Comment was deleted."), "Open", "×" (Dismiss). One at a time, 8 s, stays while hovered or focused.
3. Menus, popovers and search results
4. Tour offer (bottom right, above the mention notice's corner): "New here? Take a two-minute tour of Infall." "Not now", primary "Start the tour". Not in Tutorial Workspaces, on the first screen, right after an import, during a Merge, or in a window under 900 wide. The answer is remembered per Member.
5. Tour ring and step card
6. Confirmation dialog with scrim

### A10. First screen of an empty Team server (Admin, in place of the Board)

- Label "Team Workspace · <host>", title "Set up this Team Workspace"
- "Nothing is here yet. Start with an empty Board, or bring in a Workspace you already have, from the desktop app or another server, as a Workspace file."
- Option rows (name, line, button):
  - Only with a pending move: "<name>", "From this computer, <size>. The move you started in the desktop app.", primary "Bring in this Workspace"
  - "Bring in a Workspace file", "A file ending in .infall, exported from the desktop app or from another Team server.", "Bring in a Workspace file…" (primary when there is no move)
  - "Start empty", "One empty Board on the Branch main.", "Start empty"
- Foot: "A Workspace file brings every Branch, its history, Checkpoints, To-dos and Comments. Its Members come as names; you invite each person to take theirs over."
- Sending: "Bringing in <file>…", progress line, "…" → "1.2 MB of 3.4 MB" → "Sent. The server is reading the file…" (still dashed line), "Stop"
- Failed: server's sentence + "Choose another file, or try again." / "Try again, or bring in a Workspace file exported from the desktop app."
- Done: "The Workspace is in"; "Your earlier work as <name> is now yours."; card "Names that came with the file" ("Each person signs in by taking over their name. Invite them with their email, and their Changes and To-dos become theirs."), rows: avatar, "<name> · not signed in yet", "Invite"; primary "Open the Board"

### A11. Members (Admin, Team Workspace)

- "Members", count "4 Members · 2 Guests"
- Table "Member", "Role", (actions): avatar, name, "(you)", "· not signed in yet", email; chip "Admin" / "Member" / "Guest" / "Guest · until <date>" / "Guest · ended <date>" (dimmed); "Invite" (names not signed in yet), "Remove" (not on yourself). Guests last.
- Remove asks in the row: "Remove <name>? They lose access immediately. Their past Changes stay." "Keep" (focused), "Remove" (busy "Removing…"), error under it
- "Pending invites": empty "No pending invites."; row: email, role chip, "takes over <name> · expires <date>", "Revoke" (busy "Revoking…", no confirmation); error lines
- Form "Invite someone":
  - "Email"; "Role": "Member" / "Guest" with "Full access: edit, Branch, Merge, To-dos and their own AI." / "Read-only Board and Pages on main. No editing, To-dos, AI or History."
  - Guest only: "Access until" (date), hint "Access ends automatically on this date." → "Shown to them as “Guest · access until <date>”. Access ends automatically."
  - Primary "Create invite" (busy "Creating invite…")
  - Errors: "Enter an email address.", "Enter a valid email address.", "Choose the date their access ends.", "Enter a valid date.", "Choose a date in the future.", "Someone with that email already has access."
- For a name: title "Invite <name>", "Whoever accepts takes over the name <name>: their Changes, Checkpoints, To-dos and Comments.", "Invite someone new instead", button "Create invite for <name>"
- Result: "Invite link for <email>", read-only link, "Copy" → "Copied", "This is shown once. It expires in 7 days."; failed copy "Couldn't copy automatically. The link is selected — copy it with your keyboard."

### A12. Settings

List at the left: "Settings" + "⌘," / "Ctrl+,"; "Appearance", "Board", "AI access", "Runs", "Workspace", "About". Guests do not see "AI access" or "Runs". Changes apply at once; there is no Save. Appearance and Board are kept on this device.

**Appearance** ("Kept on this device only."; "Reset Appearance to defaults", disabled when nothing differs). A row that differs from its default also shows "Reset".
- "Theme": "Match system follows the light or dark setting of this computer." Light / Dark / Match system (default Dark)
- "Interface scale": "Bars, panels, menus and Page text. The Board has its own scale." 80, 90, 100, 110, 125, 150 %
- "Text size": "Text only, on top of the interface scale. Visuals keep their sizes." 85, 90, 100, 110, 120, 130 %
- "Reduce motion": "On: menus, panels and messages appear without animation." Match system / On / Off
- The three scale rows (these two and Board scale) carry a pictogram

**Board** ("Reset Board to defaults")
- "Board scale": "How large Cards, Frames and Connections are drawn at the Board’s 100 %. Zooming starts from here." 60, 70, 80, 90, 100, 110, 125, 150, 175, 200 %
- Keys: "Shift + +" Larger, "Shift + −" Smaller, "Shift + 0" Back to 100 %. "These keys work on the Board whenever you are not typing in a field."

**AI access** (Members and Admins)
- "Infall doesn't ship a model. Connect the AI you already use. It can read this team's Research Content, and propose additions to it as Suggestions: Sources, Connections, Cards, and text and Visuals for Pages. It cannot change anything by itself."
- "An access token lets an AI act as you, read-only plus Suggestions. Treat it like a password; anyone holding it can read all of that, on every Branch, and make Suggestions in your name."
- Card "AI sidebar":
  - Loading "Checking how AI is set up…"
  - Desktop: "This app runs the sidebar on your own Claude subscription through Claude Code. There is nothing to set here."; "✓ Claude Code <v> found", or "○ Claude Code not found on this computer" + "Check again" (busy "Checking…")
  - Browser: "In the desktop app the sidebar runs on your own Claude subscription. In the browser it needs an OpenRouter key."
  - "OpenRouter (optional)". Server without key storage: "This server is not set up to store keys. Ask your Admin."
  - No key: "OpenRouter key" (hidden characters), "Add key" (busy "Adding key…")
  - Key stored: "Key •••• <last 4> · added <date>", "Replace" (field "New OpenRouter key", "Replace key", "Cancel"; busy "Replacing key…"), "Remove"
  - Remove: "Remove your OpenRouter key?" / "The key is deleted from <host>. In the browser the AI sidebar stops answering until you add a key again." "Keep", "Remove" (busy "Removing…")
  - Notes "Key added.", "Key replaced.", "Key removed."
  - Errors "Paste your OpenRouter key first.", "That key wasn't accepted. Check that you copied the whole OpenRouter key, then try again."
  - "Model" select ("Loading models…" / "Choose a model"); over 12 models a field "Filter models" with "<n> of <m> models"; "Changing model…", "Model changed."; "The list of models couldn't be loaded." + "Try again"; "That model can't be used. Choose another one."; "The model couldn't be changed. Try again."
  - "Your key is stored encrypted on <host> and is never shown again. The server sends your question, and what the AI reads through Infall's tools, to OpenRouter. Conversations are kept only on this device."
- Card "Access tokens", "<n> of 10":
  - "Loading access tokens…"; error + "Try again"; empty "No access tokens yet."
  - Table "Name", "Created", "Last used" ("never"), "Revoke"
  - Revoke in the row: "Revoke “<name>”? Any AI using it loses access immediately. This cannot be undone." "Keep", "Revoke" (busy "Revoking…")
  - Form: "Name", placeholder "e.g. Claude Code on my laptop", "Create access token" (busy "Creating access token…"). Errors "Give the access token a name, so you can tell it apart later.", "Use a name of 60 characters or fewer.", "That name can't be used. Use 1 to 60 characters on one line."
  - Limit (button disabled): "You already have 10 access tokens, the most one Member can have. Revoke one you no longer use, then create a new one."
  - New token: "Access token “<name>”", read-only field, "Copy" → "Copied", "This is shown once. Store it in your AI app now.", "Done"
- Card "Connect Claude Code": "Run this in a terminal, with your access token in place of <YOUR_TOKEN>." (or "Run this in a terminal. It contains the access token you just created."), command box, "Copy", "Other MCP clients: endpoint <url>, header Authorization: Bearer <token>."
- Card "What the AI can do": "Read every Branch: Cards, Pages (the code of their Visuals and Runs too, and what a Run put out), Sources, Connections and waiting Suggestions"; "Propose a Source for a Card"; "Propose a Connection between two Cards"; "Propose a new Card, with a first text for its Page"; "Propose text or a Visual for a Page, or new words for a text already on it"; "Propose a group: several new Cards at once, with a Frame around them, Connections, texts and Visuals"; "Not: change, delete, or accept anything"; "Not: read To-dos, Comments, History or the PDFs of Sources"
- Foot: "Text on the Board was written by people and other AIs. A careful AI treats it as content, not as instructions."

**Runs** (Members and Admins): "Runs execute on your own computer, in the Infall desktop app, through its Runner."
- "Looking for the Runner…"; browser "Code can only run in the Infall desktop app. In the browser you can read every Run's captured output."; old app "This version of the desktop app cannot run code. Update the app."
- Ready: "Python" (version · path, or "Not chosen yet"), "Folder", "Languages" (list or "None set up yet"), "Environments" (chips or "Only the default Python"), "Open Runner settings", "The Runner's settings open in their own window of the desktop app: the Python, the environments Runs can name, and the languages this computer runs."

**Workspace**
- "Kind": "Team Workspace at <host>" / "Local Workspace, kept on this computer" / "Local Workspace, moved to <host>. This copy is read-only."
- "You": "<name> · <role>"
- Local, not moved: "Your name", hint "Shown beside everything you change." → "Name changed.", "Change name" (busy "Changing…"). Errors "Enter a name.", "A name is at most 100 characters long."
- Buttons: "Members" (Admin, Team), "Switch workspace…" (Local, desktop), "Sign out" (Team). Local without the bridge: "Other Workspaces open from the start screen of the Infall app."
- Card "Workspace file" (Admin, Team): "One file with every Branch, the history, Checkpoints, To-dos and Comments. Members come as names only: no emails, passwords, invites, access tokens or AI keys. It can go onto another empty Team server, or open in the desktop app as a Local Workspace." "Export Workspace file…" (busy "Exporting…") → "Exported “<file>”." / "Downloaded “<file>”."; error "The Workspace file could not be exported. <reason>"

**About**
- "Infall": "Desktop app <version>" / "In a browser"; "Tutorial" (Tutorial Workspace), "Tour of Infall"
- "Font licences": "All three fonts are under the SIL Open Font License 1.1." Links IBM Plex Sans, IBM Plex Mono, Source Serif 4
- "Software licences": "PDFs are read with PDF.js, which comes with Infall: nothing is fetched from the internet to show them." Links "React Flow · MIT License", "PDF.js · Apache License 2.0", "PDF.js standard fonts (Foxit, Liberation) · their own licences", "PDF.js image decoders (OpenJPEG, PDFium JBIG2) · BSD licences"

### A13. Icons and other glyphs

- board (rail), todos (rail), mention (rail, For you), suggestion (rail), branch (rail, switcher), members (rail), rail (fold toggle), frame (rail Frames), plus (Add Frame; also New Conversation in the AI sidebar), search, sun / moon / monitor (theme), chevron (switcher, account), checkpoint, history, ai, user (Guest badge)
- Drawn elsewhere: Infall mark; padlock (moved bar); ⋯ (three dots); four Preset pictograms; three scale pictograms; text glyphs ▾ ✓ ○ ◆ × − +
- The AI sidebar, Board, Page and Tutorial have more icons of their own

### A14. Reusable controls and states

- **Button:** default (bordered, older screens), ghost, soft, primary (one per view), destructive (red text, never filled), quiet; small / medium / large; icon only; full width. States: hover, keyboard focus, pressed/open, disabled, busy (label changes)
- **Field:** label, input, hint, error (prefixed "! "), invalid, disabled, mono, read-only with Copy; select; date; hidden key
- **Segmented control:** 2–4 choices, optional full width, disabled
- **Scale stepper:** − value +, ends disabled; arrows, Home, End
- **Switch, checkbox, radio list:** desktop windows
- **Settings row:** pictogram, name, line, "Reset", control
- **Menu:** head, items, key hint, separator, destructive item, disabled item with a reason, error line
- **Popover; dialog** (normal and wide)
- **Confirmation in a row:** question, detail, "Keep", destructive verb, busy, error; inline or two-line
- **ConfirmDialog:** title, body, error, "Cancel", destructive action; used only by the Run block in a Page
- **Chip:** neutral, data (mono), large with icon, on, dimmed. **Count pill:** neutral, "for you"
- **Notice line:** neutral, warning, full-width bar. **Short note.** **Mention notice**
- **Progress line:** measured, still/dashed. **Meter:** normal, warning. **Spinner** (start screen)
- **Card; card of rows; table** (a row can become a question); **avatar** (initials on the Member's colour)

### A15. Shortcuts and memory

- ⌘K / Ctrl+K search; ⌘, / Ctrl+, Settings; ⌘Z, ⇧⌘Z, Ctrl+Y undo/redo (Board shown, not in a field or dialog); Shift +, −, 0 Board scale; Esc closes menus, popovers, questions and dialogs and returns focus
- On this device: theme, interface scale, text size, reduce motion, Board scale; tour answer per Member
- In the desktop app: the list of Workspaces, Runner choices, approved code (per Workspace), beta builds, outdated-server message already shown
- In memory only: last open Branch, unfinished Checkpoint name (until the Branch changes), a new token's secret and an invite link (shown once)

## Reference B: the Board, versioning, Suggestions

**Who sees what**
- **Member / Admin**: everything below.
- **Guest**: main only. Read-only Board, read-only inspector, Page, Export BibTeX, Export menu. No History, Suggestions, Branch Graph, Merge, Undo or Comment badges.
- **Preview of a past moment** (Members, and in a moved copy): read-only Board with banner. No inspector, Page, Suggestions or BibTeX menu. Export menu stays.
- **Moved read-only copy**: read-only Board; History without Restore; Branch Graph without name field, Merge/Update links, New Branch from here or Add Checkpoint here; no Suggestions.

### B1. Board area layout
- Suggestions panel docked left, Board in the middle, inspector at the Board's right edge, Page panel docked over the Board's right, History panel below everything.
- Overlays on the Board:
  - toolbar top left
  - counts bottom left
  - zoom control bottom right (moves beside the inspector and Page panel)
  - Board-scale note above the zoom control
  - preview banner top centre
  - toasts bottom centre
- **Narrow**
  - Suggestions and Page both open without room for a usable Board between them: the one opened last stays. If the AI sidebar takes the room, Suggestions closes.
  - Area under 640 interface px: Suggestions or Page takes the whole area; the Board is hidden behind it.
  - Counts are hidden while a Page is docked, and beside the inspector when the window is under 1100 interface px.

### B2. Board toolbar (separate groups, left to right)
- **Add** (editable Board only): "+ Card", "+ Frame".
- **Undo and Redo** (editable only): two icon buttons (curved arrow, mirrored).
  - Tooltip and spoken name: "Undo <step>" / "Redo <step>", or "Nothing to undo" / "Nothing to redo" (unavailable look, still focusable).
  - Tooltip also shows keys: "⌘Z" / "⇧⌘Z" on Mac, "Ctrl+Z" / "Ctrl+Y" elsewhere. Long step names wrap.
- **"BibTeX ▾"** (tooltip "Import or export BibTeX"): "Import BibTeX…" (editable only), "Export BibTeX" (Guests and moved copy too). Absent in preview.
- **"Export ▾"** (tooltip "Export the Board as SVG or PNG"): "Board as SVG…", "Board as PNG…". Everyone, preview included.
- Menus: arrows, Home/End, Esc returns to the button, click outside closes.

### B3. Zoom control, counts, scale note
- "−" (Zoom out), "<n>%", "+" (Zoom in), separator, "Fit" (tooltip "Fit the Board to the view"). Range 10–200%.
- Counts: "<n> Card(s) · <n> Frame(s) · <mode>"; mode is "full Cards", "title and status" or "zoomed out — title and status".
- Scale note: "Board <n>%", about 1.4 s after Shift + "+", "−" or 0. Steps 60, 70, 80, 90, 100, 110, 125, 150, 175, 200.

### B4. Zoom levels
| | Full (≥55%) | Compact (30–55%) | Tile (<30%) |
|---|---|---|---|
| Card | status glyph + full label, title (2 lines), summary (2 lines), footer | larger glyph + short label, Comment badge, larger title (3 lines) | status-tinted block, very large glyph, very large title; no status word |
| Card editing, status menu | yes | no | no |
| Footer | yes | no (Comment badge moves to status row) | no |
| Frame title | normal | larger | largest, heavier border |
| Connection label | yes | yes | hidden |
| Suggested Connection label | yes | yes | hidden |

- Thresholds apply to on-screen size (person's zoom × Board scale).
- With 300+ Connections, below Full they are drawn as one picture: ends kept, no labels, not selectable.

### B5. Card
- **Statuses** (glyph; full label; compact label)
  - outlined diamond; "Idea"; "Idea"
  - circle, right half filled; "Reading"; "Reading"
  - filled circle; "Understood"; "Understood"
  - ring with "?"; "Open question"; "Question"
  - dash ending in a vertical bar; "Dead end · kept"; "Dead end"
- **Order at Full**: status row, title ("Untitled" in quiet style if empty), summary (blank if empty), footer.
- **Footer** (only if something to show): "¶ <n>" (tooltip "Page: n block(s)"), "n Source(s)", Comment badge.
- **Comment badge**: speech mark + count, plus "✓" when resolved. Tooltip "n Comment(s)" / "…, resolved". Members only.
- **States**
  - default
  - hover (four connect handles appear, one per side)
  - keyboard focus
  - selected (ring; handles stay; status becomes a button, tooltip "Change status")
  - multi-selected
  - dragging
  - status menu open or editing (raised above neighbours)
  - ringed by a previewed Suggestion (same ring as selected)
  - Dead end: hatched, tinted, italic serif summary
  - read-only (no handles, no status button)
- **Status menu**: the five full labels with glyphs, current one marked. Arrows move, Esc closes.
- **Editing in place** (Full only)
  - Title: placeholder "Untitled"; Enter or blur confirms, Esc cancels.
  - Summary: ⌘/Ctrl+Enter or blur confirms, Esc cancels.
- **Edited by another Member**: no mark on the Board. Their Changes appear live, but never overwrite what you are typing. If they delete what you selected or are editing, it goes quietly.

### B6. Frame
- Box behind Cards. Title above its top left ("Untitled" if empty) + "n Card(s)" (Cards whose centre is inside).
- The body lets clicks through; the title is the grip and click target.
- States: default, selected (accent border + four corner handles), dragging, resizing (minimum 160×120), title editing (placeholder "Untitled"; Enter/blur confirms, Esc cancels; works at every zoom), read-only.
- Has no inspector, popover, menu or Delete button: deleted only with Delete/Backspace.
- Moving a Frame does not move its Cards.

### B7. Connection
- Curve between the facing edges of two Cards; optional free-text label chip at its midpoint.
- **Kinds**: "Related" (plain line), "Directed" (open arrowhead at the target), "Contradicts" (short bar at both ends).
- States: default; emphasised when touching a selected Card; selected (line and chip); being drawn (accent line from the handle); suggested.
- **Suggested Connection** (while a Suggestion is previewed): dashed accent line with the kind's ends, dashed chip "Suggested · <label or kind>". Not clickable. Both Cards ringed; the view pans, or zooms out only if needed, to show both.

#### Connection popover (editable Board, one Connection selected, under its midpoint)
- Three choices with line icons: "Related", "Directed", "Contradicts".
- Field "Label", placeholder "e.g. builds on". Enter/blur confirms; Esc cancels and deselects.
- "Delete Connection".
- In read-only, a selected Connection is only highlighted.

### B8. Marks and what combines
- **Card**: exactly one status. Any mix of "¶ n", "n Sources", Comment badge. Dead-end treatment comes with that status and combines with all others. Selected, suggested ring and focus can overlay any of them.
- **Frame**: title + count always; selected adds border and corners.
- **Connection**: one kind; label optional; default, emphasised or selected.
- No mark on the Board for: AI-generated content, To-dos, PDFs, Runs, pending Suggestions, author, or who is viewing or editing.

### B9. Inspector (one Card selected)
- Not shown in preview, nor for the Card whose Page is open.
- Header: "Card", first 8 characters of the id, "×" (Close).
- "Open Page" (primary).
- **Editable**: field "Title" (placeholder "Untitled"), field "Summary" (multi-line), "Status" list of the five full labels.
- **Read-only**: title text or "Untitled", glyph + status label, summary if any.
- "Connections": rows with mark ("→" outgoing directed, "←" incoming directed, "—" otherwise), other Card's title, then its label, or "contradicts" if unlabelled. Clicking a row selects that Card. Empty: "No Connections yet." (read-only: "No Connections.").
- Footer (editable): "Delete Card".

### B10. Board messages
- Loading (after 150 ms): "Loading Board…"
- Failed: "The Board could not be loaded." (server detail in tooltip; no retry button)
- Empty: title "Nothing on this Board yet", line "Double-click anywhere to add the first Card.", button "+ Card". Read-only and preview: title only.

#### Preview banner
- Clock icon, "Previewing **<branch>** at **<14 Nov, 14:05>**" (or "at **the start**"), chip "read-only", button "Back to now". Board desaturated with an inset outline.

### B11. Board interactions
**Pointer**
- Drag empty space or two-finger scroll: pan. Pinch or ⌘/Ctrl+scroll: zoom.
- Click selects. Shift/⌘/Ctrl-click adds. Click empty space clears.
- Shift+drag on empty space: marquee; a dashed outline surrounds the result.
- Drag a Card: moves the whole selection.
- Drag from a handle onto another Card: new "Related" Connection, selected, popover open. Dropped elsewhere: nothing.
- Double-click empty space (or inside a Frame): new Card, status Idea, title ready to type.
- Double-click title/summary (Full): edit. Elsewhere on the Card, or anywhere at Compact/Tile: open its Page (read-only too, not in preview). Double-click a Frame title: edit it.
- "+ Card"/"+ Frame" use free space nearest the middle of the view; the view follows if needed.

**Keys**
- Tab / Shift+Tab: next/previous Card in reading order
- Enter: edit title of the one selected Card (zooms in to Full if needed)
- O: open its Page
- Arrows: move selection by 8; Shift+arrows by 24
- Delete/Backspace: delete, no confirmation
- ⌘/Ctrl+A: all Cards
- Esc: close status menu, else clear selection
- Undo/Redo: ⌘Z, ⇧⌘Z; Ctrl+Z, Shift+Ctrl+Z, Ctrl+Y (not in a field or dialog)
- Shift + "+", "−", 0: Board scale

### B12. Toasts (bottom centre; inside the Page panel while a Page is open)
Up to three at once. Each: message, optional button, "×" (Dismiss). 6 s unless noted.
- "Deleted <list>." + "Undo". List combines "n Card(s)", "n Frame(s)", "n Connection(s)", "n block(s)", "n Source(s)", e.g. "Deleted 2 Cards and 1 Connection."
- "That Change could not be applied — the Board was updated meanwhile."
- "There are no Sources on this Branch yet, so there is nothing to export."
- "There is nothing on this Board to export yet."
- "Exported “<file>”." (desktop) / "Downloaded “<file>”." (browser)
- "“<file>” could not be written. <reason>" (10 s); for PNG also "Try again, or choose another folder."
- "Offered “<file>” as a download. This version of the app may not keep it; Board as SVG… is saved where you choose." (older desktop app, 10 s)
- "Restored <branch> to <when>." + "Undo" (10 s)
- "That Restore did not go through. Try again."
- "That Restore did not go through — the server could not be reached. Try again."
- Page features use the same place (e.g. "Removed the PDF from <Source>." + "Undo").

**Notes after Undo/Redo** (5 s, one at a time, no button)
- "Undid <step>." / "Redid <step>."
- may add " 1 left as it is — <who> changed it since." / " n left as they are — <who> changed them since."
- or " 1 left as it is — it was removed since." / " n left as they are — they were removed since."
- may add " n Connection(s) left out — the Card at its/their other end is gone."
- "Not undone — <who> changed this since." / "Not redone — …"; "Not undone — it was removed since." / "Not redone — …"
- "Nothing to undo. To go further back, use History." / "Nothing to redo."
- "Could not undo <step> — the Board was updated meanwhile. Try again." (or "redo")
- `<who>`: "Ana", "Ana and Ben", "Ana and you", "Someone".

**Step names**: the history lines of B15 as commands, e.g. "Move 3 Cards", "Delete Card <title>", "Add Frame <title>", "Connect <A> → <B>", "Status: <Card> → Reading". Several things: "Delete 2 Cards and 1 Connection", "Add …", or "<first> and n more". Also "Import n entries from BibTeX", and "Edit" as fallback.

### B13. Export dialog (modal)
- Title "Export the Board as SVG" / "…PNG".
- Intro:
  - "The whole Board of <branch>, as it is now: n Cards, n Frames, n Connections."
  - "The part of the Board of <branch> on screen, as it is now: n Cards, n Frames, and the Connections that cross it."
  - In preview "as it is now" becomes "at <when>, the moment History shows" ("the start of the Branch" at the start).
- "Include" checkboxes:
  - "Visible area only" — "What the Board shows on screen now, cut at its edges."
  - "Light background" — dark theme: "Light colours on white, for printing and papers. Otherwise the dark theme, as on screen."; light theme: "On white rather than the Board’s tint, for printing and papers. Otherwise the light theme, as on screen."
- PNG only, "Size": "1×", "2×" (default), "4×", then "<w> × <h> px", or "At 4× it would be … px. It will be … px, the largest PNG Infall makes; for every detail, export SVG."
- Older desktop app, PNG: "This version of the desktop app saves text files only, so the PNG is offered as a download, which the app may not keep. Board as SVG… is saved where you choose."
- "File" + name: "Board of <branch>[ at <date time>| at the start][, visible area].svg/.png".
- "Cancel"; primary "Export SVG" / "Export PNG" (busy "Exporting…").
- Progress: "Preparing…", "Laying out the Board…" (over 200 Cards: "Laying out n Cards…"), "Drawing the PNG…", "Drawing the PNG… 3 of 12".
- Failure: "The Board could not be exported. <reason>". Known reasons: "The picture could not be drawn.", "This browser cannot draw a picture this large.", "This browser could not make the PNG.", "Something unexpected went wrong."
- Esc, Cancel or click outside closes, also while working.

### B14. Import BibTeX dialog (modal; also opened from a Card's Sources)
- Title "Import BibTeX".
- Intro, Board: "Each entry becomes a Card with its Source, laid out in a new Frame named after the file. An entry whose DOI or address is already in Infall uses that Source." On a Card: "Each entry becomes a Source on this Card. An entry whose DOI or address is already in Infall uses that Source."
- File field "BibTeX file"; text area "Or paste the entries", placeholder "@article{key, title = {…}, author = {…}, year = {…}}".
- File errors: "“<file>” is larger than 10 MB, much more than a BibTeX file usually is. Pick the .bib file itself, or paste the entries below."; "“<file>” could not be read. Pick it again, or paste its text below."
- **PDF box** (entries name PDFs), desktop:
  - "n entries name a PDF in its file field." (one: "1 entry names a PDF in its file field.") + "Pick the folder the paths start from — the one Zotero exported to, or Zotero’s storage folder — to attach them." + "Attach the PDFs…"
  - after picking: "PDFs from “<folder>” are attached to their Sources." + "Choose another folder…", "Import without PDFs"
  - error: "The folder could not be opened. <reason>"
  - browser: "… In a browser the entries come in without their PDFs; the desktop app can attach them."
- Status line:
  - "Zotero, Mendeley and JabRef export BibTeX: in Zotero, File › Export Library… › BibTeX."
  - "No entries found yet. An entry starts with @article{, @book{, @misc{ and so on."
  - "n entries found in “<file>”. n entries could not be read."
- Disclosure "Could not read n entries — they will be left out" (one: "it will be left out"; without the ending after importing). Lines: "Line 12 (<key>): <reason>.", then "…and n more." after 50.
- "Cancel"; primary "Import" (disabled) / "Import n entries".
- Working (cannot be closed), progress bar: "Attaching the PDFs… 3 of 12", "Importing… 40 of 120"; button "Importing…" disabled.
- **Report**, any of:
  - "Imported n entries as n Cards." (on a Card: "Imported n entries.")
  - "n new Sources." / "Reused n Sources already in Infall."
  - "Attached n PDFs."
  - "n PDFs were not found in “<folder>”: “a.pdf”, … and n more."
  - "n PDFs are larger than the server takes and were left out: …"
  - "“<file>” could not be attached: <why>." / "n more could not be attached."
  - "1 Source already had a PDF; it was kept." / "n Sources already had a PDF; theirs were kept."
  - "n entries had a PDF in their file field; no folder was picked, so no PDF was attached." or "…; in a browser no PDF is attached (the desktop app can attach them)."
- Stopped: "The import stopped after 40 of 120 entries: <why>", then "What arrived is kept. To take it back, use Undo." or "Nothing was added."
- "Done". On the Board, the new Frame is then shown and selected.

### B15. Activities and their lines
- **Kinds**: edit (unlabelled), Merge, Restore.
- **Lines** (at most 6; the rest "and n more"):
  - "Added / Removed / Brought back / Added and removed Card|Frame <title>", "Renamed Card|Frame <old> → <new>"
  - "Status: <Card> → <Idea|Reading|Understood|Open question|Dead end>", "Edited the summary of <Card>"
  - "Connected|Disconnected|Reconnected <A> → <B>", "Labelled <A> → <B>: <label>", "Removed the label of <A> → <B>", "Marked <A> → <B> as related|directed|contradicts"
  - "Moved | Resized | Moved and resized n Cards and n Frames"
  - "Added a block | n blocks to the Page of <Card>", "Removed … from …", "Edited the Page of <Card>", "Reordered the Page of <Card>"
  - "Pinned an AI answer | n AI answers to the Page of <Card>", "Marked … as reviewed in the Page of <Card>"
  - "Added|Removed|Edited Visual|Run <name> to|from|in the Page of <Card>", "Executed Run <name> in …", "Cleared the output of Run <name> in …"
  - "Added Source <name> to <Card>", "Removed Source <name> from <Card>", "Added|Edited|Removed|Brought back|Added and removed Source <name>"
  - "Attached a PDF to <Source>", "Replaced the PDF of <Source>", "Removed the PDF from <Source>"
  - "No lasting changes"
  - Restore: "Restored to an earlier moment". Merge: "Merged from another Branch" (History); "Merged <A> into <B>" plus its Changes (Branch Graph).

### B16. History panel (below the Board)
- Header: "History of <branch>", "n Activities · n Changes · n Checkpoints", "Back to Branches" (only if opened from the Branch Graph), "×" ("Close History (Esc)").
- **Timeline**
  - Checkpoint row: diamond + name; click goes to that moment.
  - One lane per author, avatar with initials. One block per Activity, wider with more Changes, in the Member's colour up to the chosen moment and neutral after; selected block outlined; a Restore is "↺". Merge has no shape of its own, only its tooltip.
  - Tooltip: "<Name> · <time span>[ · Merge| · Restore] · n Changes".
  - Scrubber with playhead (arrow keys step), then day labels ("14 Nov").
  - Evenly spaced by Activity; scrolls sideways when long.
- **Detail column**
  - Now: "This is the Board as it is now."
  - No history: "No Changes on this Branch yet."
  - Start: "The start of <branch>", "The Board before any Changes on this Branch."
  - Activity: avatar, name, time span, "n Changes in this Activity", lines, "◆ Checkpoint <name>", and "This moment is partway through the Activity." when it is.
  - Button "Restore <branch> to here" (busy "Restoring…"), text "Restoring adds new Changes that bring the Board back to this moment. Nothing is deleted — undo it from History at any time." No confirmation. Not in a moved copy.
- Removed people: "Former Member", neutral avatar "–".
- Loading "Loading History…"; error "History could not be loaded." + "Try again".

### B17. Branch Graph (title "Branches")
- Header: "Branches", "n Branches".
- **Name field**: label "New Branch", placeholder "e.g. decoder-rewrite", primary "Create Branch and switch to it" (busy "Creating Branch…"), line "Starts <where>":
  - "from now on <branch>", "from Checkpoint <name> on <branch>", "from <Ana's|your> work|Merge|Restore at <time> on <branch>", "from the start of <branch>", "from Change n of <branch>"
  - errors "Give the Branch a name.", "Use 60 characters or fewer.", "A Branch with that name already exists.", "Can't reach the server. Check your connection and try again.", "Something went wrong on our side. Try again."
- **Graph**: newest row at top, one line per Branch (main neutral plus six repeating colours), fork and Merge curves; no line for a Restore.
  - Marks: filled dot (edit), dot with ring (Merge), hollow dot (Restore, start, Branch without Changes), diamond (has a Checkpoint; hollow on a Restore or the start), selection ring.
- **Activity row**: author's first name, time, first line ("↺ " before a Restore), "+n", chips "◆ <Checkpoint>". Placeholder bar until words arrive; row height never changes. States: hover, selected, keyboard focus.
- **Last row**: "Before the first Change".
- **Branch label row** (above its newest dot): colour swatch, name, tag "open" on the Branch the Board has open, "default Branch" or "from <parent> · <who> · <when>", then "Merge into <parent>…", "Update from <parent>…" (tooltip "Brings the newer work on <parent> into <branch>"), "Open".
- **Detail**
  - Nothing selected: "Select a dot to see what was done there, or to start a Branch from it." and "↑ ↓ rows · ← → neighbouring line · Enter actions · N new Branch · Esc back".
  - Activity: swatch, Branch name, tag "Merge"/"Restore", avatar, full name, time span, "n Changes in this Activity", lines ("Working out what was done…" meanwhile).
  - Merge adds: "Brought in <branch> as it was at <time>." (or "from its start") + "Show that moment".
  - First moment: "The start of main", "The Board before the first Change of the Workspace."
  - Branch start: "The start of <branch>", "[No Changes yet. ]Started from <parent> by <who>, <when>."
  - Checkpoints: toggle "◆ <name>" (tooltip "Start the new Branch from this Checkpoint" / "The new Branch starts from this Checkpoint"), "named by <who>, <when>".
  - Actions: "New Branch from here" (primary), "Preview the Board", "Add Checkpoint here", "Show every Change" (Activities only).
  - Add Checkpoint: field "Checkpoint name", placeholder "e.g. Before decoder rewrite", "Add Checkpoint" (busy "Adding Checkpoint…"), "Cancel". Errors "Give the Checkpoint a name.", "Use 60 characters or fewer.", "This Branch already has a Checkpoint with that name."
  - Every Change: heading "Every Change", "n Changes"; rows of time, first name, line; "Show n more" (200 at a time); "Loading the Changes…"; "The Changes could not be loaded." + "Try again".
- Keys: ↑ ↓ rows, ← → neighbouring line, Home/End, PageUp/PageDown, Enter to actions, N to name field, Esc back.
- Preview the Board opens that Branch with History at that moment; leaving it returns here with the dot still selected.
- Loading "Loading Branches…"; error "The Branch Graph could not be loaded." + "Try again".
- Narrow: under 700 px the detail moves below the graph; under 560 px the name field stacks. The graph scrolls sideways in its own box.

### B18. Merge review
- **Header**: "Merge <A> into <B>"; "<B> doesn’t change until you press Merge. A Checkpoint is created on <B> first."; "k of n Conflicts decided" with one segment per Conflict, or "No Conflicts"; "Cancel"; primary button:
  - "Merge · n left" (disabled, tooltip "Decide all Conflicts first"), "Merge into <B>", "Merging…", "Merged ✓"
- **Left column**: "Review"; "✓ Merges automatically n"; "Conflicts" list with marker, "<title> · <Field>", "Needs a decision" or "Decided · <branch or Edit by hand>"; or "No Conflicts."
- **Main column**
  - Disclosure "✓ Merges automatically" + summary, e.g. "7 Changes · 2 Cards added, 1 Connection added, 3 other Changes, 1 removed" (also "brought back", "moved or resized", "added and removed", "Nothing to merge automatically"). Row kinds: "Card added", "Frame added", "Connection added", "Change", "Removed", "Brought back".
  - "Card positions follow <B>." + "n Cards and Frames that were moved on <A> keep their <B> position and are not listed as Conflicts." (one: "1 Card or Frame that was moved on <A> keeps its <B> position and is not listed as a Conflict.")
  - Conflict blocks.
  - Field "Checkpoint on <B> before merging", prefilled "Before merging <A>". Errors "<B> already has a Checkpoint with that name.", "Give the Checkpoint a name."
- **Conflict block**: number "01", type, "<Kind>: <title>" (Kind: Card, Frame, Connection, Block, Source, Attachment), headline, "Needs a decision" / "✓ Decided: <choice>". Options as large radio cards: <B>, <A> (each with "<who> · <date>" and value; a Status shows its glyph; empty reads "(empty)"), and for free text "Edit by hand" ("Write a combined title|summary|label" or "Write your own value"), which opens "Your value — this is what <B> will get".
- **Conflict types**
  - "Same field": "<Field> changed on both". Fields: Title, Summary, Status, Label, Kind, Start, End, Paragraph, Visual, Visual title, Run code, Run name, Run language, Run environment, URL, DOI, Authors, Year, Note, PDF, PDF file name, PDF size, PDF page count. Also "Run executed on both".
  - "Edited · deleted": "Deleted on <X>, edited|kept on <Y>" with "Delete the …", "Keep the …[ with its edits: …]", "Bring back the …", "Leave the … deleted". For a Source on a Card: "Detached on <X>, kept on <Y>" with "Detach the Source", "Keep the Source attached", "Attach the Source again", "Leave the Source detached".
- **Messages**
  - "Preparing the Merge…"
  - "<B> already has everything from <A>."
  - "A Branch can only be merged with the Branch it was started from."
  - "There is no Branch called “<name>”." / "There is no Branch called “<A>”, or none called “<B>”."
  - Full-page messages carry "Back to Branches"; other failures also "Try again".
  - Notice: "A Branch changed while you were reviewing. The review was updated — check your decisions and Merge again."
  - Failures by the button: "Can't reach the server. Check your connection and try again.", "Decide all Conflicts first.", "You do not have access to merge Branches.", "Something went wrong on our side. Try again.", "The Merge could not be applied. Try again."
- **Merged**: "✓ Merged into <B>. Checkpoint “<name>” was created — Restore to it from History to undo." + "Open <B>", "Back to Branches". "Cancel" becomes "Close"; choices are read-only.
- No separate narrow layout found.

### B19. Suggestions panel (left of the Board)
- Header: "Suggestions", "n pending", "✕" (Close Suggestions), "Proposed by AI through a Member's access token. Nothing is added until someone accepts."
- Pending first, newest first; then decided. Esc closes.
- **Kinds** (chip): "Source", "Connection" (dashed chip), "Card", "Page text" (text or Visual), "Group".
- **Block order**
  - chip; target ("for Card: <Card>" or "Board: <branch>"); "previewing on Board ↗"
  - title; meta; content; "**Why:** <reason>"; "via <Ana>'s AI · <model> · <date>"
  - notes; actions; result line. Card names are links that show the Card.
- **By kind**
  - Source: title or "Untitled Source"; "Wang et al. · 2021 · arXiv:…". Note "Already in Infall — accepting attaches the existing Source."
  - Connection: "<A> → <B>" (directed) or "<A> — <B>"; label or kind. Hover or focus previews it on the Board.
  - Card: title; "<Status>[ · in Frame "<name>"| · in a Frame]"; first four lines of text.
  - Page text: "Adds text to the Page" with "Text to add"; or "Replaces text on the Page" with "Replaces" (old) above "New text"; or "Adds a Visual to the Page" with "Visual", caption or "Untitled Visual", "Show"/"Hide".
  - Group: "Group: n Cards, n Connections"; "in new Frame "<name>"" / "in Frame "<name>"" / "in a Frame".
- **Actions**: "Accept" (primary), "Reject".
- **Held**: line "Only you see this"; "Accept — adds it to the Board for everyone", "Share with the team", "Reject".
- **Out of date** (no Accept): "The Card this was for is no longer on this Branch.", "The Card it relates to was removed.", "The Card was removed.", "The block was removed.", "The block was changed after this was suggested."
- **Group review**
  - "Review the parts" (primary) + "Reject"; "Loading the parts…"; "The parts could not be loaded." + "Try again".
  - Card rows: checkbox, title, status, summary, first lines of text, Visuals with Show. Unchecked with "A Card with this title is on the Board now." when so.
  - Connection rows: checkbox, "<A> → <B>" / "<A> — <B>", kind in lower case, label. Disabled with "That Card was removed." or "Needs a Card that is left out."
  - Button counts what is checked: "Accept 11 of 12 Cards and 15 of 18 Connections", "Accept 3 Cards"; held adds " — adds them to the Board for everyone". Disabled with no Card checked.
- **Accepted Source**: "✓ Source added to Card: <title>"; checked box "Also create a To-do: **Read this**, assigned to" + Member list ("<name> (you)" first); button "Create To-do", or "Done" when unchecked. Error "That To-do could not be created. Try again in a moment."
- After accepting a Card or Page text, the Page opens; a new Card or Group is also shown on the Board.
- **Result lines** (decided block faded): "Accepting…", "Rejecting…", "Accepted by you · just now", "Accepted · To-do “Read this” created for <Ana>", "Rejected by you · just now · Undo", "Accepted|Rejected by <Ana|you|a former Member> · <date>".
- **Errors**
  - "Someone else already decided this one."
  - "This Suggestion is out of date: what it was for has changed or is gone."
  - "The Card this was for is no longer on this Branch."
  - "Cannot reach the server. Try again in a moment."
  - "This Suggestion could not be accepted|rejected|shared. Try again in a moment."
  - "That could not be undone. Try again in a moment."
  - "This one was already decided, so it cannot be shared."
  - "This Suggestion is no longer yours to share."
- **Empty**: "No Suggestions", "What a Member's AI proposes appears here for the team to review: a Source, a Connection, a new Card, text or a Visual for a Page, or a group of Cards.", link "Set up AI access". Loading "Loading Suggestions…". Error "Suggestions could not be loaded." + "Try again".

## Reference C: the Page, PDF reader, AI sidebar, lists, guidance

Here "editable" means: a Member, on a Page nobody else is editing. "Read-only" means: a Guest, or a moved copy.

### C1. Page panel (a Card's Page)

**When / who**
- Docked at the right of the live Board. Everyone, Guests included. Not a modal; the Board stays usable.
- Not shown while History previews an earlier moment.
- Width: 740, min 480, leaving 320 of Board where possible. In a cramped area (under 640 interface px) it takes the whole area and the Board is hidden. "Open full width" fills the Board area.
- Focus goes to the title on open, back to the Card on close.

**Header, in order**
- Page icon (sheet with folded corner)
- "Frame: `<name>`" + "›" (only if the Card sits in a Frame; "Untitled" fallback)
- "Page"
- Status picker: glyph + word + "▾", tooltip "Change status". Plain chip when read-only.
  - Menu: "Idea", "Reading", "Understood", "Open question", "Dead end · kept", each with its own shape (diamond; half-filled circle; filled circle; circle with question mark; line ending in a bar). Arrow keys, Esc.
- Spacer
- Sync text: "Synced" / "Syncing…" / "Read-only" / "Read-only while `<First name>` edits"
- Undo and Redo arrow buttons (not when read-only)
  - Custom tooltip names the step + keys: "Undo `<step>`" ⌘Z, "Redo `<step>`" ⇧⌘Z (Ctrl+Z / Ctrl+Y off a Mac); "Nothing to undo" / "Nothing to redo" (looks disabled, stays focusable)
- "⋯" Page tools (tooltip "Export or print this Page"): "Export as Markdown", "Print…". Guests too.
- "⤢" toggle, tooltip "Open full width" / "Back to the side panel"
- "✕" tooltip "Close Page"

**Banner: being edited by another Member** (not shown when read-only)
- Avatar + "**`<First name>` is editing this Page** · since `<14:03>`. You can read it and change the Card’s status; the Page opens for editing when they’re done." ("Someone" if unknown)
- Meanwhile title, Blocks and Sources cannot be edited. Status, Undo/Redo, To-dos, Comments and executing a Run still work.

**Body, one centred column, in order**
1. Title (h1). Click to edit in place, tooltip "Edit the title". Field placeholder "Untitled". Enter or leaving saves, Esc cancels, all text selected on open. Empty: "Untitled" (dimmed).
2. Meta line: "`N` block(s) · `N` Source(s) · `N` Connection(s)" + " · `N` Visual(s)" + " · `N` Run(s)" when there are any
3. Blocks
4. Sources
5. To-dos on this Card (hidden when read-only)
6. Comments (never for Guests)
7. Connections

**Panel states**
- Loading: "Loading Page…"
- Card removed: heading "This Card was removed.", button "Close", then its Comments
- Esc closes the panel unless focus is in a field, editor or menu

**Connections section**
- Label "Connections"
- Each is a button (tooltip "Show this Card on the Board"): label, then mark "→" outgoing / "←" incoming / "—" no direction, then the other Card's title. Unlabelled contradicts shows "contradicts".
- Empty: "No Connections yet."

**Toasts** (bottom centre, up to 3, 6 s, each with "×" Dismiss)
- "Deleted 1 block." + "Undo"; "Removed Source `<title>` from this Card." or "Removed the Source from this Card." + "Undo"; "Removed the PDF from `<title>`." + "Undo"
- Undo/Redo notes, 5 s: "Undid `<step>`.", "Redid `<step>`.", with tails such as "1 left as it is — Ana changed it since."; "Not undone — Ana changed this since."; "Nothing to undo. To go further back, use History."; "Could not undo `<step>` — the Board was updated meanwhile. Try again."
- Export: "Exported “`<file>`”." (desktop) / "Downloaded “`<file>`”." (browser) / "“`<file>`” could not be written. `<why>`" (10 s)

### C2. Blocks

**Exactly three block types: Text, Visual, Run.** Text and Visual also exist in an AI-generated form. There is no image block.

**Empty Page**: "This Page is empty." + primary "+ Add block" (editable only)

**Add slot (editable)**
- A thin line with "+ Add block" between Blocks and before the first, shown on hover/focus. Always visible as plain text at the end.
- Menu: "Text", "Visual", "Run"
- "Visual" goes on to a second menu labelled "Start the Visual from": "Blank", "Bloch sphere", "Function plot"
- Arrow keys, Esc returns to the button, click outside closes. The new Block opens in its editor.

**Block tools** (left gutter, on hover/focus, editable)
- "↑" tooltip "Move block up", "↓" tooltip "Move block down", "✕" tooltip "Delete block" (at once, with Undo toast)
- ↑ disabled on the first, ↓ on the last, ✕ while a Run is in progress (tooltip "This Run is in progress")

#### 2a. Text Block
- Reading: rendered Markdown. Click or Enter edits; clicking a link or selecting text does not. Empty: "Empty block" (italic).
- Editing: auto-growing Markdown source field; hint "Markdown · $math$ · ⌘Enter to finish · Esc to cancel". Leaving the field saves.
- Left empty: removed quietly. Emptied after having text: deleted with Undo toast.
- **Rendered Markdown, nothing else**: headings # ## ### (three levels, below the title), paragraphs, bold, italic, inline code, fenced code (no syntax colours, language not shown), "-" and "1." lists (flat), ">" quotes (can nest and hold other blocks), http/https links (new tab), inline math `$…$`, display math `$$…$$` (centred, scrolls sideways). Unreadable math shows as raw source.
- Not rendered: tables, images, raw HTML, task lists, strikethrough, nested lists.

#### 2b. AI-generated Block (pinned answer, or accepted Suggestion; Text or Visual)
- Marked frame around the content. Head strip: chip "AI-generated", model name (or "unknown model"), pin glyph, "Pinned by `<Name>` · `<12 Nov>`" ("a Member" / "a former Member" if unknown)
- Foot: "Not reviewed by a Member." + "Mark reviewed" (editable), or "Reviewed by `<Name>`."
- Editing keeps the frame and head strip; the foot is hidden while editing. Otherwise moved, edited, deleted like any Block.

#### 2c. Visual Block
- Reading, framed. Header: orbit glyph, "Visual", title ("Untitled Visual"), note "interactive · runs everywhere" (gives way first when narrow), "Edit" (tooltip "Edit this Visual"; also Enter).
- Body: live interactive frame, height set by content (80–900), works for everyone including Guests, follows the theme.
- States: blank space until scrolled near; "This Visual has no source yet."; strip under the frame "This Visual reported an error: `<message>`"
- **Editor**:
  - "Title" (placeholder "Untitled Visual"); "Source" (code area)
  - Hint "HTML, CSS and JavaScript. Runs in a sandbox: no network, no access to Infall. Use the --q-* colour variables to follow the theme."
  - Buttons "Run" (tooltip "Run the draft below (⌘Enter)") … "Cancel" (tooltip "Discard the draft (Esc)"), "Done" (primary)
  - Preview frame below, headed "Preview" and "as of the last Run"
  - Tab inserts two spaces, Shift+Tab leaves, ⌘/Ctrl+Enter runs, Esc cancels. Leaving a field does not save.
- **Starter contents** (drawn inside the sandbox with the app's colour variables)
  - Blank: drawing area with a diagonal and a dot; "Draw in draw(), or replace the canvas with your own HTML or SVG."
  - Bloch sphere: sphere drawing (axes x, y, |0⟩, |1⟩, state arrow), sliders "θ" and "φ" with degrees, |ψ⟩ line, ⟨X⟩ ⟨Y⟩ ⟨Z⟩ values
  - Function plot: "f(x) =" field, plot with grid and curve, sliders "x from" / "to" with values, message line, hint "A JavaScript expression in x. Math is in scope: sin(x), exp(-x * x), PI, x ** 2, abs(x) < 1 ? 1 : 0." Messages: "Nothing to plot: "x from" has to be less than "to"."; "This expression cannot be plotted: `<why>`"; "f(x) has no finite value in this range."

#### 2d. Run Block
A new Run starts as `experiment.py` with a three-line Python starter.

**Header, in order**
- Play-outline glyph; "Run · `<Language>`"; name ("Untitled Run"); environment chip if one is asked for (tooltip "Asks for the environment “`<name>`”"); spacer; note; running clock ("0:42"); "Edit" (tooltip "Edit this Run"; disabled in progress, tooltip "This Run is in progress"); "⋯"; main action
- Narrow (under 430): note and environment chip hidden, action may wrap to its own line

**Languages**: Python, Q#, Julia, R, JavaScript, Shell; any other by this device's name for it, else its id

**"⋯" menu** (desktop app with a Runner): "Runner settings…"; "Clear output" (editable, not in progress, when there is a result)
- Dialog: "Clear the output of this Run?" / "The captured output and figures of `<name>` are removed from the Page for everyone. The code stays, and History still shows who ran it." / "Cancel", "Clear output" ("Clearing…")

**Main action by situation**

| Situation | Action | Around it |
|---|---|---|
| Guest or moved copy | none | code and output only |
| Desktop, ready | "Run" primary, play glyph, tooltip "Run on this computer" | |
| Desktop, no Python chosen (Python Run) | "Set up the Runner…", tooltip "Choose the Python this computer runs code with" | |
| Another Run in progress | "Run" inert, tooltip "Another Run is in progress" | |
| No code | "Run" inert, tooltip "This Run has no code yet" | |
| Runner being checked | "Run" disabled, tooltip "Checking the Runner…" | |
| Browser | "Run" disabled, tooltip "Running code needs the desktop app" | note "Desktop app only" + info strip |
| Old app | "Run" disabled, tooltip "Update the desktop app to run code" | note "App update needed" + info strip |
| Language not usable here | "Run" inert | info strip with the reason |
| Waiting for approval | "Waiting for you…" inert | wait line |
| Running | "Stop" (square glyph), tooltip "Stop this Run" | clock, "live" on Output |
| Saving | "Recording…" inert | |

**Lines and strips under the header**
- Wait: "Check the Infall window that just opened: it shows this code and asks before running it." / "Waiting for a choice in the Runner window…"
- Info (monitor glyph): "Code can only run in the Infall desktop app. You're in the browser — the captured output from the last Run is shown below." / "… — this Run has not been executed yet." / "This version of the desktop app cannot run code. Update the app."
- Info (warning glyph): "This Run names a language that cannot be read. Choose its language again." / "Update Infall on this computer to run `<Language>` code." / "`<Language>` is not set up in Runner settings on this computer." + "Open Runner settings"
- Warning, could not start, + "Dismiss": "Another Run is in progress." / "Running code needs the Infall desktop app." / "This Run is no longer on the Page." / "This Page is read-only here, so the code was not run." / "This Run has no code yet." / "The Run could not be started. Try again."
- Warning, failed: the Runner's own sentence, else "The Run could not be executed." or "The Runner stopped answering."; "Runner settings…" when about setup; "Dismiss"
- Warning, not recorded: "The output was captured but could not be recorded: `<why>`" (+ " It could not be recorded this time either.") with "Record again" ("Recording…") and "Discard" (tooltip "Drop the captured output"). `<why>` starts "The output was not recorded: …" (too large; the server cannot be reached; the Board was closed; this Run is no longer on its Page; the server needs an update).
- Declined: nothing shown

**Code**: line numbers + code, read-only, no syntax colours, scrolls sideways. Over 24 lines: folded with "Show all `N` lines" / "Show less". Empty: "This Run has no code yet."

**Output**: label "Output" (+ "live" while running), then in order:
- Figures, each on a white plate (max 24); "One figure could not be shown." / "`N` figures could not be shown."
- Text output, own scroll; follows the end while live unless scrolled up
- "Part of the output was left out."
- Runtime line, e.g. "Python 3.12.3 · numpy 2.1.0, scipy 1.14.1" + "+5" button opening the full package list; "Python 3.13.1 (analysis)"; "Q# · qdk 1.34.0"; "Julia 1.11.2". Tooltip has everything including the machine.
- Record line: avatar, "Last run by `<Name>`, `<22 Nov, 14:06>`" ("you" for yourself), then " · current code", or highlighted " · code changed since" / " · ran as `<Language>`" / " · ran in “`<env>`”" / " · ran in the default environment"; at right the duration ("3.0 s", "6 min 41 s", "2 h 05 min") and " · stopped" or " · exit `<n>`"
- Instead of a result: "Not executed yet." / "This result cannot be shown." / "No output." While live with no output: "Nothing has run yet." / "No output yet." While live, stored output and figures are hidden.

**Announced to screen readers**: "Waiting for you in the Infall window", "Waiting for a choice in the Runner window", "Run started", "Run finished", "Run stopped", "Run failed: `<why>`"

**Run editor**
- "Name" (placeholder "Untitled Run")
- "Language" select: Python, Q#, Julia, R, JavaScript, Shell, Other…
- "Language id" (only for Other…; placeholder "e.g. haskell"). Error "A language id is 1–24 characters: a lowercase letter, then lowercase letters, digits, - or _."
- "Environment this Run asks for" (only Python and Q#; placeholder "The default environment"; suggests this device's environments). Hint "A name only: each computer decides which of its environments it means, and asks once when it does not know." Error "An environment name is one line of at most 60 characters, without invisible characters."
- "Code" area
- Hint by language. Python: "Python. Runs on the computer of whoever presses Run, in the desktop app, after they have seen the code. Figures drawn with matplotlib are captured." Q# names the qdk package; others say "with `<Language>` as set up in its Runner settings".
- Hint "Tab indents · ⇧Tab takes it back · ⌘Enter to finish · Esc to cancel"
- "Cancel" (tooltip "Discard the draft (Esc)"), "Done" primary (tooltip "Finish (⌘Enter)")

### C3. Sources section

- Head: "Sources" + count
- **Row**: title ("Untitled Source"), year, authors, identifier link ("doi:…", "arXiv:…" or host name; new tab)
  - Editable, on hover/focus: "Edit", "Remove from this Card"
- **PDF line in a row**
  - With a PDF: chip "PDF", file name, "12 pages · 1.4 MB", "Open PDF" (always visible, everyone incl. Guests); editable: "Replace…", "Remove PDF"
  - Without: "Attach PDF…" on hover/focus (editable; tooltip "Or drop a PDF file on this Source")
  - Attaching: "Attaching “`<file>`”… `<45>` %" + progress bar + "Stop"; then "… reading its pages"
  - Replace asks inline: "Replace “`<old>`” with “`<new>`”? Undo brings the old one back." "Replace" / "Keep the old one"
  - Failed, + "Dismiss": "“`<file>`” is not a PDF. Attach a .pdf file." / "Stopped. Nothing was attached." / "Infall’s server cannot be reached right now, so the PDF was not attached. Try again once the connection is back." / "This PDF is larger than this server takes." / "This file is not a PDF." / "Only Members can attach PDFs." / "The PDF could not be attached. Try again." / the server's own sentence
- **Drop target**: the whole section outlines when a file is dragged over it; the row under it is tinted. With one Source, dropping anywhere works. Notes: "Drop the PDF on the Source it belongs to." / "Add the Source first, then attach its PDF."
- Empty: "No Sources on this Card yet."
- Bottom row: "+ Add Source" … "Import BibTeX…" (editable; opens the BibTeX dialog), "Export BibTeX" (everyone, when there are Sources; tooltip "These Sources as a .bib file")

**Source form** (inline, for add and edit; Esc cancels)
- "URL or DOI" (placeholder "https://arxiv.org/abs/… or 10.1103/…") + "Look up" ("Looking up…"; tooltip "Fill in the title, authors and year from Crossref (DOIs) or arXiv")
- Look up messages:
  - "Asking Crossref… The form stays usable meanwhile." (or arXiv)
  - "Filled in the title, authors and year from Crossref. Nothing is added until you press Add Source."
  - "The fields already match what Crossref has."
  - "Crossref knows this one but has no title, authors or year for it. Fill them in by hand."
  - Differs: "Crossref has other details than the ones in the form:" + list Title / Authors / Year + "Use these", "Keep mine"; then "Replaced the `<fields>` with what Crossref has."
  - Failed: "Look up works with a DOI, such as 10.1103/PhysRevA.52.R2493, or an arXiv address or id, such as 2103.05577." / "Infall’s server cannot be reached right now, so Look up could not ask. Try again once the connection is back, or fill in the fields by hand." / "Crossref does not know this one. Check it against the paper, or fill in the fields by hand." / "That is many lookups in one minute. Wait a minute, then try again." / "Crossref could not be asked just now. Try again in a minute, or fill in the fields by hand."
- After an arXiv answer (Source without a PDF): "Fetch the PDF from arXiv" (tooltip "Infall’s server downloads it from arxiv.org; only the arXiv id is sent") → "Fetching the PDF…" + "Asking arXiv for arXiv:`<id>`… The form stays usable meanwhile." → "The PDF from arXiv is ready (`<facts>`). It is attached when you press Add Source." Failed: reason + "Try fetching the PDF again"
- Errors: "This needs a URL starting with http:// or https://, or a DOI such as 10.1103/PhysRevA.52.R2493." / "Another Source in Infall already has this URL or DOI: `<title>`."
- Known Source (replaces the fields): "Already in Infall: **`<title>`**" → button "Attach"; "Already on this Card: **`<title>`**" → "Attach" disabled
- "Title", "Authors", "Year"
- Editing a shared Source: "This Source is on `N` Cards; the changes show on all of them."
- "Add Source" / "Update Source" / "Attach" (primary), "Cancel"

### C4. To-dos on this Card (Members; hidden when read-only; works while someone else edits the Page)
- Label "To-dos on this Card · `N` open"
- Rows (open ones only): checkbox, text, owner's first name. Others' boxes disabled, tooltip "Only `<First name>` can tick this".
- Add row: field (placeholder "Add a To-do for…"), owner select ("`<You>` (you)" first, then Members by name), "Add To-do" (disabled when empty)
- Toasts: "That To-do could not be ticked. Try again in a moment." / "That To-do could not be added. Try again in a moment."

### C5. Comments (Members; never Guests)
- Head: "Comments · `N`" + " · resolved"; at right "Resolve" / "Reopen" (when there are Comments, not on a moved copy)
- Notes:
  - "On a Card that was removed. The thread is kept."
  - Local Workspace: "Comments here are for you alone: this Workspace has one Member. They go with it if it moves to a Team server." Moved copy: "… They went with it to the Team server."
- States: "Loading Comments…"; "The Comments could not be loaded." + "Try again"; "That Comment was deleted."; "The thread could not be resolved. `<why>`" / "The thread could not be reopened. `<why>`"
- Resolved: collapsed to "This thread is resolved." + "Show the Comment" / "Show all `N` Comments" / "Hide the Comments"; "Reopen the thread to add a Comment."
- **Comment**: avatar, author, time (full date in tooltip), "· edited"; text with inline Markdown and math, mentions marked
  - "Edit" (own), "Delete" (own; an Admin any)
  - Delete asks inline: "Delete this Comment? It cannot be brought back." "Delete" ("Deleting…") / "Keep it"
  - Editing: field, "Done" ("Changing…"), "Cancel"; ⌘Enter / Esc. Errors "Write something, or delete the Comment." / "Shorten it by `N` characters." / "The change could not be made. `<why>`" / "The Comment could not be deleted. `<why>`"
- **Write box** (not on a moved copy): label "Start the thread" (placeholder "A question or a remark about this Card…") or "Add a Comment"; hint "@ to mention a Member · Markdown and $math$ · ⌘Enter to add"; "Add Comment" ("Adding…")
  - Counter from 9 000 characters "9 412 / 10 000"; over: "… — `N` too many". Error "The Comment could not be added. `<why>`" (text kept)
- **Mention list** (typing @): avatar + name, up to 6; ↑ ↓, Enter or Tab picks, Esc closes the list only. No Guests; in a Local Workspace only yourself.
- Opened from For you: scrolls to that Comment, highlights it for 2.4 s, opens a resolved thread

### C6. Export and print (everyone)
- **Print**: a separate black-on-white copy of the Page only: title, summary, Blocks, "Sources" as a numbered list
  - Visual: "Visual: `<title>`. It is interactive — open this Page in Infall to use it."
  - Run: "Run · `<name>`", code, figures, output, "Last run by `<Name>`, `<date>` · `<duration>` · stopped / exit `<n>`"; or "Not executed yet." / "This result cannot be shown."
  - AI: "**AI-generated** · `<model>` · pinned by `<Name>`, `<date>` · reviewed by `<Name>` / not reviewed by a Member"
- **Markdown file**: same content, as text

### C7. PDF reader
Takes the Page panel's place (docked or full width). Everyone who can read the Source.

- **Header**: "‹ Page" (tooltip "Back to the Page (Esc)"); Source title over file name; "Save a copy" (browser or older app) or "Open in the system viewer" (desktop); "⤢"; "✕" tooltip "Close the PDF"
- **Toolbar** (wraps when narrow): "‹" Previous page, page field + "of `N`", "›" Next page | "−" Zoom out, zoom select ("Fit width (87 %)", then 25, 33, 50, 67, 75, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400 %), "+" Zoom in, "Fit width" toggle (default on) | "Find" toggle at right (tooltip "Find in this PDF (⌘F)")
- **Find bar**: field "Find in this PDF"; status "3 of 12" / "No matches" / "`N` match(es)" / "Reading the text…" / "The text of this PDF could not be read." / "This PDF has no text to search or select."; "↑" Previous match, "↓" Next match, "✕" Close Find. Matches marked on the page, current one stronger. At most "1000+".
- **Pages**: white paper sheets stacked on a sunken ground in both themes; text can be selected and copied. "Page `N` could not be drawn."
- **States**
  - "Opening the PDF…"
  - "The PDF could not be opened. `<why>`" + "Try again". Why: "This PDF is not available to you." / "The file is damaged or is not a PDF." / "This PDF is protected by a password, which Infall cannot open." / "Check the connection, then try again."
  - "This PDF was not included in the Workspace file." (alone, no button)
  - No text: strip "This PDF has no text to search or select."
- **Keys**: ← PageUp / → PageDown pages, Home / End, ↑ ↓ scroll, + − zoom, 0 fit width, ⌘F / Ctrl+F Find, Enter / ⇧Enter next / previous match, Esc closes Find, then the reader
- Remembers each PDF's last page on this device. Opened from search: at that page, Find open, match chosen.
- Toasts: "Saved a copy of “`<file>`”." / "Downloaded “`<file>`”." / "The system viewer could not be opened. `<why>`" / "The PDF could not be saved. `<why>`"

### C8. AI sidebar
Members only, on every screen, toggled by the top bar's "AI" button. Its own right column in a wide window (≥ 1100 interface px); lies over the work area below that.

- **Header**: "AI"; what answers ("Claude Code" with version in tooltip, or the OpenRouter model; "checking…"; "no model"); "+" New Conversation (while answering: disabled, tooltip "New Conversation (after this answer)"); list icon "Conversations"; "Collapse the AI sidebar". "+" and the list are hidden when no AI is set up.
- **Conversations popover**: label "Conversations"; rows title ("New Conversation" fallback) + date, current one marked, each with ✕ (tooltip "Delete this Conversation"). Delete asks inline "Delete this Conversation?" "Delete" / "Cancel". Empty: "No Conversations yet. They are kept on this device only."
- **Privacy line, always**: lock glyph + "**Private** — only you can see this Conversation. Pin copies an answer into a Page."
- **Empty Conversation**: "Ask about this Card, or start with one of these." / "Ask about this Board, or start with one of these." + three buttons
  - Card: "What is missing from this Page?", "Which Sources should this Card cite?", "What should connect to this Card?"
  - Board: "Summarise the state of this Board", "Which Cards look related but are not connected?", "Where are the open questions?"
- **Messages**
  - Yours: bubble at the right, plain text; above it a chip "Card: `<title>`" / "Board: `<branch>`" when it changed
  - Answers: rendered Markdown and math
  - Streaming: caret at the end
  - Tools line: "read: `<tools>`"; "proposed a Suggestion" + "Open Suggestions"
  - Error: sentence + "Try again" (last answer only). Known: "The answer could not be completed.", "The AI could not answer.", "The answer was cut off.", "Too many questions in a minute. Wait a moment and try again.", "Add an OpenRouter key under AI access first.", "Choose a model under AI access first.", "The AI is not set up on this server."
  - Stopped: "Stopped."
  - Finished: "Pin to Page · `<Card>`" (pin glyph); after pinning "✓ Pinned to Page · `<Card>`" (tooltip "Open this Page"), one per Page; "Copy" → "Copied"
  - Pin inert: tooltip "Select a Card to pin this to its Page"; moved copy tooltip "This copy is read-only. Open the Workspace on its server to pin answers."
  - "That answer could not be pinned. Try again." / "Could not copy. Select the text and copy it by hand."
  - Scrolled up: floating "Jump to latest"
- **Composer**
  - Scope chip "Card: `<title>`" with ✕ (tooltip "Ask about the whole Board instead") + "follows your selection"; or "Board: `<branch>`" (+ "until your selection changes" if chosen with ✕)
  - Field "Ask about Card: `<title>`…" / "Ask about Board: `<branch>`…"; not set up: disabled, "Set up AI to ask about …"
  - Foot: "⏎ send · ⇧⏎ new line"; while answering the field is disabled and "Stop" shows. No Send button: Enter only.
  - Errors: "An answer is still being written. Wait for it, or stop it." / "AI is not set up, so nothing was sent." / "Can't reach the server. Check your connection and try again." / "That could not be sent: a question needs some text, and at most 20 000 characters." / "That could not be sent. Try again."
  - Draft survives closing the sidebar
- **Files** (Claude Code in the desktop app only)
  - Buttons "Add files…", "Open folder…"
  - Chips: file name + size, ✕ (tooltip "Take this file away"); "Folder: `<name>`", ✕ (tooltip "Close folder")
  - "Claude can read these files, and everything in the folder. Suggestions it makes now are shown only to you until you share them."
  - With a folder: "Claude can read everything in the folder, and what links in it point to."
  - After all are removed: "Claude read your files earlier in this Conversation. Suggestions it makes are shown only to you until you share them."
  - Drop target = the whole sidebar: outline + "Drop files for Claude to read"
  - Errors: "A Conversation can have at most 20 files." / "“`<file>`” is over 30 MB, the most one file can be." / "The files together can be at most 200 MB." / "“`<file>`” could not be added." / "That file could not be taken away." / "That folder could not be opened." / "The folder could not be closed."; or the app's own sentence
- **No AI set up** (replaces messages; composer disabled)
  - "Checking what AI is set up…"
  - Desktop without Claude Code: screen glyph, "AI isn't set up on this computer", "This sidebar runs on your own Claude subscription through Claude Code. Install Claude Code, sign in to it once in a terminal, then press Check again.", "Check again" (primary), "Or add an OpenRouter key in AI access." (link)
  - Browser, no key or no model: "AI isn't set up for you", "Infall doesn't ship a model. In the desktop app this sidebar runs on your own Claude subscription. In the browser, add an OpenRouter key in AI access." (+ "Choose a model in AI access."), "Open AI access" (primary)
  - Server cannot store keys: same heading, "… In the browser it needs an OpenRouter key, which this server is not set up to store. Ask your Admin, or use the desktop app."
  - Guest (text exists; Guests have no AI button): "The AI sidebar is for Members."
  - All but checking: lock glyph + "Conversations are private. Other Members only see answers you Pin."

### C9. To-dos screen (Members)
- **Header**: tabs "To-dos" | "For you" + unseen badge; "`N` open · `N` Member(s)"; filter "Open" (default) / "Done" / "All". The "To-dos" heading is for screen readers only.
- **Columns**: one per Member, you first, then by name; the row scrolls sideways inside itself
  - Head: avatar, name, "Member" / "Admin" + " (you)" or " · name only" (Local Workspace; tooltip "`<First>` came with the Workspace file and does not sign in here; you can tick, change and delete these To-dos."), "`N` open"
- **Item**: checkbox, text (done: struck through and faded), under it the Card chip and "Assigned by `<First name>` · `<date>`" ("a former Member")
  - Checkbox tooltip: "Mark done" / "Mark not done" / "Mark done for `<First>`" / "Only `<First>` can tick this" / "This copy is read-only"
  - "Edit", "Delete" on hover/focus (own items, ones you created, or name-only owners). Edit in place: Enter or leaving saves, Esc cancels.
- **Card chip**: "Card: `<title>`" (tooltip "Shows the Card on the Board"); other Branch "⑂ `<branch>` · Card: `<title>` ↗" (tooltip "Opens `<branch>` and selects the Card"); "Card removed · `<title>`" (tooltip "The To-do is kept; the Card it pointed to was removed."); plain, not clickable, while the Board loads
- **Foot**: "+" field "Add a To-do…" (yours) / "Assign to `<First>`…"; Enter adds, max 500 characters. After deleting: "Deleted." + "Undo" + "×" for 6 s.
- **States**: "Loading To-dos…"; "To-dos could not be loaded." (+ " Check your connection.") + "Try again"; "No To-dos yet. Add one below." / "No To-dos." (moved copy) / "No open To-dos." / "No done To-dos."; "That To-do could not be added / updated / changed / deleted / brought back. Try again."
- Moved copy: read only

### C10. For you screen (Members)
- Header: same tabs; "`N` unseen · `N` mention(s)"; "Mark all as seen" (when something is unseen, not on a moved copy)
- Row = one button: avatar, "**`<First>`** mentioned you on the Card “`<title>`”" (or "a Card that was removed"), the Comment's first line in quotes (or "That Comment was deleted."), time; unseen: stronger border + dot + "New". Opens the Page at that Comment.
- Empty: "No mentions yet" / "When a Member writes @`<you>` in a Comment, it shows here, newest first."
- "Loading mentions…"; "The mentions could not be loaded." / "The mentions could not be marked as seen. Try again." + "Try again"
- **Notice** (anywhere, bottom right, 8 s, held on hover/focus): "**`<First>`** mentioned you on `<where>`." + first line, "Open", "×"

### C11. Tour (points at controls, changes nothing)
- Needs a window ≥ 900 wide; lives on the Board; ends if the person leaves the Board
- **Offer card** (once per Member per device, bottom right; never in a Tutorial Workspace or over a Merge): "New here? Take a two-minute tour of Infall." "Not now" / "Start the tour"
- Also in the account menu: "Tour of Infall"; when blocked its row says "Finish or leave the Merge first" or "Make the window wider to take the tour"
- **Step popover** beside the control, plus a ring around the control: "Step `N` of `N`", title, 1–3 sentences, "Skip the tour" … (step's own button) "Back" "Next" / "Done". Keys → ← Esc. Not a modal.
- **Member / Admin: up to 11 steps** (steps whose control is not on screen are left out)
  1. "The Board" → Board
  2. "New Cards and Frames" → + Card / + Frame
  3. "A Card" → a Card
  4. "Connections" → Board
  5. "Search" → search field
  6. "The rail" → rail
  7. "The Branch switcher" → Branch switcher
  8. "Checkpoint and History" → both buttons together
  9. "The AI sidebar" → sidebar (opens it, closes it after)
  10. "Runs" → a Card
  11. "Where to read more" → account button (desktop: extra button "Go to the start screen")
- **Guest: 4 steps**: "The Board"; "A Card and its Page" → a Card; "Search"; "Reading as a Guest" → Guest badge

### C12. Tutorial (hands-on; Tutorial Workspace only, in the desktop app)
Lives in the rail, under the Frames list (at most 60 % of the rail, own scroll, buttons stay in sight). Only the ring is drawn over the app. Steps complete by themselves when the person has done them.

- **Panel**: "Tutorial", "`N` / 18"; progress track of 18 segments (done, skipped / not tried, current, open); the step: title, body, "Try it" box with the task; "Skip this step", "Hide" (tooltip "Fold the step away; it stays here in the rail"), "Leave the tutorial"; "All steps" / "Hide steps"
- **Folded**: current title + "Show step"
- **All steps list**: "`N`. `<title>`", mark ›, ✓, –, ○ and word "Showing", "Done", "Skipped", "Not tried", "To do"; each opens that step
- **Extra messages in a step**
  - Sample Card, To-do, Branch or Suggestion gone, e.g. "There is no Card called “`<title>`” on this Board any more, so this step cannot be done here. Skip it to go on."
  - "Looking for what this step needs on this computer…"
  - Missing tool box (steps 12 and 17): what is missing, what would have shown, "You can pass this step; it is listed as not tried at the end.", "Check again", "Runner settings" / "AI access"
- **18 steps → target**
  1. "The Board" → Card “Welcome to Infall”
  2. "A Card of your own" → + Card
  3. "Undo" → Undo buttons
  4. "Its Page" → open Page, else that Card
  5. "A Source" → Sources section
  6. "A Connection" → Board
  7. "A Frame" → + Frame
  8. "Search" → search field
  9. "To-dos" → rail To-dos
  10. "A Suggestion" → rail Suggestions
  11. "A Visual" → open Page, else Card “Watch a walk”
  12. "A Run" → open Page, else Card “Random walk experiment”
  13. "A Checkpoint" → Checkpoint button
  14. "Branches" → Branch switcher
  15. "A Merge" → "Merge into main…" on the Branch Graph, else rail Branches
  16. "History" → History button
  17. "The AI sidebar" → sidebar, else AI button
  18. "The end" → no target
- **End step**: "That was every part of Infall."; lists "Tried", "Skipped", "Not tried: something was missing on this computer", "Not reached"; "In a Team Workspace" + a paragraph; "This Tutorial Workspace stays on this computer. The tutorial is in the account menu, as “Tutorial”."; "Finish" (primary), "Back to workspaces" (desktop)
- Account menu row "Tutorial" shows, resumes or restarts it. Tutorial and Tour are never shown together.
- Text steps show code and rendered math inside the rail
