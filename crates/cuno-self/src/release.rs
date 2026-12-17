//! cuno's releases: where they are, what a version is, and the names of the
//! files each carries (`docs/en/specs/distribution.md`, "Installation" and
//! "Versioning policy").

use std::cmp::Ordering;
use std::fmt;

use crate::SelfError;
use cuno_core::HostOs;
use cuno_fetch::Fetch;

/// Where cuno's releases are published.
pub const RELEASES: &str = "https://github.com/itsakeyfut/cuno/releases";

/// A released version: a final release `x.y.z`, or its release candidate
/// `x.y.z-rc.n`, the only forms cuno releases (`distribution.md`,
/// "Versioning policy").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    /// `x`.
    pub major: u64,
    /// `y`.
    pub minor: u64,
    /// `z`.
    pub patch: u64,
    /// `n` of a release candidate, 1 or more; `None` for a final release.
    pub candidate: Option<u64>,
}

impl Version {
    /// `text` as `x.y.z` or `x.y.z-rc.n`, each part a decimal number with
    /// no leading zero and `n` 1 or more; `None` for anything else
    /// (`v1.2.3`, `1.2`, `1.2.3-beta.1`, `1.2.3-rc.0`, `01.2.3`).
    pub fn parse(text: &str) -> Option<Version> {
        let number = |part: &str| -> Option<u64> {
            let plain = !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'));
            plain.then(|| part.parse().ok()).flatten()
        };
        let (release, candidate) = match text.split_once('-') {
            Some((release, tail)) => {
                let n = number(tail.strip_prefix("rc.")?).filter(|&n| n >= 1)?;
                (release, Some(n))
            }
            None => (text, None),
        };
        let mut parts = release.split('.');
        let mut next = || parts.next().and_then(number);
        let version = Version {
            major: next()?,
            minor: next()?,
            patch: next()?,
            candidate,
        };
        parts.next().is_none().then_some(version)
    }
}

impl Ord for Version {
    /// By number, and a release candidate below its own final release.
    fn cmp(&self, other: &Self) -> Ordering {
        let release = |v: &Version| (v.major, v.minor, v.patch);
        release(self)
            .cmp(&release(other))
            .then_with(|| match (self.candidate, other.candidate) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(&b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        match self.candidate {
            Some(n) => write!(f, "-rc.{n}"),
            None => Ok(()),
        }
    }
}

/// The archive a release of `version` carries for `host`: a zip for
/// Windows, a tar.gz for Linux (x86_64) and macOS (arm64), each with the
/// executable at its top (`docs/en/specs/distribution.md`, "Installation").
/// The machine is not checked: cuno is released for one per system, and
/// install.sh refuses any other before a cuno is placed there.
/// `.github/workflows/release.yml` packs them under the same names.
/// Any other system has no archive: [`SelfError::NoRelease`].
pub fn archive_name(version: &str, host: HostOs) -> Result<String, SelfError> {
    match host {
        HostOs::Windows => Ok(format!("cuno-{version}-x86_64-pc-windows-msvc.zip")),
        HostOs::Linux => Ok(format!("cuno-{version}-x86_64-unknown-linux-musl.tar.gz")),
        HostOs::Macos => Ok(format!("cuno-{version}-aarch64-apple-darwin.tar.gz")),
        HostOs::Other(os) => Err(SelfError::NoRelease { os }),
    }
}

/// Where the files of the release of `version` are downloaded from.
pub fn download_base(releases: &str, version: Version) -> String {
    format!("{releases}/download/v{version}")
}

/// The latest released version: `<releases>/latest` redirects to
/// `…/releases/tag/v<x.y.z>`. GitHub never makes a release candidate the
/// latest, and one is refused here too, so an update never installs one.
pub fn latest(fetch: &dyn Fetch, releases: &str) -> Result<Version, SelfError> {
    let url = format!("{releases}/latest");
    let Some(location) = fetch.redirect(&url)? else {
        return Err(SelfError::NotRedirected { url });
    };
    let tag = location
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    tag.strip_prefix('v')
        .and_then(Version::parse)
        .filter(|version| version.candidate.is_none())
        .ok_or_else(|| SelfError::Tag {
            tag: tag.to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Whether the release workflow sets `variable` to the archive cuno
    /// downloads for `host`, and the line looked for.
    fn packed(variable: &str, host: HostOs) -> (bool, String) {
        let workflow =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/release.yml");
        let yml = std::fs::read_to_string(&workflow).unwrap();
        let name = archive_name("${{ needs.check-version.outputs.version }}", host).unwrap();
        let line = format!("{variable}: {name}\n");
        (yml.contains(&line), line)
    }

    /// The zip the release workflow packs is the one cuno downloads on
    /// Windows: a rename in one place alone is found here, not after a
    /// release ships.
    ///
    /// Mutation: change the target triple or the order of the parts of the
    /// Windows name in `archive_name`; this test fails.
    #[test]
    fn the_zip_name_is_the_one_release_yml_packs() {
        let (found, line) = packed("ZIP", HostOs::Windows);
        assert!(found, "{line} not in release.yml");
    }

    /// The tar.gz the release workflow packs is the one cuno downloads on
    /// Linux.
    ///
    /// Mutation: change the target triple or the extension of the Linux
    /// name in `archive_name`, or give Linux the zip's name; this test
    /// fails.
    #[test]
    fn the_tarball_name_is_the_one_release_yml_packs() {
        let (found, line) = packed("TARBALL", HostOs::Linux);
        assert!(found, "{line} not in release.yml");
    }

    /// The tar.gz the release workflow packs is the one cuno downloads on
    /// macOS.
    ///
    /// Mutation: give macOS Linux's name, or change its target triple;
    /// this test fails.
    #[test]
    fn the_macos_tarball_name_is_the_one_release_yml_packs() {
        let (found, line) = packed("TARBALL", HostOs::Macos);
        assert!(found, "{line} not in release.yml");
    }

    /// The lines of `job` in the release workflow: from `  <job>:` to the
    /// next job.
    fn job(yml: &str, job: &str) -> String {
        let start = format!("  {job}:");
        let mut lines = yml.lines().skip_while(|l| *l != start);
        let first = lines.next().unwrap_or_else(|| panic!("no job {job}"));
        let rest =
            lines.take_while(|l| l.is_empty() || l.starts_with("    ") || l.starts_with("  #"));
        std::iter::once(first)
            .chain(rest)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The Linux build reaches the release. It builds for musl and uploads
    /// the tar.gz, its `.sha256` and `install.sh` under a name the release's
    /// download takes, merged with the Windows files. The release waits for
    /// it, and its files are attested as the zip's are. A rename or a line
    /// lost in one job alone is found here, not after a release ships
    /// without the Linux archive.
    ///
    /// Mutations:
    /// - drop `binary-linux` from the release's `needs`
    /// - rename its upload
    /// - drop `merge-multiple`
    /// - drop install.sh or the `.sha256` from the upload
    /// - drop a Linux file from `subject-path`
    /// - build without the musl target
    ///
    /// Each makes this test fail.
    #[test]
    fn the_linux_job_is_wired_into_the_release() {
        let workflow =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/release.yml");
        let yml = std::fs::read_to_string(&workflow).unwrap();
        let linux = job(&yml, "binary-linux");
        let release = job(&yml, "release");
        let needs = release
            .lines()
            .find_map(|l| l.trim().strip_prefix("needs: "))
            .expect("the release job's needs");
        let needs: Vec<&str> = needs
            .trim_matches(|c| c == '[' || c == ']')
            .split(',')
            .map(str::trim)
            .collect();
        assert!(needs.contains(&"binary-linux"), "{needs:?}");
        assert!(
            linux.contains(
                "cargo build --release --locked -p cuno --target x86_64-unknown-linux-musl"
            ),
            "{linux}"
        );
        let upload = linux
            .split("actions/upload-artifact@")
            .nth(1)
            .expect("binary-linux uploads");
        assert!(upload.contains("name: release-binary-linux\n"), "{upload}");
        for file in [
            "${{ env.TARBALL }}\n",
            "${{ env.TARBALL }}.sha256\n",
            "install.sh\n",
        ] {
            assert!(
                upload.contains(&format!("            {file}")),
                "{file} not uploaded"
            );
        }
        // The download takes every upload whose name has that prefix, into one
        // directory: `release-binary-linux` is one of them.
        let download = release
            .split("actions/download-artifact@")
            .nth(1)
            .expect("the release downloads");
        let pattern = download
            .lines()
            .find_map(|l| l.trim().strip_prefix("pattern: "))
            .expect("the download's pattern");
        assert_eq!(pattern, "release-binary*");
        assert!(download.contains("merge-multiple: true\n"), "{download}");
        let attested = release
            .split("subject-path: |\n")
            .nth(1)
            .expect("the release attests");
        let subjects: Vec<&str> = attested
            .lines()
            .take_while(|l| l.starts_with("            "))
            .map(str::trim)
            .collect();
        for subject in ["dist/*.tar.gz", "dist/*.tar.gz.sha256", "dist/install.sh"] {
            assert!(subjects.contains(&subject), "{subject} not in {subjects:?}");
        }
    }

    /// The macOS build reaches the release as the Linux one does. It builds
    /// for arm64 on a Mac and uploads its tar.gz and `.sha256` under a name
    /// the release's download takes (`release-binary*`, merged, attested as
    /// `dist/*.tar.gz`, which the Linux test checks). The release waits for
    /// it.
    ///
    /// Mutations:
    /// - drop `binary-macos` from the release's `needs` (wherever it stands
    ///   in the list)
    /// - drop its own `needs: check-version`
    /// - rename its upload
    /// - drop the `.sha256` from it, or write it under another name or with
    ///   another algorithm
    /// - pack the archive without cuno
    /// - copy another build's binary
    /// - build for another target
    /// - run it off macOS
    ///
    /// Each makes this test fail.
    #[test]
    fn the_macos_job_is_wired_into_the_release() {
        let workflow =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/release.yml");
        let yml = std::fs::read_to_string(&workflow).unwrap();
        let macos = job(&yml, "binary-macos");
        let release = job(&yml, "release");
        let needs = release
            .lines()
            .find_map(|l| l.trim().strip_prefix("needs: "))
            .expect("the release job's needs");
        let needs: Vec<&str> = needs
            .trim_matches(|c| c == '[' || c == ']')
            .split(',')
            .map(str::trim)
            .collect();
        assert!(needs.contains(&"binary-macos"), "{needs:?}");
        // What it is built and packed as: the version it is named with, the
        // arm64 binary itself, every file at the archive's top, and a
        // SHA-256 under the name the upload, install.sh and `cuno self
        // update` take.
        for line in [
            "    runs-on: macos-latest\n",
            "    needs: check-version\n",
            "--profile minimal --target aarch64-apple-darwin\n",
            "cargo build --release --locked -p cuno --target aarch64-apple-darwin\n",
            "cp target/aarch64-apple-darwin/release/cuno README.md LICENSE-MIT LICENSE-APACHE stage/\n",
            "tar -czf \"$TARBALL\" -C stage cuno README.md LICENSE-MIT LICENSE-APACHE\n",
            "shasum -a 256 \"$TARBALL\" > \"$TARBALL.sha256\"\n",
            "if-no-files-found: error\n",
        ] {
            assert!(macos.contains(line), "{line} not in binary-macos");
        }
        let upload = macos
            .split("actions/upload-artifact@")
            .nth(1)
            .expect("binary-macos uploads");
        assert!(upload.contains("name: release-binary-macos\n"), "{upload}");
        for file in ["${{ env.TARBALL }}\n", "${{ env.TARBALL }}.sha256\n"] {
            assert!(
                upload.contains(&format!("            {file}")),
                "{file} not uploaded"
            );
        }
    }

    /// `x.y.z` and `x.y.z-rc.n`, ordered by number, a release candidate
    /// below its own final release (`distribution.md`, "Versioning
    /// policy").
    ///
    /// Mutations:
    /// - compare versions as strings
    /// - order a candidate above its final release
    /// - accept a prefix, another pre-release, `rc.0` or a leading zero
    /// - drop the `-rc` form
    ///
    /// Each makes this test fail.
    #[test]
    fn versions_are_finals_and_candidates_ordered_by_number() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("0.10.0") > v("0.9.0"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert!(v("0.2.1") > v("0.2.0"));
        assert_eq!(v("0.2.0"), v("0.2.0"));
        assert!(v("0.2.0") > v("0.2.0-rc.2"));
        assert!(v("0.2.0-rc.10") > v("0.2.0-rc.9"));
        assert!(v("0.2.0-rc.1") > v("0.1.9"));
        assert_eq!(v("0.2.0-rc.3").candidate, Some(3));
        for text in ["1.20.3", "0.2.0-rc.1", "10.0.0-rc.12"] {
            assert_eq!(v(text).to_string(), text);
        }
        for bad in [
            "v0.2.0",
            "0.2",
            "0.2.0.1",
            "0.2.0-rc.0",
            "0.2.0-rc",
            "0.2.0-rc.",
            "0.2.0-rc.01",
            "0.2.0-rc.1.2",
            "0.2.0-beta.1",
            "0.2.0-RC.1",
            "0.2-rc.1",
            "02.0.0",
            "0.2.x",
            "",
            "0..1",
            "+1.0.0",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    /// A fetch that returns one redirect.
    struct Redirect(Option<String>);

    impl Fetch for Redirect {
        fn redirect(&self, url: &str) -> Result<Option<String>, cuno_fetch::FetchError> {
            assert_eq!(url, "https://r/latest");
            Ok(self.0.clone())
        }
        fn download(&self, _: &str, _: &Path) -> Result<(), cuno_fetch::FetchError> {
            unreachable!("the lookup downloads nothing")
        }
    }

    /// The version is the tag the latest-release address redirects to.
    ///
    /// Mutations:
    /// - keep the `v`
    /// - read another segment
    /// - accept no redirect
    /// - accept a release candidate
    ///
    /// Each makes this test fail.
    #[test]
    fn the_latest_version_is_the_redirects_tag() {
        let latest = |to: Option<&str>| latest(&Redirect(to.map(str::to_owned)), "https://r");
        assert_eq!(
            latest(Some("https://r/tag/v0.12.3")),
            Ok(Version {
                major: 0,
                minor: 12,
                patch: 3,
                candidate: None,
            })
        );
        assert_eq!(
            latest(Some("https://r/tag/nightly")),
            Err(SelfError::Tag {
                tag: "nightly".to_owned()
            })
        );
        assert_eq!(
            latest(Some("https://r/tag/v0.2.0/")),
            Ok(Version {
                major: 0,
                minor: 2,
                patch: 0,
                candidate: None,
            })
        );
        for tag in ["0.2.0", "vv0.2.0", "v0.2.0-rc.1"] {
            assert_eq!(
                latest(Some(&format!("https://r/tag/{tag}"))),
                Err(SelfError::Tag {
                    tag: tag.to_owned()
                })
            );
        }
        assert_eq!(
            latest(None),
            Err(SelfError::NotRedirected {
                url: "https://r/latest".to_owned()
            })
        );
    }
}
