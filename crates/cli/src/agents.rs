//! The table of known agent CLIs. Supporting a new agent is one line here.

use std::path::Path;

/// How to recognise an agent process and how to resume one of its sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSpec {
    /// Family name reported as `Agent::kind`.
    pub kind: &'static str,
    /// Executable or script basenames that identify the agent.
    pub names: &'static [&'static str],
    /// Command that resumes a session; `{id}` is replaced by the session id.
    pub resume: Option<&'static [&'static str]>,
}

pub const KNOWN_AGENTS: &[AgentSpec] = &[
    AgentSpec {
        kind: "claude",
        names: &["claude", "claude-code"],
        resume: Some(&["claude", "--resume", "{id}"]),
    },
    AgentSpec {
        kind: "codex",
        names: &["codex", "codex-cli"],
        resume: Some(&["codex", "resume", "{id}"]),
    },
    AgentSpec {
        kind: "opencode",
        names: &["opencode"],
        resume: None,
    },
    AgentSpec {
        kind: "gemini",
        names: &["gemini", "gemini-cli"],
        resume: None,
    },
    AgentSpec {
        kind: "copilot",
        names: &["copilot"],
        resume: None,
    },
    AgentSpec {
        kind: "cursor-agent",
        names: &["cursor-agent"],
        resume: None,
    },
    AgentSpec {
        kind: "omp",
        names: &["omp"],
        resume: Some(&["omp", "--resume", "{id}"]),
    },
    AgentSpec {
        kind: "pi",
        names: &["pi"],
        resume: None,
    },
    AgentSpec {
        kind: "aider",
        names: &["aider"],
        resume: None,
    },
    AgentSpec {
        kind: "dsh",
        names: &["dsh", "dst", "dsh-tui"],
        resume: None,
    },
    AgentSpec {
        kind: "antigravity",
        names: &["antigravity"],
        resume: None,
    },
];

/// Interpreters that run agents shipped as scripts (`node .../bin/gemini`).
const INTERPRETERS: &[&str] = &["node", "nodejs", "bun", "deno", "python", "python3"];

pub fn spec(kind: &str) -> Option<&'static AgentSpec> {
    KNOWN_AGENTS.iter().find(|s| s.kind == kind)
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn by_basename(name: &str) -> Option<&'static AgentSpec> {
    KNOWN_AGENTS.iter().find(|s| s.names.contains(&name))
}

/// `2.1.3`, `0.45.0-beta.1`: a file named after a release, not a program.
fn is_version(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_digit())
        && name.contains('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'))
}

/// Directory names that sit between an agent's own directory and a
/// versioned binary (`~/.local/share/claude/versions/2.1.3`).
const VERSION_DIRS: &[&str] = &["versions", "version", "bin"];

/// Match a basename, or for a versioned binary the agent directory above it.
fn by_name(path: &str) -> Option<&'static AgentSpec> {
    let name = basename(path);
    if let Some(spec) = by_basename(name) {
        return Some(spec);
    }
    if !is_version(name) {
        return None;
    }
    path.rsplit('/')
        .skip(1)
        .filter(|c| !c.is_empty())
        .find(|c| !VERSION_DIRS.contains(c))
        .and_then(by_basename)
}

fn is_interpreter(name: &str) -> bool {
    let name = basename(name);
    INTERPRETERS.iter().any(|i| {
        name == *i
            || name
                .strip_prefix(i)
                .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit() || c == '.'))
    })
}

/// Whether the process is an interpreter running a script (`node .../codex`)
/// rather than a native binary. Such a script may hand off to a native
/// helper of its own kind.
pub fn is_script_launcher(name: &str, argv: &[String]) -> bool {
    is_interpreter(name) || argv.first().is_some_and(|a| is_interpreter(a))
}

/// Identify an agent from a process name, executable path and argv.
pub fn identify(name: &str, exe: Option<&str>, argv: &[String]) -> Option<&'static AgentSpec> {
    // A binary exec'd from a descriptor (`/proc/self/fd/3`), as Claude Code's
    // sandbox runs each shell command, or Antigravity's sandbox wrapper
    // (`comm=exe`, re-exec'd from `/proc/self/exe`): neither is an agent.
    if name == "exe"
        || argv
            .first()
            .is_some_and(|a| a.starts_with("/proc/self/fd/"))
    {
        return None;
    }
    let direct =
        |p: &str| by_name(p).filter(|_| basename(p) != "dsh" || is_script_launcher(name, argv));
    if let Some(spec) = direct(name).or_else(|| exe.and_then(direct)) {
        return Some(spec);
    }
    let first = argv.first()?;
    if let Some(spec) = direct(first) {
        return Some(spec);
    }
    if is_interpreter(first) || is_interpreter(name) {
        // First non-flag argument is the script being run.
        let script = argv.iter().skip(1).find(|a| !a.starts_with('-'))?;
        return by_name(script);
    }
    None
}

/// Claude Code's own background machinery, never a session of its own:
/// `claude daemon run` and the pty hosts it keeps for background sessions.
const CLAUDE_MACHINERY: &[&str] = &["daemon", "bg-pty-host"];
/// A worker the Claude Code daemon starts ahead of time. It waits in the
/// daemon's `spare` directory until claimed, and is a background session after.
const CLAUDE_SPARE: &str = "bg-spare";

/// The word after the program name, as a subcommand: the daemon's
/// workers retitle themselves, so it may share `argv[0]` with it
/// (`"claude bg-spare"`), and newer releases pass it as a flag
/// (`claude --bg-pty-host <socket>`).
fn claude_subcommand<'a>(spec: &AgentSpec, argv: &'a [String]) -> Option<&'a str> {
    // Only a retitled `argv[0]` is split: `claude "daemon crashes"` opens
    // with a prompt, not the `daemon` subcommand.
    let first = argv.first().filter(|_| spec.kind == "claude")?;
    first
        .split_whitespace()
        .nth(1)
        .or_else(|| argv.get(1).map(String::as_str))
        .map(|w| w.trim_start_matches("--"))
}

/// Whether the process serves the agent over MCP to another one
/// (`claude mcp serve`, `codex mcp-server`): a child in its parent's pane,
/// never a session of its own.
pub fn is_mcp_server(argv: &[String]) -> bool {
    let program = argv
        .iter()
        .position(|a| !INTERPRETERS.contains(&basename(a)));
    program
        .and_then(|i| argv.get(i + 1))
        .is_some_and(|w| w == "mcp" || w == "mcp-server")
}

/// Antigravity flags that consume the next argument as a value.
const ANTIGRAVITY_VALUE_FLAGS: &[&str] = &[
    "add-dir",
    "agent",
    "app-data-dir",
    "app_data_dir",
    "conversation",
    "effort",
    "gemini-dir",
    "gemini_dir",
    "hub-port",
    "i",
    "input-format",
    "json-schema",
    "log-file",
    "mode",
    "model",
    "output-format",
    "p",
    "print",
    "print-timeout",
    "project",
    "prompt",
    "prompt-interactive",
    "r",
    "resume",
    "settings",
];

const DSH_VALUE_FLAGS: &[&str] = &["profile", "from-default-profile", "patch"];
const DST_MACHINERY: &[&str] = &[
    "cli",
    "doctor",
    "update",
    "migrate",
    "safe",
    "session",
    "models",
    "skills",
    "mcp",
    "auth",
    "capabilities",
    "version",
    "help",
];

fn split_flag(arg: &str) -> Option<(&str, Option<&str>)> {
    let rest = arg
        .strip_prefix("--")
        .or_else(|| arg.strip_prefix('-'))
        .filter(|r| !r.is_empty())?;
    Some(
        rest.split_once('=')
            .map_or((rest, None), |(f, v)| (f, Some(v))),
    )
}

fn program_args(argv: &[String]) -> Option<(&str, &[String])> {
    let first = argv.first()?;
    if is_interpreter(first) {
        let idx = argv
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, a)| !a.starts_with('-'))?
            .0;
        Some((basename(&argv[idx]), &argv[idx + 1..]))
    } else {
        Some((basename(first), &argv[1..]))
    }
}

#[derive(Default)]
struct AntigravityArgs<'a> {
    subcommand: Option<&'a str>,
    print: bool,
    interactive: bool,
    hub: bool,
    desktop_type: bool,
}

fn parse_antigravity(argv: &[String]) -> AntigravityArgs<'_> {
    let mut out = AntigravityArgs::default();
    let args = argv.get(1..).unwrap_or(&[]);
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some((flag, inline)) = split_flag(arg) {
            if flag == "type" {
                out.desktop_type = true;
            }
            if flag == "hub" {
                out.hub = true;
            }
            if matches!(flag, "i" | "prompt-interactive") {
                out.interactive = true;
            }
            if matches!(flag, "p" | "print" | "prompt") {
                out.print = true;
            }
            if inline.is_none() && ANTIGRAVITY_VALUE_FLAGS.contains(&flag) {
                i += 1;
            }
        } else if out.subcommand.is_none() {
            out.subcommand = Some(arg);
        }
        i += 1;
    }
    out
}

#[derive(Default)]
struct DshArgs {
    one_shot: bool,
    machinery: bool,
}

fn parse_dsh_native(args: &[String]) -> DshArgs {
    let mut out = DshArgs::default();
    let mut profile = args
        .first()
        .map(String::as_str)
        .filter(|a| !a.starts_with('-'));
    let mut i = usize::from(profile.is_some());
    if profile == Some("plugin") {
        return DshArgs {
            machinery: true,
            ..out
        };
    }
    while i < args.len() {
        let arg = args[i].as_str();
        let Some((flag, inline)) = split_flag(arg) else {
            break;
        };
        let val = inline.or_else(|| args.get(i + 1).map(String::as_str));
        if flag == "profile" {
            profile = val;
        }
        if inline.is_none() && DSH_VALUE_FLAGS.contains(&flag) {
            i += 1;
        }
        i += 1;
    }
    match profile {
        Some("headless") => out.one_shot = true,
        Some("web") => out.machinery = true,
        _ => {}
    }
    out
}

fn parse_dst(args: &[String]) -> DshArgs {
    match args.first().map(String::as_str) {
        Some("run" | "-p" | "--print") => DshArgs {
            one_shot: true,
            machinery: false,
        },
        Some("dsh") => parse_dsh_native(&args[1..]),
        Some(w) if DST_MACHINERY.contains(&w) => DshArgs {
            one_shot: false,
            machinery: true,
        },
        _ => DshArgs::default(),
    }
}

fn parse_dsh(argv: &[String]) -> DshArgs {
    let Some((prog, args)) = program_args(argv) else {
        return DshArgs::default();
    };
    if prog == "dsh" {
        parse_dsh_native(args)
    } else {
        parse_dst(args)
    }
}

/// Whether the process is an Electron helper child (`--type=renderer`, etc.)
/// of the Antigravity desktop editor.
pub fn is_desktop_editor_child(spec: &AgentSpec, argv: &[String]) -> bool {
    spec.kind == "antigravity" && parse_antigravity(argv).desktop_type
}

/// Whether the process hosts the pty of a Claude Code background session or
/// is Antigravity's shared local server: what runs under it is in no pane,
/// whatever Zellij variables it inherited.
pub fn is_session_host(spec: &AgentSpec, argv: &[String]) -> bool {
    match spec.kind {
        "claude" => claude_subcommand(spec, argv) == Some("bg-pty-host"),
        "antigravity" => matches!(
            parse_antigravity(argv).subcommand,
            Some("server" | "remote-control")
        ),
        _ => false,
    }
}

/// Whether an agent-looking process is machinery rather than a session: the
/// Claude Code daemon, its pty hosts, unclaimed spare workers, Antigravity's
/// server/subcommands/web hub/desktop editor helpers, or DSH web/CLI tools.
pub fn is_machinery(spec: &AgentSpec, argv: &[String], cwd: Option<&Path>) -> bool {
    match spec.kind {
        "claude" => match claude_subcommand(spec, argv) {
            Some(sub) if CLAUDE_MACHINERY.contains(&sub) => true,
            Some(CLAUDE_SPARE) => cwd.is_none_or(|c| c.ends_with("spare")),
            _ => false,
        },
        "antigravity" => {
            let parsed = parse_antigravity(argv);
            parsed.desktop_type
                || parsed.hub
                || (parsed.subcommand.is_some() && !parsed.interactive)
        }
        "dsh" => parse_dsh(argv).machinery,
        _ => false,
    }
}

/// Whether the process is a headless one-shot run (`claude -p`, `omp -p`,
/// `antigravity -p`/`--print`/`--prompt`, `dsh headless`, `dst -p`/`run`),
/// which answers one prompt and exits rather than running a session.
pub fn is_one_shot(spec: &AgentSpec, argv: &[String]) -> bool {
    match spec.kind {
        "claude" | "omp" => {
            // `argv[0]` may be retitled (`"claude bg-spare"`); the flags follow it.
            let mut words = argv
                .first()
                .into_iter()
                .flat_map(|a| a.split_whitespace())
                .skip(1)
                .chain(argv.iter().skip(1).map(String::as_str));
            words.any(|w| w == "-p" || w == "--print")
        }
        "antigravity" => parse_antigravity(argv).print,
        "dsh" => parse_dsh(argv).one_shot,
        _ => false,
    }
}

/// Whether the process is a Claude run allowed no tools at all
/// (`--tools=` or `--tools ""`): a helper some plugin drives over the SDK,
/// such as a memory observer, never a coding agent.
pub fn is_toolless(spec: &AgentSpec, argv: &[String]) -> bool {
    spec.kind == "claude"
        && argv.iter().enumerate().any(|(i, a)| {
            a == "--tools=" || (a == "--tools" && argv.get(i + 1).is_some_and(|v| v.is_empty()))
        })
}

/// Whether the agent is a background session of the Claude Code daemon. It
/// runs in no pane, whatever Zellij variables it inherited from the pane that
/// started the daemon.
pub fn is_detached(spec: &AgentSpec, argv: &[String]) -> bool {
    claude_subcommand(spec, argv) == Some(CLAUDE_SPARE)
}

/// Agent session ids are uuids or similar. Anything else (in particular a
/// leading `-`, which the agent would read as a flag) is refused, since ids
/// come from file names and file contents.
pub fn is_valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The resume command for `kind` and `session_id`, if the agent supports one
/// and the id is well formed.
pub fn resume_command(kind: &str, session_id: &str) -> Option<Vec<String>> {
    if !is_valid_session_id(session_id) {
        return None;
    }
    let template = spec(kind)?.resume?;
    Some(
        template
            .iter()
            .map(|part| part.replace("{id}", session_id))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn identifies_native_binaries() {
        assert_eq!(
            identify("claude", None, &argv(&["claude"])).unwrap().kind,
            "claude"
        );
        assert_eq!(
            identify(
                "2.1.3",
                Some("/home/u/.local/share/claude/versions/2.1.3"),
                &argv(&["claude", "--resume"])
            )
            .unwrap()
            .kind,
            "claude"
        );
        assert_eq!(
            identify("codex", Some("/usr/bin/codex"), &[]).unwrap().kind,
            "codex"
        );
        assert_eq!(
            identify("omp", Some("/home/u/.local/bin/omp"), &argv(&["omp"]))
                .unwrap()
                .kind,
            "omp"
        );
    }

    #[test]
    fn ignores_programs_executed_through_a_descriptor() {
        // Claude Code's sandbox runs each shell command as its own binary,
        // exec'd from fd 3: a command, not an agent.
        let exe = "/home/u/.local/share/mise/installs/claude/2.1.312/claude";
        let cmd = argv(&["/proc/self/fd/3", "/bin/bash", "-c", "sleep 5"]);
        assert!(identify("3", Some(exe), &cmd).is_none());
    }

    #[test]
    fn identifies_versioned_binaries_by_their_directory() {
        let exe = "/home/u/.local/share/claude/versions/2.1.3";
        assert_eq!(
            identify("2.1.3", Some(exe), &argv(&["2.1.3"]))
                .unwrap()
                .kind,
            "claude"
        );
        assert_eq!(
            identify("2.1.3", None, &argv(&[exe, "-c"])).unwrap().kind,
            "claude"
        );
        assert!(identify("2.1.3", Some("/opt/tool/versions/2.1.3"), &argv(&["2.1.3"])).is_none());
        assert!(identify("app", Some("/home/u/claude/bin/app"), &argv(&["app"])).is_none());
    }

    #[test]
    fn identifies_scripts_behind_interpreters() {
        let found = identify(
            "node",
            Some("/usr/bin/node"),
            &argv(&["node", "--no-warnings", "/opt/lib/bin/gemini"]),
        );
        assert_eq!(found.unwrap().kind, "gemini");
        let found = identify(
            "python3.12",
            None,
            &argv(&["python3.12", "/home/u/.local/bin/aider", "--model", "x"]),
        );
        assert_eq!(found.unwrap().kind, "aider");
    }

    #[test]
    fn ignores_unrelated_processes() {
        assert!(identify("node", None, &argv(&["node", "server.js"])).is_none());
        assert!(identify("vim", None, &argv(&["vim", "claude.md"])).is_none());
        assert!(identify("pip", None, &argv(&["pip"])).is_none());
    }

    #[test]
    fn one_shot_claude_runs_are_not_agents() {
        let claude = spec("claude").unwrap();
        assert!(is_one_shot(claude, &argv(&["claude", "-p", "hi"])));
        assert!(is_one_shot(
            claude,
            &argv(&["/opt/claude", "--model", "x", "--print"])
        ));
        assert!(is_one_shot(claude, &argv(&["claude bg-spare -p", "x"])));
        assert!(!is_one_shot(
            claude,
            &argv(&[
                "claude",
                "--output-format",
                "stream-json",
                "--input-format",
                "stream-json"
            ])
        ));
        assert!(!is_one_shot(claude, &argv(&["claude", "explain -p"])));
        assert!(!is_one_shot(claude, &argv(&["claude"])));
        assert!(!is_one_shot(
            spec("aider").unwrap(),
            &argv(&["aider", "-p"])
        ));
        let omp = spec("omp").unwrap();
        assert!(is_one_shot(omp, &argv(&["omp", "-p", "hi"])));
        assert!(is_one_shot(omp, &argv(&["omp", "--print", "hi"])));
        assert!(!is_one_shot(omp, &argv(&["omp", "--mode", "json"])));
    }

    #[test]
    fn knows_claude_machinery_in_flag_form_and_toolless_helpers() {
        let claude = spec("claude").unwrap();
        let bin = "/opt/claude/2.1.312/claude";
        // Claude Code 2.1.312 passes the pty host as a flag.
        let host = argv(&[
            bin,
            "--bg-pty-host",
            "/t/pty/a.sock",
            "181",
            "49",
            "--",
            bin,
        ]);
        assert!(is_machinery(claude, &host, None));
        assert!(is_session_host(claude, &host));
        assert!(is_session_host(
            claude,
            &argv(&["claude bg-pty-host", "--bg-pty-host", "x"])
        ));
        assert!(!is_session_host(claude, &argv(&[bin, "--session-id", "s"])));
        // An opening prompt is no subcommand.
        assert!(!is_machinery(claude, &argv(&[bin, "daemon crashes"]), None));
        assert!(is_machinery(claude, &argv(&[bin, "daemon", "run"]), None));
        assert!(is_mcp_server(&argv(&[bin, "mcp", "serve"])));
        assert!(is_mcp_server(&argv(&[
            "node",
            "/opt/bin/codex",
            "mcp-server"
        ])));
        assert!(!is_mcp_server(&argv(&[bin, "mcp is broken"])));
        assert!(!is_mcp_server(&argv(&["python3"])));
        let observer = argv(&[
            bin,
            "--output-format",
            "stream-json",
            "--input-format",
            "stream-json",
            "--tools=",
            "--setting-sources=",
        ]);
        assert!(is_toolless(claude, &observer));
        assert!(is_toolless(claude, &argv(&[bin, "--tools", ""])));
        assert!(!is_toolless(claude, &argv(&[bin, "--tools", "Bash,Read"])));
        assert!(!is_toolless(claude, &argv(&[bin, "--tools=Bash"])));
        assert!(!is_toolless(
            spec("codex").unwrap(),
            &argv(&["codex", "--tools="])
        ));
    }

    #[test]
    fn builds_resume_commands() {
        assert_eq!(
            resume_command("claude", "abc").unwrap(),
            argv(&["claude", "--resume", "abc"])
        );
        assert_eq!(
            resume_command("codex", "r1").unwrap(),
            argv(&["codex", "resume", "r1"])
        );
        assert_eq!(
            resume_command("omp", "01a2abee-5447-765f-9311-80b00a88de57").unwrap(),
            argv(&["omp", "--resume", "01a2abee-5447-765f-9311-80b00a88de57"])
        );
        assert!(resume_command("aider", "x").is_none());
    }

    #[test]
    fn refuses_session_ids_that_could_be_flags() {
        for bad in [
            "--dangerously-skip-permissions",
            "-r",
            "",
            "a b",
            "a;b",
            "../x",
        ] {
            assert!(resume_command("claude", bad).is_none(), "accepted {bad:?}");
        }
        assert!(resume_command("codex", "0196a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b").is_some());
    }

    #[test]
    fn identifies_dsh_and_antigravity() {
        let dst = identify(
            "dsh-tui",
            Some("/home/u/.local/share/mise/installs/node/26.11.1/bin/node"),
            &argv(&["node", "/home/u/.cache/.bun/bin/dst", "--", "fix"]),
        )
        .unwrap();
        assert_eq!(dst.kind, "dsh");
        assert!(is_script_launcher(
            "dsh-tui",
            &argv(&["node", "/home/u/.cache/.bun/bin/dst", "--", "fix"])
        ));

        let host_entry = identify(
            "dsh-tui",
            Some("/home/u/.local/share/mise/installs/node/26.11.1/bin/node"),
            &argv(&[
                "/home/u/.local/share/mise/installs/node/26.11.1/bin/node",
                "/home/u/.dsh/profiles/dsh-tui/node_modules/@deepseek-harness-tui/dsh-tui/lib/bundle/dsh-adapter/host-entry.js",
                "--",
                "fix",
            ]),
        )
        .unwrap();
        assert_eq!(host_entry.kind, "dsh");

        let dsh = identify(
            "node",
            Some("/usr/bin/node"),
            &argv(&["node", "/home/u/.cache/.bun/bin/dsh", "tui"]),
        )
        .unwrap();
        assert_eq!(dsh.kind, "dsh");

        // Debian's `/usr/bin/dsh` (distributed shell) is not an agent.
        assert!(identify(
            "dsh",
            Some("/usr/bin/dsh"),
            &argv(&["/usr/bin/dsh", "-i", "-c", "-g", "prod", "--", "/bin/sh"]),
        )
        .is_none());
        assert!(identify("dsh", None, &argv(&["dsh", "tui"])).is_none());

        let ag = identify(
            "antigravity",
            Some("/home/u/.local/bin/antigravity"),
            &argv(&["antigravity", "--model", "x", "-i", "hi"]),
        )
        .unwrap();
        assert_eq!(ag.kind, "antigravity");
        assert!(identify(
            "exe",
            Some("/home/u/.local/bin/antigravity"),
            &argv(&["/home/u/.local/bin/antigravity"]),
        )
        .is_none());
        assert!(resume_command("dsh", "s1").is_none());
        assert!(resume_command("antigravity", "c1").is_none());
    }

    #[test]
    fn one_shot_antigravity_and_dsh_runs_are_not_agents() {
        let ag = spec("antigravity").unwrap();
        for cmd in [
            &["antigravity", "-p", "hi"][..],
            &["antigravity", "--print", "hi"],
            &["antigravity", "--prompt", "hi"],
            &["antigravity", "--model=x", "-p", "hi"],
            &["antigravity", "--model", "x", "--print=hi"],
            &["antigravity", "--add-dir", "/w", "-p", "hi"],
        ] {
            assert!(is_one_shot(ag, &argv(cmd)), "{cmd:?}");
        }
        for cmd in [
            &["antigravity"][..],
            &["antigravity", "--model", "x", "-i", "server is down"],
            &["antigravity", "--model", "-p", "-i", "-p"],
            &["antigravity", "--conversation", "c1"],
            &["antigravity", "-r", "c1"],
            &["antigravity", "--resume", "c1"],
        ] {
            assert!(!is_one_shot(ag, &argv(cmd)), "{cmd:?}");
        }

        let dsh = spec("dsh").unwrap();
        for cmd in [
            &["node", "/opt/bin/dsh", "headless", "run tests"][..],
            &[
                "node",
                "/opt/bin/dsh",
                "headless",
                "--patch",
                "./x.yml",
                "hi",
            ],
            &["node", "/opt/bin/dsh", "--profile", "headless", "run"],
            &["node", "/opt/bin/dsh", "--profile=headless", "run"],
            &["node", "/opt/bin/dsh", "--patch=x", "--profile", "headless"],
            &["node", "/opt/bin/dst", "-p", "fix bug"],
            &["node", "/opt/bin/dst", "--print", "fix bug"],
            &["node", "/opt/bin/dst", "run", "fix bug"],
            &["node", "/opt/bin/dst", "dsh", "headless", "fix"],
            &["dst", "run", "fix"],
        ] {
            assert!(is_one_shot(dsh, &argv(cmd)), "{cmd:?}");
        }
        assert!(!is_one_shot(dsh, &[]));
        for cmd in [
            &["node", "/opt/bin/dst", "--", "run"][..],
            &["node", "/opt/bin/dst", "--", "headless run fails"],
            &[
                "node",
                "/opt/bin/dst",
                "--backend",
                "claude",
                "run",
                "tests",
            ],
            &["node", "/opt/bin/dst", "-c", "-p"],
            &["node", "/opt/bin/dsh", "tui", "--", "headless"],
            &["node", "/opt/bin/dsh", "--profile", "tui", "headless"],
            &[
                "node",
                "/opt/bin/dsh",
                "--profile",
                "tui",
                "--patch",
                "./headless.yml",
            ],
            &["node", "/opt/bin/dst", "--resume", "s1"],
        ] {
            assert!(!is_one_shot(dsh, &argv(cmd)), "{cmd:?}");
        }
    }

    #[test]
    fn skips_antigravity_server_subcommands_and_desktop_editor() {
        let ag = spec("antigravity").unwrap();
        for cmd in [
            &["antigravity", "server", "run"][..],
            &["antigravity", "server", "start"],
            &["antigravity", "--add-dir", "/w", "server", "run"],
            &["antigravity", "remote-control", "start"],
        ] {
            assert!(is_machinery(ag, &argv(cmd), None), "{cmd:?}");
            assert!(is_session_host(ag, &argv(cmd)), "{cmd:?}");
        }
        for cmd in [
            &["antigravity", "acp"][..],
            &["antigravity", "acp", "--worker"],
            &["antigravity", "mcp", "list"],
            &["antigravity", "mic-serve"],
            &["antigravity", "agentview"],
            &["antigravity", "conversations", "list"],
            &["antigravity", "login"],
            &["antigravity", "usage"],
            &["antigravity", "--hub"],
            &["antigravity", "--hub", "--hub-port", "8080"],
            &["antigravity", "--expose-gc", "server.js"],
            &[
                "/usr/share/antigravity/antigravity",
                "/usr/share/antigravity/resources/app/out/jsonServerMain",
                "--node-ipc",
            ],
        ] {
            assert!(is_machinery(ag, &argv(cmd), None), "{cmd:?}");
            assert!(!is_session_host(ag, &argv(cmd)), "{cmd:?}");
        }
        for cmd in [
            &["antigravity", "--type=renderer"][..],
            &["antigravity", "/w/proj", "--type=gpu-process"],
            &["antigravity", "--type", "zygote"],
        ] {
            assert!(is_machinery(ag, &argv(cmd), None), "{cmd:?}");
            assert!(is_desktop_editor_child(ag, &argv(cmd)), "{cmd:?}");
        }
        for cmd in [
            &["antigravity", "--model", "x", "-i", "server is down"][..],
            &["antigravity", "--new-flag", "v", "-i", "x"],
            &[
                "antigravity",
                "--gemini_dir",
                "/tmp/g",
                "--app_data_dir",
                "/tmp/a",
            ],
            &["antigravity", "-i", "fix --type=renderer"],
            &["antigravity", "-i", "check --hub"],
        ] {
            assert!(!is_machinery(ag, &argv(cmd), None), "{cmd:?}");
            assert!(!is_session_host(ag, &argv(cmd)), "{cmd:?}");
            assert!(!is_desktop_editor_child(ag, &argv(cmd)), "{cmd:?}");
        }

        let dsh = spec("dsh").unwrap();
        for cmd in [
            &["node", "/opt/bin/dsh", "plugin", "--profile", "tui", "list"][..],
            &["node", "/opt/bin/dsh", "web"],
            &["node", "/opt/bin/dsh", "--profile", "web"],
            &["node", "/opt/bin/dst", "dsh", "web"],
            &["node", "/opt/bin/dst", "cli", "session", "list"],
            &["node", "/opt/bin/dst", "doctor"],
            &["node", "/opt/bin/dst", "safe"],
            &["node", "/opt/bin/dst", "session", "list"],
            &["node", "/opt/bin/dst", "models", "list"],
            &["node", "/opt/bin/dst", "skills", "list"],
            &["node", "/opt/bin/dst", "auth", "status"],
            &["node", "/opt/bin/dst", "capabilities"],
        ] {
            assert!(is_machinery(dsh, &argv(cmd), None), "{cmd:?}");
        }
        for cmd in [
            &["node", "/opt/bin/dst", "--", "cli doctor"][..],
            &["node", "/opt/bin/dst", "--backend", "dsh", "safe"],
            &["node", "/opt/bin/dsh", "--profile", "tui", "web"],
        ] {
            assert!(!is_machinery(dsh, &argv(cmd), None), "{cmd:?}");
        }
    }
}
