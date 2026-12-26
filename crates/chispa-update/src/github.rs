//! Asks GitHub for the latest release, and gets a file of it. A request says which program asks, and nothing of the
//! person or their Mac.

use std::path::Path;
use std::process::Command;

use crate::release::{Latest, Release, Releases, has_files};
use crate::tool::run;

const CURL: &str = "/usr/bin/curl";

/// How often GitHub may send us somewhere else.
const TIMES: usize = 5;

/// How long one request may take, in seconds. A file is some megabytes.
const PATIENCE: [&str; 2] = ["--max-time", "300"];

/// No file is as large as this. It keeps a wrong one from filling the disk.
const LARGEST: [&str; 2] = ["--max-filesize", "200M"];

/// Who asks for the pages and the files. The tests have another one, because they do not go to the network.
pub(crate) trait Web {
    /// Gets what is at an address, and says where it sends us instead, if it does.
    fn get(&self, address: &str, to: &Path) -> Result<Option<String>, String>;
}

/// The program that comes with macOS.
pub(crate) struct Curl;

impl Web for Curl {
    fn get(&self, address: &str, to: &Path) -> Result<Option<String>, String> {
        ask(&["--proto", "=https"], address, to)
    }
}

/// Follows nothing by itself, and does not go by what the person has chosen for their own use of it. An address is one
/// address: `curl` would take one with `[1-9]` in it for nine.
fn ask(protocol: &[&str], address: &str, to: &Path) -> Result<Option<String>, String> {
    let mut curl = Command::new(CURL);
    curl.args(["--disable", "--globoff", "--silent", "--show-error", "--fail", "--user-agent", "chispa"]);
    curl.args(protocol).args(PATIENCE).args(LARGEST).args(["--write-out", "%{redirect_url}", "--output"]).arg(to);
    let sent_to = run(curl.args(["--", address]))?;
    Ok(Some(sent_to).filter(|it| !it.is_empty()))
}

/// The latest release, if there is one. If we cannot read the answer nobody knows, and that is an error: whoever hears
/// that they have the newest one stops looking.
pub(crate) fn latest(web: &dyn Web, releases: &Releases) -> Result<Option<Release>, String> {
    let mut at = releases.latest().to_owned();
    for _ in 0..TIMES {
        let sent_to = web.get(&at, Path::new("/dev/null")).map_err(|why| format!("GitHub does not answer: {why}"))?;
        match sent_to.map(Latest::read) {
            Some(Latest::Is(release)) => return Ok(Some(release)),
            Some(Latest::Nothing) => return Ok(None),
            Some(Latest::Ask(moved)) => at = moved,
            Some(Latest::Unknown(elsewhere)) => return Err(unreadable(&elsewhere)),
            None => break,
        }
    }
    Err(unreadable(&at))
}

fn unreadable(at: &str) -> String {
    format!("GitHub does not say which version is the latest. It leads to {at}")
}

/// Puts a file of a release in a place. Nobody but GitHub is asked for it.
pub(crate) fn fetch(web: &dyn Web, file: String, to: &Path) -> Result<(), String> {
    let mut at = file;
    for _ in 0..TIMES {
        if !has_files(&at) {
            break;
        }
        match web.get(&at, to)? {
            Some(sent_to) => at = sent_to,
            None => return Ok(()),
        }
    }
    Err(format!("the file is not on GitHub, but at {at}"))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;

    const LATEST: &str = "https://github.com/somebody/tiny/releases/latest";
    const FILE: &str = "https://github.com/somebody/tiny/releases/download/v1.2.3/tiny";

    /// Sends whoever asks from each of these addresses to the other, and remembers who was asked. The rest has a file.
    struct Map(Vec<(&'static str, &'static str)>, RefCell<Vec<String>>);

    impl Web for Map {
        fn get(&self, address: &str, _: &Path) -> Result<Option<String>, String> {
            self.1.borrow_mut().push(address.to_owned());
            Ok(self.0.iter().find(|it| it.0 == address).map(|it| it.1.to_owned()))
        }
    }

    fn map(places: &[(&'static str, &'static str)]) -> Map {
        Map(places.to_vec(), RefCell::default())
    }

    #[test]
    fn the_latest_release_is_where_github_sends_us() {
        let found = |map: &Map| latest(map, &Releases::of("https://github.com/somebody/tiny")).unwrap();
        let page = "https://github.com/somebody/tiny/releases/tag/v1.2.3";
        assert_eq!(found(&map(&[(LATEST, page)])).unwrap().page, page);
        // The repository has another name now.
        let (moved, page) = (
            "https://github.com/somebody/small/releases/latest",
            "https://github.com/somebody/small/releases/tag/v1.2.4",
        );
        assert_eq!(found(&map(&[(LATEST, moved), (moved, page)])).unwrap().version.to_string(), "1.2.4");
        assert_eq!(found(&map(&[(LATEST, "https://github.com/somebody/tiny/releases")])), None);
    }

    #[test]
    fn an_answer_that_we_cannot_read_does_not_mean_that_there_is_nothing_newer() {
        let why = |map: &Map| latest(map, &Releases::of("https://github.com/somebody/tiny")).unwrap_err();
        let expected = |at: &str| format!("GitHub does not say which version is the latest. It leads to {at}");
        // The last one leads to itself, for ever.
        for other in
            ["https://github.com/somebody/tiny/releases/tag/v1.2", "https://example.org/releases/tag/v1.2.3", LATEST]
        {
            let map = map(&[(LATEST, other)]);
            assert_eq!(why(&map), expected(other));
            assert!(map.1.borrow().iter().all(|it| it == LATEST), "nobody else was asked");
        }
        assert_eq!(why(&map(&[])), expected(LATEST), "it leads nowhere");
    }

    #[test]
    fn a_file_comes_from_where_github_keeps_it_and_from_nobody_else() {
        let fetch = |map: &Map| fetch(map, FILE.into(), Path::new("/dev/null"));
        let kept = "https://release-assets.githubusercontent.com/some/file?signature=1";
        let github = map(&[(FILE, kept)]);
        fetch(&github).unwrap();
        assert_eq!(*github.1.borrow(), [FILE, kept]);
        let other = map(&[(FILE, "https://example.org/tiny")]);
        assert_eq!(fetch(&other).unwrap_err(), "the file is not on GitHub, but at https://example.org/tiny");
        assert_eq!(*other.1.borrow(), [FILE]);
        assert!(fetch(&map(&[(FILE, FILE)])).is_err(), "it does not go on for ever");
    }

    /// Answers one request like this, and gives what it was asked in the end.
    fn answer(answer: &'static str) -> (String, JoinHandle<Vec<String>>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/there", server.local_addr().unwrap());
        let asked = thread::spawn(move || {
            let mut client = server.accept().unwrap().0;
            let request = BufReader::new(client.try_clone().unwrap()).lines().map(Result::unwrap);
            let request = request.take_while(|it| !it.is_empty()).collect();
            client.write_all(answer.as_bytes()).unwrap();
            request
        });
        (address, asked)
    }

    /// The network of the tests is this machine, and it has no certificate.
    fn ask_here(address: &str, to: &Path) -> Result<Option<String>, String> {
        ask(&["--proto", "=http", "--noproxy", "*"], address, to)
    }

    #[test]
    fn a_request_says_nothing_of_the_person() {
        let (address, asked) = answer("HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0\r\n\r\n");
        let sent_to = ask_here(&address, Path::new("/dev/null")).unwrap();
        assert_eq!(sent_to, Some(address.replace("/there", "/elsewhere")), "and it did not go there");
        let host = address.trim_start_matches("http://").trim_end_matches("/there");
        let request = asked.join().unwrap();
        assert_eq!(request, ["GET /there HTTP/1.1", &format!("Host: {host}"), "User-Agent: chispa", "Accept: */*"]);
    }

    #[test]
    fn what_comes_is_what_was_sent() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        let (address, _) = answer("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n\u{1}two\n");
        assert_eq!(ask_here(&address, &file), Ok(None));
        assert_eq!(fs::read(&file).unwrap(), b"\x01two\n");
        for trouble in [
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\ntwo",
            "HTTP/1.1 200 OK\r\nContent-Length: 1000000000\r\n\r\ntwo",
            "",
        ] {
            let (address, _) = answer(trouble);
            assert!(ask_here(&address, &file).unwrap_err().starts_with("curl: ("), "{trouble}");
        }
    }

    #[test]
    fn whoever_sends_us_somewhere_cannot_send_us_to_a_thousand_places() {
        let (address, asked) = answer("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        ask_here(&format!("{address}/[1-999]"), Path::new("/dev/null")).unwrap();
        assert_eq!(asked.join().unwrap()[0], "GET /there/[1-999] HTTP/1.1");
    }

    #[test]
    fn nobody_is_asked_without_https() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/there", server.local_addr().unwrap());
        assert!(Curl.get(&address, Path::new("/dev/null")).is_err());
        server.set_nonblocking(true).unwrap();
        assert!(server.accept().is_err(), "nobody came");
    }
}
