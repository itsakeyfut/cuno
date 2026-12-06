//! Downloading with `curl` (`docs/en/specs/distribution.md`, "Downloads"):
//! Windows' own verifies TLS against the Windows certificate store and
//! follows the proxy variables, so nothing has to be configured.

use std::path::{Path, PathBuf};
use std::process::Command;

use cuno_core::Env;

use crate::FetchError;

/// What cuno asks of the network, for its self-update and, later, its
/// dependencies. The binary always uses [`Curl`]; tests answer from files.
pub trait Fetch {
    /// Where `url` redirects to, without following it: `None` when it does
    /// not redirect.
    fn redirect(&self, url: &str) -> Result<Option<String>, FetchError>;
    /// Writes what `url` serves to `to`, following redirects.
    fn download(&self, url: &str, to: &Path) -> Result<(), FetchError>;
}

/// A `curl` to run, with the environment cuno was given.
pub struct Curl {
    /// The program, by its location.
    pub(crate) program: PathBuf,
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
    /// How long a connection may take, and how long a transfer may stay
    /// below one byte a second, before curl gives up, in seconds: 30, and
    /// less only in tests, which would otherwise wait that long for a
    /// server that never answers.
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
/// the same, which `the_installer_runs_curl_as_cuno_does` holds it to.
const STALL_SECONDS: u32 = 30;

impl Curl {
    /// Windows' own `curl.exe` under `SystemRoot`, else the first `curl.exe`
    /// in an absolute directory of `PATH`.
    pub fn find(env: &Env) -> Result<Curl, FetchError> {
        let system = env
            .set_value("SystemRoot")
            .map(|root| Path::new(root).join(r"System32\curl.exe"));
        let on_path = env
            .search_dirs()
            .into_iter()
            .map(|dir| dir.join("curl.exe"));
        let program = system
            .into_iter()
            .chain(on_path)
            .find(|candidate| candidate.is_file())
            .ok_or(FetchError::NoCurl {
                reason: "no curl.exe in System32 or on PATH".to_owned(),
            })?;
        Ok(Curl {
            program,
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
    #[cfg(windows)]
    use std::io::{BufRead, BufReader, Write};
    #[cfg(windows)]
    use std::net::TcpListener;
    #[cfg(windows)]
    use std::sync::{Arc, Mutex};

    /// The `Location` header, in any case, the last of several when curl
    /// printed more than one response.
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
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
    fn local_curl() -> Curl {
        // The test's own environment, for the curl on this machine; no
        // proxy is asked for the local server.
        let env = Env::from_process().with("NO_PROXY", "127.0.0.1".into());
        Curl {
            protocols: "=https,http,file".to_owned(),
            redirect_protocols: "=https,http".to_owned(),
            stall_seconds: 1,
            ..Curl::find(&env).unwrap()
        }
    }

    /// A local HTTP server answering each request by its path: `respond`
    /// returns the whole response. It records `"<METHOD> <path>"` of every
    /// request, and serves until the test ends.
    #[cfg(windows)]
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

    #[cfg(windows)]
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
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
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

    /// A download follows the redirect GitHub always answers an asset
    /// with, and saves what it leads to.
    ///
    /// Mutation: drop `-L`, which saves the redirect's empty body; this test
    /// fails.
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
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
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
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
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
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

    /// A server that accepts and then says nothing is given up on, rather
    /// than waited on for ever. The tests' curl gives up after one second
    /// (`local_curl`), so this does not wait the 30 seconds cuno's does.
    ///
    /// Mutation: drop `--speed-limit` / `--speed-time`; this test fails
    /// (after its own limit).
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
    #[test]
    fn a_silent_server_is_given_up_on() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        // Accepted and held open, never answered, for longer than the test
        // waits.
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
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
    #[test]
    fn a_redirect_never_leads_to_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret.zip");
        std::fs::write(&secret, "secret").unwrap();
        // The server answers from a plain function, so the place it
        // redirects to is read from a file this test alone writes.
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
    #[cfg(windows)]
    const REDIRECT_PLACE: &str = "cuno-fetch-test-a_redirect_never_leads_to_a_file";

    /// cuno's curl for a dependency starts with `https` or a file, and is
    /// redirected only to `https`.
    ///
    /// Mutation: widen the redirect protocols `find` sets, or let
    /// `allowing_files` add anything but `file`; this test fails.
    #[test]
    fn a_dependencys_curl_starts_at_a_file_and_is_redirected_to_https() {
        let Ok(curl) = Curl::find(&Env::from_process()) else {
            return;
        };
        let curl = curl.allowing_files();
        assert_eq!(
            (curl.protocols.as_str(), curl.redirect_protocols.as_str()),
            ("=https,file", "=https")
        );
    }

    #[cfg(windows)]
    fn file_url(path: &Path) -> String {
        format!("file:///{}", path.to_string_lossy().replace('\\', "/"))
    }

    /// A URL that serves nothing is a download error naming that URL and
    /// curl's `curl: (N)` line; a curl that cannot start is told apart from
    /// one that fails.
    ///
    /// Mutation: report another URL, take a line other than curl's, or map
    /// a failed start to a download error; this test fails.
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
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
            Err(FetchError::NoCurl { .. })
        ));
    }

    /// curl reads no configuration file: a `.curlrc` in `CURL_HOME` asking
    /// for another method changes nothing.
    ///
    /// Mutation: drop `-q`, or give it after another argument (curl reads
    /// it only first); this test fails.
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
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

    /// The curl cuno runs gives up after the spec's 30 seconds: the tests
    /// run theirs with less, so this is what holds the real value.
    ///
    /// Mutation: change `STALL_SECONDS`, or leave `stall_seconds` out of
    /// `Curl::find`; this test fails (the second does not compile).
    // Finds curl as cuno does on Windows (`curl.exe`); runs elsewhere once
    // #614 makes cuno take the `curl` on `PATH` there.
    #[cfg(windows)]
    #[test]
    fn cunos_curl_gives_up_after_30_seconds() {
        let curl = Curl::find(&Env::from_process()).unwrap();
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
        let found = |e: &Env| Curl::find(e).map(|c| c.program);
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
        assert!(matches!(found(&none), Err(FetchError::NoCurl { .. })));
    }
}
