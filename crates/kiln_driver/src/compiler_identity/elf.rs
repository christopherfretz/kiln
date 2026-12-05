//! The ELF evidence used by the compiler identity query. The file is read
//! as bytes. The query never loads it or opens its shared libraries.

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
    Gcc(Option<(u32, u32, u32)>),
}

pub(super) type Major = Result<Option<u32>, UnknownReason>;

pub(super) fn inspect(path: &Path) -> Result<Driver, UnknownReason> {
    let mut file = File::open(path).map_err(|e| io_reason(&e))?;
    let mut magic = [0; 4];
    if file.read(&mut magic).map_err(|e| io_reason(&e))? < magic.len() {
        return Err(UnknownReason::UnsupportedExecutable);
    }
    if magic.starts_with(b"#!")
        || matches!(
            path.file_name().and_then(|s| s.to_str()),
            Some("ccache" | "distcc" | "sccache" | "icecc")
        )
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

fn gcc_driver_data(data: &[u8], expected: Option<u32>) -> Option<Driver> {
    let mut collect_gcc = false;
    let mut collect_options = false;
    let mut version_banner = false;
    let mut read_version_next = false;
    let mut version = None;
    for string in data.split(|&byte| byte == 0).filter(|s| !s.is_empty()) {
        if read_version_next {
            version =
                Some(version_triplet(string).filter(|&(major, _, _)| expected == Some(major)));
            read_version_next = false;
        }
        match string {
            b"COLLECT_GCC=" => collect_gcc = true,
            b"COLLECT_GCC_OPTIONS=" => collect_options = true,
            b"gcc version %s %s\n" => version_banner = true,
            // GCC builds can place the version immediately after this
            // banner format, with zero padding for alignment.
            b"%s %s%s\n" if version.is_none() && expected.is_some() => read_version_next = true,
            _ => {}
        }
    }
    (collect_gcc && collect_options && version_banner).then_some(Driver::Gcc(version.flatten()))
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

    #[test]
    fn gcc_version_requires_a_matching_resolved_file_suffix() {
        let data =
            b"COLLECT_GCC=\0gcc version %s %s\n\0%s %s%s\n\0\0\x0014.2.0\0COLLECT_GCC_OPTIONS=\0";
        assert!(matches!(gcc_driver_data(data, Some(14)), Some(Driver::Gcc(Some((14, 2, 0))))));
        assert!(matches!(gcc_driver_data(data, Some(13)), Some(Driver::Gcc(None))));
        assert!(matches!(gcc_driver_data(data, None), Some(Driver::Gcc(None))));
    }
}
