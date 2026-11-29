//! The non-interactive CLI (SPEC.md "Commands, keybindings and CLI"): the same client without
//! the screen. Every command takes `--json` and exits non-zero on failure.

use crate::conn::Conn;
use anyhow::{Context, Result, bail};
use desl_ir::{Decision, Event, EventKind, PermissionMode, Status, Thread, tool_target, tool_verb};
use desl_proto::paths::Paths;
use desl_proto::{Change, Command, Reply, ServerFrame, StreamDelta, Workspace};
use serde_json::{Value, json};
use std::io::Write;

pub struct Out {
    pub json: bool,
}

impl Out {
    pub(crate) fn value(&self, v: &Value) {
        println!("{v}");
    }
}

/// What `desl send` says when the agent put a form in front of the user, with the prefix as set.
fn form_waiting(agent: &str, form: &str, title: &str, prefix: &str) -> String {
    format!(
        "{agent} put a form in front of you: {form} \"{title}\". Answer it in the browser ({prefix} v in desl, or `desl web --open`), or with `desl form answer {form} '<json>'`."
    )
}

/// `desl web --open --thread <id>`: the browser on that thread, at its open form, with desl web
/// started in the background when none runs. The daemon runs it when an agent pushes a form and
/// no page is open.
pub fn web_open_on(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let url = crate::web::url_for(&crate::web::ensure(paths)?, thread);
    match crate::web::open(&url) {
        Ok(()) => done(out, json!({ "url": url, "opened": true }), format!("Opened desl web on {thread}.")),
        Err(why) => done(out, json!({ "url": url, "opened": false }), format!("{why} Open it yourself: {url}")),
    }
    Ok(())
}

/// `desl app` (web-spec.md "A window of its own"): desl web in a window of its own, started in
/// the background when none runs. `--install` puts desl in the applications menu instead.
pub fn app(paths: &Paths, out: &Out, install: bool) -> Result<()> {
    if install {
        if cfg!(target_os = "macos") {
            bail!("desl writes a launcher entry on Linux only. On macOS, run `desl app` from a terminal");
        }
        let data = crate::web::data_home()
            .context("desl found no home folder to put its launcher entry in. Set HOME, then run `desl app --install` again")?;
        let entry = crate::web::install_launcher(&data, &own_binary()?)?;
        let missing = if crate::web::app_browser().is_none() {
            " It needs Google Chrome, Chromium, Brave, Edge or Vivaldi, and none is installed yet."
        } else {
            ""
        };
        done(
            out,
            json!({ "entry": entry, "browser": crate::web::app_browser().map(|(n, _)| n) }),
            format!("desl is in your applications menu ({}).{missing} Delete that file to take it out again.", entry.display()),
        );
        return Ok(());
    }
    let url = crate::web::ensure(paths)?;
    match crate::web::open_app(&url) {
        Ok(browser) => done(
            out,
            json!({ "url": url, "opened": true, "browser": browser }),
            format!("desl is open in a window of its own ({browser}). It runs on when the window closes; `desl web --stop` ends it."),
        ),
        Err(why) => bail!("{why}"),
    }
    Ok(())
}

/// `desl web` (web-spec.md): starts the daemon when it is not running, prints the address to
/// open, key included, and serves the page until ctrl+c. The agents keep working without it.
/// One serves each workspace: when one already does, this says where, and `--stop` ends it.
pub fn web(paths: &Paths, out: &Out, port: Option<u16>, open: bool, stop: bool) -> Result<()> {
    if stop {
        let stopped = crate::web::stop(paths)?;
        let sentence = if stopped { "Stopped desl web. The agents keep working." } else { "desl web is not running." };
        done(out, json!({ "stopped": stopped }), sentence.to_string());
        return Ok(());
    }
    let opened = |url: &str| {
        if open && let Err(why) = crate::web::open(url) {
            eprintln!("{why} Open the address above yourself.");
        }
    };
    // Started again from a new binary by the desl web before it, in this same process: its
    // key comes along, and nothing is printed or opened a second time.
    let handed = std::env::var(WEB_KEY_VAR).ok().filter(|k| !k.is_empty());
    let again = handed.is_some();
    if !again && let Some(url) = crate::web::running(paths).filter(|_| port.is_none()) {
        done(out, json!({ "url": url, "running": true }), format!("desl web is already running: {url}"));
        opened(&url);
        return Ok(());
    }
    drop(connect(paths, true)?);
    let exe = own_binary().ok();
    // What a page used without the TUI needs from desl itself (docs/design/2026-11-24-web-alone.md).
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let host = desl_web::Host {
        prefix: desl_proto::config::load(&paths.config, None).prefix.label(),
        shell: crate::native::shell_name(),
        dirs: Box::new(move |known| {
            crate::finder::every(known)
                .into_iter()
                .map(|(p, k)| (p.to_string_lossy().into_owned(), crate::finder::tilde(&p, home.as_deref()), k.note().to_string()))
                .collect()
        }),
    };
    let ended = desl_web::run(&paths.socket, port, handed, exe.clone(), host, |url| {
        if let Err(e) = crate::web::record(paths, url) {
            eprintln!("desl web could not note where it runs ({e}); `desl web --stop` and the TUI will not find it.");
        }
        if again {
            return;
        }
        // Started in the background, nobody may read this any more: never fail over it.
        let mut stdout = std::io::stdout();
        let _ = if out.json {
            writeln!(stdout, "{}", json!({ "url": url }))
        } else {
            writeln!(stdout, "desl web: {url}\nOpen it in a browser on this machine. ctrl+c stops desl web; the agents keep working.")
        };
        let _ = stdout.flush();
        opened(url);
    });
    match ended {
        Ok(desl_web::Ended::Replaced { port, key }) => {
            // The same process goes on as the new binary: its note, its port and its key stay.
            use std::os::unix::process::CommandExt;
            let exe = exe.context("desl web lost track of its own binary, so it cannot start again from the new one")?;
            let err = std::process::Command::new(&exe).args(["web", "--port", &port.to_string()]).env(WEB_KEY_VAR, key).exec();
            crate::web::forget(paths);
            bail!("desl web could not start again from {} ({err}). Run `desl web` for a new address.", exe.display())
        }
        Ok(desl_web::Ended::Stopped) => {
            crate::web::forget(paths);
            Ok(())
        }
        Err(e) => {
            crate::web::forget(paths);
            Err(e)
        }
    }
}

/// The key a desl web hands the next one when it starts again from a new binary.
const WEB_KEY_VAR: &str = "DESL_WEB_KEY";

/// Connects to the daemon. With `start`, a daemon that is not running is started: every thread
/// is in the store, so any command can be answered from a cold start.
static OWN_BINARY: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();

/// Called first thing: once an install has replaced the file, the system no longer says where
/// this binary was.
pub fn remember_own_binary() {
    OWN_BINARY.get_or_init(|| std::env::current_exe().ok());
}

/// The desl binary this process was started from; after an install, the new one.
pub fn own_binary() -> Result<std::path::PathBuf> {
    match OWN_BINARY.get_or_init(|| std::env::current_exe().ok()) {
        Some(p) => Ok(p.clone()),
        None => bail!("desl could not find its own binary. Run it by its full path."),
    }
}

/// A connection to the daemon that took over from the one that just closed this command's
/// connection. None when no daemon answers: it was stopped.
fn again(paths: &Paths) -> Option<Conn> {
    // The daemon that left closes its connections a moment before it is gone.
    std::thread::sleep(std::time::Duration::from_millis(200));
    Conn::open(paths, false, "cli").ok().flatten()
}

fn connect(paths: &Paths, start: bool) -> Result<Conn> {
    match Conn::open(paths, start, "cli")? {
        Some(c) => Ok(c),
        None => bail!("The desl daemon is not running. `desl` or `desl daemon start` starts it."),
    }
}

pub fn workspace(conn: &mut Conn) -> Result<Workspace> {
    match conn.call(Command::Workspace)? {
        Reply::Workspace(ws) => Ok(*ws),
        other => bail!("The desl daemon answered with {other:?}. Run `desl daemon restart`."),
    }
}

/// A thread by its id, or by its name when exactly one thread has it.
fn resolve(conn: &mut Conn, given: &str) -> Result<Thread> {
    let ws = workspace(conn)?;
    if let Some(t) = ws.threads.iter().find(|t| t.id == given) {
        return Ok(t.clone());
    }
    let named: Vec<&Thread> = ws.threads.iter().filter(|t| t.name == given).collect();
    match named.as_slice() {
        [one] => Ok((*one).clone()),
        [] => bail!("There is no thread {given}. `desl status` lists the threads."),
        many => bail!(
            "{} threads are named {given}: {}. Use the id.",
            many.len(),
            many.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// What a command would do to the thread it runs in, when that is the thread it names. An agent
/// driving desl from its own terminal (SPEC.md "Agents drive desl") can wait on, prompt, switch
/// or remove any other thread; on its own, each of those would hang it or end it mid-turn.
#[derive(Clone, Copy)]
enum OwnThread {
    Send,
    Wait,
    Switch,
    Remove,
    Interrupt,
    Exit,
    Restart,
}

fn not_own(paths: &Paths, t: &Thread, what: OwnThread) -> Result<()> {
    if desl_proto::paths::own_thread().as_deref() != Some(t.id.as_str()) {
        return Ok(());
    }
    let id = &t.id;
    match what {
        OwnThread::Send => bail!(
            "{id} is the thread this command runs in, so `desl send` would wait on its own turn. Send to another thread, or `desl fork {id}` and send to the copy."
        ),
        OwnThread::Wait => bail!(
            "{id} is the thread this command runs in, so `desl wait` would wait on its own turn. Wait on a thread opened with `desl new` or `desl fork`."
        ),
        OwnThread::Switch => bail!(
            "{id} is the thread this command runs in, and a switch would close its agent mid-turn. The user switches it with {} s, or `desl fork {id} <agent>` hands a copy to the other agent.",
            prefix(paths)
        ),
        OwnThread::Restart => bail!(
            "{id} is the thread this command runs in, and `desl restart` would end what runs here mid-turn. The user restarts it with {} r.",
            prefix(paths)
        ),
        OwnThread::Interrupt => bail!(
            "{id} is the thread this command runs in, so `desl interrupt` would stop its own turn. Interrupt a thread opened with `desl new` or `desl fork`."
        ),
        OwnThread::Exit => bail!(
            "{id} is the thread this command runs in, and `desl exit` would end what runs here. Exit a thread opened with `desl new` or `desl fork`."
        ),
        OwnThread::Remove => {
            bail!("{id} is the thread this command runs in, and removing it would end what runs here. Remove it from another terminal.")
        }
    }
}

/// The prefix key as the user's settings name it, for sentences that say which key to press.
fn prefix(paths: &Paths) -> String {
    let cwd = std::env::current_dir().unwrap_or_default();
    desl_proto::config::load(&paths.config, desl_proto::config::find_project(&cwd).as_deref()).prefix.label()
}

fn thread_line(t: &Thread) -> String {
    let name = if t.name.is_empty() { "new" } else { &t.name };
    format!("{} {:<9} {:<12} {:<8} {}", t.shown().glyph(), t.id, name, t.shown().word(), t.active_agent)
}

pub fn status(paths: &Paths, out: &Out) -> Result<()> {
    let Some(mut conn) = Conn::open(paths, false, "cli")? else {
        if out.json {
            out.value(&json!({ "running": false, "projects": [], "threads": [] }));
        } else {
            println!("The desl daemon is not running. `desl` starts it.");
        }
        return Ok(());
    };
    let ws = workspace(&mut conn)?;
    if out.json {
        out.value(&json!({ "running": true, "projects": ws.projects, "threads": ws.threads }));
        return Ok(());
    }
    if ws.threads.is_empty() {
        println!("No threads yet. Run `desl` inside a repository to open one.");
        return Ok(());
    }
    for p in &ws.projects {
        let threads: Vec<&Thread> = ws.threads.iter().filter(|t| t.project_id == p.id).collect();
        if threads.is_empty() {
            continue;
        }
        // As the sidebar's row: `desl ⎇ main ±4`.
        let mut line = p.id.clone();
        if let Some(b) = &p.git.branch {
            line.push_str(&format!(" ⎇ {b}"));
            if p.git.dirty > 0 {
                line.push_str(&format!(" ±{}", p.git.dirty));
            }
        }
        println!("{line}");
        for t in threads {
            println!("  {}", thread_line(t));
        }
    }
    let waiting: Vec<&str> = ws.threads.iter().filter(|t| t.status == Status::Waiting).map(|t| t.id.as_str()).collect();
    if !waiting.is_empty() {
        println!("waiting: {}", waiting.join(" "));
    }
    Ok(())
}

pub fn thread_list(paths: &Paths, out: &Out) -> Result<()> {
    let ws = workspace(&mut connect(paths, true)?)?;
    if out.json {
        out.value(&json!(ws.threads));
    } else {
        for t in &ws.threads {
            println!("{}  {}", thread_line(t), t.project_id);
        }
    }
    Ok(())
}

/// One event as a line of plain text.
fn event_line(e: &Event) -> Option<String> {
    Some(match &e.kind {
        EventKind::UserMessage { text, .. } => format!("› {text}"),
        EventKind::AssistantMessage { text, .. } => text.clone(),
        EventKind::ToolCall { name, args, .. } => format!("▸ {} {}", tool_verb(name), tool_target(name, args)).trim_end().to_string(),
        EventKind::AgentSwitch { to, .. } => format!("── switched to {to} ──"),
        EventKind::Fork { parent_id, .. } => format!("── forked from {parent_id} ──"),
        EventKind::Brief { token_estimate, delta, .. } => {
            format!("▸ {}brief sent to {} ~{token_estimate} tokens", if *delta { "delta " } else { "" }, e.agent)
        }
        EventKind::ApprovalRequest { summary, .. } => format!("? {summary}"),
        EventKind::ApprovalResponse { decision, by, .. } => format!("  {decision:?} by {by}").to_lowercase(),
        EventKind::Error { message, .. } => format!("✕ {message}"),
        EventKind::Interrupt => "interrupted".to_string(),
        EventKind::Form { form_id, title, .. } => format!("▣ form {form_id}: {title}"),
        EventKind::Highlight { question, answer } => format!("◆ {question} {answer}"),
        EventKind::FormAnswer { form_id, by, .. } => match by.as_str() {
            "user" => format!("  {form_id} answered"),
            other => format!("  {form_id} {other}"),
        },
        EventKind::ToolResult { .. } | EventKind::FileChange { .. } | EventKind::Usage { .. } => return None,
    })
}

pub fn thread_show(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    let Reply::Events { events } = conn.call(Command::Events { thread_id: t.id.clone() })? else {
        bail!("The desl daemon did not return the events.")
    };
    if out.json {
        out.value(&json!({ "thread": t, "events": events }));
        return Ok(());
    }
    println!("{} · {} · {} · {}", t.id, t.active_agent, t.shown().word(), t.project_id);
    for b in t.bindings.values() {
        println!(
            "  {}: model {} · session {} · seen {} of {} events",
            b.agent,
            b.model.as_deref().unwrap_or("unknown"),
            b.session_id.as_deref().unwrap_or("not started"),
            b.seen_up_to,
            t.head
        );
    }
    for e in &events {
        if let Some(line) = event_line(e) {
            println!("\n{line}");
        }
    }
    Ok(())
}

// ---- forms (docs/design/2026-11-21-web-forms.md) --------------------------------------------

/// `desl form new`: a form for the user from this thread's agent, its JSON on stdin. The CLI's
/// way to what agents do with desl's MCP tool.
pub fn form_new(paths: &Paths, out: &Out) -> Result<()> {
    let Some(thread) = desl_proto::paths::own_thread() else {
        bail!(
            "`desl form new` puts a form in front of the user for the agent in this thread, and this terminal is in none (DESL_THREAD is not set)."
        )
    };
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).context("reading the form from stdin")?;
    let form: Value = serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("The form on stdin is not JSON ({e})."))?;
    let mut conn = connect(paths, true)?;
    match conn.call(Command::FormNew { thread_id: thread, form })? {
        Reply::FormShown { form_id } => done(out, json!({ "form_id": form_id }), desl_proto::form::shown(&form_id)),
        other => bail!("The desl daemon answered with {other:?}."),
    }
    Ok(())
}

/// `desl form list`: every open form, oldest first.
pub fn form_list(paths: &Paths, out: &Out) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let ws = workspace(&mut conn)?;
    let mut open: Vec<(&Thread, &desl_ir::OpenForm)> = ws.threads.iter().flat_map(|t| t.open_forms.iter().map(move |f| (t, f))).collect();
    open.sort_by_key(|(_, f)| f.at);
    if out.json {
        let rows: Vec<Value> =
            open.iter().map(|(t, f)| json!({ "form_id": f.id, "thread_id": t.id, "title": f.title, "at": f.at })).collect();
        out.value(&json!(rows));
        return Ok(());
    }
    if open.is_empty() {
        println!("No form is open.");
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    for (t, f) in open {
        println!("{}  {}  {:<5}  {}", f.id, t.id, desl_proto::view::age(now, f.at), f.title);
    }
    Ok(())
}

/// `desl form show`: the form, with its draft and its answer, as JSON.
pub fn form_show(paths: &Paths, out: &Out, form: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let Reply::Form { form_id, thread_id, form, draft, answer, closed_by } = conn.call(Command::FormGet { form_id: form.to_string() })?
    else {
        bail!("The desl daemon did not return the form.")
    };
    let v = json!({ "form_id": form_id, "thread_id": thread_id, "form": form, "draft": draft, "answer": answer, "closed_by": closed_by });
    if out.json {
        out.value(&v);
    } else {
        println!("{}", serde_json::to_string_pretty(&v)?);
    }
    Ok(())
}

pub fn form_answer(paths: &Paths, out: &Out, form: &str, answer: &str) -> Result<()> {
    let answer: Value =
        serde_json::from_str(answer).map_err(|e| anyhow::anyhow!("The answer is not JSON ({e}). Give an object keyed by widget id."))?;
    let mut conn = connect(paths, true)?;
    conn.call(Command::FormAnswer { form_id: form.to_string(), answer })?;
    done(out, json!({ "form_id": form, "answered": true }), format!("Answered {form}; its agent gets the answer as its next prompt."));
    Ok(())
}

pub fn form_close(paths: &Paths, out: &Out, form: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    conn.call(Command::FormClose { form_id: form.to_string(), by: "dismissed".into() })?;
    done(out, json!({ "form_id": form, "dismissed": true }), format!("Dismissed {form}; its agent hears so before its next prompt."));
    Ok(())
}

/// The prompt `desl send` typed, as the agent's session recorded it: desl may have put a line
/// before it for each form the user dismissed since the agent's last prompt.
fn is_own_prompt(text: &str, prompt: &str) -> bool {
    desl_proto::form::strip_notes(text) == prompt
}

fn done(out: &Out, v: Value, text: String) {
    if out.json { out.value(&v) } else { println!("{text}") }
}

pub fn thread_rename(paths: &Paths, out: &Out, thread: &str, name: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    conn.call(Command::Rename { thread_id: t.id.clone(), name: name.to_string() })?;
    done(out, json!({ "thread_id": t.id }), format!("Renamed {}.", t.id));
    Ok(())
}

pub fn project_rm(paths: &Paths, out: &Out, project: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let ws = workspace(&mut conn)?;
    let path = std::fs::canonicalize(project).ok();
    let p = ws
        .projects
        .iter()
        .find(|p| p.id == project || p.path == project || path.as_ref().is_some_and(|path| path == std::path::Path::new(&p.path)))
        .ok_or_else(|| anyhow::anyhow!("There is no project {project}. `desl status` lists the projects."))?;
    if ws.threads.iter().any(|t| t.project_id == p.id && desl_proto::paths::own_thread().as_deref() == Some(t.id.as_str())) {
        bail!(
            "This command runs in project {}, so removing it would end its own thread. Run `desl project rm {}` from another terminal.",
            p.id,
            p.id
        );
    }
    conn.call(Command::RemoveProject { project_id: p.id.clone() })?;
    done(
        out,
        json!({ "project_id": p.id, "removed": true }),
        format!("Removed {} from the workspace. Open its directory again to restore its conversations; files are kept.", p.id),
    );
    Ok(())
}

pub fn thread_rm(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    not_own(paths, &t, OwnThread::Remove)?;
    let note = match conn.call(Command::RemoveThread { thread_id: t.id.clone() })? {
        Reply::Removed { note } => note,
        _ => None,
    };
    let line = match &note {
        Some(n) => format!("Removed {} and its history. {n}", t.id),
        None => format!("Removed {} and its history.", t.id),
    };
    done(out, json!({ "thread_id": t.id, "worktree": note }), line);
    Ok(())
}

pub fn new(paths: &Paths, out: &Out, project: Option<String>, agent: Option<String>, prompt: Option<String>, worktree: bool) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let cwd = match project {
        // A registered project by id, else a directory.
        Some(p) => workspace(&mut conn)?.projects.iter().find(|x| x.id == p).map(|x| x.path.clone()).unwrap_or(p),
        None => std::env::current_dir()?.to_string_lossy().to_string(),
    };
    let Reply::Created { thread_id } = conn.call(Command::NewThread { cwd, agent, prompt, beside: None, worktree })? else {
        bail!("The desl daemon did not create the thread.")
    };
    done(out, json!({ "thread_id": thread_id }), thread_id.clone());
    Ok(())
}

/// Sends a prompt and streams the reply to stdout until the thread stops working.
pub fn send(paths: &Paths, out: &Out, thread: &str, prompt: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    not_own(paths, &t, OwnThread::Send)?;
    conn.call(Command::Subscribe { cwd: None })?;
    conn.call(Command::View { thread_id: t.id.clone() })?;
    let Reply::Sent { queued } = conn.call(Command::Prompt { thread_id: t.id.clone(), text: prompt.to_string() })? else {
        bail!("The desl daemon did not take the prompt.")
    };
    if queued && !out.json {
        eprintln!("{} is busy; the prompt is queued and goes out when the current turn ends.", t.active_agent);
    }
    let mut stdout = std::io::stdout();
    // True while streamed text of the current block is on screen without its newline.
    let mut streaming = false;
    // The turn has begun unless the prompt was queued; then it begins when the prompt shows up in the log.
    let mut sent = !queued;
    loop {
        let Some(frame) = conn.read()? else {
            bail!("The desl daemon closed the connection. `desl thread show {}` has what was said.", t.id)
        };
        match frame {
            ServerFrame::Stream { thread_id, delta } if thread_id == t.id && !out.json => match delta {
                StreamDelta::Start => {}
                StreamDelta::Text { text } => {
                    print!("{text}");
                    let _ = stdout.flush();
                    streaming = true;
                }
            },
            ServerFrame::Event { change: Change::Appended { event } } if event.thread_id == t.id => {
                if matches!(&event.kind, EventKind::UserMessage { text, .. } if is_own_prompt(text, prompt)) {
                    sent = true;
                    continue;
                }
                if !sent {
                    continue;
                }
                if out.json {
                    out.value(&json!(event));
                    continue;
                }
                match &event.kind {
                    // The text was already streamed; the final message only ends the line.
                    EventKind::AssistantMessage { .. } if streaming => {
                        println!();
                        streaming = false;
                    }
                    _ => {
                        if let Some(line) = event_line(&event) {
                            println!("{line}");
                        }
                    }
                }
            }
            ServerFrame::Event { change: Change::Thread { thread } } if thread.id == t.id && sent => match thread.status {
                Status::Working => {}
                Status::Waiting => {
                    let what = thread.pending_approval.map(|p| p.summary);
                    if out.json {
                        out.value(&json!({ "status": "waiting", "approval": what }));
                    } else if let Some(what) = what {
                        eprintln!(
                            "{} is waiting for approval: {what}. `desl approve {}` or `desl deny {}` answers it.",
                            thread.active_agent, t.id, t.id
                        );
                    } else if let Some(f) = thread.open_forms.last() {
                        // It put a form in front of the user: that is answered on the page.
                        let cwd = std::env::current_dir().unwrap_or_default();
                        let prefix =
                            desl_proto::config::load(&paths.config, desl_proto::config::find_project(&cwd).as_deref()).prefix.label();
                        eprintln!("{}", form_waiting(&thread.active_agent, &f.id, &f.title, &prefix));
                    } else {
                        // The agent asks in its own interface: that is where it is answered.
                        eprintln!(
                            "{} is asking something before it goes on. Run `desl` and answer it in its own screen.",
                            thread.active_agent
                        );
                    }
                    return Ok(());
                }
                Status::Failed => bail!("{} failed. `desl thread show {}` has what it said.", thread.active_agent, t.id),
                // The turn ended, nothing queued is about to start, and no work it left running
                // in the background will start another.
                _ if thread.queued.is_empty() && thread.background == 0 => return Ok(()),
                _ => {}
            },
            ServerFrame::Event { change: Change::Bye } => bail!("The desl daemon was stopped."),
            // The daemon started again in place: the agent kept working, so follow it there.
            ServerFrame::Event { change: Change::Restarting } => {
                let Some(next) = again(paths) else { bail!("The desl daemon was stopped. `desl thread show {}` has what was said.", t.id) };
                conn = next;
                let Reply::Workspace(ws) = conn.call(Command::Subscribe { cwd: None })? else {
                    bail!("The desl daemon did not answer. `desl thread show {}` has what was said.", t.id)
                };
                conn.call(Command::View { thread_id: t.id.clone() })?;
                // The turn may have ended while nobody was listening.
                if sent && ws.threads.iter().find(|x| x.id == t.id).is_none_or(|x| !x.shown().busy() && x.queued.is_empty()) {
                    if streaming {
                        println!();
                    }
                    return Ok(());
                }
            }
            _ => {}
        }
    }
}

pub fn switch(paths: &Paths, out: &Out, thread: &str, agent: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    not_own(paths, &t, OwnThread::Switch)?;
    conn.call(Command::Switch { thread_id: t.id.clone(), agent: agent.to_string() })?;
    done(out, json!({ "thread_id": t.id, "agent": agent }), format!("{} is on {agent}. Its next prompt carries the brief.", t.id));
    Ok(())
}

pub fn fork(paths: &Paths, out: &Out, thread: &str, agent: Option<String>, at: Option<u64>, worktree: bool) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    let Reply::Created { thread_id } = conn.call(Command::Fork { thread_id: t.id, agent, at, worktree })? else {
        bail!("The desl daemon did not create the fork.")
    };
    done(out, json!({ "thread_id": thread_id }), thread_id.clone());
    Ok(())
}

/// `desl permissions <thread>` says what the thread's agent may do without asking;
/// `desl permissions <thread> <mode>` changes it.
pub fn permissions(paths: &Paths, out: &Out, thread: &str, mode: Option<String>) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    let Some(word) = mode else {
        let Reply::Agents { agents } = conn.call(Command::Agents { refresh: false })? else {
            bail!("The desl daemon did not list the agents.")
        };
        let now = t.permission_mode;
        let meaning = agents.iter().find(|a| a.id == t.active_agent).map_or_else(|| now.meaning().to_string(), |a| a.mode_meaning(now));
        let text = format!("{} · {} · {}: {meaning}", t.id, t.active_agent, now.word());
        done(out, json!({ "thread_id": t.id, "agent": t.active_agent, "mode": now, "meaning": meaning }), text);
        return Ok(());
    };
    let Some(mode) = PermissionMode::parse(&word.trim().to_lowercase()) else {
        bail!("There is no permission mode named {word}. Pick one of ask, edits or yolo.")
    };
    let Reply::ModeSet { mode, meaning } = conn.call(Command::SetMode { thread_id: t.id.clone(), mode })? else {
        bail!("The desl daemon did not set the permissions.")
    };
    let text = format!("{} is on {}: {meaning}.", t.id, mode.word());
    done(out, json!({ "thread_id": t.id, "agent": t.active_agent, "mode": mode, "meaning": meaning }), text);
    Ok(())
}

/// `desl model <thread>` lists the models of the thread's agent with the current one marked;
/// `desl model <thread> <name>` picks one, and `--effort <level>` picks how hard it thinks.
pub fn model(paths: &Paths, out: &Out, thread: &str, name: Option<String>, effort: Option<String>) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    // The list makes a name checkable; ask for it first so a typo is caught here.
    let Reply::Models { agent, models, current, effort: effort_now } = conn.call(Command::Models { thread_id: t.id.clone() })? else {
        bail!("The desl daemon did not list the models.")
    };
    if name.is_none() && effort.is_none() {
        if out.json {
            out.value(&json!({ "thread_id": t.id, "agent": agent, "current": current, "effort": effort_now, "models": models }));
            return Ok(());
        }
        let id_w = models.iter().map(|m| m.id.len()).max().unwrap_or(0);
        let name_w = models.iter().map(|m| m.name.chars().count()).max().unwrap_or(0);
        println!("{} · {agent}", t.id);
        for m in &models {
            let mark = if Some(&m.id) == current.as_ref() { "✓" } else { " " };
            println!("{mark} {:<id_w$}  {:<name_w$}  {}", m.id, m.name, m.description);
        }
        // The effort line is about the model in use: its levels, and which one applies.
        if let Some(m) = models.iter().find(|m| Some(&m.id) == current.as_ref()).filter(|m| !m.efforts.is_empty()) {
            let levels: Vec<&str> = m.efforts.iter().map(|e| e.id.as_str()).collect();
            let now = match (&effort_now, &m.default_effort) {
                (Some(level), _) => level.clone(),
                (None, Some(level)) => format!("{agent}'s own setting, now {level}"),
                (None, None) => format!("{agent}'s own setting"),
            };
            println!("effort: {now} (levels: {})", levels.join(", "));
        }
        return Ok(());
    }
    let mut set = None;
    if let Some(name) = name {
        set = Some(conn.call(Command::SetModel { thread_id: t.id.clone(), model: Some(name) })?);
    }
    if let Some(level) = effort {
        set = Some(conn.call(Command::SetEffort { thread_id: t.id.clone(), effort: Some(level) })?);
    }
    let Some(Reply::ModelSet { agent, model, effort }) = set else { bail!("The desl daemon did not set the model.") };
    let model = model.filter(|m| !m.default);
    let text = match (&model, &effort) {
        (Some(m), Some(e)) => format!("{agent} will use {} at {e} effort in {} from its next prompt.", m.name, t.id),
        (Some(m), None) => format!("{agent} will use {} in {} from its next prompt.", m.name, t.id),
        (None, Some(e)) => format!("{agent} will use its default model at {e} effort in {} from its next prompt.", t.id),
        (None, None) => format!("{agent} is on its default model and effort in {}.", t.id),
    };
    done(out, json!({ "thread_id": t.id, "agent": agent, "model": model, "effort": effort }), text);
    Ok(())
}

pub fn brief(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    let Reply::Brief(b) = conn.call(Command::Brief { thread_id: t.id, to: None })? else {
        bail!("The desl daemon did not return the brief.")
    };
    if out.json {
        out.value(&json!(b))
    } else {
        print!("{}", b.text)
    }
    Ok(())
}

pub fn wait(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    not_own(paths, &t, OwnThread::Wait)?;
    let mut tries = 0;
    let status = loop {
        match conn.call(Command::Wait { thread_id: t.id.clone() }) {
            Ok(Reply::Waited { status }) => break status,
            Ok(_) => bail!("The desl daemon did not answer the wait."),
            // The daemon started again in place and the agent kept working: wait on the new one.
            Err(e) if tries < 5 && e.downcast_ref::<crate::conn::Closed>().is_some() => match again(paths) {
                Some(next) => {
                    conn = next;
                    tries += 1;
                }
                None => return Err(e),
            },
            Err(e) => return Err(e),
        }
    };
    done(out, json!({ "thread_id": t.id, "status": status }), format!("{} is {}.", t.id, status.word()));
    if status == Status::Failed {
        std::process::exit(1);
    }
    Ok(())
}

/// `desl interrupt <thread>`: the thread's agent stops its turn, as when the user presses esc.
pub fn interrupt(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    not_own(paths, &t, OwnThread::Interrupt)?;
    conn.call(Command::Interrupt { thread_id: t.id.clone() })?;
    let text = format!("Interrupted {} in {}. `desl wait {}` returns once its turn has ended.", t.active_agent, t.id, t.id);
    done(out, json!({ "thread_id": t.id, "agent": t.active_agent }), text);
    Ok(())
}

/// `desl exit <thread>`: ends the thread's agent. The thread and its conversation stay.
pub fn exit(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    not_own(paths, &t, OwnThread::Exit)?;
    conn.call(Command::Exit { thread_id: t.id.clone() })?;
    let text = format!("Ended {} in {}. The thread stays; its next prompt resumes the conversation.", t.active_agent, t.id);
    done(out, json!({ "thread_id": t.id, "agent": t.active_agent }), text);
    Ok(())
}

pub fn restart(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    not_own(paths, &t, OwnThread::Restart)?;
    conn.call(Command::Restart { thread_id: t.id.clone() })?;
    let text = format!(
        "Restarting {} in {}: it comes back on the same conversation, with the binary and settings installed now.",
        t.active_agent, t.id
    );
    done(out, json!({ "thread_id": t.id, "agent": t.active_agent }), text);
    Ok(())
}

pub fn answer(paths: &Paths, out: &Out, thread: &str, decision: Decision) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    conn.call(Command::Answer { thread_id: t.id.clone(), call_id: None, decision })?;
    let word = if decision.allows() { "Allowed" } else { "Denied" };
    done(out, json!({ "thread_id": t.id, "decision": decision }), format!("{word}."));
    Ok(())
}

/// `desl log <thread>`: every approval, who answered it and when.
pub fn log(paths: &Paths, out: &Out, thread: &str) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let t = resolve(&mut conn, thread)?;
    let Reply::Events { events } = conn.call(Command::Events { thread_id: t.id.clone() })? else {
        bail!("The desl daemon did not return the events.")
    };
    let approvals: Vec<&Event> =
        events.iter().filter(|e| matches!(e.kind, EventKind::ApprovalRequest { .. } | EventKind::ApprovalResponse { .. })).collect();
    if out.json {
        out.value(&json!(approvals));
        return Ok(());
    }
    if approvals.is_empty() {
        println!("{} has asked for no approvals.", t.id);
    }
    for e in approvals {
        let at = chrono::DateTime::from_timestamp_millis(e.timestamp)
            .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();
        match &e.kind {
            EventKind::ApprovalRequest { summary, risk, .. } => println!("{at}  {} asked ({risk:?}): {summary}", e.agent),
            EventKind::ApprovalResponse { decision, by, .. } => println!("{at}  {by} answered {decision:?}"),
            _ => {}
        }
    }
    Ok(())
}

pub fn agents(paths: &Paths, out: &Out) -> Result<()> {
    let mut conn = connect(paths, true)?;
    let Reply::Agents { agents } = conn.call(Command::Agents { refresh: true })? else { bail!("The desl daemon did not list the agents.") };
    if out.json {
        out.value(&json!(agents));
        return Ok(());
    }
    for a in &agents {
        let d = &a.detection;
        let state = if !d.installed {
            format!("not installed. {}", d.install_hint)
        } else {
            let login = match d.logged_in {
                Some(true) => "logged in".to_string(),
                Some(false) => format!("not logged in. {}", d.login_hint),
                None => "login unknown".to_string(),
            };
            format!("{} · {login}", d.version.as_deref().unwrap_or("unknown version"))
        };
        println!("{:<7} {state}", a.id);
    }
    Ok(())
}

pub fn doctor(paths: &Paths, out: &Out) -> Result<()> {
    let mut checks: Vec<Value> = Vec::new();
    let mut failed = false;
    let mut add = |name: &str, ok: bool, detail: String| {
        failed |= !ok;
        checks.push(json!({ "name": name, "ok": ok, "detail": detail }));
    };
    add("paths", true, format!("store {} · socket {} · log {}", paths.db.display(), paths.socket.display(), paths.log.display()));
    match Conn::open(paths, true, "cli") {
        Ok(Some(mut conn)) => match conn.call(Command::Doctor) {
            Ok(Reply::Doctor { checks: theirs }) => {
                for c in theirs {
                    add(&c.name, c.ok, c.detail);
                }
            }
            Ok(_) => add("daemon", false, "answered the doctor with something else. Run `desl daemon restart`.".into()),
            Err(e) => add("daemon", false, format!("{e:#}")),
        },
        Ok(None) => add("daemon", false, "not running and could not be started.".into()),
        Err(e) => add("daemon", false, format!("{e:#}")),
    }
    add(
        "git",
        desl_ir::adapter::which("git").is_some(),
        if desl_ir::adapter::which("git").is_some() {
            "on PATH".into()
        } else {
            "not on PATH. Install git; desl reads branches and diffs with it.".into()
        },
    );
    if out.json {
        out.value(&json!({ "ok": !failed, "checks": checks }));
    } else {
        for c in &checks {
            let mark = if c["ok"] == true { "✓" } else { "✕" };
            println!("{mark} {:<7} {}", c["name"].as_str().unwrap_or(""), c["detail"].as_str().unwrap_or(""));
        }
    }
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

pub fn daemon_start(paths: &Paths, out: &Out) -> Result<()> {
    let running = Conn::open(paths, false, "cli")?.is_some();
    let conn = connect(paths, true)?;
    let text = if running {
        format!("The desl daemon is already running (pid {}).", conn.daemon_pid)
    } else {
        format!("Started the desl daemon (pid {}).", conn.daemon_pid)
    };
    done(out, json!({ "running": true, "pid": conn.daemon_pid, "started": !running }), text);
    Ok(())
}

/// Stops the daemon and waits until it has really ended: it ends its agents first (SIGTERM,
/// then up to five seconds before SIGKILL) and closes this connection last. False when none
/// was running.
pub fn stop_daemon(paths: &Paths) -> Result<bool> {
    let Some(mut conn) = Conn::open(paths, false, "cli")? else { return Ok(false) };
    conn.set_read_timeout(std::time::Duration::from_secs(20));
    conn.send(Command::Shutdown)?;
    loop {
        match conn.read() {
            // Its reply, or a last event: keep reading until the daemon hangs up.
            Ok(Some(_)) => {}
            Ok(None) => return Ok(true),
            Err(e)
                if e.root_cause()
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| matches!(io.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)) =>
            {
                bail!("The desl daemon did not stop within twenty seconds. Its log is {}.", paths.log.display())
            }
            // A connection that broke instead of closing: the daemon is gone all the same.
            Err(_) => return Ok(true),
        }
    }
}

pub fn daemon_stop(paths: &Paths, out: &Out) -> Result<()> {
    let stopped = stop_daemon(paths)?;
    let text = if stopped { "Stopped the desl daemon and its agents. Every thread is kept." } else { "The desl daemon is not running." };
    done(out, json!({ "stopped": stopped }), text.to_string());
    Ok(())
}

/// Starts the daemon again from this binary. A daemon that can hands every running agent and
/// shell to the new one, so nothing ends (SPEC.md "Upgrades"). One from a build before that
/// can only be stopped, which ends its agents: that is done when none of them is working.
pub fn daemon_restart(paths: &Paths, out: &Out) -> Result<()> {
    let Some(mut conn) = Conn::open(paths, false, "cli")? else {
        let conn = connect(paths, true)?;
        let text = format!("The desl daemon was not running. Started it (pid {}).", conn.daemon_pid);
        done(out, json!({ "running": true, "pid": conn.daemon_pid, "kept": 0 }), text);
        return Ok(());
    };
    let exe = own_binary()?;
    conn.set_read_timeout(std::time::Duration::from_secs(120));
    let id = conn.send(Command::Handover { exe: exe.to_string_lossy().into_owned() })?;
    loop {
        match conn.read() {
            Ok(Some(ServerFrame::Reply { id: got, ok: Some(Reply::HandedOver { pid, kept }), .. })) if got == id => {
                let what = match kept {
                    0 => "Nothing was running in it.".to_string(),
                    1 => "The one program running in it kept running.".to_string(),
                    n => format!("The {n} agents and shells running in it kept running."),
                };
                let text = format!("The desl daemon started again from {} (pid {pid}). {what}", exe.display());
                done(out, json!({ "running": true, "pid": pid, "kept": kept }), text);
                return Ok(());
            }
            Ok(Some(ServerFrame::Reply { id: got, error: Some(sentence), .. })) if got == id => return Err(anyhow::Error::msg(sentence)),
            Ok(Some(_)) => {}
            // It hung up on a command it does not know: a build from before the handover.
            Ok(None) => break,
            Err(e) => bail!("The desl daemon did not say whether it started again ({e:#}). `desl status` shows whether it runs."),
        }
    }
    let Some(mut conn) = again(paths) else { bail!("The desl daemon went away. Run desl to start it.") };
    let working: Vec<String> = workspace(&mut conn)?.threads.iter().filter(|t| t.mid_turn()).map(|t| t.id.clone()).collect();
    if !working.is_empty() {
        let (n, verb) = if working.len() == 1 { ("one agent".to_string(), "is") } else { (format!("{} agents", working.len()), "are") };
        bail!(
            "The running daemon is from a build of desl that cannot keep its agents across a restart, and {n} {verb} working ({}). It was left running. Run `desl daemon restart` again when the work is done, or `desl daemon stop` to end it now.",
            working.join(", ")
        );
    }
    drop(conn);
    stop_daemon(paths)?;
    let conn = connect(paths, true)?;
    let text = format!(
        "Restarted the desl daemon (pid {}). It was from a build that cannot keep its agents across a restart, so they ended: each thread resumes its conversation when you open it. From this build on a restart keeps them running.",
        conn.daemon_pid
    );
    done(out, json!({ "running": true, "pid": conn.daemon_pid, "kept": 0 }), text);
    Ok(())
}

pub fn daemon_logs(paths: &Paths, lines: usize) -> Result<()> {
    let text = match std::fs::read_to_string(&paths.log) {
        Ok(t) => t,
        Err(_) => bail!("There is no daemon log yet at {}. `desl daemon start` starts the daemon.", paths.log.display()),
    };
    let all: Vec<&str> = text.lines().collect();
    for l in &all[all.len().saturating_sub(lines)..] {
        println!("{l}");
    }
    Ok(())
}

/// `desl config show`: every setting in effect in this directory, and which file set it.
pub fn config_show(paths: &Paths, out: &Out) -> Result<()> {
    use desl_proto::config;
    let cwd = std::env::current_dir()?;
    let project = config::find_project(&cwd);
    let c = config::load(&paths.config, project.as_deref());
    let source = |key: &str| c.set.iter().find(|(k, _, _)| k == key).map_or("default".to_string(), |(_, _, s)| s.clone());
    let rows = [
        ("general.prefix", c.prefix.label()),
        ("general.default_agent", c.default_agent.clone().unwrap_or_else(|| "(the first agent that is ready)".into())),
        ("permissions.default_mode", c.default_mode.clone().unwrap_or_else(|| "edits".into())),
        ("worktrees.dir", c.worktree_dir.clone()),
        ("worktrees.branch_prefix", c.branch_prefix.clone()),
        ("web.open_on_form", c.open_on_form.to_string()),
        ("notifications.finished", c.notify_finished.to_string()),
    ];
    if out.json {
        out.value(&json!({
            "settings": rows.iter().map(|(k, v)| json!({ "key": k, "value": v, "source": source(k) })).collect::<Vec<_>>(),
            "user_file": paths.config,
            "project_file": project.as_deref().map(config::project_file),
            "problems": c.problems,
        }));
        return Ok(());
    }
    let w = rows.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    for (k, v) in &rows {
        println!("{k:<w$}  {v:<32}  {}", source(k));
    }
    let state = |p: &std::path::Path| if p.is_file() { "" } else { " (none yet)" };
    println!();
    println!("user file     {}{}", paths.config.display(), state(&paths.config));
    match project.as_deref().map(config::project_file) {
        Some(p) => println!("project file  {}", p.display()),
        None => println!("project file  none here (a project's goes in <repo>/.desl/config.toml)"),
    }
    for p in &c.problems {
        println!("problem       {p}");
    }
    Ok(())
}

/// The skill that teaches agents to drive desl (SPEC.md "Agents drive desl"), as shipped.
const SKILL: &str = include_str!("../../../skills/desl/SKILL.md");

/// A daemon that starts brings every copy of the skill `desl skill install` wrote up to date, so
/// what a new build teaches reaches the agents started after it. A link is its maker's, and a
/// test workspace (`DESL_HOME`) leaves the user's agents alone.
pub fn skill_refresh() {
    if std::env::var_os("DESL_HOME").is_some_and(|v| !v.is_empty()) {
        return;
    }
    for adapter in desl_daemon::server::adapters() {
        let Some(dir) = adapter.skills_dir() else { continue };
        let folder = dir.join("desl");
        if folder.symlink_metadata().map_or(true, |m| m.file_type().is_symlink()) {
            continue;
        }
        let file = folder.join("SKILL.md");
        if std::fs::read_to_string(&file).is_ok_and(|now| now != SKILL) {
            let _ = std::fs::write(&file, SKILL);
        }
    }
}

/// `desl skill install`: writes the skill into the skill folder of every agent that has been
/// set up here. Running it again brings the copy up to date.
pub fn skill_install(out: &Out) -> Result<()> {
    let mut installed = Vec::new();
    let mut linked = Vec::new();
    for adapter in desl_daemon::server::adapters() {
        let Some(dir) = adapter.skills_dir() else { continue };
        // An agent that was never run here has no folder of its own yet.
        if !dir.parent().is_some_and(|p| p.is_dir()) {
            continue;
        }
        let folder = dir.join("desl");
        // A link someone made, such as `npx skills add`, is theirs to update.
        if folder.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
            linked.push((adapter.id(), folder));
            continue;
        }
        let file = folder.join("SKILL.md");
        std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(&file, SKILL))
            .map_err(|e| anyhow::anyhow!("Could not write {} ({e}). Check that the folder is writable", file.display()))?;
        installed.push((adapter.id(), file));
    }
    if installed.is_empty() && linked.is_empty() {
        bail!("No agent desl drives has been set up here. Run `claude`, `codex` or `copilot` once, then `desl skill install` again");
    }
    let v = json!({
        "installed": installed.iter().map(|(a, f)| json!({ "agent": a, "path": f })).collect::<Vec<_>>(),
        "linked": linked.iter().map(|(a, f)| json!({ "agent": a, "path": f })).collect::<Vec<_>>(),
    });
    let mut lines: Vec<String> = installed.iter().map(|(a, f)| format!("Installed the desl skill for {a}: {}", f.display())).collect();
    lines.extend(
        linked.iter().map(|(a, f)| format!("Left {a}'s desl skill alone: {} is a link, so update the folder it points to.", f.display())),
    );
    lines.push("Agents started from now on can drive desl; ask one to fork this thread to another agent.".into());
    done(out, v, lines.join("\n"));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_form_waiting_names_the_prefix_as_set() {
        let line = form_waiting("claude", "f-0001", "Which milestone?", "ctrl+a");
        assert!(line.contains("ctrl+a v") && !line.contains("ctrl+space"), "{line}");
        assert!(line.contains("desl form answer f-0001"), "{line}");
    }

    use super::*;

    #[test]
    fn a_prompt_is_known_with_a_dismissal_note_before_it() {
        let note = desl_proto::form::dismissed_note("f-4b1e", "Pick");
        assert!(is_own_prompt(&format!("{note}\n\nrun the tests"), "run the tests"), "queued behind a dismissal");
        assert!(is_own_prompt("run the tests", "run the tests"));
        assert!(!is_own_prompt("run the tests now", "run the tests"));
    }
}
