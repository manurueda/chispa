//! What the addresses of GitHub say.

use crate::dardo::Version;

const GITHUB: &str = "github.com";

/// GitHub keeps the files of releases at names under this one.
const FILES: &str = ".githubusercontent.com";

/// Where to ask for the latest release of a repository.
#[derive(Debug, Clone)]
pub struct Releases(String);

/// A version that can be had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Which one.
    pub version: Version,
    /// Where it says what is new in it.
    pub page: String,
}

/// What GitHub says of the latest release, by where it sends whoever asks.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Latest {
    Is(Release),
    /// The repository has another name now. The answer is there.
    Ask(String),
    /// There is none yet.
    Nothing,
    /// Nothing that this program can read, so there may be a newer one. It was sent there.
    Unknown(String),
}

impl Releases {
    /// Of a repository, from the address of its page.
    pub fn of(repository: &str) -> Self {
        Self(format!("{repository}/releases/latest"))
    }

    pub(crate) fn latest(&self) -> &str {
        &self.0
    }
}

impl Latest {
    pub fn read(sent_to: String) -> Self {
        let Some((GITHUB, path)) = host_and_path(&sent_to) else { return Self::Unknown(sent_to) };
        if path.ends_with("/releases/latest") {
            return Self::Ask(sent_to);
        }
        if path.ends_with("/releases") {
            return Self::Nothing;
        }
        let version = path.rsplit_once("/releases/tag/v").and_then(|(_, version)| Version::read(version));
        match version {
            Some(version) => Self::Is(Release { version, page: sent_to }),
            None => Self::Unknown(sent_to),
        }
    }
}

impl Release {
    /// The address of one of its files.
    pub(crate) fn file(&self, name: &str) -> String {
        format!("{}/{name}", self.page.replacen("/releases/tag/", "/releases/download/", 1))
    }
}

/// Whether a file of a release can come from there. Nobody else is asked, wherever GitHub sends us.
pub(crate) fn has_files(address: &str) -> bool {
    host_and_path(address).is_some_and(|(host, _)| host == GITHUB || host.ends_with(FILES))
}

/// Of an address with nothing in it but those two. What comes without https is no answer of GitHub, and with a name, a
/// password or a port it leads to somebody else.
fn host_and_path(address: &str) -> Option<(&str, &str)> {
    let rest = address.strip_prefix("https://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    let is_a_name = host.bytes().all(|it| it.is_ascii_alphanumeric() || matches!(it, b'.' | b'-'));
    is_a_name.then_some((host, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(sent_to: &str) -> Latest {
        Latest::read(sent_to.into())
    }

    #[test]
    fn the_latest_one_is_in_the_address() {
        let releases = Releases::of("https://github.com/manurueda/chispa");
        assert_eq!(releases.latest(), "https://github.com/manurueda/chispa/releases/latest");
        let page = "https://github.com/manurueda/chispa/releases/tag/v1.2.3";
        let Latest::Is(release) = says(page) else { panic!("{:?}", says(page)) };
        assert_eq!((&*release.version.to_string(), &*release.page), ("1.2.3", page));
        assert_eq!(release.file("a.zip"), "https://github.com/manurueda/chispa/releases/download/v1.2.3/a.zip");
    }

    #[test]
    fn a_repository_can_move_and_can_have_no_release_or_one_that_we_cannot_read() {
        let moved = "https://github.com/manurueda/other/releases/latest";
        assert_eq!(says(moved), Latest::Ask(moved.into()));
        assert_eq!(says("https://github.com/manurueda/chispa/releases"), Latest::Nothing);
        for other in [
            "https://github.com/manurueda/chispa/releases/tag/something-else",
            "https://github.com/manurueda/chispa/releases/tag/v1.2.3-beta",
            "https://github.com/login",
        ] {
            assert_eq!(says(other), Latest::Unknown(other.into()));
        }
    }

    #[test]
    fn whatever_leads_away_from_github_is_not_followed() {
        for away in [
            "http://github.com/manurueda/chispa/releases/tag/v1.2.3",
            "https://github.com.example.org/manurueda/chispa/releases/tag/v1.2.3",
            "https://github.com@example.org/manurueda/chispa/releases/tag/v1.2.3",
            "https://github.com:8443/manurueda/chispa/releases/tag/v1.2.3",
            "https://files.githubusercontent.com/manurueda/chispa/releases/tag/v1.2.3",
            "https://example.org\\@github.com/manurueda/chispa/releases/tag/v1.2.3",
            "https://github.com",
        ] {
            assert_eq!(says(away), Latest::Unknown(away.into()));
        }
    }

    #[test]
    fn a_file_comes_from_github_alone() {
        for good in [
            "https://github.com/manurueda/chispa/releases/download/v1.2.3/chispa.zip",
            "https://release-assets.githubusercontent.com/some/file?with=a&signature",
        ] {
            assert!(has_files(good), "{good}");
        }
        for other in [
            "http://github.com/manurueda/chispa/releases/download/v1.2.3/chispa.zip",
            "http://release-assets.githubusercontent.com/some/file",
            "https://githubusercontent.com.example.org/some/file",
            "https://notgithubusercontent.com/some/file",
            "https://example.org/a.githubusercontent.com",
            "https://me@release-assets.githubusercontent.com/some/file",
            "file:///etc/hosts",
        ] {
            assert!(!has_files(other), "{other}");
        }
    }
}
