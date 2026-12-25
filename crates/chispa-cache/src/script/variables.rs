//! Which variables tell a script something, and which only tell one run or one terminal from another.

/// The variables with which Cargo describes a run (the chapter "Environment variables" of its book). All of them are in
/// the name of the script.
const OF_CARGO: &[&str] = &[
    "CARGO",
    "CARGO_ENCODED_RUSTFLAGS",
    "DEBUG",
    "HOST",
    "OPT_LEVEL",
    "OUT_DIR",
    "PROFILE",
    "RUSTC",
    "RUSTC_LINKER",
    "RUSTDOC",
    "TARGET",
];
const BEGINNINGS_OF_CARGO: &[&str] = &[
    "CARGO_CFG_",
    "CARGO_FEATURE_",
    "CARGO_MANIFEST_",
    "CARGO_PKG_",
    "CARGO_TRIM_PATHS_",
    "DEP_",
    // Where the system looks for the libraries of the script itself. Cargo says one of them, and a person can say more.
    "DYLD_",
];

/// How a script has to work, and not what it has to make: how many things at once, and through whom. Cargo does not run
/// it again if one of them changes.
const ABOUT_THE_WORK: &[&str] =
    &["CARGO_MAKEFLAGS", "MAKEFLAGS", "MFLAGS", "NUM_JOBS", "RUSTC_WORKSPACE_WRAPPER", "RUSTC_WRAPPER"];

/// Variables that are not the same in two terminals or for two agents, and mean nothing to a compiler. This is only for
/// the crate `cc`, which copies them all to look for the few that it knows. If a script asks for one by its name, it
/// counts.
///
/// Each one is in the documents or the sources of the program that sets it: terminals, shells and what people add to
/// them, editors, agents, `npm run`, systemd, rustup and the test harness of Rust.
const OF_A_SESSION: &[&str] = &[
    "AI_AGENT",
    "COLORTERM",
    "COLUMNS",
    "COREPACK_ENABLE_AUTO_PIN",
    "EDITOR",
    "FPATH",
    "GEMINI_CLI",
    "GIT_EDITOR",
    "GIT_PAGER",
    "INFOPATH",
    "INIT_CWD",
    "INVOCATION_ID",
    "JOURNAL_STREAM",
    "LESS",
    "LINES",
    "LSCOLORS",
    "LS_COLORS",
    "LaunchInstanceID",
    "MANPATH",
    "MISE_SHELL",
    "NVIM",
    "NoDefaultCurrentDirectoryInExePath",
    "OLDPWD",
    "OSLogRateLimit",
    "PAGER",
    "PWD",
    "RUST_RECURSION_COUNT",
    "RUST_TEST_THREADS",
    "SECURITYSESSIONID",
    "SHELL",
    "SHELL_SESSION_ID",
    "SHLVL",
    "SYSTEMD_EXEC_PID",
    "TMPDIR",
    "VISUAL",
    "WINDOWID",
    "_",
];
const BEGINNINGS_OF_A_SESSION: &[&str] = &[
    "ATUIN_",
    "CARGO_BUILD_",
    "CARGO_TARGET_DIR",
    "CARGO_TERM_",
    "CHISPA_",
    "CLAUDE",
    "CODEX_",
    "CURSOR_",
    "DIRENV_",
    "GHOSTTY_",
    "ITERM_",
    "KITTY_",
    "KONSOLE_",
    "LC_TERMINAL",
    "SSH_",
    "STARSHIP_",
    "TERM",
    "TMUX",
    "VSCODE_",
    "WEZTERM_",
    "XPC_",
    "ZED_",
    "ZELLIJ",
    "__CF",
    "__INTELLIJ_",
    "__MISE_",
    "npm_",
];

/// Whether Cargo says something of the package or of the build with a variable.
pub(super) fn is_of_cargo(name: &str) -> bool {
    OF_CARGO.contains(&name) || starts_with(BEGINNINGS_OF_CARGO, name)
}

/// Whether a variable is only about how to work.
pub(super) fn is_about_the_work(name: &str) -> bool {
    ABOUT_THE_WORK.contains(&name)
}

/// Whether a variable is only about who is there.
pub(super) fn is_of_a_session(name: &str) -> bool {
    OF_A_SESSION.contains(&name) || starts_with(BEGINNINGS_OF_A_SESSION, name)
}

fn starts_with(beginnings: &[&str], name: &str) -> bool {
    beginnings.iter().any(|it| name.starts_with(it))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variable_that_cargo_gives_to_a_script_is_known() {
        // What it says of a library with the feature `more` that uses one with `links = "z"`.
        for name in [
            "CARGO",
            "CARGO_CFG_TARGET_ARCH",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_FEATURE_MORE",
            "CARGO_MANIFEST_DIR",
            "CARGO_MANIFEST_LINKS",
            "CARGO_PKG_VERSION",
            "DEBUG",
            "DEP_Z_INCLUDE",
            "DYLD_FALLBACK_LIBRARY_PATH",
            "HOST",
            "OPT_LEVEL",
            "OUT_DIR",
            "PROFILE",
            "RUSTC",
            "RUSTC_LINKER",
            "TARGET",
        ] {
            assert!(is_of_cargo(name) && !is_about_the_work(name) && !is_of_a_session(name), "{name}");
        }
        for name in ["CARGO_MAKEFLAGS", "NUM_JOBS", "RUSTC_WRAPPER"] {
            assert!(is_about_the_work(name) && !is_of_cargo(name), "{name}");
        }
    }

    #[test]
    fn what_can_mean_something_is_not_of_a_session() {
        for name in ["CC", "CFLAGS", "HOME", "LANG", "PATH", "SDKROOT", "RUSTFLAGS", "SOMETHING_NEW", "USER"] {
            assert!(!is_of_a_session(name) && !is_of_cargo(name) && !is_about_the_work(name), "{name}");
        }
        for name in ["TERM", "TERM_SESSION_ID", "TMPDIR", "CLAUDECODE", "CHISPA_CACHE_DIR"] {
            assert!(is_of_a_session(name), "{name}");
        }
    }

    #[test]
    fn what_other_programs_say_of_a_session_does_not_count() {
        for name in [
            "ATUIN_SESSION",
            "DIRENV_DIFF",
            "INVOCATION_ID",
            "JOURNAL_STREAM",
            "RUST_RECURSION_COUNT",
            "RUST_TEST_THREADS",
            "STARSHIP_SESSION_KEY",
            "ZELLIJ",
            "ZELLIJ_PANE_ID",
            "__MISE_DIFF",
            "npm_lifecycle_event",
        ] {
            assert!(is_of_a_session(name), "{name}");
        }
        // Some look like them, and somebody could mean something with them.
        for name in ["MISE_ENV", "NVIM_SDK", "RUST_TARGET_PATH", "RUST_TEST", "INVOCATION"] {
            assert!(!is_of_a_session(name), "{name}");
        }
    }
}
