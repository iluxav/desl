<p align="center"><img src="crates/desl/assets/desl.svg" width="128" alt="desl"></p>

# desl

[![ci](https://github.com/iluxav/desl/actions/workflows/ci.yml/badge.svg)](https://github.com/iluxav/desl/actions/workflows/ci.yml)
[![release](https://img.shields.io/github/v/release/iluxav/desl?label=release)](https://github.com/iluxav/desl/releases/latest)
[![licence](https://img.shields.io/badge/licence-MIT-blue.svg)](LICENSE)

**One terminal workspace for your coding agents.** Say *diesel*.

Claude Code, Codex and GitHub Copilot CLI run side by side, each in its own interface, in
sessions that outlive your terminal. One key hands a conversation from one agent to the other, forks it to try
something else, or splits the screen to watch two threads at once.

<p align="center">
  <img src="docs/desl.svg" alt="desl: a sidebar of projects and threads beside Claude Code running in its own interface" width="100%">
</p>

## Why desl

- **Your agents, unchanged.** Every thread is the agent's own interface in a terminal desl
  owns: its streaming, tool calls, approval dialogs, `/` commands, skills and MCP servers work
  exactly as they do without desl. desl adds a sidebar, a header, one key line and one prefix
  key. The rest of the keyboard is the agent's.
- **Nothing stops when you leave.** A daemon owns the agents. Close the terminal, lose the
  SSH connection, come back from another machine: `desl` reattaches to the same screen, with
  every agent where it was.
- **Switch agents mid-conversation.** `ctrl+space s` copies the conversation so far into a new
  session of another agent and swaps the screen in one frame. Codex continues where Claude
  left off, knowing everything that was said. `ctrl+space f` forks instead, so both keep going.
- **See everything at a glance.** The sidebar lists every project with its branch and how much
  is uncommitted, and every thread with its status: a pulsing logo while the agent works, a
  yellow one and a bell when it needs you, a faded one when it is idle. Subagents hang under
  their thread.
- **Your files, one key away.** With [yazi](https://yazi-rs.github.io) installed, `ctrl+space c`
  opens it in a thread of its own, in the directory you are working in: the file list beside a
  syntax-highlighted preview, next to your agents or split beside one.
- **A task list beside your agents.** `ctrl+space c` → `tasks` opens the project's list:
  `.tasks.md` at its root, plain Markdown, with each task's type, status and priority in
  colour, filtered by status in tabs. `n` adds a task, `enter` opens one to read its description,
  and watch your agents mark theirs in progress and done as they work.
- **Your agents can drive it too.** `desl skill install` teaches Claude Code, Codex and Copilot to open
  threads, hand work to the other agent for a second opinion, and wait on threads working in
  parallel, each in its own git worktree.

desl is not a new coding agent, a model router or an IDE. It runs the agents you already have,
under your own logins and subscriptions, on your own machine, and never calls a model itself.

## Install

You need at least one of `claude`, `codex` and `copilot` on your PATH, logged in the way you
already use it. desl finds the ones you have and offers only those.

```sh
curl -fsSL https://raw.githubusercontent.com/iluxav/desl/main/install.sh | sh
```

The script picks the release build for your system (Linux or macOS, x86_64 or arm64), checks
its SHA-256 and installs `desl` into `~/.local/bin`. It never needs sudo.
`DESL_INSTALL_DIR=/some/dir` puts it elsewhere; `DESL_VERSION=v0.2.1` pins a release.

From source, with a recent stable Rust:

```sh
git clone https://github.com/iluxav/desl && cd desl
make install        # release build into ~/.local/bin
```

Installing over a running desl ends nothing: the daemon starts again from the new build and
keeps every agent and shell running, and an open desl reconnects by itself.

## The first five minutes

1. Inside a repository, run `desl`. The daemon starts, the repository becomes a project, and
   the agent opens in its own interface beside the sidebar.
2. Work as you always do. Everything you type goes to the agent.
3. `ctrl+space c` opens a second thread: any agent you have installed, or a shell. `alt+j`
   and `alt+k` move between threads.
4. `ctrl+space s` hands the conversation to another agent. Ask it what it thinks.
5. `ctrl+space d` detaches. The agents keep working. `desl` brings you back.

`ctrl+space ?` lists every key, filters as you type, and runs the one you pick.

## Keys

desl owns one key, the prefix `ctrl+space`. Every other key goes to the agent.

| After `ctrl+space` | |
| --- | --- |
| `s` | Switch this thread to another agent, on the whole conversation. With more than two installed, a list asks which |
| `f` | Fork this conversation into a new thread, on any agent |
| `r` | Restart this agent on the same conversation, with the binary and settings installed now |
| `[` | History: the thread's whole conversation from its first prompt, also what the agent no longer shows after a restart. `/` finds, `{` `}` step by prompt, a drag copies |
| `i` | Info: agent, session ids, model, directory |
| `c` | New thread: Claude, Codex or Copilot, whichever are installed, a shell, [yazi](https://yazi-rs.github.io) when it is installed, or the project's task list. `w` in the menu gives an agent a git worktree of its own |
| `o` | Open a directory: type to find it among your projects, recent directories and repositories, or type a new name to make it beside your projects; a shell opens there |
| `w` | Move into the sidebar: `j`/`k` show each thread as you move, `enter` or `esc` return. On a project's row, `shift+↑` and `shift+↓` reorder the projects |
| `n` `p` `1`…`9` `l` | Next, previous, by number, the one shown before |
| `,` `x` | Rename this thread, close it |
| `%` `"` `z` | Split: another thread beside or under this one; zoom back to one pane |
| `b` `d` `?` | Hide the sidebar, detach, the key list |
| `t` | Tasks: the project's task list in a pane on the right, as on desl web. `enter` starts a task, `w` picks the agent and the place, `m` merges, `d` shows the diff, `g` goes to its thread, `e` edits; `esc` back, `prefix t` again hides it. It opens by itself on a wide terminal |
| `v` | View the workspace in the browser: starts `desl web` when it is not running, and opens it |

Without the prefix: `alt+j` / `alt+k` move between threads, `alt+h` / `alt+l` between panes
while two are open, and a click opens a thread or focuses a pane. In a shell pane and in the
history view a drag selects text inside the pane and copies it when you let go; a double click
takes a word and a triple click a line. The agents select and copy by themselves, as they do outside desl.

The prefix is a setting; `ctrl+a` or any `ctrl+<letter>` works. Press it twice to send it to
the agent.

## In a browser

desl web shows the workspace in a browser, beside the terminal or instead of it. `desl` starts it in the
background as it attaches, and `ctrl+space v` opens your browser on it. From a shell,
`desl web --open` does the same, `desl web` prints the address, and `desl web --stop` ends it.

`desl app` opens the same page in a window of its own, with no tabs and no address bar. It uses
Google Chrome, Chromium, Brave, Edge or Vivaldi, whichever is installed. `desl app --install`
puts desl in your applications menu.

```sh
desl web
# desl web: http://127.0.0.1:7428/#t=<key>
```

The page lists every project's agent threads with the same marks and words as the sidebar,
and shows the whole conversation of the thread you pick, with a search. **Screen**
beside it draws the agent's own interface, as the terminal does, with your keys going to it:
that is where you prompt the agent. Shells and file managers are there too, and the page
opens, switches, forks, restarts, renames and closes threads, with the same prefix keys as the
terminal (`ctrl+space ?` lists them), so you can work in the browser alone. `⋯` on a thread's
line opens its menu, and dragging a project's line moves it. Its right column holds the project's task list, live:
**Fix now** or **Work on it** puts an agent on a task in a worktree of its own, and **Merge**
brings its branch in when the agent marks it ready. Agents add and update tasks with tools
desl gives them, and park ideas you defer.

The header icons collapse either sidebar and reopen it at its previous width (`ctrl+space b`
also toggles projects). Beside **Tasks**, **Prompts** keeps reusable text for each project:
press **+**, write it and **Save prompt**. Each item has a copy button and **⋯** for Edit or
Delete. Prompts stay in this browser on this address after reload and always follow the
project of the thread selected in the left sidebar.

A project's **⋯** menu offers **Hide** and **Remove**. The eye toggle beside **Open a directory**
shows hidden projects, whose menu offers **Show**. Remove affects the whole workspace and
closes idle programs; stop or finish active turns first. Files and conversations stay stored,
and reopening the directory restores the project. `desl project rm <project>` does the same.

In **Screen**, `ctrl+v` (`cmd+v` on macOS) pastes text or a screenshot from the clipboard;
`ctrl+shift+v` pastes plain text. A copied saved prompt pastes as text into the agent's input.

It is where your agents put **forms** in front of you. When a choice needs its trade-offs, a
plan should be approved step by step or a look tuned, the agent calls desl's `show_form` tool
and ends its turn, and the form appears as a card in its conversation: options, a checklist to
untick and reorder, fields and sliders, a live preview, a table to edit, pictures to pick from,
or a section of a Markdown file to edit in place. Press Send and your answer is the agent's
next prompt; an edited file is saved first. When no desl web page is open, a form an agent
pushes opens your browser on it. The right column lists every open form, and
`ctrl+space v` on a waiting thread goes straight to it. desl gives the tool to Claude Code,
Codex and Copilot when it starts them; nothing to configure.

desl web listens on 127.0.0.1 only, and the key
after `#t=` is new each time it starts. It runs on when desl closes, and after an install it
starts again from the new binary on the same address; the agents keep working either way.

## From a script

Every command takes `--json`, and every thread has a short id such as `t-7f3a`.

```sh
desl status                                # the sidebar as text
desl new --agent codex -m "Fix the flaky test"
desl new --agent claude --worktree -m "Write property tests for src/parser.rs"
desl send t-7f3a "And update the docs"     # type a prompt into the thread's agent, print the reply
desl wait t-7f3a                           # block until the thread needs you or is done
desl thread show t-7f3a                    # what it said and did
desl switch t-7f3a codex                   # continue on another agent: claude, codex or copilot
desl agents                                # the agents desl found on this machine
desl fork t-7f3a claude --at 12 --worktree # a copy from message 12, on its own branch
desl model t-7f3a haiku --effort low       # pick the model and effort for its next prompt
desl interrupt t-7f3a                      # as esc in the agent's own screen
desl restart t-7f3a                        # reload the agent after an update or a new MCP server
desl task add "Fix the flaky login test" --type bug --priority high
desl task set 12 --status done --note "Fixed in a1b2c3d"
desl task list                             # the open tasks of this project
desl form list                             # forms the agents put in front of you
desl form answer f-4b1e '{"next": "M5"}'   # answer one; its agent gets it as its next prompt
desl doctor                                # agents, logins, the daemon, the store
desl daemon restart                        # the daemon starts again from the build installed now; agents keep running
desl daemon stop                           # ends the agents; every thread is kept
```

### Agents drive desl

```sh
desl skill install
```

installs the desl skill into every agent's skill folder. Inside desl, each agent's shell has
`DESL_THREAD` set to its own thread, and the skill teaches it to look around with
`desl status --json`, fork its conversation to another agent and ask it a question with
`desl send`, run independent work in parallel threads and `desl wait` on each, and keep the
project's task list with `desl task`: a task in progress when it starts, done with a note when
it is finished, an issue when it is stuck, and new tasks for what it finds on the way. Only the
thread's own agent is kept from switching, restarting or closing itself.

## Settings

All optional. `~/.config/desl/config.toml`, and `<repo>/.desl/config.toml` over it;
`desl config show` prints what is in effect and where each value comes from.

```toml
[general]
prefix = "ctrl+space"      # or ctrl+a … ctrl+z
default_agent = "claude"   # the first agent that is ready, by default

[permissions]
default_mode = "edits"     # ask, edits or yolo

[worktrees]
dir = ".worktrees"
branch_prefix = "desl/"

[web]
open_on_form = true        # open the browser on a form when no desl web page is open
```

`NO_COLOR` is honoured; the colours come from your terminal's own palette. `DESL_ICONS=nerd`
or `text` picks the agent marks when desl guesses your font wrong.

## How it works

`desl` is one binary with two roles. A **daemon** owns the agents, each in a terminal of its
own, keeps a screen model per agent and a SQLite record of every thread, and listens on a
Unix socket in your runtime directory. The **screen** is a client that draws each agent
through its own terminal emulator and can be closed or reattached at any time without losing
a word. The agents' own session files are read as they grow, which is how desl knows a
thread's status and title, and a switch writes the conversation into a new session file of
the other agent before starting it.

- [SPEC.md](SPEC.md) is the product specification: the vocabulary, the keys, and the rules
  every change is tested against.
- [docs/protocol.md](docs/protocol.md) is the daemon protocol, for anyone writing a client.
- [docs/adapters.md](docs/adapters.md) is what is known about each agent's files and flags.
- [docs/CHANGELOG.md](docs/CHANGELOG.md) is every release.

desl keeps its store in `$XDG_DATA_HOME/desl`, its log in `$XDG_STATE_HOME/desl` and its
socket in `$XDG_RUNTIME_DIR`. `DESL_HOME` moves all three into one directory.

## Status

desl is young and in daily use by its author. Claude Code, Codex and GitHub Copilot CLI are
the supported agents, with a shell and a file manager (yazi) as the other kinds of thread;
Linux and macOS are the supported systems. Copilot is the newest: its subagents are not shown
in the sidebar yet. Coming
next: worktree tooling (`desl diff`, `desl pr`), threads for agents without an adapter, and
built-in themes. Issues and ideas are welcome.

## Developing

```sh
make check          # clippy with warnings denied, formatting, every test
make build          # release build only
```

Read [AGENTS.md](AGENTS.md) and [SPEC.md](SPEC.md) first; they apply to every change.

## Licence

[MIT](LICENSE).
