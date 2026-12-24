//! Whose program it is. macOS writes that down as a requirement: every version of the program meets it, and no program of
//! anybody else does.

/// The requirement of a program that somebody signed with a certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer(String);

impl Signer {
    /// From what `codesign -d -r-` says of a program. None if no certificate is in it, so that it tells nobody apart. That
    /// of a program that nobody signed is met by that very copy alone.
    pub fn read(said: &str) -> Option<Self> {
        // It is behind a "#" when macOS made it up by itself.
        let lines = said.lines().map(|line| line.trim_start_matches("# "));
        let requirement = lines.filter_map(|line| line.strip_prefix("designated => ")).next()?;
        let is_signed = rules(requirement).split_whitespace().any(|word| matches!(word, "certificate" | "anchor"));
        is_signed.then(|| Self(requirement.to_owned()))
    }

    /// In the words of `codesign`.
    pub fn requirement(&self) -> &str {
        &self.0
    }

    /// For a test, which has no certificate: whoever calls a program so is its signer.
    #[cfg(all(test, target_os = "macos"))]
    pub fn named(identifier: &str) -> Self {
        Self(format!("identifier \"{identifier}\""))
    }
}

/// A requirement without its names, which are in quotes and can be anything.
fn rules(requirement: &str) -> String {
    requirement.split('"').step_by(2).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_was_signed_says_by_whom() {
        for requirement in [
            r#"identifier "org.example.program" and certificate leaf = H"d40bfc3f9b7e4c1b3c1f3c0f6a0f7c0e6f1f2a3b""#,
            r#"identifier "com.apple.calculator" and anchor apple"#,
            r#"identifier "org.example.program" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[subject.OU] = ABCDE12345"#,
        ] {
            let signer = Signer::read(&format!("designated => {requirement}\n")).unwrap();
            assert_eq!(signer.requirement(), requirement);
        }
    }

    #[test]
    fn a_program_that_nobody_signed_is_nobodys() {
        for said in [
            "# designated => cdhash H\"5c65bd812313942b693eff6f004f9c19c97f4ff0\" or cdhash H\"334b1c17\"\n",
            // Anybody can call a program that.
            "designated => identifier \"org.example.program\"\n",
            "designated => identifier \"certificate leaf anchor apple\"\n",
            "",
            "chispa: code object is not signed at all\n",
        ] {
            assert_eq!(Signer::read(said), None, "{said}");
        }
    }
}
