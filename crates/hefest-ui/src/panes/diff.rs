//! A diff: one file's staged or unstaged changes, everything a commit changed, or a
//! conflicted file to resolve.
//!
//! Keys: `n`/`shift+n` next/previous hunk (or conflict), `v` unified ↔ side by side,
//! `shift+↑↓` select lines. `s` stages, `u` unstages and `d` discards (press twice) the
//! selected lines, or the hunk under the cursor when nothing is selected. Conflicts: `o`
//! ours, `t` theirs, `b` both, `shift+b` both (theirs first), `x` undecided, `w` writes the
//! file (and marks it resolved once every conflict is decided).

use std::ops::Range;
use std::path::PathBuf;

use hefest_core::model::git::{PickedLine, Side};
use hefest_core::{Action, Key, KeyCode, Mouse, MouseButton, MouseKind, PaneKind};
use hefest_diff::{FileDiff, FileStatus, LineKind, Resolution, Segment};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use crate::pane::{DiffContent, GitRequest, Pane, PaneMsg, PaneOutcome, RenderCtx, Request};
use crate::theme::Theme;

/// A line of a file diff: (file, hunk, line index in the hunk).
type LineRef = (usize, usize, usize);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    Text(String),
    /// Commit view: a file's title line.
    File(usize),
    Hunk(usize, usize),
    /// Unified view: one diff line.
    Line(LineRef),
    /// Side by side: the left (old) and right (new) line of the same hunk.
    Pair(usize, usize, Option<usize>, Option<usize>),
    /// Conflict view.
    Clean(String),
    ConflictHead(usize),
    ConflictSide {
        conflict: usize,
        theirs: bool,
        text: String,
    },
    ConflictBase(String),
}

#[derive(Debug, Clone)]
struct DiffFile {
    title: String,
    status: Option<FileStatus>,
    binary: bool,
    diff: FileDiff,
    /// Changed byte ranges within each changed line (word diff), per hunk and line.
    words: Vec<Vec<Vec<Range<usize>>>>,
}

impl DiffFile {
    fn new(title: String, status: Option<FileStatus>, binary: bool, diff: FileDiff) -> Self {
        let words = diff
            .hunks
            .iter()
            .map(|h| {
                let mut w = vec![Vec::new(); h.lines.len()];
                for (l, r) in h.side_by_side() {
                    if let (Some(l), Some(r)) = (l, r)
                        && l != r
                    {
                        let (a, b) = hefest_diff::word_diff(h.lines[l].text(), h.lines[r].text());
                        w[l] = a;
                        w[r] = b;
                    }
                }
                w
            })
            .collect();
        Self {
            title,
            status,
            binary,
            diff,
            words,
        }
    }
}

#[derive(Debug, Default)]
enum Content {
    #[default]
    Empty,
    File {
        path: String,
        side: Side,
    },
    Commit {
        oid: String,
        message: String,
    },
    Conflicts {
        path: String,
        segments: Vec<Segment>,
        choices: Vec<Resolution>,
    },
    Error(String),
}

#[derive(Debug, Default)]
pub struct DiffPane {
    workdir: Option<PathBuf>,
    content: Content,
    files: Vec<DiffFile>,
    rows: Vec<Row>,
    side_by_side: bool,
    cursor: usize,
    /// Other end of a line selection (shift+arrows).
    anchor: Option<usize>,
    scroll: usize,
    hscroll: usize,
    height: usize,
    area: Rect,
    confirm: Option<GitRequest>,
}

impl DiffPane {
    pub fn new() -> Self {
        Self::default()
    }

    fn set(&mut self, workdir: PathBuf, content: DiffContent) {
        let same = match (&self.content, &content) {
            (Content::File { path, side }, DiffContent::File(v)) => {
                *path == v.path && *side == v.side
            }
            (Content::Commit { oid, .. }, DiffContent::Commit { oid: o, .. }) => oid == o,
            (Content::Conflicts { path, .. }, DiffContent::Conflicts { path: p, .. }) => path == p,
            _ => false,
        };
        self.workdir = Some(workdir);
        self.files.clear();
        self.content = match content {
            DiffContent::File(v) => {
                self.files
                    .push(DiffFile::new(v.path.clone(), None, v.binary, v.diff));
                Content::File {
                    path: v.path,
                    side: v.side,
                }
            }
            DiffContent::Commit {
                oid,
                message,
                files,
            } => {
                for f in files {
                    let title = if f.old_path != f.new_path && f.status == FileStatus::Renamed {
                        format!("{} → {}", f.old_path, f.new_path)
                    } else {
                        f.path().to_string()
                    };
                    self.files
                        .push(DiffFile::new(title, Some(f.status), f.binary, f.diff));
                }
                Content::Commit { oid, message }
            }
            DiffContent::Conflicts { path, text } => match hefest_diff::parse_conflicts(&text) {
                Some(segments) => {
                    let n = segments
                        .iter()
                        .filter(|s| matches!(s, Segment::Conflict(_)))
                        .count();
                    Content::Conflicts {
                        path,
                        segments,
                        choices: vec![Resolution::Unresolved; n],
                    }
                }
                None => Content::Error(format!(
                    "{path} has no conflict markers left. Stage it from Source Control to mark it resolved."
                )),
            },
            DiffContent::Error(e) => Content::Error(e),
        };
        self.anchor = None;
        self.confirm = None;
        if !same {
            self.cursor = 0;
            self.scroll = 0;
            self.hscroll = 0;
        }
        self.rebuild();
        if !same {
            self.next_stop(true, true);
        }
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        match &self.content {
            Content::Empty => rows.push(Row::Text("Nothing to show.".into())),
            Content::Error(e) => rows.push(Row::Text(e.clone())),
            Content::Commit { message, .. } => {
                rows.extend(message.lines().map(|l| Row::Text(l.to_string())));
                rows.push(Row::Text(String::new()));
                for f in 0..self.files.len() {
                    rows.push(Row::File(f));
                    self.file_rows(f, &mut rows);
                }
            }
            Content::File { .. } => {
                if self
                    .files
                    .first()
                    .is_some_and(|f| f.diff.hunks.is_empty() && !f.binary)
                {
                    rows.push(Row::Text("No changes.".into()));
                }
                if !self.files.is_empty() {
                    self.file_rows(0, &mut rows);
                }
            }
            Content::Conflicts { segments, .. } => {
                let mut n = 0;
                for seg in segments {
                    match seg {
                        Segment::Text(t) => {
                            rows.extend(t.lines().map(|l| Row::Clean(l.to_string())));
                        }
                        Segment::Conflict(c) => {
                            rows.push(Row::ConflictHead(n));
                            rows.extend(c.ours.lines().map(|l| Row::ConflictSide {
                                conflict: n,
                                theirs: false,
                                text: l.to_string(),
                            }));
                            if let Some(base) = &c.base {
                                rows.extend(base.lines().map(|l| Row::ConflictBase(l.to_string())));
                            }
                            rows.extend(c.theirs.lines().map(|l| Row::ConflictSide {
                                conflict: n,
                                theirs: true,
                                text: l.to_string(),
                            }));
                            n += 1;
                        }
                    }
                }
            }
        }
        self.rows = rows;
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
    }

    fn file_rows(&self, f: usize, rows: &mut Vec<Row>) {
        let file = &self.files[f];
        if file.binary {
            rows.push(Row::Text("Binary file: not shown.".into()));
            return;
        }
        for (h, hunk) in file.diff.hunks.iter().enumerate() {
            rows.push(Row::Hunk(f, h));
            if self.side_by_side {
                rows.extend(
                    hunk.side_by_side()
                        .into_iter()
                        .map(|(l, r)| Row::Pair(f, h, l, r)),
                );
            } else {
                rows.extend((0..hunk.lines.len()).map(|i| Row::Line((f, h, i))));
            }
        }
    }

    /// Whether row `i` starts a stop for `n`: a hunk header, file title or conflict.
    fn is_stop(&self, i: usize) -> bool {
        matches!(self.rows.get(i), Some(Row::Hunk(..) | Row::ConflictHead(_)))
    }

    /// Moves the cursor to the next/previous hunk or conflict. `here` counts the current row.
    fn next_stop(&mut self, forward: bool, here: bool) {
        let n = self.rows.len();
        let found = if forward {
            let from = if here { self.cursor } else { self.cursor + 1 };
            (from..n).find(|&i| self.is_stop(i))
        } else {
            (0..self.cursor).rev().find(|&i| self.is_stop(i))
        };
        if let Some(i) = found {
            self.cursor = i;
            // Show the hunk from its header down.
            self.scroll = i.saturating_sub(2);
        }
    }

    /// The hunk a row belongs to.
    fn hunk_of(&self, row: usize) -> Option<(usize, usize)> {
        match self.rows.get(row)? {
            Row::Hunk(f, h) | Row::Pair(f, h, ..) | Row::Line((f, h, _)) => Some((*f, *h)),
            _ => None,
        }
    }

    /// Diff lines on a row (one in unified view, up to two side by side).
    fn lines_of(&self, row: usize) -> Vec<LineRef> {
        match self.rows.get(row) {
            Some(Row::Line(r)) => vec![*r],
            Some(Row::Pair(f, h, l, r)) => {
                let mut v: Vec<LineRef> = l.iter().map(|l| (*f, *h, *l)).collect();
                if r != l {
                    v.extend(r.iter().map(|r| (*f, *h, *r)));
                }
                v
            }
            _ => Vec::new(),
        }
    }

    /// The changed lines to act on: the selection, or the hunk under the cursor.
    fn picked(&self) -> Vec<PickedLine> {
        let refs: Vec<LineRef> = match self.anchor {
            Some(a) => {
                let (lo, hi) = (a.min(self.cursor), a.max(self.cursor));
                (lo..=hi).flat_map(|r| self.lines_of(r)).collect()
            }
            None => match self.hunk_of(self.cursor) {
                Some((f, h)) => (0..self.files[f].diff.hunks[h].lines.len())
                    .map(|i| (f, h, i))
                    .collect(),
                None => Vec::new(),
            },
        };
        refs.into_iter()
            .filter_map(|(f, h, i)| {
                let l = &self.files[f].diff.hunks[h].lines[i];
                let (added, line) = match l.kind {
                    LineKind::Context => return None,
                    LineKind::Added => (true, l.new?),
                    LineKind::Removed => (false, l.old?),
                };
                Some(PickedLine {
                    added,
                    line,
                    text: l.text().to_string(),
                })
            })
            .collect()
    }

    fn line_op(&mut self, code: char) -> PaneOutcome {
        let Content::File { path, side } = &self.content else {
            return PaneOutcome::Ignored;
        };
        let (path, side) = (path.clone(), *side);
        let lines = self.picked();
        if lines.is_empty() {
            return PaneOutcome::Action(Action::SetStatus {
                text: "No changed lines here: move to a hunk or select lines".into(),
                level: hefest_core::StatusLevel::Info,
            });
        }
        let req = match (code, side) {
            ('s', Side::Unstaged) => GitRequest::StageLines { path, lines },
            ('u', Side::Staged) => GitRequest::UnstageLines { path, lines },
            ('d', Side::Unstaged) => {
                self.confirm = Some(GitRequest::DiscardLines { path, lines });
                return PaneOutcome::Consumed;
            }
            _ => return PaneOutcome::Ignored,
        };
        self.anchor = None;
        PaneOutcome::Request(Request::Git(req))
    }

    fn conflict_at(&self, row: usize) -> Option<usize> {
        // The conflict whose block contains `row`, else the next one below.
        self.rows[..=row.min(self.rows.len().saturating_sub(1))]
            .iter()
            .rev()
            .find_map(|r| match r {
                Row::ConflictHead(n) => Some(*n),
                Row::Clean(_) => Some(usize::MAX),
                _ => None,
            })
            .filter(|n| *n != usize::MAX)
            .or_else(|| {
                self.rows[row..].iter().find_map(|r| match r {
                    Row::ConflictHead(n) => Some(*n),
                    _ => None,
                })
            })
    }

    fn conflict_key(&mut self, c: char) -> PaneOutcome {
        let at = self.conflict_at(self.cursor);
        let Content::Conflicts {
            path,
            segments,
            choices,
        } = &mut self.content
        else {
            return PaneOutcome::Ignored;
        };
        let choice = match c {
            'o' => Resolution::Ours,
            't' => Resolution::Theirs,
            'b' => Resolution::Both,
            'B' => Resolution::BothReversed,
            'x' => Resolution::Unresolved,
            'w' => {
                let done = choices.iter().all(|c| *c != Resolution::Unresolved);
                let text = hefest_diff::resolve(segments, choices);
                return PaneOutcome::Request(Request::Git(GitRequest::Resolve {
                    path: path.clone(),
                    text,
                    done,
                }));
            }
            _ => return PaneOutcome::Ignored,
        };
        if let Some(n) = at
            && let Some(slot) = choices.get_mut(n)
        {
            *slot = choice;
            if choice != Resolution::Unresolved {
                // On to the next undecided conflict.
                let cur = self.cursor;
                self.next_stop(true, false);
                if self.cursor == cur {
                    self.cursor = cur;
                }
            }
        }
        PaneOutcome::Consumed
    }

    fn title_line(&self, t: &Theme) -> Line<'static> {
        match &self.content {
            Content::File { path, side } => {
                let (adds, dels) = self
                    .files
                    .first()
                    .map_or((0, 0), |f| (f.diff.added, f.diff.removed));
                Line::from(vec![
                    Span::styled(path.clone(), t.heading()),
                    Span::styled(
                        match side {
                            Side::Staged => "  staged",
                            Side::Unstaged => "  unstaged",
                        },
                        t.dimmed(),
                    ),
                    Span::styled(format!("  +{adds}"), Style::new().fg(t.added)),
                    Span::styled(format!(" -{dels}"), Style::new().fg(t.removed)),
                ])
            }
            Content::Commit { oid, .. } => Line::from(vec![
                Span::styled(
                    format!("commit {}", hefest_core::model::git::short(oid)),
                    t.heading(),
                ),
                Span::styled(format!("  {} files", self.files.len()), t.dimmed()),
            ]),
            Content::Conflicts { path, choices, .. } => {
                let left = choices
                    .iter()
                    .filter(|c| **c == Resolution::Unresolved)
                    .count();
                Line::from(vec![
                    Span::styled(format!("Resolve {path}"), t.heading()),
                    Span::styled(
                        format!("  {left} of {} undecided", choices.len()),
                        Style::new().fg(if left == 0 { t.added } else { t.warn }),
                    ),
                ])
            }
            Content::Empty | Content::Error(_) => Line::default(),
        }
    }

    fn hints(&self) -> &'static str {
        match &self.content {
            Content::File {
                side: Side::Unstaged,
                ..
            } => {
                "esc close · s stage · d discard · shift+↑↓ select lines · n/shift+n hunks · v side by side"
            }
            Content::File {
                side: Side::Staged, ..
            } => "esc close · u unstage · shift+↑↓ select lines · n/shift+n hunks · v side by side",
            Content::Commit { .. } => {
                "esc close · n/shift+n hunks · v side by side · enter open file"
            }
            Content::Conflicts { .. } => {
                "esc close · o ours · t theirs · b both · shift+b both reversed · x undecided · w write · n next"
            }
            Content::Empty | Content::Error(_) => "",
        }
    }

    /// Spans for one line of diff text: changed words get a stronger background.
    fn text_spans(
        &self,
        r: LineRef,
        base: Style,
        word_bg: Option<ratatui::style::Color>,
    ) -> Vec<(String, Style)> {
        let (f, h, i) = r;
        let line = &self.files[f].diff.hunks[h].lines[i];
        let text = line.text();
        let words = &self.files[f].words[h][i];
        let mut out = Vec::new();
        let mut at = 0;
        for w in words {
            let (s, e) = (w.start.min(text.len()), w.end.min(text.len()));
            if s > at {
                out.push((text[at..s].to_string(), base));
            }
            let style = match word_bg {
                Some(bg) => base.bg(bg),
                None => base.add_modifier(Modifier::REVERSED),
            };
            out.push((text[s..e].to_string(), style));
            at = e;
        }
        if at < text.len() {
            out.push((text[at..].to_string(), base));
        }
        out
    }

    fn line_style(
        &self,
        t: &Theme,
        kind: LineKind,
    ) -> (Style, Option<ratatui::style::Color>, &'static str) {
        let colored = t.added_bg != ratatui::style::Color::Reset;
        match kind {
            LineKind::Context => (t.text(), None, " "),
            LineKind::Added => (
                Style::new()
                    .fg(if colored { t.fg } else { t.added })
                    .bg(t.added_bg),
                colored.then_some(t.added_word_bg),
                "+",
            ),
            LineKind::Removed => (
                Style::new()
                    .fg(if colored { t.fg } else { t.removed })
                    .bg(t.removed_bg),
                colored.then_some(t.removed_word_bg),
                "-",
            ),
        }
    }

    /// Draws one side of a diff line into `area`: line number, sign and text.
    fn draw_line(
        &self,
        r: LineRef,
        area: Rect,
        buf: &mut Buffer,
        t: &Theme,
        num_w: usize,
        both_nums: bool,
    ) {
        let (f, h, i) = r;
        let line = &self.files[f].diff.hunks[h].lines[i];
        let (style, word_bg, sign) = self.line_style(t, line.kind);
        buf.set_style(area, style);
        let num = |n: Option<u32>| n.map_or_else(|| " ".repeat(num_w), |n| format!("{n:>num_w$}"));
        let gutter = if both_nums {
            format!("{} {} ", num(line.old), num(line.new))
        } else {
            let n = if line.kind == LineKind::Removed {
                line.old
            } else {
                line.new.or(line.old)
            };
            format!("{} ", num(n))
        };
        let mut spans = vec![
            Span::styled(
                gutter,
                Style::new().fg(t.gutter).bg(style.bg.unwrap_or_default()),
            ),
            Span::styled(format!("{sign} "), style.add_modifier(Modifier::BOLD)),
        ];
        let mut skip = self.hscroll;
        for (text, s) in self.text_spans(r, style, word_bg) {
            let text = text.replace('\t', "    ");
            let n = text.chars().count();
            if skip >= n {
                skip -= n;
                continue;
            }
            spans.push(Span::styled(text.chars().skip(skip).collect::<String>(), s));
            skip = 0;
        }
        if line.missing_newline() {
            spans.push(Span::styled(" ⏎̸ no newline at end", t.dimmed()));
        }
        Line::from(spans).render(area, buf);
    }

    fn render_row(
        &self,
        i: usize,
        area: Rect,
        buf: &mut Buffer,
        ctx: &RenderCtx<'_>,
        num_w: usize,
    ) {
        let t = ctx.theme;
        let row = &self.rows[i];
        match row {
            Row::Text(s) => Line::styled(format!(" {s}"), t.text()).render(area, buf),
            Row::File(f) => {
                let file = &self.files[*f];
                let (letter, color) = match file.status {
                    Some(FileStatus::Added) => ("A", t.added),
                    Some(FileStatus::Deleted) => ("D", t.removed),
                    Some(FileStatus::Renamed) => ("R", t.modified),
                    Some(FileStatus::Copied) => ("C", t.modified),
                    _ => ("M", t.modified),
                };
                buf.set_style(area, Style::new().bg(t.bar_bg));
                Line::from(vec![
                    Span::styled(
                        format!(" {letter} "),
                        Style::new().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        file.title.clone(),
                        Style::new().fg(t.fg).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("  +{} -{}", file.diff.added, file.diff.removed),
                        t.dimmed(),
                    ),
                ])
                .render(area, buf);
            }
            Row::Hunk(f, h) => {
                Line::styled(
                    self.files[*f].diff.hunks[*h].header(),
                    Style::new().fg(t.info),
                )
                .render(area, buf);
            }
            Row::Line(r) => self.draw_line(*r, area, buf, t, num_w, true),
            Row::Pair(f, h, l, r) => {
                let half = area.width / 2;
                let left = Rect::new(area.x, area.y, half, 1);
                let right = Rect::new(
                    area.x + half + 1,
                    area.y,
                    area.width.saturating_sub(half + 1),
                    1,
                );
                if let Some(l) = l {
                    self.draw_line((*f, *h, *l), left, buf, t, num_w, false);
                }
                if let Some(r) = r {
                    self.draw_line((*f, *h, *r), right, buf, t, num_w, false);
                }
                buf.set_string(
                    area.x + half,
                    area.y,
                    if ctx.glyphs.unicode { "│" } else { "|" },
                    Style::new().fg(t.border),
                );
            }
            Row::Clean(s) => Line::styled(format!("   {}", s.replace('\t', "    ")), t.dimmed())
                .render(area, buf),
            Row::ConflictHead(n) => {
                let Content::Conflicts {
                    segments, choices, ..
                } = &self.content
                else {
                    return;
                };
                let c = segments
                    .iter()
                    .filter_map(|s| match s {
                        Segment::Conflict(c) => Some(c),
                        Segment::Text(_) => None,
                    })
                    .nth(*n);
                let choice = choices.get(*n).copied().unwrap_or_default();
                let (label, color) = match choice {
                    Resolution::Unresolved => ("undecided".to_string(), t.warn),
                    Resolution::Ours => ("keep ours".into(), t.added),
                    Resolution::Theirs => ("keep theirs".into(), t.added),
                    Resolution::Both => ("keep both, ours first".into(), t.added),
                    Resolution::BothReversed => ("keep both, theirs first".into(), t.added),
                };
                buf.set_style(area, Style::new().bg(t.bar_bg));
                let names = c.map_or(String::new(), |c| {
                    format!("  ours: {}  theirs: {}", c.ours_label, c.theirs_label)
                });
                Line::from(vec![
                    Span::styled(
                        format!(" Conflict {} ", n + 1),
                        Style::new().fg(t.fg).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(label, Style::new().fg(color)),
                    Span::styled(names, t.dimmed()),
                ])
                .render(area, buf);
            }
            Row::ConflictSide {
                conflict,
                theirs,
                text,
            } => {
                let choice = match &self.content {
                    Content::Conflicts { choices, .. } => {
                        choices.get(*conflict).copied().unwrap_or_default()
                    }
                    _ => Resolution::Unresolved,
                };
                let kept = match choice {
                    Resolution::Unresolved => None,
                    Resolution::Ours => Some(!theirs),
                    Resolution::Theirs => Some(*theirs),
                    Resolution::Both | Resolution::BothReversed => Some(true),
                };
                let (sign, color, bg) = if *theirs {
                    ("T", t.info, t.added_bg)
                } else {
                    ("O", t.accent, t.removed_bg)
                };
                let mut style = Style::new().fg(t.fg).bg(bg);
                if kept == Some(false) {
                    style = t.dimmed().add_modifier(Modifier::CROSSED_OUT);
                }
                buf.set_style(area, style);
                Line::from(vec![
                    Span::styled(
                        format!(" {sign} "),
                        Style::new().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(text.replace('\t', "    "), style),
                ])
                .render(area, buf);
            }
            Row::ConflictBase(text) => {
                Line::styled(
                    format!(" | {}", text.replace('\t', "    ")),
                    t.dimmed().add_modifier(Modifier::ITALIC),
                )
                .render(area, buf);
            }
        }
    }
}

impl Pane for DiffPane {
    fn kind(&self) -> PaneKind {
        PaneKind::Diff
    }

    fn title(&self) -> String {
        match &self.content {
            Content::File { path, .. } => {
                format!("Diff {}", path.rsplit('/').next().unwrap_or(path))
            }
            Content::Commit { oid, .. } => {
                format!("Commit {}", hefest_core::model::git::short(oid))
            }
            Content::Conflicts { path, .. } => {
                format!("Resolve {}", path.rsplit('/').next().unwrap_or(path))
            }
            _ => "Diff".into(),
        }
    }

    fn render(&mut self, area: Rect, buf: &mut Buffer, ctx: &RenderCtx<'_>) {
        let t = ctx.theme;
        self.area = area;
        if area.height < 3 {
            return;
        }
        self.title_line(t)
            .render(Rect::new(area.x, area.y, area.width, 1), buf);
        let footer = area.bottom() - 1;
        let hint = match &self.confirm {
            Some(_) => Line::styled(
                " Discard the selected changes? Press d again",
                Style::new().fg(t.warn),
            ),
            None => Line::styled(format!(" {}", self.hints()), t.dimmed()),
        };
        hint.render(Rect::new(area.x, footer, area.width, 1), buf);
        let list = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
        self.height = usize::from(list.height).max(1);
        let h = self.height;
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + h {
            self.scroll = self.cursor + 1 - h;
        }
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(h));
        let max_line = self
            .files
            .iter()
            .flat_map(|f| f.diff.hunks.iter())
            .map(|h| (h.old_start + h.old_len).max(h.new_start + h.new_len))
            .max()
            .unwrap_or(1);
        let num_w = max_line.to_string().len();
        let selection = self
            .anchor
            .map(|a| (a.min(self.cursor), a.max(self.cursor)));
        for i in self.scroll..(self.scroll + h).min(self.rows.len()) {
            let r = Rect::new(list.x, list.y + (i - self.scroll) as u16, list.width, 1);
            self.render_row(i, r, buf, ctx, num_w);
            let selected = selection.is_some_and(|(lo, hi)| (lo..=hi).contains(&i));
            if (i == self.cursor && ctx.focused) || selected {
                // Mark the cursor/selection in the first column without hiding the colors.
                let mark = if selected { "▌" } else { "▶" };
                let mark = if ctx.glyphs.unicode { mark } else { ">" };
                buf.set_string(
                    r.x,
                    r.y,
                    mark,
                    Style::new().fg(t.accent).add_modifier(Modifier::BOLD),
                );
            }
        }
    }

    fn handle_key(&mut self, key: Key) -> PaneOutcome {
        if let Some(req) = self.confirm.take() {
            if key.code == KeyCode::Char('d') {
                self.anchor = None;
                return PaneOutcome::Request(Request::Git(req));
            }
            if key.code == KeyCode::Esc {
                return PaneOutcome::Consumed; // just cancels the question
            }
        }
        let m = key.mods;
        if m.ctrl || m.cmd || m.alt {
            return PaneOutcome::Ignored;
        }
        let last = self.rows.len().saturating_sub(1);
        let page = self.height.saturating_sub(2).max(1);
        let conflicts = matches!(self.content, Content::Conflicts { .. });
        match key.code {
            KeyCode::Down | KeyCode::Up if m.shift => {
                if self.anchor.is_none() {
                    self.anchor = Some(self.cursor);
                }
                self.cursor = if key.code == KeyCode::Down {
                    (self.cursor + 1).min(last)
                } else {
                    self.cursor.saturating_sub(1)
                };
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.anchor = None;
                self.cursor = (self.cursor + 1).min(last);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.anchor = None;
                self.cursor = self.cursor.saturating_sub(1);
            }
            KeyCode::PageDown | KeyCode::Char(' ') => self.cursor = (self.cursor + page).min(last),
            KeyCode::PageUp => self.cursor = self.cursor.saturating_sub(page),
            KeyCode::Home | KeyCode::Char('g') => self.cursor = 0,
            KeyCode::End | KeyCode::Char('G') => self.cursor = last,
            KeyCode::Right | KeyCode::Char('l') => self.hscroll += 8,
            KeyCode::Left | KeyCode::Char('h') => self.hscroll = self.hscroll.saturating_sub(8),
            KeyCode::Char('n') => self.next_stop(true, false),
            KeyCode::Char('N') | KeyCode::Char('p') => self.next_stop(false, false),
            KeyCode::Esc if self.anchor.is_some() => self.anchor = None,
            KeyCode::Esc => return PaneOutcome::Request(Request::Close),
            KeyCode::Char('v') | KeyCode::Tab if !conflicts => {
                // Keep the cursor on the same hunk when switching layouts.
                let hunk = self.hunk_of(self.cursor);
                self.side_by_side = !self.side_by_side;
                self.anchor = None;
                self.rebuild();
                if let Some(hk) = hunk
                    && let Some(i) = self.rows.iter().position(|r| *r == Row::Hunk(hk.0, hk.1))
                {
                    self.cursor = i;
                }
            }
            KeyCode::Char(c @ ('s' | 'u' | 'd')) if !conflicts => return self.line_op(c),
            KeyCode::Char(c @ ('o' | 't' | 'b' | 'B' | 'x' | 'w')) if conflicts => {
                return self.conflict_key(c);
            }
            KeyCode::Char('o') | KeyCode::Enter => {
                // Open the file at the line under the cursor.
                let (Some(dir), Some(path)) = (&self.workdir, self.path_at(self.cursor)) else {
                    return PaneOutcome::Ignored;
                };
                let line = self
                    .new_line_at(self.cursor)
                    .map(|n| n.saturating_sub(1) as usize);
                return PaneOutcome::Action(Action::OpenFile {
                    path: path.split('/').fold(dir.clone(), |p, c| p.join(c)),
                    line,
                });
            }
            _ => return PaneOutcome::Ignored,
        }
        PaneOutcome::Consumed
    }

    fn handle_mouse(&mut self, mouse: Mouse, clicks: u8) -> PaneOutcome {
        let list_y = self.area.y + 1;
        match mouse.kind {
            MouseKind::ScrollDown => {
                self.scroll = (self.scroll + 3).min(self.rows.len().saturating_sub(1));
                self.cursor = self.cursor.max(self.scroll);
            }
            MouseKind::ScrollUp => {
                self.scroll = self.scroll.saturating_sub(3);
                self.cursor = self.cursor.min(self.scroll + self.height.saturating_sub(1));
            }
            MouseKind::Down(MouseButton::Left) if mouse.y >= list_y => {
                let i = self.scroll + usize::from(mouse.y - list_y);
                if i < self.rows.len() {
                    if mouse.mods.shift {
                        self.anchor.get_or_insert(self.cursor);
                    } else {
                        self.anchor = None;
                    }
                    self.cursor = i;
                    if clicks >= 2 {
                        return self.handle_key(Key::plain(KeyCode::Enter));
                    }
                }
            }
            MouseKind::Drag(MouseButton::Left) if mouse.y >= list_y => {
                let i = (self.scroll + usize::from(mouse.y - list_y))
                    .min(self.rows.len().saturating_sub(1));
                self.anchor.get_or_insert(self.cursor);
                self.cursor = i;
            }
            _ => return PaneOutcome::Ignored,
        }
        PaneOutcome::Consumed
    }

    fn on_message(&mut self, msg: PaneMsg) -> PaneOutcome {
        match msg {
            PaneMsg::Diff { workdir, content } => self.set(workdir, content),
            _ => return PaneOutcome::Ignored,
        }
        PaneOutcome::Consumed
    }
}

impl DiffPane {
    /// The repo-relative file a row belongs to.
    fn path_at(&self, row: usize) -> Option<String> {
        match &self.content {
            Content::File { path, .. } | Content::Conflicts { path, .. } => Some(path.clone()),
            Content::Commit { .. } => {
                let f = match self.rows.get(row)? {
                    Row::File(f) | Row::Hunk(f, _) | Row::Pair(f, ..) | Row::Line((f, ..)) => *f,
                    _ => return None,
                };
                let title = &self.files[f].title;
                Some(title.rsplit(" → ").next().unwrap_or(title).to_string())
            }
            _ => None,
        }
    }

    /// The new-side line number at a row, for opening the file there.
    fn new_line_at(&self, row: usize) -> Option<u32> {
        if let Some(Row::Hunk(f, h)) = self.rows.get(row) {
            return Some(self.files[*f].diff.hunks[*h].new_start);
        }
        self.lines_of(row).into_iter().find_map(|(f, h, i)| {
            let l = &self.files[f].diff.hunks[h].lines[i];
            l.new.or(l.old)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hefest_core::model::git::FileDiffView;

    fn file(old: &str, new: &str) -> PaneMsg {
        PaneMsg::Diff {
            workdir: PathBuf::from("/r"),
            content: DiffContent::File(FileDiffView {
                path: "a.txt".into(),
                side: Side::Unstaged,
                diff: hefest_diff::diff(old, new, 3),
                binary: false,
                crlf_worktree: false,
            }),
        }
    }

    fn key(p: &mut DiffPane, k: &str) -> PaneOutcome {
        let mut last = PaneOutcome::Ignored;
        for k in Key::parse_seq(k).unwrap() {
            last = p.handle_key(k);
        }
        last
    }

    #[test]
    fn stage_hunk_and_selected_lines() {
        let mut p = DiffPane::new();
        p.on_message(file("a\nb\nc\n", "a\nB\nc\nd\n"));
        // Cursor starts on the hunk header.
        assert!(matches!(p.rows[p.cursor], Row::Hunk(0, 0)));
        let PaneOutcome::Request(Request::Git(GitRequest::StageLines { lines, .. })) =
            key(&mut p, "s")
        else {
            panic!("expected stage request")
        };
        assert_eq!(lines.len(), 3, "b removed, B and d added");
        // Select just the "-b" line.
        key(&mut p, "j j");
        assert!(matches!(&p.rows[p.cursor], Row::Line((0, 0, 1))));
        key(&mut p, "shift+down shift+up");
        let PaneOutcome::Request(Request::Git(GitRequest::StageLines { lines, .. })) =
            key(&mut p, "s")
        else {
            panic!("expected stage request")
        };
        assert_eq!(
            lines,
            vec![PickedLine {
                added: false,
                line: 2,
                text: "b".into()
            }]
        );
        // Discard asks first.
        assert_eq!(key(&mut p, "d"), PaneOutcome::Consumed);
        assert!(matches!(
            key(&mut p, "d"),
            PaneOutcome::Request(Request::Git(GitRequest::DiscardLines { .. }))
        ));
    }

    #[test]
    fn side_by_side_pairs_rows() {
        let mut p = DiffPane::new();
        p.on_message(file("a\nb\nc\n", "a\nB\nc\n"));
        key(&mut p, "v");
        assert!(p.rows.contains(&Row::Pair(0, 0, Some(1), Some(2))));
        assert!(matches!(p.rows[p.cursor], Row::Hunk(0, 0)));
        // Word diff marks the changed word on both sides.
        assert_eq!(p.files[0].words[0][1], vec![0..1]);
    }

    #[test]
    fn resolve_conflicts_in_order() {
        let mut p = DiffPane::new();
        let text = "x\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> topic\ny\n<<<<<<< HEAD\n1\n=======\n2\n>>>>>>> topic\n";
        p.on_message(PaneMsg::Diff {
            workdir: PathBuf::from("/r"),
            content: DiffContent::Conflicts {
                path: "f".into(),
                text: text.into(),
            },
        });
        assert!(matches!(p.rows[p.cursor], Row::ConflictHead(0)));
        key(&mut p, "t"); // theirs, moves to conflict 2
        assert!(matches!(p.rows[p.cursor], Row::ConflictHead(1)));
        let PaneOutcome::Request(Request::Git(GitRequest::Resolve { done, .. })) = key(&mut p, "w")
        else {
            panic!()
        };
        assert!(!done);
        key(&mut p, "b");
        let PaneOutcome::Request(Request::Git(GitRequest::Resolve { text, done, .. })) =
            key(&mut p, "w")
        else {
            panic!()
        };
        assert!(done);
        assert_eq!(text, "x\ntheirs\ny\n1\n2\n");
    }
}
