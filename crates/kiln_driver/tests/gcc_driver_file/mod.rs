//! A file with the evidence of a GCC driver and nothing to run: what kiln
//! reads in one (WP-5681), without a real compiler's bytes.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

/// An executable ELF file whose `.rodata` holds the strings `rodata`.
fn elf(rodata: &[u8]) -> Vec<u8> {
    const NAMES: &[u8] = b"\0.shstrtab\0.rodata\0";
    let mut elf = vec![0u8; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    elf[16] = 3; // e_type: ET_DYN
    elf[24] = 1; // e_entry
    elf[58] = 64; // e_shentsize
    elf[60] = 3; // e_shnum
    elf[62] = 1; // e_shstrndx
    let mut sections = vec![0u8; 3 * 64];
    for (i, (name, kind, contents)) in [(1u8, 3u8, NAMES), (11, 1, rodata)].iter().enumerate() {
        let section = &mut sections[(i + 1) * 64..];
        section[0] = *name;
        section[4] = *kind;
        section[24..32].copy_from_slice(&(elf.len() as u64).to_le_bytes());
        section[32..40].copy_from_slice(&(contents.len() as u64).to_le_bytes());
        elf.extend_from_slice(contents);
    }
    let table = elf.len() as u64;
    elf[40..48].copy_from_slice(&table.to_le_bytes());
    elf.extend_from_slice(&sections);
    elf
}

/// The driver of GCC `version` for `triple`. An empty `version` is a
/// driver that does not store one. As in Debian's `g++-14`, there are
/// also a `13` and a `2.1.0` that say nothing about the driver. It was
/// configured without a word about where its C++ headers are.
pub fn gcc_driver(version: &str, triple: &str) -> Vec<u8> {
    configured_gcc_driver(version, triple, "../src/configure -v --enable-languages=c,c++")
}

/// [`gcc_driver`] with the line it was `configured` with, the one `-v`
/// prints. An empty one is a driver that does not store it.
pub fn configured_gcc_driver(version: &str, triple: &str, configured: &str) -> Vec<u8> {
    packaged_gcc_driver(version, triple, configured, "(GCC) ")
}

/// [`configured_gcc_driver`] with its `package` version.
pub fn packaged_gcc_driver(
    version: &str,
    triple: &str,
    configured: &str,
    package: &str,
) -> Vec<u8> {
    let rodata = format!(
        "gcc driver version %s %sexecuting gcc version %s\n\0%s %s%s\n\0\0\0{version}\0\
         Configured with: %s\n\0Thread model: %s\n\0gcc version %s %s\n\0\
         13\x002.1.0\0{triple}\0{configured}\0{package}\0"
    );
    elf(rodata.as_bytes())
}

/// An executable that is no compiler driver.
#[allow(dead_code, reason = "used by one of the two test crates that include this file")]
pub fn other_program() -> Vec<u8> {
    elf(b"no compiler\0")
}

/// Writes `bytes` to `path` as an executable file, with its directories.
pub fn install(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The installation `<prefix>/lib/gcc/<triple>/<version>` with a
/// `<iostream>` that defines `GCC_HEADERS` to `mark`. Returns its path.
pub fn installation(prefix: &Path, triple: &str, version: &str, mark: u32) -> String {
    let gcc = prefix.join("lib/gcc").join(triple).join(version);
    fs::create_dir_all(&gcc).unwrap();
    fs::write(gcc.join("crtbegin.o"), "").unwrap();
    headers(&prefix.join("include/c++").join(version), triple, mark);
    gcc.to_str().unwrap().to_owned()
}

/// A libstdc++ directory with an `<iostream>` that defines `GCC_HEADERS`
/// to `mark`.
pub fn headers(dir: &Path, triple: &str, mark: u32) {
    fs::create_dir_all(dir.join(triple)).unwrap();
    fs::create_dir_all(dir.join("backward")).unwrap();
    fs::write(dir.join("iostream"), format!("#define GCC_HEADERS {mark}\n")).unwrap();
}
