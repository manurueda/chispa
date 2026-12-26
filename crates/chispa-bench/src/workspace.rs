//! Where one client builds with one setup, and how its commands are started there.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

/// The only variables that a command takes from whoever runs the harness. Anything else that could
/// change a build has to be written in the scenario, where everybody can see it.
///
/// `CI` can never be one of them. Since 1.99 Cargo compiles nothing incrementally if it is set, and the machines of
/// GitHub set it, so an edit would take longer there than for any person.
const INHERITED: [&str; 9] =
    ["PATH", "HOME", "USER", "LOGNAME", "LANG", "CARGO_HOME", "RUSTUP_HOME", "DEVELOPER_DIR", "SDKROOT"];

/// The directories of one client.
#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    /// Its own worktree.
    pub source: PathBuf,
    /// What outlives a worktree, and all the clients of a setup share.
    pub store: PathBuf,
    /// The directory of the scenario, for scripts that live next to it.
    pub here: PathBuf,
}

impl Workspace {
    /// Where Cargo builds. It is where it would do it by default, but it is ours whatever the user has configured.
    pub fn target(&self) -> PathBuf {
        self.source.join("target")
    }

    /// Where its programs put what they need for a while. Many tests use a fixed name there, and with those of another
    /// client at the same time they would fail, whoever builds them.
    pub fn temporary(&self) -> PathBuf {
        self.source.with_extension("tmp")
    }

    /// Puts our directories in the place of `{source}`, `{target}`, `{store}` and `{here}`.
    pub fn fill(&self, word: &str) -> String {
        let places = [
            ("{source}", &self.source),
            ("{target}", &self.target()),
            ("{store}", &self.store),
            ("{here}", &self.here),
        ];
        places.iter().fold(word.to_owned(), |word, (name, place)| word.replace(name, &place.to_string_lossy()))
    }

    /// A command that starts in the source, without a shell.
    pub fn command(&self, words: &[String], variables: &BTreeMap<String, String>) -> Command {
        let mut words = words.iter().map(|word| self.fill(word));
        let mut command = Command::new(words.next().unwrap_or_default());
        command.args(words).current_dir(&self.source).env_clear();
        command.envs(INHERITED.iter().filter_map(|name| Some((name, std::env::var_os(name)?))));
        command.env("CARGO_TARGET_DIR", self.target()).env("TMPDIR", self.temporary());
        command.envs(variables.iter().map(|(name, value)| (name, self.fill(value))));
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::words;

    fn output(command: &[&str], variables: &[(&str, &str)]) -> String {
        let source = std::env::temp_dir().canonicalize().unwrap();
        let workspace = Workspace { source, store: "/work/store".into(), here: "/scenarios".into() };
        let variables = variables.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
        let output = workspace.command(&words(command), &variables).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn a_command_starts_in_the_source_without_a_shell() {
        let source = std::env::temp_dir().canonicalize().unwrap();
        assert_eq!(output(&["pwd"], &[]).trim(), source.to_str().unwrap());
        assert_eq!(output(&["echo", "$HOME", "*", "{store}/x"], &[]), "$HOME * /work/store/x\n");
        assert_eq!(output(&["echo", "{source}", "{here}"], &[]), format!("{} /scenarios\n", source.display()));
    }

    #[test]
    fn variables_come_from_the_scenario_and_not_from_whoever_runs_it() {
        // Cargo sets this one for the tests that it runs.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let said = output(&["env"], &[("RUSTFLAGS", "-L {store}")]);
        let names: Vec<&str> = said.lines().filter_map(|line| Some(line.split_once('=')?.0)).collect();
        assert!(said.contains("RUSTFLAGS=-L /work/store\n"), "{said}");
        assert!(names.contains(&"PATH") && !names.contains(&"CARGO_MANIFEST_DIR"), "{names:?}");
    }

    #[test]
    fn nobody_finds_the_temporary_files_of_another_client() {
        let [one, two] = ["/work/tree-0001", "/work/tree-0002"].map(|source| {
            let at = Workspace { source: source.into(), store: "/work/store".into(), here: "/scenarios".into() };
            let command = at.command(&words(&["env"]), &BTreeMap::new());
            let told = command.get_envs().find(|it| it.0 == "TMPDIR").and_then(|it| it.1).map(PathBuf::from);
            assert_eq!(told, Some(at.temporary()));
            at.temporary()
        });
        assert!(one != two && !one.starts_with("/work/tree-0001"), "{one:?}, and nothing of it is in the source");
    }

    #[test]
    fn cargo_never_builds_where_the_user_does() {
        let source = std::env::temp_dir().canonicalize().unwrap();
        let ours = format!("CARGO_TARGET_DIR={}/target\n", source.display());
        assert!(output(&["env"], &[]).contains(&ours));
        assert!(output(&["env"], &[("CARGO_TARGET_DIR", "{store}/t")]).contains("CARGO_TARGET_DIR=/work/store/t\n"));
    }
}
