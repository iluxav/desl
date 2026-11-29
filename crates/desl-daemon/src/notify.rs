//! The desktop notification when a thread's agent finishes its work: which agent, in which
//! project, on what, and for how long.

use std::process::{Command, Stdio};
use std::time::Duration;

/// A notification as the desktop shows it: a line in bold, and the text under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub summary: String,
    pub body: String,
}

/// Work shorter than this ends with no notification: the user is still looking at it.
pub const AT_LEAST: Duration = Duration::from_secs(10);

/// `Claude finished · desl`, then the thread's title, how long it worked and its latest highlight.
pub fn finished(agent: &str, project: &str, title: &str, took: Duration, failed: bool, latest: Option<&str>) -> Note {
    let agent = name(agent);
    let what = if failed { "stopped on an error" } else { "finished" };
    let mut body = format!("{title}, after {}.", took_words(took));
    if let Some(latest) = latest.map(str::trim).filter(|l| !l.is_empty()) {
        body.push('\n');
        body.push_str(&shorten(latest, 160));
    }
    Note { summary: format!("{agent} {what} · {project}"), body }
}

/// `claude` → `Claude`.
fn name(agent: &str) -> String {
    let mut c = agent.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// `45 seconds`, `4 minutes`, `1 hour 5 minutes`.
fn took_words(d: Duration) -> String {
    let s = d.as_secs();
    let unit = |n: u64, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    match s {
        0..60 => unit(s, "second"),
        60..3600 => unit(s / 60, "minute"),
        _ if (s % 3600) / 60 == 0 => unit(s / 3600, "hour"),
        _ => format!("{} {}", unit(s / 3600, "hour"), unit((s % 3600) / 60, "minute")),
    }
}

fn shorten(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let cut: String = line.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Shows `note` with the desktop's own notifications: `notify-send` on Linux, `osascript` on
/// macOS. Nothing waits for it, and a machine with neither shows nothing.
pub fn show(note: &Note) {
    let mut cmd = if cfg!(target_os = "macos") {
        let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let mut c = Command::new("osascript");
        c.arg("-e").arg(format!("display notification {} with title {}", quote(&note.body), quote(&note.summary)));
        c
    } else {
        let mut c = Command::new("notify-send");
        c.args(["--app-name=desl", "--icon=utilities-terminal", "--"]).arg(&note.summary).arg(&note.body);
        c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => tracing::debug!("could not show a desktop notification: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_names_the_agent_the_project_and_the_work() {
        let n = finished("claude", "desl", "Fix the header", Duration::from_secs(252), false, Some("The cause was  the tail.\nFixed."));
        assert_eq!(n.summary, "Claude finished · desl");
        assert_eq!(n.body, "Fix the header, after 4 minutes.\nThe cause was the tail. Fixed.");
        let n = finished("codex", "api", "Tests", Duration::from_secs(3900), true, None);
        assert_eq!((n.summary.as_str(), n.body.as_str()), ("Codex stopped on an error · api", "Tests, after 1 hour 5 minutes."));
        assert_eq!(took_words(Duration::from_secs(1)), "1 second");
        assert_eq!(took_words(Duration::from_secs(7200)), "2 hours");
        assert!(shorten(&"word ".repeat(100), 20).ends_with('…'));
    }
}
