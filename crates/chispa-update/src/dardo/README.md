# From Dardo

`signer.rs` and `version.rs` come from [Dardo](https://github.com/manurueda/dardo), an app that keeps itself up to date in the same way, at commit `0a036e39` (`mac/update/src`). Its licence is MIT, in [LICENSE](LICENSE).

**Why copied:** what macOS says about a signature has cases that are easy to get wrong, and Dardo's tests know them. A crate of its own for two small files would be more to look after.

**What we changed:** the layout and the words of the comments, and what nobody uses here is gone: which of two certificates an app has.
