//! `prefix o`: open a directory as a project, the way fzf and zoxide find one. Typing filters a
//! list of the projects desl knows, the directories zoxide remembers, the git repositories
//! under the home directory and the plain folders beside those; a typed path (`~/src/x`,
//! `/srv`, `../y`) lists its directory instead, and tab completes it. Enter picks the
//! highlighted directory. A name or a path that is not there yet is offered to be made: a name
//! in the folders that hold the projects and recent directories, the busiest first.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

/// Directories below the home directory never worth descending into.
const SKIP: &[&str] = &["node_modules", "target", "vendor", "dist", "build", "Library", "go", "snap", "venv", "__pycache__"];
/// How deep under the home directory to look for repositories, and how many directories to read.
const DEPTH: usize = 4;
const BUDGET: usize = 40_000;
/// Rows the finder shows at most.
pub const SHOWN: usize = 50;

/// Where a directory in the list comes from, shown dim beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Project,
    Recent,
    Repo,
    /// A plain folder beside a project or a repository: where the next project is made.
    Folder,
    Dir,
    /// Not there yet: picking it makes it.
    New,
}

impl Kind {
    pub fn note(self) -> &'static str {
        match self {
            Kind::Project => "project",
            Kind::Recent => "recent",
            Kind::Repo => "git",
            Kind::Folder => "folder",
            Kind::Dir => "",
            Kind::New => "create",
        }
    }
}

pub struct Finder {
    pub query: String,
    pub cursor: usize,
    /// Every candidate, best source first, each path once.
    found: Vec<(PathBuf, Kind)>,
    scan: Option<Receiver<Vec<(PathBuf, Kind)>>>,
    home: Option<PathBuf>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// `~/x` for a path under the home directory.
pub fn tilde(p: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    }
}

/// The directories zoxide remembers, most used first; none when it is not installed.
fn zoxide() -> Vec<PathBuf> {
    let Ok(out) = std::process::Command::new("zoxide").args(["query", "--list"]).stderr(std::process::Stdio::null()).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout).lines().filter(|l| !l.is_empty()).map(PathBuf::from).filter(|p| p.is_dir()).collect()
}

/// Git repositories under `root`, breadth first, not inside one another.
fn repos(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut level = vec![root.to_path_buf()];
    let mut read = 0;
    for _ in 0..=DEPTH {
        let mut next = Vec::new();
        for dir in level {
            read += 1;
            if read > BUDGET {
                return out;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let Ok(t) = e.file_type() else { continue };
                if !t.is_dir() {
                    continue;
                }
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || SKIP.contains(&name.as_ref()) {
                    continue;
                }
                let p = e.path();
                if p.join(".git").exists() {
                    out.push(p);
                } else {
                    next.push(p);
                }
            }
        }
        level = next;
    }
    out
}

/// The plain folders beside `beside`, the projects and repositories: a folder that holds
/// projects is where the next one is made, before it has a `.git` or a visit zoxide remembers.
/// The home folder's own children and the filesystem root's are left out: those hold everything.
fn folders_beside(beside: &[PathBuf], home: &Path) -> Vec<PathBuf> {
    let mut parents: Vec<&Path> = Vec::new();
    for p in beside {
        if let Some(parent) = p.parent().filter(|d| *d != home && d.parent().is_some())
            && !parents.contains(&parent)
        {
            parents.push(parent);
        }
    }
    let mut out = Vec::new();
    for parent in parents {
        let Ok(entries) = std::fs::read_dir(parent) else { continue };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                !name.starts_with('.') && !SKIP.contains(&name.as_ref())
            })
            .map(|e| e.path())
            .filter(|p| !beside.contains(p))
            .collect();
        dirs.sort();
        out.extend(dirs);
    }
    out
}

/// How well `query` matches `text` as an fzf-style subsequence, higher better; None if not.
/// The letters are looked for in the path's last name first, since the name is what people
/// type: `reb` is `~/Projects/rebrand`, not the `r` and `e` of `Projects` and a later `b`.
/// Every directory `prefix o` lists for the projects desl knows, best source first, each path
/// once, gathered in one go: desl web's page filters it as the user types
/// (docs/design/2026-11-24-web-alone.md).
pub fn every(known: &[String]) -> Vec<(PathBuf, Kind)> {
    gather(known, zoxide(), home().as_deref())
}

fn gather(known: &[String], recent: Vec<PathBuf>, home: Option<&Path>) -> Vec<(PathBuf, Kind)> {
    fn add(out: &mut Vec<(PathBuf, Kind)>, p: PathBuf, k: Kind) {
        if !out.iter().any(|(q, _)| *q == p) {
            out.push((p, k));
        }
    }
    let mut out = Vec::new();
    for p in known {
        add(&mut out, PathBuf::from(p), Kind::Project);
    }
    for p in recent {
        add(&mut out, p, Kind::Recent);
    }
    if let Some(home) = home {
        let repos = repos(home);
        let mut beside: Vec<PathBuf> = known.iter().map(PathBuf::from).collect();
        beside.extend(repos.iter().cloned());
        for p in repos {
            add(&mut out, p, Kind::Repo);
        }
        for p in folders_beside(&beside, home) {
            add(&mut out, p, Kind::Folder);
        }
    }
    out
}

pub(crate) fn score(text: &str, query: &str) -> Option<i64> {
    if query.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    let base = t.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
    let s = subsequence(&t, &q, base, base).max(subsequence(&t, &q, 0, base))?;
    // Shorter paths win ties: `desl` over `desl/crates/desl`.
    Some(s * 100 - t.len() as i64)
}

/// The leftmost match of `q` in `t` from `from` on, scored: a point a letter, more for a run
/// of letters, for one in the last name (from `base` on) and for one that starts a word.
fn subsequence(t: &[char], q: &[char], from: usize, base: usize) -> Option<i64> {
    let mut s = 0i64;
    let mut at = from;
    let mut last: Option<usize> = None;
    for &c in q {
        let i = (at..t.len()).find(|&i| t[i] == c)?;
        s += 1;
        if last == Some(i.wrapping_sub(1)) {
            s += 8;
        }
        if i >= base {
            s += 4;
        }
        if i == 0 || matches!(t[i - 1], '/' | '-' | '_' | '.') {
            s += 6;
        }
        last = Some(i);
        at = i + 1;
    }
    Some(s)
}

/// What was typed as the name of a directory to make, when it can be one: no slash, not `~`,
/// `.` or `..`.
fn new_name(query: &str) -> Option<&str> {
    let q = query.trim();
    let bad = q.is_empty() || q.contains('/') || q.starts_with('~') || q == "." || q == ".." || q.chars().any(char::is_control);
    (!bad).then_some(q)
}

/// Makes the directory picked from a `create` row, and those above it that are missing.
pub fn make(dir: &Path, home: Option<&Path>) -> Result<(), String> {
    let shown = tilde(dir, home);
    if dir.exists() && !dir.is_dir() {
        return Err(format!("{shown} is a file, not a directory. Type another name."));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not make {shown} ({e}). Check that you can write there, or type another path."))
}

impl Finder {
    /// Starts with `known`, the projects' directories; the rest arrives from a scan in the background.
    pub fn new(known: &[String]) -> Finder {
        let home = home();
        let found = known.iter().map(|p| (PathBuf::from(p), Kind::Project)).collect();
        let (tx, rx) = mpsc::channel();
        let root = home.clone();
        let mut beside: Vec<PathBuf> = known.iter().map(PathBuf::from).collect();
        std::thread::spawn(move || {
            let mut more: Vec<(PathBuf, Kind)> = zoxide().into_iter().map(|p| (p, Kind::Recent)).collect();
            let _ = tx.send(std::mem::take(&mut more));
            if let Some(root) = root {
                let repos = repos(&root);
                beside.extend(repos.iter().cloned());
                let _ = tx.send(repos.into_iter().map(|p| (p, Kind::Repo)).collect());
                let _ = tx.send(folders_beside(&beside, &root).into_iter().map(|p| (p, Kind::Folder)).collect());
            }
        });
        Finder { query: String::new(), cursor: 0, found, scan: Some(rx), home }
    }

    /// Takes what the scan found since last time; true when the list changed.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.scan else { return false };
        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok(batch) => {
                    for (p, k) in batch {
                        if !self.found.iter().any(|(q, _)| *q == p) {
                            self.found.push((p, k));
                            changed = true;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.scan = None;
                    changed = true;
                    break;
                }
            }
        }
        changed
    }

    pub fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    /// The typed query as a path, when it is one: `~/x`, `/x`, `./x`, `../x`.
    fn typed(&self) -> Option<PathBuf> {
        let q = self.query.trim();
        if let Some(rest) = q.strip_prefix('~') {
            let h = self.home.clone()?;
            return Some(if rest.is_empty() { h } else { h.join(rest.trim_start_matches('/')) });
        }
        if q.starts_with('/') || q.starts_with("./") || q.starts_with("../") {
            return Some(std::env::current_dir().map(|c| c.join(q)).unwrap_or_else(|_| PathBuf::from(q)));
        }
        None
    }

    /// The rows to show, best first.
    pub fn matches(&self) -> Vec<(PathBuf, Kind)> {
        if let Some(path) = self.typed() {
            // A path: the directory itself if it is one, then its subdirectories that start with
            // what follows the last slash.
            let ends = self.query.ends_with('/') || self.query.trim() == "~";
            let (dir, stem) = if ends {
                (path.clone(), String::new())
            } else {
                let stem = path.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
                (path.parent().map(Path::to_path_buf).unwrap_or(path.clone()), stem)
            };
            let mut out = Vec::new();
            if path.is_dir() {
                out.push((path.clone(), Kind::Dir));
            }
            let mut subs: Vec<PathBuf> = std::fs::read_dir(&dir)
                .map(|r| {
                    r.flatten()
                        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink()) && e.path().is_dir())
                        .map(|e| e.path())
                        .filter(|p| {
                            let n = p.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
                            n.starts_with(&stem) && (stem.starts_with('.') || !n.starts_with('.'))
                        })
                        .filter(|p| *p != path)
                        .collect()
                })
                .unwrap_or_default();
            subs.sort();
            out.extend(subs.into_iter().map(|p| {
                let k = self.found.iter().find(|(q, _)| *q == p).map_or(Kind::Dir, |(_, k)| *k);
                (p, k)
            }));
            out.truncate(SHOWN - 1);
            // After what is there, so that enter on a partial path still takes the match.
            if !path.exists() {
                out.push((path, Kind::New));
            }
            return out;
        }
        let mut scored: Vec<(i64, usize, &PathBuf, Kind)> = self
            .found
            .iter()
            .enumerate()
            .filter_map(|(i, (p, k))| score(&tilde(p, self.home.as_deref()), &self.query).map(|s| (s, i, p, *k)))
            .collect();
        // With nothing typed, the sources keep their order: projects, recent, repositories, folders.
        if !self.query.trim().is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        }
        let mut out: Vec<(PathBuf, Kind)> = scored.into_iter().map(|(_, _, p, k)| (p.clone(), k)).collect();
        if let Some(name) = new_name(&self.query) {
            let lower = name.to_lowercase();
            let last = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !out.iter().any(|(p, _)| last(p) == lower) {
                let made: Vec<(PathBuf, Kind)> =
                    self.homes().into_iter().map(|d| d.join(name)).filter(|p| !p.exists()).map(|p| (p, Kind::New)).collect();
                // Below the directories whose name holds what was typed, above the letters
                // found scattered along a path.
                let at = out.iter().take_while(|(p, _)| last(p).contains(&lower)).count();
                out.splice(at..at, made);
            }
        }
        out.truncate(SHOWN);
        out
    }

    /// The folders a new directory is offered in: those holding the projects (two points each)
    /// and recent directories (one), at least two points, the most first and three at most;
    /// the home folder when none has. Hidden folders and the filesystem root are left out.
    fn homes(&self) -> Vec<PathBuf> {
        let mut count: Vec<(&Path, usize)> = Vec::new();
        for (p, k) in &self.found {
            let points = match k {
                Kind::Project => 2,
                Kind::Recent => 1,
                _ => continue,
            };
            let Some(parent) = p.parent().filter(|d| d.parent().is_some()) else { continue };
            if parent.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
                continue;
            }
            match count.iter_mut().find(|(d, _)| *d == parent) {
                Some(c) => c.1 += points,
                None => count.push((parent, points)),
            }
        }
        // Stable: of two as busy, the one seen first, as the sources come best first.
        count.sort_by_key(|c| std::cmp::Reverse(c.1));
        let mut out: Vec<PathBuf> = count.into_iter().filter(|(_, n)| *n >= 2).take(3).map(|(d, _)| d.to_path_buf()).collect();
        if out.is_empty() {
            out.extend(self.home.clone());
        }
        out
    }

    /// Tab: the query becomes the highlighted directory, with a slash to go on into it.
    pub fn complete(&mut self) {
        if let Some((p, _)) = self.matches().get(self.cursor) {
            let mut q = tilde(p, self.home.as_deref());
            if !q.ends_with('/') {
                q.push('/');
            }
            self.query = q;
            self.cursor = 0;
        }
    }

    pub fn tilde(&self, p: &Path) -> String {
        tilde(p, self.home.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory for one test, removed when it ends.
    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Temp {
            let p = std::env::temp_dir().join(format!("desl-finder-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Temp(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_whole_list_for_the_page_keeps_the_sources_order_and_each_path_once() {
        let home = Temp::new("every");
        for d in ["Projects/api/.git", "Projects/rebrand", "Work/site/.git"] {
            std::fs::create_dir_all(home.path().join(d)).unwrap();
        }
        let api = home.path().join("Projects/api");
        let known = [api.to_string_lossy().into_owned()];
        let recent = vec![home.path().join("Work/site"), api.clone()];
        let got = gather(&known, recent, Some(home.path()));
        let rows: Vec<(String, Kind)> = got.iter().map(|(p, k)| (tilde(p, Some(home.path())), *k)).collect();
        assert_eq!(
            rows,
            [
                ("~/Projects/api".to_string(), Kind::Project),
                ("~/Work/site".to_string(), Kind::Recent),
                ("~/Projects/rebrand".to_string(), Kind::Folder),
            ]
        );
    }

    #[test]
    fn a_name_beats_a_path_that_only_contains_its_letters() {
        let a = score("~/Projects/desl", "desl").unwrap();
        let b = score("~/Projects/desl/crates/desl-daemon", "desl").unwrap();
        let c = score("~/d/e/s/l", "desl").unwrap();
        assert!(a > b && a > c, "{a} {b} {c}");
        assert!(score("~/Projects/desl", "xyz").is_none());
        // The letters of the name are not taken from the folders above it.
        assert!(score("~/Projects/rebrand", "reb").unwrap() > score("~/Projects/plybox", "reb").unwrap());
        assert!(score("~/Projects/rebrand", "re").unwrap() > score("~/Projects/ply", "re").unwrap());
        assert!(score("~/Projects/desl", "pd").is_some(), "letters across the path still match");
        assert_eq!(score("anything", ""), Some(0));
    }

    #[test]
    fn a_typed_path_lists_its_directory_and_tab_completes() {
        let dir = Temp::new("typed");
        for d in ["alpha", "alps", "beta", ".hidden"] {
            std::fs::create_dir(dir.path().join(d)).unwrap();
        }
        std::fs::write(dir.path().join("alfile"), "").unwrap();
        let mut f = Finder { query: format!("{}/al", dir.path().display()), cursor: 0, found: Vec::new(), scan: None, home: None };
        let names: Vec<String> = f.matches().iter().map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["alpha", "alps", "al"], "and al itself to be made, last");
        f.complete();
        assert_eq!(f.query, format!("{}/alpha/", dir.path().display()));
        assert_eq!(f.matches()[0], (dir.path().join("alpha"), Kind::Dir), "the directory itself comes first");
        f.query = format!("{}/", dir.path().display());
        assert_eq!(f.matches().len(), 4, "itself, alpha, alps, beta; not .hidden");
    }

    #[test]
    fn a_plain_folder_beside_a_project_is_listed_and_the_home_folders_own_are_not() {
        let home = Temp::new("beside");
        for d in ["Projects/api/.git", "Projects/rebrand", "Projects/.cache", "Projects/node_modules", "Documents", "solo/.git", "Work"] {
            std::fs::create_dir_all(home.path().join(d)).unwrap();
        }
        std::fs::write(home.path().join("Projects/notes.txt"), "").unwrap();
        // A repository the scan found, one directly in the home folder, and a project desl knows there.
        let beside = [home.path().join("Projects/api"), home.path().join("solo"), home.path().join("Work")];
        assert_eq!(
            folders_beside(&beside, home.path()),
            [home.path().join("Projects/rebrand")],
            "not the repository itself, hidden or skipped names, files, or Documents beside a project in the home folder"
        );
        assert!(folders_beside(&[PathBuf::from("/srv")], home.path()).is_empty(), "nor everything under the root");
    }

    #[test]
    fn repositories_are_found_but_not_inside_one_another() {
        let home = Temp::new("repos");
        for d in ["src/api/.git", "src/api/sub/.git", "node_modules/x/.git", ".cache/y/.git", "a/b/c/web/.git"] {
            std::fs::create_dir_all(home.path().join(d)).unwrap();
        }
        let mut got = repos(home.path());
        got.sort();
        assert_eq!(got, [home.path().join("a/b/c/web"), home.path().join("src/api")]);
    }

    #[test]
    fn a_name_found_nowhere_is_offered_in_the_busiest_folders_and_a_missing_path_as_it_is() {
        let home = Temp::new("create");
        for d in ["Projects/api", "Projects/web", "Work/site", ".config/x", "Projects/desl"] {
            std::fs::create_dir_all(home.path().join(d)).unwrap();
        }
        let h = home.path();
        let found = vec![
            (h.join("Projects/api"), Kind::Project),
            (h.join("Work/site"), Kind::Recent),
            (h.join("Projects/web"), Kind::Recent),
            (h.join(".config/x"), Kind::Recent),
            (h.join("Projects/desl"), Kind::Project),
        ];
        let mut f = Finder { query: "newapp".into(), cursor: 0, found, scan: None, home: Some(h.to_path_buf()) };
        let new = |f: &Finder| f.matches().into_iter().filter(|(_, k)| *k == Kind::New).map(|(p, _)| p).collect::<Vec<_>>();
        // ~/Projects has five points, ~/Work one and ~/.config is hidden.
        assert_eq!(new(&f), [h.join("Projects/newapp")]);
        assert_eq!(f.matches()[0].1, Kind::New, "nothing holds the name, so enter makes it");
        // A name that a listed directory has is not offered; one that a name holds comes after it.
        f.query = "desl".into();
        assert!(new(&f).is_empty());
        f.query = "de".into();
        assert_eq!(f.matches()[0].0, h.join("Projects/desl"));
        assert_eq!(f.matches()[1], (h.join("Projects/de"), Kind::New));
        f.query = "a/b".into();
        assert!(new(&f).is_empty(), "a slash without ~ or / in front is not a name");
        // With nothing listed, the home folder.
        let empty = Finder { query: "x".into(), cursor: 0, found: Vec::new(), scan: None, home: Some(h.to_path_buf()) };
        assert_eq!(new(&empty), [h.join("x")]);
        // A typed path that is not there comes after the directories it starts.
        f.query = format!("{}/Projects/a", h.display());
        assert_eq!(f.matches(), [(h.join("Projects/api"), Kind::Project), (h.join("Projects/a"), Kind::New)]);
        f.query = format!("{}/Projects/api", h.display());
        assert!(new(&f).is_empty());
        make(&h.join("Projects/fresh/deep"), Some(h)).unwrap();
        assert!(h.join("Projects/fresh/deep").is_dir());
        std::fs::write(h.join("file"), "").unwrap();
        assert_eq!(
            make(&h.join("file"), None).unwrap_err(),
            format!("{} is a file, not a directory. Type another name.", h.join("file").display())
        );
    }
}
