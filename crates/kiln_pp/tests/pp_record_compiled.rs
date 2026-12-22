//! Compiled-bytes query tests (WP-5535, `spec/pp.md` "Compiled bytes",
//! `docs/design/pp-compiled-bytes.md` §6):
//! 1. Closed world for `Yes` against tokens received by the client;
//! 2. Invariant T (outside skipped groups, directives, and invocations -> delivered run);
//! 3. Converse for `No` (replace each token in maximal `No` ranges by a fresh identifier);
//! 4. Tiling (per-byte uniqueness, range = first non-`Yes`, file = union of `compiled_in`,
//!    CRLF / lone CR / no final newline / trailing splice / directive inside macro args);
//! 5. Pins: P1-P12, C1-C10, A1-A18, directive head verification, macro-named invocations,
//!    VFWD closed world, every `NotCompiled` and every `NotKnown` variant;
//! 7. Carried / restored prefixes, encode/decode round-trip;
//! 8. Record states (`Structure`, error, early stop, client discarded, invalid UTF-8);
//! 9. Existing `fates` answers unchanged and zero `CompiledIndex` built by `fates`-only callers.
#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, LexOptions, Lexer, Std, TokKind};
use kiln_pp::{
    Compiled, CondOutcome, DirLineKind, EmbedData, EmbedRequest, Fate, IncOutcome, IncludeRequest,
    IncludeResolver, Instance, MemoryResolver, NotCompiled, NotKnown, PpOptions, PpRecord,
    PpRecordScope, Preprocessor, RecordCarry, ResolvedInclude, SpelledIn,
};
use kiln_snap::{Reader, Writer};
use kiln_source::{FileId, Loc, SourceManager};

// ---- test harness ----

struct Run {
    sm: SourceManager,
    interner: Interner,
    main: FileId,
    files: HashMap<String, FileId>,
    rec: PpRecord,
    received: Vec<Loc>,
    tokens: Vec<(std::mem::Discriminant<TokKind>, String)>,
}

/// Resolver supporting in-memory headers, search directories, and `#embed` data.
struct TestResolver {
    headers: HashMap<String, FileId>,
    /// Multi-dir headers for `__has_include_next` (`(dir_idx, name) -> FileId`).
    dirs: Vec<HashMap<String, FileId>>,
    embeds: HashMap<String, Vec<u8>>,
}

impl TestResolver {
    fn new() -> Self {
        Self { headers: HashMap::new(), dirs: Vec::new(), embeds: HashMap::new() }
    }
}

impl IncludeResolver for TestResolver {
    fn resolve(&mut self, _sm: &SourceManager, req: &IncludeRequest) -> Option<ResolvedInclude> {
        let name = &req.name;
        if let Some(after) = req.lookup_from {
            for (i, d) in self.dirs.iter().enumerate().skip(after as usize + 1) {
                if let Some(&file) = d.get(name) {
                    return Some(ResolvedInclude {
                        file,
                        lookup_index: Some(i as u32),
                        system: false,
                        extern_c: false,
                        path: None,
                    });
                }
            }
            return None;
        }
        for (i, d) in self.dirs.iter().enumerate() {
            if let Some(&file) = d.get(name) {
                return Some(ResolvedInclude {
                    file,
                    lookup_index: Some(i as u32),
                    system: false,
                    extern_c: false,
                    path: None,
                });
            }
        }
        self.headers.get(name).map(|&file| ResolvedInclude {
            file,
            lookup_index: None,
            system: false,
            extern_c: false,
            path: None,
        })
    }

    fn resolve_embed(&mut self, _sm: &SourceManager, req: &EmbedRequest) -> Option<EmbedData> {
        self.embeds.get(&req.name).map(|bytes| EmbedData {
            bytes: bytes.clone(),
            path: Some(req.name.clone()),
            lookup: Some(0),
            file: None,
        })
    }
}

fn run_unit(
    main_name: &str,
    main_src: &str,
    headers: &[(&str, &str)],
    embeds: &[(&str, &[u8])],
    opts_fn: impl FnOnce(&mut PpOptions),
) -> Run {
    let sm = SourceManager::new();
    let main = sm.add_virtual(main_name, main_src.to_owned()).unwrap();
    let mut files = HashMap::new();
    files.insert(main_name.to_owned(), main);
    let mut resolver = TestResolver::new();
    for &(name, text) in headers {
        let fid = sm.add_virtual(name, text.to_owned()).unwrap();
        files.insert(name.to_owned(), fid);
        resolver.headers.insert(name.to_owned(), fid);
    }
    for &(name, data) in embeds {
        // Also register an optional source buffer if caller wants to query it.
        if !files.contains_key(name)
            && let Ok(s) = std::str::from_utf8(data)
        {
            let fid = sm.add_virtual(name, s.to_owned()).unwrap();
            files.insert(name.to_owned(), fid);
        }
        resolver.embeds.insert(name.to_owned(), data.to_vec());
    }
    let interner = Interner::new();
    let (rec, received, tokens) = {
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        opts_fn(&mut opts);
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.set_include_resolver(Box::new(resolver));
        pp.enter_main_file(main);
        let mut received = Vec::new();
        let mut tokens = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            received.push(t.span.lo);
            let sp = kiln_source::Span::new(sm.spelling_loc(t.span.lo), sm.spelling_loc(t.span.hi));
            let text = sm.span_text(sp).unwrap_or("").to_owned();
            tokens.push((std::mem::discriminant(&t.kind), text));
        }
        (*pp.take_record().unwrap(), received, tokens)
    };
    Run { sm, interner, main, files, rec, received, tokens }
}

fn run_simple(src: &str) -> Run {
    run_unit("t.cpp", src, &[], &[], |_| {})
}

/// Byte offset of the 1-based line `line` in `src` (returns `lo..hi` including terminator).
fn line_range(src: &str, line: usize) -> Range<u32> {
    let mut cur = 1usize;
    let mut start = 0usize;
    for (idx, b) in src.bytes().enumerate() {
        if b == b'\n' {
            if cur == line {
                return (start as u32)..((idx + 1) as u32);
            }
            cur += 1;
            start = idx + 1;
        }
    }
    assert_eq!(cur, line, "line {line} out of range");
    (start as u32)..(src.len() as u32)
}

/// Byte range of the first occurrence of `needle` inside `line` (1-based) of `src`.
fn sub_in_line(src: &str, line: usize, needle: &str) -> Range<u32> {
    let lr = line_range(src, line);
    let slice = &src[lr.start as usize..lr.end as usize];
    let pos = slice
        .find(needle)
        .unwrap_or_else(|| panic!("needle {needle:?} not found in line {line}: {slice:?}"));
    let lo = lr.start + pos as u32;
    lo..(lo + needle.len() as u32)
}

/// Byte range of `needle` in `src`.
fn sub(src: &str, needle: &str) -> Range<u32> {
    let pos = src.find(needle).unwrap_or_else(|| panic!("needle {needle:?} not found"));
    (pos as u32)..((pos + needle.len()) as u32)
}

fn byte_ans(rec: &PpRecord, sm: &SourceManager, file: FileId, b: u32) -> Compiled {
    rec.compiled(sm, file, b..b + 1)
}

fn byte_ans_in(rec: &PpRecord, sm: &SourceManager, inst: Instance, b: u32) -> Compiled {
    rec.compiled_in(sm, inst, b..b + 1)
}

/// Normalizes a single-byte answer (strips `at` for equality across bytes).
fn tag(c: Compiled) -> (u8, Option<NotCompiled>, Option<NotKnown>) {
    match c {
        Compiled::Yes => (0, None, None),
        Compiled::No { why, .. } => (1, Some(why), None),
        Compiled::Unknown { why, .. } => (2, None, Some(why)),
    }
}

/// Collects maximal contiguous `No` ranges in `file`.
fn maximal_no_ranges(
    rec: &PpRecord,
    sm: &SourceManager,
    file: FileId,
) -> Vec<(Range<u32>, NotCompiled)> {
    let len = sm.file_len(file).unwrap();
    let mut out = Vec::new();
    let mut cur: Option<(u32, NotCompiled)> = None;
    for b in 0..len {
        match byte_ans(rec, sm, file, b) {
            Compiled::No { why, .. } => match cur {
                Some((_, prev)) if prev == why => {}
                Some((lo, prev)) => {
                    out.push((lo..b, prev));
                    cur = Some((b, why));
                }
                None => cur = Some((b, why)),
            },
            _ => {
                if let Some((lo, prev)) = cur.take() {
                    out.push((lo..b, prev));
                }
            }
        }
    }
    if let Some((lo, prev)) = cur {
        out.push((lo..len, prev));
    }
    out
}

/// Independently lexes `file` into `(tok_lo_off, tok_hi_off, kind)` using `kiln_lex`.
fn indep_lex(sm: &SourceManager, interner: &Interner, file: FileId) -> Vec<(u32, u32, TokKind)> {
    let base = sm.loc(file, 0);
    let mut lx = Lexer::new(sm, interner, file, base, LexOptions::default());
    let mut toks = Vec::new();
    loop {
        let t = lx.next();
        if t.kind == TokKind::Eof {
            break;
        }
        let lo = t.span.lo.to_raw() - base.to_raw();
        let hi = t.span.hi.to_raw() - base.to_raw();
        toks.push((lo, hi, t.kind));
    }
    toks
}

/// Section 6 item 4: exhaustive tiling check for every entered instance and file.
#[allow(clippy::too_many_lines)]
fn assert_tiling(r: &Run) {
    for &file in r.files.values() {
        let len = r.sm.file_len(file).unwrap();
        // Gather entered instances of `file` in canonical order (`Main` then `IncIx`).
        let mut insts: Vec<(Instance, Loc)> = Vec::new();
        if r.rec.main_file() == Some(file) {
            insts.push((Instance::Main, r.sm.loc(file, 0)));
        }
        for (i, inc) in r.rec.incs().iter().enumerate() {
            if inc.file == Some(file)
                && let IncOutcome::Entered { base } = inc.outcome
            {
                insts.push((Instance::Inclusion(kiln_pp::IncIx::from_index(i)), base));
            }
        }

        // Per-instance single-byte answers and prefix/suffix/subrange checks.
        let mut per_inst: Vec<Vec<Compiled>> = Vec::new();
        for &(inst, _) in &insts {
            let bytes: Vec<Compiled> =
                (0..len).map(|b| byte_ans_in(&r.rec, &r.sm, inst, b)).collect();
            // Check every byte has `at == b` when non-Yes.
            for (b, &c) in bytes.iter().enumerate() {
                match c {
                    Compiled::Yes => {}
                    Compiled::No { at, .. } | Compiled::Unknown { at, .. } => {
                        assert_eq!(at, b as u32, "single-byte at mismatch");
                    }
                }
            }
            // Check whole-file and boundary-transition subranges against per-byte answers.
            let mut probes: Vec<u32> = vec![0, len];
            for b in 1..len {
                if tag(bytes[b as usize]) != tag(bytes[b as usize - 1]) {
                    probes.push(b);
                }
            }
            probes.sort_unstable();
            probes.dedup();
            for &lo in &probes {
                for &hi in &probes {
                    if lo > hi {
                        continue;
                    }
                    let got = r.rec.compiled_in(&r.sm, inst, lo..hi);
                    let want = bytes[lo as usize..hi as usize]
                        .iter()
                        .copied()
                        .find(|&c| c != Compiled::Yes)
                        .unwrap_or(Compiled::Yes);
                    assert_eq!(got, want, "compiled_in({inst:?}, {lo}..{hi}) mismatch");
                }
            }
            per_inst.push(bytes);
        }

        // File-level per-byte union equals 2.4 combination of `compiled_in`.
        let file_bytes: Vec<Compiled> =
            (0..len).map(|b| byte_ans(&r.rec, &r.sm, file, b)).collect();
        if !insts.is_empty() {
            for b in 0..len as usize {
                let mut want: Option<Compiled> = None;
                let mut first_unk: Option<Compiled> = None;
                let mut first_no: Option<Compiled> = None;
                for ib in &per_inst {
                    match ib[b] {
                        Compiled::Yes => {
                            want = Some(Compiled::Yes);
                            break;
                        }
                        c @ Compiled::Unknown { .. } => {
                            first_unk.get_or_insert(c);
                        }
                        c @ Compiled::No { .. } => {
                            first_no.get_or_insert(c);
                        }
                    }
                }
                let expected = want.or(first_unk).or(first_no).unwrap();
                assert_eq!(
                    file_bytes[b],
                    expected,
                    "file union mismatch at byte {b} of {}",
                    r.sm.file_name(file)
                );
            }
        }

        // File-level `compiled(range)` equals first non-`Yes` byte.
        let mut probes: Vec<u32> = vec![0, len];
        for b in 1..len {
            if tag(file_bytes[b as usize]) != tag(file_bytes[b as usize - 1]) {
                probes.push(b);
            }
        }
        probes.sort_unstable();
        probes.dedup();
        for &lo in &probes {
            for &hi in &probes {
                if lo > hi {
                    continue;
                }
                let got = r.rec.compiled(&r.sm, file, lo..hi);
                let want = file_bytes[lo as usize..hi as usize]
                    .iter()
                    .copied()
                    .find(|&c| c != Compiled::Yes)
                    .unwrap_or(Compiled::Yes);
                assert_eq!(got, want, "compiled({}, {lo}..{hi}) mismatch", r.sm.file_name(file));
            }
        }
    }
}

/// Section 6 item 1: closed world for `Yes` against tokens received by the client.
#[allow(clippy::too_many_lines)]
fn assert_closed_world_yes(r: &Run) {
    // Build set of written file locations that produced a received token
    // (directly delivered, spelled from, or made from).
    let mut received_written: HashSet<Loc> = HashSet::new();
    let mut received_exp_locs: HashSet<Loc> = HashSet::new();
    for &l in &r.received {
        received_exp_locs.insert(r.sm.expansion_loc(l));
        match r.rec.spelled_in(&r.sm, l) {
            SpelledIn::File(at) | SpelledIn::Arg(at) | SpelledIn::Body(_, at) => {
                received_written.insert(at);
            }
            _ => {}
        }
        // Also walk made operands back to written tokens.
        let mut stack = vec![l];
        let mut seen = HashSet::new();
        while let Some(cur) = stack.pop() {
            if !seen.insert(cur) {
                continue;
            }
            if cur.is_file() {
                received_written.insert(cur);
            }
            if let Some(m) = r.rec.made(&r.sm, cur) {
                for &op in m.operands {
                    stack.push(op);
                    let sp = r.sm.spelling_loc(op);
                    if sp.is_file() {
                        received_written.insert(sp);
                    }
                }
                if let Some(arg) = m.arg
                    && let Some(exp) = m.exp
                    && let Some(a) = r.rec.args(exp).nth(arg as usize)
                {
                    for &t in a.toks {
                        stack.push(t);
                    }
                }
            }
        }
    }

    // Check every entered non-prefix, non-discarded instance.
    let mut insts: Vec<(Instance, FileId, Loc)> = Vec::new();
    if let Some(main) = r.rec.main_file() {
        insts.push((Instance::Main, main, r.sm.loc(main, 0)));
    }
    for (i, inc) in r.rec.incs().iter().enumerate() {
        if let IncOutcome::Entered { base } = inc.outcome
            && let Some(f) = inc.file
        {
            insts.push((Instance::Inclusion(kiln_pp::IncIx::from_index(i)), f, base));
        }
    }

    let dirs: Vec<_> = r.rec.dir_facts().collect();
    let mod_dirs: Vec<_> = r.rec.mod_dirs().collect();

    for (inst, file, base) in insts {
        let toks = indep_lex(&r.sm, &r.interner, file);
        for (lo, hi, _kind) in toks {
            if r.rec.compiled_in(&r.sm, inst, lo..hi) != Compiled::Yes {
                continue;
            }
            let loc = base.with_offset(lo);
            // Witness 1: received directly or spelled/made into a received token.
            if received_written.contains(&loc) || received_exp_locs.contains(&loc) {
                continue;
            }
            // Witness 2: on an executed directive line and NOT an argument token
            // whose fates are all dropped.
            let on_dir = dirs.iter().find(|d| d.hash <= loc && loc <= d.end);
            let on_mod = mod_dirs.iter().find(|m| m.lo <= loc && loc < m.end);
            if let Some(d) = on_dir {
                // Check fates if this token is an argument token on the directive line.
                let fates: Vec<_> = r.rec.fates(&r.sm, loc).collect();
                let all_dropped = !fates.is_empty()
                    && fates.iter().all(|(_, f)| matches!(f, Fate::Dropped { .. }));
                assert!(
                    !all_dropped,
                    "K1 violation: directive-line dropped arg token at {}:{} answered Yes (fates={fates:?})",
                    r.sm.file_name(file),
                    lo
                );
                // Directive itself must not be NotEvaluated or Discarded pragma.
                assert_ne!(d.kind, DirLineKind::Invalid);
                continue;
            }
            if on_mod.is_some() {
                continue;
            }
            // Witness 3: live invocation name/punct/arg/builtin (its fates have Delivered,
            // live Invoked, Stringized/Pasted, or executed Directive).
            let fates: Vec<_> = r.rec.fates(&r.sm, loc).collect();
            let has_witness = fates.iter().any(|(_, f)| {
                matches!(
                    f,
                    Fate::Delivered { .. }
                        | Fate::Invoked { .. }
                        | Fate::Directive { .. }
                        | Fate::Stringized { .. }
                        | Fate::Pasted { .. }
                )
            });
            // Also allow tokens inside a live top-level builtin call (e.g. `HAS(maybe_unused)`).
            let in_builtin = r.rec.exps().iter().any(|x| {
                let def = &r.rec.def(x.def).def;
                def.builtin().is_some()
                    && x.end.is_file()
                    && r.sm.same_entry_distance(base, x.end).is_some()
                    && {
                        let start = r.sm.expansion_loc(x.name);
                        r.sm.same_entry_distance(base, start).is_some()
                            && start <= loc
                            && loc <= x.end
                    }
            });
            assert!(
                has_witness || in_builtin,
                "K1 violation: Yes token at {}:{lo}..{hi} ({:?}) has no positive witness (fates={fates:?})",
                r.sm.file_name(file),
                &r.sm.text(file)[lo as usize..hi as usize]
            );
        }
    }
}

/// Section 6 item 2: Invariant T — every token outside skipped groups,
/// directive lines (`dirs` + `mod_dirs`), and invocations is delivered to the client.
fn assert_invariant_t(r: &Run) {
    let received_set: HashSet<Loc> = r.received.iter().copied().collect();
    let dirs: Vec<_> = r.rec.dir_facts().collect();
    let mod_dirs: Vec<_> = r.rec.mod_dirs().collect();

    let mut insts: Vec<(FileId, Loc)> = Vec::new();
    if let Some(main) = r.rec.main_file() {
        insts.push((main, r.sm.loc(main, 0)));
    }
    for (i, inc) in r.rec.incs().iter().enumerate() {
        if i < r.rec.carried_inclusions() {
            continue;
        }
        // Skip -imacros instances.
        let is_imacros =
            dirs.iter().any(|d| d.hash == inc.hash && d.kind == DirLineKind::IncludeMacros);
        if is_imacros {
            continue;
        }
        if let IncOutcome::Entered { base } = inc.outcome
            && let Some(f) = inc.file
        {
            insts.push((f, base));
        }
    }

    for (file, base) in insts {
        let toks = indep_lex(&r.sm, &r.interner, file);
        for (lo, hi, _kind) in toks {
            let loc = base.with_offset(lo);
            if r.rec
                .cond_at(&r.sm, loc)
                .is_some_and(|c| r.rec.cond(c).outcome() != CondOutcome::Taken)
            {
                continue;
            }
            if dirs.iter().any(|d| d.hash <= loc && loc <= d.end) {
                continue;
            }
            if mod_dirs.iter().any(|m| m.lo <= loc && loc < m.end) {
                continue;
            }
            // Inside any recorded invocation (macro or builtin, including macro-named).
            let in_inv = r.rec.exps().iter().enumerate().any(|(ei, x)| {
                let name_site = r.sm.expansion_loc(x.name);
                if x.name == loc || x.end == loc {
                    return true;
                }
                if x.end.is_file()
                    && r.sm.same_entry_distance(base, name_site).is_some()
                    && r.sm.same_entry_distance(base, x.end).is_some()
                    && name_site <= loc
                    && loc <= x.end
                {
                    return true;
                }
                r.rec.args(kiln_pp::ExpIx::from_index(ei)).any(|a| a.toks.contains(&loc))
            });
            if in_inv {
                continue;
            }
            assert!(
                received_set.contains(&loc),
                "Invariant T violated at {}:{lo}..{hi} ({:?}): token outside skipped/dir/invocation was not delivered",
                r.sm.file_name(file),
                &r.sm.text(file)[lo as usize..hi as usize]
            );
        }
    }
}

/// Section 6 item 3: converse for `No` — replace every token inside each
/// maximal `No` range with a fresh non-macro identifier, re-run, and assert
/// identical client token stream and identical conditional/inclusion outcomes.
fn assert_converse_no(
    main_name: &str,
    main_src: &str,
    headers: &[(&str, &str)],
    embeds: &[(&str, &[u8])],
) {
    let orig = run_unit(main_name, main_src, headers, embeds, |_| {});
    let orig_conds: Vec<_> = orig.rec.conds().iter().map(kiln_pp::Conditional::outcome).collect();
    let orig_incs: Vec<_> =
        orig.rec.incs().iter().map(|i| (i.kind, std::mem::discriminant(&i.outcome))).collect();

    let no_ranges = maximal_no_ranges(&orig.rec, &orig.sm, orig.main);
    let toks = indep_lex(&orig.sm, &orig.interner, orig.main);
    let mut seq = 0usize;
    for (nr, why) in no_ranges {
        if why == NotCompiled::NotEntered {
            continue;
        }
        // Build mutated main_src replacing each lexed non-delimiter token completely
        // inside `nr` by a fresh identifier (section 6 item 3: no comma, parenthesis,
        // quote, `#`, comment opener, or line terminator added or removed).
        let mut pieces: Vec<(u32, u32)> = toks
            .iter()
            .filter(|&&(lo, hi, kind)| {
                lo >= nr.start
                    && hi <= nr.end
                    && !matches!(
                        kind,
                        TokKind::Punct(
                            kiln_lex::Punct::LParen
                                | kiln_lex::Punct::RParen
                                | kiln_lex::Punct::Comma
                                | kiln_lex::Punct::Hash
                                | kiln_lex::Punct::HashHash
                        )
                    )
            })
            .map(|&(lo, hi, _)| (lo, hi))
            .collect();
        if pieces.is_empty() {
            continue;
        }
        pieces.sort_unstable();
        let mut mutated = String::with_capacity(main_src.len() + 64);
        let mut cursor = 0usize;
        for (lo, hi) in pieces {
            mutated.push_str(&main_src[cursor..lo as usize]);
            seq += 1;
            let _ = write!(mutated, "__kiln_fresh_{seq}");
            cursor = hi as usize;
        }
        mutated.push_str(&main_src[cursor..]);

        let after = run_unit(main_name, &mutated, headers, embeds, |_| {});
        assert_eq!(
            after.tokens,
            orig.tokens,
            "converse failed (client tokens changed) after replacing No({why:?}) range {nr:?} ({:?})",
            &main_src[nr.start as usize..nr.end as usize]
        );
        let after_conds: Vec<_> =
            after.rec.conds().iter().map(kiln_pp::Conditional::outcome).collect();
        let after_incs: Vec<_> =
            after.rec.incs().iter().map(|i| (i.kind, std::mem::discriminant(&i.outcome))).collect();
        assert_eq!(after_conds, orig_conds, "converse failed (cond outcomes changed) on {nr:?}");
        assert_eq!(after_incs, orig_incs, "converse failed (inc outcomes changed) on {nr:?}");
    }
}

// =========================================================================
// SECTION 5 PINS: P1 - P12
// =========================================================================

#[test]
fn pin_p1_only_probed() {
    let p1 = "// p1.cpp\n#if __has_include(\"only.h\")\n#endif\n";
    let only = "// only.h\nint only;\n";
    let r = run_unit("p1.cpp", p1, &[("only.h", only)], &[], |_| {});
    let only_id = r.files["only.h"];
    assert_eq!(r.rec.compiled(&r.sm, r.main, 0..p1.len() as u32), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, only_id, 0..only.len() as u32),
        Compiled::No { at: 0, why: NotCompiled::NotEntered }
    );
    assert_eq!(
        r.rec.compiled(&r.sm, only_id, 5..12),
        Compiled::No { at: 5, why: NotCompiled::NotEntered }
    );
    assert_eq!(r.rec.compiled(&r.sm, only_id, 5..5), Compiled::Yes);
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
}

#[test]
fn pin_p2_has_include_next() {
    let inc1 = "// inc1/only.h\n#if __has_include_next(<only.h>)\n#endif\n";
    let inc2 = "// inc2/only.h\nint next;\n";
    let p2 = "// p2.cpp\n#include <only.h>\n";
    let sm = SourceManager::new();
    let main = sm.add_virtual("p2.cpp", p2.to_owned()).unwrap();
    let h1 = sm.add_virtual("inc1/only.h", inc1.to_owned()).unwrap();
    let h2 = sm.add_virtual("inc2/only.h", inc2.to_owned()).unwrap();
    let mut resolver = TestResolver::new();
    resolver.dirs.push(HashMap::from([("only.h".to_owned(), h1)]));
    resolver.dirs.push(HashMap::from([("only.h".to_owned(), h2)]));
    let interner = Interner::new();
    let rec = {
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.set_include_resolver(Box::new(resolver));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        *pp.take_record().unwrap()
    };
    assert_eq!(rec.compiled(&sm, main, 0..p2.len() as u32), Compiled::Yes);
    assert_eq!(rec.compiled(&sm, h1, 0..inc1.len() as u32), Compiled::Yes);
    assert_eq!(
        rec.compiled(&sm, h2, 0..inc2.len() as u32),
        Compiled::No { at: 0, why: NotCompiled::NotEntered }
    );
}

#[test]
fn pin_p3_only_embedded() {
    let p3 = "// p3.cpp\nconst char d[] = {\n#embed \"data.h\"\n};\n";
    let data = b"// data.h\n";
    let r = run_unit("p3.cpp", p3, &[], &[("data.h", data)], |_| {});
    let data_id = r.files["data.h"];
    assert_eq!(r.rec.compiled(&r.sm, r.main, 0..p3.len() as u32), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, data_id, 0..data.len() as u32),
        Compiled::No { at: 0, why: NotCompiled::NotEntered }
    );
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
}

#[test]
fn pin_p4_guard_already_defined() {
    let only = "// only.h\n#ifndef ONLY_H\n#define ONLY_H\nint body;\n#endif\n";
    let p4 = "// p4.cpp\n#define ONLY_H\n#include \"only.h\"\n";
    let r = run_unit("p4.cpp", p4, &[("only.h", only)], &[], |_| {});
    let only_id = r.files["only.h"];
    assert_eq!(r.rec.compiled(&r.sm, r.main, 0..p4.len() as u32), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, only_id, line_range(only, 1)), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, only_id, line_range(only, 2)), Compiled::Yes);
    let l3 = line_range(only, 3);
    let l4 = line_range(only, 4);
    assert_eq!(
        r.rec.compiled(&r.sm, only_id, l3.start..l4.end),
        Compiled::No { at: l3.start, why: NotCompiled::Skipped }
    );
    assert_eq!(r.rec.compiled(&r.sm, only_id, line_range(only, 5)), Compiled::Yes);
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
}

#[test]
fn pin_p5_second_inclusion_skipped() {
    let only = "// only.h\n#pragma once\nint body;\n";
    let p5 = "// p5.cpp\n#include \"only.h\"\n#include \"only.h\"\n";
    let r = run_unit("p5.cpp", p5, &[("only.h", only)], &[], |_| {});
    let only_id = r.files["only.h"];
    assert_eq!(r.rec.compiled(&r.sm, only_id, 0..only.len() as u32), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, 0..p5.len() as u32), Compiled::Yes);
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
}

#[test]
fn pin_p6_groups_and_conditions() {
    let p6 = "\
// p6.cpp
#if 0
int a;
#endif
#if 1
int b;
#elif UNSEEN
int c;
#else
int d;
#endif
";
    let r = run_simple(p6);
    let l3 = line_range(p6, 3);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, 0..p6.len() as u32),
        Compiled::No { at: l3.start, why: NotCompiled::Skipped }
    );
    for ln in [1, 2, 4, 5, 6, 9, 11] {
        assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p6, ln)), Compiled::Yes, "L{ln}");
    }
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l3.clone()),
        Compiled::No { at: l3.start, why: NotCompiled::Skipped }
    );
    let elif_head = sub_in_line(p6, 7, "#elif");
    let elif_rest = sub_in_line(p6, 7, " UNSEEN");
    let l7 = line_range(p6, 7);
    assert_eq!(r.rec.compiled(&r.sm, r.main, elif_head), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, elif_rest.clone()),
        Compiled::No { at: elif_rest.start, why: NotCompiled::NotEvaluated }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, elif_rest.end..l7.end), Compiled::Yes);
    let l8 = line_range(p6, 8);
    let l10 = line_range(p6, 10);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l8.clone()),
        Compiled::No { at: l8.start, why: NotCompiled::Skipped }
    );
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l10.clone()),
        Compiled::No { at: l10.start, why: NotCompiled::Skipped }
    );
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
    assert_converse_no("p6.cpp", p6, &[], &[]);
}

#[test]
fn pin_p7_replacement_lists() {
    let p7 = "\
// p7.cpp
#define NEVER(x) helper(x)
#define USED(x) (x)
#define TESTED 1
#ifdef TESTED
#endif
#define OPT(x, ...) x __VA_OPT__(+ __VA_ARGS__)
int v = USED(1) + OPT(2);
";
    let r = run_simple(p7);
    let h_range = sub_in_line(p7, 2, "helper(x)");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, 0..p7.len() as u32),
        Compiled::No { at: h_range.start, why: NotCompiled::NotExpanded }
    );
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, sub_in_line(p7, 2, "#define NEVER(x) ")),
        Compiled::Yes
    );
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, h_range.clone()),
        Compiled::No { at: h_range.start, why: NotCompiled::NotExpanded }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, h_range.end..line_range(p7, 2).end), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p7, 3)), Compiled::Yes);
    let one = sub_in_line(p7, 4, "1");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, one.clone()),
        Compiled::No { at: one.start, why: NotCompiled::NotExpanded }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p7, 4).start..one.start), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, one.end..line_range(p7, 4).end), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p7, 5)), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p7, 6)), Compiled::Yes);
    let opt_head = sub_in_line(p7, 7, "#define OPT(x, ...) x __VA_OPT__(");
    let opt_body = sub_in_line(p7, 7, "+ __VA_ARGS__");
    assert_eq!(r.rec.compiled(&r.sm, r.main, opt_head), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, opt_body.clone()),
        Compiled::No { at: opt_body.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, opt_body.end..line_range(p7, 7).end), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p7, 8)), Compiled::Yes);
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
    assert_converse_no("p7.cpp", p7, &[], &[]);
}

#[test]
fn pin_p8_arguments() {
    let p8 = "\
// p8.cpp
#define QUIET(e)
#define LOUD(e) (e)
#define STR(e) #e
#define DROP_STR(e) QUIET(STR(e))
void h(int v) {
  QUIET(v + 1);
  LOUD(v + 2);
  (void)STR(v + 3);
  DROP_STR(v + 4);
}
";
    let r = run_simple(p8);
    let l5_prefix = sub_in_line(p8, 5, "#define DROP_STR(e) QUIET(");
    let l5_str = l5_prefix.end..l5_prefix.end + 4;
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, 0..p8.len() as u32),
        Compiled::No { at: l5_str.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, l5_prefix), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l5_str.clone()),
        Compiled::No { at: l5_str.start, why: NotCompiled::Dropped }
    );
    let l5_e = l5_str.end..l5_str.end + 1;
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l5_e.clone()),
        Compiled::Unknown { at: l5_e.start, why: NotKnown::NoToken }
    );
    let l5_rp1 = l5_e.end..l5_e.end + 1;
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l5_rp1.clone()),
        Compiled::No { at: l5_rp1.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, l5_rp1.end..line_range(p8, 5).end), Compiled::Yes);

    let l7_arg = sub_in_line(p8, 7, "v + 1");
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p8, 7).start..l7_arg.start), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l7_arg.clone()),
        Compiled::No { at: l7_arg.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, l7_arg.end..line_range(p8, 7).end), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p8, 8)), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p8, 9)), Compiled::Yes);
    let l10_arg = sub_in_line(p8, 10, "v + 4");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, line_range(p8, 10).start..l10_arg.start),
        Compiled::Yes
    );
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l10_arg.clone()),
        Compiled::No { at: l10_arg.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, l10_arg.end..line_range(p8, 10).end), Compiled::Yes);
    for ln in [2, 3, 4, 6, 11] {
        assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p8, ln)), Compiled::Yes, "L{ln}");
    }
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
    assert_converse_no("p8.cpp", p8, &[], &[]);
}

#[test]
fn pin_p9_same_file_entered_twice() {
    let part = "\
// part.def
#ifdef WANT_A
int a;
#endif
#ifdef WANT_B
int b;
#endif
#ifdef WANT_C
int c;
#endif
";
    let p9 = "\
// p9.cpp
#define WANT_A
#include \"part.def\"
#undef WANT_A
#define WANT_B
#include \"part.def\"
";
    let r = run_unit("p9.cpp", p9, &[("part.def", part)], &[], |_| {});
    let part_id = r.files["part.def"];
    let l3 = line_range(part, 3);
    let l6 = line_range(part, 6);
    let l9 = line_range(part, 9);
    assert_eq!(r.rec.compiled(&r.sm, r.main, 0..p9.len() as u32), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, part_id, l3.start..l6.end), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, part_id, l9.clone()),
        Compiled::No { at: l9.start, why: NotCompiled::Skipped }
    );
    assert_eq!(
        r.rec.compiled(&r.sm, part_id, 0..part.len() as u32),
        Compiled::No { at: l9.start, why: NotCompiled::Skipped }
    );
    let entered: Vec<_> = r
        .rec
        .incs()
        .iter()
        .enumerate()
        .filter_map(|(i, inc)| {
            (inc.file == Some(part_id) && matches!(inc.outcome, IncOutcome::Entered { .. }))
                .then_some(Instance::Inclusion(kiln_pp::IncIx::from_index(i)))
        })
        .collect();
    assert_eq!(entered.len(), 2);
    assert_eq!(
        r.rec.compiled_in(&r.sm, entered[0], l6.clone()),
        Compiled::No { at: l6.start, why: NotCompiled::Skipped }
    );
    assert_eq!(
        r.rec.compiled_in(&r.sm, entered[1], l3.clone()),
        Compiled::No { at: l3.start, why: NotCompiled::Skipped }
    );
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
}

#[test]
fn pin_p10_and_p11_pragmas_and_uninstantiated_template() {
    let hdr_src = "// p10.h\n#pragma once\n#pragma some_unknown_tool name\n";
    let main_src = "// p10.cpp\n#include \"p10.h\"\n";
    let r = run_unit("p10.cpp", main_src, &[("p10.h", hdr_src)], &[], |_| {});
    let hid = r.files["p10.h"];
    assert_eq!(r.rec.compiled(&r.sm, r.main, 0..main_src.len() as u32), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, hid, line_range(hdr_src, 2)), Compiled::Yes);
    let head = sub_in_line(hdr_src, 3, "#pragma");
    let rest = sub_in_line(hdr_src, 3, " some_unknown_tool name");
    assert_eq!(r.rec.compiled(&r.sm, hid, head), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, hid, rest.clone()),
        Compiled::Unknown { at: rest.start, why: NotKnown::PassedOn }
    );
    assert_eq!(r.rec.compiled(&r.sm, hid, rest.end..line_range(hdr_src, 3).end), Compiled::Yes);
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);

    let p11 = "// p11.cpp\ntemplate <class T> int t(T v) { return v.member; }\n";
    let r11 = run_simple(p11);
    assert_eq!(r11.rec.compiled(&r11.sm, r11.main, 0..p11.len() as u32), Compiled::Yes);
    assert_tiling(&r11);
    assert_closed_world_yes(&r11);
    assert_invariant_t(&r11);
}

#[test]
fn pin_p12_and_directive_line_invocations() {
    // Dropped arguments on evaluated `#if`, `#include`, `#if __has_include`, `#elif`.
    let p12 = "\
// p12.cpp
#define FIRST(a, b) a
#define QUIET(e)
#define PREREQ(maj, min) 0
#if FIRST(1, junk) && !PREREQ(4, old_name) QUIET(gone)
int x;
#endif
";
    let r = run_simple(p12);
    let junk = sub_in_line(p12, 5, " junk");
    let four = sub_in_line(p12, 5, "4");
    let old_name = sub_in_line(p12, 5, " old_name");
    let gone = sub_in_line(p12, 5, "gone");
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p12, 5).start..junk.start), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, junk.clone()),
        Compiled::No { at: junk.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, junk.end..four.start), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, four.clone()),
        Compiled::No { at: four.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, four.end..old_name.start), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, old_name.clone()),
        Compiled::No { at: old_name.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, old_name.end..gone.start), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, gone.clone()),
        Compiled::No { at: gone.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, gone.end..line_range(p12, 5).end), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p12, 2)), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p12, 4)), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(p12, 6)), Compiled::Yes);
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
    assert_converse_no("p12.cpp", p12, &[], &[]);

    // `#include HDR(used, unused)`, `#if __has_include(HDR(used, unused))`,
    // and `#elif` evaluated after not-taken `#if`.
    let hdr = "int from_h;\n";
    let dir_inv = "\
#define HDR(h, drop) h
#define PICK1(a, b) a
#include HDR(\"h.h\", dead_inc)
#if __has_include(HDR(\"h.h\", dead_probe))
int ok1;
#endif
#if 0
int skip;
#elif PICK1(1, dead_elif)
int ok2;
#endif
";
    let r2 = run_unit("dir_inv.cpp", dir_inv, &[("h.h", hdr)], &[], |_| {});
    let dead_inc = sub_in_line(dir_inv, 3, " dead_inc");
    let dead_probe = sub_in_line(dir_inv, 4, " dead_probe");
    let dead_elif = sub_in_line(dir_inv, 9, " dead_elif");
    assert_eq!(
        r2.rec.compiled(&r2.sm, r2.main, dead_inc.clone()),
        Compiled::No { at: dead_inc.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r2.rec.compiled(&r2.sm, r2.main, sub_in_line(dir_inv, 3, "\"h.h\"")), Compiled::Yes);
    assert_eq!(
        r2.rec.compiled(&r2.sm, r2.main, dead_probe.clone()),
        Compiled::No { at: dead_probe.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r2.rec.compiled(&r2.sm, r2.main, sub_in_line(dir_inv, 4, "\"h.h\"")), Compiled::Yes);
    assert_eq!(
        r2.rec.compiled(&r2.sm, r2.main, dead_elif.clone()),
        Compiled::No { at: dead_elif.start, why: NotCompiled::Dropped }
    );
    assert_eq!(
        r2.rec.compiled(&r2.sm, r2.main, sub_in_line(dir_inv, 9, "PICK1(1,")),
        Compiled::Yes
    );
    assert_tiling(&r2);
    assert_closed_world_yes(&r2);
    assert_invariant_t(&r2);
    assert_converse_no("dir_inv.cpp", dir_inv, &[("h.h", hdr)], &[]);
}

// =========================================================================
// SECTION 3 DECISION PROGRAMS: C1 - C10
// =========================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn decision_programs_c1_c1b_c2_c3_c5_c6_c7_c8_c9_c10() {
    // C1: liveness of nested invocation in argument
    let c1 = "\
// c1.cpp
#define QUIET(e)
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#define MY_ASSERT(c) QUIET(c)
void h(int v, int w) {
  MY_ASSERT(MIN(v, w) > 0);
}
";
    let r1 = run_simple(c1);
    let min_arg = sub_in_line(c1, 6, "MIN(v, w) > 0");
    assert_eq!(
        r1.rec.compiled(&r1.sm, r1.main, min_arg.clone()),
        Compiled::No { at: min_arg.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r1.rec.compiled(&r1.sm, r1.main, sub_in_line(c1, 6, "  MY_ASSERT(")), Compiled::Yes);
    assert_eq!(r1.rec.compiled(&r1.sm, r1.main, sub_in_line(c1, 6, ");")), Compiled::Yes);
    let l3_body = sub_in_line(c1, 3, "((a) < (b) ? (a) : (b))");
    assert_eq!(
        r1.rec.compiled(&r1.sm, r1.main, l3_body.clone()),
        Compiled::No { at: l3_body.start, why: NotCompiled::Dropped }
    );
    // The four parameter uses in L3 answer Unknown { NoToken }.
    let l3 = line_range(c1, 3);
    let l3_str = &c1[l3.start as usize..l3.end as usize];
    let body_rel = l3_str.find("((").unwrap();
    for pat in ["(a)", "(b)"] {
        let mut search = body_rel;
        while let Some(p) = l3_str[search..].find(pat) {
            let param_off = l3.start + (search + p + 1) as u32;
            assert_eq!(
                r1.rec.compiled(&r1.sm, r1.main, param_off..param_off + 1),
                Compiled::Unknown { at: param_off, why: NotKnown::NoToken }
            );
            search += p + pat.len();
        }
    }
    let l4_c = sub_in_line(c1, 4, "QUIET(c)");
    assert_eq!(
        r1.rec.compiled(&r1.sm, r1.main, l4_c.start + 6..l4_c.start + 7),
        Compiled::Unknown { at: l4_c.start + 6, why: NotKnown::NoToken }
    );
    assert_tiling(&r1);
    assert_closed_world_yes(&r1);
    assert_converse_no("c1.cpp", c1, &[], &[]);

    // C1b: empty result in argument
    let c1b = "\
// c1b.cpp
#define QUIET(e)
#define MY_ASSERT(c) QUIET(c)
#define EMPTY
#define LOUD(e) (e)
void g(int v) {
  LOUD(EMPTY v);
  MY_ASSERT(EMPTY v);
}
";
    let r1b = run_simple(c1b);
    let l7_emp = sub_in_line(c1b, 7, "EMPTY ");
    let l8_emp = sub_in_line(c1b, 8, "EMPTY ");
    assert_eq!(
        r1b.rec.compiled(&r1b.sm, r1b.main, l7_emp.clone()),
        Compiled::Unknown { at: l7_emp.start, why: NotKnown::NoToken }
    );
    assert_eq!(r1b.rec.compiled(&r1b.sm, r1b.main, l7_emp.end..l7_emp.end + 1), Compiled::Yes);
    assert_eq!(
        r1b.rec.compiled(&r1b.sm, r1b.main, l8_emp.clone()),
        Compiled::Unknown { at: l8_emp.start, why: NotKnown::NoToken }
    );
    assert_eq!(
        r1b.rec.compiled(&r1b.sm, r1b.main, l8_emp.end..l8_emp.end + 1),
        Compiled::No { at: l8_emp.end, why: NotCompiled::Dropped }
    );
    assert_tiling(&r1b);
    assert_closed_world_yes(&r1b);

    // C2: short-circuited operand in `#if`
    let c2 = "\
// c2.cpp
#define LEVEL 3
#define ALWAYS
#if defined(ALWAYS) || LEVEL > 2
int x;
#endif
";
    let r2 = run_simple(c2);
    let l4_rest = sub_in_line(c2, 4, " defined(ALWAYS) || LEVEL > 2");
    assert_eq!(r2.rec.compiled(&r2.sm, r2.main, sub_in_line(c2, 4, "#if")), Compiled::Yes);
    assert_eq!(
        r2.rec.compiled(&r2.sm, r2.main, l4_rest.clone()),
        Compiled::Unknown { at: l4_rest.start, why: NotKnown::Operand }
    );
    let l2_3 = sub_in_line(c2, 2, "3");
    assert_eq!(
        r2.rec.compiled(&r2.sm, r2.main, l2_3.clone()),
        Compiled::Unknown { at: l2_3.start, why: NotKnown::Operand }
    );
    assert_tiling(&r2);
    assert_closed_world_yes(&r2);

    // C3: `-imacros im.h`
    let im_h = "// im.h\n#define LOUD(e) (e)\n#define Z 1\nLOUD(Z) int from_imacros;\n";
    let c3 = "// c3.cpp\nint y = LOUD(2);\n";
    let r3 = run_unit("c3.cpp", c3, &[("im.h", im_h)], &[], |opts| {
        opts.predefines = "# 1 \"<command line>\" 1\n#__include_macros \"im.h\"\n##\n".to_owned();
    });
    let im_id = r3.files["im.h"];
    assert_eq!(
        r3.rec.compiled(&r3.sm, im_id, 0..im_h.len() as u32),
        Compiled::Unknown { at: 0, why: NotKnown::Discarded }
    );
    assert_eq!(
        r3.rec.compiled(&r3.sm, im_id, line_range(im_h, 1)),
        Compiled::Unknown { at: 0, why: NotKnown::Discarded }
    );
    assert_eq!(r3.rec.compiled(&r3.sm, im_id, line_range(im_h, 2)), Compiled::Yes);
    let l3_1 = sub_in_line(im_h, 3, "1");
    assert_eq!(
        r3.rec.compiled(&r3.sm, im_id, l3_1.clone()),
        Compiled::Unknown { at: l3_1.start, why: NotKnown::Unrecorded }
    );
    assert_eq!(
        r3.rec.compiled(&r3.sm, im_id, line_range(im_h, 3).start..l3_1.start),
        Compiled::Yes
    );
    assert_eq!(
        r3.rec.compiled(&r3.sm, im_id, line_range(im_h, 4)),
        Compiled::Unknown { at: line_range(im_h, 4).start, why: NotKnown::Discarded }
    );
    assert_eq!(r3.rec.compiled(&r3.sm, r3.main, 0..c3.len() as u32), Compiled::Yes);
    assert_tiling(&r3);

    // C5: bytes of no token inside arguments (c1, c2, c3)
    let c5 = "\
// c5.cpp
#define QUIET(e)
#define APPLY(m, ...) m(__VA_ARGS__)
#define PICK(a, b, c) a + c
int k(int v, int w) {
  QUIET(v /* c1 */ + 1);
  QUIET(/* c2 */);
  return APPLY(PICK, v, /* c3 */, w);
}
";
    let r5 = run_simple(c5);
    let c1_arg = sub_in_line(c5, 6, "v /* c1 */ + 1");
    let c2_arg = sub_in_line(c5, 7, "/* c2 */");
    assert_eq!(
        r5.rec.compiled(&r5.sm, r5.main, c1_arg.clone()),
        Compiled::No { at: c1_arg.start, why: NotCompiled::Dropped }
    );
    assert_eq!(
        r5.rec.compiled(&r5.sm, r5.main, c2_arg.clone()),
        Compiled::No { at: c2_arg.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r5.rec.compiled(&r5.sm, r5.main, line_range(c5, 8)), Compiled::Yes);
    assert_eq!(r5.rec.compiled(&r5.sm, r5.main, line_range(c5, 3)), Compiled::Yes);
    assert_eq!(r5.rec.compiled(&r5.sm, r5.main, line_range(c5, 4)), Compiled::Yes);
    assert_tiling(&r5);
    assert_closed_world_yes(&r5);
    assert_converse_no("c5.cpp", c5, &[], &[]);

    // C6: tokens left over on directive lines
    let c6 = "\
// c6.cpp
#define A
#ifdef A B
int x;
#endif GUARD_H
";
    let r6 = run_simple(c6);
    let l3_rest = sub_in_line(c6, 3, " A B");
    let l5_rest = sub_in_line(c6, 5, " GUARD_H");
    assert_eq!(r6.rec.compiled(&r6.sm, r6.main, sub_in_line(c6, 3, "#ifdef")), Compiled::Yes);
    assert_eq!(
        r6.rec.compiled(&r6.sm, r6.main, l3_rest.clone()),
        Compiled::Unknown { at: l3_rest.start, why: NotKnown::Operand }
    );
    assert_eq!(r6.rec.compiled(&r6.sm, r6.main, sub_in_line(c6, 5, "#endif")), Compiled::Yes);
    assert_eq!(
        r6.rec.compiled(&r6.sm, r6.main, l5_rest.clone()),
        Compiled::No { at: l5_rest.start, why: NotCompiled::Ignored }
    );
    assert_eq!(r6.rec.compiled(&r6.sm, r6.main, l5_rest.end..line_range(c6, 5).end), Compiled::Yes);
    assert_tiling(&r6);
    assert_closed_world_yes(&r6);
    assert_converse_no("c6.cpp", c6, &[], &[]);

    // C7: `#pragma pack`
    let c7 = "\
// c7.cpp
#pragma pack(push, 1)
struct S { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(S) == 5, \"packed\");
";
    let r7 = run_simple(c7);
    let p1 = sub_in_line(c7, 2, " pack(push, 1)");
    let p2 = sub_in_line(c7, 4, " pack(pop)");
    assert_eq!(
        r7.rec.compiled(&r7.sm, r7.main, p1.clone()),
        Compiled::Unknown { at: p1.start, why: NotKnown::PassedOn }
    );
    assert_eq!(
        r7.rec.compiled(&r7.sm, r7.main, p2.clone()),
        Compiled::Unknown { at: p2.start, why: NotKnown::PassedOn }
    );
    assert_tiling(&r7);
    assert_closed_world_yes(&r7);

    // C8: VFWD / FWD parameter positions (never `No` on `__VA_ARGS__`).
    let c8 = "\
// c8.cpp
#define QUIET(e)
#define FWD(x) QUIET(x)
#define SECOND(a, b) b
#define VFWD(...) SECOND(__VA_ARGS__)
int m(int v) { FWD(v); return VFWD(v, 1); }
";
    let r8 = run_simple(c8);
    let fwd_x = sub_in_line(c8, 3, "QUIET(x)");
    assert_eq!(r8.rec.compiled(&r8.sm, r8.main, fwd_x.start..fwd_x.start + 6), Compiled::Yes);
    assert_eq!(
        r8.rec.compiled(&r8.sm, r8.main, fwd_x.start + 6..fwd_x.start + 7),
        Compiled::Unknown { at: fwd_x.start + 6, why: NotKnown::NoToken }
    );
    let vfwd_va = sub_in_line(c8, 5, "__VA_ARGS__");
    assert_eq!(
        r8.rec.compiled(&r8.sm, r8.main, vfwd_va.clone()),
        Compiled::Unknown { at: vfwd_va.start, why: NotKnown::NoToken }
    );
    let l6_v1 = sub_in_line(c8, 6, "FWD(v)");
    assert_eq!(
        r8.rec.compiled(&r8.sm, r8.main, l6_v1.start + 4..l6_v1.start + 5),
        Compiled::No { at: l6_v1.start + 4, why: NotCompiled::Dropped }
    );
    let l6_vfwd = sub_in_line(c8, 6, "VFWD(v, 1)");
    assert_eq!(
        r8.rec.compiled(&r8.sm, r8.main, l6_vfwd.start + 5..l6_vfwd.start + 6),
        Compiled::No { at: l6_vfwd.start + 5, why: NotCompiled::Dropped }
    );
    assert_eq!(r8.rec.compiled(&r8.sm, r8.main, l6_vfwd.start + 6..l6_vfwd.end), Compiled::Yes);
    assert_tiling(&r8);
    assert_closed_world_yes(&r8);
    assert_converse_no("c8.cpp", c8, &[], &[]);

    // Multi-token `MacroArg` entry in nested invocation liveness: `CALL(ID(v, 1))`
    let call_id = "\
#define SECOND(a, b) b
#define ID(...) __VA_ARGS__
#define CALL(x) SECOND(x)
int f(int v) { return CALL(ID(v, 1)); }
";
    let r_cid = run_simple(call_id);
    let id_call = sub_in_line(call_id, 4, "ID(");
    assert_eq!(r_cid.rec.compiled(&r_cid.sm, r_cid.main, id_call), Compiled::Yes);
    let id_v = sub_in_line(call_id, 4, "v, 1");
    assert_eq!(
        r_cid.rec.compiled(&r_cid.sm, r_cid.main, id_v.start..id_v.start + 1),
        Compiled::No { at: id_v.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r_cid.rec.compiled(&r_cid.sm, r_cid.main, id_v.start + 1..id_v.end), Compiled::Yes);
    assert_tiling(&r_cid);
    assert_closed_world_yes(&r_cid);
    assert_converse_no("t.cpp", call_id, &[], &[]);

    // C9: converse program
    let c9 = "\
// c9.cpp
#define QUIET(e)
#define STR(e) #e
#define DROP_STR(e) QUIET(STR(e))
int n(int v) {
  QUIET(v + 1);
  DROP_STR(v + 4);
  return __COUNTER__ + v;
}
#if 0
x
#endif
";
    let r9 = run_simple(c9);
    assert_tiling(&r9);
    assert_closed_world_yes(&r9);
    assert_converse_no("c9.cpp", c9, &[], &[]);

    // C10: `#embed` with unused `if_empty`
    let c10 = "// c10.cpp\nconst char d[] = {\n#embed \"data.bin\" if_empty(0)\n};\n";
    let r10 = run_unit("c10.cpp", c10, &[], &[("data.bin", b"abc")], |_| {});
    let emb_rest = sub_in_line(c10, 3, " \"data.bin\" if_empty(0)");
    assert_eq!(r10.rec.compiled(&r10.sm, r10.main, sub_in_line(c10, 3, "#embed")), Compiled::Yes);
    assert_eq!(
        r10.rec.compiled(&r10.sm, r10.main, emb_rest.clone()),
        Compiled::Unknown { at: emb_rest.start, why: NotKnown::Operand }
    );
    assert_eq!(
        r10.rec.compiled(&r10.sm, r10.files["data.bin"], 0..3),
        Compiled::No { at: 0, why: NotCompiled::NotEntered }
    );
    assert_tiling(&r10);
    assert_closed_world_yes(&r10);
}

// =========================================================================
// TABLE 2.9: A1 - A18 + HEAD VERIFICATION + MACRO-NAMED INVOCATIONS + STEP ORDER + LINE ENDINGS
// =========================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn table_2_9_attribution_a1_through_a18() {
    // A1, A2, A3 (with UTF-8 BOM), A4 (no trailing newline), A5, A6, A7, A8, A9, A10, A11, A12, A13-A17, A18
    let src = concat!(
        "\u{FEFF}/* licence */\n",
        "int /* c */ x;\n",
        "#if 1\n",
        " // note \n",
        "\n",
        "int b;\n",
        "#endif\n",
        "  #if 0\n",
        "int dead;\n",
        "  #endif\n",
        "# /* c */ if 1\n",
        "int live2;\n",
        "#elif UNSEEN // why\n",
        "dead3;\n",
        "#endif\n",
        "#define X 1\n",
        "#define F(x) a /* c */ b\n",
        "#define QUIET(e)\n",
        "#define LOUD(e) (e)\n",
        "#define EMPTY\n",
        "#define MIN(a, b) ((a) < (b) ? (a) : (b))\n",
        "#define MY_ASSERT(c) QUIET(c)\n",
        "#define OPT(x, ...) x __VA_OPT__(+ __VA_ARGS__)\n",
        "void f(int v, int w) {\n",
        "  MY_ASSERT(MIN /* c */ (v, w));\n",
        "  QUIET( /* c */ v /* c2 */ + 1);\n",
        "  LOUD(EMPTY v);\n",
        "  QUIET( /* c3 */ );\n",
        "  LOUD(QUIET( /* c4 */ v));\n",
        "  LOUD(QUIET( /* c5 */ ));\n",
        "  (void)OPT(1, /* c6 */ );\n",
        "  QUIET(v) ;\n",
        "  (void)F(0);\n",
        "} // end",
    );

    let r = run_simple(src);
    // A3: BOM + license comment -> Yes
    assert_eq!(r.rec.compiled(&r.sm, r.main, 0..16), Compiled::Yes);
    // A1: `int /* c */ x;` -> Yes
    assert_eq!(r.rec.compiled(&r.sm, r.main, sub(src, "int /* c */ x;\n")), Compiled::Yes);
    // A2 + A5 + A6 (leading spaces before `#if 0` after running text): Yes
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, sub(src, "#if 1\n // note \n\nint b;\n#endif\n  #if 0\n")),
        Compiled::Yes
    );
    // A6 (leading spaces before `#endif` closing a skipped group): No { Skipped }
    let ind_endif = sub(src, "  #endif");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, ind_endif.start..ind_endif.start + 2),
        Compiled::No { at: ind_endif.start, why: NotCompiled::Skipped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, ind_endif.start + 2..ind_endif.end), Compiled::Yes);
    // A7: `# /* c */ if 1` -> head is Yes
    assert_eq!(r.rec.compiled(&r.sm, r.main, sub(src, "# /* c */ if 1\n")), Compiled::Yes);
    // A8: `#elif UNSEEN // why` -> ` UNSEEN // why` is NotEvaluated, terminator is Yes (A9)
    let elif_rest = sub(src, " UNSEEN // why");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, elif_rest.clone()),
        Compiled::No { at: elif_rest.start, why: NotCompiled::NotEvaluated }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, elif_rest.end..elif_rest.end + 1), Compiled::Yes);
    // A11: `#define X 1` -> `#define X ` is Yes, `1` is NotExpanded
    let def_x = sub(src, "#define X 1");
    assert_eq!(r.rec.compiled(&r.sm, r.main, def_x.start..def_x.end - 1), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, def_x.end - 1..def_x.end),
        Compiled::No { at: def_x.end - 1, why: NotCompiled::NotExpanded }
    );
    // A12: `#define F(x) a /* c */ b` (F is used in `void f` -> `a` and `b` delivered -> Yes)
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, sub(src, "#define F(x) a /* c */ b\n")),
        Compiled::Yes
    );
    // A13: `MIN /* c */ (v, w)` -> all Dropped
    let min_c = sub(src, "MIN /* c */ (v, w)");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, min_c.clone()),
        Compiled::No { at: min_c.start, why: NotCompiled::Dropped }
    );
    // A14 & A15: `QUIET( /* c */ v /* c2 */ + 1)` -> ` /* c */ v /* c2 */ + 1` is Dropped
    let q_arg = sub(src, " /* c */ v /* c2 */ + 1");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, q_arg.clone()),
        Compiled::No { at: q_arg.start, why: NotCompiled::Dropped }
    );
    // A15: `LOUD(EMPTY v)` -> `EMPTY ` is Unknown { NoToken }, `v` is Yes
    let emp_sp = sub(src, "EMPTY ");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, emp_sp.clone()),
        Compiled::Unknown { at: emp_sp.start, why: NotKnown::NoToken }
    );
    // A16: `QUIET( /* c3 */ )` -> Dropped
    let c3_arg = sub(src, " /* c3 */ ");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, c3_arg.clone()),
        Compiled::No { at: c3_arg.start, why: NotCompiled::Dropped }
    );
    // Nested A14: `LOUD(QUIET( /* c4 */ v))` -> `(` is NoToken, ` /* c4 */ v` is Dropped!
    let c4_lp = sub(src, "( /* c4 */ v");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, c4_lp.start..c4_lp.start + 1),
        Compiled::Unknown { at: c4_lp.start, why: NotKnown::NoToken }
    );
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, c4_lp.start + 1..c4_lp.end),
        Compiled::No { at: c4_lp.start + 1, why: NotCompiled::Dropped }
    );
    // Nested A16: `LOUD(QUIET( /* c5 */ ))` -> `(` is NoToken, ` /* c5 */ ` is Dropped!
    let c5_lp = sub(src, "( /* c5 */ )");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, c5_lp.start..c5_lp.start + 1),
        Compiled::Unknown { at: c5_lp.start, why: NotKnown::NoToken }
    );
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, c5_lp.start + 1..c5_lp.end - 1),
        Compiled::No { at: c5_lp.start + 1, why: NotCompiled::Dropped }
    );
    // A16 with used variadic param (`__VA_OPT__` tests it): `OPT(1, /* c6 */ )` -> Unknown { NoToken }
    let c6_arg = sub(src, " /* c6 */ ");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, c6_arg.clone()),
        Compiled::Unknown { at: c6_arg.start, why: NotKnown::NoToken }
    );
    // A17: `QUIET(v) ;` -> `) ;` is Yes
    assert_eq!(r.rec.compiled(&r.sm, r.main, sub(src, ") ;")), Compiled::Yes);
    // A4: `} // end` (no trailing newline) -> Yes
    assert_eq!(r.rec.compiled(&r.sm, r.main, sub(src, "} // end")), Compiled::Yes);
    assert_tiling(&r);
    assert_closed_world_yes(&r);
}

#[test]
fn directive_head_verification_pins() {
    let src = "\
#  pragma omp x
%:pragma omp x
# /* c */ pragma mark x
# /* a *\\
/ pragma /* b */ omp
#pra\\
gma mark
int ok;
";
    let r = run_simple(src);
    // 1. `#  pragma omp x`: verified head `#  pragma` = Yes, ` omp x` = PassedOn
    let l1 = line_range(src, 1);
    let l1_rest = sub_in_line(src, 1, " omp x");
    assert_eq!(r.rec.compiled(&r.sm, r.main, l1.start..l1_rest.start), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l1_rest.clone()),
        Compiled::Unknown { at: l1_rest.start, why: NotKnown::PassedOn }
    );
    // 2. `%:pragma omp x`: digraph -> head is 1 byte `%` (Yes), `:pragma omp x` = PassedOn
    let l2 = line_range(src, 2);
    assert_eq!(r.rec.compiled(&r.sm, r.main, l2.start..l2.start + 1), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l2.start + 1..l2.end - 1),
        Compiled::Unknown { at: l2.start + 1, why: NotKnown::PassedOn }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, l2.end - 1..l2.end), Compiled::Yes);
    // 3. `# /* c */ pragma mark x`: comment before name + Discarded pragma -> head `#` Yes,
    //    ` /* c */ pragma mark x` = Unknown { Unrecorded } (NEVER No on directive name: K2!)
    let l3 = line_range(src, 3);
    assert_eq!(r.rec.compiled(&r.sm, r.main, l3.start..l3.start + 1), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l3.start + 1..l3.end - 1),
        Compiled::Unknown { at: l3.start + 1, why: NotKnown::Unrecorded }
    );
    // 4. `# /* a *\<newline>/ pragma /* b */ omp`: spliced comment -> head `#` Yes,
    //    everything after `#` through `omp` = Unknown { PassedOn } (never overshoots to Yes!).
    let l4 = line_range(src, 4);
    let l5 = line_range(src, 5);
    assert_eq!(r.rec.compiled(&r.sm, r.main, l4.start..l4.start + 1), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l4.start + 1..l5.end - 1),
        Compiled::Unknown { at: l4.start + 1, why: NotKnown::PassedOn }
    );
    // 5. `#pra\<newline>gma mark`: spliced directive name + Discarded pragma -> head `#` Yes,
    //    `pra\<newline>gma mark` = Unknown { Unrecorded } (never No on directive name!).
    let l6 = line_range(src, 6);
    let l7 = line_range(src, 7);
    assert_eq!(r.rec.compiled(&r.sm, r.main, l6.start..l6.start + 1), Compiled::Yes);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l6.start + 1..l7.end - 1),
        Compiled::Unknown { at: l6.start + 1, why: NotKnown::Unrecorded }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(src, 8)), Compiled::Yes);
    assert_tiling(&r);
    assert_closed_world_yes(&r);
}

#[test]
fn macro_named_invocations_and_builtins() {
    let src = "\
#define QUIET(e)
#define MY_ASSERT(c) QUIET(c)
#define CALL QUIET
#define OPEN QUIET(
#define HAS __has_cpp_attribute
int f(int v) {
  CALL(v + 1);
  OPEN v + 2);
  int a = HAS(maybe_unused);
  MY_ASSERT(HAS(maybe_unused));
  return a;
}
";
    let r = run_simple(src);
    // `CALL(v + 1)`: name from result, `(`..`)` in file -> `v + 1` is Dropped
    let c_arg = sub_in_line(src, 7, "v + 1");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, c_arg.clone()),
        Compiled::No { at: c_arg.start, why: NotCompiled::Dropped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, sub_in_line(src, 7, "CALL(")), Compiled::Yes);
    // `OPEN v + 2)`: BOTH name and `(` from result, args & `)` in file -> `v + 2` is Dropped (never Yes!)
    let o_arg = sub_in_line(src, 8, "v + 2");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, o_arg.clone()),
        Compiled::No { at: o_arg.start, why: NotCompiled::Dropped }
    );
    // `HAS(maybe_unused)` at top level -> Yes, anchored for invariant T
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(src, 9)), Compiled::Yes);
    // `MY_ASSERT(HAS(maybe_unused))`: builtin name from macro inside arg -> `maybe_unused` fails closed
    let mu = sub_in_line(src, 10, "maybe_unused");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, mu.clone()),
        Compiled::Unknown { at: mu.start, why: NotKnown::Unrecorded }
    );
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
    assert_converse_no("t.cpp", src, &[], &[]);
}

#[test]
fn step_order_directive_inside_invocation_args_and_line_endings() {
    // Directive & skipped group inside invocation arguments (step order is per byte!).
    let src = "\
#define F(a) a
#define QUIET(a)
int r1 = F(
#if 0
x
#endif
y);
void g() {
QUIET(
#if 0
z
#endif
w);
}
";
    let r = run_simple(src);
    // In `F(...)`: `#if 0` Yes, `x` Skipped, `#endif` Yes, `y` Yes
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(src, 4)), Compiled::Yes);
    let l5 = line_range(src, 5);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l5.clone()),
        Compiled::No { at: l5.start, why: NotCompiled::Skipped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(src, 6)), Compiled::Yes);
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(src, 7)), Compiled::Yes);
    // In `QUIET(...)`: `#if 0` Yes (step 2 beats step 3!), `z` Skipped (step 1 beats step 3!),
    // `#endif` Yes (step 2 beats step 3!), `w` Dropped (step 3)!
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(src, 10)), Compiled::Yes);
    let l11 = line_range(src, 11);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, l11.clone()),
        Compiled::No { at: l11.start, why: NotCompiled::Skipped }
    );
    assert_eq!(r.rec.compiled(&r.sm, r.main, line_range(src, 12)), Compiled::Yes);
    let w = sub_in_line(src, 13, "w");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, w.clone()),
        Compiled::No { at: w.start, why: NotCompiled::Dropped }
    );
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_converse_no("t.cpp", src, &[], &[]);

    // CRLF, lone CR, no final newline, and line splice right before EOF.
    let crlf = "#if 0\r\nint a;\r\n#endif\r\nint b;\r\n";
    let r_crlf = run_simple(crlf);
    assert_eq!(r_crlf.rec.compiled(&r_crlf.sm, r_crlf.main, 0..7), Compiled::Yes);
    assert_eq!(
        r_crlf.rec.compiled(&r_crlf.sm, r_crlf.main, 7..15),
        Compiled::No { at: 7, why: NotCompiled::Skipped }
    );
    assert_eq!(r_crlf.rec.compiled(&r_crlf.sm, r_crlf.main, 15..crlf.len() as u32), Compiled::Yes);
    assert_tiling(&r_crlf);

    let lone_cr = "#if 0\rint a;\r#endif\rint b;";
    let r_cr = run_simple(lone_cr);
    assert_eq!(r_cr.rec.compiled(&r_cr.sm, r_cr.main, 0..6), Compiled::Yes);
    assert_eq!(
        r_cr.rec.compiled(&r_cr.sm, r_cr.main, 6..13),
        Compiled::No { at: 6, why: NotCompiled::Skipped }
    );
    assert_eq!(r_cr.rec.compiled(&r_cr.sm, r_cr.main, 13..lone_cr.len() as u32), Compiled::Yes);
    assert_tiling(&r_cr);

    let splice_eof = "#define X 1\nint a = X;\\\n";
    let r_sp = run_simple(splice_eof);
    assert_eq!(r_sp.rec.compiled(&r_sp.sm, r_sp.main, 0..splice_eof.len() as u32), Compiled::Yes);
    assert_tiling(&r_sp);
}

#[test]
fn replacement_list_operators_hash_paste_gnu_comma_va_opt() {
    let src = "\
#define QUIET(e)
#define CAT_DROP(a, b) QUIET(a ## b)
#define CAT_EMPTY(a, b) a ## b
#define GNU(a, ...) f(a, ## __VA_ARGS__)
#define STR_DROP(x) QUIET(#x)
#define OPT_DROP(x, ...) QUIET(x __VA_OPT__(+ __VA_ARGS__))
void f(int);
void g(int v) {
  CAT_DROP(foo, bar);
  int CAT_EMPTY(z, ) = 1;
  GNU(v);
  STR_DROP(v);
  OPT_DROP(v);
  (void)z;
}
";
    let r = run_simple(src);
    // `##` in `CAT_DROP`: made token `foobar` is dropped -> `##` is No { Dropped }
    let hh_drop = sub_in_line(src, 2, "##");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, hh_drop.clone()),
        Compiled::No { at: hh_drop.start, why: NotCompiled::Dropped }
    );
    // `##` in `CAT_EMPTY(z, )`: joined nothing (empty right operand) -> Unknown { NoToken }
    let hh_empty = sub_in_line(src, 3, "##");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, hh_empty.clone()),
        Compiled::Unknown { at: hh_empty.start, why: NotKnown::NoToken }
    );
    // `, ## __VA_ARGS__` in `GNU(v)` (variadic omitted -> GNU comma elided): both `,` and `##` Dropped!
    let gnu_comma = sub_in_line(src, 4, ", ##");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, gnu_comma.start..gnu_comma.start + 1),
        Compiled::No { at: gnu_comma.start, why: NotCompiled::Dropped }
    );
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, gnu_comma.start + 2..gnu_comma.end),
        Compiled::No { at: gnu_comma.start + 2, why: NotCompiled::Dropped }
    );
    // `#` in `STR_DROP`: stringized token dropped -> `#` is No { Dropped }
    let hash_drop = sub_in_line(src, 5, "#x");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, hash_drop.start..hash_drop.start + 1),
        Compiled::No { at: hash_drop.start, why: NotCompiled::Dropped }
    );
    // `__VA_OPT__` in `OPT_DROP(v)` (`OPT_DROP` is live at TOP, tested it): `__VA_OPT__(` and `)` are Yes!
    assert_eq!(r.rec.compiled(&r.sm, r.main, sub_in_line(src, 6, "__VA_OPT__(")), Compiled::Yes);
    let opt_inner = sub_in_line(src, 6, "+ __VA_ARGS__");
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, opt_inner.clone()),
        Compiled::No { at: opt_inner.start, why: NotCompiled::Dropped }
    );
    assert_tiling(&r);
    assert_closed_world_yes(&r);
}

// =========================================================================
// SECTION 6 ITEMS 5, 7, 8, 9: ALL VARIANTS, SNAPSHOT ROUND-TRIP, RECORD STATES, FATES UNCHANGED
// =========================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn record_states_buffer_checks_and_every_variant() {
    // 1. `Structure` scope -> Unknown { Record } (even on empty range!)
    let r_struct = run_unit("s.cpp", "int x;\n", &[], &[], |opts| {
        opts.pp_record_scope = PpRecordScope::Structure;
    });
    assert_eq!(
        r_struct.rec.compiled(&r_struct.sm, r_struct.main, 0..0),
        Compiled::Unknown { at: 0, why: NotKnown::Record }
    );
    assert_eq!(
        r_struct.rec.compiled_in(&r_struct.sm, Instance::Main, 2..2),
        Compiled::Unknown { at: 2, why: NotKnown::Record }
    );

    // 2. Preprocessing error -> Unknown { Record }
    let r_err = run_simple("#error boom\nint x;\n");
    assert_eq!(
        r_err.rec.compiled(&r_err.sm, r_err.main, 0..0),
        Compiled::Unknown { at: 0, why: NotKnown::Record }
    );

    // 3. Stopped early -> Unknown { Record }
    let (sm_stop, f_stop, rec_stop) = {
        let sm = SourceManager::new();
        let f = sm.add_virtual("stop.cpp", "int x;\n".to_owned()).unwrap();
        let interner = Interner::new();
        let rec = {
            let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let mut opts = PpOptions::new(Std::Cxx26);
            opts.pp_record = true;
            opts.pp_record_scope = PpRecordScope::Full;
            let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
            pp.enter_main_file(f);
            let _ = pp.next();
            pp.note_stopped_early();
            *pp.take_record().unwrap()
        };
        (sm, f, rec)
    };
    assert_eq!(
        rec_stop.compiled(&sm_stop, f_stop, 0..4),
        Compiled::Unknown { at: 0, why: NotKnown::Record }
    );

    // 4. Client discarded delivered tokens -> Unknown { Record }
    let r_disc = run_simple("int x;\n");
    r_disc.rec.note_client_discarded();
    assert_eq!(
        r_disc.rec.compiled(&r_disc.sm, r_disc.main, 0..4),
        Compiled::Unknown { at: 0, why: NotKnown::Record }
    );

    // 5. Buffer checks -> Unknown { Buffer }
    let r_ok = run_simple("int x;\n");
    // Out-of-bounds range
    assert_eq!(
        r_ok.rec.compiled(&r_ok.sm, r_ok.main, 0..99),
        Compiled::Unknown { at: 0, why: NotKnown::Buffer }
    );
    #[allow(clippy::reversed_empty_ranges)]
    let bad_rev = 5..3;
    assert_eq!(
        r_ok.rec.compiled(&r_ok.sm, r_ok.main, bad_rev),
        Compiled::Unknown { at: 5, why: NotKnown::Buffer }
    );
    // Synthetic virtual buffers (`<built-in>`, `<scratch space>`)
    let builtin = r_ok.sm.add_virtual("<built-in>", "int b;\n".to_owned()).unwrap();
    let scratch = r_ok.sm.add_virtual("<scratch space>", "abc".to_owned()).unwrap();
    assert_eq!(
        r_ok.rec.compiled(&r_ok.sm, builtin, 0..1),
        Compiled::Unknown { at: 0, why: NotKnown::Buffer }
    );
    assert_eq!(
        r_ok.rec.compiled(&r_ok.sm, scratch, 0..1),
        Compiled::Unknown { at: 0, why: NotKnown::Buffer }
    );
    // Out-of-range `Instance::Inclusion`
    assert_eq!(
        r_ok.rec.compiled_in(&r_ok.sm, Instance::Inclusion(kiln_pp::IncIx::from_index(99)), 0..1),
        Compiled::Unknown { at: 0, why: NotKnown::Buffer }
    );
    // Non-Entered `Instance::Inclusion` (skipped once)
    let r_skip = run_unit(
        "t.cpp",
        "#include \"h.h\"\n#include \"h.h\"\n",
        &[("h.h", "#pragma once\nint h;\n")],
        &[],
        |_| {},
    );
    let skipped_inc =
        r_skip.rec.incs().iter().position(|i| i.outcome == IncOutcome::SkippedOnce).unwrap();
    assert_eq!(
        r_skip.rec.compiled_in(
            &r_skip.sm,
            Instance::Inclusion(kiln_pp::IncIx::from_index(skipped_inc)),
            0..1
        ),
        Compiled::Unknown { at: 0, why: NotKnown::Buffer }
    );

    // 6. Invalid UTF-8 file (`!load_report(file).is_clean()`) -> Unknown { Buffer }
    let tmp = std::env::temp_dir().join(format!("kiln_wp5535_bad_utf8_{}.cpp", std::process::id()));
    std::fs::write(&tmp, b"int x = 1; // \xff\xfe\n").unwrap();
    let sm = SourceManager::new();
    let bad_file = sm.load_file(&tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert!(!sm.load_report(bad_file).is_clean());
    let interner = Interner::new();
    let rec = {
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.enter_main_file(bad_file);
        while pp.next().kind != TokKind::Eof {}
        *pp.take_record().unwrap()
    };
    assert_eq!(
        rec.compiled(&sm, bad_file, 0..1),
        Compiled::Unknown { at: 0, why: NotKnown::Buffer }
    );
}

#[test]
fn snapshot_encode_decode_preserves_answers_and_prefix_instances() {
    let hdr = "#define P 1\nint from_prefix;\n";
    let main_src = "#define UNUSED 2\n#if 0\nint dead;\n#endif\nint y = P;\n";
    let sm = SourceManager::new();
    let p_file = sm.add_virtual("prefix.h", hdr.to_owned()).unwrap();
    let m_file = sm.add_virtual("main.cpp", main_src.to_owned()).unwrap();
    let interner = Interner::new();

    // 1. Build a prefix record (like a PCH) and encode it.
    let bytes = {
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.enter_main_file(p_file);
        while pp.next().kind != TokKind::Eof {}
        let mut w = Writer::new();
        w.put(pp.record().unwrap());
        w.into_bytes()
    };

    // 2. Restore into a fresh preprocessor and compile `main.cpp` via `enter_next_main_file`.
    let rec = {
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        let mut r = Reader::new(&bytes);
        assert_eq!(pp.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        pp.enter_next_main_file(m_file).unwrap();
        while pp.next().kind != TokKind::Eof {}
        *pp.take_record().unwrap()
    };

    // Prefix file answers `Unknown { Prefix }` (NEVER `NotEntered` and NEVER `Yes`!).
    assert_eq!(
        rec.compiled(&sm, p_file, 0..hdr.len() as u32),
        Compiled::Unknown { at: 0, why: NotKnown::Prefix }
    );
    // Main file answers normally!
    let unused_2 = sub_in_line(main_src, 1, "2");
    let dead_l = line_range(main_src, 3);
    assert_eq!(
        rec.compiled(&sm, m_file, unused_2.clone()),
        Compiled::No { at: unused_2.start, why: NotCompiled::NotExpanded }
    );
    assert_eq!(
        rec.compiled(&sm, m_file, dead_l.clone()),
        Compiled::No { at: dead_l.start, why: NotCompiled::Skipped }
    );
    assert_eq!(rec.compiled(&sm, m_file, line_range(main_src, 5)), Compiled::Yes);

    // 3. Round-trip encode / decode of the full record gives identical compiled answers.
    let mut w2 = Writer::new();
    w2.put(&rec);
    let b2 = w2.into_bytes();
    let decoded: PpRecord = Reader::new(&b2).get().unwrap();
    assert_eq!(decoded.dump_compiled(&sm), rec.dump_compiled(&sm));
}

#[test]
fn fates_only_caller_does_not_build_compiled_index_and_zero_growth_on_queries() {
    let src = "\
#define QUIET(e)
#define LOUD(e) (e)
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#define MY_ASSERT(c) QUIET(c)
void h(int v, int w) {
  MY_ASSERT(MIN(v, w) > 0);
  LOUD(v + w);
}
";
    let r = run_simple(src);
    // Calling `fates` builds `FateIndex` only, NOT `CompiledIndex`.
    let call_off = src.find("MIN(v").unwrap() as u32;
    let _fates: Vec<_> = r.rec.fates(&r.sm, r.sm.loc(r.main, call_off)).collect();
    let bytes_after_fates = r.rec.bytes();
    // First `compiled` call builds `CompiledIndex` (counted in `bytes()`).
    let _ = r.rec.compiled(&r.sm, r.main, 0..src.len() as u32);
    let bytes_after_first_compiled = r.rec.bytes();
    assert!(
        bytes_after_first_compiled > bytes_after_fates,
        "CompiledIndex must be built lazily on first compiled call, not during fates ({bytes_after_fates} vs {bytes_after_first_compiled})"
    );
    // Subsequent queries do not grow the index.
    for b in 0..src.len() as u32 {
        let _ = r.rec.compiled(&r.sm, r.main, b..b + 1);
        let _ = r.rec.compiled_in(&r.sm, Instance::Main, b..b + 1);
    }
    assert_eq!(r.rec.bytes(), bytes_after_first_compiled);
}

#[test]
fn all_not_compiled_and_not_known_variants_pinned() {
    // Exhaustive match proves both enums are closed with exact variant names from 2.2.
    let not_compiled_variants = [
        NotCompiled::NotEntered,
        NotCompiled::Skipped,
        NotCompiled::NotEvaluated,
        NotCompiled::NotExpanded,
        NotCompiled::Dropped,
        NotCompiled::Ignored,
    ];
    for nc in not_compiled_variants {
        let s = match nc {
            NotCompiled::NotEntered => "NotEntered",
            NotCompiled::Skipped => "Skipped",
            NotCompiled::NotEvaluated => "NotEvaluated",
            NotCompiled::NotExpanded => "NotExpanded",
            NotCompiled::Dropped => "Dropped",
            NotCompiled::Ignored => "Ignored",
        };
        assert_eq!(nc.as_str(), s);
    }
    let not_known_variants = [
        NotKnown::Record,
        NotKnown::Buffer,
        NotKnown::Prefix,
        NotKnown::Discarded,
        NotKnown::Unrecorded,
        NotKnown::PassedOn,
        NotKnown::Operand,
        NotKnown::ClientSkipped,
        NotKnown::NoToken,
    ];
    for nk in not_known_variants {
        let s = match nk {
            NotKnown::Record => "Record",
            NotKnown::Buffer => "Buffer",
            NotKnown::Prefix => "Prefix",
            NotKnown::Discarded => "Discarded",
            NotKnown::Unrecorded => "Unrecorded",
            NotKnown::PassedOn => "PassedOn",
            NotKnown::Operand => "Operand",
            NotKnown::ClientSkipped => "ClientSkipped",
            NotKnown::NoToken => "NoToken",
        };
        assert_eq!(nk.as_str(), s);
    }
    // Also verify MemoryResolver compiles & works with basic include.
    let sm = SourceManager::new();
    let main = sm.add_virtual("m.cpp", "#include \"a.h\"\n".to_owned()).unwrap();
    let mem = MemoryResolver::new().with_header("a.h", "int a;\n");
    let interner = Interner::new();
    let rec = {
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.set_include_resolver(Box::new(mem));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        *pp.take_record().unwrap()
    };
    let ah = rec.incs()[0].file.unwrap();
    assert_eq!(rec.compiled(&sm, ah, 0..7), Compiled::Yes);
}

/// Section 6 items 1, 2, 3, 4, 9 on a larger multi-header corpus unit
/// combining conditionals, re-inclusions, paste, stringize, `__VA_OPT__`,
/// `_Pragma`, `#pragma`, `#embed`, builtins, and forwarded arguments.
#[test]
fn corpus_unit_closed_world_invariant_t_tiling_and_converse() {
    let common_h = "\
#pragma once
#define ID(x) x
#define PAIR(a, b) a##b
#define STR(x) #x
#define QUIET(...)
#define SECOND(a, b) b
#define VFWD(...) SECOND(__VA_ARGS__)
#define OPT(x, ...) x __VA_OPT__(+ __VA_ARGS__)
#define WRAP_PRAGMA(s) _Pragma(s)
#define UNUSED_DEF 12345
#pragma mark section_start
#pragma push_macro(\"ID\")
#pragma pop_macro(\"ID\")
";
    let twice_h = "\
#ifdef PICK_A
int picked_a = 1;
#endif
#ifdef PICK_B
int picked_b = 2;
#endif
#ifdef PICK_C
int picked_c = 3;
#endif
";
    let main_src = "\
#include \"common.h\"
#include \"common.h\"
#define PICK_A
#include \"twice.h\"
#undef PICK_A
#define PICK_B
#include \"twice.h\"
#if ID(1) && !QUIET(ignored_in_if) 1
int PAIR(var_, 1) = OPT(10, 20) + VFWD(drop_me, 30);
#elif UNEVALUATED_BRANCH
int dead_branch = 0;
#else
int dead_else = 0;
#endif trailing_ignored
const char *s = STR(hello_world);
const char emb[] = {
#embed \"res.bin\" if_empty(0)
};
WRAP_PRAGMA(\"mark ignored_op\")
WRAP_PRAGMA(\"pack(push, 1)\")
WRAP_PRAGMA(\"pack(pop)\")
int main_end = __LINE__ + __has_cpp_attribute(maybe_unused);
";
    let r = run_unit(
        "corpus.cpp",
        main_src,
        &[("common.h", common_h), ("twice.h", twice_h)],
        &[("res.bin", b"xy")],
        |_| {},
    );
    assert_tiling(&r);
    assert_closed_world_yes(&r);
    assert_invariant_t(&r);
    assert_converse_no(
        "corpus.cpp",
        main_src,
        &[("common.h", common_h), ("twice.h", twice_h)],
        &[("res.bin", b"xy")],
    );
    // Verify `check_fates` is 100% clean (0 mismatches, 0 forward_dangling, 0 forward_cycles).
    let fc = r.rec.check_fates(&r.sm, &r.received);
    assert!(fc.mismatches.is_empty(), "fates mismatches: {:?}", fc.mismatches);
    assert!(fc.carried.mismatches.is_empty(), "carried mismatches: {:?}", fc.carried.mismatches);
    assert_eq!(fc.carried.forward_dangling, 0);
    assert_eq!(fc.carried.forward_cycles, 0);
}

/// WP-5535 + WP-5533 r2 pins:
/// - `NotKnown::ClientSkipped` for bounded `client_skipped()` ranges (direct
///   file bytes and macro-body tokens whose only delivery site lies inside a
///   `client_skipped` range), while bytes outside the range stay `Yes` and
///   macros also used outside still answer `Yes`;
/// - `has_text_module_directive()` -> whole-unit `Unknown { Record }`;
/// - `PragmaDisposition::None` (ineffective / malformed builtin pragmas, incl.
///   `#pragma once` in a main file and unmatched `#pragma GCC diagnostic pop`)
///   -> head `Yes`, rest `Unknown { Operand }`.
#[test]
fn client_skipped_text_module_dir_and_ineffective_pragma_none() {
    // 1. Bounded `client_skipped` ranges: direct file bytes, macro body used
    // only inside skipped range, and dual-use macro.
    let src = "\
#define ONLY_SKIP 11
#define DUAL_USE 22
int a = ONLY_SKIP;
int b = DUAL_USE;
int c = DUAL_USE;
";
    let mut r = run_unit("cs.cpp", src, &[], &[], |_| {});
    let base = r.sm.loc(r.main, 0);
    // Mark `ONLY_SKIP` on line 3 and first `DUAL_USE` on line 4 as client-skipped.
    let s1_lo = src.find("int a = ONLY_SKIP").unwrap() as u32 + 8;
    let s1_hi = s1_lo + "ONLY_SKIP".len() as u32;
    let s2_lo = src.find("int b = DUAL_USE").unwrap() as u32 + 8;
    let s2_hi = s2_lo + "DUAL_USE".len() as u32;
    r.rec.note_client_skipped(base.with_offset(s1_lo), base.with_offset(s1_hi));
    r.rec.note_client_skipped(base.with_offset(s2_lo), base.with_offset(s2_hi));

    assert_tiling(&r);
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, s1_lo..s1_hi),
        Compiled::Unknown { at: s1_lo, why: NotKnown::ClientSkipped }
    );
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, s2_lo..s2_hi),
        Compiled::Unknown { at: s2_lo, why: NotKnown::ClientSkipped }
    );
    // `11` on `#define ONLY_SKIP 11` has its only delivered site inside `client_skipped`
    // -> must NOT answer `Yes`!
    let only_body = src.find("11").unwrap() as u32;
    assert_eq!(
        r.rec.compiled(&r.sm, r.main, only_body..only_body + 2),
        Compiled::Unknown { at: only_body, why: NotKnown::ClientSkipped }
    );
    // `22` on `#define DUAL_USE 22` is also delivered on line 5 (not skipped) -> `Yes`!
    let dual_body = src.find("22").unwrap() as u32;
    assert_eq!(r.rec.compiled(&r.sm, r.main, dual_body..dual_body + 2), Compiled::Yes);
    // Line 5 (`int c = DUAL_USE;`) is completely outside `client_skipped` -> `Yes`.
    let line5 = src.find("int c = DUAL_USE;").unwrap() as u32;
    assert_eq!(r.rec.compiled(&r.sm, r.main, line5..src.len() as u32), Compiled::Yes);

    // 2. `has_text_module_directive()` -> whole-unit `Unknown { Record }`.
    let r_mod = run_unit("tm.cpp", "int x = 1;\n", &[], &[], |_| {});
    assert_eq!(r_mod.rec.compiled(&r_mod.sm, r_mod.main, 0..10), Compiled::Yes);
    r_mod.rec.note_text_module_directive();
    assert_eq!(
        r_mod.rec.compiled(&r_mod.sm, r_mod.main, 0..10),
        Compiled::Unknown { at: 0, why: NotKnown::Record }
    );
    assert_eq!(
        r_mod.rec.compiled(&r_mod.sm, r_mod.main, 3..3),
        Compiled::Unknown { at: 3, why: NotKnown::Record }
    );

    // 3. `PragmaDisposition::None` -> head `Yes`, rest `Unknown { Operand }`.
    let p_src = "\
#pragma once
#pragma GCC diagnostic pop
#pragma GCC diagnostic ignored \"-Wnonexistent-kiln-flag\"
int ok = 1;
";
    let rp = run_unit("pnone.cpp", p_src, &[], &[], |_| {});
    assert_tiling(&rp);
    for (line_prefix, rest_tok) in [
        ("#pragma once", "once"),
        ("#pragma GCC diagnostic pop", "GCC"),
        ("#pragma GCC diagnostic ignored", "GCC"),
    ] {
        let l_start = p_src.find(line_prefix).unwrap() as u32;
        let head_end = l_start + "#pragma".len() as u32;
        let r_off = l_start + line_prefix.find(rest_tok).unwrap() as u32;
        assert_eq!(rp.rec.compiled(&rp.sm, rp.main, l_start..head_end), Compiled::Yes);
        assert_eq!(
            rp.rec.compiled(&rp.sm, rp.main, r_off..r_off + rest_tok.len() as u32),
            Compiled::Unknown { at: r_off, why: NotKnown::Operand },
            "line `{line_prefix}` rest must be Unknown Operand"
        );
    }
    let ok_off = p_src.find("int ok = 1;").unwrap() as u32;
    assert_eq!(rp.rec.compiled(&rp.sm, rp.main, ok_off..p_src.len() as u32), Compiled::Yes);
}
