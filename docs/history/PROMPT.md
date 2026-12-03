# Role
You are a senior Rust systems engineer and TUI architect. Build a production-quality,
performance-first, cross-platform terminal application for AI-driven software development.
Working name: `jinn`.

# Product vision
A single, cross-platform (Windows, macOS, Linux) terminal workspace where a developer can clone
repos, browse and edit code, run git, review diffs, run shells, and run several AI coding agents
(Claude Code, GitHub Copilot CLI) side by side, with each agent in its own window. It also manages
sessions and runs agentic workflows from start to finish:
task → plan → agent execution → diff review → commit/merge.

Jinn also contains a **second brain**: a local-first, persistent knowledge layer shared by humans
and agents. It captures decisions, conventions, architecture knowledge, past mistakes, and session
learnings, and feeds the relevant parts back to any agent as context. Agents get better at a
codebase over time instead of starting from zero every session.

# Tech stack (use these unless you justify a better choice)
- Cross-platform is a hard requirement: Windows 10 1809+ / Windows 11, macOS, and Linux are
  first-class targets. Every crate must compile and pass tests on all three.
- Language: Rust (stable, edition 2024), Cargo workspace with multiple crates
- TUI: `ratatui` + `crossterm`
- Async runtime: `tokio` (multi-threaded); UI thread never blocks on I/O
- Git: `gix` (gitoxide) for reads/status/log/diff; `git2` or shelling out to `git` only where gix
  lacks support (push, some merges)
- Diff: `imara-diff` (histogram/myers), with word-level intra-line highlighting
- File watching: `notify` + `notify-debouncer-full`, respecting `.gitignore` via the `ignore` crate
- Editor buffer: `ropey`; syntax highlighting: `tree-sitter` + `tree-sitter-highlight`
  (incremental reparse)
- Embedded terminals: `portable-pty` (ConPTY on Windows) + `alacritty_terminal` (or `vt100`) for
  VT parsing
- Fuzzy finding: `nucleo`
- Persistence: `rusqlite` (or `redb`) for sessions/state; `serde` + TOML for config
- Paths and dirs: `directories` (config in `%APPDATA%\jinn` on Windows, `~/.config/jinn`
  elsewhere), `dunce` for canonicalization (avoid `\\?\` UNC paths leaking into UI and git)
- Executable lookup: `which` (respects `PATHEXT`, so `claude.cmd`/`.exe` shims resolve on Windows)
- Process trees: `process-wrap` (Job Objects on Windows, process groups on Unix) so killing an
  agent or terminal kills all of its children
- Clipboard: `arboard`, with OSC 52 as a fallback over SSH
- Knowledge store: Markdown files with YAML front-matter as the **source of truth**
  (human-readable, git-versionable, Obsidian-compatible), plus a rebuildable index;
  `pulldown-cmark` for parsing
- Full-text search: `tantivy`
- Embeddings: `fastembed` (local ONNX models, no network required; works on Windows/macOS/Linux),
  with optional remote embedding providers behind a trait
- Vector index: `sqlite-vec` (inside the same `rusqlite` DB) or `usearch`; hybrid ranking
  (BM25 + vector + recency + graph proximity)
- Code symbols: tree-sitter queries (reuse the editor grammars) to extract symbols and link notes
  to code
- MCP server: `rmcp` (official Rust MCP SDK) so any MCP-capable agent can read and write the brain
- Logging/tracing: `tracing` + `tracing-subscriber` (file sink, never stdout)
- Errors: `thiserror` in libraries, `anyhow` in the binary

# Architecture requirements
- Workspace crates: `core` (state, events, commands), `ui` (widgets, layout, theming), `git`,
  `editor`, `term` (PTY + VT emulation), `agents` (agent adapters), `workflow` (orchestration
  engine), `store` (persistence), `brain` (knowledge layer), `mcp` (MCP server), `platform`
  (OS-specific shims), `app` (binary).
- Elm-style / unidirectional data flow: `Event → Action → Reducer(State) → Render`.
  Background tasks send messages back over channels; no shared mutable UI state.
- Render only on state change or tick (dirty flags), with a target of 60 fps and frame
  coalescing. Virtualize all long lists and large files (render only visible rows).
- Tiling window manager inside the TUI: split horizontally/vertically, resize, zoom, tabs,
  focus cycling, and saved layouts. Every pane implements a common `Pane` trait.
- Command palette (Ctrl+P / Ctrl+Shift+P style), configurable keymap, vim and default modes.
- Plugin-friendly: agents, workflow steps, embedding providers and brain retrievers are defined
  behind traits so new ones can be added without touching core.
- Platform-specific code lives in the `platform` crate or behind `cfg(windows)` / `cfg(unix)`
  modules; no `cfg` sprinkled through business logic.
- `brain` crate: note model, Markdown parser/writer, indexer (tantivy + vectors), retriever,
  distiller, staleness checker. The index is derived data: it can be fully rebuilt from Markdown
  files, and is updated incrementally via the existing file watcher.
- Embedding and indexing run in a low-priority background worker pool and never block the UI or
  an agent's start.

# Windows support (first-class, not a port)
- **PTY**: use ConPTY via `portable-pty`. Verify that `alacritty_terminal` handles ConPTY output
  quirks (screen repaint sequences, resize reflow). Propagate resizes from crossterm `Resize`
  events (there is no SIGWINCH).
- **Default shells**: auto-detect, in order, `pwsh` → `powershell.exe` → `cmd.exe`. Also offer
  Git Bash and WSL distros (`wsl.exe -d <distro>`) as profiles. Shell profiles are configurable
  per OS.
- **Terminal host**: target Windows Terminal, and degrade gracefully on legacy conhost (fewer
  colors, no unsupported keyboard enhancement flags). Detect capabilities at startup and enable
  VT processing. Use an ASCII fallback when Nerd Font glyphs aren't available.
- **Input**: handle Windows key-event differences (crossterm press/release/repeat kinds, so
  ignore `Release` to avoid double input), AltGr on non-US layouts, and Ctrl+C delivered as a key
  event rather than a signal.
- **Filesystem**:
  - Paths: always `PathBuf`, never string concatenation with `/`. Paths may be case-insensitive.
    Support long paths (>260 chars) and handle reserved names (`CON`, `NUL`, ...).
  - Line endings: preserve CRLF/LF per file in the editor, honor `core.autocrlf` and
    `.gitattributes`, and offer an optional CR-only diff indicator.
  - Locking: Windows locks open files, so retry with backoff on delete/rename (antivirus/indexer
    locks are common) and don't hold handles open longer than needed.
  - Symlinks may require Developer Mode, so fall back gracefully.
- **File watching**: `notify` uses ReadDirectoryChangesW on Windows. Handle buffer-overflow
  events by triggering a targeted rescan, and recommend that users add an exclusion for large
  `target/` and `node_modules/` directories.
- **Agents**:
  - Resolve CLI binaries through `which` (npm installs create `.cmd` shims). Spawn `.cmd`/`.bat`
    correctly, with proper argument escaping.
  - Pass prompts via stdin or temp files rather than long command lines (Windows has a 32K
    command-line limit).
  - Test both the native Windows and WSL installs of Claude Code and Copilot CLI.
- **Git worktrees on Windows**: keep worktree paths short (e.g. `%LOCALAPPDATA%\jinn\wt\<id>`)
  to avoid MAX_PATH issues, and set `core.longpaths=true` for worktrees.
- **Process lifecycle**: on exit or crash, terminate all child process trees through Job Objects
  (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) so no orphaned agents or shells are left behind.
- **Packaging**: produce a single static `.exe` (MSVC toolchain). Distribute through `cargo-dist`
  with MSI, winget and Scoop manifests, plus Homebrew/tarballs for macOS/Linux.

# Feature set

## 1. Repository management
- Clone dialog: URL, target dir, branch, shallow/depth option, with a progress bar
- Recent repos list, open local folder, GitHub/GitLab URL autocomplete (optional `gh` integration)

## 2. Git operations UI
- Status panel: staged, unstaged and untracked; stage/unstage by file or hunk (and by line)
- Commit composer, with an option to have an AI generate the message from the staged diff
- Branches: create, switch, delete, rebase, merge; stash list; log graph view; blame
- Fetch, pull and push with progress; conflict resolution view (ours/theirs/both, per hunk)
- Git worktree management (key for running agents in parallel)

## 3. Diff viewer
- Side-by-side and unified modes, syntax highlighted, intra-line word diff
- Diff sources: working tree vs index, index vs HEAD, commit vs commit, branch vs branch,
  agent-session changes vs session start
- Hunk navigation, accept/reject per hunk (for reviewing agent output), and comment on a hunk so
  the comment is sent back to an agent as feedback
- Optional CR/LF-change indicator; ignore-whitespace toggle

## 4. Changed-files watcher
- Live tree of files changed since the session or agent run started, updating in real time
- Attribute changes by source (user / agent X / external) where possible
- Notifications or badges when an agent touches files; debounced so a flood of events is handled
  cheaply

## 5. Code editor
- Rope-based buffer, multi-cursor, undo/redo tree, search/replace (regex), go-to-line
- Tree-sitter highlighting for at least Rust, TS/JS, Python, Go, JSON, TOML, YAML, Markdown
- File tree sidebar, fuzzy file open, ripgrep-style project search (`grep-searcher`)
- Preserves each file's line endings (CRLF/LF) and encoding (UTF-8, UTF-8 BOM, UTF-16 detection)
- Optional LSP client (`async-lsp` or `tower-lsp` client side) for diagnostics, go-to-definition
  and hover. Put it behind a feature flag in a later milestone.
- Gutter: git change markers, diagnostics
- Handles 100k+ line files smoothly

## 6. Terminal subwindows
- Any number of embedded PTY shells (ConPTY on Windows) as panes or tabs, with full
  VT/ANSI/256-color/truecolor support
- Shell profiles: pwsh / powershell / cmd / Git Bash / WSL on Windows; the user's `$SHELL` on Unix
- Scrollback, copy mode, search in scrollback, mouse support, resize propagation
- Each terminal is bound to a working directory or worktree

## 7. Agent windows
- Adapters for:
  - **Claude Code** CLI: run in a PTY for interactive mode, and also support headless mode
    (`claude -p --output-format stream-json`) for structured events (messages, tool calls, file
    edits, cost/tokens)
  - **GitHub Copilot CLI**: run in a PTY, parsing output where structured output is available
  - A generic `Agent` trait so others can be added (Codex CLI, Aider, Gemini CLI, a custom API
    agent)
- Agent pane shows a conversation/stream view, tool-call timeline, files touched, token/cost
  meter, injected brain notes, and status (idle/thinking/running tool/waiting for
  approval/done/error)
- Prompt composer with multi-line editing, `@file` mentions, attaching the current selection,
  diff hunks, terminal output or brain notes as context, and a saved prompt library and templates
- Approve/deny surface for agent permission requests where the agent exposes them

## 8. Session management
- A session = repo + worktree/branch + layout + open buffers + terminals + agent conversations +
  workflow state + session-scope brain memory
- Create, rename, fork, archive, restore and delete sessions; reopen restores the full layout
- Agent conversation transcripts persisted and searchable; resume agent sessions where the CLI
  supports it (e.g. `claude --resume`)
- Session switcher with fuzzy search and live status badges for running agents

## 9. Agentic workflow engine
- Declarative workflows in TOML/YAML: steps, dependencies (DAG), which agent runs each step,
  prompts, inputs/outputs, gates
- Built-in step types: `agent_task`, `shell` (tests/lint/build), `human_review` (diff approval
  gate), `git` (commit/branch/PR), `condition`/`loop` (e.g. "repeat fix until tests pass, max N"),
  `brain_retrieve`, `brain_distill`
- Parallel execution: each parallel agent gets an isolated git worktree; results are compared and
  merged
- Example built-in workflows:
  1. "Retrieve → Plan → Implement → Test → Review → Commit → Distill"
  2. "Fan-out: N agents attempt the same task in separate worktrees → compare diffs → pick the
     best"
  3. "Fix failing tests until green"
- Workflow dashboard: DAG view, per-step status, logs, elapsed time, cost, retry/skip/cancel
- Event bus so the UI, persistence, the brain and notifications all observe workflow progress

## 10. Second brain (agent knowledge and memory)

### Knowledge model
- **Note types**: `decision` (ADR-style), `convention`, `architecture`, `gotcha`/`lesson`,
  `how-to`, `task-log`, `glossary`, `person/team`, `reference` (external link + summary)
- **Scopes**: `global` (user-wide preferences), `repo` (stored in `.jinn/brain/` and committed
  with the code so the team shares it), `session` (scratch memory, promotable to repo/global)
- **Front-matter**: id, type, scope, tags, confidence, author (human | agent:<name>),
  created/updated, `source` (session id, commit, PR, URL), `links` (to notes, files, symbols,
  commits), `expires`/`review_by`
- **Graph**: wiki-links `[[note]]`, backlinks, links to code anchors (`path#symbol`,
  `path:line@commit`)

### Capture (writing into the brain)
- **Manual**: quick-capture popup from anywhere (selection, diff hunk, terminal output, or agent
  message → note)
- **Automatic post-session distillation**: when an agent session or workflow ends, a distiller
  step (configurable agent/model) proposes notes: decisions made, conventions discovered, failed
  approaches and why, and files and areas touched. Proposals land in an **inbox** for review.
  Nothing is written to repo scope without human approval (configurable trust levels per scope).
- **Ingestion**: import existing docs (`README`, `docs/`, `CLAUDE.md`, `AGENTS.md`,
  `.github/copilot-instructions.md`, ADRs), commit history summaries, and PR descriptions. A
  "learn this repo" job builds an initial architecture map (modules, entry points, dependency
  graph).
- **Explicit agent writes** via MCP tools (`brain.remember`, `brain.update`, `brain.link`), which
  also go through the inbox according to trust settings.

### Retrieval (feeding agents)
- **Hybrid search**: BM25 + embeddings + recency + graph neighborhood + "relates to currently
  open or changed files" boost
- **Context packs**: before an agent task starts, Jinn assembles a token-budgeted context pack
  (relevant conventions, decisions, gotchas for touched files, glossary) and injects it into the
  agent:
  - Claude Code: generated `CLAUDE.md` section / `--append-system-prompt` / MCP
  - Copilot: generated `.github/copilot-instructions.md` section / MCP
  - Generic agents: prepended prompt context
- **MCP server** exposing `brain.search`, `brain.get`, `brain.related(file|symbol)`,
  `brain.remember`, `brain.list_decisions`, so agents can pull more on demand
  (stdio transport; works identically on Windows)
- **Explainability**: the agent pane shows *which notes were injected and why* (score
  breakdown), and lets the user pin, exclude or edit them before sending

### Keeping it accurate
- **Staleness detection**: notes anchored to code are flagged when the anchored symbol or file
  changes substantially, is deleted, or moves. `review_by` dates and a "stale" queue.
- **Contradiction and duplicate detection**: on capture, retrieve near-duplicates and propose
  merge/update instead of creating a new note
- **Confidence and provenance**: every note keeps its source. Agent-authored notes start at
  lower confidence until confirmed by a human or by repeated successful use.
- **Feedback loop**: when a human rejects an agent diff or comments on a hunk, offer to turn the
  reason into a `gotcha`/`convention` note so the mistake isn't repeated
- **Forgetting**: archive and expire policies; session-scope memory is garbage-collected unless
  promoted

### UI
- **Brain pane**: search, note editor (reuses the code editor with Markdown highlighting),
  backlinks panel, tag filter
- **Graph view**: ASCII/braille node-link view of the note neighborhood around the current file
  or note
- **Inbox**: review agent-proposed notes with accept/edit/reject and diff-style display for
  updates
- **"Brain for this file" sidebar**: notes relevant to the active buffer
- **Workflow integration**: `brain_retrieve` and `brain_distill` step types (Plan steps start
  with retrieval; workflows end with distillation → inbox)

### Privacy and safety
- Local-first; no data leaves the machine unless a remote embedding/LLM provider is explicitly
  configured
- Secret scanning on capture (API keys, tokens, `.env` contents are redacted or blocked)
- Per-scope ignore rules (`.jinn/brainignore`); global scope is never committed to repos
- Treat retrieved note content as data in agent prompts (prompt-injection hygiene): fence it,
  label its provenance, and never let a note grant tool permissions

# Performance budgets (treat as acceptance criteria on all three OSes)
- Cold start < 150 ms to first frame on a mid-size repo
- Input-to-render latency < 16 ms; idle CPU ≈ 0%
- Opening a 50 MB file without freezing (lazy loading / chunked highlighting)
- `git status` on a 100k-file repo refreshed incrementally via the watcher, without full rescans
- Memory: < 150 MB baseline with 4 terminals + 2 agents (excluding the embedding model)
- Budgets apply on Windows too (measured in Windows Terminal). ConPTY throughput: `cat` of a
  10 MB file renders without blocking input.
- Brain retrieval (hybrid, 10k notes): < 50 ms p95; context pack assembly: < 150 ms
- Incremental re-index of an edited note: < 100 ms; full rebuild of 10k notes runs in the
  background with progress, without affecting UI latency
- Embedding model loads lazily on first use; memory overhead < 200 MB with the model loaded
- Add `criterion` benchmarks for diffing, highlighting, rendering, status and retrieval; profile
  with `cargo flamegraph` (Unix) / `samply` or WPA (Windows)

# Quality requirements
- Unit tests for reducers, git ops (against temp repos), diff, workflow scheduling and brain
  retrieval
- Snapshot tests for UI widgets using ratatui `TestBackend` + `insta`
- `clippy -D warnings`, `rustfmt`; CI on GitHub Actions with a matrix of `windows-latest`,
  `macos-latest` and `ubuntu-latest`. All tests run on all three; platform-specific code lives
  behind `cfg(windows)`/`cfg(unix)` modules with tests on each side.
- Integration tests cover PTY spawn/resize/kill, path handling (UNC, spaces, unicode, long paths)
  and CRLF round-trips on Windows
- Retrieval quality eval: a small fixture brain + queries with expected notes; track recall@5 in
  CI
- Brain round-trip tests: note → Markdown → parse → identical; index rebuild determinism; long
  note paths, CRLF Markdown and non-ASCII filenames on Windows
- No `unwrap()` in non-test code; graceful terminal restore on panic
- Secrets (API tokens) never logged or stored in the brain

# Delivery plan (build incrementally, each milestone runnable on Windows, macOS and Linux)
1. **M0 skeleton**: workspace, event loop, tiling layout, command palette, config, logging,
   panic-safe terminal restore, `platform` crate, a **3-OS CI matrix green from day one**
2. **M1 files and editor**: file tree, fuzzy open, rope editor (CRLF/LF preserving),
   tree-sitter highlighting, file watcher
3. **M2 git**: status/stage/commit, branches, log, diff viewer (unified + side-by-side), hunk
   staging, worktrees
4. **M3 terminals**: PTY panes (ConPTY on Windows) with full VT emulation, shell profiles
   (pwsh/cmd/Git Bash/WSL/`$SHELL`), scrollback, copy mode, process-tree cleanup
5. **M4 agents**: Claude Code adapter (PTY + stream-json), Copilot adapter, agent pane, prompt
   composer
6. **M5 sessions**: persistence, restore, session switcher, transcript storage
7. **M6 workflows**: DAG engine, worktree isolation, review gates, built-in workflows, dashboard
8. **M7 second brain**:
   a. Note model, Markdown store, tantivy search, brain pane + inbox
   b. Embeddings + hybrid retrieval + context packs injected into Claude Code/Copilot
   c. MCP server, post-session distillation, staleness/duplicate detection, workflow steps
9. **M8 polish**: LSP, themes, keymap customization, packaging (MSI/winget/Scoop/Homebrew),
   performance tuning against the budgets

# How to work
- Start by producing `ARCHITECTURE.md` (crate map, data flow, key traits, threading model,
  platform abstraction, brain data model) and a `ROADMAP.md`, then implement M0. Stop after each
  milestone with a summary, a demo command to run, and any open decisions.
- Never merge a feature that works on only one OS. If a capability is truly unavailable on a
  platform, degrade gracefully and document it in `PLATFORM_NOTES.md`.
- Prefer simple, measurable designs; benchmark before optimizing.
- Ask before adding heavy dependencies or deviating from the stack above.

---

## Tips for using this prompt
- Give it one milestone at a time. Saying "implement M0" and then "M1" works much better than
  asking for everything at once.
- The agentic workflow (§9) and the second brain (§10) are the differentiators. Worktree-per-agent
  isolation makes parallel agents safe; the brain makes them improve over time.
- Rely on Claude Code's `--output-format stream-json` headless mode for structured events. It
  gives far richer data than scraping PTY output. Copilot CLI may only offer PTY output, so plan
  for that.
- Keep the 3-OS CI matrix from M0. Retrofitting Windows support later means rewriting the PTY
  and process layers.
- Keep Markdown as the brain's source of truth and gate agent-written notes through the inbox.
  Without that gate, the brain fills up with noise and retrieval quality drops.
