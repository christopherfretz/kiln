//! The `kiln` and `kiln++` executables (one driver, two names, as clang and
//! clang++). See `spec/driver.md` "Driver modes"; the body is
//! [`kiln_driver::entry::main`], which a wrapper with an in-process back
//! end (spec/driver.md "In-process back end") calls too.
#![forbid(unsafe_code)]

/// The cargo profile this binary was built with (build.rs), to be found by
/// its text: `cargo xtask ci --step oven-guard` compares instruction counts
/// and refuses a binary of another profile than its baseline's.
#[used]
static BUILD_PROFILE: &str = concat!("kiln-build-profile=", env!("KILN_BUILD_PROFILE"), ";");

fn main() {
    kiln_driver::entry::main()
}
