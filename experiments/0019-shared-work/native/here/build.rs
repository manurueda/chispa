fn main() {
    println!("cargo:rerun-if-changed=c");
    cc::Build::new().file("c/where.c").file("c/plain.c").file("c/add.S").compile("where");
}
