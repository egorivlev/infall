# Working on Infall with an AI assistant

Rules for any coding assistant in this repository. [CONTRIBUTING.md](CONTRIBUTING.md) is the full text; this file is what is needed on every task.

## The parts

| Part | Where | Language |
|---|---|---|
| `core`: Changes, Branches, Merge, Restore | `crates/core` | Rust |
| `server`: HTTP API, persistence, live updates, AI tool endpoint | `crates/server` | Rust |
| `web`: everything a Member sees | `web/` | TypeScript, React |
| `desktop`: embedded server, Runner, AI sidebar | `desktop/src-tauri` (its own Cargo workspace), `desktop/ui` | Rust, Tauri 2 |
| `deploy` | `deploy/`, `Dockerfile` | shell, Compose |
| scripts | `scripts/` | shell |

## Checks

Run the checks for every part you changed. All must pass before work is called done.

Root (`core`, `server`):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
```

`web/`:

```sh
npx tsc --noEmit -p tsconfig.app.json
npm run lint
npm test
```

`desktop/src-tauri` (needs `web/dist`; run `npm --prefix web run build` first):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

A test that prints `SKIPPED` lacks a program on this computer and passes; that is not a failure.

Running it: `sh scripts/dev-server.sh` (server on :8787, data in `.dev/`), `npm --prefix web run dev` (web UI on :5173).

## Hard rules

- **Words.** [CONTEXT.md](CONTEXT.md) is binding for every word a person reads: interface, messages, docs, commit messages about behaviour. A Card, not a node; a Change, not a commit; a Member, not a user; a Restore, not a revert. Read the entry before using a term; a new term or a new sense changes CONTEXT.md in the same piece of work. ([The words](CONTRIBUTING.md#the-words))
- **Spec first.** Anything that changes what Infall does is written in [docs/specs/](docs/specs) first or in the same piece of work. A fix that makes code match the spec needs no spec change. ([Specs before code](CONTRIBUTING.md#specs-before-code))
- **ADRs.** Read [docs/adr/](docs/adr) before proposing something they rule out. A hard-to-reverse decision gets a new one.
- **Changelog.** Anything a Member, an Admin or someone building Infall would notice gets a line under "Unreleased" in [CHANGELOG.md](CHANGELOG.md).
- **Commits.** `type(scope): what changed` in plain words; types `feat`, `fix`, `docs`, `test`, `build`, `ci`, `chore`; scopes `core`, `server`, `web`, `desktop`, `runner`, `deploy`, `spec`, `plan`. One change per commit. A `Co-Authored-By:` line names the model. Commit or push only when the person directing the work asks. ([Commits](CONTRIBUTING.md#commits))
- **Tests.** A behaviour change comes with a test that fails without it. Do not weaken or delete a test to make it pass.
- **Scope.** Change what the task needs. No drive-by rewrites, no new dependency without saying so and naming its licence (must be compatible with Apache-2.0).
- **Security.** A vulnerability is never described in an issue, a pull request or a commit message: [SECURITY.md](SECURITY.md).
