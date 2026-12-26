//! Why something happened, for somebody who must not learn what things are called here.
//!
//! A reason names files, crates, variables and machines, and nobody can tell where in a sentence they are. So only the
//! words come out that we write ourselves. If there is a new one that is not in the list, the sentence says less, and
//! nobody learns anything. The only names that come out are those that are one of these words, as that of the crate
//! `log`.

/// The words of our reasons, here and in `chispa-witness`, and of what the system says most when something cannot be.
const OURS: &str = "\
    a about above accept accepts address all allowed also always an and another answer any anybody appear ar are \
    asks assembler at attributes away be because been before behind being brings brought by byte bytes C cache call \
    called calls came can cannot Cargo cc change changed changes chooses CLANG_CONFIG_PATH Clippy code comes \
    compiled compiler COMPILER_PATH compiles compiling configuration connected connection connects copies copy could \
    crate damaged date debug denied depends describe device did directory do documentation does done down drawn \
    dynamic each edit edits else emits end ended error every everything existence expect expected file files first \
    folder folders for forgotten found from function functions gets git gives go goes group had happened has have \
    head here host how if in incremental information input inputs inside installed into is it its itself just kept \
    kernel kind know knows large layout leads leaves left let libraries library like link linked linker links list \
    little LLVM loads locked log look looks machine macOS macro macros made make makes many may meantime memory \
    message messages mistake moment more moved moves much mystery name named names network never next No no nobody \
    not nothing now nowhere numbers object objects odd of on one ones only opened opens option options or other \
    others our ours OUT_DIR own package part PATH path Permission place places printed prints process processors \
    profile program programs put puts question read reads real release remembers result running runs Rust \
    RUST_TARGET_PATH rustc said same say says script second secret see seen sees selected sends servers set \
    several shares shows signal \
    signatures since size so some somebody something somewhere source sources space stack standard start started \
    starts static statically stopped store stored such SYSROOT system takes target tell temporary terminal text than \
    that the them there these they things this those thread through time to too toolchain TOOLCHAINS tools two \
    understand understands unknown until up updated us use users uses value variable variables verbatim version very \
    waited wants was way we went were what when where whether which while who why width with without work worked \
    working works workspace worktree worktrees would write writes writing written wrong Xcode xcrun yet";

/// What there is in the place of the rest.
const HIDDEN: &str = "…";

/// The same sentence without any word that is not ours.
pub(crate) fn without_names(reason: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in reason.split_whitespace() {
        let bare = word.trim_end_matches([',', ':', '.']);
        if OURS.split_whitespace().any(|it| it == bare) {
            words.push(word.into());
            continue;
        }
        // A path can have spaces.
        words.pop_if(|it| it.starts_with(HIDDEN));
        words.push(format!("{HIDDEN}{}", &word[bare.len()..]));
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_says_what_happened_and_not_with_what() {
        for (reason, expected) in [
            ("nobody had compiled this yet", "nobody had compiled this yet"),
            ("quokka/src/lib.rs changed", "… changed"),
            ("the variable QUOKKA_KEY changed", "the variable … changed"),
            (
                "calls `quokka_open`, and we do not know what that looks at",
                "calls …, and we do not know what that looks at",
            ),
            ("/Volumes/Our Quokkas/2026, final/key.pem cannot be read: No such file", "… cannot be read: No such file"),
            (
                "connects to 10.1.2.3:443, which is not one of its own servers",
                "connects to …, which is not one of its own servers",
            ),
            ("looks for quokka.example in the network", "looks for … in the network"),
        ] {
            assert_eq!(without_names(reason), expected);
        }
    }

    /// Whoever calls something `file.` or `PATH=quokka` has not found a way around the list.
    #[test]
    fn a_word_of_ours_with_something_else_is_not_ours() {
        for name in
            ["file/quokka", "PATH=quokka", "quokka-file", "log.quokka", "file:quokka", "File", "`file`", "./file"]
        {
            assert_eq!(without_names(name), "…", "{name}");
        }
    }

    #[test]
    fn a_name_can_be_anything() {
        for (reason, expected) in [("", ""), (" \n", ""), ("«quokka» 🦘\tchanged", "… changed"), (".,:", "….,:")]
        {
            assert_eq!(without_names(reason), expected);
        }
    }
}
