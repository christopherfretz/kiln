//! Response files (`@file`), as clang's driver expands them
//! (`llvm::cl::ExpansionContext::expandResponseFiles` with the GNU
//! tokenizer): spec/driver.md "Response files".
//!
//! [`expand_with`] reads each file through a hook the embedder supplies
//! (clang's expansion over a virtual file system) and reports the files it
//! read; [`expand`] and [`expand_in`] read the host's file system.

use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};

/// Bound expansion even for read hooks that return ever-new paths.
/// Clang has no such bound.
const MAX_DEPTH: usize = 512;

/// What a read hook answers for one response file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RspFile {
    /// The file's bytes.
    Bytes(Vec<u8>),
    /// There is no such file: the `@file` stays as written (it is then an
    /// input that does not exist), as in clang and libiberty.
    Missing,
    /// The file exists but cannot be read (a directory, no permission, a
    /// path through a file): the expansion stops with
    /// [`RspError::Unreadable`]. The text is the reason as clang prints
    /// it (`strerror`: `Is a directory`).
    Unreadable(String),
}

/// The result of [`expand_with`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Expansion {
    /// The arguments with every readable `@file` replaced by its words.
    pub words: Vec<String>,
    /// The response files read, in the order read (a nested one after the
    /// file that names it), each as the path the hook was asked for.
    pub files: Vec<PathBuf>,
}

/// Why an expansion stopped. The executable prints the error and exits with 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RspError {
    /// A response file exists but could not be read.
    Unreadable {
        /// The path the hook was asked for.
        path: PathBuf,
        /// The reason ([`RspFile::Unreadable`]).
        reason: String,
    },
    /// A response file names itself, directly or through other ones.
    Recursive {
        /// The path of the `@file` that would be read again.
        path: PathBuf,
    },
    /// A chain of distinct response files exceeded the nesting limit.
    NestingLimit {
        /// The path of the first response file beyond the limit.
        path: PathBuf,
    },
    /// A response file with a UTF-16 byte-order mark did not decode.
    InvalidUtf16 {
        /// The path the hook was asked for.
        path: PathBuf,
    },
    /// A response file's bytes cannot be represented by UTF-8 arguments.
    InvalidUtf8 {
        /// The path the hook was asked for.
        path: PathBuf,
    },
}

impl fmt::Display for RspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // clang's own wording, its typo included.
        match self {
            RspError::Unreadable { path, reason } => {
                write!(f, "cannot not open file '{}': {reason}", path.display())
            }
            RspError::Recursive { path } => {
                write!(f, "recursive expansion of: '{}'", path.display())
            }
            RspError::NestingLimit { path } => {
                write!(f, "response file nesting exceeds {MAX_DEPTH} files at '{}'", path.display())
            }
            RspError::InvalidUtf16 { .. } => f.write_str("Could not convert UTF16 to UTF8"),
            RspError::InvalidUtf8 { path } => {
                write!(f, "response file '{}' is not valid UTF-8", path.display())
            }
        }
    }
}

impl std::error::Error for RspError {}

/// `argv` with each `@file` argument replaced by the arguments in `file`,
/// recursively, read from the process's current directory. An `@file`
/// that cannot be read stays as it is ([`expand_checked`] reports it).
#[must_use]
pub fn expand(argv: &[String]) -> Vec<String> {
    expand_in(argv, &kiln_source::WorkDir::process())
}

/// [`expand`] with every relative `@file` read from `work_dir` (a library
/// entry's working directory, spec/driver.md "Working directory"). On an
/// error, `argv` is returned as it is.
#[must_use]
pub fn expand_in(argv: &[String], work_dir: &kiln_source::WorkDir) -> Vec<String> {
    expand_checked(argv, work_dir).map_or_else(|_| argv.to_vec(), |e| e.words)
}

/// [`expand_with`] over the host's file system, relative names joined
/// onto `work_dir` (made absolute, as clang does, when it can be read).
///
/// # Errors
/// As [`expand_with`].
pub fn expand_checked(
    argv: &[String],
    work_dir: &kiln_source::WorkDir,
) -> Result<Expansion, RspError> {
    if !has_response_file(argv) {
        return Ok(Expansion { words: argv.to_vec(), files: Vec::new() });
    }
    let dir = work_dir.current().unwrap_or_default();
    expand_with(argv, &dir, &mut |p: &Path| read_host(work_dir, p))
}

/// The command words and whether GNU expansion established their provenance.
pub(crate) struct DriverArgs {
    pub(crate) words: Vec<String>,
    pub(crate) expanded: bool,
}

/// Response preparation for a compiler command, including library callers
/// that can supply the name of a renamed Clang executable.
pub(crate) fn expand_driver_args(
    argv0: &str,
    argv: &[String],
    work_dir: &kiln_source::WorkDir,
) -> Result<DriverArgs, RspError> {
    // The compiler's name decides the quoting, not a launcher's.
    let argv0 = crate::args::split_launcher(argv0, argv).map_or(argv0, |(compiler, _)| compiler);
    // Even an explicit POSIX override leaves CL-mode line markers and
    // environment injection that the GCC-compatible driver cannot replay.
    if has_response_file(argv) && (windows_quoting(argv0, argv) || clang_cl_mode(argv0, argv)) {
        return Ok(DriverArgs { words: argv.to_vec(), expanded: false });
    }
    expand_gnu_args(argv, work_dir)
}

/// Response preparation for the executable's command dispatch. The Linux
/// scanner expands its command line with GNU quoting.
pub(crate) fn expand_cli_args(
    argv0: &str,
    argv: &[String],
    work_dir: &kiln_source::WorkDir,
) -> Result<DriverArgs, RspError> {
    if crate::scan_deps::is_scanner_name(crate::args::program_basename(argv0)) {
        expand_gnu_args(argv, work_dir)
    } else {
        expand_driver_args(argv0, argv, work_dir)
    }
}

fn expand_gnu_args(
    argv: &[String],
    work_dir: &kiln_source::WorkDir,
) -> Result<DriverArgs, RspError> {
    Ok(DriverArgs { words: expand_checked(argv, work_dir)?.words, expanded: true })
}

pub(crate) fn clang_cl_mode(argv0: &str, argv: &[String]) -> bool {
    use crate::compiler_identity::{clang_driver_name, raw_driver_mode};
    raw_driver_mode(argv).or_else(|| clang_driver_name(argv0, None).and_then(|name| name.mode))
        == Some("cl")
}

/// Clang's tokenizer selection scans the original words before option parsing.
pub(crate) fn windows_quoting(argv0: &str, argv: &[String]) -> bool {
    argv.iter()
        .rev()
        .map(String::as_str)
        .chain(std::iter::once(argv0))
        .find_map(|arg| match arg {
            "--rsp-quoting=windows" => Some(true),
            "--rsp-quoting=posix" => Some(false),
            _ => None,
        })
        .unwrap_or_else(|| clang_cl_mode(argv0, argv))
}

/// Whether some argument of `argv` is an `@file`.
#[must_use]
pub fn has_response_file(argv: &[String]) -> bool {
    argv.iter().any(|a| a.starts_with('@'))
}

/// One response file from the host's file system: clang keeps an `@file`
/// whose `stat` fails with "no such file", and reports every other
/// failure.
fn read_host(work_dir: &kiln_source::WorkDir, path: &Path) -> RspFile {
    match std::fs::read(work_dir.join(path)) {
        Ok(b) => RspFile::Bytes(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => RspFile::Missing,
        Err(e) => RspFile::Unreadable(strerror(&e)),
    }
}

/// An I/O error's text without Rust's ` (os error N)` suffix, as clang's
/// `std::error_code::message()` prints it.
fn strerror(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.rsplit_once(" (os error ") {
        Some((text, _)) => text.to_owned(),
        None => s,
    }
}

/// `argv` with each `@file` argument replaced by the words of `file`,
/// recursively, as clang's driver expands them over a virtual file system
/// (`ExpansionContext` with `RelativeNames` off): a relative name,
/// nested ones too, is joined onto `dir` (an empty `dir` joins nothing),
/// and `read` is asked for that path. A [`RspFile::Missing`] file stays
/// as written. A bare `@` names the working directory.
///
/// # Errors
/// The first file `read` answers [`RspFile::Unreadable`] for, or a file
/// that names itself, directly or through others (compared by path, `.`
/// components aside), a chain beyond the nesting limit, or a file that
/// cannot be decoded.
pub fn expand_with(
    argv: &[String],
    dir: &Path,
    read: &mut dyn FnMut(&Path) -> RspFile,
) -> Result<Expansion, RspError> {
    let mut x = Expander { dir, read, out: Expansion::default(), stack: Vec::new() };
    x.expand(argv)?;
    Ok(x.out)
}

struct Expander<'a> {
    dir: &'a Path,
    read: &'a mut dyn FnMut(&Path) -> RspFile,
    out: Expansion,
    /// The files being expanded, outermost first, normalized.
    stack: Vec<PathBuf>,
}

impl Expander<'_> {
    fn expand(&mut self, argv: &[String]) -> Result<(), RspError> {
        for a in argv {
            let Some(name) = a.strip_prefix('@') else {
                self.out.words.push(a.clone());
                continue;
            };
            let path = if name.is_empty() {
                if self.dir.as_os_str().is_empty() {
                    PathBuf::from(".")
                } else {
                    self.dir.to_owned()
                }
            } else {
                self.dir.join(name)
            };
            let key: PathBuf = path.components().collect();
            if self.stack.contains(&key) {
                return Err(RspError::Recursive { path });
            }
            if self.stack.len() >= MAX_DEPTH {
                return Err(RspError::NestingLimit { path });
            }
            match (self.read)(&path) {
                RspFile::Missing => self.out.words.push(a.clone()),
                RspFile::Unreadable(reason) => return Err(RspError::Unreadable { path, reason }),
                RspFile::Bytes(bytes) => {
                    let words = tokenize_gnu(&decode(&bytes, &path)?);
                    self.out.files.push(path);
                    self.stack.push(key);
                    self.expand(&words)?;
                    self.stack.pop();
                }
            }
        }
        Ok(())
    }
}

fn decode<'b>(bytes: &'b [u8], path: &Path) -> Result<Cow<'b, str>, RspError> {
    if let [0xff, 0xfe, encoded @ ..] | [0xfe, 0xff, encoded @ ..] = bytes {
        let error = || RspError::InvalidUtf16 { path: path.to_owned() };
        let (pairs, tail) = encoded.as_chunks();
        if !tail.is_empty() {
            return Err(error());
        }
        let code_unit = if bytes[0] == 0xff { u16::from_le_bytes } else { u16::from_be_bytes };
        return char::decode_utf16(pairs.iter().copied().map(code_unit))
            .collect::<Result<String, _>>()
            .map(Cow::Owned)
            .map_err(|_| error());
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    std::str::from_utf8(bytes)
        .map(Cow::Borrowed)
        .map_err(|_| RspError::InvalidUtf8 { path: path.to_owned() })
}

/// Splits `s` as `llvm::cl::TokenizeGNUCommandLine`. Spaces, tabs, carriage
/// returns and line feeds separate arguments. Single and double quotes
/// protect their contents, and a backslash takes the next character
/// literally, including inside quotes. Only nonempty tokens are emitted.
/// LLVM passes them onward as C strings, truncating each at its first NUL.
#[must_use]
pub fn tokenize_gnu(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut tok = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => emit(&mut tok, &mut out),
            '\\' => tok.push(chars.next().unwrap_or(c)),
            '\'' | '"' => {
                while let Some(n) = chars.next() {
                    if n == c {
                        break;
                    }
                    if n == '\\'
                        && let Some(m) = chars.next()
                    {
                        tok.push(m);
                        continue;
                    }
                    tok.push(n);
                }
            }
            c => tok.push(c),
        }
    }
    emit(&mut tok, &mut out);
    out
}

fn emit(tok: &mut String, out: &mut Vec<String>) {
    if !tok.is_empty() {
        if let Some(end) = tok.find('\0') {
            tok.truncate(end);
        }
        out.push(std::mem::take(tok));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn words(s: &[&str]) -> Vec<String> {
        s.iter().map(|&w| w.to_owned()).collect()
    }

    /// A hook over an in-memory tree; every path it was asked for.
    fn tree<'t>(
        files: &'t HashMap<&'t str, RspFile>,
        asked: &'t mut Vec<String>,
    ) -> impl FnMut(&Path) -> RspFile + 't {
        move |p: &Path| {
            let p = p.to_string_lossy().into_owned();
            let r = files.get(p.as_str()).cloned().unwrap_or(RspFile::Missing);
            asked.push(p);
            r
        }
    }

    #[test]
    fn tokenizes_like_gnu() {
        assert_eq!(tokenize_gnu("a b\r\n\tc"), ["a", "b", "c"]);
        assert_eq!(tokenize_gnu("a\u{b}b\u{c}c\u{a0}d"), ["a\u{b}b\u{c}c\u{a0}d"]);
        assert_eq!(tokenize_gnu("'a b' \"c d\" e\\ f"), ["a b", "c d", "e f"]);
        assert_eq!(tokenize_gnu("x\"\" '' y"), ["x", "y"]);
        assert_eq!(tokenize_gnu("\"a\\\"b\" -DX=\\\"s\\\""), ["a\"b", "-DX=\"s\""]);
        assert_eq!(tokenize_gnu("terminal\\"), ["terminal\\"]);
        assert_eq!(tokenize_gnu("-o\0out '\0x y' --flag\0value"), ["-o", "", "--flag"]);
        assert!(tokenize_gnu("  \n").is_empty());
    }

    #[test]
    fn driver_quoting_uses_raw_words_and_last_recognized_selectors() {
        assert!(windows_quoting("/bin/x86_64-linux-gnu-clang-cl-22", &[]));
        assert!(windows_quoting("cl.exe", &[]));
        assert!(windows_quoting("--rsp-quoting=windows", &[]));
        assert!(!windows_quoting("clang-cl", &words(&["-o", "--driver-mode=gcc"])));
        assert!(!windows_quoting("clang-cl", &words(&["--rsp-quoting=posix"])));
        assert!(windows_quoting("clang++", &words(&["-o", "--driver-mode=cl"])));
        assert!(windows_quoting(
            "clang++",
            &words(&["--rsp-quoting=posix", "-o", "--rsp-quoting=windows", "--rsp-quoting=bad"])
        ));
        assert!(!windows_quoting(
            "clang++",
            &words(&["-o", "--rsp-quoting=windows", "--", "--rsp-quoting=posix"])
        ));
    }

    #[test]
    fn nesting_limit_is_not_a_cycle() {
        let mut next = 0;
        let error = expand_with(&words(&["@0"]), Path::new("/w"), &mut |_| {
            next += 1;
            RspFile::Bytes(format!("@{next}").into_bytes())
        })
        .unwrap_err();
        assert_eq!(next, MAX_DEPTH);
        assert_eq!(error, RspError::NestingLimit { path: Path::new("/w").join(next.to_string()) });
        assert!(error.to_string().contains("response file nesting exceeds"));
    }

    #[test]
    fn rejects_undecodable_response_files() {
        let path = PathBuf::from("/w/flags.rsp");
        for bytes in [b"\xff\xfe!".as_slice(), b"\xfe\xff\xd8\x00"] {
            let e = expand_with(&words(&["@flags.rsp"]), Path::new("/w"), &mut |_| {
                RspFile::Bytes(bytes.to_vec())
            })
            .unwrap_err();
            assert_eq!(e.to_string(), "Could not convert UTF16 to UTF8");
            assert_eq!(e, RspError::InvalidUtf16 { path: path.clone() });
        }
        let e = expand_with(&words(&["@flags.rsp"]), Path::new("/w"), &mut |_| {
            RspFile::Bytes(b"@\xff".to_vec())
        })
        .unwrap_err();
        assert_eq!(e, RspError::InvalidUtf8 { path });
    }

    #[test]
    fn expands_nested_files() {
        let dir = std::env::temp_dir();
        let inner = dir.join(format!("kiln-rsp-inner-{}", std::process::id()));
        let outer = dir.join(format!("kiln-rsp-outer-{}", std::process::id()));
        std::fs::write(&inner, "b.o 'c d.o'\n").unwrap();
        std::fs::write(&outer, format!("a.o @{}\n-o x", inner.display())).unwrap();
        let v = vec!["-c".to_owned(), format!("@{}", outer.display()), "e.o".to_owned()];
        let got = expand(&v);
        let checked = expand_checked(&v, &kiln_source::WorkDir::process());
        let _ = std::fs::remove_file(&inner);
        let _ = std::fs::remove_file(&outer);
        assert_eq!(got, ["-c", "a.o", "b.o", "c d.o", "-o", "x", "e.o"]);
        assert_eq!(checked.map(|e| e.files), Ok(vec![outer, inner]));
    }

    #[test]
    fn missing_file_stays() {
        let v = words(&["@/nonexistent/kiln-rsp", "-c"]);
        assert_eq!(expand(&v), v);
        let e = expand_checked(&v, &kiln_source::WorkDir::process()).unwrap();
        assert_eq!(e.words, v);
        assert!(e.files.is_empty());
    }

    /// A directory exists but cannot be read as a file: clang's error.
    #[test]
    fn host_directory_is_unreadable() {
        let dir = std::env::temp_dir();
        let wd = kiln_source::WorkDir::at(&dir).unwrap();
        for (operand, path) in [("@", dir.clone()), ("@.", dir.join("."))] {
            let v = words(&["-c", operand]);
            let e = expand_checked(&v, &wd).unwrap_err();
            assert_eq!(
                e.to_string(),
                format!("cannot not open file '{}': Is a directory", path.display())
            );
            // The lenient wrapper keeps the command line as it was.
            assert_eq!(expand_in(&v, &wd), v);
        }
    }

    /// Through the hook: nested files are relative to `dir`, not to the
    /// file naming them; every file read is reported, in order.
    #[test]
    fn hook_nested_relative_quoted() {
        let files: HashMap<&str, RspFile> = [
            ("/w/sub/outer.rsp", RspFile::Bytes(b"-DA=1 @inner.rsp 'x y'".to_vec())),
            ("/w/inner.rsp", RspFile::Bytes(b"-DTOP \"-DQ=\\\"s\\\"\" @sub/last.rsp".to_vec())),
            ("/w/sub/inner.rsp", RspFile::Bytes(b"-DSUB".to_vec())),
            ("/w/sub/last.rsp", RspFile::Bytes(Vec::new())),
            ("/abs.rsp", RspFile::Bytes(b"-c".to_vec())),
        ]
        .into_iter()
        .collect();
        let mut asked = Vec::new();
        let mut hook = tree(&files, &mut asked);
        let v = words(&["@sub/outer.rsp", "t.cpp", "@/abs.rsp", "@gone.rsp"]);
        let e = expand_with(&v, Path::new("/w"), &mut hook).unwrap();
        assert_eq!(e.words, ["-DA=1", "-DTOP", "-DQ=\"s\"", "x y", "t.cpp", "-c", "@gone.rsp"]);
        let read: Vec<_> = e.files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert_eq!(read, ["/w/sub/outer.rsp", "/w/inner.rsp", "/w/sub/last.rsp", "/abs.rsp"]);
        drop(hook);
        assert_eq!(asked.last().map(String::as_str), Some("/w/gone.rsp"));
    }

    #[test]
    fn hook_unreadable_stops() {
        let files: HashMap<&str, RspFile> = [
            ("/w/a.rsp", RspFile::Bytes(b"-DA @d".to_vec())),
            ("/w/d", RspFile::Unreadable("Is a directory".to_owned())),
        ]
        .into_iter()
        .collect();
        let mut asked = Vec::new();
        let e = expand_with(&words(&["@a.rsp"]), Path::new("/w"), &mut tree(&files, &mut asked))
            .unwrap_err();
        assert_eq!(e.to_string(), "cannot not open file '/w/d': Is a directory");
    }

    #[test]
    fn hook_recursion_is_an_error() {
        let files: HashMap<&str, RspFile> = [
            ("/w/self.rsp", RspFile::Bytes(b"-DS @./self.rsp".to_vec())),
            ("/w/a.rsp", RspFile::Bytes(b"@b.rsp".to_vec())),
            ("/w/b.rsp", RspFile::Bytes(b"@a.rsp".to_vec())),
            ("/w/twice.rsp", RspFile::Bytes(b"@leaf.rsp @leaf.rsp".to_vec())),
            ("/w/leaf.rsp", RspFile::Bytes(b"-x".to_vec())),
        ]
        .into_iter()
        .collect();
        let mut asked = Vec::new();
        let mut hook = tree(&files, &mut asked);
        let w = Path::new("/w");
        let e = expand_with(&words(&["@self.rsp"]), w, &mut hook).unwrap_err();
        assert_eq!(e.to_string(), "recursive expansion of: '/w/./self.rsp'");
        let e = expand_with(&words(&["@a.rsp"]), w, &mut hook).unwrap_err();
        assert_eq!(e, RspError::Recursive { path: PathBuf::from("/w/a.rsp") });
        // The same file twice side by side is no recursion.
        let e = expand_with(&words(&["@twice.rsp"]), w, &mut hook).unwrap();
        assert_eq!(e.words, ["-x", "-x"]);
        assert_eq!(e.files.len(), 3);
    }
}
