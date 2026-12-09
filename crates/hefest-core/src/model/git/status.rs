//! Repository status: the branch, its upstream, an operation in progress, and every
//! changed path with its staged and unstaged change.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    Branch(String),
    /// Detached at this (short) commit.
    Detached(String),
    /// A branch with no commits yet.
    Unborn(String),
}

impl Head {
    pub fn label(&self) -> String {
        match self {
            Head::Branch(b) | Head::Unborn(b) => b.clone(),
            Head::Detached(oid) => format!("detached at {oid}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
}

impl Operation {
    pub fn label(self) -> &'static str {
        match self {
            Operation::Merge => "merging",
            Operation::Rebase => "rebasing",
            Operation::CherryPick => "cherry-picking",
            Operation::Revert => "reverting",
            Operation::Bisect => "bisecting",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed { from: String },
    TypeChange,
    Untracked,
}

impl Change {
    /// The one-letter code `git status --short` uses.
    pub fn letter(&self) -> char {
        match self {
            Change::Added => 'A',
            Change::Modified => 'M',
            Change::Deleted => 'D',
            Change::Renamed { .. } => 'R',
            Change::TypeChange => 'T',
            Change::Untracked => 'U',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Repo-relative, `/`-separated.
    pub path: String,
    /// Between `HEAD` and the index.
    pub staged: Option<Change>,
    /// Between the index and the work tree (`Untracked` for new files).
    pub unstaged: Option<Change>,
    /// Unmerged: has conflict stages in the index.
    pub conflict: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub head: Head,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub operation: Option<Operation>,
    /// Sorted by path.
    pub entries: Vec<Entry>,
}

impl Status {
    pub fn conflicts(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.conflict)
    }
    pub fn staged(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|e| !e.conflict && e.staged.is_some())
    }
    pub fn unstaged(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|e| !e.conflict && e.unstaged.as_ref().is_some_and(|c| *c != Change::Untracked))
    }
    pub fn untracked(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|e| e.unstaged == Some(Change::Untracked))
    }
    pub fn is_clean(&self) -> bool {
        self.entries.is_empty()
    }
}
