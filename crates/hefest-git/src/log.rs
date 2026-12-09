//! Commit log (via `git log`, paged) and the lane layout of its graph.

use crate::{Repo, Result};
use hefest_core::model::git::Commit;

const FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%D%x1f%s%x1e";

/// Parses the output of `git log` with [`FORMAT`].
pub fn parse_log(out: &str) -> Vec<Commit> {
    out.split('\x1e')
        .filter_map(|rec| {
            let rec = rec.trim_start_matches(['\n', '\r']);
            if rec.is_empty() {
                return None;
            }
            let f: Vec<&str> = rec.split('\x1f').collect();
            if f.len() < 7 {
                return None;
            }
            Some(Commit {
                oid: f[0].to_string(),
                parents: f[1].split_whitespace().map(str::to_string).collect(),
                author: f[2].to_string(),
                email: f[3].to_string(),
                time: f[4].trim().parse().unwrap_or(0),
                refs: f[5]
                    .split(", ")
                    .filter(|r| !r.is_empty())
                    .map(str::to_string)
                    .collect(),
                summary: f[6].trim_end().to_string(),
            })
        })
        .collect()
}

impl Repo {
    /// `count` commits after skipping `skip`, newest first (date order keeps branches
    /// interleaved the way the graph expects). `all` includes every branch and tag.
    pub fn log(&self, skip: usize, count: usize, all: bool) -> Result<Vec<Commit>> {
        if self.local().head_id().is_err() && !all {
            return Ok(Vec::new()); // nothing committed yet
        }
        let skip = format!("--skip={skip}");
        let count = format!("--max-count={count}");
        let mut args = vec!["log", "--date-order", FORMAT, &skip, &count];
        if all {
            args.push("--all");
        }
        Ok(parse_log(&self.cli().run(args)?))
    }

    /// A commit's full message and its changes as per-file diffs (merges: against the
    /// first parent).
    pub fn show(&self, oid: &str) -> Result<(String, Vec<hefest_diff::FilePatch>)> {
        let out = self.cli().run([
            "show",
            "--format=%B%x00",
            "-M",
            "--diff-merges=first-parent",
            "--no-ext-diff",
            "-p",
            oid,
        ])?;
        let (message, patch) = out.split_once('\0').unwrap_or((&out, ""));
        Ok((message.trim().to_string(), hefest_diff::parse_patch(patch)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_records() {
        let out = "abc\x1fp1 p2\x1fAda\x1fa@x\x1f1700000000\x1fHEAD -> main, origin/main\x1fMerge it\x1e\ndef\x1f\x1fBob\x1fb@x\x1f1600000000\x1f\x1fRoot\x1e\n";
        let log = parse_log(out);
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].parents, vec!["p1", "p2"]);
        assert_eq!(log[0].refs, vec!["HEAD -> main", "origin/main"]);
        assert!(log[1].parents.is_empty() && log[1].refs.is_empty());
        assert_eq!(log[1].summary, "Root");
    }
}
