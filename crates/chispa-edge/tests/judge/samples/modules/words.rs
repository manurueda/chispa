//! A module with another one in its own file.

pub mod letters;

pub trait Words {
    fn words(&self) -> usize;
}

impl Words for str {
    fn words(&self) -> usize {
        self.split(' ').filter(|it| !it.is_empty()).count()
    }
}

pub fn longest<'a>(text: &'a str) -> &'a str {
    let mut best = "";
    for word in text.split(' ') {
        if letters::count(word) > letters::count(best) {
            best = word;
        }
    }
    best
}
