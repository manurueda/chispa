//! Brings things that others get with a star.

pub use dep::more;

pub trait Size {
    fn size(&self) -> usize;
}

impl Size for str {
    fn size(&self) -> usize {
        self.len()
    }
}

impl<T> Size for [T] {
    fn size(&self) -> usize {
        count(self) * scale()
    }
}

impl<T: Size + ?Sized> Size for &T {
    fn size(&self) -> usize {
        (**self).size()
    }
}

fn count<T>(items: &[T]) -> usize {
    items.len()
}

fn scale() -> usize {
    2
}
