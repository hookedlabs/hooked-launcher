//! Effects: commands in the service's checkout, the service's HTTP API, the service manager.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::Value;

/// hooked's deploy/npm-deps.sh as of this build of the launcher (a copy, scripts/npm-deps.sh),
/// for a branch that predates the script: it still gets the stamp rule deploy/service-run.sh
/// applies. A branch that has the script runs its own (`checkout_script`).
pub const NPM_DEPS: &str = include_str!("../scripts/npm-deps.sh");
pub const NPM_DEPS_PATH: &str = "deploy/npm-deps.sh";

/// hooked's desktop/scripts/install-app as of this build of the launcher (a copy,
/// scripts/install-app), for a branch that predates the script: it still gets its desktop app
/// installed. A branch that has the script runs its own (`checkout_script`).
pub const INSTALL_APP: &str = include_str!("../scripts/install-app");
pub const INSTALL_APP_PATH: &str = "desktop/scripts/install-app";

/// A script fed on stdin (`bash -s`), as the checkout has it, else this build's copy. Only a
/// script wrapped in `main "$@"` is taken from the checkout: fed on stdin, bash runs each line as it
/// reads it, and a command reading stdin would swallow the rest of an unwrapped one.
pub fn checkout_script(repo: &Path, path: &str, embedded: &'static str) -> String {
    std::fs::read_to_string(repo.join(path))
        .ok()
        .filter(|s| path != INSTALL_APP_PATH || runs_once_fully_read(s))
        .unwrap_or_else(|| embedded.to_string())
}

fn runs_once_fully_read(script: &str) -> bool {
    script.trim_end().ends_with("\nmain \"$@\"")
}

/// The service manager, as hooked's service-* tasks know it: launchd on macOS (the job
/// `com.hooked.dashboard`), systemd --user on Linux (the unit `hooked-dashboard`).
const MACOS: bool = cfg!(target_os = "macos");

/// `HOOKED_SERVICE_LABEL` wins, as in hooked's `mise run service-restart`: a service installed
/// another way than `mise run service-install` (e.g. home-manager) has its own label, or unit name.
fn service_label() -> String {
    std::env::var("HOOKED_SERVICE_LABEL").unwrap_or_else(|_| default_label(MACOS).into())
}

fn default_label(macos: bool) -> &'static str {
    if macos {
        "com.hooked.dashboard"
    } else {
        "hooked-dashboard"
    }
}

/// Whether a switch also updates the desktop app. Absent, nobody uses it here: no Rust and Zig
/// toolchain, nor a 5 GB build, is imposed for it. Its old "hooked (Rune).app" name does not count;
/// `mise run desktop` migrates it. macOS only: hooked has no recipe that installs the app on Linux,
/// where it updates itself from the `edge` pre-release.
pub fn desktop_app_installed() -> bool {
    MACOS && Path::new("/Applications/hooked.app").exists()
}

/// The checkout the service runs from. `HOOKED_REPO` wins; otherwise the working directory of the
/// service's launchd job or systemd unit (`mise run service-install` sets it to the checkout).
/// Neither: an empty path, on which the first git read fails and says so.
pub fn repo() -> PathBuf {
    if let Ok(p) = std::env::var("HOOKED_REPO") {
        return p.into();
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let argv = working_dir_argv(MACOS, &home, &service_label());
    // Not the login environment, which takes seconds to resolve: this runs at startup.
    Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or_default()
}

/// The command that prints the service's working directory. launchd: the job's plist, where
/// `mise run service-install` writes it (the system plutil). systemd: `systemctl show`, which also
/// sees a unit installed elsewhere (home-manager), and prints nothing for a unit without one.
fn working_dir_argv(macos: bool, home: &Path, label: &str) -> Vec<String> {
    if macos {
        let plist = home.join(format!("Library/LaunchAgents/{label}.plist"));
        let plist = plist.to_string_lossy().into_owned();
        [
            "/usr/bin/plutil",
            "-extract",
            "WorkingDirectory",
            "raw",
            "-o",
            "-",
            &plist,
        ]
        .map(String::from)
        .to_vec()
    } else {
        [
            "systemctl",
            "--user",
            "show",
            "-p",
            "WorkingDirectory",
            "--value",
            label,
        ]
        .map(String::from)
        .to_vec()
    }
}

/// A hooked checkout for the tests that need hooked's own files (its `EXTENSION_API`, its
/// fixtures): `HOOKED_CHECKOUT`, else `../hooked` next to this repository.
#[cfg(test)]
pub fn test_checkout() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::var_os("HOOKED_CHECKOUT")
        .map(|p| here.join(p))
        .unwrap_or_else(|| here.join("../hooked"));
    assert!(
        dir.join("server/extensions.js").is_file(),
        "no hooked checkout at {} (set HOOKED_CHECKOUT)",
        dir.display()
    );
    dir
}

/// The login shell's environment, resolved once. Started from the Finder or a desktop entry, the
/// app gets the service manager's bare PATH: no mise, node or npm. Same probe as `loginEnv()` in
/// hooked's server/agent.js.
fn login_env() -> &'static HashMap<String, String> {
    static ENV: OnceLock<HashMap<String, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        let mut env: HashMap<String, String> = std::env::vars().collect();
        env.extend(probe_login_env().unwrap_or_default());
        env.retain(|k, _| {
            !matches!(k.as_str(), "PWD" | "OLDPWD" | "SHLVL" | "_")
                && !k.starts_with("TMUX")
                && !k.starts_with("__MISE_")
        });
        env
    })
}

fn probe_login_env() -> Option<HashMap<String, String>> {
    const SENTINEL: &str = "__HOOKED_LAUNCHER_ENV__";
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut child = Command::new(shell)
        .args(["-l", "-i", "-c", &format!("printf '{SENTINEL}\\0'; env -0")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Its own process group, so the deadline below also kills what the profile started.
        .process_group(0)
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        out
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().ok()?.is_none() {
        if Instant::now() > deadline {
            // SAFETY: plain syscall on the group this probe leads.
            unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = String::from_utf8_lossy(&reader.join().ok()?).into_owned();
    let block = out.split_once(&format!("{SENTINEL}\0"))?.1;
    let env: HashMap<String, String> = block
        .split('\0')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    env.contains_key("PATH").then_some(env)
}

/// A command run in `repo`, with the login environment. Appends the command line and its output
/// to `log`; returns stdout, or a one-line error.
pub fn run(
    log: &mut String,
    repo: &Path,
    argv: &[&str],
    envs: &[(&str, &str)],
    input: Option<&str>,
) -> Result<String, String> {
    log.push_str(&format!("$ {}\n", argv.join(" ")));
    let mut child = Command::new(argv[0])
        .args(&argv[1..])
        .current_dir(repo)
        .env_clear()
        .envs(login_env())
        .envs(envs.iter().copied())
        // A fetch must fail rather than wait on a credential prompt nobody sees.
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            log.push_str(&format!("{e}\n"));
            format!("{}: {e}", argv[0])
        })?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    log.push_str(&stdout);
    log.push_str(&String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(stdout)
    } else {
        Err(format!("`{}` failed ({})", argv.join(" "), out.status))
    }
}

pub fn git(log: &mut String, repo: &Path, args: &[&str]) -> Result<String, String> {
    let argv: Vec<&str> = std::iter::once("git").chain(args.iter().copied()).collect();
    run(log, repo, &argv, &[], None)
}

/// A git read whose output is all that matters.
pub fn query(repo: &Path, args: &[&str]) -> Result<String, String> {
    git(&mut String::new(), repo, args)
}

pub fn base_url() -> String {
    std::env::var("HOOKED_URL").unwrap_or_else(|_| "http://localhost:4123".into())
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_global(Some(timeout))
        .proxy(None)
        .build()
        .into()
}

pub fn get_json(path: &str, timeout: Duration) -> Result<Value, String> {
    agent(timeout)
        .get(&format!("{}{path}", base_url()))
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())
}

pub fn post_json(path: &str, body: &Value, timeout: Duration) -> Result<Value, String> {
    post_json_to(&base_url(), path, body, timeout)
}

fn post_json_to(base: &str, path: &str, body: &Value, timeout: Duration) -> Result<Value, String> {
    agent(timeout)
        .post(&format!("{base}{path}"))
        .send_json(body)
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())
}

/// Restarts the service the way hooked's `mise run service-restart` does.
pub fn restart_service(log: &mut String, repo: &Path) -> Result<(), String> {
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    let argv = restart_argv(MACOS, uid, &service_label());
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    run(log, repo, &argv, &[], None).map(drop)
}

fn restart_argv(macos: bool, uid: u32, label: &str) -> Vec<String> {
    if macos {
        let target = format!("gui/{uid}/{label}");
        ["launchctl", "kickstart", "-k", &target]
            .map(String::from)
            .to_vec()
    } else {
        ["systemctl", "--user", "restart", label]
            .map(String::from)
            .to_vec()
    }
}

/// Waits for the service's session list to answer, which needs the whole back end up.
pub fn wait_reachable(within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if get_json("/api/sessions", Duration::from_secs(5)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One HTTP exchange on a local port: returns the base URL, and the request as received.
    fn serve_once(status: &str, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let status = status.to_string();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            // Headers, then as many body bytes as Content-Length says.
            loop {
                let n = stream.read(&mut buf).unwrap();
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req);
                if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                    let len = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if rest.len() >= len {
                        break;
                    }
                }
            }
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
            String::from_utf8_lossy(&req).into_owned()
        });
        (base, handle)
    }

    #[test]
    fn post_json_sends_the_body_and_reads_the_answer() {
        let (base, server) = serve_once("200 OK", r#"{"api":1,"extensions":[]}"#);
        let body = serde_json::json!({ "id": "hello" });
        let answer = post_json_to(
            &base,
            "/api/extensions/reload",
            &body,
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(answer["api"], 1);
        let req = server.join().unwrap();
        assert!(
            req.starts_with("POST /api/extensions/reload HTTP/1.1"),
            "{req}"
        );
        let sent: Value = serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(sent, body);
    }

    #[test]
    fn post_json_fails_on_an_error_status() {
        let (base, server) = serve_once("400 Bad Request", r#"{"error":"invalid extension id"}"#);
        let r = post_json_to(
            &base,
            "/api/extensions/reload",
            &serde_json::json!({}),
            Duration::from_secs(5),
        );
        assert!(r.unwrap_err().contains("400"));
        server.join().unwrap();
    }

    #[test]
    fn install_app_parses_when_fed_on_stdin() {
        let mut child = Command::new("bash")
            .args(["-n", "-s"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(INSTALL_APP.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Fed on stdin, bash runs each line as it reads it: a command reading stdin would swallow the
    /// rest of the script. Wrapped in `main`, the whole script is read before anything runs.
    #[test]
    fn the_service_manager_is_hooked_s() {
        assert_eq!(default_label(true), "com.hooked.dashboard");
        assert_eq!(default_label(false), "hooked-dashboard");
        assert_eq!(
            restart_argv(true, 501, "com.hooked.dashboard"),
            [
                "launchctl",
                "kickstart",
                "-k",
                "gui/501/com.hooked.dashboard"
            ]
        );
        assert_eq!(
            restart_argv(false, 1000, "hooked-dashboard"),
            ["systemctl", "--user", "restart", "hooked-dashboard"]
        );
        let home = Path::new("/home/me");
        assert_eq!(
            working_dir_argv(false, home, "hooked-dashboard"),
            [
                "systemctl",
                "--user",
                "show",
                "-p",
                "WorkingDirectory",
                "--value",
                "hooked-dashboard"
            ]
        );
        assert_eq!(
            working_dir_argv(true, home, "com.hooked.dashboard")
                .last()
                .unwrap(),
            "/home/me/Library/LaunchAgents/com.hooked.dashboard.plist"
        );
    }

    #[test]
    fn install_app_runs_only_once_fully_read() {
        assert!(runs_once_fully_read(INSTALL_APP));
    }

    #[test]
    fn a_checkout_script_wins_over_the_embedded_copy() {
        let repo = std::env::temp_dir().join(format!("launcher-scripts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&repo);
        // Neither script in the checkout: the embedded copies.
        std::fs::create_dir_all(&repo).unwrap();
        assert_eq!(checkout_script(&repo, NPM_DEPS_PATH, NPM_DEPS), NPM_DEPS);
        assert_eq!(
            checkout_script(&repo, INSTALL_APP_PATH, INSTALL_APP),
            INSTALL_APP
        );
        std::fs::create_dir_all(repo.join("deploy")).unwrap();
        std::fs::create_dir_all(repo.join("desktop/scripts")).unwrap();
        std::fs::write(repo.join(NPM_DEPS_PATH), "echo deps\n").unwrap();
        assert_eq!(
            checkout_script(&repo, NPM_DEPS_PATH, NPM_DEPS),
            "echo deps\n"
        );
        // An install-app not wrapped in `main` cannot be fed on stdin: the embedded copy.
        std::fs::write(repo.join(INSTALL_APP_PATH), "echo app\n").unwrap();
        assert_eq!(
            checkout_script(&repo, INSTALL_APP_PATH, INSTALL_APP),
            INSTALL_APP
        );
        let wrapped = "main() { echo app; }\nmain \"$@\"\n";
        std::fs::write(repo.join(INSTALL_APP_PATH), wrapped).unwrap();
        assert_eq!(
            checkout_script(&repo, INSTALL_APP_PATH, INSTALL_APP),
            wrapped
        );
        let _ = std::fs::remove_dir_all(&repo);
    }

    /// The embedded copies are hooked's scripts: they only serve branches that lack them, but
    /// should still run the current ones. Comments aside: rewording one in hooked changes nothing
    /// a run does.
    #[test]
    fn the_embedded_scripts_are_hooked_s() {
        let code = |s: &str| -> Vec<String> {
            s.lines()
                .filter(|l| !l.trim_start().starts_with('#'))
                .map(str::to_string)
                .collect()
        };
        let hooked = test_checkout();
        for (path, embedded) in [(NPM_DEPS_PATH, NPM_DEPS), (INSTALL_APP_PATH, INSTALL_APP)] {
            let theirs = std::fs::read_to_string(hooked.join(path)).unwrap();
            assert!(
                code(&theirs) == code(embedded),
                "scripts/ holds an old copy of hooked's {path}: copy it again"
            );
        }
    }
}
