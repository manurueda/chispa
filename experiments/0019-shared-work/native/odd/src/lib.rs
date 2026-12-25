//! What `built` wrote, and a use of everything else, so that the linker has something to do.

pub mod built {
    include!(concat!(env!("OUT_DIR"), "/built.rs"));
}

pub use {aws_lc_sys, blake3, bzip2_sys, libgit2_sys, libsqlite3_sys, libz_ng_sys, onig_sys, openssl_sys, psm, ring};
pub use {tikv_jemalloc_sys, zstd_sys};

#[test]
fn it_links() {
    assert!(unsafe { libsqlite3_sys::sqlite3_libversion_number() } > 0);
    assert!(unsafe { zstd_sys::ZSTD_versionNumber() } > 0);
    assert_eq!(blake3::hash(b"a"), blake3::hash(b"a"));
}
