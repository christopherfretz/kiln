//! The ELF evidence used by the compiler identity query. The file is read
//! as bytes. The query never loads it or opens its shared libraries.
//! The facts a GCC driver stores about itself also pick its installation
//! ([`crate::gcc_selection`], WP-5681).

use std::ffi::CStr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::{UnknownReason, io_reason};

const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_DYNAMIC: u32 = 6;
const SHT_DYNSYM: u32 = 11;
const DT_NEEDED: u64 = 1;

pub(super) enum Driver {
    Clang { clang_major: Major, llvm_major: Major },
    Gcc(GccDriver),
}

/// What a GCC driver's `.rodata` says about the driver.
#[derive(Default)]
pub(crate) struct GccDriver {
    /// The version, when the resolved name's suffix confirms it.
    version: Option<(u32, u32, u32)>,
    /// Every whole string of the form `<major>.<minor>.<patch>`. The
    /// driver's own version is one; a real driver also holds an unrelated
    /// one (`2.1.0`).
    pub(crate) versions: Vec<String>,
    /// Every whole string that could be a target triple. The driver's own
    /// target (`DEFAULT_TARGET_MACHINE`) is one.
    pub(crate) triples: Vec<String>,
    /// The command line GCC was configured with, what `-v` prints after
    /// `Configured with: `. `None` when no string looks like one, or
    /// several do.
    pub(crate) configured: Option<String>,
    /// The package version that `--version` prints is Debian's or
    /// Ubuntu's.
    pub(crate) debian: bool,
}

impl GccDriver {
    pub(super) fn version(&self) -> Option<(u32, u32, u32)> {
        self.version
    }
}

pub(super) type Major = Result<Option<u32>, UnknownReason>;

pub(super) fn inspect(path: &Path) -> Result<Driver, UnknownReason> {
    let mut file = File::open(path).map_err(|e| io_reason(&e))?;
    let mut magic = [0; 4];
    if file.read(&mut magic).map_err(|e| io_reason(&e))? < magic.len() {
        return Err(UnknownReason::UnsupportedExecutable);
    }
    if magic.starts_with(b"#!")
        || path.file_name().and_then(|s| s.to_str()).is_some_and(crate::args::is_compiler_launcher)
    {
        return Err(UnknownReason::Wrapper);
    }
    if magic != *b"\x7fELF" {
        return Err(UnknownReason::UnsupportedExecutable);
    }
    let mut elf = Elf::open(file).ok_or(UnknownReason::UnsupportedExecutable)?;
    if elf.defines_clang_main() {
        return Ok(elf.clang_driver());
    }
    let data = elf
        .named_section(b".rodata")
        .and_then(|section| elf.read(section))
        .ok_or(UnknownReason::UnrecognizedDriver)?;
    let expected = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.rsplit_once('-'))
        .and_then(|(_, n)| decimal(n.as_bytes()));
    gcc_driver_data(&data, expected).ok_or(UnknownReason::UnrecognizedDriver)
}

// Diagnostic formats only the GCC driver (gcc.cc) prints. Each is passed by
// pointer to a printf-style function, so it stays a whole NUL-terminated
// string in `.rodata` on every target. Strings that the driver copies with a
// known length, such as `COLLECT_GCC=`, are not evidence: x86-64 GCC inlines
// those copies as immediates and unterminated vector loads.
const GCC_DRIVER_FORMATS: [&[u8]; 4] = [
    b"gcc version %s %s\n",
    b"gcc driver version %s %sexecuting gcc version %s\n",
    b"Configured with: %s\n",
    b"Thread model: %s\n",
];

fn gcc_driver_data(data: &[u8], expected: Option<u32>) -> Option<Driver> {
    let mut found = [false; GCC_DRIVER_FORMATS.len()];
    let mut read_version_next = false;
    let mut version = None;
    let mut driver = GccDriver::default();
    let mut configure_lines = 0;
    for string in strings(data) {
        // The first byte or the length rules out nearly every string.
        match string[0] {
            b'0'..=b'9' if version_triplet(string).is_some() => {
                driver.versions.push(String::from_utf8_lossy(string).into_owned());
            }
            b'a'..=b'z' if triple_like(string) => {
                driver.triples.push(String::from_utf8_lossy(string).into_owned());
            }
            b'(' if string.starts_with(b"(Debian") || string.starts_with(b"(Ubuntu") => {
                driver.debian = true;
            }
            _ => {}
        }
        if string.len() >= b"configure".len() && configure_line(string) {
            configure_lines += 1;
            driver.configured = Some(String::from_utf8_lossy(string).into_owned());
        }
        if read_version_next {
            version =
                Some(version_triplet(string).filter(|&(major, _, _)| expected == Some(major)));
            read_version_next = false;
        }
        if let Some(index) = GCC_DRIVER_FORMATS.iter().position(|&format| format == string) {
            found[index] = true;
        } else if string == b"%s %s%s\n" && version.is_none() && expected.is_some() {
            // GCC builds can place the version immediately after this
            // banner format, with zero padding for alignment.
            read_version_next = true;
        }
    }
    driver.version = version.flatten();
    driver.configured = driver.configured.filter(|_| configure_lines == 1);
    found.iter().all(|&found| found).then_some(Driver::Gcc(driver))
}

/// The non-empty runs between the NUL bytes of `data`. `CStr`'s search
/// takes a word at a time; `.rodata` is up to a megabyte.
fn strings(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = data;
    std::iter::from_fn(move || {
        rest = &rest[rest.iter().position(|&byte| byte != 0)?..];
        let end = CStr::from_bytes_until_nul(rest).map_or(rest.len(), CStr::count_bytes);
        let string;
        (string, rest) = rest.split_at(end);
        Some(string)
    })
}

/// `[<dir>/]configure <options>`. GCC stores `$0` and the options as the
/// build's shell had them, and quotes a `$0` with special characters.
fn configure_line(value: &[u8]) -> bool {
    let (program, end) = match value {
        [b'\'', quoted @ ..] => (quoted, b'\''),
        _ => (value, b' '),
    };
    let program = program.split(|&b| b == end).next().unwrap_or_default();
    program.strip_suffix(b"configure").is_some_and(|dir| dir.last().is_none_or(|&b| b == b'/'))
}

/// `<cpu>-<rest>` in the characters of a triple. The caller compares the
/// strings with the triples it knows.
fn triple_like(value: &[u8]) -> bool {
    value.iter().all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && value.contains(&b'-')
}

/// The little-endian ELF64 section information for a Linux executable.
/// Sectionless, unsupported and malformed executables have no proof here.
struct Elf {
    file: File,
    len: u64,
    sections: Vec<Section>,
    section_names: Section,
}

#[derive(Clone, Copy)]
struct Section {
    name: u32,
    kind: u32,
    offset: u64,
    size: u64,
    link: u32,
    entry_size: u64,
}

impl Elf {
    fn open(mut file: File) -> Option<Self> {
        let len = file.metadata().ok()?.len();
        file.rewind().ok()?;
        let mut header = [0; 64];
        file.read_exact(&mut header).ok()?;
        // Class, data encoding, version, executable/PIE and an entry point.
        if header.get(4..7)? != [2, 1, 1]
            || !matches!(word(&header, 16)?, 2 | 3)
            || quad(&header, 24)? == 0
            || word(&header, 58)? != 64
        {
            return None;
        }
        let offset = quad(&header, 40)?;
        let count = usize::from(word(&header, 60)?);
        let names = usize::from(word(&header, 62)?);
        let size = 64u64 * u64::try_from(count).ok()?;
        if offset == 0 || offset.checked_add(size)? > len || names >= count {
            return None;
        }
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut sections = Vec::with_capacity(count);
        let mut section = [0; 64];
        for _ in 0..count {
            file.read_exact(&mut section).ok()?;
            sections.push(Section {
                name: long(&section, 0)?,
                kind: long(&section, 4)?,
                offset: quad(&section, 24)?,
                size: quad(&section, 32)?,
                link: long(&section, 40)?,
                entry_size: quad(&section, 56)?,
            });
        }
        let section_names = sections[names];
        (section_names.kind == SHT_STRTAB).then_some(Self { file, len, sections, section_names })
    }

    fn read(&mut self, section: Section) -> Option<Vec<u8>> {
        // Bound memory even for a corrupted section table.
        if section.offset.checked_add(section.size)? > self.len || section.size > 64 * 1024 * 1024 {
            return None;
        }
        self.file.seek(SeekFrom::Start(section.offset)).ok()?;
        let mut bytes = vec![0; usize::try_from(section.size).ok()?];
        self.file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }

    fn named_section(&mut self, name: &[u8]) -> Option<Section> {
        let names = self.read(self.section_names)?;
        self.sections.iter().copied().find(|s| string_at(&names, s.name) == Some(name))
    }

    fn linked_strings(&mut self, section: Section) -> Option<Vec<u8>> {
        let strings = *self.sections.get(section.link as usize)?;
        if strings.kind != SHT_STRTAB {
            return None;
        }
        self.read(strings)
    }

    fn defines_clang_main(&mut self) -> bool {
        // Inspect the dynamic symbol table first, since it is much smaller
        // than the full symbol table in a non-stripped static build.
        for kind in [SHT_DYNSYM, SHT_SYMTAB] {
            let Some(section) =
                self.sections.iter().copied().find(|s| s.kind == kind && s.entry_size == 24)
            else {
                continue;
            };
            let (Some(symbols), Some(strings)) = (self.read(section), self.linked_strings(section))
            else {
                continue;
            };
            if symbols.chunks_exact(24).any(|s| {
                s[4] & 0xf == 2
                    && word(s, 6).is_some_and(|index| index != 0)
                    && long(s, 0).and_then(|i| string_at(&strings, i)).is_some_and(|name| {
                        matches!(
                            name,
                            b"_Z10clang_mainiPPcRKN4llvm11ToolContextE" | b"_Z10clang_mainiPPc"
                        )
                    })
            }) {
                return true;
            }
        }
        false
    }

    fn clang_driver(&mut self) -> Driver {
        let mut clang = LibraryMajor::default();
        let mut llvm = LibraryMajor::default();
        if let Some(dynamic) =
            self.sections.iter().copied().find(|s| s.kind == SHT_DYNAMIC && s.entry_size == 16)
            && let (Some(entries), Some(strings)) =
                (self.read(dynamic), self.linked_strings(dynamic))
        {
            for entry in entries.chunks_exact(16) {
                if quad(entry, 0) == Some(DT_NEEDED)
                    && let Some(name) = quad(entry, 8)
                        .and_then(|i| u32::try_from(i).ok())
                        .and_then(|i| string_at(&strings, i))
                {
                    clang.add(library_major(name, b"libclang-cpp.so."));
                    llvm.add(library_major(name, b"libLLVM.so.").or_else(|| {
                        library_major(name.strip_suffix(b".so.1").unwrap_or(name), b"libLLVM-")
                    }));
                }
            }
        }
        Driver::Clang { clang_major: clang.proven(), llvm_major: llvm.proven() }
    }
}

#[derive(Default)]
struct LibraryMajor {
    value: Option<u32>,
    conflict: bool,
}

impl LibraryMajor {
    fn add(&mut self, major: Option<u32>) {
        if let Some(major) = major {
            self.conflict |= self.value.is_some_and(|old| old != major);
            self.value = Some(major);
        }
    }

    fn proven(self) -> Major {
        if self.conflict { Err(UnknownReason::ConflictingVersions) } else { Ok(self.value) }
    }
}

fn library_major(name: &[u8], prefix: &[u8]) -> Option<u32> {
    let version = name.strip_prefix(prefix)?;
    let mut parts = version.split(|&b| b == b'.');
    let major = decimal(parts.next()?)?;
    parts.all(|p| decimal(p).is_some()).then_some(major)
}

fn version_triplet(value: &[u8]) -> Option<(u32, u32, u32)> {
    let mut parts = value.split(|&b| b == b'.');
    let version = (decimal(parts.next()?)?, decimal(parts.next()?)?, decimal(parts.next()?)?);
    parts.next().is_none().then_some(version)
}

fn decimal(value: &[u8]) -> Option<u32> {
    if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(value).ok()?.parse().ok()
}

fn string_at(bytes: &[u8], start: u32) -> Option<&[u8]> {
    let tail = bytes.get(start as usize..)?;
    let end = tail.iter().position(|&b| b == 0)?;
    tail.get(..end)
}

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn quad(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Excerpts of Debian trixie's x86-64 `gcc-14` `.rodata`, in file order.
    // `COLLECT_GCC=` and `COLLECT_GCC_OPTIONS=` exist there only as
    // unterminated 16-byte vector-load chunks.
    const AMD64_GCC_14: &[u8] = b"gcc driver version %s %sexecuting gcc version %s\n\0\
        %s %s%s\n\0\x0014.2.0\0(Debian 14.2.0-19) \0\
        Configured with: %s\n\0Thread model: %s\n\0gcc version %s %s\n\0\
        COLLECT_AS_OPTIOCOLLECT_LTO_WRAPOFFLOAD_TARGET_N\x01\0\
        x86_64-linux-gnuCOLLECT_GCC_OPTI\xff\0";

    #[test]
    fn strings_between_nuls() {
        for data in [&b""[..], b"\0", b"\0\0a", b"a\0", b"a\0\0bc\0d", b"\0ab\0\0\0c\0\0"] {
            let split = data.split(|&byte| byte == 0).filter(|s| !s.is_empty());
            assert!(strings(data).eq(split), "{data:?}");
        }
    }

    #[test]
    fn gcc_version_requires_a_matching_resolved_file_suffix() {
        let data = AMD64_GCC_14;
        let version = |expected| match gcc_driver_data(data, expected) {
            Some(Driver::Gcc(driver)) => driver.version,
            _ => panic!("not a GCC driver"),
        };
        assert_eq!(version(Some(14)), Some((14, 2, 0)));
        assert_eq!(version(Some(13)), None);
        assert_eq!(version(None), None);
    }

    /// WP-5681: the stored versions and triples do not depend on the name.
    #[test]
    fn gcc_driver_lists_its_whole_versions_and_triples() {
        let mut data = AMD64_GCC_14.to_vec();
        data.extend_from_slice(b"2.1.0\0x86_64-linux-gnu\0--sysroot\0/x86_64-linux-gnu/\0");
        data.extend_from_slice(b"../lib/configure.x\0../src/configure -v --prefix=/usr\0");
        for expected in [None, Some(13), Some(14)] {
            let Some(Driver::Gcc(driver)) = gcc_driver_data(&data, expected) else {
                panic!("not a GCC driver");
            };
            assert_eq!(driver.versions, ["14.2.0", "2.1.0"]);
            // The chunk of `x86_64-linux-gnuCOLLECT_GCC_OPTI` is no triple.
            assert_eq!(driver.triples, ["x86_64-linux-gnu"]);
            assert_eq!(driver.configured.as_deref(), Some("../src/configure -v --prefix=/usr"));
        }
    }

    #[test]
    fn configure_lines() {
        for (text, want) in [
            ("../src/configure -v --prefix=/usr", true),
            ("/src/gcc/configure", true),
            ("gcc-13.3.0/configure --prefix=/usr", true),
            ("configure --prefix=/usr", true),
            ("'/a b/configure' --prefix=/usr", true),
            ("reconfigure --prefix=/usr", false),
            ("configured --prefix=/usr", false),
            ("../src/configure.gnu --prefix=/usr", false),
            ("not /configure", false),
            ("'/a b' /configure", false),
        ] {
            assert_eq!(configure_line(text.as_bytes()), want, "{text}");
        }

        // Two of them do not say which one is the driver's.
        let mut data = AMD64_GCC_14.to_vec();
        for (line, want) in
            [("./configure --a", Some("./configure --a")), ("./configure --b", None)]
        {
            data.extend_from_slice(line.as_bytes());
            data.push(0);
            let Some(Driver::Gcc(driver)) = gcc_driver_data(&data, None) else {
                panic!("not a GCC driver");
            };
            assert_eq!(driver.configured.as_deref(), want);
        }
    }

    #[test]
    fn gcc_driver_needs_every_whole_driver_format() {
        assert!(gcc_driver_data(AMD64_GCC_14, Some(14)).is_some());
        for format in GCC_DRIVER_FORMATS {
            let mut data = AMD64_GCC_14.to_vec();
            let at = data.windows(format.len()).position(|w| w == format).unwrap();
            // A truncated or merged string is not the format itself.
            data[at + format.len() - 1] = b'!';
            assert!(gcc_driver_data(&data, Some(14)).is_none());
        }
        // Whole `COLLECT_*` strings without the driver formats are not a
        // GCC driver either.
        let collect = b"COLLECT_GCC=\0COLLECT_GCC_OPTIONS=\0%s %s%s\n\0\x0014.2.0\0";
        assert!(gcc_driver_data(collect, Some(14)).is_none());
    }
}
