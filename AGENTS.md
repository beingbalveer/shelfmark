# Shelfmark repository rules

## Agent Office workflow

Work on this repository moves through the project's issue pipeline, never through a chat turn:

- `todo` → **Planner** writes the implementation plan on the issue, then sets `building`.
- `building` → **Coder** implements on an isolated branch, verifies it with the project's tests, delivers a branch/PR summary, then sets `reviewing`.
- `reviewing` → **Reviewer** verifies (re-runs tests, exercises the feature, checks regressions), then approves (`ready_to_merge`) or sends back (`building`).

Each step is its own Multica run with its own branch. Every run must end with its artifact posted on the issue — a plan comment, a branch/PR summary, or a verdict. Do not implement another step's work, and do not do repo work in chat.

## Delegation and subagents

Subagents exist inside a single run, but they are **not visible in Multica** and they do not survive the run:

- A Multica run ends when the top-level turn ends. Never end a turn while a subagent is still running or any work is outstanding — the child is orphaned, its result is lost, and the issue gets a status line instead of an artifact.
- Delegate only work whose result you collect and use in the same turn (read-only exploration, a search, a second opinion). Never delegate the deliverable itself and stop.
- Prefer foreground work. If a subagent call returns immediately, keep the turn alive until its result arrives, or do the work directly.

## Parallel work

Parallelism is per issue, not per subagent: each workstream is its own issue with its own assignee and run. Split work into separate issues only when each piece can be delivered and verified on its own.

## Hand-offs

- A hand-off is a status change (which reassigns the issue and starts the handler's run) or a comment mention. `issue assign` to the agent that already owns the issue starts no run.
- Before claiming work is with someone, read it back: assignee, status, and that handler's own comment on the issue.
- If a run produces nothing, find the cause and re-dispatch through a status transition or a mention — not by repeating the same assignment.

## Main-session exceptions

A main session may answer questions that need no repository access, ask the user for clarification, and make the small process edits needed to fix these rules.
