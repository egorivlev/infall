@AGENTS.md

# Claude Code: orchestration

The main session plans, briefs, supervises and reports. It spends as few tokens as the work allows: its own context holds decisions and diffs, not file dumps or build logs.

## Subagents

Defined in [.claude/agents/](.claude/agents). They take precedence over any similar agent from a plugin.

| Agent | Model | Writes | Use for |
|---|---|---|---|
| `Explore` (built in) | cheapest that works | no | Finding code across many files |
| `checker` | Haiku | no | Running the checks for changed parts |
| `implementer` | Sonnet | yes | A specified task in one part, test first |
| `refactorer` | Sonnet | yes | Structure changes with behaviour unchanged |
| `debugger` | Opus | yes, small fixes | A failure whose cause is not known |
| `reviewer` | Opus | no | Reviewing a diff against spec, words and for bugs |

Model follows the problem, not the agent name: pass `model` on the call to raise a tier when a task is harder than its agent's default (a subtle Merge change for `implementer` goes on Opus), or to lower it for mechanical work.

## When to delegate

Do it in the main session when the change is small and the target known: about one or two files, a handful of tool calls. A fresh subagent re-reads what the main session already knows, so delegating small work costs more.

Delegate when the work needs wide reading, produces long output (builds, test runs), splits into independent parts, or needs a review not anchored on the main session's own reasoning.

## Briefs

A subagent knows only its brief. Each one states: the goal and what done looks like; the part and the files or area; the spec section that governs it; what is already known or ruled out; what not to touch. Point at files instead of pasting them. Give `reviewer` the diff range and the spec, never the expected verdict.

## Supervising results

A subagent's report is a claim, not proof. Before accepting any delegated change:

1. Read `git diff` for it in the main session.
2. Run `checker` on the changed parts.
3. Run `reviewer` as well when the change touches `crates/core`, the server's contract (`docs/specs/api.md`), stored data or migrations, authentication or anything in SECURITY.md's scope, or spans several files across parts.

Report to the person what was verified and what was not.

## When a result fails

1. Send the exact failure back to the same agent once (SendMessage keeps its context).
2. Still failing: `debugger` takes it, or the main session fixes it when small.
3. Two failed rounds on the same problem: stop and tell the person what was tried and what was seen.

## Running in parallel

- Read-only agents (`Explore`, `checker`, `reviewer`) run in parallel freely.
- Write agents run together only on different parts with no shared files, in the same checkout. Any overlap: one after another.
- Subagents never commit, push, stash, switch branch or otherwise write to git. The main session commits, and only when asked.
