//! Downloading with `curl` (`docs/en/specs/distribution.md`, "Downloads").
//! On Windows, cuno runs Windows' own `curl.exe`, which verifies TLS
//! against the Windows certificate store and follows the proxy variables,
//! so nothing has to be configured. Elsewhere, it runs the `curl` on `PATH`.

use std::path::{Path, PathBuf};
use std::process::Command;

use cuno_core::{Env, HostOs};

use crate::FetchError;

/// What cuno asks of the network, for its self-update and, later, its
/// dependencies. The binary always uses [`Curl`]; tests serve files instead.
///
/// An implementation is `Sync`: a download runs on its own thread while the
/// calling thread shows its progress by reading how much of `to` has been
/// written so far (`docs/en/specs/dependencies.md`, "Fetching and the
/// cache").
pub trait Fetch: Sync {
    /// Where `url` redirects to, without following it: `None` when it does
    /// not redirect.
    fn redirect(&self, url: &str) -> Result<Option<String>, FetchError>;
    /// Writes what `url` serves to `to` as it arrives, following redirects,
    /// so the progress line can show how much has been written.
    fn download(&self, url: &str, to: &Path) -> Result<(), FetchError>;
}

/// A `curl` to run, with the environment cuno was given.
pub struct Curl {
    /// The program, by its location.
    pub(crate) program: PathBuf,
    /// The system it was found on, which decides the help when it cannot
    /// start.
    pub(crate) host: HostOs,
    /// The environment it runs with, `PATH` and the proxy variables among
    /// it.
    pub(crate) env: Env,
    /// The protocols curl may start with, as `--proto` takes them: `=https`;
    /// `file` too for a dependency's archive ([`Curl::allowing_files`]);
    /// and more only in tests, which serve a local `http://`.
    pub(crate) protocols: String,
    /// The protocols a redirect may lead to, as `--proto-redir` takes them:
    /// `=https` whatever a URL may start with, so that a server cannot
    /// send curl to a file on this machine.
    pub(crate) redirect_protocols: String,
    /// In seconds, how long a connection may take, and how long a transfer
    /// may stay below one byte a second, before curl gives up. It is 30, and
    /// lower only in tests, which would otherwise wait that long for a server
    /// that never responds.
    pub(crate) stall_seconds: u32,
}

impl Curl {
    /// The same curl, also allowed `file://`: for a dependency's archive,
    /// which may be a local or shared file (`docs/en/specs/dependencies.md`,
    /// "Writing `[dependencies]`"). Its SHA-256 is checked either way.
    /// `redirect_protocols` is left as it is, so a redirect never leads to
    /// a file.
    pub fn allowing_files(self) -> Curl {
        Curl {
            protocols: format!("{},file", self.protocols),
            ..self
        }
    }
}

/// The stall limit cuno runs curl with. The whole download has no limit,
/// so a large one that is slow but moving is not stopped. See
/// docs/en/specs/distribution.md, "Downloads". `install.ps1` gives curl
/// the same limit, and `the_installer_runs_curl_as_cuno_does` checks that
/// it does.
const STALL_SECONDS: u32 = 30;

impl Curl {
    /// The curl to run on `host`: on Windows, Windows' own `curl.exe` under
    /// `SystemRoot`, else the first `curl.exe` in an absolute directory of
    /// `PATH`; elsewhere, the first runnable `curl` in an absolute directory
    /// of `PATH` (see `HostOs::can_run`).
    pub fn find(env: &Env, host: HostOs) -> Result<Curl, FetchError> {
        let (name, system, missing) = match host {
            HostOs::Windows => (
                "curl.exe",
                env.set_value("SystemRoot")
                    .map(|root| Path::new(root).join(r"System32\curl.exe")),
                "no curl.exe in System32 or on PATH",
            ),
            // Any other system runs the `curl` on `PATH`, as Linux does.
            HostOs::Linux | HostOs::Macos | HostOs::Other(_) => ("curl", None, "no curl on PATH"),
        };
        let program = system
            .filter(|candidate| host.can_run(candidate))
            .or_else(|| env.find_program(&[name], host))
            .ok_or(FetchError::NoCurl {
                reason: missing.to_owned(),
                host,
            })?;
        Ok(Curl {
            program,
            host,
            env: env.clone(),
            protocols: "=https".to_owned(),
            redirect_protocols: "=https".to_owned(),
            stall_seconds: STALL_SECONDS,
        })
    }

    /// Runs curl with `args`, ending in the URL, and returns its stdout.
    /// `-q` keeps the user's `.curlrc` out (`docs/en/specs/distribution.md`,
    /// "Downloads"); curl reads it only as its first argument, so it stays
    /// first whatever is added.
    /// `-f` makes an HTTP error a failure rather than a page saved as the
    /// file; `-sS` keeps the progress meter out and the error in.
    fn run(&self, args: &[&str], url: &str) -> Result<String, FetchError> {
        let stall = self.stall_seconds.to_string();
        let output = Command::new(&self.program)
            .args([
                "-q",
                "-fsS",
                "--proto",
                &self.protocols,
                "--proto-redir",
                &self.redirect_protocols,
            ])
            .args(["--connect-timeout", &stall])
            .args(["--speed-limit", "1", "--speed-time", &stall])
            .args(args)
            .arg(url)
            .env_clear()
            .envs(self.env.vars())
            .output()
            .map_err(|e| FetchError::NoCurl {
                reason: format!("{}: {e}", self.program.display()),
                host: self.host,
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let lines: Vec<&str> = stderr
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            // curl's own `curl: (N) …` line, which carries the reason.
            let reason = lines
                .iter()
                .rev()
                .find(|l| l.starts_with("curl: ("))
                .or(lines.last())
                .copied()
                .unwrap_or("curl failed with no message")
                .to_owned();
            return Err(FetchError::Download {
                url: url.to_owned(),
                reason,
            });
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

impl Fetch for Curl {
    /// The `Location` of a `HEAD` request. It is read from the headers
    /// rather than with `-w '%{url_effective}'`, which some curl builds (Git
    /// for Windows' 8.8.0) fail with error 43.
    fn redirect(&self, url: &str) -> Result<Option<String>, FetchError> {
        let headers = self.run(&["-I"], url)?;
        Ok(location(&headers))
    }

    fn download(&self, url: &str, to: &Path) -> Result<(), FetchError> {
        let to = to.to_string_lossy();
        self.run(&["-L", "-o", &to], url).map(|_| ())
    }
}

/// The last `Location` header in `headers`, as curl prints them.
fn location(headers: &str) -> Option<String> {
    headers
        .lines()
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("location")
                .then(|| value.trim().to_owned())
        })
        .rfind(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuno_core::NameCase;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// The system the tests run on, whose curl they run.
    const HOST: HostOs = if cfg!(windows) {
        HostOs::Windows
    } else {
        HostOs::Linux
    };

    /// The `Location` header, matched in any letter case, and the last of
    /// several when curl printed more than one response.
    ///
    /// Mutation: match the name case-sensitively, or take the first; this
    /// test fails.
    #[test]
    fn the_redirect_is_the_location_header() {
        let headers = "HTTP/1.1 302 Found\r\nlocation: https://a/tag/v0.1.0\r\nx: y\r\n\r\nHTTP/1.1 302 Found\r\nLocation:  https://a/tag/v0.2.0 \r\n\r\n";
        assert_eq!(location(headers).as_deref(), Some("https://a/tag/v0.2.0"));
        assert_eq!(
            location("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n"),
            None
        );
    }

    /// This machine's curl, allowed the local server's `http://` and files.
    fn local_curl() -> Curl {
        // The test's own environment, for the curl on this machine; no
        // proxy is asked for the local server.
        let env = Env::from_process().with("NO_PROXY", "127.0.0.1".into());
        Curl {
            protocols: "=https,http,file".to_owned(),
            redirect_protocols: "=https,http".to_owned(),
            stall_seconds: 1,
            ..Curl::find(&env, HOST).unwrap()
        }
    }

    /// A local HTTP server that responds to each request according to its
    /// path: `respond` returns the whole response. It records
    /// `"<METHOD> <path>"` of every request, and serves until the test ends.
    fn serve(respond: fn(&str) -> String) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut first = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let _ = reader.read_line(&mut first);
                // The rest of the request, up to the blank line.
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("").to_owned();
                let path = parts.next().unwrap_or("").to_owned();
                log.lock().unwrap().push(format!("{method} {path}"));
                let _ = stream.write_all(respond(&path).as_bytes());
            }
        });
        (base, seen)
    }

    fn response(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// The latest-release lookup asks with `HEAD` and reads the redirect
    /// without following it.
    ///
    /// Mutation: drop `-I`, or follow the redirect; this test fails.
    #[test]
    fn the_redirect_is_asked_with_head_and_not_followed() {
        let (base, seen) = serve(|path| match path {
            "/latest" => response("302 Found", "Location: /tag/v0.2.0\r\n", ""),
            _ => response("200 OK", "", "the tag's page"),
        });
        let to = local_curl().redirect(&format!("{base}/latest")).unwrap();
        assert_eq!(to.as_deref(), Some("/tag/v0.2.0"));
        assert_eq!(*seen.lock().unwrap(), ["HEAD /latest"]);
    }

    /// A download follows the redirect GitHub always returns for an asset,
    /// and saves the file it leads to.
    ///
    /// Mutation: drop `-L`, which saves the redirect's empty body; this test
    /// fails.
    #[test]
    fn a_download_follows_redirects() {
        let (base, _) = serve(|path| match path {
            "/asset.zip" => response("302 Found", "Location: /stored/asset.zip\r\n", ""),
            "/stored/asset.zip" => response("200 OK", "", "zip bytes"),
            _ => response("404 Not Found", "", "no"),
        });
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("asset.zip");
        local_curl()
            .download(&format!("{base}/asset.zip"), &to)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "zip bytes");
    }

    /// An HTTP error is a failure, not a page saved as the file: without
    /// `-f`, curl writes the 404 page and exits 0.
    ///
    /// Mutation: drop `-f`; this test fails.
    #[test]
    fn an_http_error_is_not_a_download() {
        let (base, _) = serve(|_| response("404 Not Found", "", "not found"));
        let dir = tempfile::tempdir().unwrap();
        let url = format!("{base}/missing.zip");
        match local_curl().download(&url, &dir.path().join("got.zip")) {
            Err(FetchError::Download { url: asked, reason }) => {
                assert_eq!(asked, url);
                assert!(reason.starts_with("curl: (22)"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// Only the protocols allowed are used: `http://` is refused by the
    /// curl cuno runs.
    ///
    /// Mutation: drop `--proto`; this test fails.
    #[test]
    fn only_https_is_used() {
        let (base, seen) = serve(|_| response("200 OK", "", "plain"));
        let curl = Curl {
            protocols: "=https".to_owned(),
            ..local_curl()
        };
        let dir = tempfile::tempdir().unwrap();
        let result = curl.download(&format!("{base}/x"), &dir.path().join("x"));
        assert!(
            matches!(result, Err(FetchError::Download { .. })),
            "{result:?}"
        );
        assert!(seen.lock().unwrap().is_empty());
    }

    /// When a server accepts the connection and then sends nothing, curl
    /// gives up rather than waiting forever. The tests' curl gives up after
    /// one second (`local_curl`), so this does not wait the 30 seconds
    /// cuno's does.
    ///
    /// Mutation: drop `--speed-limit` / `--speed-time`; this test fails
    /// (after its own limit).
    #[test]
    fn a_silent_server_is_given_up_on() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        // The connection is accepted and held open without a response, for
        // longer than the test waits.
        let held = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            std::thread::sleep(std::time::Duration::from_secs(30));
            drop(stream);
        });
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(local_curl().redirect(&url));
        });
        let got = result
            .recv_timeout(std::time::Duration::from_secs(15))
            .expect("curl still waiting after 15 s");
        assert!(matches!(got, Err(FetchError::Download { .. })), "{got:?}");
        drop(held);
    }

    /// Allowed to start at a file, curl is still not allowed to be
    /// redirected to one: a server cannot make cuno read this machine's
    /// files.
    ///
    /// Mutation: give `--proto-redir` the protocols `allowing_files`
    /// widens; this test fails.
    #[test]
    fn a_redirect_never_leads_to_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret.zip");
        std::fs::write(&secret, "secret").unwrap();
        // The server's responder is a plain function, so the redirect target
        // is read from a file that only this test writes.
        let place = std::env::temp_dir().join(REDIRECT_PLACE);
        std::fs::write(&place, format!("Location: {}\r\n", file_url(&secret))).unwrap();
        let (base, _) = serve(|_| {
            let place = std::env::temp_dir().join(REDIRECT_PLACE);
            let location = std::fs::read_to_string(place).unwrap_or_default();
            response("302 Found", &location, "")
        });
        let curl = Curl {
            protocols: "=https,http".to_owned(),
            ..local_curl()
        }
        .allowing_files();
        let to = dir.path().join("got.zip");
        let result = curl.download(&format!("{base}/asset.zip"), &to);
        let _ = std::fs::remove_file(&place);
        assert!(
            matches!(result, Err(FetchError::Download { .. })),
            "{result:?}"
        );
        assert_ne!(std::fs::read_to_string(&to).ok().as_deref(), Some("secret"));
    }

    /// Where `a_redirect_never_leads_to_a_file` tells its server the place
    /// to redirect to: named for this test alone.
    const REDIRECT_PLACE: &str = "cuno-fetch-test-a_redirect_never_leads_to_a_file";

    /// cuno's curl for a dependency starts with `https` or a file, and is
    /// redirected only to `https`.
    ///
    /// Mutation: widen the redirect protocols `find` sets, or let
    /// `allowing_files` add anything but `file`; this test fails.
    #[test]
    fn a_dependencys_curl_starts_at_a_file_and_is_redirected_to_https() {
        let Ok(curl) = Curl::find(&Env::from_process(), HOST) else {
            return;
        };
        let curl = curl.allowing_files();
        assert_eq!(
            (curl.protocols.as_str(), curl.redirect_protocols.as_str()),
            ("=https,file", "=https")
        );
    }

    /// `path` as a `file://` URL: `file:///C:/...` on Windows,
    /// `file:///tmp/...` elsewhere.
    fn file_url(path: &Path) -> String {
        let path = path.to_string_lossy().replace('\\', "/");
        format!("file:///{}", path.trim_start_matches('/'))
    }

    /// A URL that serves nothing is a download error naming that URL and
    /// curl's `curl: (N)` line. A curl that cannot start is reported apart
    /// from one that fails, and its error carries the system curl was looked
    /// for on, which decides the help.
    ///
    /// Mutations:
    /// - report another URL
    /// - take a line other than curl's
    /// - map a failed start to a download error
    /// - give the error another system
    ///
    /// Each makes this test fail.
    #[test]
    fn a_failed_download_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let missing = file_url(&dir.path().join("missing.txt"));
        match local_curl().download(&missing, &dir.path().join("x")) {
            Err(FetchError::Download { url, reason }) => {
                assert_eq!(url, missing);
                assert!(reason.starts_with("curl: (37)"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
        let absent = Curl {
            program: dir.path().join("no-curl.exe"),
            ..local_curl()
        };
        assert!(matches!(
            absent.download(&missing, &dir.path().join("x")),
            Err(FetchError::NoCurl { host: HOST, .. })
        ));
    }

    /// curl reads no configuration file: a `.curlrc` in `CURL_HOME` asking
    /// for another method changes nothing.
    ///
    /// Mutation: drop `-q`, or give it after another argument (curl reads
    /// it only first); this test fails.
    #[test]
    fn no_curlrc_is_read() {
        let (base, seen) = serve(|_| response("200 OK", "", "x"));
        let home = tempfile::tempdir().unwrap();
        for name in [".curlrc", "_curlrc"] {
            std::fs::write(home.path().join(name), "request = \"PUT\"\n").unwrap();
        }
        let mut curl = local_curl();
        curl.env = curl.env.with("CURL_HOME", home.path().into());
        let dir = tempfile::tempdir().unwrap();
        curl.download(&format!("{base}/x"), &dir.path().join("x"))
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), ["GET /x"]);
    }

    /// The curl cuno runs gives up after the spec's 30 seconds. The other
    /// tests run their curl with a lower limit, so this test is the one that
    /// checks the real value.
    ///
    /// Mutation: change `STALL_SECONDS`, or leave `stall_seconds` out of
    /// `Curl::find`; this test fails (the second does not compile).
    #[test]
    fn cunos_curl_gives_up_after_30_seconds() {
        let curl = Curl::find(&Env::from_process(), HOST).unwrap();
        assert_eq!(curl.stall_seconds, 30);
    }

    /// Windows' own curl comes first, then `PATH`; with neither, there is
    /// no curl.
    ///
    /// Mutation: search `PATH` first, or report a curl that is not there;
    /// this test fails.
    #[test]
    fn curl_is_windows_own_then_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("win");
        let user = dir.path().join("user");
        std::fs::create_dir_all(root.join("System32")).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(user.join("curl.exe"), "").unwrap();
        let env = |pairs: Vec<(&str, std::ffi::OsString)>| {
            Env::from_pairs(
                pairs.into_iter().map(|(k, v)| (k.into(), v)),
                NameCase::Insensitive,
            )
        };
        let path = std::env::join_paths([Path::new("."), &user]).unwrap();
        let found = |e: &Env| Curl::find(e, HostOs::Windows).map(|c| c.program);
        let both = env(vec![
            ("SystemRoot", root.clone().into()),
            ("PATH", path.clone()),
        ]);
        assert_eq!(found(&both), Ok(user.join("curl.exe")));
        std::fs::write(root.join(r"System32\curl.exe"), "").unwrap();
        assert_eq!(found(&both), Ok(root.join(r"System32\curl.exe")));
        let none = env(vec![
            ("SystemRoot", dir.path().join("nowhere").into()),
            ("PATH", ".".into()),
        ]);
        assert!(matches!(
            found(&none),
            Err(FetchError::NoCurl {
                host: HostOs::Windows,
                ..
            })
        ));
    }

    /// Off Windows, the first `curl` on `PATH` is taken, never Windows'
    /// location or a `curl.exe`. With none, the error says so and carries the
    /// system, which decides its help.
    ///
    /// Mutation: look for `curl.exe` or under `SystemRoot` for
    /// `HostOs::Linux`, take the last `curl` on `PATH`, or mark the error
    /// `HostOs::Windows`; this test fails.
    #[test]
    fn off_windows_curl_is_the_one_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("win");
        let exe_only = dir.path().join("exe");
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        for d in [&root.join("System32"), &exe_only, &first, &second] {
            std::fs::create_dir_all(d).unwrap();
        }
        // Where only a search for Windows' names would look.
        crate::tests::runnable_file(&root.join("System32").join("curl.exe"));
        crate::tests::runnable_file(&root.join("System32").join("curl"));
        crate::tests::runnable_file(&exe_only.join("curl.exe"));
        crate::tests::runnable_file(&first.join("curl"));
        crate::tests::runnable_file(&second.join("curl"));
        let env = |dirs: &[&PathBuf]| {
            Env::from_pairs(
                [
                    ("SystemRoot".into(), root.clone().into_os_string()),
                    ("PATH".into(), std::env::join_paths(dirs).unwrap()),
                ],
                NameCase::Sensitive,
            )
        };
        let found = |e: &Env| Curl::find(e, HostOs::Linux).map(|c| c.program);
        assert_eq!(
            found(&env(&[&exe_only, &first, &second])),
            Ok(first.join("curl"))
        );
        let none = found(&env(&[&exe_only]));
        assert_eq!(
            none,
            Err(FetchError::NoCurl {
                reason: "no curl on PATH".to_owned(),
                host: HostOs::Linux,
            })
        );
        assert_eq!(
            none.unwrap_err().to_string(),
            "cannot run curl: no curl on PATH"
        );
    }

    /// Off Windows, a `curl` on `PATH` without the execute permission does
    /// not hide a runnable one after it, and on its own is not found as a
    /// curl.
    ///
    /// Mutation: take any file named `curl`, dropping the execute check in
    /// `HostOs::can_run`; this test fails on Linux (Windows has no such
    /// permission).
    #[cfg(unix)]
    #[test]
    fn a_curl_that_cannot_run_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain");
        let real = dir.path().join("real");
        for d in [&plain, &real] {
            std::fs::create_dir(d).unwrap();
        }
        std::fs::write(plain.join("curl"), "").unwrap();
        crate::tests::runnable_file(&real.join("curl"));
        let env = |dirs: &[&PathBuf]| {
            Env::from_pairs(
                [("PATH".into(), std::env::join_paths(dirs).unwrap())],
                NameCase::Sensitive,
            )
        };
        let found = |e: &Env| Curl::find(e, HostOs::Linux).map(|c| c.program);
        assert_eq!(found(&env(&[&plain, &real])), Ok(real.join("curl")));
        assert!(found(&env(&[&plain])).is_err());
    }
}
