#!/usr/bin/env python3
"""Regenerate scope-matrix.txt with Clang 19, Clang 22 and GCC 16.

Run this script with the output path as its argument. GCC16 selects the
GCC compiler. Each baseline must compile under all three compilers. The
edit then has to compile and keep its defined symbols with each.
The recipes use static assertions, specificity or incompatible declarations
to expose lookup differences that would otherwise produce no symbol.
"""

from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
import tempfile

COMP = {"clang19": ["clang++-19", "-std=c++2c"], "clang22": ["clang++-22", "-std=c++2c"],
        "gcc16": [os.environ.get("GCC16", "g++-16"), "-std=c++26"]}
def ybody(v): # distinct entities and values per world owner
    b, n, t = {"L": ("false", 3, "long"), "N": ("true", 2, "int"), "M": ("false", 4, "short")}[v]
    return ("namespace Y { struct X {}; constexpr bool b = %s; constexpr int n = %d; using T = %s; "
            "template<class> struct W {}; template<class U> concept K = sizeof(U) > 0; }" % (b, n, t))
VAL = {"L": "3", "N": "2", "M": "4"}
# non-friend cases: (name, decls inside N, redeclaration at L, invert)
NF = [
 ("lead_ret", "{Q}X r();", "Y::X N::r() { return {}; }", 0),
 ("lead_var", "extern {Q}X v;", "Y::X N::v{};", 0),
 ("lead_decltype", "decltype({Q}X{}) dl();", "decltype(Y::X{}) N::dl() { return {}; }", 0),
 ("head_requires", "template<class T> requires {Q}K<T> void rh(T);", "template<class T> requires Y::K<T> void N::rh(T) {} void u() { N::rh(1); }", 0),
 ("head_nttp_type", "template<{Q}T V> void tp();", "template<Y::T V> void N::tp() {} void u() { N::tp<1>(); }", 0),
 ("head_type_constraint", "template<{Q}K T> void tc(T);", "template<Y::K T> void N::tc(T) {} void u() { N::tc(1); }", 0),
 ("head_default_targ", "template<class T, int V> constexpr int dt();", "template<class T, int V = Y::n> constexpr int N::dt() { return V; } static_assert(N::dt<int>() == {VAL});", 0),
 ("nns_targ", "template<class> struct A { void m(); }; template<> void A<{Q}X>::m() {}", "template<> void N::A<Y::X>::m() {}", 1),
 ("declid_targ_fn", "template<class T> void h() {} template<> void h<{Q}X>() {}", "template<> void N::h<Y::X>() {}", 1),
 ("declid_targ_var", "template<class T> int vt = 0; template<> int vt<{Q}X> = 1;", "template<> int N::vt<Y::X> = 2;", 1),
 ("declid_targ_cls", "template<class T> struct CT {}; template<> struct CT<{Q}X> {};", "template<> struct N::CT<Y::X> {};", 1),
 ("declid_targ_partial", "template<class T, class U> struct PS {}; template<class T> struct PS<T, {Q}X> {};", "template<class T> struct N::PS<T, Y::X> {};", 1),
 ("declid_targ_mem_named", "struct S { template<class T> void f() {} }; template<> void S::f<{Q}X>() {}", "template<> void N::S::f<Y::X>() {}", 1),
 ("declid_targ_mem_named_ct", "template<class U> struct C { template<class T> void f() {} }; template<> template<> void C<int>::f<{Q}X>() {}", "template<> template<> void N::C<int>::f<Y::X>() {}", 1),
 ("op_targ_free", "struct S2 {}; template<class T> bool operator<(S2, int) { return 1; } template<> bool operator< <{Q}X>(S2, int) { return 0; }", "template<> bool N::operator< <Y::X>(N::S2, int) { return 1; }", 1),
 ("op_targ_mem", "struct S { template<class T> bool operator()(int) { return 1; } }; template<> bool S::operator()<{Q}X>(int) { return 0; }", "template<> bool N::S::operator()<Y::X>(int) { return 1; }", 1),
 ("op_targ_mem_ct", "template<class U> struct C { template<class T> bool operator<(int) { return 1; } }; template<> template<> bool C<int>::operator< <{Q}X>(int) { return 0; }", "template<> template<> bool N::C<int>::operator< <Y::X>(int) { return 1; }", 1),
 ("conv_type", "struct S3 { operator {Q}X(); };", "N::S3::operator Y::X() { return {}; }", 0),
 ("enum_base", "enum class E : {Q}T;", "enum class N::E : Y::T { a };", 0),
 ("enum_base_member", "struct S4 { enum class E : {Q}T; };", "enum class N::S4::E : Y::T { a };", 0),
 ("enum_enumerator", "enum class E2 : int;", "enum class N::E2 : int { a = Y::n }; static_assert(int(N::E2::a) == {VAL});", 0),
 ("base_clause", "struct D;", "struct N::D : Y::X {}; static_assert(__is_base_of({Q}X, N::D));", 0),
 ("class_body", "struct D2;", "struct N::D2 { Y::X x; }; static_assert(__is_same(decltype(N::D2::x), {Q}X));", 0),
 ("param", "void p({Q}X);", "void N::p(Y::X) {}", 0),
 ("param_default", "constexpr int pd(int);", "constexpr int N::pd(int i = Y::n) { return i; } static_assert(N::pd() == {VAL});", 0),
 ("trail_ret", "auto t() -> {Q}X;", "auto N::t() -> Y::X { return {}; }", 0),
 ("noexcept", "void q() noexcept({Q}b);", "void N::q() noexcept(Y::b) {}", 0),
 ("trail_requires", "template<class T> void rq(T) requires {Q}K<T>;", "template<class T> void N::rq(T) requires Y::K<T> {} void u() { N::rq(1); }", 0),
 ("array_bound", "extern int arr[{Q}n];", "int N::arr[Y::n];", 0),
 ("var_init", "extern const int vi;", "constexpr int N::vi = Y::n; static_assert(N::vi == {VAL});", 0),
 ("static_member_init", "struct S5 { static const int k; };", "constexpr int N::S5::k = Y::n; static_assert(N::S5::k == {VAL});", 0),
 ("fn_body", "int fb();", "int N::fb() { static_assert(Y::n == {VAL}); return 0; }", 0),
 ("ctor_init", "struct S6 { int i; S6(); };", "N::S6::S6() : i((static_cast<void>(sizeof(char[Y::n == {VAL} ? 1 : -1])), 0)) {}", 0),
 ("cm_lead", "struct S7 { {Q}X r(); };", "Y::X N::S7::r() { return {}; }", 0),
 ("cm_param", "struct S7 { void m({Q}X); };", "void N::S7::m(Y::X) {}", 0),
 ("cm_noexcept", "struct S7 { void q() noexcept({Q}b); };", "void N::S7::q() noexcept(Y::b) {}", 0),
 ("cm_trail", "struct S7 { auto t() -> {Q}X; };", "auto N::S7::t() -> Y::X { return {}; }", 0),
 ("ei_cls", "template<class T> struct EI { void m() {} };", "template struct N::EI<Y::X>; template struct N::EI<{QO}X>;", 0),
 ("ei_fn", "template<class T> void ef() {}", "template void N::ef<Y::X>(); template void N::ef<{QO}X>();", 0),
 ("ei_op", "struct S8 {}; template<class T> bool operator>(S8, int) { return 1; }", "template bool N::operator> <Y::X>(N::S8, int); template bool N::operator> <{QO}X>(N::S8, int);", 0),
 ("ei_op_mem", "struct S9 { template<class T> bool operator()(int) { return 1; } };", "template bool N::S9::operator()<Y::X>(int); template bool N::S9::operator()<{QO}X>(int);", 0),
 ("ei_named_mem", "struct S9 { template<class T> bool f(int) { return 1; } };", "template bool N::S9::f<Y::X>(int); template bool N::S9::f<{QO}X>(int);", 0),
]
# friend cases: (name, decls inside N, friend line in class M::C, post text at global)
FR = [
 ("f_lead", "{Q}X fl();", "friend Y::X N::fl();", ""),
 ("f_head_nttp", "template<{Q}T V> void ftp();", "template<Y::T V> friend void N::ftp();", "template<{Q}T V> void N::ftp() { M::C::p(); } void u() { N::ftp<1>(); }"),
 ("f_param", "void g({Q}X);", "friend void N::g(Y::X);", ""),
 ("f_trail", "auto ft() -> {Q}X;", "friend auto N::ft() -> Y::X;", ""),
 ("f_noexcept", "void fq() noexcept({Q}b);", "friend void N::fq() noexcept(Y::b);", ""),
 ("f_requires", "template<class T> void fr(T) requires {Q}K<T>;", "template<class T> friend void N::fr(T) requires Y::K<T>;", "template<class T> void N::fr(T) requires {Q}K<T> { M::C::p(); } void u() { N::fr(1); }"),
 ("f_targ", "template<class T> void fh(T);", "friend void N::fh<Y::X>({Q}X);", ""),
 ("f_op_targ", "struct S8 {}; template<class T> bool operator<=(S8, int);", "friend bool N::operator<= <Y::X>(N::S8, int);",
  "template<class T> bool N::operator<=(S8, int) { return M::C::p(); } template bool N::operator<= <{Q}X>(N::S8, int);"),
 ("fc_param", "struct S9 { void m({Q}X); };", "friend void N::S9::m(Y::X);", ""),
 ("fc_trail", "struct S9 { auto t() -> {Q}X; };", "friend auto N::S9::t() -> Y::X;", ""),
 ("fc_noexcept", "struct S9 { void q() noexcept({Q}b); };", "friend void N::S9::q() noexcept(Y::b);", "void N::S9::q() noexcept({Q}b) { M::C::p(); }"),
 ("fc_conv", "struct S9 { operator {Q}X(); };", "friend N::S9::operator Y::X();", "N::S9::operator {Q}X() { M::C::p(); return {}; }"),
 ("fc_lead", "struct S9 { {Q}X r(); };", "friend Y::X N::S9::r();", ""),
 ("f_class", "struct FC;", "friend struct N::FC; static_assert(sizeof(Y::X) && Y::n == {VALM});", ""),
 ("fc_requires", "struct S9 { template<class T> void r(T) requires {Q}K<T>; };", "template<class T> friend void N::S9::r(T) requires Y::K<T>;", "template<class T> void N::S9::r(T) requires {Q}K<T> { M::C::p(); } void u() { N::S9().r(1); }"),
 ("fc_targ", "struct S9 { template<class T> void h(T); };", "friend void N::S9::h<Y::X>({Q}X);", ""),
 ("fc_op_targ", "struct S9 { template<class T> bool operator()(int); };", "friend bool N::S9::operator()<Y::X>(int);",
  "template<class T> bool N::S9::operator()(int) { return M::C::p(); } template bool N::S9::operator()<{Q}X>(int);"),
]

SITE = "/* qualifier */ "
def with_target(source, qual, position):
    assert position >= 0
    return source[:position] + SITE + qual + source[position + len("Y::"):]

def nonfriend(case, world, outer):
    name, decls, definition, invert = case
    if invert and world == "n_only":
        return None
    owner = "L" if world == "lexical" else "N"
    qualification = (
        ("::O::Y::" if owner == "L" else "::O::N::Y::")
        if outer else ("::Y::" if owner == "L" else "::N::Y::")
    )
    other = ("::O::N::Y::" if owner == "L" else "::O::Y::") if outer else (
        "::N::Y::" if owner == "L" else "::Y::"
    )
    if not outer and owner == "L":
        return None      # Removing only the root from ::Y:: has no prefix edit.
    if "Y::" not in definition:
        return None
    definition = with_target(definition, qualification, definition.index("Y::"))
    definition = definition.replace("{Q}", qualification).replace("{QO}", other).replace("{VAL}", VAL[owner])
    lexical = {
        "n_only": "",
        "lexical": ybody("L"),
        "nominated": ybody("L"),
        "same": "namespace Y = N::Y;",
    }[world]
    n_namespace = f'namespace N {{ {ybody("N")} }}\n'
    setup = (n_namespace + lexical if world == "same" else lexical + "\n" + n_namespace)
    declared_with = other if invert else qualification
    source = setup + "namespace N { " + decls.replace("{Q}", declared_with) + " }\n" + definition + "\n"
    if outer:
        source = f"namespace O {{\n{source}}}\n"
    return (f'{name}/{world}/{"enclosing" if outer else "global"}', source, qualification)

def friend(case, world):
    name, decls, friend_line, post = case
    if name == "f_class":
        return None
    owner = "M" if world in ("lexical", "l_only") else "N"
    qualification = "::M::Y::" if owner == "M" else "::N::Y::"
    lexical = {
        "n_only": "",
        "l_only": ybody("M"),
        "lexical": ybody("M"),
        "nominated": ybody("M"),
        "same": "namespace Y = ::N::Y;",
    }[world]
    n_namespace = str() if world == "l_only" else ybody("N")
    prefix = f'namespace N {{ {n_namespace} }}\nnamespace M {{ {lexical} }}\n'
    decls = decls.replace("{Q}", qualification)
    friend_line = with_target(friend_line, qualification, friend_line.index("Y::"))
    friend_line = friend_line.replace("{Q}", qualification).replace("{VALM}", VAL[owner])
    post = post.replace("{Q}", qualification)
    source = prefix + f"namespace N {{ {decls} }}\nnamespace M {{ class C {{ static bool p() {{ return true; }} public: {friend_line} }}; }}\n{post}\n"
    return (f'{name}/{world}/friend', source, qualification)

def compile_and_symbols(path, compiler):
    output = path.with_suffix(".o")
    run = subprocess.run([*compiler, "-w", "-c", str(path), "-o", str(output)], capture_output=True, text=True)
    if run.returncode:
        return None
    nm = subprocess.check_output(["nm", "--defined-only", "-P", str(output)], text=True)
    return {line.split()[0] for line in nm.splitlines() if line.startswith("_Z")}

def explicit(label, template, before, after):
    return label, template.replace("{site}", SITE + before) + "\n", before, after


VT_DECL = "namespace N { inline namespace I { template<class T> extern int vt; } }"
VT_DEF = "template<class T> int N::I::vt = 1; int use() { return N::vt<int>; }"
FT_DECL = "namespace N { inline namespace I { template<class T> int g(T); } }"
FT_DEF = "template<class T> int N::I::g(T) { return 1; } int use() { return N::g(1); }"
ALIASES = "namespace A = N::I; namespace B = N;"
VC_DECL = "namespace N { inline namespace I { template<class T> extern const int vc; } }"
VC_DEF = "template<class T> constexpr int {site}vc = sizeof(T);"
VC_CHECK = ("template<int> struct Value {}; static_assert(N::I::vc<int> == sizeof(int)); "
            "static_assert(__is_same(Value<N::I::vc<long>>, Value<sizeof(long)>));")
GUIDE = ("namespace N { template<class T> struct S { S(int); }; {site}S(int) -> S<long>; "
         "static_assert(__is_same(decltype(S(1)), S<long>)); }")
GUIDE_ARG = ("namespace N { struct Tag {}; template<class T> struct S { S(int); }; "
             "S(int) -> S<{site}Tag>; static_assert(__is_same(decltype(S(1)), S<Tag>)); }")
GUIDE_RESULT = ("template<class T> struct S { S(int); }; S(int) -> {site}S<long>; "
                "static_assert(__is_same(decltype(S(1)), S<long>));")
GUIDE_NESTED = ("namespace N { template<class T> struct S { S(int); }; "
                "S(int) -> S<{site}S<long>>; static_assert(__is_same(decltype(S(1)), S<S<long>>)); }")

OWN_NAMESPACE_CASES = [
    ("function", "namespace N { int f(int); int {site}f(int); int f(int) { return 1; } }", "N::"),
    ("extern-function", "namespace N { extern int f(int); extern int {site}f(int); }", "N::"),
    ("static-function", "namespace N { static int f(int); static int {site}f(int); }", "N::"),
    ("constexpr-function", "namespace N { constexpr int f(int); constexpr int {site}f(int); }", "N::"),
    ("after-definition", "namespace N { int f(int) { return 1; } int {site}f(int); }", "N::"),
    ("nested", "namespace N::M { int f(int); int {site}f(int); }", "N::M::"),
    ("inline", "namespace N { inline namespace I { int f(int); int {site}f(int); } }", "N::I::"),
    ("variable-definition", "namespace N { extern int v; int {site}v = 1; }", "N::"),
    ("extern-variable", "namespace N { extern int v; extern int {site}v; int v = 1; }", "N::"),
]

ENUM_DEFINITION_CASES = [
    ("scoped", "namespace N { enum class E : int; enum class {site}E : int { a }; } "
     "int use(N::E e) { return int(e); }", "N::"),
    ("unscoped", "namespace N { enum E : int; enum {site}E : int { a }; } "
     "int use(N::E e) { return int(e); }", "N::"),
    ("nested", "namespace N::M { enum class E : int; enum class {site}E : int { a }; } "
     "int use(N::M::E e) { return int(e); }", "N::M::"),
    ("inline", "namespace N { inline namespace I { enum class E : int; "
     "enum class {site}E : int { a }; } } int use(N::E e) { return int(e); }", "N::I::"),
]
ENUM_CASES = [
    *(explicit(f"wp4580/{name}/{form}", source, "", after)
      for name, source, target in ENUM_DEFINITION_CASES
      for form, after in (("relative", target), ("rooted", "::" + target))),
    explicit("wp4580/enum-qualifier-removal", ENUM_DEFINITION_CASES[0][1], "N::", ""),
    explicit("wp4580/alias-shadow", "namespace N { namespace N = ::N; "
             "enum class E : int; enum class {site}E : int { a }; }", "", "N::"),
    explicit("wp4580/opaque-enum", "namespace N { enum class E : int; "
             "enum class {site}E : int; }", "", "N::"),
]

REDECL_CASES = [
    *(explicit(f"wp4532/own-{name}/{form}", source, "", after)
      for name, source, target in OWN_NAMESPACE_CASES
      for form, after in (("relative", target), ("rooted", "::" + target))),
    explicit("wp4532/own-global-function", "int f(int); int {site}f(int);", "", "::"),
    explicit("wp4532/own-global-variable", "extern int v; extern int {site}v;", "", "::"),
    explicit("wp4532/inline-parent-variable", "namespace N { inline namespace I { extern int v; } extern int {site}v; int I::v = 1; }", "I::", "N::"),
    explicit("wp4532/inline-parent-function", "namespace N { inline namespace I { int f(int); } int {site}f(int); }", "I::", "N::"),
    explicit("wp4532/global-qualified-function", "namespace N { int f(int); } int {site}f(int);", "N::", "::N::"),
    *(explicit(f"wp4532/vt-extern-reopened/{target}", f"{VT_DECL} template<class T> extern int {{site}}vt; namespace N::inline I {{ template<class T> int vt = 1; }} int use() {{ return N::vt<int>; }}", "N::I::", target)
      for target in ("N::", "::N::")),
    *(explicit(f"wp4532/vt-extern-global/{target}", f"{VT_DECL} template<class T> extern int {{site}}vt; {VT_DEF}", "N::I::", target)
      for target in ("N::", "::N::", "::N::I::")),
    *(explicit(f"wp4532/vt-extern-alias/{target}", f"{VT_DECL} {ALIASES} template<class T> extern int {{site}}vt; {VT_DEF}", "A::", target)
      for target in ("B::", "N::", "::N::")),
    *(explicit(f"wp4532/vt-extern-mixed/{second}/{target}",
               f"{VT_DECL} {ALIASES} template<class T> extern int {{site}}vt; template<class T> extern int {second}vt; {VT_DEF}",
               "N::I::", target)
      for second in ("N::", "::N::", "B::") for target in ("N::", "::N::", "B::")),
    *(explicit(f"wp4532/ft-decl-global/{target}", f"{FT_DECL} template<class T> int {{site}}g(T); {FT_DEF}", "N::I::", target)
      for target in ("N::", "::N::")),
    *(explicit(f"wp4532/ft-decl-alias/{target}", f"{FT_DECL} {ALIASES} template<class T> int {{site}}g(T); {FT_DEF}", "A::", target)
      for target in ("B::", "N::")),
    *(explicit(f"wp4532/vt-def-global/{target}", f"{VC_DECL} {VC_DEF} {VC_CHECK}", "N::I::", target)
      for target in ("N::", "::N::", "::N::I::")),
    *(explicit(f"wp4532/vt-def-alias/{target}", f"{VC_DECL} {ALIASES} {VC_DEF} {VC_CHECK}", "A::", target)
      for target in ("B::", "N::", "::N::I::")),
    *(explicit(f"wp4532/vt-def-enclosing/{target}", f"namespace O {{ {VC_DECL} {VC_DEF} {VC_CHECK} }}", "N::I::", target)
      for target in ("O::N::", "::O::N::", "::O::N::I::")),
    *(explicit(f"wp4532/deduction-guide/{target}", GUIDE, "", target)
      for target in ("N::", "::N::")),
    *(explicit(f"wp4532/deduction-guide/result/{target}", f"namespace N {{ {GUIDE_RESULT} }}", "", target)
      for target in ("N::", "::N::")),
    *(explicit(f"wp4532/deduction-guide/inline-result/{target}", f"namespace N {{ inline namespace I {{ {GUIDE_RESULT} }} }}", "", target)
      for target in ("N::", "::N::I::")),
    explicit("wp4532/deduction-guide/global-result", GUIDE_RESULT, "", "::"),
    *(explicit(f"wp4532/deduction-guide-result-argument/{target}", GUIDE_ARG, "", target)
      for target in ("N::", "::N::")),
    *(explicit(f"wp4532/deduction-guide-result-nested-template/{target}", GUIDE_NESTED, "", target)
      for target in ("N::", "::N::")),
]

EDIT_CASES = [
    explicit("root/block-function", "void f(int); template<class T> void use(T) { void {site}f(int); }", "", "::"),
    explicit("root/block-namespace-function", "namespace N { void f(int); void use() { void {site}f(int); } }", "", "::N::"),
    explicit("root/block-variable", "extern int vv; void use() { extern int {site}vv; }", "", "::"),
    explicit("remove/second-using", "namespace lib { struct W {}; int count; } using lib::W, {site}count;", "lib::", ""),
    explicit("remove/third-using", "namespace lib { struct W {}; int count, other; } namespace Z { using lib::W, lib::count, {site}other; }", "lib::", ""),
    explicit("remove/block-using", "namespace source { int exact; } template<class T> void use() { using {site}exact; }", "source::", ""),
    explicit("shadow/member-head", "namespace N { namespace Y { struct X {}; } namespace I { template<class Q> struct A { N::Y::X g(); }; } template<class Y> {site}X I::A<Y>::g() { return {}; } }", "N::Y::", "Y::"),
    explicit("shadow/member-template-head", "namespace N { namespace Y { struct X {}; } namespace I { template<class Q> struct A { template<class R> N::Y::X g(R); }; } template<class Y> template<class U> {site}X I::A<Y>::g(U) { return {}; } }", "N::Y::", "Y::"),
    explicit("shadow/partial-head", "namespace N { namespace Y { struct X {}; } namespace I { template<class Y, class T> struct PS; } template<class Y> struct I::PS<Y, {site}X> {}; }", "N::Y::", "Y::"),
    explicit("shadow/renamed-suffix", "namespace N { namespace Y { struct X {}; } namespace I { template<class Q> struct A { void g(N::Y::X); }; } template<class Y> void I::A<Y>::g({site}X) {} }", "N::Y::", "Y::"),
    explicit("shadow/three-renamed-heads", "namespace N { namespace Y { struct X {}; } namespace I { template<class Q> struct A { template<class R> struct B { template<class S> void g(S, N::Y::X); }; }; } template<class Y> template<class U> template<class V> void I::A<Y>::B<U>::g(V, {site}X) {} }", "N::Y::", "Y::"),
    explicit("shadow/member-initializer", "namespace N { namespace Y { constexpr int n = 1; } namespace I { template<class Q> struct A { static const int c; }; } template<class Y> const int I::A<Y>::c = {site}n; static_assert(I::A<int>::c == 1); }", "N::Y::", "Y::"),
    explicit("shadow/unqualified-class-partial", "namespace N { namespace Y { struct X {}; } template<class T, class U> struct PS { static constexpr int v = 0; }; template<class Y> struct PS<Y, {site}X> { static constexpr int v = 1; }; static_assert(PS<int, Y::X>::v == 1); }", "N::Y::", "Y::"),
    explicit("shadow/in-class-partial", "namespace N { namespace Y { struct X {}; } struct C { template<class T, class U> struct PS { static constexpr int v = 0; }; template<class Y> struct PS<Y, {site}X> { static constexpr int v = 1; }; }; static_assert(C::PS<int, Y::X>::v == 1); }", "N::Y::", "Y::"),
    explicit("shadow/unqualified-variable-partial", "namespace N { namespace Y { struct X {}; } template<class T, class U> constexpr int v = 0; template<class Y> constexpr int v<Y, {site}X> = 1; static_assert(v<int, Y::X> == 1); }", "N::Y::", "Y::"),
    explicit("root/specialization-definition", "namespace N { template<class T> int f(T); template<> int {site}f<int>(int) { return 1; } }", "", "::N::"),
    explicit("lengthen/specialization-definition", "namespace N { template<class T> int f(T); template<> int {site}f<int>(int) { return 1; } }", "", "N::"),
    explicit("root/nested-specialization-definition", "namespace N::M { template<class T> int mf(T); template<> int {site}mf<long>(long) { return 1; } }", "", "::N::M::"),
    explicit("lengthen/nested-specialization-definition", "namespace N::M { template<class T> int mf(T); template<> int {site}mf<long>(long) { return 1; } }", "", "N::M::"),
    explicit("root/inline-member-definition", "namespace N { inline namespace I { void f(); } void {site}f() {} }", "N::", "::N::"),
    explicit("lengthen/inline-member-definition", "namespace N { inline namespace I { void f(); } void {site}f() {} }", "N::", "N::I::"),
    explicit("inline-template/parent", "namespace N { inline namespace I { template<class T> int g(T); } template<class T> int {site}g(T) { return 1; } int use() { return g(0); } }", "I::", "N::"),
    explicit("inline-template/rooted-parent", "namespace N { inline namespace I { template<class T> int g(T); } template<class T> int {site}g(T) { return 1; } int use() { return g(0); } }", "I::", "::N::"),
    explicit("inline-template/global-instantiation", "namespace N { inline namespace I { template<class T> int g(T); } } template<class T> int {site}g(T) { return 1; } template int N::I::g<int>(int);", "N::I::", "N::"),
    explicit("inline-template/global-call", "namespace N { inline namespace I { template<class T> int g(T); } } template<class T> int {site}g(T) { return 1; } int use() { return N::I::g(0); }", "::N::I::", "::N::"),
    explicit("inline-template/abbreviated", "namespace N { inline namespace I { int g(auto); } int {site}g(auto) { return 1; } int use() { return g(0); } }", "I::", "N::"),
    explicit("inline-template/nested-opening", "namespace N::M { inline namespace I { template<class T> int g(T); } template<class T> int {site}g(T) { return 1; } int use() { return g(0); } }", "I::", "::N::M::"),
    explicit("inline-template/two-inline-levels", "namespace N { inline namespace I { inline namespace J { template<class T> int g(T); } } template<class T> int {site}g(T) { return 1; } int use() { return g(0); } }", "I::J::", "::N::I::"),
    explicit("inline-template/rooted-owner", "namespace N { inline namespace I { template<class T> int g(T); } template<class T> int {site}g(T) { return 1; } int use() { return g(0); } }", "I::", "::N::I::"),
    explicit("inline-variable-template/parent", "namespace N { inline namespace I { template<class T> extern int vt; } template<class T> int {site}vt = 3; int use() { return I::vt<int>; } }", "I::", "N::"),
    explicit("inline-variable-template/global-definition", "namespace N { inline namespace I { template<class T> extern int vt; } } template<class T> int {site}vt = 3; int use() { return N::I::vt<int>; }", "::N::I::", "::N::"),
    explicit("inline-variable-template/nested-opening", "namespace N::M { inline namespace I { template<class T> extern int vt; } template<class T> int {site}vt; int use() { return I::vt<int>; } }", "I::", "::N::M::"),
    explicit("inline-variable-template/two-inline-levels", "namespace N { inline namespace I { inline namespace J { template<class T> extern int vt; } } template<class T> int {site}vt = 3; int use() { return N::vt<int>; } }", "I::J::", "::N::I::"),
    explicit("inline-variable-template/outer-inline-parent", "namespace N { inline namespace I { inline namespace J { template<class T> extern int vt; } } template<class T> int {site}vt = 3; int use() { return N::vt<int>; } }", "I::J::", "::N::"),
    explicit("inline-variable-template/rooted-owner", "namespace N { inline namespace I { template<class T> extern int vt; } template<class T> int {site}vt = 3; int use() { return I::vt<int>; } }", "I::", "::N::I::"),
    explicit("inline-variable-template/own-namespace", "namespace N { inline namespace I { template<class T> extern int vt; template<class T> int {site}vt; } int use() { return I::vt<int>; } }", "", "::N::I::"),
    explicit("inline-template-redeclaration/extern-variable", "namespace N { inline namespace I { template<class T> extern int vt; } template<class T> extern int {site}vt; }", "I::", "N::"),
    explicit("inline-template-redeclaration/extern-const-before-definition", "namespace N { inline namespace I { template<class T> extern const int vt; } template<class T> extern const int {site}vt; template<class T> constexpr int I::vt = 3; int use() { return N::vt<int>; } }", "I::", "::N::"),
    explicit("inline-template-redeclaration/extern-reopened-inline", "namespace N { inline namespace I {} } namespace N::I { template<class T> extern int vt; } namespace N { template<class T> extern int {site}vt; } namespace N::I { template<class T> int vt = 3; } int use() { return N::vt<int>; }", "I::", "::N::"),
    explicit("inline-template-redeclaration/function", "namespace N { inline namespace I { template<class T> int g(T); } template<class T> int {site}g(T); template<class T> int I::g(T) { return 3; } int use() { return g(0); } }", "I::", "N::"),
    explicit("inline-template-redeclaration/function-rooted-parent", "namespace N { inline namespace I { template<class T> int g(T); } template<class T> int {site}g(T); template<class T> int I::g(T) { return 3; } int use() { return g(0); } }", "I::", "::N::"),
    explicit("inline-template-redeclaration/non-template-extern", "namespace N { inline namespace I { extern int v; } extern int {site}v; int I::v = 3; int use() { return v; } }", "I::", "::N::"),
    explicit("inline-template-redeclaration/function-own-namespace", "namespace N { template<class T> int g(T); template<class T> int {site}g(T); template<class T> int g(T) { return 3; } int use() { return g(0); } }", "N::", "::N::"),
    explicit("inline-template-redeclaration/extern-own-namespace", "namespace N { template<class T> extern int vt; template<class T> extern int {site}vt; }", "", "::N::"),
    explicit("inline-variable-specialization/global-parent", "namespace N { inline namespace I { template<class T> int vt = 0; } } template<> int {site}vt<int> = 3; int use() { return N::I::vt<int>; }", "::N::I::", "::N::"),
    explicit("inline-variable-partial/global-parent", "namespace N { inline namespace I { template<class T> int vt = 0; } } template<class T> int {site}vt<T*> = 3; int use() { return N::I::vt<int*>; }", "::N::I::", "::N::"),
    explicit("inline-friend-template/parent", "namespace N { inline namespace I { template<class T> int g(T); } struct C { private: static constexpr int secret = 3; template<class T> friend int {site}g(T); }; template<class T> int I::g(T) { return C::secret; } int use() { return I::g(0); } }", "I::", "N::"),
    explicit("inline-friend-template/unqualified", "namespace N { inline namespace I { template<class T> int g(T); struct C { private: static constexpr int secret = 3; template<class T> friend int {site}g(T); }; template<class T> int g(T) { return C::secret; } } int use() { return I::g(0); } }", "", "::N::"),
    explicit("inline-friend-template/global", "namespace N { inline namespace I { template<class T> int g(T); } } struct C { private: static constexpr int secret = 3; template<class T> friend int {site}g(T); }; template<class T> int N::I::g(T) { return C::secret; } int use() { return N::I::g(0); }", "::N::I::", "::N::"),
    explicit("inline-friend-template/nested-opening", "namespace N::M { inline namespace I { template<class T> int g(T); } struct C { private: static constexpr int secret = 3; template<class T> friend int {site}g(T); }; template<class T> int I::g(T) { return C::secret; } int use() { return I::g(0); } }", "I::", "::N::M::"),
    explicit("inline-friend-template/two-inline-levels", "namespace N { inline namespace I { inline namespace J { template<class T> int g(T); } } struct C { private: static constexpr int secret = 3; template<class T> friend int {site}g(T); }; template<class T> int I::J::g(T) { return C::secret; } int use() { return I::J::g(0); } }", "I::J::", "::N::I::"),
    explicit("inline-friend-template/rooted-owner", "namespace N { inline namespace I { template<class T> int g(T); } struct C { private: static constexpr int secret = 3; template<class T> friend int {site}g(T); }; template<class T> int I::g(T) { return C::secret; } int use() { return I::g(0); } }", "I::", "::N::I::"),
    explicit("inline-non-template-friend/parent", "namespace N { inline namespace I { int g(int); } struct C { private: static constexpr int secret = 3; friend int {site}g(int); }; int I::g(int) { return C::secret; } int use() { return I::g(0); } }", "I::", "::N::"),
    explicit("inline-friend-specialization/parent", "namespace N { inline namespace I { template<class T> int g(T); } struct C { private: static constexpr int secret = 3; friend int {site}g<int>(int); }; template<> int I::g<int>(int) { return C::secret; } int use() { return I::g(0); } }", "I::", "::N::"),
    explicit("root/plain-definition", "namespace N { int f(int); int {site}f(int) { return 1; } }", "", "::N::"),
    explicit("remove/using-enum", "namespace N { enum E { a }; using enum {site}E; }", "N::", ""),
    explicit("root/base", "namespace N { struct S {}; } struct D : {site}S {};", "N::", "::N::"),
    explicit("root/member-with-base", "namespace N { struct M {}; } struct Base {}; struct D : Base { {site}M m; };", "N::", "::N::"),
    explicit("root/function-body", "namespace N { int n; } int use() { using namespace N; return {site}n; }", "N::", "::N::"),
    explicit("lengthen/member-template-suffix", "namespace N { namespace Y { struct X {}; } template<class T> struct A { void f(Y::X); }; } template<class T> void N::A<T>::f({site}X) {}", "Y::", "::N::Y::"),
    explicit("unroot/nested-member-suffix", "namespace N { namespace Y { struct X {}; } template<class T> struct A { template<class U> struct B { template<class V> void f(V, Y::X); }; }; } template<class T> template<class U> template<class V> void N::A<T>::B<U>::f(V, {site}X) {}", "::N::Y::", "N::Y::"),
    explicit("shorten/friend-in-class-template", "namespace N { namespace Y { using X = int; } struct A { void f(Y::X); }; } template<class T> struct B { friend void N::A::f({site}X); }; template struct B<int>;", "::N::Y::", "Y::"),
    explicit("root/redeclaration", "namespace N { int f(); int f(); } int use() { return {site}f(); }", "N::", "::N::"),
    explicit("root/after-explicit-specialization", "namespace N { template<class T> int f(); template<> int f<int>() { return 1; } } int use() { return {site}f<int>(); }", "N::", "::N::"),
    explicit("root/inline-child", "namespace N { inline namespace I { int f(); } } int use() { return {site}f(); }", "N::", "::N::"),
    explicit("lengthen/alias", "namespace N { namespace A { int f(); } namespace Alias = A; int use() { return {site}f(); } }", "Alias::", "::N::A::"),
    *REDECL_CASES,
    *ENUM_CASES,
    explicit("wp4512/local-class-inline-parent", "namespace N { inline namespace I { struct CS; } struct {site}CS { static int f() { return 1; } }; } int use() { return N::I::CS::f(); }", "I::", "N::"),
    explicit("wp4512/primary-class-inline-parent", "namespace N { inline namespace I { template<class T> struct CS; } template<class T> struct {site}CS { static int f() { return 1; } }; } int use() { return N::I::CS<int>::f(); }", "I::", "N::"),
    explicit("wp4512/global-class-inline-parent", "namespace N { inline namespace I { struct CS; } } struct {site}CS { static int f() { return 1; } }; int use() { return N::I::CS::f(); }", "N::I::", "N::"),
    explicit("wp4512/member-definition-prefix", "namespace N { struct S { void m(); }; void {site}m() {} }", "S::", "N::S::"),
    explicit("wp4512/operator-definition-prefix", "namespace N { struct X {}; bool operator==(X, X); } bool {site}operator==(X, X) { return true; }", "N::", "::N::"),
    explicit("wp4512/reopen-through-inline", "namespace A { inline namespace I { struct X {}; namespace B {} } struct X {}; } namespace A::B { int use({site}X) { return 1; } }", "I::", ""),
    explicit("wp4512/reopen-direct-child", "namespace A { inline namespace I { struct X {}; namespace B {} } struct X {}; } namespace A::I::B { int use({site}X) { return 1; } }", "I::", ""),
    explicit("wp4512/reopen-within-outer", "namespace A { inline namespace I { struct X {}; namespace B {} } struct X {}; } namespace A { namespace B { int use({site}X) { return 1; } } }", "I::", ""),
    explicit("wp4512/scoped-enum-inline-parent", "namespace N { inline namespace I { enum class E : int; } enum class {site}E : int { a }; } int use(N::E) { return 1; }", "I::", "N::"),
    explicit("wp4512/unscoped-enum-inline-parent", "namespace N { inline namespace I { enum E : int; } enum {site}E : int { a }; } int use(N::E) { return 1; }", "I::", "N::"),
    explicit("wp4512/global-enum-inline-parent", "namespace N { inline namespace I { enum class E : int; } } enum class {site}E : int { a }; int use(N::E) { return 1; }", "N::I::", "N::"),
    explicit("wp4512/enum-first-inline-parent", "namespace N { inline namespace I { inline namespace J { enum class E : int; } } } enum class {site}E : int { a }; int use(N::E) { return 1; }", "N::I::J::", "N::I::"),
    explicit("wp4512/enum-second-inline-parent", "namespace N { inline namespace I { inline namespace J { enum class E : int; } } } enum class {site}E : int { a }; int use(N::E) { return 1; }", "N::I::J::", "N::"),
    explicit("wp4512/enum-inline-parent-in-nested-opening", "namespace N::M { inline namespace I { enum class E : int; } enum class {site}E : int { a }; } int use(N::M::E) { return 1; }", "I::", "N::M::"),
    explicit("wp4512/member-definition-prefix-remove", "namespace N { struct S { void m(); }; void {site}m() {} }", "N::S::", "S::"),
    explicit("wp4512/member-definition-prefix-root", "namespace N { struct S { void m(); }; } void {site}m() {}", "N::S::", "::N::S::"),
    explicit("wp4512/member-definition-prefix-unroot", "namespace N { struct S { void m(); }; } void {site}m() {}", "::N::S::", "N::S::"),
    explicit("wp4512/member-conversion-prefix", "namespace N { struct S { operator int() const; }; {site}operator int() const { return 1; } }", "S::", "N::S::"),
    explicit("wp4512/member-operator-prefix", "namespace N { struct S { S operator+(S) const; }; } auto {site}operator+(S) const -> S { return {}; }", "N::S::", "::N::S::"),
    explicit("wp4512/member-operator-prefix-glues", "namespace N { struct S { S operator+(S) const; }; } N::S {site}operator+(S) const { return {}; }", "N::S::", "::N::S::"),
    explicit("wp4512/static-member-prefix", "namespace N { struct S { static int i; }; int {site}i = 1; }", "N::S::", "S::"),
    explicit("wp4512/member-template-prefix", "namespace N { struct S { template<class T> void f(T); }; template<class T> void {site}f(T) {} }", "S::", "N::S::"),
    explicit("wp4512/member-class-template-prefix", "namespace N { template<class T> struct S { template<class U> void f(U); }; template<class T> template<class U> void {site}f(U) {} }", "S<T>::", "N::S<T>::"),
    explicit("wp4512/member-class-definition-prefix", "namespace N { struct S { struct C; }; struct {site}C {}; }", "S::", "N::S::"),
    explicit("wp4512/operator-definition-prefix-unroot", "namespace N { struct X {}; bool operator==(X, X); } bool {site}operator==(X, X) { return true; }", "::N::", "N::"),
    explicit("wp4512/member-definition-different-class", "namespace N { struct S { void f(); }; } namespace M { struct S { void f(); }; } void {site}f() {}", "N::S::", "M::S::"),
    explicit("wp4512/operator-definition-different-namespace", "namespace N { struct X {}; bool operator==(X, X); } namespace M { using N::X; bool operator==(X, X); } bool {site}operator==(X, X) { return true; }", "N::", "M::"),
    explicit("wp4512/literal-operator-prefix", 'namespace N { int operator""_demo(unsigned long long); } int {site}operator""_demo(unsigned long long) { return 1; }', "N::", "::N::"),
    explicit("wp4512/member-ctor-prefix", "namespace N { struct S { S(); }; {site}S() {} }", "S::", "N::S::"),
    explicit("wp4512/member-dtor-prefix", "namespace N { struct S { ~S(); }; {site}~S() {} }", "S::", "N::S::"),
    explicit("wp4512/member-class-root-disallowed", "namespace N { struct S { struct C; }; } struct {site}C {};", "N::S::", "::N::S::"),
    explicit("wp4512/nested-member-prefix", "namespace N { struct A { struct B { void f(); }; }; } void {site}f() {}", "N::A::B::", "::N::A::B::"),
    explicit("wp4512/member-friend-prefix", "namespace N { inline namespace I { struct S { void f(); }; } } struct C { static int p() { return 1; } friend void {site}f(); }; void N::I::S::f() { C::p(); }", "N::I::S::", "N::S::"),
    explicit("wp4512/enum-own-namespace", "namespace N { enum class E : int; enum class {site}E : int { a }; } int use(N::E) { return 1; }", "", "N::"),
    explicit("wp4512/nonmember-friend-removes-qualification", "namespace N { inline namespace I { void f(); } struct C { friend void {site}f(); }; }", "I::", ""),
    explicit("wp4512/friend-template-inline-parent", "namespace N { inline namespace I { template<class T> void g(T); } } struct C { static int p() { return 1; } template<class T> friend void {site}g(T); }; template<class T> void N::I::g(T) { C::p(); } template void N::I::g<int>(int);", "N::I::", "N::"),
    explicit("wp4512/friend-template-rooted-inline-parent", "namespace N { inline namespace I { template<class T> void g(T); } } struct C { static int p() { return 1; } template<class T> friend void {site}g(T); }; template<class T> void N::I::g(T) { C::p(); } template void N::I::g<int>(int);", "N::I::", "::N::"),
]


def evaluate(case):
    label, source, qualifier, *replacement = case
    replacement = replacement[0] if replacement else "Y::"
    edited = source.replace(SITE + qualifier, SITE + replacement, 1)
    divergences = []
    with tempfile.TemporaryDirectory(prefix="kiln-scope-") as d:
        original_file = Path(d) / "before.cpp"
        edited_file = Path(d) / "after.cpp"
        original_file.write_text(source)
        edited_file.write_text(edited)
        for compiler, command in COMP.items():
            baseline = compile_and_symbols(original_file, command)
            if baseline is None:
                return label, "skip", source, qualifier, replacement
            actual = compile_and_symbols(edited_file, command)
            if actual != baseline:
                divergences.append(compiler)
    return label, ",".join(divergences) or "stable", source, qualifier, replacement

def main(path):
    cases = [
        *(nonfriend(case, world, outer)
          for case in NF for world in ("n_only", "lexical", "nominated", "same") for outer in (False, True)),
        *(friend(case, world)
          for case in FR for world in ("n_only", "l_only", "lexical", "nominated", "same")),
        *EDIT_CASES,
    ]
    skipped = 0
    with ThreadPoolExecutor(3) as pool, Path(path).open("w") as output:
        for label, verdict, source, before, after in pool.map(evaluate, filter(None, cases)):
            if verdict == "skip":
                skipped += 1
                continue
            edit = f" {after or '-'}" if after != "Y::" else ""
            output.write(f"// case {label} {verdict} {before or '-'}{edit}\n{source}")
    if skipped != 40:
        raise RuntimeError(f"Expected 40 rejected baselines, got {skipped}")
    print(f"Skipped {skipped} baselines rejected by at least one compiler")

if __name__ == "__main__":
    main(sys.argv[1])
