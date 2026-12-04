#!/usr/bin/env python3
"""Probe clang's subject (appertainment) diagnostics for every attribute
kiln accepts and drops (class C of crates/kiln_sema/src/attr_triage.rs).

Each class-C attribute is written, in each spelling it has, with a
well-formed argument list on each kind of entity an attribute can be
written on (a namespace, a function, a member function, a variable, a
static data member, a field, a parameter, a class, a union, an enum, an
enumerator, a typedef, an alias, a label, a statement, a type, a member
function template, and the variables, fields, parameters and typedefs of
function pointer, function reference or pointer to member function
type), one per line, and clang's
diagnostics are mapped back to (attribute, spelling, position). Run under clang 19 and 22, for aarch64 and x86-64.

Writes two files in the repository (the one this script lives in, or
KILN_WS; KILN_OUT_WS redirects the output):
  crates/kiln_sema/src/attr_subject_table.rs  the subject table sema checks
  docs/status/attr-subjects.tsv               clang diagnostics on a
      position that are not subject diagnostics (not modelled), one line
      per (attribute, spelling, position) with the configs it holds for,
      as `severity|group|text` joined by ` ;; `, the attribute's own
      name replaced by `{A}`.

  tests/conformance/dcl.attr.subjects/      `verify` tests: per attribute,
      one accepted subject per spelling, every accepted function-typed or
      member-template subject, and one line per distinct diagnostic (with
      --full, every modelled (attribute, spelling, position))

Usage: scripts/gen-attr-subjects.py [--full]   (clang++-19 and clang++-22 on PATH)
       CLANGXX=... CLANGXX22=... JOBS=4 scripts/gen-attr-subjects.py
"""
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

WS = os.environ.get("KILN_WS") or os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TRIAGE = os.path.join(WS, "crates/kiln_sema/src/attr_triage.rs")
ARGS = os.path.join(WS, "docs/status/attr-args.tsv")
OUT_RS = os.path.join(os.environ.get("KILN_OUT_WS", WS), "crates/kiln_sema/src/attr_subject_table.rs")
OUT_TSV = os.path.join(os.environ.get("KILN_OUT_WS", WS), "docs/status/attr-subjects.tsv")
OUT_TESTS = os.path.join(os.environ.get("KILN_OUT_WS", WS), "tests/conformance/dcl.attr.subjects")
CLANGS = [(19, os.environ.get("CLANGXX", "clang++-19")),
          (22, os.environ.get("CLANGXX22", "clang++-22"))]
TARGETS = [("aarch64-unknown-linux-gnu", "a64"), ("x86_64-unknown-linux-gnu", "x86")]
JOBS = int(os.environ.get("JOBS", "4"))
# `--full`: the tests hold every (attribute, spelling, position) whose
# diagnostic kiln models, not one line per distinct diagnostic.
FULL = "--full" in sys.argv[1:]

G, GS, CL, STD, GSL, MS = 1, 2, 4, 8, 16, 32
SP_NAME = {G: "__attribute__", GS: "gnu::", CL: "clang::", GSL: "gsl::"}

# Positions: (id, GNU form, C++11 form), or (id, [(GNU form, C++11
# form), ...]). `A` is the attribute, `@` the line's unique suffix.
FN = "(const char *, int, int, ...)"
POSITIONS = [
    ("ns", "namespace n@ A {}", "namespace [[A]] n@ {}"),
    ("fn", "A void f@(const char *, int, int, ...);",
     "[[A]] void f@(const char *, int, int, ...);"),
    ("method", "struct m@ { A void f(const char *, int, int, ...); };",
     "struct m@ { [[A]] void f(const char *, int, int, ...); };"),
    ("var", "A int v@;", "[[A]] int v@;"),
    ("static", "struct sm@ { A static int s; };", "struct sm@ { [[A]] static int s; };"),
    ("field", "struct fl@ { A int m; };", "struct fl@ { [[A]] int m; };"),
    ("param", "void p@(int a A);", "void p@([[A]] int a);"),
    ("class", "struct A s@ {};", "struct [[A]] s@ {};"),
    ("union", "union A u@ { int a; };", "union [[A]] u@ { int a; };"),
    ("enum", "enum A e@ { e@a };", "enum [[A]] e@ { e@a };"),
    ("enumerator", "enum ee@ { ee@a A };", "enum ee@ { ee@a [[A]] };"),
    ("typedef", "typedef int t@ A;", "[[A]] typedef int t@;"),
    ("alias", "using al@ A = int;", "using al@ [[A]] = int;"),
    ("label", "void lb@() { l: A; goto l; }", "void lb@() { [[A]] l:; goto l; }"),
    ("stmt", None, "void st@() { [[A]] for (;;) {} }"),
    ("fntmpl", "template <class T> A void ft@(T);", "template <class T> [[A]] void ft@(T);"),
    ("classtmpl", "template <class T> struct A ct@ {};",
     "template <class T> struct [[A]] ct@ {};"),
    ("vartmpl", "template <class T> A T vt@ = T();", "template <class T> [[A]] T vt@ = T();"),
    ("bitfield", "struct bf@ { int m : 3 A; };", "struct bf@ { [[A]] int m : 3; };"),
    ("local", "void lv@() { A int x; (void)x; }", "void lv@() { [[A]] int x; (void)x; }"),
    ("type", "int A *ty@;", "int [[A]] *ty@;"),
    ("methodtmpl", "struct mt@ { template <class T> A void f(T); };",
     "struct mt@ { template <class T> [[A]] void f(T); };"),
    # clang's `getFunctionType` looks through a declaration's function
    # pointer or reference type (or a typedef's), so a subject such as
    # "non-K&R-style functions" depends on the type: these positions are
    # the function-typed declarations. A position with several shapes
    # (a list) is modelled only where every shape gives the same cell.
    ("fnvar", [(f"void (*fv@){FN} A;", f"[[A]] void (*fv@){FN};"),
               (f"extern void (&fr@){FN} A;", f"[[A]] extern void (&fr@){FN};")]),
    ("fnstatic", f"struct fs@ {{ A static void (*s){FN}; }};",
     f"struct fs@ {{ [[A]] static void (*s){FN}; }};"),
    ("fnlocal", f"void fl@() {{ void (*x){FN} A = 0; (void)x; }}",
     f"void fl@() {{ [[A]] void (*x){FN} = 0; (void)x; }}"),
    ("fnfield", [(f"struct ff@ {{ void (*m){FN} A; }};", f"struct ff@ {{ [[A]] void (*m){FN}; }};"),
                 (f"struct fg@ {{ void (&m){FN} A; }};", f"struct fg@ {{ [[A]] void (&m){FN}; }};")]),
    ("fnparam", [(f"void fp@(void (*a){FN} A);", f"void fp@([[A]] void (*a){FN});"),
                 (f"void fq@(void (&a){FN} A);", f"void fq@([[A]] void (&a){FN});")]),
    ("fntypedef", [(f"typedef void ft@{FN} A;", f"[[A]] typedef void ft@{FN};"),
                   (f"typedef void (*fu@){FN} A;", f"[[A]] typedef void (*fu@){FN};")]),
    ("fnalias", [(f"using fa@ A = void{FN};", f"using fa@ [[A]] = void{FN};"),
                 (f"using fb@ A = void (*){FN};", f"using fb@ [[A]] = void (*){FN};")]),
    # Pointers to member function: clang 22 looks through them as well,
    # clang 19 does not.
    ("mfpvar", f"struct pv@ {{}}; void (pv@::*pvm@){FN} A;",
     f"struct pv@ {{}}; [[A]] void (pv@::*pvm@){FN};"),
    ("mfpstatic", f"struct ps@ {{ A static void (ps@::*s){FN}; }};",
     f"struct ps@ {{ [[A]] static void (ps@::*s){FN}; }};"),
    ("mfplocal", f"void pl@() {{ struct L {{}}; void (L::*x){FN} A = nullptr; (void)x; }}",
     f"void pl@() {{ struct L {{}}; [[A]] void (L::*x){FN} = nullptr; (void)x; }}"),
    ("mfpfield", f"struct pf@ {{ void (pf@::*m){FN} A; }};",
     f"struct pf@ {{ [[A]] void (pf@::*m){FN}; }};"),
    ("mfpparam", f"struct pq@ {{}}; void pp@(void (pq@::*a){FN} A);",
     f"struct pq@ {{}}; void pp@([[A]] void (pq@::*a){FN});"),
    ("mfptypedef", f"struct pt@ {{}}; typedef void (pt@::*ptt@){FN} A;",
     f"struct pt@ {{}}; [[A]] typedef void (pt@::*ptt@){FN};"),
    ("mfpalias", f"struct pa@ {{}}; using paa@ A = void (pa@::*){FN};",
     f"struct pa@ {{}}; using paa@ [[A]] = void (pa@::*){FN};"),
]
# Each position as a list of (GNU form, C++11 form) shapes.
SHAPES = [(p[0], p[1] if isinstance(p[1], list) else [(p[1], p[2])]) for p in POSITIONS]

# Preamble: a capability for the thread-safety attributes' arguments.
PRE = ('struct __attribute__((capability("mutex"))) KMu { void lock(); };\n'
       "extern KMu kmu;\n")

# Well-formed arguments where the argument table's shape is not enough.
OVERRIDE = {
    "argument_with_type_tag": "(mpi, 1, 2)",
    "pointer_with_type_tag": "(mpi, 1, 2)",
    "type_tag_for_datatype": "(mpi, int)",
    "availability": "(macos, introduced=10.1)",
    "external_source_symbol": '(language="Swift")',
    "callable_when": '("unconsumed")',
    "consumable": "(unconsumed)",
    "param_typestate": "(unconsumed)",
    "return_typestate": "(unconsumed)",
    "set_typestate": "(unconsumed)",
    "test_typestate": "(consumed)",
    "ownership_holds": "(kmod, 1)",
    "ownership_takes": "(kmod, 1)",
    "ownership_returns": "(kmod)",
    "objc_ownership": "(strong)",
    "objc_gc": "(weak)",
    "objc_method_family": "(none)",
    "objc_bridge": "(id)",
    "objc_bridge_mutable": "(id)",
    "objc_bridge_related": "(kc, kf, ki)",
    "objc_runtime_name": '("x")',
    "swift_name": '("x")',
    "swift_async_name": '("x()")',
    "swift_attr": '("x")',
    "swift_bridge": '("x")',
    "swift_newtype": "(struct)",
    "swift_wrapper": "(struct)",
    "swift_error": "(none)",
    "swift_async": "(none)",
    "swift_async_error": "(none)",
    "ns_error_domain": "(kdom)",
    "enforce_tcb": '("x")',
    "enforce_tcb_leaf": '("x")',
    "diagnose_as_builtin": "(__builtin_memcpy, 1, 2, 3)",
    "vec_type_hint": "(int)",
    "preferred_type": "(int)",
    "reqd_work_group_size": "(1, 1, 1)",
    "work_group_size_hint": "(1, 1, 1)",
    "acquire_handle": '("x")',
    "release_handle": '("x")',
    "use_handle": '("x")',
    "format_arg": "(1)",
    "lifetime_capture_by": "(this)",
    "cluster_dims": "(1)",
    "suppress": '("x")',
    "capability": '("mutex")',
    "shared_capability": '("mutex")',
    "blocks": "(byref)",
    "format_matches": '(printf, 1, "%d")',
    "exclusive_trylock_function": "(1, kmu)",
    "shared_trylock_function": "(1, kmu)",
    "try_acquire_capability": "(1, kmu)",
    "try_acquire_shared_capability": "(1, kmu)",
    "ptrauth_vtable_pointer": "(default_key, default_address_discrimination, "
                              "default_extra_discrimination)",
}
# The probe line of each (name, spelling, position), `@` not yet replaced.
LINES = {}
TSA_EXPR = {"acquired_after", "acquired_before", "guarded_by", "pt_guarded_by", "lock_returned"}


def class_c_rows():
    """[(name, [spelling mask per config])] of the class-C rows; configs
    in kiln_sema::attr_triage::Row order (aarch64 at 19, at 22, x86-64
    at 19, at 22)."""
    text = open(TRIAGE).read()
    bits = {"G": G, "GS": GS, "CL": CL, "STD": STD, "GSL": GSL, "MS": MS}

    def mask(s):
        s = s.strip()
        if s == "0":
            return 0
        return sum(bits[t.strip()] for t in s.split("|"))

    rows = []
    for m in re.finditer(r'\b(r|r22|rt)\("([^"]+)",\s*(\[[^\]]*\]|[^,]+),\s*C,', text):
        f, name, sp = m.groups()
        if f == "rt":
            per = [mask(x) for x in sp.strip("[]").split(",")]
        elif f == "r22":
            v = mask(sp)
            per = [0, v, 0, v]
        else:
            per = [mask(sp)] * 4
        rows.append((name, per))
    return rows


def arg_shapes():
    """{name: (min, parse, string positions)} from the argument table."""
    out = {}
    for line in open(ARGS):
        if line.startswith("#"):
            continue
        f = line.rstrip("\n").split("\t")
        name, lo, parse, strs = f[0], int(f[2]), f[4].split(",")[0], f[5]
        sp = set() if strs == "-" else {int(s.rstrip("+")) for s in strs.split(",")}
        out.setdefault(name, (lo, parse, sp))
    return out


def args_of(name, shapes):
    if name in OVERRIDE:
        return OVERRIDE[name]
    lo, parse, strs = shapes.get(name, (0, "expr", set()))
    if lo == 0:
        return ""
    if name in TSA_EXPR or parse == "expr" and name.endswith(("lock_function", "locks_required",
                                                             "capability", "excluded")):
        return "(" + ", ".join(["kmu"] * lo) + ")"
    out = []
    for i in range(lo):
        if i in strs or (strs and i >= max(strs)):
            out.append('"x"')
        elif parse == "ident":
            out.append("kid")
        else:
            out.append("1")
    return "(" + ", ".join(out) + ")"


def spell(bit, name, args):
    if bit == G:
        return f"__attribute__(({name}{args}))"
    return f"{SP_NAME[bit]}{name}{args}"


DIAG = re.compile(r"^[^:]*:(\d+):(\d+): (error|warning|note): (.*?)(?: \[([^\]]+)\])?$")


def run_clang(cxx, target, src):
    with tempfile.NamedTemporaryFile("w", suffix=".cpp", delete=False,
                                     dir=os.environ.get("TMPDIR")) as f:
        f.write(src)
        path = f.name
    try:
        p = subprocess.run(
            [cxx, "-fsyntax-only", "-std=c++26", f"--target={target}", "-ferror-limit=0",
             "-fno-caret-diagnostics", "-fno-crash-diagnostics", path],
            capture_output=True, text=True)
    finally:
        os.unlink(path)
    if p.returncode not in (0, 1) or "PLEASE submit a bug report" in p.stderr:
        return None
    diags = {}
    for line in p.stderr.splitlines():
        m = DIAG.match(line)
        if m:
            ln, _col, sev, text, grp = m.groups()
            grp = (grp or "").split(",")[0]
            diags.setdefault(int(ln), []).append((sev, grp, text))
    return diags


def run_lines(cxx, target, lines):
    pre_n = PRE.count("\n")
    src = PRE + "\n".join(l for _, l in lines) + "\n"
    d = run_clang(cxx, target, src)
    if d is None:
        if len(lines) == 1:
            return {lines[0][0]: [("crash", "", "")]}
        mid = len(lines) // 2
        r = run_lines(cxx, target, lines[:mid])
        r.update(run_lines(cxx, target, lines[mid:]))
        return r
    return {key: d.get(i + 1 + pre_n, []) for i, (key, _) in enumerate(lines)}


def probe(cfg, rows, shapes):
    (ver, cxx), (target, tname), ci = cfg
    by_bit = {}
    for ni, (name, per) in enumerate(rows):
        for bit in (G, GS, CL, GSL):
            if not per[ci] & bit:
                continue
            attr = spell(bit, name, args_of(name, shapes))
            for pi, (pid, forms) in enumerate(SHAPES):
                for si, (gform, cform) in enumerate(forms):
                    tmpl = gform if bit == G else cform
                    if tmpl is None:
                        continue
                    src = re.sub(r"(?<![A-Za-z0-9_])A(?![A-Za-z0-9_])", lambda _: attr, tmpl)
                    LINES.setdefault((name, bit, pid), src)
                    by_bit.setdefault(bit, []).append(
                        ((name, bit, pid, si), src.replace("@", f"_{ni}_{pi}_{si}")))
    out = {}
    for lines in by_bit.values():
        out.update(run_lines(cxx, target, lines))
    return out


def norm(name, bit, diags):
    shown = [name, f"{SP_NAME.get(bit, '')}{name}" if bit != G else name]
    out = []
    for sev, grp, text in diags:
        for s in sorted(set(shown), key=len, reverse=True):
            text = text.replace(f"'{s}'", "'{A}'")
        out.append(f"{sev}|{grp}|{text}")
    return " ;; ".join(out) or "ok"


# Cell codes (crates/kiln_sema/src/attr_subjects.rs `Cell::decode`): `wN` /
# `eN` "only applies to DESCS[N]" (warning / error), `??` a diagnostic kiln
# does not model, `--` not probed (a GNU attribute on a statement).
SIMPLE = {
    "ok": "ok",
    "warning|-Wignored-attributes|'{A}' attribute ignored": "ig",
    "error||'{A}' attribute cannot be applied to a declaration": "nd",
    "error||'{A}' attribute cannot be applied to a statement": "ns",
    "error||'{A}' attribute cannot be applied to types": "nt",
    "warning|-Wignored-attributes|'{A}' calling convention is not supported for this target": "cc",
    "warning|-Wignored-attributes|'{A}' attribute can only be applied to instance variables "
    "or properties": "iv",
    "warning|-WNSObject-attribute|'{A}' attribute may be put on a typedef only; attribute is "
    "ignored": "no",
    "warning|-WIndependentClass-attribute|'{A}' attribute may be put on a typedef only; "
    "attribute is ignored": "ic",
}
TYPED = re.compile(r"return|pointer|character array|non-const|retainable")
ONLY = re.compile(r"^(warning\|-Wignored-attributes|error\|)\|'\{A\}' attribute only applies to (.*)$")


def cell(d, descs):
    """The cell of diagnostics `d`: (code, unmodelled text or None)."""
    d = re.sub(r"_\d+_\d+_\d+", "", d)
    if d in SIMPLE:
        return SIMPLE[d], None
    m = ONLY.match(d)
    # A subject that depends on the declaration's type (its return type,
    # a parameter's pointee, `const`) is not modelled.
    if m and TYPED.search(m.group(2)):
        return "??", d
    if m:
        if m.group(2) not in descs:
            descs.append(m.group(2))
        k = "w" if m.group(1).startswith("warning") else "e"
        return f"{k}{descs.index(m.group(2))}", None
    return "??", d


POS_IDS = [p for p, _ in SHAPES]
CFG_NAMES = ["a64-19", "a64-22", "x86-19", "x86-22"]
SP_INDEX = {G: 0, GS: 1, CL: 2, GSL: 3}
SP_BY_NAME = {v: k for k, v in SP_NAME.items()}


def clang_version(cxx):
    out = subprocess.run([cxx, "-E", "-P", "-x", "c++", "-"], input="__clang_version__\n",
                         capture_output=True, text=True).stdout
    return out.strip().strip('"').split()[0]


def emit(results, shapes):
    """Writes the Rust table and the TSV from {(cfg, name, bit, pos): diags}."""
    descs, other = [], {}
    cells = {}
    by_pos = {}
    for (ci, name, bit, pid, si), diags in results.items():
        d = norm(name, bit, diags)
        by_pos.setdefault((ci, name, bit, pid), []).append((cell(d, descs), d))
    for (ci, name, bit, pid), got in by_pos.items():
        code, odd = got[0][0]
        # Shapes of one position that disagree: not modelled.
        if any(g[0][0] != code for g in got):
            code = "??"
            odd = "shapes differ: " + " // ".join(re.sub(r"_\d+_\d+_\d+", "", g[1]) for g in got)
        cells.setdefault((name, bit, ci), ["--"] * len(POS_IDS))[POS_IDS.index(pid)] = code
        if odd:
            other.setdefault((name, SP_NAME[bit], pid, odd), set()).add(CFG_NAMES[ci])
    groups = {}
    for (name, bit, ci), cs in cells.items():
        key = (name, tuple(cs))
        groups[key] = groups.get(key, 0) | 1 << (SP_INDEX[bit] * 4 + ci)
    versions = " and ".join(f"clang {clang_version(cxx)}" for _, cxx in CLANGS)
    rs = [f"// @generated by scripts/gen-attr-subjects.py from {versions}. Do not edit.",
          "//",
          "// The subject (appertainment) diagnostics clang gives each attribute kiln",
          "// accepts and drops (class C of `attr_triage`), by position",
          "// (spec/sema.md §4.5 \"Subjects of class-C attributes\"): `r(name, mask,",
          "// cells)`, `mask` bit `spelling * 4 + config` (spellings `__attribute__`,",
          "// `gnu::`, `clang::`, `gsl::`; configs aarch64 at clang 19, at 22, x86-64",
          "// at 19, at 22), `cells` one code per position in `Pos` order",
          "// (`Cell::decode`). Sorted by name, then mask.",
          "",
          "use super::{Row, r};",
          "",
          "/// What follows \"attribute only applies to\" in a `wN` / `eN` cell.",
          "pub(super) static DESCS: &[&str] = &["]
    rs += [f'    "{d}",' for d in descs]
    rs += ["];", "", "/// The rows.", "#[rustfmt::skip]", "pub(super) static ROWS: &[Row] = &["]
    for (name, cs), mask in sorted(groups.items(), key=lambda kv: (kv[0][0], kv[1])):
        rs.append(f'    r("{name}", {mask:#05x}, "{" ".join(cs)}"),')
    rs += ["];", ""]
    with open(OUT_RS, "w") as f:
        f.write("\n".join(rs))
    tsv = [f"# @generated by scripts/gen-attr-subjects.py from {versions}. Do not edit.",
           "# Diagnostics clang gives a class-C attribute that kiln does not model:",
           "# name\tspelling\tposition\tconfigs\tdiagnostics (severity|group|text, {A} = the "
           "attribute)"]
    for (name, sp, pid, d), cs in sorted(other.items()):
        c = "*" if len(cs) == 4 else ",".join(n for n in CFG_NAMES if n in cs)
        tsv.append(f"{name}\t{sp}\t{pid}\t{c}\t{d}")
    with open(OUT_TSV, "w") as f:
        f.write("\n".join(tsv) + "\n")
    emit_tests(cells, descs, versions)


# The `expected-*` comment of each cell code (a substring of clang's
# message, so that it holds whether or not clang 22 names the scope).
EXPECT = {
    "ig": ("warning", "attribute ignored"),
    "nd": ("error", "attribute cannot be applied to a declaration"),
    "ns": ("error", "attribute cannot be applied to a statement"),
    "nt": ("error", "attribute cannot be applied to types"),
    "cc": ("warning", "calling convention is not supported for this target"),
    "iv": ("warning", "attribute can only be applied to instance variables or properties"),
    # These two name the attribute in clang's message text, unscoped.
    "no": ("warning", "'NSObject' attribute may be put on a typedef only; attribute is ignored"),
    "ic": ("warning", "'objc_independent_class' attribute may be put on a typedef only; "
           "attribute is ignored"),
}
# Positions whose accepted subjects the compact tests keep one by one: the
# subject depends on the declaration's type (or its template-ness), so
# one accepted subject per attribute would not catch a rejects-valid.
TYPE_DEP = {"methodtmpl", "fnvar", "fnstatic", "fnlocal", "fnfield", "fnparam", "fntypedef",
            "fnalias", "mfpvar", "mfpstatic", "mfplocal", "mfpfield", "mfpparam", "mfptypedef",
            "mfpalias"}
SP_ORDER = [G, GS, CL, GSL]
SP_FILE = {G: "gnu-attribute", GS: "gnu-scoped", CL: "clang-scoped", GSL: "gsl-scoped"}
TARGET_TRIPLES = {"a64": "aarch64-unknown-linux-gnu", "x86": "x86_64-unknown-linux-gnu"}


def expect(code, descs):
    if code == "ok":
        return ""
    if code[0] in "we" and code[1:].isdigit():
        sev = "warning" if code[0] == "w" else "error"
        text = f"attribute only applies to {descs[int(code[1:])]}"
    else:
        sev, text = EXPECT[code]
    return f" // expected-{sev} {{{{{text}}}}}"


def emit_tests(cells, descs, versions):
    """Writes the `verify` tests: each spelling's lines whose clang
    diagnostic kiln models, on aarch64 (lines that differ between clang 19
    and 22 in a file pinned to each) and, where x86-64 differs, on x86-64."""
    files = {}
    seen = set()
    modelled = lambda c: c is not None and c not in ("??", "--")
    for (name, bit) in sorted({(n, b) for n, b, _ in cells}, key=lambda nb: (nb[0], SP_ORDER.index(nb[1]))):
        for tname, (c19, c22), base in (("a64", (0, 1), None), ("x86", (2, 3), (0, 1))):
            for pi, pid in enumerate(POS_IDS):
                got = [cells.get((name, bit, ci), [None] * len(POS_IDS))[pi] for ci in (c19, c22)]
                if base is not None:
                    ref = [cells.get((name, bit, ci), [None] * len(POS_IDS))[pi] for ci in base]
                    got = [g if g != r else None for g, r in zip(got, ref)]
                if got[0] == got[1]:
                    keys = [("", got[0])]
                else:
                    keys = [("-clang19", got[0]), ("-clang22", got[1])]
                for ver, code in keys:
                    # Compact (the default): per attribute and spelling,
                    # one accepted subject and one line per distinct
                    # diagnostic, and every accepted TYPE_DEP subject.
                    if not FULL:
                        key = (name, bit, tname, ver, code,
                               pid if code == "ok" and pid in TYPE_DEP else None)
                        if key in seen:
                            continue
                        seen.add(key)
                    if modelled(code):
                        line = LINES[(name, bit, pid)]
                        files.setdefault((SP_FILE[bit], tname, ver), []).append((line, code))
    os.makedirs(OUT_TESTS, exist_ok=True)
    for (sp, tname, ver), lines in sorted(files.items()):
        fname = f"{sp}{'' if tname == 'a64' else '-x86'}{ver}.cpp"
        out = [f"// @generated by scripts/gen-attr-subjects.py from {versions}. Do not edit.",
               "// [dcl.attr.grammar]/5: the subject (appertainment) diagnostics clang",
               "// gives the attributes kiln accepts and drops (class C of the triage),",
               f"// {sp.replace('-', ' ')} spelling, on each kind of entity, where kiln",
               "// models the diagnostic (spec/sema.md section 4.5, WP-4307).",
               "//@ verify",
               f"//@ args: --target={TARGET_TRIPLES[tname]} -ferror-limit=0"]
        if ver == "-clang19":
            out.append("//@ requires: clang<22")
        elif ver == "-clang22":
            out.append("//@ requires: clang>=22")
        if not FULL:
            out.insert(5, "// One accepted subject and one line per distinct diagnostic of each")
            out.insert(6, "// attribute, and every accepted function-typed or member-template")
            out.insert(7, "// subject; `scripts/gen-attr-subjects.py --full` writes every case.")
        out += PRE.rstrip("\n").split("\n")
        for i, (line, code) in enumerate(lines):
            out.append(line.replace("@", f"_{i}") + expect(code, descs))
        with open(os.path.join(OUT_TESTS, fname), "w") as f:
            f.write("\n".join(out) + "\n")


def main():
    rows, shapes = class_c_rows(), arg_shapes()
    cfgs = []
    for ci, ((target, tname), (ver, cxx)) in enumerate(
            (t, c) for t in TARGETS for c in CLANGS):
        cfgs.append(((ver, cxx), (target, tname), ci))
    with ThreadPoolExecutor(JOBS) as ex:
        outs = list(ex.map(lambda c: (c[2], probe(c, rows, shapes)), cfgs))
    results = {}
    for ci, res in outs:
        for (name, bit, pid, si), diags in res.items():
            results[(ci, name, bit, pid, si)] = diags
    emit(results, shapes)


if __name__ == "__main__":
    main()
