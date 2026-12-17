//! GPUI 0.2 pulls zed-async-tar, which calls only xattr::set. Redirect that
//! call to maintained xattr 1.x: 0.2.3 references a removed libc::ENOATTR on Linux.
//! No platform stubs: set still performs the real, non-dereferencing operation.
#[cfg(unix)]
pub use xattr_modern::set;
