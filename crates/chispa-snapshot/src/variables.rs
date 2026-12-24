//! Which variables may change what a build or a test does.
//!
//! Any of them may, because a test can read whatever it wants. So all count, except those that say something only
//! about the terminal, the session or the person. If one is missing in this list, something is done again that did
//! not have to be. If one were here by mistake, an old answer would be taken for a new one.

/// Variables that do not count.
const APART: [&str; 49] = [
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
    // The session.
    "AI_AGENT",
    "COMMAND_MODE",
    "COREPACK_ENABLE_AUTO_PIN",
    "DISPLAY",
    "INSIDE_EMACS",
    "LaunchInstanceID",
    "MallocNanoZone",
    "NoDefaultCurrentDirectoryInExePath",
    "OSLogRateLimit",
    "SECURITYSESSIONID",
    "STY",
    "TRACEPARENT",
    "TRACESTATE",
    "WINDOWID",
    "XDG_RUNTIME_DIR",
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

/// The same, for all that start in this way.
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
    "GEMINI_",
    "GHOSTTY_",
    // Git sets them for its hooks.
    "GIT_",
    "GPG_",
    "HIST",
    "HOMEBREW_",
    "INTELLIJ_",
    "ITERM_",
    "KITTY_",
    "KONSOLE_",
    "LC_TERMINAL",
    "LESS",
    "MISE_",
    "NVIM",
    "NVM_",
    "OTEL_",
    "P9K_",
    "PYENV_",
    "SSH_",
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
    !APART.contains(&name) && !FAMILIES.iter().any(|it| name.starts_with(it))
}

/// Cargo sets these for what it runs, and they are about that package. Somebody who runs us with `cargo run` has them.
pub(crate) fn is_of_a_package(name: &str) -> bool {
    matches!(name, "CARGO" | "CARGO_BIN_NAME" | "CARGO_CRATE_NAME" | "CARGO_PRIMARY_PACKAGE" | "RUST_RECURSION_COUNT")
        || name.starts_with("CARGO_PKG_")
        || name.starts_with("CARGO_MANIFEST_")
}
