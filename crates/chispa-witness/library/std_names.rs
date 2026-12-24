//! What the names of some functions of the standard library of Rust say about who asks for all the variables.

/// Who asks.
#[derive(Debug, PartialEq)]
pub enum Asker {
    /// `Command`, for a program that it starts. It tells nobody what it saw.
    ForAProgram,
    /// `std::env::vars_os`, for whoever called it.
    ForWhoeverCalls,
    Anybody,
}

/// Understands the name of a function, in either of the two ways that rustc has to write them. If it is not one of
/// those that we know, it can be anybody.
pub fn who_is(name: &[u8]) -> Asker {
    let Some(mut path) = inside_std(name) else { return Asker::Anybody };
    if path.starts_with(b"3env7vars_os") {
        return Asker::ForWhoeverCalls;
    }
    // The module with `Command` has been in several places.
    for folder in [&b"3sys"[..], b"10sys_common", b"3pal", b"4unix"] {
        path = path.strip_prefix(folder).unwrap_or(path);
    }
    if path.starts_with(b"7process") { Asker::ForAProgram } else { Asker::Anybody }
}

/// The path of a function inside the standard library, if that is where it is.
fn inside_std(name: &[u8]) -> Option<&[u8]> {
    if let Some(path) = name.strip_prefix(b"_ZN3std") {
        return Some(path);
    }
    // Before the name of the first crate there is a C, and which version of it this is.
    let from_crate = name.strip_prefix(b"_R")?.splitn(2, |it| *it == b'C').nth(1)?;
    from_crate.splitn(2, |it| *it == b'_').nth(1)?.strip_prefix(b"3std")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_asks_for_the_variables() {
        for (name, expected) in [
            ("_RNvNtCslElat0oqjV8_3std3env7vars_os", Asker::ForWhoeverCalls),
            ("_ZN3std3env7vars_os17h0123456789abcdefE", Asker::ForWhoeverCalls),
            ("_RNvMs_NtNtNtNtCslElat0oqjV8_3std3sys7process4unix6commonNtB4_7Command11capture_env", Asker::ForAProgram),
            ("_ZN3std3sys7process4unix6common7Command11capture_env17h0123456789abcdefE", Asker::ForAProgram),
            ("_ZN3std10sys_common7process10CommandEnv7capture17h0123456789abcdefE", Asker::ForAProgram),
            ("_ZN3std3sys3pal4unix7process14process_common7Command17h0123456789abcdefE", Asker::ForAProgram),
            ("_RNvNtCslElat0oqjV8_3std3env3var", Asker::Anybody),
            ("_RNvNtNtCs1234_7another3std7process5start", Asker::Anybody),
            ("_RNvNtCs1234_6mylib3env7vars_os", Asker::Anybody),
            ("_ZN5mylib7process5start17h0123456789abcdefE", Asker::Anybody),
            ("main", Asker::Anybody),
            ("_R", Asker::Anybody),
            ("", Asker::Anybody),
        ] {
            assert_eq!(who_is(name.as_bytes()), expected, "{name}");
        }
    }
}
