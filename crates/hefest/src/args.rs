//! Minimal argument parsing (no dependency; keeps startup lean).

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub config: Option<PathBuf>,
    pub mode: Mode,
    /// The workspace folder (default: the current directory).
    pub workspace: Option<PathBuf>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Run,
    /// Render one frame, restore the terminal, print time-to-first-frame and exit.
    StartupProbe,
    Help,
    Version,
    PrintDefaultConfig,
    PrintPaths,
    /// Serve the project's brain over MCP on stdin/stdout (`hefest mcp`).
    Mcp,
    /// A Claude Code hook: report the event on stdin to Hefest (`hefest hook`).
    Hook,
    /// Show each key as Hefest reads it (`hefest keys`).
    Keys,
    /// Install the newest release over this program (`hefest update`).
    Update,
}

pub const USAGE: &str = "\
hefest: a terminal workspace for AI-driven development

USAGE:
    hefest [OPTIONS] [FOLDER]
    hefest mcp [--workspace FOLDER]   Serve the notes (second brain) as an MCP server on
                                     stdin/stdout, for Claude Code, Copilot CLI…
    hefest hook                       Used by Claude Code hooks to report agent status
    hefest keys                       Show each key as Hefest receives it (esc twice quits):
                                     to check what your terminal sends
    hefest update                     Install the newest release in place of this hefest

ARGS:
    [FOLDER]                   Workspace folder to open (default: current directory)

OPTIONS:
    -c, --config <PATH>        Use this config file instead of the default location
        --print-default-config Print a commented default config.yaml and exit
        --print-paths          Print config, data and log locations and exit
        --startup-probe        Render one frame, then print the time to first frame
    -V, --version              Print version and exit
    -h, --help                 Print this help and exit

ENVIRONMENT:
    HEFEST_LOG                  Log filter, e.g. `debug` or `hefest=trace` (default: info)
    HEFEST_CONFIG_DIR, HEFEST_DATA_DIR, HEFEST_STATE_DIR
                               Override the default locations
    HEFEST_ASCII=1              Use ASCII-only glyphs
    HEFEST_CLIPBOARD=memory     Do not use the system clipboard
";

impl Args {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
        let mut out = Args::default();
        let mut it = args.into_iter();
        let set_mode = |out: &mut Args, m: Mode| {
            if out.mode != Mode::Run && out.mode != m {
                return Err("conflicting options".to_string());
            }
            out.mode = m;
            Ok(())
        };
        while let Some(arg) = it.next() {
            let s = arg.to_string_lossy();
            match s.as_ref() {
                "-h" | "--help" => set_mode(&mut out, Mode::Help)?,
                "-V" | "--version" => set_mode(&mut out, Mode::Version)?,
                "--print-default-config" => set_mode(&mut out, Mode::PrintDefaultConfig)?,
                "--print-paths" => set_mode(&mut out, Mode::PrintPaths)?,
                "--startup-probe" => set_mode(&mut out, Mode::StartupProbe)?,
                "mcp" if out.workspace.is_none() && out.mode == Mode::Run => {
                    set_mode(&mut out, Mode::Mcp)?;
                }
                "hook" if out.workspace.is_none() && out.mode == Mode::Run => {
                    set_mode(&mut out, Mode::Hook)?;
                }
                "keys" if out.workspace.is_none() && out.mode == Mode::Run => {
                    set_mode(&mut out, Mode::Keys)?;
                }
                "update" if out.workspace.is_none() && out.mode == Mode::Run => {
                    set_mode(&mut out, Mode::Update)?;
                }
                "-w" | "--workspace" => {
                    let path = it.next().ok_or("--workspace needs a folder")?;
                    if out.workspace.is_some() {
                        return Err("only one workspace folder can be given".to_string());
                    }
                    out.workspace = Some(PathBuf::from(path));
                }
                "-c" | "--config" => {
                    let path = it.next().ok_or("--config needs a path")?;
                    out.config = Some(PathBuf::from(path));
                }
                other => {
                    if let Some(path) = other.strip_prefix("--config=") {
                        out.config = Some(PathBuf::from(path));
                    } else if other.starts_with('-') && other != "-" {
                        return Err(format!("unknown argument `{other}`"));
                    } else if out.workspace.is_some() {
                        return Err("only one workspace folder can be given".to_string());
                    } else {
                        out.workspace = Some(PathBuf::from(arg));
                    }
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(v: &[&str]) -> Result<Args, String> {
        Args::parse(v.iter().map(OsString::from))
    }

    #[test]
    fn parses_options() {
        assert_eq!(parse(&[]).unwrap(), Args::default());
        assert_eq!(parse(&["-V"]).unwrap().mode, Mode::Version);
        assert_eq!(parse(&["keys"]).unwrap().mode, Mode::Keys);
        assert_eq!(parse(&["update"]).unwrap().mode, Mode::Update);
        let a = parse(&["--config", "x.yaml", "--startup-probe"]).unwrap();
        assert_eq!(a.config, Some(PathBuf::from("x.yaml")));
        assert_eq!(a.mode, Mode::StartupProbe);
        assert_eq!(
            parse(&["--config=y.yaml"]).unwrap().config,
            Some(PathBuf::from("y.yaml"))
        );
        assert_eq!(
            parse(&["src"]).unwrap().workspace,
            Some(PathBuf::from("src"))
        );
    }

    #[test]
    fn parses_mcp() {
        let a = parse(&["mcp", "--workspace", "/w"]).unwrap();
        assert_eq!(a.mode, Mode::Mcp);
        assert_eq!(a.workspace, Some(PathBuf::from("/w")));
        // A folder called mcp is still a folder after another argument.
        assert_eq!(parse(&["./mcp"]).unwrap().mode, Mode::Run);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--config"]).is_err());
        assert!(parse(&["-h", "-V"]).is_err());
        assert!(parse(&["a", "b"]).is_err());
    }
}
