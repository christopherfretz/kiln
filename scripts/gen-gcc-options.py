#!/usr/bin/env python3
"""Generate crates/kiln_driver/src/gcc_options.txt: every option of GCC's own
listing, and what kiln does with it in a GCC driver's command
(spec/driver.md "Options of a GCC driver's command").

The listing of one compiler is what these print, names only:

  g++ --help=optimizers   g++ --help=params   g++ --help=common
  g++ --help=target
  g++ --help=c++        only -fimplement-inlines (code generation, WP-6866)

Every name gets one verdict, by the first rule below that applies:

  1. EXCLUDED     a family that can change what a program means, what the
                  front end sees, what two objects must agree on, or that asks
                  for something more than an object file                 -> no
     KEPT         some forms or values of a name are refused for the same
                  reason; the rules below decide about the others
     HONOURED     kiln does what these ask for; the rules below have to take
                  them too
     LIMITED      these are ignored with a named limit
  2. Except for -fimplement-inlines and -frecord-gcc-switches,
     --help=c++, --help=c, --help=warnings list it: a language or a
     warning option                                                     -> no
  3. measured     `g++ <option>` predefines other macros than `g++`, or
                  answers one of the questions of PROBE differently, in
                  any form, for any value tried, at -O0 or at -O2
                  (--param at -O2 only)                                  -> no
  4. --help=params or --help=optimizers lists it, or every compiler that
     lists it says that it does nothing                                -> yes
  5. CHOSEN       the rest, chosen by name                             -> yes
  6. nothing above: not a code generation option by GCC's listing        -> no

The measurement runs for every option that rules 1 and 2 leave and rule 4 or 5
would take. An option no compiler accepts in any form tried cannot be
measured, and is not taken ("unmeasured").

Usage: scripts/gen-gcc-options.py [--check] [--file=<table>] <arch>:<major>=<g++>...
  <arch> is x86 or arm, <major> the major version. The checked-in file is made
  from both architectures of GCC 13, 14, 15 and 16. A cross compiler that does
  not run here can be given as a script that starts it in an emulator
  (`qemu-aarch64 g++ -wrapper qemu-aarch64 "$@"`).
  --check: write nothing; compare the names, verdicts and forms of these
  compilers with the file, and fail when they differ or a name is not in it.
  A verdict that needs the listing of a compiler that is not given is left out.
  --file: that table, not the checked-in one.
"""

import collections
import concurrent.futures
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "crates/kiln_driver/src/gcc_options.txt")
WORKERS = 8
CLASSES = ["optimizers", "params", "common", "target", "c++", "c", "warnings", "separate"]
LISTED = CLASSES[:4]

# Rule 1. Each family is a regular expression that the whole name matches (the
# positive name, `=` included).
EXCLUDED = [
    ("opt-level", r"-O.*|--optimize"),
    # Values of floating-point operations, at compile time or at run time.
    ("floating-point",
     r"-f(associative-math|cx-.*|excess-precision=|fast-math|finite-math-only|float-store"
     r"|fp-contract=|fp-int-builtin-inexact|math-errno|reciprocal-math|rounding-math"
     r"|signaling-nans|signed-zeros|single-precision-constant|trapping-math"
     r"|unsafe-math-optimizations|permitted-flt-eval-methods=)"
     r"|-m(80387|daz-ftz|fancy-math-387|fp-ret-in-387|fpmath=|fused-madd|hard-float|ieee-fp"
     r"|low-precision-.*|partial-vector-fp-math|pc32|pc64|pc80|recip=?|soft-float)"
     r"|--param=aarch64-(double|float)-recp-precision="),
    # What is undefined, what traps and what a constant expression may do.
    ("semantics",
     r"-f(delete-null-pointer-checks|strict-enums|strict-overflow|trapv|unreachable-traps"
     r"|wrapv|wrapv-pointer|strict-volatile-bitfields|fuse-ops-with-volatile-access"
     r"|zero-init-padding-bits=|check-new|live-patching=?|isolate-erroneous-paths-dereference)"),
    ("exceptions",
     r"-f(asynchronous-unwind-tables|delete-dead-exceptions|exceptions|handle-exceptions"
     r"|non-call-exceptions|unwind-tables)"),
    # Layout, calling convention, symbols and the machine the code runs on.
    ("abi",
     r"-f(abi-version=|call-saved-|call-used-|fixed-|leading-underscore|pack-struct=?"
     r"|pcc-struct-return|reg-struct-return|short-enums|short-wchar|common|gnu-unique"
     r"|pic|PIC|pie|PIE|plt|tls-model=|visibility=|stack-limit.*|split-stack|trampolines"
     r"|trampoline-impl=|sync-libcalls|whole-program|zero-initialized-in-bss"
     r"|min-function-alignment=)"
     r"|-m(128bit-long-double|16|32|64|96bit-long-double|abi=|address-mode=|align-data="
     r"|align-double|android|big-endian|bionic|cld|cmodel=|direct-extern-access"
     r"|fix-cortex-.*|general-regs-only|glibc|iamcu|incoming-stack-boundary="
     r"|large-data-threshold=|little-endian|long-double-.*|ms-bitfields|musl|needed"
     r"|noreturn-no-callee-saved-registers|outline-atomics|preferred-stack-boundary="
     r"|red-zone|regparm=|rtd|skip-rax-setup|sseregparm|stack-arg-probe|stackrealign"
     r"|strict-align|sve-vector-bits=|tls-.*|tp=|uclibc|veclibabi=|vect8-ret-in-mem|x32)"),
    ("isa", r"-m(arch=|cpu=|tune=|apx-features=)"),
    ("asm", r"-m(asm=|intel-syntax|apx-inline-asm-use-gpr32|enable-sysreg-checking|sse2avx)"),
    # Checks and mitigations: ignoring one silently drops a protection.
    ("hardening",
     r"-f(cf-protection=?|hardcfr-.*|harden-.*|hardened|stack-check=?|stack-clash-protection"
     r"|stack-protector.*|strub=|trivial-auto-var-init=|vtable-verify=|vtv-.*"
     r"|zero-call-used-regs=)"
     r"|-m(branch-protection=|cet-switch|function-return=|harden-sls=|indirect-branch.*|lam="
     r"|manual-endbr|mitigate-rop|sign-return-address=|stack-protector-guard.*"
     r"|track-speculation|shstk)"
     r"|--param=(hardcfr-.*|ssp-buffer-size|stack-clash-protection-.*)="),
    ("sanitizer", r"-f(sanitize.*|asan-.*)|--param=(asan|hwasan|memtag|tsan)-.*="
                  r"|--param=use-after-scope-direct-emission-threshold="),
    ("instrumentation",
     r"-f(auto-profile=?|condition-coverage|instrument-functions.*|patchable-function-entry="
     r"|path-coverage.*|profile|profile-(abs-path|arcs|correction|dir=|exclude-files="
     r"|filter-files=|generate=?|info-section=?|note=|prefix-map=|prefix-path=|report"
     r"|reproducible=|update=|use=?|values)|test-coverage)"
     r"|-m(fentry.*|instrument-return=|nop-mcount|record-mcount|record-return)|-p|--profile"),
    # Options that ask for a file, a report or another action.
    ("output",
     r"-f(callgraph-info=?|compare-debug.*|dbg-cnt.*|disable-|enable-|dump-.*|mem-report.*"
     r"|opt-info|post-ipa-mem-report|pre-ipa-mem-report|save-optimization-record|self-test="
     r"|stack-usage|syntax-only|time-report.*|lto-report.*|checking=?|report-bug|help=?"
     r"|target-help|version|plugin.*)"
     r"|-m(dump-tune-features|verbose-cost-dump)|-(aux-info|dumpbase|dumpbase-ext|dumpdir"
     r"|imultiarch|iplugindir|quiet|version)=?"
     r"|--(completion|dumpbase|dumpbase-ext|dumpdir|help|output|target-help|verbose|version)=?"
     r"|-o|-v|--param=(ranger-debug|threader-debug)="),
    ("debug-info",
     r"-g.*|--debug|-f(canon-prefix-map|debug-prefix-map=|debug-types-section"
     r"|eliminate-unused-debug-.*|emit-class-debug-always|file-prefix-map=|gnat-encodings="
     r"|merge-debug-strings)"),
    ("diagnostics",
     r"-W.*|--extra-warnings|--pedantic-errors|-pedantic.*|-f(analyzer.*|diagnostics-.*"
     r"|max-errors=|message-length=|show-column|tabstop=)"
     r"|--param=(analyzer-.*|cxx-max-namespaces-for-diagnostic-help|file-cache-.*"
     r"|min-pagesize|uninit-.*)="),
    ("language", r"-f(openmp.*|offload-.*|gnu-tm|openacc.*)"
                 r"|--param=(lazy-modules|use-canonical-types|openacc-.*)="),
    ("lto", r"-f(fat-lto-objects|lto=?|lto-incremental.*|lto-toplevel-asm-heuristics"
            r"|use-linker-plugin|use-ld=|link-libatomic|multiflags)"),
]

# Rule 1 for a part of a name: the forms, or the values, that the rules below
# decide about. The others are refused: a program can tell that kiln does not
# do what they ask for (spec/driver.md has a line for each).
KEPT = {
    "-fallocation-dce": ["plain"],
    "-fisolate-erroneous-paths-attribute": ["no"],
    "-fimplement-inlines": ["no"],
    "-finline-atomics": ["plain"],
    "-frecord-gcc-switches": ["plain"],
    "-fkeep-gc-roots-live": ["no"],
    "-fmalloc-dce": ["plain"],
    "-fmalloc-dce=": ["value=2"],
    "-ftoplevel-reorder": ["plain"],
    "-ftree-dce": ["plain"],
    "-ftree-loop-distribute-patterns": ["plain"],
    "-funit-at-a-time": ["plain"],
}

# What kiln does, in the forms and for the values named: `Honoured` in
# crates/kiln_driver/src/gcc_options.rs, and what it has for every program.
HONOURED = {
    "-falign-functions=": ["value"],
    "-ffinite-loops": ["plain", "no"],
    "-flifetime-dse": ["plain", "no"],
    "-flifetime-dse=": ["value=0", "value=1", "value=2"],
    "-foptimize-sibling-calls": ["plain", "no"],
    "-fstack-reuse=": ["value=all", "value=named_vars", "value=none"],
    "-malign-functions=": ["value"],
}

# The forms that a program can tell from what kiln does, but that stand on
# whole builds: they are ignored, and docs/KNOWN_ISSUES.md names the limit.
LIMITED = {
    "-faggressive-loop-optimizations": ["no"],
}

# Rule 5: the options that neither listing of rule 4 has and that only choose
# between two ways to compile the same program.
CHOSEN = """
-fcheck-data-deps -fdevirtualize-at-ltrans -fdwarf2-cfi-asm -finline-limit= -floop-block
-floop-strip-mine -flto-compression-level= -flto-partition= -fmerge-constants
-ftree-loop-linear -ftree-parallelize-loops -funit-at-a-time -fvect-cost-model
-fverbose-asm

-m8bit-idiv -maccumulate-outgoing-args -malign-functions= -malign-jumps= -malign-loops=
-malign-stringops -mautovec-preference= -mavx256-split-unaligned-load
-mavx256-split-unaligned-store -mbranch-cost= -mcall-ms2sysv-xlogues -mdefault
-mdispatch-scheduler -mforce-drap -mgather -minline-all-stringops
-minline-stringops-dynamically -mmax-vectorization -mmemcpy-strategy= -mmemset-strategy=
-mmove-max= -momit-leaf-frame-pointer -moverride= -mpc-relative-literal-loads
-mprefer-avx128 -mprefer-vector-width= -mpush-args -mrelax-cmpxchg-loop -mstore-max=
-mstringop-strategy= -mstv -mtune-ctrl= -mvzeroupper
""".split()

# Values for the options whose values the listing does not name.
VALUES = {
    "-falign-functions=": ["1", "16", "64:32"],
    "-falign-jumps=": ["1", "16", "64:32"],
    "-falign-labels=": ["1", "16", "64:32"],
    "-falign-loops=": ["1", "16", "64:32"],
    "-finline-stringops=": ["memset", "memcpy,memcmp"],
    "-flifetime-dse=": ["0", "1", "2"],
    "-flto-partition=": ["none", "one", "balanced", "1to1", "max"],
    "-mmemcpy-strategy=": ["rep_byte:-1:noalign", "libcall:-1:align"],
    "-mmemset-strategy=": ["rep_byte:-1:noalign", "libcall:-1:align"],
    "-moverride=": ["fuse=all", "tune=none"],
    "-mtune-ctrl=": ["avx256_split_unaligned_load", "^use_gather_2parts,use_scatter_2parts"],
}
NUMBERS = ["0", "1", "2", "64", "4096"]

# Rule 3's questions. A question is the value of a constant expression,
# printed in an error message: no assembler, no target program.
PROBE = r"""
template <long long...> struct ask;
template <long double> struct ask_fp;
#define Q(n, ...) ask<n, __VA_ARGS__> q##n;
struct empty {}; struct empty2 : empty {};
struct plain { char a; int b; char c; double d; char e; long long f; char g; long double h; };
struct bits { char a : 3; int b : 7; long long c : 33; char d; int : 0; char e; };
struct poly { virtual ~poly(); virtual int f(); int a; char b; };
struct derived : poly { char c; };
struct derived2 : empty, derived { [[no_unique_address]] empty e; char d; };
struct aligned { char a; alignas(16) char b; };
enum small { small_a }; enum medium { medium_a = 300 }; enum negative { negative_a = -1 };
enum class scoped { a }; union uni { char a[5]; int b; };
typedef float v4f __attribute__((vector_size(16)));
typedef float v8f __attribute__((vector_size(32)));
Q(1, sizeof(char), sizeof(short), sizeof(int), sizeof(long), sizeof(long long), sizeof(void *),
  sizeof(float), sizeof(double), sizeof(long double), sizeof(wchar_t), sizeof(bool),
  sizeof(char16_t), sizeof(char32_t), sizeof(__int128), sizeof(int poly::*),
  sizeof(int (poly::*)()), sizeof(_Complex double), sizeof(_Complex long double))
Q(2, alignof(char), alignof(short), alignof(int), alignof(long), alignof(long long),
  alignof(void *), alignof(float), alignof(double), alignof(long double), alignof(wchar_t),
  alignof(__int128), alignof(v4f), alignof(v8f), __alignof__(double), __BIGGEST_ALIGNMENT__)
Q(3, sizeof(plain), alignof(plain), __builtin_offsetof(plain, b), __builtin_offsetof(plain, d),
  __builtin_offsetof(plain, f), __builtin_offsetof(plain, h), sizeof(bits), alignof(bits),
  __builtin_offsetof(bits, d), __builtin_offsetof(bits, e))
Q(4, sizeof(empty), sizeof(empty2), sizeof(poly), sizeof(derived), sizeof(derived2),
  sizeof(aligned), sizeof(uni), sizeof(v4f), sizeof(v8f))
Q(5, sizeof(small), sizeof(medium), sizeof(negative), sizeof(scoped), small(-1) < 0,
  negative(-1) < 0)
struct field { int a : 3; char b : 3; };
constexpr field all_ones{-1, char(-1)};
Q(6, char(-1) < 0, wchar_t(-1) < 0, all_ones.a, all_ones.b, sizeof(1.0), sizeof(1.0f), sizeof('a'),
  sizeof(L'a'), sizeof(sizeof(int)))
template <class F> constexpr bool constant(F) { return requires { typename ask<(F{}(), 0)>; }; }
#define C(...) constant([] { return __VA_ARGS__; })
extern int object, other; extern int weak __attribute__((weak)); int function();
constexpr int zero = 0; constexpr double zero_d = 0; constexpr int array[4] = {1, 2, 3, 4};
constexpr int *null = nullptr; struct has { int a, b; }; constexpr has *null_has = nullptr;
Q(7, C(__INT_MAX__ + 1), C(-__INT_MAX__ - 2), C(__INT_MAX__ * 2), C(1 << 31), C(1 << 32), C(-1 << 1),
  C(1 / zero), C(1.0 / zero_d), C(0.0 / zero_d), C(int(1e20)), C(unsigned(-1.0)), C(char(300)))
Q(8, C(&object != nullptr), C(&weak != nullptr), C(&object != &other), C(&object < &other),
  C(&object + 1 != nullptr), C(null + 1 == nullptr), C(array + 5 == array), C(&array[4] - array),
  C(&null_has->b == nullptr), C(*null), C(&*null == nullptr), C(function != nullptr),
  C(static_cast<small>(5) == 5), C(static_cast<medium>(100000) == 0))
Q(9, C((long long)&object), C(__builtin_constant_p(object)), C(__builtin_sqrt(-1.0)),
  C(__builtin_sqrt(2.0)), C(__builtin_log(0.0)), C(__builtin_nan("") == 1.0),
  C(__builtin_nans("") + 1.0), C(1.0 / 3.0), C(__DBL_MAX__ * 2), C(__DBL_MIN__ / 3),
  C(__builtin_exp(1.0)), C(__builtin_fma(0.1, 10.0, -1.0)))
#define FP(n, ...) ask_fp<(long double)(__VA_ARGS__)> n;
FP(f1, 1.0 / 3) FP(f2, 0.1f * 3) FP(f3, 0.1f + 0.2f - 0.3f) FP(f4, 0.1 * 0.1)
FP(f5, 0.1) FP(f6, 0.1L * 3) FP(f7, __builtin_fma(0.1, 10.0, -1.0))
FP(f8, __DBL_DENORM_MIN__) FP(f9, __DBL_DENORM_MIN__ / 2) FP(f10, -0.0)
FP(f11, __builtin_sqrt(2.0)) FP(f12, 0.1 + 0.2 + 0.3)
Q(10, 0.0 == -0.0, __builtin_signbit(-0.0), __builtin_isnan(__builtin_nan("")),
  __builtin_isinf(__builtin_inf()), __builtin_nan("") != __builtin_nan(""),
  __builtin_isfinite(1.0), __FLT_EVAL_METHOD__, 0.1f + 0.2f == 0.3f, 1.0 / 3 == 1.0f / 3)
void may_throw(); void no_throw() noexcept; struct news { news(); };
Q(11, noexcept(may_throw()), noexcept(no_throw()), noexcept(new int), noexcept(new news),
  noexcept(delete (int *)0), noexcept(object / zero), noexcept(*null))
Q(12, C(__builtin_object_size(array, 0)), __builtin_strlen("abc"), C(__builtin_strlen("abc")),
  C(__builtin_memcmp("abc", "abd", 3)), __builtin_constant_p(__builtin_sin(1.0)),
  __atomic_always_lock_free(8, 0), __atomic_always_lock_free(16, 0), __GCC_ASM_FLAG_OUTPUTS__ + 0)
#define H(x) __has_builtin(__builtin_##x)
Q(13, H(shufflevector), H(convertvector), H(cpu_supports), H(ia32_pause), H(ia32_addpd256),
  H(ia32_crc32qi), H(ia32_fxsave), H(ia32_rdpid), H(ia32_xsave), H(ia32_addps512_mask),
  H(aarch64_crc32b), H(aarch64_simd_qi), H(clear_padding), H(printf), H(sin), H(ia32_pclmulqdq128),
  __has_builtin(printf), __has_builtin(sin), __has_builtin(memcpy))
#define A(x) __has_attribute(x)
Q(14, A(target), A(regparm), A(ms_abi), A(cf_check), A(no_split_stack), A(transaction_safe),
  A(aarch64_vector_pcs), A(fentry_name), A(indirect_branch), A(interrupt), A(patchable_function_entry),
  A(no_sanitize), A(optimize), A(visibility), A(strub), A(musttail), A(weak), A(ifunc),
  __has_cpp_attribute(likely), __has_cpp_attribute(assume))
#ifdef __has_feature
#define F(x) __has_feature(x)
Q(15, F(cxx_exceptions), F(cxx_rtti), F(address_sanitizer), F(thread_sanitizer), F(modules),
  F(cxx_thread_local), F(cxx_generic_lambdas))
#endif
void uses() { try { may_throw(); } catch (int) { throw; } (void)dynamic_cast<derived *>((poly *)0);
  thread_local news n; static news s; asm("nop"); __asm__ goto("" : : : : l); l:; }
int a_register(int x) { register int r asm("%s") = x; asm("" : "+r"(r)); return r; }
template <class T> struct show; show<decltype(sizeof 1)> t1; show<decltype((int *)0 - (int *)0)> t2;
show<__WCHAR_TYPE__> t3; show<__INT64_TYPE__> t4; show<decltype(uses)> t5;
show<int (*)(void) noexcept> t6; show<v4f> t7;
"""

DOES_NOTHING = re.compile(r"does nothing|this switch has no effect", re.I)


def names_of(text):
    """The names of one listing as `--help` spells them, with their text."""
    out, cur, on = {}, None, False
    for line in text.splitlines():
        if line and not line[0].isspace():
            on, cur = line.startswith("The following options"), None
        elif m := on and re.match(r"  (-\S+)(?:\s+(.*))?$", line):
            cur = m.group(1)
            out[cur] = m.group(2) or ""
        elif cur and line.startswith("      "):
            out[cur] += " " + line.strip()
        elif not line.strip():
            cur = None
    return out


def canonical(name):
    """The positive name without the value: `-fira-region=[one|all]` is
    `-fira-region=`, and `-fno-inline-stringops` is `-finline-stringops`."""
    if m := re.match(r"(--param=[^=]*=|--?[^=<\[]*=)", name):
        name = m.group(1)
    name = re.split(r"[<\[]", name)[0]
    return re.sub(r"^-([fm])no-", r"-\1", name)


class Compiler:
    def __init__(self, spec):
        key, self.path = spec.split("=", 1)
        self.arch, self.major = key.split(":")
        assert self.arch in ("x86", "arm"), spec
        self.classes, self.text, self.values = {}, {}, {}
        for c in CLASSES:
            listing = names_of(self.run([f"--help={c}"]).stdout)
            self.classes[c] = {canonical(n) for n in listing}
            if c == "c++" and "-fimplement-inlines" in self.classes[c]:
                # Include this C++-only code generation option in the inventory.
                self.classes["common"].add("-fimplement-inlines")
            for n, text in listing.items():
                self.text.setdefault(canonical(n), "")
                self.text[canonical(n)] += " " + text
                if m := re.search(r"\[(.*)\]|<(-?\d+),(-?\d+)>", n):
                    self.values[canonical(n)] = (
                        m.group(1).split("|") if m.group(1) else [m.group(2), m.group(3)])

    def run(self, args, **kw):
        env = dict(os.environ, LC_ALL="C", COLUMNS="80")
        return subprocess.run([self.path, *args], stdin=subprocess.DEVNULL, text=True, env=env,
                              capture_output=True, timeout=600, **kw)

    def macros(self, args, cwd):
        r = self.run([*args, "-E", "-dM", "-x", "c++", "-std=gnu++20", "/dev/null"], cwd=cwd)
        return None if r.returncode or "error:" in r.stderr else r.stdout

    def answers(self, args, cwd):
        r = self.run([*args, "-w", "-fsyntax-only", "-std=gnu++20", "-fmax-errors=0",
                      "-fno-diagnostics-show-caret", "probe.cpp"], cwd=cwd)
        lines = [x for x in r.stderr.splitlines() if x.startswith("probe.cpp:")]
        return "\n".join(lines) or f"no answer: {r.returncode} {r.stderr}"

    def valid(self, name):
        """The values GCC names when it gets one that it does not know."""
        r = self.run([name + "made-up-value", "-E", "-x", "c++", "/dev/null"])
        m = re.search(r"valid arguments to '\S+' are: ([^;\n]*)", r.stderr)
        return m.group(1).split() if m else []

    def spellings(self, name):
        """(form, argument) for every spelling to measure."""
        if not name.endswith("="):
            yield "plain", name
            if name[:2] in ("-f", "-m"):
                yield "no", name[:2] + "no-" + name[2:]
            return
        tried = VALUES.get(name) or self.values.get(name) or self.valid(name)
        if len(tried) > 12:
            tried = tried[:12]
        if name.startswith("--param=") or not tried:
            tried = [*tried, *(n for n in NUMBERS if n not in tried)]
        # A name for which a list has single values is tried with each.
        lists = KEPT.get(name, []) + HONOURED.get(name, []) + LIMITED.get(name, [])
        each = any(form.startswith("value=") for form in lists)
        for v in tried:
            yield f"value={v}" if each else "value", name + v


def excluded(name):
    for reason, pattern in EXCLUDED:
        if re.fullmatch(pattern, name):
            return reason
    return None


def measure(compilers, wanted):
    """{name: (forms accepted by some compiler, reason to refuse or None)}."""
    forms = collections.defaultdict(set)
    differs = {}
    with tempfile.TemporaryDirectory() as cwd:
        with open(os.path.join(cwd, "probe.cpp"), "w", encoding="utf-8") as f:
            f.write(PROBE)
        base = {}
        for c in compilers:
            for level in ("-O0", "-O2"):
                base[c, level] = (c.macros([level], cwd), c.answers([level], cwd))
                assert base[c, level][0], c.path
                answered = base[c, level][1].count("incomplete type")
                assert answered >= 33, (c.path, answered, base[c, level][1])

        def one(job):
            c, name = job
            found, why = set(), None
            # A parameter tunes a pass, and at -O0 hardly one runs.
            levels = ("-O2",) if name.startswith("--param=") else ("-O0", "-O2")
            for form, arg in c.spellings(name):
                for level in levels:
                    macros = c.macros([level, arg], cwd)
                    if macros is None:
                        break
                    found.add(form)
                    where = f"{c.arch}-{c.major} {level} {arg}"
                    if macros != base[c, level][0]:
                        why = why or ("macros", where)
                    elif c.answers([level, arg], cwd) != base[c, level][1]:
                        why = why or ("answers", where)
            return c, name, found, why

        jobs = [(c, n) for c in compilers for n in sorted(wanted) if n in c.text]
        with concurrent.futures.ThreadPoolExecutor(WORKERS) as pool:
            for i, (c, name, found, why) in enumerate(pool.map(one, jobs)):
                if i % 500 == 0:
                    print(f"measured {i} of {len(jobs)}", file=sys.stderr, flush=True)
                forms[name] |= found
                if why:
                    differs.setdefault(name, why)
    for name, (what, where) in sorted(differs.items()):
        print(f"{what}\t{name}\t{where}", file=sys.stderr)
    return {n: (forms[n], differs.get(n, (None,))[0]) for n in wanted}


def classify(compilers):
    """{name: (taken, forms, rule)} of every listed name."""
    has = lambda n, *cs: any(n in c.classes[k] for c in compilers for k in cs)
    listed = sorted({n for c in compilers for k in LISTED for n in c.classes[k]})
    verdict, wanted = {}, {}
    for n in listed:
        lists = [c for c in compilers if n in c.text]
        if reason := excluded(n):
            verdict[n] = (False, set(), reason)
        elif n in ("-fimplement-inlines", "-frecord-gcc-switches"):
            # Emission of out-of-line copies and the object file's switch record.
            wanted[n] = "chosen"
        elif has(n, "c++", "c"):
            verdict[n] = (False, set(), "language")
        elif has(n, "warnings"):
            verdict[n] = (False, set(), "diagnostics")
        elif has(n, "params"):
            wanted[n] = "param"
        elif has(n, "optimizers"):
            wanted[n] = "optimizer"
        elif all(DOES_NOTHING.search(c.text[n]) for c in lists):
            wanted[n] = "does-nothing"
        elif n in CHOSEN:
            wanted[n] = "chosen"
        else:
            verdict[n] = (False, set(), "other")
    # Only `--param` takes its value from the next argument.
    separate = [n for n in wanted if has(n, "separate")]
    assert not separate, separate
    for n, (forms, why) in measure(compilers, set(wanted)).items():
        if n in KEPT or n in HONOURED:
            forms = forms & set(KEPT.get(n) or HONOURED[n])
        if why or not forms:
            verdict[n] = (False, set(), why or "unmeasured")
        else:
            limited = LIMITED.get(n, [])
            forms = {f"{f}:limit" if f in limited else f for f in forms}
            verdict[n] = (True, forms, wanted[n])
    return verdict


def versions(compilers, name, arch):
    got = sorted({int(c.major) for c in compilers
                  if c.arch == arch and any(name in c.classes[k] for k in LISTED)})
    return ",".join(map(str, got)) or "-"


HEADER = """\
# @generated by scripts/gen-gcc-options.py. Do not edit.
# Every option of the listing of GCC 13, 14, 15 and 16 (x86-64 and AArch64) and
# what kiln does with it in a GCC driver's command (spec/driver.md "Options of a
# GCC driver's command"). Columns: `honoured` (done), `ignored` (read and
# ignored) or `refused`; the rule that decided; the forms that are taken
# (`plain`, `no` for -fno- / -mno-, `value` for any joined value, `value=<v>`
# for that one only, `:limit` behind one that is ignored with a named limit,
# `-` when refused); the versions that list it for x86-64 and for AArch64; the
# name without -fno- / -mno- and without a value.
"""


def main():
    args = sys.argv[1:]
    check = "--check" in args
    out = next((a.split("=", 1)[1] for a in args if a.startswith("--file=")), OUT)
    specs = [a for a in args if a != "--check" and not a.startswith("--file=")]
    if not specs or any(a.startswith("-") for a in specs):
        sys.exit(__doc__)
    compilers = [Compiler(a) for a in specs]
    verdict = classify(compilers)
    rows = {}
    for n, (taken, forms, rule) in verdict.items():
        rows[n] = ("refused" if not taken else "honoured" if n in HONOURED else "ignored", rule,
                   ",".join(sorted(forms, key=lambda f: (f != "plain", f))) or "-",
                   versions(compilers, n, "x86"), versions(compilers, n, "arm"), n)
    if not check:
        with open(out, "w", encoding="utf-8") as f:
            f.write(HEADER)
            f.writelines(" ".join(rows[n]) + "\n" for n in sorted(rows))
        return
    old = {}
    for line in open(out, encoding="utf-8"):
        if not line.startswith("#"):
            row = tuple(line.split())
            old[row[5]] = row
    given = {(c.arch, c.major) for c in compilers}
    bad = 0
    for n in sorted(rows):
        new, was = rows[n], old.get(n)
        # A compiler that is not given may list the name under another class,
        # or accept a form that these do not. (Of the forms, the given ones
        # accept some.)
        elsewhere = was and {(arch, v) for arch, column in (("x86", was[3]), ("arm", was[4]))
                             for v in column.split(",") if v != "-"} - given
        if was is None:
            print(f"not in the file: {' '.join(new)}")
        elif was[0] != "refused" == new[0]:
            if elsewhere and new[1] in ("other", "unmeasured"):
                continue
            print(f"no longer safe to take: {' '.join(was)}: now {new[1]}")
        elif new[0] != was[0] != "refused":
            print(f"another verdict: {' '.join(was)}: now {new[0]}")
        elif new[0] == was[0] != "refused" and not set(new[2].split(",")) <= set(was[2].split(",")):
            print(f"another form: {' '.join(was)}: now {new[2]}")
        else:
            continue
        bad += 1
    print(f"{len(rows)} names of {len(compilers)} compilers compared, {bad} differences")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
