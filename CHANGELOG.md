# Changelog

What changed in Infall, newest first. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow [Semantic Versioning](https://semver.org/), and before 1.0 any version may change what came before it. The words are those of [CONTEXT.md](CONTEXT.md).

## [Unreleased]

### Added

- **Connections from the keyboard.** In a Card's panel, **Connect to a Card…** finds another Card by title and connects it, and **Edit** on each Connection changes its kind and label or deletes it.
- **The Board without a pointer.** Space keeps a Card or Frame selected while Tab moves on, so several can be moved or deleted together. F goes from a Card to its Frame and back into it. On a Frame, Enter edits the title and Alt (Option) with the arrows changes its size. I goes into the Card's panel, and Esc comes back. **Settings → Board** lists all the Board's keys.
- **Settings → About shows the Team server's version.**

### Fixed

- **Leaving saves what you are typing.** Reloading or closing the tab, and closing the window, quitting, switching the Workspace or restarting to update in the desktop app, save an open Block, title, summary or label as if you had left it. You are asked first only when something would be lost, such as an unfinished Visual, Run, Source or Comment, or text typed while there is no connection. Signing out does the same. *Seen in Chrome, in the desktop app on a Mac, and on Ubuntu in a container; not tried in Firefox, Safari or on Windows.*
- **An unsent Comment is still there when you open the Page again**, and so is an unfinished change to one, until you sign out or close the window.
- **A Comment is no longer added twice when the connection drops while it is sent.** The server had it, the page said it could not be added, and adding it again made a second one.
- **Clicking in another window no longer removes a Block you have just emptied**, for example to paste something else into it. It stays open until you leave it on the Page. The same goes for a title, a summary and a label, and for a new Block that is still empty. Others can edit the Page while it waits.
- **Work is no longer lost when a connection drops while the server is saving.** If a browser or the desktop app went away at that moment, the next edit by anyone could remove what had just been saved: an edit, a Checkpoint, a Restore, a new Branch, a Merge, an accepted Suggestion, or a whole Workspace file just brought in. The server now finishes such a write, and everyone connected sees it.
- **To-dos, Comments and Suggestions reach everyone even when their writer's connection drops.** They were saved, but the others did not see them until something else changed.
- **Two copies of the desktop app can no longer work on the same Workspaces.** They could silently delete each other's Changes. A second copy now says that Infall is already open and quits without touching anything; after a crash the app opens as usual. If the app cannot make sure it is the only copy, it says why and does not start. *Seen on a Mac in a development build; not tried on Windows and Linux. A copy of an earlier version is not noticed.* ([desktop.md](docs/specs/desktop.md#one-copy-of-the-app-at-a-time-built-2026-12-24))
- **Typed text is no longer lost when saving it fails.** The editor opens again with what was typed, or the message offers it to copy. The message now says whether the server could not be reached, refused the Change because the Board was updated meanwhile, or gave another reason. When another Member starts editing a Page while you have an editor open on it, what you had typed is offered to copy instead of being discarded.
- **The AI sidebar of the desktop app can propose a group of Cards.** Its Claude Code was told of `suggest_group` and was not allowed to use it.
- **On Windows, a folder opened for the AI is given to Claude Code by its ordinary path** (`C:\…`) instead of one not every program reads. *Not tried on Windows yet.*
- **Opening a field and leaving it without typing no longer undoes someone else's Change.** If another Member changed the same title, summary, label, Block or Source meanwhile, the untouched field put the old words back. Now only what you typed is sent.
- **The Board no longer says "Synced" while it is missing Changes.** When fetching them fails, the state reads "Reconnecting…", on the Page too, and Infall keeps trying until they are in. If a Team server was put back from a backup while a window was open, that window takes the server's Board, History, Checkpoints and Branches instead of going on with Changes the server no longer has. Undo starts anew there, and an edit that did not survive is reported as not saved. The same holds for To-dos, Suggestions, Comments and For you after a reconnect, and for To-dos, Comments and For you when you open another Branch. A page opened while the server restarts asks for everything again once it is connected.
- **The inside of a Frame works like the rest of the Board.** Dragging or scrolling there moves the view, and a double-click makes a Card.
- **Search Cards puts the Card you mean first, and says when there are more.** Exact titles and whole words come first, then titles that begin with it, other titles and summaries, with numbers in order. A list that is cut says how many more there are, for places in PDFs too. Accents, Unicode forms, extra spaces and the shape of apostrophes and dashes no longer matter, there and in **Connect to a Card…**: "schrodinger" finds "Schrödinger".
- **Searching in PDFs ignores accents too**, by the same rules as Search Cards, and so does Find in an open PDF. A ligature is its letters: "field" finds "ﬁeld".
- **Find in a PDF marks every match it counts.** Words that go over the end of a line, or that the PDF keeps apart, were counted and not marked, and another match could be shown as the current one.
- **A Source without a URL or DOI can be corrected**, such as a book from a BibTeX file.
- **What you write by hand for a Conflict is no longer lost** when the review is updated or you leave it before merging. "Edit by hand" also puts the cursor in its field.
- **History and the Merge review fit a small window and a large interface scale.** History's buttons were covered, and Branch names in a Conflict ran down one letter per line.
- **Messages are no longer hidden behind an open PDF.**
- **A press in a form no longer misses because an error appeared**, for example **Guest** when inviting someone. An empty field you only left is no complaint.
- **Keyboard shortcuts work on layouts without Latin letters**, such as Russian or Greek: ⌘K, ⌘F in a PDF, ⌘A and O on the Board, N in the Branch Graph, and ⌘, for Settings (Ctrl elsewhere). Before, only ⌘Z did.
- **Keys pressed in the Board's toolbar, menus and dialogs no longer act on the Board.** With a Card selected, Enter there opened its title instead of pressing the button, and Delete removed the Card.
- **Closing a Card's status menu or its panel no longer leaves the keyboard nowhere.** The Card has it again, or the Board when the Card was deleted.
- **Holding an arrow key is one step of Undo**, and one request, instead of one for each repeat.
- **A Local Workspace changed while its move to a Team server waits arrives with those changes.** The start screen shows the waiting move and can cancel it. If it is not known whether the server has the Workspace, the copy here does not open until that is known or the move is cancelled. The Team server's page then says so too, and an Admin can confirm that it is here or cancel; if the app cannot prepare the file, its reason is shown with **Try again**. The app also notes the server's answer by itself, when the page is gone.
- **An unreadable list of Workspaces is left alone.** The desktop app says so; before, it started an empty one. A damaged list is kept aside, and the Workspaces on this computer are listed again. A recovered Workspace has its Preset again, and one that was moved to a Team server, or sent there without an answer, does not open for changes unnoticed.
- **Unticking Get beta builds** withdraws a beta that was downloaded and not yet installed. A server that stops answering no longer holds up **Check for updates…**. When an update cannot be installed after the start screen has opened, the start screen says why.
- **Bringing a Workspace file into a Team server** no longer offers **Stop** once the file is sent, since the server then finishes it. A connection lost after that is checked with the server instead of being reported as a failure. The same goes for an error of the server's own, which can come after the Workspace is in.
- **Searching in PDFs no longer holds up everyone else.** A search, or storing a large PDF, made every other request wait. A search now holds up no one, and is faster for most words. While a large PDF is stored, lists such as To-dos and Comments are answered at once; changes still wait until it is stored, and once someone has made one, so does the Board.
- **The AI is told a Run's language.** `get_card` called every Run's code Python; it now names the Run's language and says when the output came from another one.
- **A Merge refuses a hand-written language for a Run**, and a hand-written Environment that an ordinary edit would refuse.
- **No copies left behind.** A PDF, a Workspace file being brought in or an export whose client goes away no longer leaves a scratch file beside the database.
- **Stopping the server or closing the desktop app** waits, for a few seconds at most, for work still being saved after its client has gone.
- **Updating a Team server applies new Caddy settings.** `./update.sh` now checks the Caddyfile and replaces the Caddy container on every update; before, Caddy kept its old settings. **If you updated to 0.9.3, run `./update.sh` again.** A Caddyfile that is not valid stops the update before anything is restarted.
- **A failed update says why.** When the new server does not come up healthy, `./update.sh` shows its log and the way back, and keeps Caddy and a healthy second Workspace running.
- **Restore on a Team server.** `infall restore` for a second Workspace checks that second server, not the first, and also refuses when a server is running but unhealthy. The database it sets aside keeps the work still in its `-wal` file, also in the systemd guide's steps. A backup that fails part-way is reported as failed and leaves no file behind that looks finished.

### Changed

- **A move from the desktop app to a Team server is sent from disk**, so its size is limited only by the server (8 GB unless its Admin set another limit), not by 512 MB. A file the server would refuse as too large is not sent, and the page says its size, the limit and how to raise it. The app says beforehand when there is not enough room on the disk, and when the server is too old: it needs a version after 0.9.3.
- **AI access says everything an AI can read and propose**: Cards, Page text, Visuals and groups besides Sources and Connections, and what it cannot read. **Settings → Workspace** says all that a Workspace file holds.
- A Source's note, which BibTeX import already kept, is shown under the Source and can be edited. A suggested Connection names its kind, and a suggested Card's text is shown formatted.
- **The image tag `latest` follows published releases.** It moves when a release is published, not when its tag is pushed, so `./update.sh` never brings a version nobody has approved.
- For people building Infall: `GET /api/branches/{id}/board` names its last Change (`last`), and the web client uses it to notice a server put back from a backup. `POST /api/workspace/import-ticket` gives an Admin a ticket for one `POST /api/workspace/import` within 2 hours, sent as `X-Infall-Import-Ticket` ([api.md §19](docs/specs/api.md)).
- For people building Infall: `POST /api/cards/{card}/comments` takes an `id` for the new Comment, so a client that got no answer can send it again ([api.md §19](docs/specs/api.md)).
- For people building Infall: every `/api` answer that sets no `Cache-Control` of its own now carries `no-store`.
- For people building Infall: CI checks `deploy/` and the shell scripts, and a pull request starts the amd64 image and takes it through backup, restore and update. CI runs on pull requests and on `main`, not on every branch push; pull requests that change documents alone build no packages or images.

## [0.9.3] — 2026-12-09

Group Suggestions and suggested Visuals, for the Team servers. 0.9.2 was never published as a release; only its container image went out.

**Upgrading.** The server's schema is version 10; a database or Workspace file of any earlier version is brought up to it when it is opened. A Team server is updated with `./update.sh` ([deploy/README.md](deploy/README.md)), which also brings in the deploy Caddyfiles that let 4 MiB through to `/mcp` and to accepting a Suggestion.

### Added

- **Group Suggestions and suggested Visuals.** An AI can propose a whole cluster of new Cards in one `suggest_group` call: up to 30 Cards with their Page text and Visuals, an optional new Frame around them (or an existing Frame, grown to fit), and the Connections among them and to Cards already on the Board. It arrives as one Suggestion: the review lists every Card and Connection with a checkbox, and one **Accept** adds the checked parts as one step of Undo. Unchecking a Card leaves out its Connections; a Card whose title is now on the Board starts unchecked. An AI can also propose a Visual with `suggest_block`; a Visual in a Suggestion runs only after **Show**, in the same sandbox as on a Page, and once accepted is marked AI-generated and not reviewed, as text is. Runs stay out of reach of the AI. The Suggestions list now carries a group's outline and the review fetches the rest; `/mcp`, the AI sidebar's tool calls and accepting a Suggestion take up to 4 MiB (and so do the deploy Caddyfiles). Eleven tools in all. The server's schema is version 10. *Seen in a browser against a development server: a group proposed over `/mcp`, reviewed, a Card left out, accepted and undone in one step, and a version 9 database brought to 10. Not seen: a Visual drawn in the review or on the Page (the browser used blocked the sandboxed frame), the desktop app, a Team server behind Caddy.* ([api.md §23](docs/specs/api.md#23-m22--group-suggestions-and-suggested-visuals))

## [0.9.2] — never released on its own; published with 0.9.3 on 2026-12-09

The first version of Infall published as open source, under the Apache License 2.0, and the version three researchers are to try on real work before 1.0. Everything built until now is in it: the sections below list what is new since the internal builds of 0.1.0, and [Before 0.9.0](#before-090) lists what came before. There was no release of 0.9.0 or 0.9.1: those numbers were only the Team server's container images of 26 November 2026, so this section covers them too.

**What has been seen working where.** On macOS the app is built, packaged and used, and every part's tests pass. Ubuntu has been run only in containers (installed, started with no network, a Tutorial Workspace opened), not on a desktop. **Windows compiles and its installer is built, but Infall has never been started on Windows.** The screens added in this version were tested in a browser against a fake server and in development builds; they have not all been gone through by hand in the packaged app ([the release checklist](docs/specs/release.md#8-before-handing-out-a-release-m13)). The AI's new Suggestions and its files and folder were checked by tests only, one of them against the real Claude Code on macOS, and not yet by hand in the packaged app. Where an entry was checked less than that, it says so in italics.

**Upgrading.** The server's schema is version 9; a database or Workspace file of any earlier version is brought up to it when it is opened. A Team server is updated with `./update.sh` ([deploy/README.md](deploy/README.md)).

### Added: the AI proposes Cards and Page text, and reads your files

- **An AI can suggest new Cards and Page text.** Besides Sources and Connections, the AI (sidebar, Claude app connector or OpenRouter) can now propose a new Card, with a summary, a status, a Frame, a first text on its Page and a Card it relates to, and can propose a new text Block on a Card's Page or new text for an existing one. Nothing changes until a Member accepts it in Suggestions. Accepted text is marked AI-generated and not reviewed, as Pinned text is, and a proposed rewrite of a Block that someone has changed since cannot be accepted. The tools are `suggest_card` and `suggest_block`, and `get_card` now also lists the Page's Blocks with their ids. The server's schema is version 9.
- **Files and a folder for the AI sidebar** (desktop app). **Add files…**, dropping files, and **Open folder…** let Claude Code read them during one Conversation, with its Read, Glob and Grep tools only: still no shell, no writing, no web. Suggestions it makes meanwhile are **held**: only you see them until you **Share with the team**, so text on a Board cannot get a private file copied to everyone. Files go when the Conversation is cleared or the window closes.

### Added: updates

- **The desktop app updates itself.** A build from this repository's releases looks for a newer one (at start and while it runs, at most once a day, and from **Infall → Check for updates…**), downloads it, checks it against the update key built into the app, and asks **Restart to update** or **Later**; the start screen keeps the line. Restarting backs up every Local Workspace first. **Infall → Get beta builds** follows the build of every change to `main` (the Latest build release, looked for every five minutes) instead of published versions. An app installed before this has no updater and is downloaded once more by hand. *Seen: the check, the download and the signature check against a feed on the same Mac. Seen since, on a Mac with Apple silicon: a beta build found, downloaded and installed by **Restart to update**, the app opening again by itself with no second question from macOS. Not seen: an update on Windows, Ubuntu or an Intel Mac, an update to a published version, the question arriving by itself over an open Workspace.* ([release.md §11](docs/specs/release.md#11-updates-m20-groundwork))
- **An outdated Team server is said.** A Team server's health check names its version, and the desktop app, when it opens a Team Workspace whose server is older than the app, says so once ("This workspace's server is outdated": everything that server has still works; what is newer appears once an Admin updates the server). A server too old for the app to work with is not opened, with a sentence asking for an Admin to update it; no server is that old today. *Seen as tests only.* ([desktop.md](docs/specs/desktop.md#an-outdated-team-server-built-2026-11-28))

### Added: from alone to a team

- **Move to a Team server…** on the desktop app's start screen moves a Local Workspace onto an **empty** Team server: the app writes its Workspace file and opens the server, whose first screen offers the Admin **Bring in <name> from this computer**. The local Member's Changes, Checkpoints, To-dos, Pins and Comments become the Admin's. The copy on this computer stays, marked **Moved to <host>**, and opens read-only. *The whole move has not been seen end to end in the packaged app; its parts were tested apart.*
- **An empty Team server's first screen**: **Start empty** or **Bring in a Workspace file…**, with progress, and the names the file brought, each with **Invite**. The same on the command line: `infall-server import-workspace <file> --admin-email <e>`.
- **Leaving a server**: an Admin's **Export Workspace file…** (Settings → Workspace), and `infall-server export-workspace <dest>`. The file holds every Branch, the history, Checkpoints, To-dos, Comments, Suggestions and PDFs, with Members and Admins as names only: no emails, passwords, sessions, invites, access tokens, AI settings or Guests. The desktop app opens it as a Local Workspace; another empty Team server takes it in with everyone else as **not signed in yet**.
- **Members as names**: an invite can take over such a name, and whoever accepts it becomes that Member, with everything under the name.
- **Comments**: one thread per Card, `@` mentions of Members, edit and delete one's own (an Admin any), resolve and reopen, a count on the Card. Outside versioning like To-dos, kept when the Card is removed, never shown to Guests.
- **For you**: the Comments that mention you, beside To-dos, with an unseen count and a short notice when a mention arrives.
- **The official container** for a Team server: `deploy/compose.yaml` with Caddy and automatic HTTPS from one domain setting, a Workspace file as the daily backup (database copies besides, for putting the server back with its sign-ins), a checked copy of the database before every upgrade, the first Admin in one command, and `deploy/update.sh` to update it in one command. Images for amd64 and arm64 at `ghcr.io/egorivlev/infall`. *Rehearsed in containers against `localhost`, not yet on a real domain, and not yet installed by someone outside the project from the guide.*

### Added: PDFs on Sources

- A Source carries one PDF: **Attach PDF…** or drop a file, **Open PDF**, **Replace…**, **Remove PDF**, each one step of Undo. Stored once by its SHA-256 in the Workspace's database, never duplicated. At most 100 MB a file by default (`INFALL_MAX_PDF_MB`), PDFs only.
- **The reader**, in the Page's place: pages, zoom, **Fit width**, **Find** (⌘F / Ctrl+F), text selection, **Open in the system viewer** (desktop) or **Save a copy** (browser). PDF.js ships with Infall.
- **Search** (⌘K / Ctrl+K) finds words inside PDFs: "in the PDF of <title>, page N".
- **Fetch the PDF from arXiv** after **Look up** found an arXiv paper: the server downloads it, sending only the id, and only when that button is pressed. *Tested against a fake arXiv; not yet once for real by hand.*
- **Import BibTeX…** reads the `file` fields of Zotero, JabRef and Mendeley exports: in the desktop app, **Attach the PDFs…** from a folder you pick. In a browser the entries come in without their PDFs, and the report says how many had one.
- **Workspace files carry the PDFs**: exports, backups, moves. **Export…** on the start screen asks whether to include them.

### Added: Runs in more than Python, and an environment per Run

- A Run names its **language** (Python unless set) and, for Python and Q#, an **environment**; each Member decides on their own computer what those names start. Nothing is ever installed.
- **Runner settings**: Python environments found (conda, pyenv, `venv` / `.venv` in the folder, the `PATH`) or added by hand; names a Run asks for, asked once when a Run names one this computer lacks; **Languages**: Q# through the default Python's `qdk`, presets for Julia, R, JavaScript (node) and Shell (bash; on Windows Git for Windows' bash), and any other language as a program with `{file}` among its arguments. A program that is there but does not work (it crashes or fails when asked its version) is shown with the reason, and never offered first.
- **The approval window** names the language, the environment and the interpreter or command. An approval is remembered per code, language, interpreter or program, and folder, so the same code sent as another language asks again. Approvals from earlier versions ask once more.
- **A result records what ran**: the Python version and up to 32 packages the code imported ("Python 3.12.3 · numpy 2.1.0, …"), Q#'s `qdk` version, or another language's `--version`; and `[infall] This environment has no package <name>.` when one is missing.
- **Stop** also ends what a Run started outside its process group (Julia's `Distributed` workers, `run(detach(…))`, a shell's background jobs), on macOS and Linux.
- A Run in a language other than Python gets a UTF-8 locale when none is set, so that R prints "αβγ" as letters.
- Every Run starts with the documented usage-report switches of `qdk` / `qsharp`, `huggingface_hub` and `mlflow` turned off.
- An app older than 0.9.0 refuses a Run in another language ("Update Infall on this computer to run Julia code.") instead of running it as Python.
- *Run for real on macOS: Python, Q# (qdk 1.28 and 1.34), node, bash; tests against real Julia and R were added and skip where those programs are missing. Not run on Windows or on a Linux desktop.*

### Added: the Board as a picture

- **Export ▾** → **Board as SVG…** or **Board as PNG…** (1×, 2×, 4×), the whole Board or the visible area, on the theme's background or a light one, as of the moment History shows.

### Changed

- A 0.x release on GitHub is no longer marked as a pre-release (a version like `1.2.0-rc.1` still is): installed apps update to the newest release that is not one.
- `GET /api/health` also answers the server's `version`. It is public, as the health check always was: anyone who can reach a Team server can read which version it runs.
- **The name in the code is Infall.** The programs, packages, folders, settings and the app's identifier (`app.infall.desktop`) were renamed from the working name `qoop`. What an earlier build left keeps working: the first start moves the app's folders from `app.qoop.desktop` (checked byte for byte, nothing written over); the page carries over its stored settings; Runs still find `QOOP_RUN_DIR` and `import qoop`; `qoop_pat_` access tokens are accepted; `QOOP_*` variables are read when the `INFALL_*` one is not set, with a warning. You sign in to a Team Workspace again once. Details: [desktop.md](docs/specs/desktop.md#names-before-the-rename), [api.md](docs/specs/api.md#names-before-the-rename). *Tested with temporary folders.*
- **Changes are stored append-only**: an edit appends rows instead of rewriting the whole Workspace, so an edit no longer gets slower as the history grows.
- **Windows: Local Workspaces live in the local app data folder** (`%LOCALAPPDATA%\app.infall.desktop\`), not the roaming one; those an earlier build kept in `%APPDATA%` are moved on the first start. *Tested with folders on macOS; never run on Windows.*
- The top bar's first row is 36 px; in the macOS app the window buttons sit in its middle, follow the interface scale, and give their room back in full screen.

### Fixed

- **Windows: the AI sidebar finds a Claude Code installed with npm.** Such an install leaves only `claude.cmd` and `claude.ps1` on `PATH`, and the app looked for `claude.exe` there alone; it now also uses the `claude.exe` inside npm's package beside them. *Tested with folders on macOS; not run on Windows.*
- Found by running the web UI against the real server: History and Merge name PDF changes; search shows the matched word in its snippet; the reader shows the page of a find hit; the theme and interface scale no longer flash at their defaults when the page loads (the server's content security policy refused the inline script).
- A pending move to a server that is not empty, or by someone who is not its Admin, says why, and can be cancelled from the server's page.
- The invite page of a claimed name says whose work comes with it.
- The search field's focus ring is no longer hidden by the Branch stripe on a Branch other than main.

### Not in this version

- **Signed builds.** The macOS app is signed ad hoc and not notarised; the Windows installer and the Ubuntu package are unsigned. [README.md](README.md#install-from-a-release) says how to open them and how to check a download against its SHA-256.
- **Updates for apps installed before 28 November 2026.** Builds made before then have no updater: such an app is replaced by hand once, and updates itself from then on.

## Before 0.9.0

Internal milestones of the [plan](docs/plans/2026-11-24-road-to-1.0.md), all numbered 0.1.0 and never released. They are listed here for the record, in the names of their day (the code was still called `qoop`, so for example `qoop.step`).

### M15 — Undo, and the Board at size

- **Undo and Redo** (Cmd/Ctrl+Z, Shift+Cmd/Ctrl+Z) for every Board and Page gesture, undoing only your own recent Changes on the Branch, as new Changes. The desktop Edit menu names the step. The Tutorial has an Undo step; the Tour shows it.
- **The Board at size**: a generator for large Workspaces (2 000 Cards, 50 000 Changes), measurements ([scale.md](docs/specs/scale.md)), and a Board that draws only what is in view. A test fails when the numbers regress.
- *The Edit menu's own items were seen in a development build; a real Cmd+Z in a frontmost packaged app, Windows and Linux were not.*

### M15b — the Branch Graph

- The Branches screen became the Branch Graph: every Branch from the first Change, forks and Merges drawn, Checkpoints marked; start a Branch from any point; preview the Board there. History's Activities end at Checkpoints.

### M16 (part) — Windows and Ubuntu without the machines

- Ubuntu arm64 packaged and run in containers, every check of the script passing; fixes to that check.
- Windows: compiles for the GNU target, the installer is assembled; a fix for older mingw-w64.
- Continuous builds and tests for all three systems ([.github/workflows](.github/workflows)).
- *The real Windows and Ubuntu desktop runs are still to do ([release.md §9.3](docs/specs/release.md#93-the-first-run-on-a-real-windows-machine-by-hand)).*

### M14 — Solid ground

- Four known defects fixed (sideways scroll at 150 %, one session cookie for all Local Workspaces, raw database import, BibTeX case protection); a rescue import of a hand-copied `workspace.sqlite`.

### M12 and M13 — Workspaces on this computer, getting work in and out

- **Local Workspaces**: the server runs inside the desktop app; a start screen lists every Workspace and makes new ones from Presets (Tutorial, Blank, Literature review, Research project). No server, no sign-in.
- The hands-on **Tutorial**, **Settings** with three interface scales.
- **Workspace files** (`.infall`): export, import, and a backup of every Local Workspace each day it is opened (newest seven kept). Page as Markdown, printing, BibTeX out and in, **Look up** of a DOI or arXiv id.

### M11 — Ubuntu and Windows packages, the Tour

- `.deb` for Ubuntu 22.04/24.04 and an installer for Windows, built by scripts without tauri-cli. A Tour of Infall and a written tutorial.

### M10 — First real use

- The macOS disk image, signed ad hoc; the deploy guide followed on a clean Debian in a container, with backup and restore; the first-day page. The product's name became Infall.

### M9 — the Runner monitor

- While a Run executes: processor, memory, graphics processor, time, and progress the code reports (`qoop.step`, `qoop.progress`, or a `tqdm` bar). *macOS; Linux paths tested only against hand-written text.*

### M8 — Runs and the Runner

- Run blocks: code executed on the Member's own computer, only after they have read and approved it in the app's own window; output, figures and the environment captured into the Page.

### M7 — the desktop app and the AI sidebar

- The Tauri shell around the web UI, with the AI sidebar running on the Member's own Claude Code (only Infall's tools allowed) or on OpenRouter; Pin an answer to a Page.

### M6 — Visuals and Guests

- Visual blocks (sandboxed interactive figures) and a read-only Guest view of main.

### M5 — the AI tool layer

- An MCP endpoint and access tokens; Suggestions an AI makes for a Member to accept.

### M4 — Pages, Sources and To-dos

- A Page inside each Card (text, formulas, code, Sources), and To-dos.

### M3 — Merge

- Merge review between Branches, with conflicts decided by hand and Merges that can be undone.

### M2 — History, Checkpoints, Restore, Branches

- Every Change in History; Checkpoints; non-destructive Restore; Branches.

### M1 — the Board

- The core model (Cards, Frames, Connections, Changes), the server, the web app with its live Board, the deploy kit.

[Unreleased]: https://github.com/egorivlev/infall/compare/v0.9.3...HEAD
[0.9.3]: https://github.com/egorivlev/infall/releases/tag/v0.9.3
[0.9.2]: https://github.com/egorivlev/infall/tree/v0.9.2
[0.9.0]: https://github.com/egorivlev/infall/releases/tag/v0.9.0
