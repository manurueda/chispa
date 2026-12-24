//! Which variables may change what a build or a test does.
//!
//! Any of them may, because a test can read whatever it wants. So all count, except those that say something only
//! about the terminal, the session or the person. If one is missing in this list, something is done again that did
//! not have to be. If one were here by mistake, an old answer would be taken for a new one.

/// Variables that do not count.
const APART: [&str; 101] = [
    // Every shell and every command has its own.
    "_",
    "OLDPWD",
    "PWD",
    "SHLVL",
    "TEMP",
    "TMP",
    "TMPDIR",
    // How things look, and what opens them.
    "COLORTERM",
    "COLUMNS",
    "EDITOR",
    "FPATH",
    "INFOPATH",
    "LESS",
    "LESSCHARSET",
    "LESSCLOSE",
    "LESSHISTFILE",
    "LESSOPEN",
    "LINES",
    "LSCOLORS",
    "LS_COLORS",
    "MANPATH",
    "PAGER",
    "PROMPT",
    "PROMPT_COMMAND",
    "PS1",
    "TERM",
    "TERMINAL_EMULATOR",
    "VISUAL",
    // What a shell remembers.
    "HISTCMD",
    "HISTCONTROL",
    "HISTFILE",
    "HISTFILESIZE",
    "HISTIGNORE",
    "HISTSIZE",
    "HISTTIMEFORMAT",
    "HIST_STAMPS",
    // The session.
    "AI_AGENT",
    "COMMAND_MODE",
    "COREPACK_ENABLE_AUTO_PIN",
    "DISPLAY",
    "GPG_AGENT_INFO",
    "GPG_TTY",
    "INSIDE_EMACS",
    "LaunchInstanceID",
    "MallocNanoZone",
    "NoDefaultCurrentDirectoryInExePath",
    "OSLogRateLimit",
    "SECURITYSESSIONID",
    "SSH_AGENT_LAUNCHER",
    "SSH_AGENT_PID",
    "SSH_ASKPASS",
    "SSH_ASKPASS_REQUIRE",
    "SSH_AUTH_SOCK",
    "SSH_CLIENT",
    "SSH_CONNECTION",
    "SSH_ORIGINAL_COMMAND",
    "SSH_TTY",
    "STY",
    "TRACEPARENT",
    "TRACESTATE",
    "WINDOWID",
    "XDG_RUNTIME_DIR",
    // Git sets these for its hooks. Others that start in the same way are of a project, such as `GIT_HASH`.
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CHERRY_PICK_HELP",
    "GIT_COMMON_DIR",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_EXEC_PATH",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_INTERNAL_SUPER_PREFIX",
    "GIT_LITERAL_PATHSPECS",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PAGER_IN_USE",
    "GIT_PREFIX",
    "GIT_QUARANTINE_PATH",
    "GIT_REFLOG_ACTION",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
    // Whom Git asks, and how it looks.
    "GIT_ASKPASS",
    "GIT_EDITOR",
    "GIT_MERGE_AUTOEDIT",
    "GIT_OPTIONAL_LOCKS",
    "GIT_PAGER",
    "GIT_SEQUENCE_EDITOR",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_SSH_VARIANT",
    "GIT_TERMINAL_PROMPT",
    // Where things are built and how many at a time, and not what.
    "CARGO_BUILD_BUILD_DIR",
    "CARGO_BUILD_JOBS",
    "CARGO_BUILD_TARGET_DIR",
    "CARGO_MAKEFLAGS",
    "CARGO_TARGET_DIR",
    "MAKEFLAGS",
    "MFLAGS",
    // What these lead to counts, and not how they say it.
    "CARGO_HOME",
    "DEVELOPER_DIR",
    "PATH",
    "SDKROOT",
];

/// The same, for all that start in this way. So none may be how a project would call one of its own.
const FAMILIES: [&str; 49] = [
    "ALACRITTY_",
    "ATUIN_",
    "BASH_",
    "CHISPA_",
    "CLAUDE",
    "CODEX_",
    "COPILOT_",
    "CURSOR_",
    "DBUS_",
    "DIRENV_",
    "ELECTRON_",
    "FNM_",
    "FZF_",
    "GEMINI_CLI",
    "GHOSTTY_",
    // Git says who writes a commit and what it merges.
    "GITHEAD_",
    "GIT_AUTHOR_",
    "GIT_COMMITTER_",
    "GIT_PUSH_",
    "GIT_TRACE",
    "HOMEBREW_",
    "INTELLIJ_",
    "ITERM_",
    "KITTY_",
    "KONSOLE_",
    "LC_TERMINAL",
    "LESS_TERMCAP_",
    "MISE_",
    "NVIM",
    "NVM_",
    "P9K_",
    "PYENV_",
    "STARSHIP_",
    "TERM_",
    "TMUX",
    "VSCODE_",
    "VTE_",
    "WARP_",
    "WAYLAND_",
    "WEZTERM_",
    "XDG_SESSION_",
    "XPC_",
    "ZELLIJ",
    "ZSH",
    "__CF",
    "__INTELLIJ_",
    "npm_",
    // Cargo and rustup set these for what they run, and what they choose is asked in another way.
    "CARGO_TERM_",
    "RUSTUP_",
];

/// Whether a variable may change what a program does.
pub fn matters(name: &str) -> bool {
    // By its key a test knows whether it can ask a service, and agents and their services have the same names.
    let is_key = name.ends_with("_API_KEY");
    is_key || !APART.contains(&name) && !FAMILIES.iter().any(|it| name.starts_with(it))
}

/// Cargo sets these for what it runs, and they are about that package. Somebody who runs us with `cargo run` has them.
pub(crate) fn is_of_a_package(name: &str) -> bool {
    matches!(name, "CARGO" | "CARGO_BIN_NAME" | "CARGO_CRATE_NAME" | "CARGO_PRIMARY_PACKAGE" | "RUST_RECURSION_COUNT")
        || name.starts_with("CARGO_PKG_")
        || name.starts_with("CARGO_MANIFEST_")
}
