//! Here is the function.

pub struct Late(pub u16);
pub struct Stamp;

pub fn stamp() -> u32 {
    sized!(Late);
    worth!(Stamp = 4);
    u32::from(Late(1)) + spare()
}

fn spare() -> u32 {
    3
}
