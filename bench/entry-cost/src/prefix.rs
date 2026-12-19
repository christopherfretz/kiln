//! Prefix images on the library entry (WP-5448): how an image of a unit's
//! leading `#include` block would be keyed, and how widely it would be
//! shared, over a command list. The design this measures is
//! docs/design/prefix-image-entry.md; the last recorded results are
//! bench/entry-cost/prefix-results.md.
//!
//! `prefix-run` parses each unit in a child process (`prefix-one`, one at a
//! time), which writes a record of the unit's block to the scratch
//! directory; `prefix-report` turns the records into the tables (M1 the
//! block's share of the unit, M2 the keys of the whole block, M3 the keys
//! of its shorter prefixes, M4 per-header contexts, M5 edits, with the work
//! a round still parses under per-header images and a snapshot chain).
//!
//! Every parse goes through the library entry with the main file replaced
//! by the overlay: the k-prefix of a unit is the main file cut after its
//! k-th leading `#include` line, parsed under the unit's own command (the
//! same path, so the same includer directory, `__FILE__` and lookups).
#![allow(clippy::cast_precision_loss, reason = "counts and nanoseconds shown as ratios")]
#![allow(clippy::many_single_char_names, reason = "short-lived locals in table code")]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_pp::{CondOutcome, DefSource, Found, IncContext, IncOutcome, LookupLog, PpRecordScope};
use kiln_source::{FileId, FileOrigin, Loc, Overlay, Span};

use super::{Unit, loadavg, read_list, wait_for_quiet};

pub(crate) const USAGE: &str = "\
usage: kiln-entry-cost prefix-run <list> --scratch <dir> [--only <unit,...>] [--resume] [--counts] [report options]
       kiln-entry-cost prefix-report <list> --scratch <dir> [--single <file>] [--mass <file>]
       kiln-entry-cost prefix-one <list> <unit> --scratch <dir>   (one unit's record)

The list is the `run` list (only `unit`, `dir`, `argv0` and `cmd` are read).
Records go to <scratch>/prefix/, the tables to <scratch>/prefix-table.md.
--single <file>: one header path per line, each edited alone (M5).
--mass <file>: one path per line, all edited together (M5's mass edit).
--resume: keep the records already there. --counts: do not wait for a quiet
host (the counts hold, the timings do not; the tables say so).
";

// ---------------------------------------------------------------- the block

/// Why a leading include block ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// A line with a token that is not a directive.
    Code,
    /// A directive other than `#include`, `#include_next`, `#import`
    /// (a conditional, a `#define`, a `#pragma`, ...).
    Directive,
    /// The end of the file.
    End,
}

/// The leading include block of a main file: the longest prefix of it made
/// of blank lines, comments and `#include` / `#include_next` / `#import`
/// lines, none inside a conditional (the first other line ends it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    /// The end (past its newline) of each include line, in order: the
    /// k-prefix is the text before `ends[k - 1]`, the block the text
    /// before the last.
    pub(crate) ends: Vec<usize>,
    /// What ended the block.
    pub(crate) stop: Stop,
}

/// The block of `text` (see [`Block`]).
pub(crate) fn leading_block(text: &[u8]) -> Block {
    let mut ends = Vec::new();
    let mut in_comment = false;
    let mut pos = 0;
    while pos < text.len() {
        // A logical line: up to a newline not preceded by a backslash and
        // not inside a block comment (a comment is one space, so a
        // directive goes on past a newline inside it).
        let mut end = line_end(text, pos);
        let mut code = strip_comments(&text[pos..end], &mut in_comment);
        while in_comment && end < text.len() {
            let next = line_end(text, end);
            code.extend(strip_comments(&text[end..next], &mut in_comment));
            end = next;
        }
        let code = code.trim_ascii();
        pos = end;
        if code.is_empty() {
            continue;
        }
        let Some(d) = code.strip_prefix(b"#") else {
            return Block { ends, stop: Stop::Code };
        };
        let d = d.trim_ascii_start();
        if ["include", "include_next", "import"].iter().any(|w| directive_is(d, w)) {
            ends.push(end);
        } else {
            return Block { ends, stop: Stop::Directive };
        }
    }
    Block { ends, stop: Stop::End }
}

/// The end (past its newline) of the physical lines from `pos` joined by
/// line splices.
fn line_end(text: &[u8], pos: usize) -> usize {
    let mut end = pos;
    while let Some(i) = text[end..].iter().position(|&b| b == b'\n') {
        let nl = end + i;
        end = nl + 1;
        let line = text[pos..nl].strip_suffix(b"\r").unwrap_or(&text[pos..nl]);
        if !line.ends_with(b"\\") {
            return end;
        }
    }
    text.len()
}

/// `d` starts with the directive name `w` (not a longer identifier).
fn directive_is(d: &[u8], w: &str) -> bool {
    d.starts_with(w.as_bytes())
        && !d.get(w.len()).is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'_')
}

/// `line` without its comments (each replaced by a space) and line
/// splices; `in_comment` carries a block comment across lines.
fn strip_comments(line: &[u8], in_comment: &mut bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len());
    let mut i = 0;
    let mut in_string = false;
    while i < line.len() {
        let c = line[i];
        let next = line.get(i + 1).copied();
        if *in_comment {
            if c == b'*' && next == Some(b'/') {
                *in_comment = false;
                out.push(b' ');
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if c == b'\\' && matches!(next, Some(b'\n' | b'\r')) {
            i += 1;
            continue;
        }
        if in_string {
            in_string = c != b'"';
            out.push(c);
        } else if c == b'"' {
            in_string = true;
            out.push(c);
        } else if c == b'/' && next == Some(b'/') {
            break;
        } else if c == b'/' && next == Some(b'*') {
            *in_comment = true;
            out.push(b' ');
            i += 2;
            continue;
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

// ---------------------------------------------------------------- the key's flags

/// Which flags a key holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flags {
    /// Every word that can change the parse, as spelled and in order (the
    /// key of M2 and M3): everything but the input, the output, the
    /// dependency-file and debug options, `-fsyntax-only`/`-c`/`-S`/`-E`,
    /// `-v` and the diagnostics' presentation (`pch_snapshot::excluded`'s
    /// list for these), plus the program name and the working directory.
    Strict,
    /// [`Flags::Strict`] without the search-path options and the warning
    /// options: the search list is then represented by the lookups'
    /// results, as the PCH's lookup-tolerant check does. Leaving the
    /// warning options out is NOT sound: a restored prefix's warnings are
    /// neither shown nor counted (design note §6), so an image built under
    /// a quieter policy would drop a consumer's warnings. Keys with these
    /// flags are therefore an upper bound on sharing.
    Relaxed,
    /// [`Flags::Relaxed`] without `-D`/`-U` (a header's context reads the
    /// macros it uses, M4). An upper bound on sharing too: the context
    /// does not hash `push_macro` stack reads of a command-line macro, and
    /// the predefines are hashed only under [`Flags::Strict`] (design note
    /// §5, "What the tool's context key leaves out").
    Header,
}

/// The key's words for `u` (see [`Flags`]).
pub(crate) fn key_flags(u: &Unit, mode: Flags) -> Vec<String> {
    let (_, flags) = u.words.split_last().expect("a unit has a command");
    let mut out = vec![format!("argv0={}", u.argv0), format!("cwd={}", u.dir.display())];
    let mut it = flags.iter();
    while let Some(w) = it.next() {
        let w = w.as_str();
        if matches!(w, "-o" | "-MF" | "-MT" | "-MQ" | "-MJ") {
            it.next();
            continue;
        }
        let dropped = matches!(
            w,
            "-c" | "-S"
                | "-E"
                | "-fsyntax-only"
                | "-M"
                | "-MM"
                | "-MD"
                | "-MMD"
                | "-MP"
                | "-MG"
                | "-v"
                | "-fcolor-diagnostics"
                | "-fno-color-diagnostics"
        ) || (w.starts_with("-g") && !w.starts_with("-gcc"))
            || w.starts_with("-fdiagnostics-")
            || w.starts_with("-ferror-limit")
            || w.starts_with("-fmessage-length");
        if dropped {
            continue;
        }
        if mode != Flags::Strict {
            if matches!(w, "-I" | "-isystem" | "-iquote" | "-idirafter" | "-cxx-isystem") {
                it.next();
                continue;
            }
            let search = ["-I", "-isystem", "-iquote", "-idirafter", "-cxx-isystem"]
                .iter()
                .any(|p| w.starts_with(p));
            let warning = (w.starts_with("-W") && !w.starts_with("-Wp,") && !w.starts_with("-Wa,"))
                || matches!(w, "-w" | "-pedantic" | "-pedantic-errors");
            if search || warning {
                continue;
            }
        }
        if mode == Flags::Header && (w.starts_with("-D") || w.starts_with("-U")) {
            if w == "-D" || w == "-U" {
                it.next();
            }
            continue;
        }
        out.push(w.to_owned());
    }
    for v in ["SOURCE_DATE_EPOCH", "KILN_REPRODUCIBLE_TIME"] {
        if let Ok(x) = std::env::var(v) {
            out.push(format!("{v}={x}"));
        }
    }
    out
}

// ---------------------------------------------------------------- hashing

/// A 64-bit hash of a sequence of parts (std's `SipHash` with its fixed
/// keys: the same in every process of one build).
#[derive(Debug)]
pub(crate) struct H(DefaultHasher);

impl H {
    pub(crate) fn new(tag: &str) -> H {
        let mut h = H(DefaultHasher::new());
        h.s(tag);
        h
    }
    pub(crate) fn s(&mut self, s: &str) -> &mut H {
        self.0.write_usize(s.len());
        self.0.write(s.as_bytes());
        self
    }
    pub(crate) fn b(&mut self, b: &[u8]) -> &mut H {
        self.0.write_usize(b.len());
        self.0.write(b);
        self
    }
    pub(crate) fn u(&mut self, u: u64) -> &mut H {
        self.0.write_u64(u);
        self
    }
    pub(crate) fn get(&self) -> u64 {
        self.0.finish()
    }
}

fn hash_words(words: &[String]) -> u64 {
    let mut h = H::new("flags");
    for w in words {
        h.s(w);
    }
    h.get()
}

// ---------------------------------------------------------------- the record

/// A file the block read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileRec {
    /// Hash of its bytes.
    pub(crate) hash: u64,
    /// Its length.
    pub(crate) bytes: u64,
    /// Its path as opened.
    pub(crate) path: String,
}

/// One k-prefix: its parse and what its key is made of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KRec {
    /// Time of the parse (with the preprocessing record and the lookup
    /// log on), to the end of the unit.
    pub(crate) ns: u64,
    /// Tokens delivered to the parser.
    pub(crate) tokens: u64,
    /// Errors.
    pub(crate) errors: u32,
    /// Hash of the prefix's own text.
    pub(crate) text: u64,
    /// Hash of the resolved search list, the predefines and the lookup
    /// log (every lookup's key and result; with the list, its misses).
    pub(crate) env_strict: u64,
    /// Hash of the predefines and every lookup's key and resolved result
    /// (the file found, or none), without the list.
    pub(crate) env_relaxed: u64,
    /// The prefix expanded a builtin whose value names the main file
    /// (`__BASE_FILE__`, or `__FILE__` and the like in the main file).
    pub(crate) main_dep: bool,
    /// The prefix expanded `__DATE__`, `__TIME__` or `__TIMESTAMP__`.
    pub(crate) time_dep: bool,
    /// The files read, in the order first read (indices into the file
    /// table).
    pub(crate) files: Vec<u32>,
}

/// One entered inclusion of the block (M4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Inst {
    /// The entered inclusion holding its directive (`None`: the main file).
    pub(crate) parent: Option<u32>,
    /// The file entered (an index into the file table).
    pub(crate) file: u32,
    /// Tokens delivered from its own text (macro tokens by where they were
    /// expanded).
    pub(crate) self_tokens: u64,
    /// Written references in its subtree to declarations outside it.
    pub(crate) out_refs: u64,
    /// Hash of what its subtree read from outside it: every inclusion's
    /// written name, kind, outcome and file; every live conditional's kind
    /// and outcome; every macro read (in a condition, an include operand,
    /// or expanded) whose definition is outside the subtree or that was
    /// undefined, with the definition's text; the value-dependent builtins
    /// (`__COUNTER__`'s ordinal, `__INCLUDE_LEVEL__`, the names
    /// `__FILE__`/`__BASE_FILE__` give, the time).
    pub(crate) ext: u64,
    /// The files of its subtree (itself first) in the order entered.
    pub(crate) files: Vec<u32>,
    /// The files holding definitions read from outside the subtree.
    pub(crate) defs: Vec<u32>,
}

/// What `prefix-one` writes for one unit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rec {
    pub(crate) name: String,
    /// The whole unit, no recording option: time, tokens, errors.
    pub(crate) unit_ns: u64,
    pub(crate) unit_tokens: u64,
    pub(crate) unit_errors: u32,
    /// The block alone, no recording option.
    pub(crate) block_ns: u64,
    pub(crate) block_tokens: u64,
    pub(crate) block_errors: u32,
    pub(crate) block_bytes: u64,
    pub(crate) stop: String,
    /// The resolved search list and the predefines (M4's strict context).
    pub(crate) search: u64,
    pub(crate) predef: u64,
    /// Per k = 1..=n.
    pub(crate) ks: Vec<KRec>,
    pub(crate) files: Vec<FileRec>,
    pub(crate) insts: Vec<Inst>,
    /// Token rows of the block parse with the token table: in the main
    /// file, and in all.
    pub(crate) main_tokens: u64,
    pub(crate) rows: u64,
}

fn list<T: std::fmt::Display>(v: &[T]) -> String {
    if v.is_empty() {
        return "-".to_owned();
    }
    v.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

fn parse_list(s: &str) -> Result<Vec<u32>, String> {
    if s == "-" {
        return Ok(Vec::new());
    }
    s.split(',').map(|x| x.parse().map_err(|_| format!("bad number {x}"))).collect()
}

impl Rec {
    /// The record as text, one item per line.
    pub(crate) fn write(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "unit {}", self.name);
        let _ = writeln!(
            o,
            "whole {} {} {} block {} {} {} {} {} search {:x} predef {:x} main {} rows {}",
            self.unit_ns,
            self.unit_tokens,
            self.unit_errors,
            self.block_ns,
            self.block_tokens,
            self.block_errors,
            self.block_bytes,
            self.stop,
            self.search,
            self.predef,
            self.main_tokens,
            self.rows
        );
        for (i, f) in self.files.iter().enumerate() {
            let _ = writeln!(o, "file {i} {:x} {} {}", f.hash, f.bytes, f.path);
        }
        for k in &self.ks {
            let _ = writeln!(
                o,
                "k {} {} {} {:x} {:x} {:x} {} {} {}",
                k.ns,
                k.tokens,
                k.errors,
                k.text,
                k.env_strict,
                k.env_relaxed,
                u8::from(k.main_dep),
                u8::from(k.time_dep),
                list(&k.files)
            );
        }
        for i in &self.insts {
            let _ = writeln!(
                o,
                "inst {} {} {} {} {:x} {} {}",
                i.parent.map_or("-".to_owned(), |p| p.to_string()),
                i.file,
                i.self_tokens,
                i.out_refs,
                i.ext,
                list(&i.files),
                list(&i.defs)
            );
        }
        o
    }

    /// Reads [`Rec::write`]'s text.
    pub(crate) fn read(text: &str) -> Result<Rec, String> {
        let mut r = Rec::default();
        let num = |s: &str| s.parse::<u64>().map_err(|_| format!("bad number {s}"));
        let hex = |s: &str| u64::from_str_radix(s, 16).map_err(|_| format!("bad hash {s}"));
        for line in text.lines() {
            let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
            let w: Vec<&str> = rest.split(' ').collect();
            match key {
                "unit" => rest.clone_into(&mut r.name),
                "whole" => {
                    let [
                        un,
                        ut,
                        ue,
                        "block",
                        bn,
                        bt,
                        be,
                        bb,
                        stop,
                        "search",
                        s,
                        "predef",
                        p,
                        "main",
                        m,
                        "rows",
                        rows,
                    ] = w[..]
                    else {
                        return Err(format!("bad line {line}"));
                    };
                    r.unit_ns = num(un)?;
                    r.unit_tokens = num(ut)?;
                    r.unit_errors = num(ue)? as u32;
                    r.block_ns = num(bn)?;
                    r.block_tokens = num(bt)?;
                    r.block_errors = num(be)? as u32;
                    r.block_bytes = num(bb)?;
                    stop.clone_into(&mut r.stop);
                    r.search = hex(s)?;
                    r.predef = hex(p)?;
                    r.main_tokens = num(m)?;
                    r.rows = num(rows)?;
                }
                "file" => {
                    let mut p = rest.splitn(4, ' ');
                    let (_, h, b, path) = (p.next(), p.next(), p.next(), p.next());
                    r.files.push(FileRec {
                        hash: hex(h.unwrap_or_default())?,
                        bytes: num(b.unwrap_or_default())?,
                        path: path.unwrap_or_default().to_owned(),
                    });
                }
                "k" => {
                    let [ns, t, e, text, es, er, md, td, files] = w[..] else {
                        return Err(format!("bad line {line}"));
                    };
                    r.ks.push(KRec {
                        ns: num(ns)?,
                        tokens: num(t)?,
                        errors: num(e)? as u32,
                        text: hex(text)?,
                        env_strict: hex(es)?,
                        env_relaxed: hex(er)?,
                        main_dep: md == "1",
                        time_dep: td == "1",
                        files: parse_list(files)?,
                    });
                }
                "inst" => {
                    let [parent, file, st, or, ext, files, defs] = w[..] else {
                        return Err(format!("bad line {line}"));
                    };
                    r.insts.push(Inst {
                        parent: if parent == "-" { None } else { Some(num(parent)? as u32) },
                        file: num(file)? as u32,
                        self_tokens: num(st)?,
                        out_refs: num(or)?,
                        ext: hex(ext)?,
                        files: parse_list(files)?,
                        defs: parse_list(defs)?,
                    });
                }
                "" => {}
                _ => return Err(format!("unknown line {line}")),
            }
        }
        Ok(r)
    }

    /// The number of include lines in the block.
    pub(crate) fn n(&self) -> usize {
        self.ks.len()
    }

    /// The key of the k-prefix (k from 1), with `content` giving each
    /// file's content hash (an edit changes it).
    pub(crate) fn key(
        &self,
        u: &Unit,
        k: usize,
        mode: Flags,
        content: &dyn Fn(&FileRec) -> u64,
    ) -> u64 {
        self.key_with(u, k, mode, content, true)
    }

    /// [`Rec::key`], with the block's text left out when `text` is false
    /// (the include lines still count through the lookups: what a key
    /// would be if the image's main-file locations were remapped).
    pub(crate) fn key_with(
        &self,
        u: &Unit,
        k: usize,
        mode: Flags,
        content: &dyn Fn(&FileRec) -> u64,
        text: bool,
    ) -> u64 {
        let kr = &self.ks[k - 1];
        let mut h = H::new("prefix-key");
        h.u(hash_words(&key_flags(u, mode)));
        h.u(if mode == Flags::Strict { kr.env_strict } else { kr.env_relaxed });
        if text {
            h.u(kr.text);
        }
        if kr.main_dep {
            h.s(&u.input().display().to_string());
        }
        if kr.time_dep {
            // Each parse's time is its own: never shared.
            h.s(&u.name);
        }
        for &f in &kr.files {
            let f = &self.files[f as usize];
            h.s(&f.path).u(content(f));
        }
        h.get()
    }

    /// The context of inclusion `i` (M4), with `content` as in
    /// [`Rec::key`]; `defs_by_file`: a definition read from outside counts
    /// as changed when its file is.
    pub(crate) fn context(
        &self,
        u: &Unit,
        i: usize,
        mode: Flags,
        content: &dyn Fn(&FileRec) -> u64,
        defs_by_file: bool,
    ) -> u64 {
        let inst = &self.insts[i];
        let mut h = H::new("header-context");
        h.u(hash_words(&key_flags(u, mode)));
        if mode == Flags::Strict {
            h.u(self.search).u(self.predef);
        }
        h.u(inst.ext);
        for &f in &inst.files {
            let f = &self.files[f as usize];
            h.s(&f.path).u(content(f));
        }
        if defs_by_file {
            for &f in &inst.defs {
                h.u(content(&self.files[f as usize]));
            }
        }
        h.get()
    }

    /// Each inclusion's subtree tokens.
    pub(crate) fn subtree_tokens(&self) -> Vec<u64> {
        let mut t: Vec<u64> = self.insts.iter().map(|i| i.self_tokens).collect();
        // Children come after their parents.
        for i in (0..self.insts.len()).rev() {
            if let Some(p) = self.insts[i].parent {
                t[p as usize] += t[i];
            }
        }
        t
    }
}

// ---------------------------------------------------------------- one unit

/// What [`parse_prefix`] sees of one parse.
struct Seen<R> {
    value: R,
    errors: u32,
    ns: u64,
}

/// One entry parse of `u` with the main file's text replaced by `text`
/// (`None`: the file itself); `f` sees the result, `ns` is the time to it.
fn parse_prefix<R: Send>(
    u: &Unit,
    text: Option<&[u8]>,
    mut opts: FrontEndOptions,
    f: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
) -> Result<Seen<R>, String> {
    opts.working_directory = Some(u.dir.clone());
    if let Some(text) = text {
        let mut ov = Overlay::new();
        ov.replace(&u.input(), Arc::from(text)).map_err(|e| e.to_string())?;
        opts.overlay = Some(Arc::new(ov));
    }
    let start = Instant::now();
    let report = run_front_end(&u.argv0, &u.words, opts, |fe| {
        let ns = start.elapsed().as_nanos() as u64;
        (f(fe), ns)
    })
    .map_err(|e| e.to_string())?;
    let (value, ns) = report.value.ok_or_else(|| {
        format!("{}: no parse: {:?}", u.name, report.first_error.map(|e| e.message))
    })?;
    Ok(Seen { value, errors: report.errors, ns })
}

/// The file table of a unit's records: path -> index, hashes cached.
#[derive(Default)]
struct Files {
    index: HashMap<String, u32>,
    recs: Vec<FileRec>,
}

impl Files {
    fn id(&mut self, fe: &FrontEnd<'_, '_>, f: FileId) -> u32 {
        let path = fe.sm.disk_path(f).map_or_else(
            || fe.sm.file_name(f).to_owned(),
            |p| std::fs::canonicalize(&p).unwrap_or(p).display().to_string(),
        );
        if let Some(&i) = self.index.get(&path) {
            return i;
        }
        let bytes = fe.sm.original_bytes(f);
        let bytes: &[u8] = bytes.as_deref().unwrap_or(fe.sm.text(f).as_bytes());
        let mut h = H::new("content");
        h.b(bytes);
        let i = self.recs.len() as u32;
        self.recs.push(FileRec { hash: h.get(), bytes: bytes.len() as u64, path: path.clone() });
        self.index.insert(path, i);
        i
    }
}

/// The files `fe` read (from disk or the overlay), the main file and the
/// predefines aside, in the order first read.
fn files_read(fe: &FrontEnd<'_, '_>) -> Vec<FileId> {
    fe.sm
        .file_ids()
        .filter(|&f| {
            Some(f) != fe.main_file
                && fe.sm.is_loaded(f)
                && matches!(fe.sm.file_origin(f), FileOrigin::Disk | FileOrigin::Overlay)
        })
        .collect()
}

/// The predefines buffer's text.
fn predefines(fe: &FrontEnd<'_, '_>) -> String {
    fe.sm
        .file_ids()
        .find(|&f| fe.sm.is_virtual(f) && fe.sm.file_name(f) == "<built-in>")
        .map(|f| fe.sm.text(f).to_owned())
        .unwrap_or_default()
}

/// The log's search list as text.
fn search_list(log: &LookupLog) -> String {
    let mut s = String::new();
    for (d, o) in log.list.iter().zip(&log.list_origins) {
        let _ = writeln!(s, "{} {o:?}", log.dirs[*d as usize]);
    }
    let _ = writeln!(s, "angled {}", log.angled_start);
    for d in &log.embed_dirs {
        let _ = writeln!(s, "embed {}", log.dirs[*d as usize]);
    }
    s
}

/// The lookups as text: with `list`, each key and its result as the log
/// has it (a directory found in; with the search list the misses
/// follow); without, each key and the path it resolved to.
fn lookups_text(log: &LookupLog, list: bool) -> String {
    let dir = |i: Option<u32>| i.map_or("-", |i| log.dirs[i as usize].as_str());
    let mut s = String::new();
    for l in &log.lookups {
        let found = match &l.found {
            Found::Missing => "missing".to_owned(),
            Found::Includer => format!("includer {}", join(dir(l.includer), &l.name, list)),
            Found::Dir { dir: d, characteristic } => {
                format!("{characteristic:?} {}", join(&log.dirs[*d as usize], &l.name, list))
            }
            Found::Embed { path } => format!("embed {path}"),
            Found::EmbedDir { index } => {
                let d = log.embed_dirs.get(*index as usize).copied();
                format!("embed-dir {}", join(dir(d), &l.name, list))
            }
            Found::Absolute => "absolute".to_owned(),
        };
        let _ = writeln!(
            s,
            "{:?} {} {} {} {} -> {found}{}",
            l.form,
            u8::from(l.angled),
            l.name,
            dir(l.includer),
            dir(l.after),
            if l.skipped_probe { " (skipped-group probe)" } else { "" }
        );
    }
    s
}

/// The directory alone (`list`: the result names the directory) or the
/// path it resolved to.
fn join(dir: &str, name: &str, list: bool) -> String {
    if list { dir.to_owned() } else { format!("{dir}/{name}") }
}

/// What a k-prefix parse gives its [`KRec`] (the file table aside).
fn k_rec(fe: &FrontEnd<'_, '_>, files: &mut Files) -> Result<KRec, String> {
    let log = fe.lookups.ok_or("no lookup log")?;
    let pre = predefines(fe);
    let mut h = H::new("env-strict");
    h.s(&search_list(log)).s(&pre).s(&lookups_text(log, true));
    let env_strict = h.get();
    let mut h = H::new("env-relaxed");
    h.s(&pre).s(&lookups_text(log, false));
    let env_relaxed = h.get();
    let rec = fe.pp.record().ok_or("no preprocessing record")?;
    let mut main_dep = fe.main_file.is_some_and(|m| fe.sm.source_path_uses(m).next().is_some());
    let mut time_dep = false;
    for e in rec.exps() {
        let d = rec.def(e.def);
        if d.source != DefSource::Builtin {
            continue;
        }
        match fe.interner.as_str(d.def.name()) {
            "__BASE_FILE__" => main_dep = true,
            "__DATE__" | "__TIME__" | "__TIMESTAMP__" => time_dep = true,
            _ => {}
        }
    }
    let ids = files_read(fe).into_iter().map(|f| files.id(fe, f)).collect();
    Ok(KRec {
        ns: 0,
        tokens: fe.tokens,
        errors: 0,
        text: 0,
        env_strict,
        env_relaxed,
        main_dep,
        time_dep,
        files: ids,
    })
}

/// The kind of a macro read, without its expansion's index.
fn read_kind(k: kiln_pp::ReadKind) -> &'static str {
    match k {
        kiln_pp::ReadKind::Tested => "tested",
        kiln_pp::ReadKind::Expanded(_) => "expanded",
        kiln_pp::ReadKind::Left => "left",
    }
}

/// Where a definition is: the inclusion holding it (`None`: outside every
/// one, as a builtin, a predefined or a command-line macro), the hash of
/// its text, and the file holding it.
type DefPlace = (Option<u32>, u64, Option<u32>);

/// The inclusions of the block parse (M4), with the file table, and the
/// tokens of the main file.
#[allow(clippy::too_many_lines, reason = "one pass per kind of event")]
fn insts(fe: &FrontEnd<'_, '_>, files: &mut Files) -> Result<(Vec<Inst>, u64, u64), String> {
    let rec = fe.pp.record().ok_or("no preprocessing record")?;
    let sm = fe.sm;
    let incs = rec.incs();
    // The entered inclusions, numbered in record order (parents first).
    let mut inst_of: HashMap<usize, u32> = HashMap::new();
    let mut parents: Vec<Option<u32>> = Vec::new();
    let mut fids: Vec<FileId> = Vec::new();
    let mut depth: Vec<u32> = Vec::new();
    for (ix, inc) in incs.iter().enumerate() {
        if !matches!(inc.outcome, IncOutcome::Entered { .. }) {
            continue;
        }
        let Some(file) = inc.file else { continue };
        let parent = inc.parent().and_then(|p| inst_of.get(&p.index()).copied());
        inst_of.insert(ix, parents.len() as u32);
        depth.push(parent.map_or(1, |p| depth[p as usize] + 1));
        parents.push(parent);
        fids.push(file);
    }
    let n = parents.len();
    let ids: Vec<u32> = fids.iter().map(|&f| files.id(fe, f)).collect();
    // The chain of an inclusion: itself, its parent, ... (inner first).
    let chain = |i: u32| std::iter::successors(Some(i), |&p| parents[p as usize]);
    let at = |loc: Loc| -> Option<u32> {
        match rec.inclusion_of(sm, loc) {
            IncContext::Inclusion(ix) => inst_of.get(&ix.index()).copied(),
            _ => None,
        }
    };
    let def_place = |d: kiln_pp::DefIx| -> DefPlace {
        let def = rec.def(d);
        let mut h = H::new("def");
        h.s(fe.interner.as_str(def.def.name()));
        h.s(&format!("{:?}", def.source));
        if def.hash != Loc::INVALID
            && let Some(t) = sm.span_text(Span::new(def.hash, def.end))
        {
            h.s(t);
        }
        let place = if def.source.is_file() { at(def.hash) } else { None };
        (place, h.get(), place.map(|p| ids[p as usize]))
    };
    let mut hs: Vec<H> = (0..n).map(|_| H::new("ext")).collect();
    let mut defs: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); n];
    // Pushes `event` to every inclusion of `x`'s chain; with a definition,
    // only to those it is outside of (inside, the contents decide it).
    let mut push = |x: u32, event: &str, def: Option<DefPlace>| {
        let inside: HashSet<u32> = match def {
            Some((Some(y), _, _)) => chain(y).collect(),
            _ => HashSet::new(),
        };
        for a in chain(x) {
            if inside.contains(&a) {
                break;
            }
            let h = &mut hs[a as usize];
            h.s(event);
            if let Some((_, text, file)) = def {
                h.u(text);
                if let Some(f) = file {
                    defs[a as usize].insert(f);
                }
            }
        }
    };
    let path_of = |f: Option<FileId>| {
        f.and_then(|f| sm.disk_path(f)).map_or("-".to_owned(), |p| p.display().to_string())
    };
    // Inclusion directives and the reads of their operands.
    for (ix, inc) in incs.iter().enumerate() {
        let Some(holder) = inc.parent().and_then(|p| inst_of.get(&p.index()).copied()) else {
            continue;
        };
        let outcome = format!("{:?}", inc.outcome);
        let outcome = outcome.split([' ', '{', '(']).next().unwrap_or_default();
        let ev = format!("inc {} {:?} {outcome} {}", inc.written, inc.kind, path_of(inc.file));
        push(holder, &ev, None);
        for r in rec.reads(kiln_pp::IncIx::from_index(ix)) {
            let name = fe.interner.as_str(r.name);
            match r.def() {
                Some(d) => {
                    push(
                        holder,
                        &format!("inc-read {name} {}", read_kind(r.kind())),
                        Some(def_place(d)),
                    );
                }
                None => push(holder, &format!("inc-read {name} undefined"), None),
            }
        }
    }
    // Live conditionals: their outcomes and reads.
    for (ci, c) in rec.conds().iter().enumerate() {
        if matches!(c.outcome(), CondOutcome::Dead | CondOutcome::Closes) {
            continue;
        }
        let Some(holder) = at(c.hash) else { continue };
        push(holder, &format!("cond {:?} {:?}", c.kind(), c.outcome()), None);
        for r in rec.reads(kiln_pp::CondIx::from_index(ci)) {
            let name = fe.interner.as_str(r.name);
            match r.def() {
                Some(d) => {
                    push(
                        holder,
                        &format!("cond-read {name} {}", read_kind(r.kind())),
                        Some(def_place(d)),
                    );
                }
                None => push(holder, &format!("cond-read {name} undefined"), None),
            }
        }
    }
    // Expansions: a definition from outside; the builtins whose value
    // depends on the place or the time.
    let mut counter = 0u64;
    for e in rec.exps() {
        let Some(holder) = at(e.name) else { continue };
        let d = rec.def(e.def);
        let name = fe.interner.as_str(d.def.name());
        if d.source == DefSource::Builtin {
            let value = match name {
                "__COUNTER__" => {
                    counter += 1;
                    (counter - 1).to_string()
                }
                "__INCLUDE_LEVEL__" => depth[holder as usize].to_string(),
                "__BASE_FILE__" => {
                    fe.main_file.map_or(String::new(), |m| sm.file_name(m).to_owned())
                }
                "__FILE__" | "__FILE_NAME__" => sm.file_name(fids[holder as usize]).to_owned(),
                "__DATE__" | "__TIME__" | "__TIMESTAMP__" => "time".to_owned(),
                _ => continue,
            };
            push(holder, &format!("builtin {name} {value}"), None);
            continue;
        }
        push(holder, &format!("exp {name}"), Some(def_place(e.def)));
    }
    // Tokens by inclusion.
    let mut self_tokens = vec![0u64; n];
    let mut main_tokens = 0u64;
    let rows = fe.token_table.map_or(0, |t| t.len() as u64);
    if let Some(tt) = fe.token_table {
        for row in tt.rows() {
            match rec.inclusion_of(sm, row.loc()) {
                IncContext::Inclusion(ix) => {
                    if let Some(&i) = inst_of.get(&ix.index()) {
                        self_tokens[i as usize] += 1;
                    }
                }
                IncContext::Main => main_tokens += 1,
                _ => {}
            }
        }
    }
    // Written references out of a subtree.
    let mut out_refs = vec![0u64; n];
    for (_, r) in fe.ast.written_refs.iter() {
        let (Some(x), Some(e)) = (at(r.range.lo), r.entity) else { continue };
        let target = fe.ast.decls.get(e).loc();
        if target == Loc::INVALID {
            continue;
        }
        let inside: HashSet<u32> = match rec.inclusion_of(sm, target) {
            IncContext::Inclusion(ix) => match inst_of.get(&ix.index()) {
                Some(&y) => chain(y).collect(),
                None => continue,
            },
            IncContext::Main => HashSet::new(),
            _ => continue,
        };
        for a in chain(x) {
            if inside.contains(&a) {
                break;
            }
            out_refs[a as usize] += 1;
        }
    }
    // Subtree files, itself first, in the order entered.
    let mut sub: Vec<Vec<u32>> = vec![Vec::new(); n];
    for j in 0..n as u32 {
        for a in chain(j) {
            sub[a as usize].push(ids[j as usize]);
        }
    }
    let out = (0..n)
        .map(|i| Inst {
            parent: parents[i],
            file: ids[i],
            self_tokens: self_tokens[i],
            out_refs: out_refs[i],
            ext: hs[i].get(),
            files: std::mem::take(&mut sub[i]),
            defs: defs[i].iter().copied().collect(),
        })
        .collect();
    Ok((out, main_tokens, rows))
}

/// `prefix-one`: every parse of one unit, its record written to
/// `<scratch>/prefix/<unit>.rec`.
pub(crate) fn one(args: &[String]) -> Result<(), String> {
    let [list, unit, flag, scratch] = args else {
        return Err(USAGE.to_owned());
    };
    if flag != "--scratch" {
        return Err(USAGE.to_owned());
    }
    let units = read_list(Path::new(list))?;
    let u = units.iter().find(|u| &u.name == unit).ok_or_else(|| format!("no unit {unit}"))?;
    let rec = analyze(u)?;
    let path = rec_path(Path::new(scratch), &u.name);
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    std::fs::write(&path, rec.write()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

fn rec_path(scratch: &Path, unit: &str) -> PathBuf {
    scratch.join("prefix").join(format!("{}.rec", unit.replace('/', "__")))
}

/// Every parse of `u`: the unit, its block, each k-prefix, the block with
/// the inclusions' data.
pub(crate) fn analyze(u: &Unit) -> Result<Rec, String> {
    let main = std::fs::read(u.input()).map_err(|e| format!("{}: {e}", u.input().display()))?;
    let block = leading_block(&main);
    let mut rec = Rec { name: u.name.clone(), ..Rec::default() };
    rec.stop = format!("{:?}", block.stop).to_lowercase();
    let whole = parse_prefix(u, None, FrontEndOptions::default(), |fe| fe.tokens)?;
    (rec.unit_ns, rec.unit_tokens, rec.unit_errors) = (whole.ns, whole.value, whole.errors);
    let Some(&end) = block.ends.last() else { return Ok(rec) };
    rec.block_bytes = end as u64;
    let b = parse_prefix(u, Some(&main[..end]), FrontEndOptions::default(), |fe| fe.tokens)?;
    (rec.block_ns, rec.block_tokens, rec.block_errors) = (b.ns, b.value, b.errors);
    let mut files = Files::default();
    for &end in &block.ends {
        let mut o = FrontEndOptions::default();
        o.pp_record = true;
        o.pp_record_scope = PpRecordScope::Full;
        o.record_lookups = true;
        let mut kr = {
            let files = &mut files;
            let s = parse_prefix(u, Some(&main[..end]), o, move |fe| {
                k_rec(fe, files)
                    .map(|k| (k, fe.lookups.map(search_list).unwrap_or_default(), predefines(fe)))
            })?;
            let (mut k, search, pre) = s.value?;
            k.ns = s.ns;
            k.errors = s.errors;
            let mut h = H::new("search");
            h.s(&search);
            rec.search = h.get();
            let mut h = H::new("predef");
            h.s(&pre);
            rec.predef = h.get();
            k
        };
        let mut h = H::new("text");
        h.b(&main[..end]);
        kr.text = h.get();
        rec.ks.push(kr);
    }
    let mut o = FrontEndOptions::default();
    o.pp_record = true;
    o.pp_record_scope = PpRecordScope::Full;
    o.token_table = true;
    o.written_refs = true;
    let files_ref = &mut files;
    let s = parse_prefix(u, Some(&main[..end]), o, move |fe| insts(fe, files_ref))?;
    let (insts, main_tokens, rows) = s.value?;
    rec.insts = insts;
    rec.main_tokens = main_tokens;
    rec.rows = rows;
    rec.files = files.recs;
    Ok(rec)
}

// ---------------------------------------------------------------- run

/// `prefix-run`: `prefix-one` for every unit, one process at a time on a
/// quiet machine, then [`report`].
pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let mut rest = Vec::new();
    let mut list = None;
    let mut scratch = None;
    let mut only: Option<Vec<String>> = None;
    let mut resume = false;
    let mut counts = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--scratch" => scratch = it.next().cloned(),
            "--only" => only = it.next().map(|v| v.split(',').map(str::to_owned).collect()),
            "--resume" => resume = true,
            "--counts" => counts = true,
            "--single" | "--mass" => {
                rest.push(a.clone());
                rest.extend(it.next().cloned());
            }
            _ if list.is_none() && !a.starts_with('-') => list = Some(a.clone()),
            _ => return Err(format!("unknown argument {a}\n{USAGE}")),
        }
    }
    let list = list.ok_or(USAGE)?;
    let scratch = PathBuf::from(scratch.ok_or("--scratch <dir> is required")?);
    std::fs::create_dir_all(scratch.join("prefix")).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut units = read_list(Path::new(&list))?;
    if let Some(only) = &only {
        units.retain(|u| only.contains(&u.name));
    }
    let marker = scratch.join("counts-only");
    if counts {
        std::fs::write(&marker, "timings not taken in quiet windows\n")
            .map_err(|e| e.to_string())?;
    } else if marker.is_file() && !resume {
        std::fs::remove_file(&marker).map_err(|e| e.to_string())?;
    }
    let mut log = format!("load at start: {}\n", loadavg());
    let start = Instant::now();
    for (i, u) in units.iter().enumerate() {
        if resume && rec_path(&scratch, &u.name).is_file() {
            continue;
        }
        if !counts {
            wait_for_quiet();
        }
        let _ = writeln!(log, "{} {}: load {}", i + 1, u.name, loadavg());
        let out = Command::new(&exe)
            .args(["prefix-one", &list, &u.name, "--scratch", &scratch.display().to_string()])
            .output()
            .map_err(|e| e.to_string())?;
        let status = if out.status.success() {
            "ok".to_owned()
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            let _ =
                writeln!(log, "  failed: {}", err.lines().take(3).collect::<Vec<_>>().join(" | "));
            format!("FAILED ({})", out.status)
        };
        eprintln!(
            "[{}/{} {:.0} s] {}: {status}",
            i + 1,
            units.len(),
            start.elapsed().as_secs_f64(),
            u.name
        );
    }
    let _ = writeln!(log, "load at end: {}", loadavg());
    std::fs::write(scratch.join("prefix-run.log"), &log).map_err(|e| e.to_string())?;
    let mut a = vec![list, "--scratch".to_owned(), scratch.display().to_string()];
    a.extend(rest);
    report(&a)
}

// ---------------------------------------------------------------- report

/// A path shown without the machine's directories: from its last
/// `include/` or `lib/` on.
pub(crate) fn short(path: &str) -> String {
    if let Some(i) = path.rfind("/include/") {
        return path[i + 9..].to_owned();
    }
    if let Some(i) = path.rfind("/lib/") {
        return format!("lib/{}", &path[i + 5..]);
    }
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn pct(a: f64, b: f64) -> String {
    if b == 0.0 { "-".to_owned() } else { format!("{:.1}%", 100.0 * a / b) }
}

/// min / p25 / median / p75 / max of `v`.
fn spread(v: &[f64], unit: &str, digits: usize) -> String {
    if v.is_empty() {
        return "-".to_owned();
    }
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    format!(
        "{:.d$} / {:.d$} / {:.d$} / {:.d$} / {:.d$}{unit}",
        q(0.0),
        q(0.25),
        q(0.5),
        q(0.75),
        q(1.0),
        d = digits
    )
}

/// The content of a file in a tree where `edited` holds the changed
/// paths.
fn content_in(edited: &HashSet<String>) -> impl Fn(&FileRec) -> u64 + '_ {
    move |f: &FileRec| {
        if edited.contains(&f.path) { H::new("edited").u(f.hash).get() } else { f.hash }
    }
}

/// One image: its key and what parsing it costs (tokens).
type Images = HashMap<u64, u64>;

/// The units' images in one tree.
struct Trees<'a> {
    units: &'a [(Unit, Rec)],
}

impl Trees<'_> {
    /// (A) the whole block of every unit.
    fn whole(&self, c: &dyn Fn(&FileRec) -> u64, mode: Flags) -> Images {
        let mut m = Images::new();
        for (u, r) in self.units {
            if r.n() > 0 {
                m.insert(r.key(u, r.n(), mode, c), r.ks[r.n() - 1].tokens);
            }
        }
        m
    }

    /// The key of every k-prefix of every unit.
    fn prefixes(&self, c: &dyn Fn(&FileRec) -> u64, mode: Flags) -> Vec<Vec<u64>> {
        self.units
            .iter()
            .map(|(u, r)| (1..=r.n()).map(|k| r.key(u, k, mode, c)).collect())
            .collect()
    }

    /// (B) per unit, the longest prefix shared by at least `min` units
    /// (the whole block when none is): the chosen k of each unit and the
    /// images.
    fn shared(&self, c: &dyn Fn(&FileRec) -> u64, mode: Flags, min: usize) -> (Vec<usize>, Images) {
        let keys = self.prefixes(c, mode);
        let mut count: HashMap<u64, usize> = HashMap::new();
        for ks in &keys {
            for &k in ks {
                *count.entry(k).or_default() += 1;
            }
        }
        let mut chosen = Vec::new();
        let mut m = Images::new();
        for ((_, r), ks) in self.units.iter().zip(&keys) {
            if ks.is_empty() {
                chosen.push(0);
                continue;
            }
            let k = (1..=ks.len()).rev().find(|&k| count[&ks[k - 1]] >= min).unwrap_or(ks.len());
            chosen.push(k);
            m.insert(ks[k - 1], r.ks[k - 1].tokens);
        }
        (chosen, m)
    }

    /// (C) every (header, context) image.
    fn headers(&self, c: &dyn Fn(&FileRec) -> u64, mode: Flags, defs_by_file: bool) -> Images {
        let mut m = Images::new();
        for (u, r) in self.units {
            for (i, inst) in r.insts.iter().enumerate() {
                m.insert(r.context(u, i, mode, c, defs_by_file), inst.self_tokens);
            }
        }
        m
    }
}

/// The images of `new` that neither `a` nor `b` has: their count and
/// their cost's share of `of`.
fn rebuilt(new: &Images, a: &Images, b: &Images, of: &Images) -> String {
    let (mut n, mut cost) = (0usize, 0u64);
    for (k, c) in new {
        if !a.contains_key(k) && !b.contains_key(k) {
            n += 1;
            cost += c;
        }
    }
    let total: u64 = of.values().sum();
    format!("{n} ({} of the tokens)", pct(cost as f64, total as f64))
}

/// `prefix-report`: the tables from the records.
#[allow(clippy::too_many_lines, reason = "the report is one sequence of tables")]
pub(crate) fn report(args: &[String]) -> Result<(), String> {
    let mut list = None;
    let mut scratch = None;
    let mut single = None;
    let mut mass = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--scratch" => scratch = it.next().cloned(),
            "--single" => single = it.next().cloned(),
            "--mass" => mass = it.next().cloned(),
            _ if list.is_none() && !a.starts_with('-') => list = Some(a.clone()),
            _ => return Err(format!("unknown argument {a}\n{USAGE}")),
        }
    }
    let list = list.ok_or(USAGE)?;
    let scratch = PathBuf::from(scratch.ok_or("--scratch <dir> is required")?);
    let mut missing = Vec::new();
    let mut units = Vec::new();
    for u in read_list(Path::new(&list))? {
        match std::fs::read_to_string(rec_path(&scratch, &u.name)) {
            Ok(t) => {
                let r = Rec::read(&t).map_err(|e| format!("{}: {e}", u.name))?;
                units.push((u, r));
            }
            Err(_) => missing.push(u.name.clone()),
        }
    }
    let read_paths = |p: &Option<String>| -> Result<Vec<String>, String> {
        let Some(p) = p else { return Ok(Vec::new()) };
        let t = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
        Ok(t.lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .map(|l| {
                std::fs::canonicalize(l.trim())
                    .map_or_else(|_| l.trim().to_owned(), |p| p.display().to_string())
            })
            .collect())
    };
    let single = read_paths(&single)?;
    let mass = read_paths(&mass)?;
    let mut text = tables(&units, &missing, &single, &mass);
    if scratch.join("counts-only").is_file() {
        text.insert_str(
            0,
            "**Counts run: the timings and time shares below were not taken in quiet \
             windows; only the counts hold.**\n\n",
        );
    }
    std::fs::write(scratch.join("prefix-table.md"), &text).map_err(|e| e.to_string())?;
    print!("{text}");
    Ok(())
}

/// The report's text (see [`report`]).
#[allow(clippy::too_many_lines, reason = "the report is one sequence of tables")]
pub(crate) fn tables(
    units: &[(Unit, Rec)],
    missing: &[String],
    single: &[String],
    mass: &[String],
) -> String {
    let mut o = String::new();
    let with: Vec<&(Unit, Rec)> = units.iter().filter(|(_, r)| r.n() > 0).collect();
    let base = HashSet::new();
    let c0 = content_in(&base);
    let trees = Trees { units };

    // ---- M1
    let _ = writeln!(o, "## M1: the leading include block\n");
    let mut stops: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, r) in units {
        *stops.entry(r.stop.as_str()).or_default() += 1;
    }
    let errors = units.iter().filter(|(_, r)| r.unit_errors > 0 || r.block_errors > 0).count();
    let _ = writeln!(
        o,
        "- commands: {} with a record ({} without: {}), {} with a block; the block ends at: {}; \
         commands with errors in the unit or the block: {errors}",
        units.len(),
        missing.len(),
        if missing.is_empty() {
            "-".to_owned()
        } else {
            format!(
                "{}{}",
                missing.iter().take(5).cloned().collect::<Vec<_>>().join(", "),
                if missing.len() > 5 { ", ..." } else { "" }
            )
        },
        with.len(),
        stops.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")
    );
    let f = |g: &dyn Fn(&Rec) -> f64| with.iter().map(|(_, r)| g(r)).collect::<Vec<f64>>();
    let (sb, su): (u64, u64) =
        with.iter().fold((0, 0), |(a, b), (_, r)| (a + r.block_ns, b + r.unit_ns));
    let (tb, tu): (u64, u64) =
        with.iter().fold((0, 0), |(a, b), (_, r)| (a + r.block_tokens, b + r.unit_tokens));
    let _ = writeln!(o, "\nmin / p25 / median / p75 / max over the commands with a block:\n");
    let _ = writeln!(o, "| measure | spread |\n|---|---|");
    for (name, v, unit, d) in [
        ("include lines in the block", f(&|r| r.n() as f64), "", 0),
        ("block bytes", f(&|r| r.block_bytes as f64), " B", 0),
        ("files the block reads", f(&|r| r.ks[r.n() - 1].files.len() as f64), "", 0),
        (
            "KiB the block reads",
            f(&|r| {
                r.ks[r.n() - 1].files.iter().map(|&i| r.files[i as usize].bytes).sum::<u64>() as f64
                    / 1024.0
            }),
            "",
            0,
        ),
        ("unit parse", f(&|r| r.unit_ns as f64 / 1e6), " ms", 0),
        ("block parse", f(&|r| r.block_ns as f64 / 1e6), " ms", 0),
        ("block time / unit time", f(&|r| 100.0 * r.block_ns as f64 / r.unit_ns as f64), "%", 1),
        (
            "block tokens / unit tokens",
            f(&|r| 100.0 * r.block_tokens as f64 / r.unit_tokens as f64),
            "%",
            1,
        ),
    ] {
        let _ = writeln!(o, "| {name} | {} |", spread(&v, unit, d));
    }
    let _ = writeln!(
        o,
        "\nTotal over the commands with a block: block time {} of unit time ({:.1} s of {:.1} s), \
         block tokens {} of unit tokens.\n",
        pct(sb as f64, su as f64),
        sb as f64 / 1e9,
        su as f64 / 1e9,
        pct(tb as f64, tu as f64)
    );

    // ---- M2
    let _ = writeln!(o, "## M2: keys of the whole block\n");
    for mode in [Flags::Strict, Flags::Relaxed] {
        let mut groups: HashMap<u64, usize> = HashMap::new();
        for (u, r) in &with {
            *groups.entry(r.key(u, r.n(), mode, &c0)).or_default() += 1;
        }
        let mut hist: BTreeMap<usize, usize> = BTreeMap::new();
        for &g in groups.values() {
            *hist.entry(g).or_default() += 1;
        }
        let _ = writeln!(
            o,
            "- {mode:?}: {} distinct keys over {} commands; commands per key -> keys: {}",
            groups.len(),
            with.len(),
            hist.iter().map(|(g, n)| format!("{g} -> {n}")).collect::<Vec<_>>().join(", ")
        );
    }
    let distinct = |g: &dyn Fn(&Unit, &Rec) -> u64| {
        with.iter().map(|(u, r)| g(u, r)).collect::<HashSet<_>>().len()
    };
    let _ = writeln!(
        o,
        "- by component: {} flag sets (strict), {} (relaxed); {} search lists; {} predefines; \
         {} block texts; {} lookup logs with the list; {} file lists (paths and contents); \
         prefixes naming the main file: {}; reading the time: {}\n",
        distinct(&|u, _| hash_words(&key_flags(u, Flags::Strict))),
        distinct(&|u, _| hash_words(&key_flags(u, Flags::Relaxed))),
        distinct(&|_, r| r.search),
        distinct(&|_, r| r.predef),
        distinct(&|_, r| r.ks[r.n() - 1].text),
        distinct(&|_, r| r.ks[r.n() - 1].env_strict),
        distinct(&|_, r| {
            let mut h = H::new("files");
            for &i in &r.ks[r.n() - 1].files {
                h.s(&r.files[i as usize].path).u(r.files[i as usize].hash);
            }
            h.get()
        }),
        with.iter().filter(|(_, r)| r.ks.iter().any(|k| k.main_dep)).count(),
        with.iter().filter(|(_, r)| r.ks.iter().any(|k| k.time_dep)).count(),
    );

    // ---- M3
    let _ = writeln!(o, "## M3: shorter shared prefixes\n");
    let _ = writeln!(
        o,
        "T(k) is the block's time scaled by the k-prefix's share of the recording parses' time \
         (an approximation: those parses record, the block's does not). Served: the share of the \
         total block time the k-prefix images shared by >= N commands would replace. The no-text \
         key leaves the block's own text out (its comments and line numbers; the include lines \
         still count through the lookups): the key an image with remapped main-file locations \
         would need.\n"
    );
    let _ = writeln!(
        o,
        "| k | commands with >= k includes | distinct keys (strict) | (relaxed) | (relaxed, no block text: largest group) | largest group (strict) | served >= 2 | >= 5 | >= 20 |\n|---|---|---|---|---|---|---|---|---|"
    );
    let keys_s = trees.prefixes(&c0, Flags::Strict);
    let keys_r = trees.prefixes(&c0, Flags::Relaxed);
    let keys_n: Vec<Vec<u64>> = units
        .iter()
        .map(|(u, r)| (1..=r.n()).map(|k| r.key_with(u, k, Flags::Relaxed, &c0, false)).collect())
        .collect();
    let t_k = |r: &Rec, k: usize| -> f64 {
        let n = r.n();
        r.block_ns as f64 * r.ks[k - 1].ns as f64 / r.ks[n - 1].ns.max(1) as f64
    };
    let max_n = with.iter().map(|(_, r)| r.n()).max().unwrap_or(0);
    let total_block: f64 = with.iter().map(|(_, r)| r.block_ns as f64).fold(0.0, |a, b| a + b);
    for k in 1..=max_n {
        let idx: Vec<usize> = (0..units.len()).filter(|&i| units[i].1.n() >= k).collect();
        if idx.len() < 2 && k > 1 {
            break;
        }
        let mut g: HashMap<u64, usize> = HashMap::new();
        for &i in &idx {
            *g.entry(keys_s[i][k - 1]).or_default() += 1;
        }
        let gr: HashSet<u64> = idx.iter().map(|&i| keys_r[i][k - 1]).collect();
        let mut gn: HashMap<u64, usize> = HashMap::new();
        for &i in &idx {
            *gn.entry(keys_n[i][k - 1]).or_default() += 1;
        }
        let served = |min: usize| {
            let t: f64 = idx
                .iter()
                .filter(|&&i| g[&keys_s[i][k - 1]] >= min)
                .map(|&i| t_k(&units[i].1, k))
                .fold(0.0, |a, b| a + b);
            pct(t, total_block)
        };
        let _ = writeln!(
            o,
            "| {k} | {} | {} | {} | {} ({}) | {} | {} | {} | {} |",
            idx.len(),
            g.len(),
            gr.len(),
            gn.len(),
            gn.values().max().copied().unwrap_or(0),
            g.values().max().copied().unwrap_or(0),
            served(2),
            served(5),
            served(20)
        );
    }
    let _ = writeln!(
        o,
        "\nPer command, the longest prefix shared with at least N commands (strict key):\n"
    );
    let _ = writeln!(
        o,
        "| N | commands with one | images | mean k chosen / mean n | served |\n|---|---|---|---|---|"
    );
    for min in [2, 5, 20] {
        let (chosen, _) = trees.shared(&c0, Flags::Strict, min);
        let mut g: HashMap<u64, usize> = HashMap::new();
        for (i, &k) in chosen.iter().enumerate() {
            if k > 0 {
                *g.entry(keys_s[i][k - 1]).or_default() += 1;
            }
        }
        let shared: Vec<usize> = (0..units.len())
            .filter(|&i| chosen[i] > 0 && g[&keys_s[i][chosen[i] - 1]] >= min)
            .collect();
        let images: HashSet<u64> = shared.iter().map(|&i| keys_s[i][chosen[i] - 1]).collect();
        let t = shared.iter().map(|&i| t_k(&units[i].1, chosen[i])).fold(0.0, |a, b| a + b);
        let mk = shared.iter().map(|&i| chosen[i] as f64).fold(0.0, |a, b| a + b)
            / shared.len().max(1) as f64;
        let mn = shared.iter().map(|&i| units[i].1.n() as f64).fold(0.0, |a, b| a + b)
            / shared.len().max(1) as f64;
        let _ = writeln!(
            o,
            "| {min} | {} | {} | {mk:.1} / {mn:.1} | {} |",
            shared.len(),
            images.len(),
            pct(t, total_block)
        );
    }
    let _ = writeln!(o);
    o.push_str(&headers_tables(units, &c0));
    o.push_str(&edit_tables(units, single, mass));
    o
}

/// The label above every per-header figure (M4, and M5's C columns and
/// tables): the context key is incomplete, so the counts bound sharing from
/// above.
const UPPER_BOUND: &str = "Upper bound: every per-header figure below is an upper bound on sharing, \
     computed from a context key that misses gaps (a)-(d) of `docs/design/prefix-image-entry.md` \
     §5, and Closed uses the header flags (no -D/-U, predefines or warning policy).";

/// M4's tables.
#[allow(clippy::too_many_lines, reason = "one table after the other")]
fn headers_tables(units: &[(Unit, Rec)], c0: &dyn Fn(&FileRec) -> u64) -> String {
    #[derive(Default)]
    struct Hd {
        commands: BTreeSet<usize>,
        instances: usize,
        ctx_strict: HashSet<u64>,
        ctx_header: HashSet<u64>,
        tokens: u64,
        self_contained: HashSet<u64>,
    }
    let mut o = String::new();
    let _ = writeln!(o, "## M4: per-header contexts\n\n{UPPER_BOUND}\n");
    let mut hd: BTreeMap<String, Hd> = BTreeMap::new();
    let mut total_tokens = 0u64;
    let mut subs = Vec::new();
    // Each inclusion's (header, context) image key and the commands that
    // have it.
    let mut ikeys: Vec<Vec<u64>> = Vec::new();
    let mut users: HashMap<u64, BTreeSet<usize>> = HashMap::new();
    for (ui, (u, r)) in units.iter().enumerate() {
        total_tokens += r.rows;
        let sub = r.subtree_tokens();
        let mut ks = Vec::with_capacity(r.insts.len());
        for (i, inst) in r.insts.iter().enumerate() {
            let h = hd.entry(r.files[inst.file as usize].path.clone()).or_default();
            h.commands.insert(ui);
            h.instances += 1;
            h.ctx_strict.insert(r.context(u, i, Flags::Strict, c0, true));
            let ch = r.context(u, i, Flags::Header, c0, true);
            ks.push(ch);
            users.entry(ch).or_default().insert(ui);
            h.ctx_header.insert(ch);
            if inst.out_refs == 0 {
                h.self_contained.insert(ch);
            }
            h.tokens += sub[i];
        }
        subs.push(sub);
        ikeys.push(ks);
    }
    let one_s = hd.values().filter(|h| h.ctx_strict.len() == 1).count();
    let one_h = hd.values().filter(|h| h.ctx_header.len() == 1).count();
    // Coverage: per command, the tokens of the outermost inclusions whose
    // header passes `ok`, over the block's tokens; time by that share.
    let cover = |ok: &dyn Fn(&Hd) -> bool| -> (f64, f64) {
        let (mut tok, mut all, mut t, mut tt) = (0.0, 0.0, 0.0, 0.0);
        for ((_, r), sub) in units.iter().zip(&subs) {
            if r.n() == 0 || r.rows == 0 {
                continue;
            }
            let mut covered = vec![false; r.insts.len()];
            let mut c = 0u64;
            for (i, inst) in r.insts.iter().enumerate() {
                let up = inst.parent.is_some_and(|p| covered[p as usize]);
                covered[i] = up || ok(&hd[&r.files[inst.file as usize].path]);
                if covered[i] && !up {
                    c += sub[i];
                }
            }
            tok += c as f64;
            all += r.rows as f64;
            t += r.block_ns as f64 * c as f64 / r.rows as f64;
            tt += r.block_ns as f64;
        }
        (tok / all.max(1.0), t / tt.max(1.0))
    };
    let _ = writeln!(
        o,
        "- headers read: {}; with one context: {one_h} (header flags: relaxed flags without -D/-U), \
         {one_s} (strict: all flags, the search list and the predefines)",
        hd.len()
    );
    let _ = writeln!(
        o,
        "\nShare of the blocks' tokens (and of their time, by that share: an approximation) inside the outermost inclusion of a header that passes:\n"
    );
    let _ = writeln!(o, "| headers that | tokens | time (approx.) |\n|---|---|---|");
    for (name, ok) in [
        (
            "have one context (header flags)",
            &(|h: &Hd| h.ctx_header.len() == 1) as &dyn Fn(&Hd) -> bool,
        ),
        ("have one context (strict)", &|h: &Hd| h.ctx_strict.len() == 1),
        ("have at most 2 contexts (header flags)", &|h: &Hd| h.ctx_header.len() <= 2),
        ("have at most 5 contexts (header flags)", &|h: &Hd| h.ctx_header.len() <= 5),
        ("have one context and no reference out of the subtree", &|h: &Hd| {
            h.ctx_header.len() == 1 && h.self_contained.len() == 1
        }),
    ] {
        let (a, b) = cover(ok);
        let _ = writeln!(o, "| {name} | {:.1}% | {:.1}% |", 100.0 * a, 100.0 * b);
    }
    // Sharing across commands: the outermost inclusions whose (header,
    // context) image at least N commands have.
    let instances: usize = ikeys.iter().map(Vec::len).sum();
    let _ = writeln!(
        o,
        "\nSharing across commands (header flags): {instances} inclusions, {} distinct (header, context) \
         images. Served: the blocks' tokens inside the outermost inclusions whose image at least N \
         commands have (the image holds the inclusion's subtree; time by the token share, an \
         approximation).\n\n| N | images | inclusions served (outermost) | tokens | time (approx.) |\n|---|---|---|---|---|",
        users.len()
    );
    for min in [2, 5, 20, 100] {
        let (mut tok, mut all, mut t, mut tt, mut served) = (0.0, 0.0, 0.0, 0.0, 0usize);
        let mut imgs = HashSet::new();
        for (((_, r), sub), ks) in units.iter().zip(&subs).zip(&ikeys) {
            if r.n() == 0 || r.rows == 0 {
                continue;
            }
            let mut covered = vec![false; r.insts.len()];
            let mut c = 0u64;
            for (i, inst) in r.insts.iter().enumerate() {
                let up = inst.parent.is_some_and(|p| covered[p as usize]);
                covered[i] = up || users[&ks[i]].len() >= min;
                if covered[i] && !up {
                    c += sub[i];
                    served += 1;
                    imgs.insert(ks[i]);
                }
            }
            tok += c as f64;
            all += r.rows as f64;
            t += r.block_ns as f64 * c as f64 / r.rows as f64;
            tt += r.block_ns as f64;
        }
        let _ = writeln!(
            o,
            "| {min} | {} | {served} | {} | {} |",
            imgs.len(),
            pct(tok, all),
            pct(t, tt)
        );
    }
    let mut v: Vec<(&String, &Hd)> = hd.iter().collect();
    v.sort_by(|a, b| b.1.commands.len().cmp(&a.1.commands.len()).then(b.1.tokens.cmp(&a.1.tokens)));
    let _ = writeln!(
        o,
        "\nThe 40 headers read by the most commands (subtree share: the tokens of its inclusions' subtrees over all blocks' tokens):\n"
    );
    let _ = writeln!(
        o,
        "| header | commands | inclusions | subtree share | contexts (header flags) | (strict) | self-contained contexts |\n|---|---|---|---|---|---|---|"
    );
    for (p, h) in v.iter().take(40) {
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} | {} | {} | {} |",
            short(p),
            h.commands.len(),
            h.instances,
            pct(h.tokens as f64, total_tokens as f64),
            h.ctx_header.len(),
            h.ctx_strict.len(),
            h.self_contained.len()
        );
    }
    v.sort_by(|a, b| {
        b.1.ctx_header.len().cmp(&a.1.ctx_header.len()).then(b.1.tokens.cmp(&a.1.tokens))
    });
    let _ = writeln!(o, "\nThe 15 headers with the most contexts (header flags):\n");
    let _ = writeln!(o, "| header | commands | contexts | subtree share |\n|---|---|---|---|");
    for (p, h) in v.iter().take(15) {
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} |",
            short(p),
            h.commands.len(),
            h.ctx_header.len(),
            pct(h.tokens as f64, total_tokens as f64)
        );
    }
    let mut hist: BTreeMap<usize, usize> = BTreeMap::new();
    for h in hd.values() {
        *hist.entry(h.ctx_header.len().min(21)).or_default() += 1;
    }
    let _ = writeln!(
        o,
        "\nContexts per header (header flags; 21 = more than 20) -> headers: {}\n",
        hist.iter().map(|(c, n)| format!("{c} -> {n}")).collect::<Vec<_>>().join(", ")
    );
    o
}

/// M5's tables.
#[allow(clippy::too_many_lines, reason = "one table after the other")]
fn edit_tables(units: &[(Unit, Rec)], single: &[String], mass: &[String]) -> String {
    let mut o = String::new();
    let trees = Trees { units };
    let empty = HashSet::new();
    let c0 = content_in(&empty);
    let base_a = trees.whole(&c0, Flags::Strict);
    let base_b = trees.shared(&c0, Flags::Strict, 2).1;
    let base_c = trees.headers(&c0, Flags::Header, true);
    let fan_in = |p: &str| {
        units
            .iter()
            .filter(|(_, r)| {
                r.n() > 0 && r.ks[r.n() - 1].files.iter().any(|&i| r.files[i as usize].path == p)
            })
            .count()
    };
    let _ = writeln!(o, "## M5: edits\n\n{UPPER_BOUND}\n");
    let _ = writeln!(
        o,
        "Units: (A) the whole block, strict key; (B) per command the longest prefix shared with >= 2 \
         commands (the whole block when none), strict key; (C) a (header, context) image per \
         inclusion, header flags, a definition read from outside counting as changed when its \
         file is. An image to rebuild is a key of the edited tree that the unedited tree does not \
         have; its cost is its tokens (A, B: the prefix's; C: the header's own).\n"
    );
    if !single.is_empty() {
        let _ = writeln!(
            o,
            "| edited header | commands reading it | A: commands whose key changes | A: images to rebuild | B: images to rebuild | C: images to rebuild |\n|---|---|---|---|---|---|"
        );
        for p in single {
            let e: HashSet<String> = std::iter::once(p.clone()).collect();
            let c = content_in(&e);
            let changed = units
                .iter()
                .filter(|(u, r)| {
                    r.n() > 0
                        && r.key(u, r.n(), Flags::Strict, &c) != r.key(u, r.n(), Flags::Strict, &c0)
                })
                .count();
            let a = trees.whole(&c, Flags::Strict);
            let b = trees.shared(&c, Flags::Strict, 2).1;
            let ch = trees.headers(&c, Flags::Header, true);
            let _ = writeln!(
                o,
                "| {} | {} | {changed} | {} | {} | {} |",
                short(p),
                fan_in(p),
                rebuilt(&a, &base_a, &base_a, &base_a),
                rebuilt(&b, &base_b, &base_b, &base_b),
                rebuilt(&ch, &base_c, &base_c, &base_c)
            );
        }
        let _ = writeln!(o);
    }
    if mass.is_empty() {
        return o;
    }
    let read: HashSet<&str> =
        units.iter().flat_map(|(_, r)| r.files.iter().map(|f| f.path.as_str())).collect();
    let mass_set: HashSet<String> = mass.iter().cloned().collect();
    let _ = writeln!(
        o,
        "Mass edit: {} files edited together, {} of them read by some block.\n",
        mass.len(),
        mass.iter().filter(|p| read.contains(p.as_str())).count()
    );
    let ce = content_in(&mass_set);
    let ed_a = trees.whole(&ce, Flags::Strict);
    let ed_b = trees.shared(&ce, Flags::Strict, 2).1;
    let ed_c = trees.headers(&ce, Flags::Header, true);
    let base_c2 = trees.headers(&c0, Flags::Header, false);
    let ed_c2 = trees.headers(&ce, Flags::Header, false);
    let _ = writeln!(
        o,
        "| unit | keys unedited | keys edited | shared by both trees | their share of the unedited images' tokens |\n|---|---|---|---|---|"
    );
    for (name, b, e) in [
        ("A whole block", &base_a, &ed_a),
        ("B longest shared prefix", &base_b, &ed_b),
        ("C per header", &base_c, &ed_c),
        ("C per header, definitions by text", &base_c2, &ed_c2),
    ] {
        let both: Vec<&u64> = b.keys().filter(|k| e.contains_key(k)).collect();
        let cost: u64 = both.iter().map(|k| b[k]).sum();
        let total: u64 = b.values().sum();
        let _ = writeln!(
            o,
            "| {name} | {} | {} | {} | {} |",
            b.len(),
            e.len(),
            both.len(),
            pct(cost as f64, total as f64)
        );
    }
    // Rounds that revert K edited files, picked by fan-in.
    let mut by_fan: Vec<(usize, &String)> =
        mass.iter().filter(|p| read.contains(p.as_str())).map(|p| (fan_in(p), p)).collect();
    by_fan.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let mid = by_fan.len() / 2;
    let _ = writeln!(
        o,
        "\nA round that reverts K of the edited files: images neither the edited nor the unedited tree has (rebuilds), with their share of the edited tree's tokens.\n"
    );
    let _ = writeln!(o, "| K | picked | A | B | C |\n|---|---|---|---|---|");
    for k in [1usize, 5, 20] {
        for (pick, from) in
            [("highest fan-in", 0usize), ("median fan-in", mid.saturating_sub(k / 2))]
        {
            let picked: Vec<&String> = by_fan.iter().skip(from).take(k).map(|(_, p)| *p).collect();
            if picked.len() < k {
                continue;
            }
            let reverted: HashSet<String> =
                mass_set.iter().filter(|p| !picked.contains(p)).cloned().collect();
            let cr = content_in(&reverted);
            let a = trees.whole(&cr, Flags::Strict);
            let b = trees.shared(&cr, Flags::Strict, 2).1;
            let ch = trees.headers(&cr, Flags::Header, true);
            let fans: Vec<String> =
                by_fan.iter().skip(from).take(k).map(|(f, _)| f.to_string()).collect();
            let _ = writeln!(
                o,
                "| {k} | {pick} (fan-in {}) | {} | {} | {} |",
                if k <= 5 { fans.join(", ") } else { format!("{}..{}", fans[0], fans[k - 1]) },
                rebuilt(&a, &ed_a, &base_a, &ed_a),
                rebuilt(&b, &ed_b, &base_b, &ed_b),
                rebuilt(&ch, &ed_c, &base_c, &ed_c)
            );
        }
    }
    let _ = writeln!(o);
    o.push_str(&c_tables(units, &mass_set, &by_fan));
    o.push_str(&d_tables(units, &mass_set, &by_fan));
    o
}

/// How a per-header image is keyed (the refinement of C).
#[derive(Clone, Copy, PartialEq, Eq)]
enum CKey {
    /// The preprocessor context ([`Rec::context`], header flags, a
    /// definition read from outside changing with its file).
    Pp,
    /// As `Pp`, but an inclusion with a written reference to a declaration
    /// outside its subtree is never shared (its image is its own).
    SelfContained,
    /// As `Pp`, plus the ordered contents of every file entered before
    /// the inclusion in its unit: any edit before it changes the key.
    Closed,
}

/// Every inclusion's image key under `how` in the tree `content` gives
/// (`tree` tells the trees apart for the images that are never shared).
fn c_keys(
    units: &[(Unit, Rec)],
    content: &dyn Fn(&FileRec) -> u64,
    how: CKey,
    tree: u64,
) -> Vec<Vec<u64>> {
    units
        .iter()
        .enumerate()
        .map(|(ui, (u, r))| {
            let mut before = H::new("closed");
            let mut out = Vec::with_capacity(r.insts.len());
            for (i, inst) in r.insts.iter().enumerate() {
                let ctx = r.context(u, i, Flags::Header, content, true);
                let f = &r.files[inst.file as usize];
                let key = match how {
                    CKey::Pp => ctx,
                    CKey::SelfContained if inst.out_refs == 0 => ctx,
                    CKey::SelfContained => {
                        H::new("own").u(ctx).u(ui as u64).u(i as u64).u(tree).get()
                    }
                    CKey::Closed => H::new("closed-key").u(ctx).u(before.0.clone().finish()).get(),
                };
                before.s(&f.path).u(content(f));
                out.push(key);
            }
            out
        })
        .collect()
}

/// The work (own tokens) of the distinct images in `keys` that `have`
/// lacks, and of all inclusions.
fn c_work(units: &[(Unit, Rec)], keys: &[Vec<u64>], have: &[&HashSet<u64>]) -> (u64, u64, usize) {
    let mut seen = HashSet::new();
    let (mut build, mut all) = (0u64, 0u64);
    for ((_, r), ks) in units.iter().zip(keys) {
        for (inst, k) in r.insts.iter().zip(ks) {
            all += inst.self_tokens;
            if !have.iter().any(|h| h.contains(k)) && seen.insert(*k) {
                build += inst.self_tokens;
            }
        }
    }
    (build, all, seen.len())
}

/// M5's refinement of C: the three ways to key a per-header image, by
/// the work (tokens) each round must parse.
fn c_tables(units: &[(Unit, Rec)], mass: &HashSet<String>, by_fan: &[(usize, &String)]) -> String {
    let mut o = String::new();
    let empty = HashSet::new();
    let c0 = content_in(&empty);
    let ce = content_in(mass);
    let _ = writeln!(o, "{UPPER_BOUND}\n");
    let _ = writeln!(
        o,
        "Per-header images (C) by key, counted in work: the own tokens of the images a round must \
         build, each distinct image once, over the own tokens of all inclusions of that round (the \
         work without images). Pp: the preprocessor context (a definition read from outside \
         changes with its file). Self-contained: Pp, but an inclusion with a written reference \
         out of its subtree is never shared (an approximation of the semantic context: it misses \
         failed lookups and the like). Closed: Pp plus the contents of every file entered before \
         the inclusion (any edit before it changes the key). Round 0: the unedited tree from an \
         empty store. Round 1: the edited tree, the store holding round 0's images. A revert \
         round: K edited files reverted, the store holding rounds 0 and 1.\n"
    );
    let _ = writeln!(
        o,
        "| key | images round 0 | work round 0 | images round 1 | work round 1 | revert 1 (top) | revert 5 (top) | revert 20 (top) | revert 1 (median) | revert 5 (median) | revert 20 (median) |\n|---|---|---|---|---|---|---|---|---|---|---|"
    );
    let mid = by_fan.len() / 2;
    for (name, how) in
        [("Pp", CKey::Pp), ("Self-contained", CKey::SelfContained), ("Closed", CKey::Closed)]
    {
        let k0 = c_keys(units, &c0, how, 0);
        let k1 = c_keys(units, &ce, how, 1);
        let s0: HashSet<u64> = k0.iter().flatten().copied().collect();
        let s1: HashSet<u64> = k1.iter().flatten().copied().collect();
        let (b0, a0, n0) = c_work(units, &k0, &[]);
        let (b1, a1, _) = c_work(units, &k1, &[&s0]);
        let n1 = s1.len();
        let mut cells = Vec::new();
        for (from, tag) in [(0usize, 2u64), (mid, 3)] {
            for k in [1usize, 5, 20] {
                let start = if from == 0 { 0 } else { mid.saturating_sub(k / 2) };
                let picked: HashSet<&String> =
                    by_fan.iter().skip(start).take(k).map(|(_, p)| *p).collect();
                if picked.len() < k {
                    cells.push("-".to_owned());
                    continue;
                }
                let rest: HashSet<String> =
                    mass.iter().filter(|p| !picked.contains(p)).cloned().collect();
                let cr = content_in(&rest);
                let kr = c_keys(units, &cr, how, tag * 100 + k as u64);
                let (b, a, _) = c_work(units, &kr, &[&s0, &s1]);
                cells.push(pct(b as f64, a as f64));
            }
        }
        let _ = writeln!(
            o,
            "| {name} | {n0} | {} | {n1} | {} | {} |",
            pct(b0 as f64, a0 as f64),
            pct(b1 as f64, a1 as f64),
            cells.join(" | ")
        );
    }
    let _ = writeln!(o);
    o
}

/// The own tokens a round must parse in one unit when the unit keeps a
/// chain of snapshots (D): resume from the last snapshot point before the
/// first file whose content differs from a stored round's, and parse
/// every inclusion from there. Snapshot points are the top-level include
/// lines (`top`) or every inclusion's entry; an inclusion still open at
/// the resume point is counted whole (an upper bound). `now` gives the
/// round's contents, `stored` each stored round's.
fn d_build(
    r: &Rec,
    now: &dyn Fn(&FileRec) -> u64,
    stored: &[&dyn Fn(&FileRec) -> u64],
    top: bool,
) -> u64 {
    let n = r.insts.len();
    let mut size = vec![1usize; n];
    // Children come after their parents.
    for i in (0..n).rev() {
        if let Some(p) = r.insts[i].parent {
            size[p as usize] += size[i];
        }
    }
    let point = |i: usize| i == n || !top || r.insts[i].parent.is_none();
    let mut cut = 0;
    for was in stored {
        let first = r
            .insts
            .iter()
            .position(|inst| {
                let f = &r.files[inst.file as usize];
                now(f) != was(f)
            })
            .unwrap_or(n);
        if let Some(c) = (0..=first).rev().find(|&i| point(i)) {
            cut = cut.max(c);
        }
    }
    r.insts
        .iter()
        .enumerate()
        .filter(|&(i, _)| i >= cut || (!top && i + size[i] > cut))
        .map(|(_, inst)| inst.self_tokens)
        .sum()
}

/// D's column: the work still to parse when each command keeps its own
/// chain of snapshots, for the rounds of [`c_tables`].
fn d_tables(units: &[(Unit, Rec)], mass: &HashSet<String>, by_fan: &[(usize, &String)]) -> String {
    let mut o = String::new();
    let empty = HashSet::new();
    let c0 = content_in(&empty);
    let ce = content_in(mass);
    let _ = writeln!(
        o,
        "Snapshot chain (D), counted in work as above: each command keeps snapshots of its own \
         parse, and a round resumes from the last snapshot before the first file whose content \
         differs from a stored round's (the main file's include lines are taken as unedited). \
         Nothing is shared across commands. Top-level: a snapshot after each include line of the \
         main file. Every boundary: one at every inclusion's entry, an inclusion still open at \
         the resume point counted whole. Round 0: no snapshot. Round 1: round 0's. A revert \
         round: rounds 0 and 1's.\n"
    );
    let _ = writeln!(
        o,
        "| snapshots at | per command with a block (mean) | work round 0 | work round 1 | revert 1 (top) | revert 5 (top) | revert 20 (top) | revert 1 (median) | revert 5 (median) | revert 20 (median) |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    let all: u64 = units.iter().flat_map(|(_, r)| &r.insts).map(|i| i.self_tokens).sum();
    let work = |now: &dyn Fn(&FileRec) -> u64, stored: &[&dyn Fn(&FileRec) -> u64], top: bool| {
        let b: u64 = units.iter().map(|(_, r)| d_build(r, now, stored, top)).sum();
        pct(b as f64, all as f64)
    };
    let mid = by_fan.len() / 2;
    let with_block = units.iter().filter(|(_, r)| !r.insts.is_empty()).count();
    for (name, top) in [("top-level include lines", true), ("every inclusion boundary", false)] {
        let points: usize = units
            .iter()
            .map(|(_, r)| {
                if top {
                    r.insts.iter().filter(|i| i.parent.is_none()).count()
                } else {
                    r.insts.len()
                }
            })
            .sum();
        let mut cells = vec![work(&c0, &[], top), work(&ce, &[&c0], top)];
        for from_mid in [false, true] {
            for k in [1usize, 5, 20] {
                let start = if from_mid { mid.saturating_sub(k / 2) } else { 0 };
                let picked: HashSet<&String> =
                    by_fan.iter().skip(start).take(k).map(|(_, p)| *p).collect();
                if picked.len() < k {
                    cells.push("-".to_owned());
                    continue;
                }
                let rest: HashSet<String> =
                    mass.iter().filter(|p| !picked.contains(p)).cloned().collect();
                let cr = content_in(&rest);
                cells.push(work(&cr, &[&c0, &ce], top));
            }
        }
        let _ = writeln!(
            o,
            "| {name} | {:.1} | {} |",
            points as f64 / with_block.max(1) as f64,
            cells.join(" | ")
        );
    }
    let _ = writeln!(o);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_is_the_leading_include_lines() {
        let t = b"//===- x.cpp -===//\n/* a\n b */\n#include \"a.h\" // c\n  #  include <b>\n\
                  #include_next <c> /* d\n e */\n#import \"d.h\"\n\nint x;\n#include \"late.h\"\n";
        let b = leading_block(t);
        assert_eq!(b.stop, Stop::Code);
        let lines: Vec<&str> = b
            .ends
            .iter()
            .map(|&e| std::str::from_utf8(&t[..e]).unwrap().lines().last().unwrap())
            .collect();
        assert_eq!(
            lines,
            ["#include \"a.h\" // c", "  #  include <b>", " e */", "#import \"d.h\""]
        );
        assert_eq!(b.ends.len(), 4);
        assert_eq!(
            &t[..b.ends[0]],
            &b"//===- x.cpp -===//\n/* a\n b */\n#include \"a.h\" // c\n"[..]
        );
        assert_eq!(&t[b.ends[2]..b.ends[3]], &b"#import \"d.h\"\n"[..]);
        // A conditional, a definition or a pragma ends the block.
        for d in ["#ifdef X\n", "#define X\n", "#pragma once\n", "#include_nextx\n"] {
            let t = format!("#include \"a.h\"\n{d}#include \"b.h\"\n");
            let b = leading_block(t.as_bytes());
            assert_eq!((b.ends.len(), b.stop), (1, Stop::Directive), "{d}");
        }
        assert_eq!(leading_block(b"#include <a>").ends, [12]);
        assert_eq!(leading_block(b"#include <a>").stop, Stop::End);
        assert_eq!(leading_block(b"#include \"a//b.h\"\nx\n").ends, [18]);
        // A splice continues the line.
        assert_eq!(leading_block(b"#include \\\n  <a>\nx\n").ends, [17]);
        assert!(leading_block(b"int x;\n#include <a>\n").ends.is_empty());
    }

    fn unit(name: &str, words: &[&str]) -> Unit {
        Unit {
            name: name.to_owned(),
            dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("Inputs").join("prefix"),
            argv0: "kiln++".to_owned(),
            edit: None,
            prefix: false,
            std: false,
            words: words.iter().map(|w| (*w).to_owned()).collect(),
        }
    }

    #[test]
    fn the_flags_of_a_key() {
        let u = unit(
            "u",
            &[
                "-DA",
                "-U",
                "B",
                "-I",
                "i1",
                "-Ii2",
                "-isystem",
                "s",
                "-Wall",
                "-Werror=x",
                "-std=c++17",
                "-o",
                "x.o",
                "-c",
                "-MD",
                "-MF",
                "x.d",
                "-g",
                "-fdiagnostics-color",
                "-fsyntax-only",
                "-fno-rtti",
                "-include",
                "pre.h",
                "x.cpp",
            ],
        );
        let tail = |m| key_flags(&u, m)[2..].join(" ");
        assert_eq!(
            tail(Flags::Strict),
            "-DA -U B -I i1 -Ii2 -isystem s -Wall -Werror=x -std=c++17 -fno-rtti -include pre.h"
        );
        assert_eq!(tail(Flags::Relaxed), "-DA -U B -std=c++17 -fno-rtti -include pre.h");
        assert_eq!(tail(Flags::Header), "-std=c++17 -fno-rtti -include pre.h");
        assert!(key_flags(&u, Flags::Strict)[0].starts_with("argv0="));
        assert!(key_flags(&u, Flags::Strict)[1].starts_with("cwd="));
    }

    /// The example's base command for `file`, with `extra` before it.
    fn cmd(name: &str, extra: &[&str], file: &str) -> Unit {
        let mut w = vec!["-std=c++17", "-nostdinc", "-fsyntax-only"];
        w.extend_from_slice(extra);
        w.push(file);
        unit(name, &w)
    }

    struct Keys {
        strict: u64,
        relaxed: u64,
        rec: Rec,
        unit: Unit,
    }

    fn keys(u: Unit) -> Keys {
        let rec = analyze(&u).unwrap_or_else(|e| panic!("{}: {e}", u.name));
        assert!(rec.n() > 0, "{}: no block", u.name);
        assert_eq!((rec.unit_errors, rec.block_errors), (0, 0), "{}", u.name);
        let base = HashSet::new();
        let c = content_in(&base);
        Keys {
            strict: rec.key(&u, rec.n(), Flags::Strict, &c),
            relaxed: rec.key(&u, rec.n(), Flags::Relaxed, &c),
            rec,
            unit: u,
        }
    }

    const BASE: [&str; 4] = ["-I", "inc1", "-I", "inc2"];

    fn with(extra: &[&str]) -> Vec<&'static str> {
        let mut v = BASE.to_vec();
        v.extend(
            extra.iter().map(|s| -> &'static str { Box::leak(s.to_string().into_boxed_str()) }),
        );
        v
    }

    /// The key gives equal keys exactly when the block parses alike, for
    /// each class of input the review names.
    #[test]
    fn keys_split_where_the_parse_can_differ() {
        let a = keys(cmd("a", &BASE, "a.cpp"));
        // Two units whose blocks have the same text, under one command:
        // one key.
        let b = keys(cmd("b", &BASE, "b.cpp"));
        assert_eq!((a.strict, a.relaxed), (b.strict, b.relaxed));
        let differs = |name: &str, extra: Vec<&str>, file: &str, relaxed_too: bool| {
            let k = keys(cmd(name, &extra, file));
            assert_ne!(a.strict, k.strict, "{name}: strict");
            if relaxed_too {
                assert_ne!(a.relaxed, k.relaxed, "{name}: relaxed");
            }
            k
        };
        differs("-D", with(&["-DCFG"]), "a.cpp", true);
        differs("-U", with(&["-UCFG"]), "a.cpp", true);
        // A -D the block never reads still splits the strict key.
        differs("-D unused", with(&["-DUNUSED"]), "a.cpp", true);
        differs("-I order", vec!["-I", "inc2", "-I", "inc1"], "a.cpp", true);
        differs("-isystem", vec!["-isystem", "inc1", "-I", "inc2"], "a.cpp", true);
        differs("-std", with(&["-std=c++20"]), "a.cpp", true);
        differs("-f", with(&["-fno-exceptions"]), "a.cpp", true);
        differs("-include", with(&["-include", "pre.h"]), "a.cpp", true);
        differs("include order", BASE.to_vec(), "c.cpp", true);
        // The block's own text: a comment line worded otherwise moves no
        // file and no lookup, but the image holds the main file's text and
        // its locations.
        differs("block text", BASE.to_vec(), "h.cpp", true);
        // inc1/x.h expands __FILE__: the same file reached by another
        // spelling of its directory gives another string, so another key
        // (the lookup log holds the spelling, the file table does not).
        differs("__FILE__", vec!["-I", "./inc1", "-I", "inc2"], "a.cpp", true);
        // Misses. Two search lists that miss alike: the strict key (the
        // list itself) splits them, the relaxed key (each lookup's result,
        // the misses left to a lookup check at load) does not. A failed
        // __has_include that now finds a file splits both.
        let e1 = keys(cmd("empty1", &with(&["-I", "empty1"]), "a.cpp"));
        let e2 = keys(cmd("empty2", &with(&["-I", "empty2"]), "a.cpp"));
        let p = keys(cmd("probe", &with(&["-I", "probe"]), "a.cpp"));
        assert_ne!(e1.strict, e2.strict, "the search list is in the strict key");
        assert_eq!(e1.relaxed, e2.relaxed, "two lists that miss alike");
        assert_ne!(e1.relaxed, p.relaxed, "a failed lookup that now succeeds");
        // Different for no reason that matters: the strict key keeps the
        // order of two warning options whose policy is the same.
        let w1 = keys(cmd("w1", &with(&["-Wall", "-Wextra"]), "a.cpp"));
        let w2 = keys(cmd("w2", &with(&["-Wextra", "-Wall"]), "a.cpp"));
        assert_ne!(w1.strict, w2.strict);
        assert_eq!(w1.relaxed, w2.relaxed);
        // __BASE_FILE__ names the main file: two units with one block text
        // get two keys.
        let f = keys(cmd("f", &BASE, "f.cpp"));
        let g = keys(cmd("g", &BASE, "g.cpp"));
        assert!(f.rec.ks[0].main_dep);
        assert_ne!(f.strict, g.strict);
        // An edit changes the key of the units that read the file only.
        let edited: HashSet<String> = a
            .rec
            .files
            .iter()
            .filter(|f| f.path.ends_with("one.h"))
            .map(|f| f.path.clone())
            .collect();
        assert_eq!(edited.len(), 1);
        let c = content_in(&edited);
        assert_ne!(a.rec.key(&a.unit, 2, Flags::Strict, &c), a.strict);
        assert_eq!(f.rec.key(&f.unit, 1, Flags::Strict, &c), f.strict);
        // The k-prefixes: a's first prefix is c's second's text? No: each
        // prefix has its own text, so a and b share both prefixes.
        assert_eq!(
            a.rec.key(&a.unit, 1, Flags::Strict, &content_in(&HashSet::new())),
            b.rec.key(&b.unit, 1, Flags::Strict, &content_in(&HashSet::new()))
        );
    }

    /// The context of one header's inclusion (M4) in `k`.
    fn context_of(k: &Keys, header: &str) -> u64 {
        let base = HashSet::new();
        let c = content_in(&base);
        let i = k
            .rec
            .insts
            .iter()
            .position(|i| k.rec.files[i.file as usize].path.ends_with(header))
            .unwrap_or_else(|| panic!("{}: no {header}", k.unit.name));
        k.rec.context(&k.unit, i, Flags::Header, &c, true)
    }

    #[test]
    fn header_contexts_read_the_macros_from_outside() {
        let a = keys(cmd("a", &BASE, "a.cpp"));
        let b = keys(cmd("b", &BASE, "b.cpp"));
        let c = keys(cmd("c", &BASE, "c.cpp"));
        // x.h reads nothing from outside: one context.
        assert_eq!(context_of(&a, "inc1/x.h"), context_of(&c, "inc1/x.h"));
        assert_eq!(context_of(&a, "leaf.h"), context_of(&b, "leaf.h"));
        // leaf.h tests ONE_SEEN, which one.h defines before it in a only.
        assert_ne!(context_of(&a, "leaf.h"), context_of(&c, "leaf.h"));
        // count.h's __COUNTER__ follows bump.h's in e.
        let d = keys(cmd("d", &[], "d.cpp"));
        let e = keys(cmd("e", &[], "e.cpp"));
        assert_ne!(context_of(&d, "count.h"), context_of(&e, "count.h"));
        // A -D the header never reads leaves its context; one it reads
        // does not.
        let du = keys(cmd("-D unused", &with(&["-DUNUSED"]), "a.cpp"));
        assert_eq!(context_of(&a, "leaf.h"), context_of(&du, "leaf.h"));
        let cfg = keys(cmd("-DCFG", &with(&["-DCFG"]), "a.cpp"));
        assert_ne!(context_of(&a, "one.h"), context_of(&cfg, "one.h"));
        // The subtree's tokens add up to the block's.
        let sub = a.rec.subtree_tokens();
        let top: u64 =
            a.rec.insts.iter().zip(&sub).filter(|(i, _)| i.parent.is_none()).map(|(_, t)| t).sum();
        assert_eq!(top + a.rec.main_tokens, a.rec.rows);
    }

    #[test]
    fn a_snapshot_chain_resumes_before_the_first_changed_file() {
        // a.h { b.h c.h } d.h, with 1, 10, 100 and 1000 own tokens.
        let mut r = Rec::default();
        for (i, (path, parent, t)) in
            [("a.h", None, 1), ("b.h", Some(0), 10), ("c.h", Some(0), 100), ("d.h", None, 1000)]
                .into_iter()
                .enumerate()
        {
            r.files.push(FileRec { hash: i as u64, bytes: 0, path: path.to_owned() });
            r.insts.push(Inst { parent, file: i as u32, self_tokens: t, ..Inst::default() });
        }
        let edit =
            |paths: &[&str]| -> HashSet<String> { paths.iter().map(|p| (*p).to_owned()).collect() };
        let (none, c, d) = (edit(&[]), edit(&["c.h"]), edit(&["d.h"]));
        let (c0, cc, cd) = (content_in(&none), content_in(&c), content_in(&d));
        // No snapshot: everything; an unchanged round: nothing.
        assert_eq!(d_build(&r, &cc, &[], true), 1111);
        assert_eq!(d_build(&r, &c0, &[&c0], true), 0);
        // c.h changed: the top-level chain resumes at a.h's line, every
        // boundary at c.h's entry (a.h, still open, is counted whole).
        assert_eq!(d_build(&r, &cc, &[&c0], true), 1111);
        assert_eq!(d_build(&r, &cc, &[&c0], false), 1101);
        // d.h changed: both resume at d.h's line.
        assert_eq!(d_build(&r, &cd, &[&c0], true), 1000);
        assert_eq!(d_build(&r, &cd, &[&c0], false), 1000);
        // The best stored round wins: c.h edited is stored.
        assert_eq!(d_build(&r, &cc, &[&c0, &cc], true), 0);
    }

    #[test]
    fn the_record_round_trips_and_the_report_counts_it() {
        let ks: Vec<Keys> = [("a", "a.cpp"), ("b", "b.cpp"), ("c", "c.cpp")]
            .into_iter()
            .map(|(n, f)| keys(cmd(n, &BASE, f)))
            .collect();
        for k in &ks {
            assert_eq!(Rec::read(&k.rec.write()).unwrap(), k.rec);
        }
        let units: Vec<(Unit, Rec)> = ks.into_iter().map(|k| (k.unit, k.rec)).collect();
        let t = tables(&units, &[], &[], &[]);
        assert!(t.contains("- Strict: 2 distinct keys over 3 commands; commands per key -> keys: 1 -> 1, 2 -> 1"), "{t}");
        // k = 1: a and b share "one.h"'s prefix, c has its own (also
        // without the block's text, the largest group being a and b).
        assert!(t.contains("| 1 | 3 | 2 | 2 | 2 (2) | 2 |"), "{t}");
        // Every per-header section carries the upper-bound label.
        assert!(t.contains(&format!("## M4: per-header contexts\n\n{UPPER_BOUND}\n")), "{t}");
        assert!(t.contains(&format!("## M5: edits\n\n{UPPER_BOUND}\n")), "{t}");
    }
}
