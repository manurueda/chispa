use lib::{ACTIONS, GREETING, Level, NAMES, RAW, Table, WIDTH, area, call, calls};

const GRID: [u8; area(2)] = [WIDTH as u8; area(2)];

unsafe extern "C" {
    fn chispa_sample_total(a: u32) -> u32;
}

pub fn run() {
    println!("{GRID:?} {GREETING} {}", NAMES.join("+"));
    println!("{} {} {}", call(), call(), calls());
    let mut table = Table::EMPTY;
    table.add(3);
    println!("{:?} {}", table.rows, table.total());
    println!("{:?}", ACTIONS.map(|it| it(10)));
    println!("{} {}", Level::Low as u8, Level::High as u8);
    println!("{} {}", unsafe { RAW }, unsafe { chispa_sample_total(1) });
}
