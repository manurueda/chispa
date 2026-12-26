use lib::{Log, five, four, log, one, six, three, two};

pub fn run() {
    println!("{} {} {}", one::area(1), two::area(1), three::area(1));
    println!("{} {} {}", four::name(1), five::name(1), six::Row::new().count());
    let mut log = Log::default();
    log::line(&mut log, "text");
    println!("{}", log.0);
}
