#!/usr/bin/env python3
"""Route matrix for template arguments that designate a templated entity
(spec/sema-templates.md §3.2): every way such an
argument reaches a template-id, one translation unit per row, compiled by
clang 19 and 22 (the oracle) and by each kiln binary given as name=path.
A row passes when kiln declares the same `sink` symbols as clang 22, or,
for a row that is kiln's own decision, a `sink` per instantiation.

usage: gen-templated-entity-argument-matrix.py [--only REGEX] [-v] name=path ...
       gen-templated-entity-argument-matrix.py --emit DIR      (writes the rows as corpus tests)
"""
import os
import re
import subprocess
import sys
import tempfile

OUT = tempfile.mkdtemp(prefix="templated-entity-argument-matrix-")

# name: (parameter declaration, arguments)
PARAMS = {
    "R": ("int &", "s"),
    "RC": ("const int &", "cs"),
    "P": ("int *", "&s"),
    "Parr": ("int *", "arr"),
    "AV": ("auto", "&s"),
    "AVarr": ("auto", "arr"),
    "AVR": ("auto &", "s"),
    "DA": ("decltype(auto)", "(s)"),
    "DAarr": ("decltype(auto)", "arr"),
    "RP": ("int &...", "s, s2"),
    "AVP": ("auto...", "&s, arr"),
}


def base(p):
    return {"Parr": "P", "AVarr": "AV", "DAarr": "DA"}.get(p, p)


def sinks(member):
    """The four sink templates of each parameter kind; `member` puts them
    in a class (static members)."""
    st = "static " if member else ""
    inl = "static inline " if member else ""
    out = []
    for p, (decl, _) in PARAMS.items():
        if base(p) != p:
            continue
        pack = decl.endswith("...")
        d = decl[:-3] if pack else decl
        v = "v..." if pack else "v"
        dv = f"{d}...v" if pack else f"{d}v" if d.endswith(("&", "*")) else f"{d} v"
        out.append(f"template <{decl}> struct {p} {{ static void *sink(); }};")
        out.append(f"template <{dv}> using a{p} = {p}<{v}>;")
        out.append(f"template <{decl}> {inl}char sinkv_{p} = 0;")
        out.append(f"template <{decl}> {st}void *sinkf_{p}() {{ return nullptr; }}")
    return "\n".join(out)


PRE = sinks(False) + "\ntemplate <int> struct V { static void *sink(); };\n"
PRE_H = "struct H {\n" + sinks(True) + "\n};\n"

LOCALS = "static int s; static int s2; static const int cs = 1; static int arr[2];"
FN = "template <class T> void *c() { %s return (void *)(USE); }\nvoid *u1 = c<int>(); void *u2 = c<long>();\n" % LOCALS
CLS = """template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(USE); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
"""
CLS_IN = """template <class T> struct C { static const int cs = 1;
  static void *c() { return (void *)(USE); } };
template <class T> const int C<T>::cs;
void *u1 = C<int>::c(); void *u2 = C<long>::c();
"""
DEPM = "template <class T, class M> void *c() { %s return (void *)(USE); }\nvoid *u1 = c<int, H>(); void *u2 = c<long, H>();\n" % LOCALS


def use(kind, p, args, q=""):
    b = base(p)
    if kind == "class":
        return f"{q}{b}<{args}>::sink()"
    if kind == "alias":
        return f"{q}a{b}<{args}>::sink()"
    if kind == "var":
        return f"&{q}sinkv_{b}<{args}>"
    return f"{q}sinkf_{b}<{args}>()"


CASES = []  # (id, source, expect)


def add(cid, src, expect="clang"):
    CASES.append((cid, src, expect))


for kind in ("class", "alias", "var", "fn"):
    # clang shares one specialization for a function template's explicit
    # argument that is not written with `&` (kiln: one per specialization).
    for p, (decl, args) in PARAMS.items():
        exp = "perspec" if kind == "fn" else "clang"
        add(f"local.{kind}.{p}", PRE + FN.replace("USE", use(kind, p, args)), exp)
        add(f"member.{kind}.{p}", PRE + CLS.replace("USE", use(kind, p, args)), "clang")
        add(f"depname.{kind}.{p}", PRE_H + DEPM.replace("USE", use(kind, p, args, "M::template ")), "clang")
    # a const static member initialized in the class (not value-dependent)
    add(f"member_inclass.{kind}.RC", PRE + CLS_IN.replace("USE", use(kind, "RC", "cs")), "perspec" if kind == "fn" else "clang")
for p, (decl, args) in PARAMS.items():
    for kind in ("class", "alias"):
        t = base(p) if kind == "class" else "a" + base(p)
        src = (
            PRE
            + "template <class T, template <%s> class TT> void *c() { %s return (void *)(TT<%s>::sink()); }\n" % (decl, LOCALS, args)
            + f"void *u1 = c<int, {t}>(); void *u2 = c<long, {t}>();\n"
        )
        add(f"ttp.{kind}.{p}", src)


def fn(body, pre="", locals_=LOCALS, expect="clang", cid=None):
    src = PRE + pre + "template <class T> void *c() { %s %s }\nvoid *u1 = c<int>(); void *u2 = c<long>();\n" % (locals_, body)
    add(cid, src, expect)


# --- routes inside the enclosing template --------------------------------
fn("auto l = [](auto) { return R<s>::sink(); }; return l(0);", cid="nest.generic_lambda.R")
fn("auto l = [](auto) { return P<&s>::sink(); }; return l(0);", cid="nest.generic_lambda.P")
fn("auto l = [] { return R<s>::sink(); }; return l();", cid="nest.lambda.R")
fn("auto l = [](auto) { static int in; return R<in>::sink(); }; return l(0);", cid="nest.generic_lambda_own.R")
fn("auto l = [](auto) { return [](auto) { return RC<cs>::sink(); }(0); }; return l(0);", cid="nest.lambda_in_lambda.RC")
fn("struct L { static void *g() { return R<s>::sink(); } }; return L::g();", cid="nest.local_class.R")
fn("struct L { static void *g() { return AV<arr>::sink(); } }; return L::g();", cid="nest.local_class.AVarr")
fn("struct L { static void *g() { static int in; return R<in>::sink(); } }; return L::g();", cid="nest.local_class_own.R")
fn("struct L : R<s> {}; return L::sink();", cid="nest.local_class_base.R")
fn("struct L { void *p = R<s>::sink(); }; return L().p;", cid="nest.local_class_nsdmi.R")
add(
    "nest.member_template.R",
    PRE
    + "template <class T> struct C { template <class U> static void *c() { static int s; return R<s>::sink(); } };\n"
    + "void *u1 = C<int>::c<int>(); void *u2 = C<long>::c<int>(); void *u3 = C<int>::c<long>();\n",
)
add(
    "nest.member_of_member.RC",
    PRE
    + "template <class T> struct C { static const int cs; template <class U> struct I { static void *c() { return RC<cs>::sink(); } }; };\n"
    + "template <class T> const int C<T>::cs = 1;\nvoid *u1 = C<int>::I<int>::c(); void *u2 = C<long>::I<int>::c();\n",
)
add("member.qualified.R", PRE + CLS.replace("USE", "R<C::s>::sink()"))
add("member.qualified_dep.R", PRE + CLS.replace("USE", "R<C<T>::s>::sink()"))
add("member.addr_qualified.P", PRE + CLS.replace("USE", "P<&C::s>::sink()"))

# --- type-only and unevaluated routes ------------------------------------
fn("typedef R<s> U; return U::sink();", cid="type.typedef.R")
fn("using U = P<arr>; return U::sink();", cid="type.using.Parr")
fn("return static_cast<decltype(R<s>::sink())>(R<s>::sink());", cid="type.decltype.R")
fn("R<s> *p = nullptr; return p->sink();", cid="type.var_of_type.R")
fn("return sizeof(R<s>) ? R<s>::sink() : nullptr;", cid="type.sizeof.R")
fn("auto l = []() -> RC<cs> * { return nullptr; }; return l()->sink();", cid="type.trailing_return.RC")
fn(
    "return W<R<s>>::sink();",
    pre="template <class U> struct W { static void *sink() { return U::sink(); } };\n",
    cid="type.as_type_arg.R",
)
fn(
    "return W<AV<arr>>::sink();",
    pre="template <class U> struct W { static void *sink() { return U::sink(); } };\n",
    cid="type.as_type_arg.AVarr",
)
fn(
    "return TW<R, s>::sink();",
    pre="template <template <int &> class TT, int &r> struct TW { static void *sink() { return TT<r>::sink(); } };\n",
    cid="type.ttp_and_ref.R",
)
fn("if constexpr (requires { typename R<s>; R<s>::sink(); }) return R<s>::sink(); return nullptr;", cid="type.requires_expr.R")
fn(
    "static_assert(CR<s>); if constexpr (CR<s>) return R<s>::sink(); return nullptr;",
    pre="template <int &r> concept CR = sizeof(R<r>) > 0;\n",
    cid="type.concept_id.R",
)
fn(
    "return k<s>(0);",
    pre="template <class U, int &r> concept CT = sizeof(R<r>) > 0;\ntemplate <int &r> void *k(CT<r> auto) { return R<r>::sink(); }\n",
    # an explicit argument of a function template (see the fn column)
    expect="perspec",
    cid="type.constrained_fn.R",
)
fn("int n[&s ? 1 : 2]; return sizeof(n) == sizeof(int) ? R<s>::sink() : nullptr;", cid="type.array_bound.R")
fn("return new R<s>, R<s>::sink();", cid="type.new.R")

# --- template machinery routes -------------------------------------------
fn(
    "return Q<int, s>::sink();",
    pre="template <class U, int &r> struct Q; template <int &r> struct Q<int, r> { static void *sink(); };\n",
    cid="mach.partial_spec.R",
)
fn(
    "return Q<P<arr>>::sink();",
    pre="template <class U> struct Q; template <int *p> struct Q<P<p>> { static void *sink() { return P<p>::sink(); } };\n",
    cid="mach.partial_spec_deduced.Parr",
)
fn(
    "return sinkv_Q<int, s>;",
    pre="template <class U, int &r> void *sinkv_Q = nullptr; template <int &r> void *sinkv_Q<int, r> = &r;\n",
    cid="mach.var_partial_spec.R",
)
fn(
    "return D2<s>::sink();",
    pre="template <int &r, class U = R<r>> struct D2 { static void *sink() { return U::sink(); } };\n",
    cid="mach.later_default.R",
)
fn(
    "return D3<int, cs>::sink();",
    pre="template <class U, U v> struct D3 { static void *sink(); };\n",
    cid="ctl.value.type_from_prior",
)
fn(
    "return D3<const int &, cs>::sink();",
    pre="template <class U, U v> struct D3 { static void *sink(); };\n",
    cid="mach.type_from_prior.RC",
)
fn("return V<s>::sink();", expect="error", cid="ctl.not_constant.V.neg")
add("ctl.not_constant_uninstantiated.V.neg", PRE + "template <class T> void *c() { static int s; return V<s>::sink(); }\n", "error")
add("ctl.bad_type_uninstantiated.R.neg", PRE + "template <class T> void *c() { static long s; return R<s>::sink(); }\n", "error")
add("ctl.bad_type_uninstantiated.P.neg", PRE + "template <class T> void *c() { static long s; return P<&s>::sink(); }\n", "error")
fn(
    "return D3<int &, s>::sink();",
    pre="template <class U, U v> struct D3 { static void *sink(); };\n",
    cid="mach.type_from_prior.R",
    locals_="static int s;",
)
fn(
    "return D4<T, s>::sink();",
    pre="template <class U, int &r> struct D4 { static void *sink(); };\n",
    cid="mach.with_dependent_arg.R",
)
fn(
    "return D4<T, cs>::sink();",
    pre="template <class U, const int &r> struct D4 { static void *sink(); };\n",
    cid="mach.with_dependent_arg.RC",
)
fn(
    "K k{(R<s> *)nullptr}; return k.sink();",
    pre="template <int &r> struct K { K(R<r> *) {} static void *sink(); };\n",
    cid="mach.ctad.R",
)
fn(
    "return ded((P<arr> *)nullptr);",
    pre="template <int *p> void *ded(P<p> *) { return P<p>::sink(); }\n",
    cid="mach.deduced_from_call.Parr",
)
fn(
    "return ded(s);",
    pre="template <class U> void *ded(U &u) { return R<u>::sink(); }\n",
    expect="error",
    cid="mach.fn_param_not_constant.neg",
)
fn(
    "return O().template mf<s>();",
    pre="struct O { template <int &r> void *mf() { return R<r>::sink(); } };\n",
    expect="perspec",
    cid="mach.member_call_explicit.R",
)
fn(
    "return sinkf_ov<s>();",
    pre="template <int &r> void *sinkf_ov() { return &r; } template <class U> void *sinkf_ov() { return nullptr; }\n",
    expect="perspec",
    cid="mach.overloaded_fn.R",
)
fn(
    "return sinkf_ov<cs>();",
    pre="template <const int &r> void *sinkf_ov(int = 0) { return (void *)&r; } template <class U> void *sinkf_ov() { return nullptr; }\n",
    expect="perspec",
    cid="mach.overloaded_fn.RC",
)
fn(
    "return sinkf_ov<s>();",
    pre="template <class U> void *sinkf_ov() { return nullptr; } template <int &r> void *sinkf_ov() { return &r; }\n",
    expect="perspec",
    cid="mach.overloaded_fn_rev.R",
)
fn(
    "return sinkf_ov<cs>();",
    pre="template <class U> void *sinkf_ov() { return nullptr; } template <const int &r> void *sinkf_ov(int = 0) { return (void *)&r; }\n",
    expect="perspec",
    cid="mach.overloaded_fn_rev.RC",
)
fn(
    "return O().template mf<cs>();",
    pre="struct O { template <const int &r> void *mf() { return RC<r>::sink(); } };\n",
    expect="perspec",
    cid="mach.member_call_explicit.RC",
)
fn(
    "return O::smf<cs>();",
    pre="struct O { template <const int &r> static void *smf() { return RC<r>::sink(); } };\n",
    expect="perspec",
    cid="mach.static_member_call_explicit.RC",
)
fn(
    "return &sinkf_R<s> ? R<s>::sink() : nullptr;",
    cid="mach.fn_address.R",
)
fn(
    "return adlf<s>(N::A());",
    pre="namespace N { struct A {}; template <int &r> void *adlf(A) { return R<r>::sink(); } }\n",
    expect="perspec",
    cid="mach.adl_only_fn.R",
)
fn(
    "return adlf<cs>(N::A());",
    pre="namespace N { struct A {}; template <const int &r> void *adlf(A) { return RC<r>::sink(); } }\n",
    expect="perspec",
    cid="mach.adl_only_fn.RC",
)
fn(
    "void *(*p)() = &sinkf_R<s>; return p();",
    expect="perspec",
    cid="mach.fn_address_init.R",
)
fn(
    "void *(*p)() = O::smf<cs>; return p();",
    pre="struct O { template <const int &r> static void *smf() { return RC<r>::sink(); } };\n",
    expect="perspec",
    cid="mach.static_member_address.RC",
)
fn(
    "return O() + 1 ? O().operator+ <s>(1) : nullptr;",
    pre="struct O { template <int &r> void *operator+(int) { return R<r>::sink(); } void *operator+(long) { return this; } };\n",
    expect="perspec",
    cid="mach.operator_template_id.R",
)
add(
    "mach.implicit_member_call.R",
    PRE + """template <class T> struct C { static int s;
  template <int &r> static void *mf() { return R<r>::sink(); }
  template <int &r> void *nf() { return R<r>::sink(); }
  static void *c() { return mf<s>(); }
  void *d() { return nf<s>(); } };
template <class T> int C<T>::s;
void *u1 = C<int>::c(); void *u2 = C<long>::c(); void *u3 = C<int>().d(); void *u4 = C<long>().d();
""",
)
add(
    "mach.base_member_call.R",
    PRE + """struct B { template <int &r> static void *mf() { return R<r>::sink(); } template <int &r> void *nf() { return R<r>::sink(); } };
template <class T> struct C : B { static int s;
  static void *c() { return mf<s>(); }
  void *d() { return this->nf<s>(); } };
template <class T> int C<T>::s;
void *u1 = C<int>::c(); void *u2 = C<long>::c(); void *u3 = C<int>().d(); void *u4 = C<long>().d();
""",
)
fn(
    "return AA<s>::sink();",
    pre="template <int &r> using A1 = R<r>; template <int &r> using AA = A1<r>;\n",
    cid="mach.alias_of_alias.R",
)
fn(
    "return ATT<R, s>::sink();",
    pre="template <template <int &> class TT, int &r> using ATT = TT<r>;\n",
    cid="mach.alias_with_ttp.R",
)
fn(
    "return AX<s>::sink();",
    pre="template <int &r> using AX = P<&r>;\n",
    cid="mach.alias_takes_addr.P",
)
add(
    "mach.pack_expansion.RP",
    PRE
    + "template <int &...r> void *c2() { return RP<r...>::sink(); }\n"
    + "template <class T> void *c() { static int s; static int s2; return c2<s, s2>(); }\nvoid *u1 = c<int>(); void *u2 = c<long>();\n",
    "perspec",
)
add(
    "mach.pack_of_types.AVP",
    PRE
    + "template <class... Ts> void *c() { static int s; return AVP<&s, sizeof(Ts)...>::sink(); }\nvoid *u1 = c<int>(); void *u2 = c<long>();\n",
)
add(
    "mach.ttp_reformed.R",
    PRE
    + "template <template <int &> class TT> struct Hold { template <class T> static void *c() { static int s; return TT<s>::sink(); } };\n"
    + "void *u1 = Hold<R>::c<int>(); void *u2 = Hold<R>::c<long>(); void *u3 = Hold<aR>::c<int>();\n",
)

# --- what the argument is -------------------------------------------------
fn("static constexpr int *p = &s; return P<p>::sink();", cid="arg.constexpr_ptr.P")
fn("static constexpr int *p = arr; return P<p>::sink();", cid="arg.constexpr_ptr_decay.P")
fn("static constexpr int &rr = s; return R<rr>::sink();", cid="arg.constexpr_ref.R")
fn("static int &rr = s; return R<rr>::sink();", cid="arg.ref_var.R")
fn("return R<arr[1]>::sink();", expect="perspec", cid="arg.subobject_elem.R")
fn("static struct St { int a, b; } st; return R<st.b>::sink();", cid="arg.subobject_member_local_type.R")
fn("static St st; return R<st.b>::sink();", pre="struct St { int a, b; };\n", expect="perspec", cid="arg.subobject_member.R")
fn("static const St st{1, 2}; return RC<st.b>::sink();", pre="struct St { int a, b; };\n", expect="perspec", cid="arg.subobject_member.RC")
fn("return P<&arr[1]>::sink();", cid="arg.subobject_elem_addr.P")
fn("return P<arr + 1>::sink();", expect="perspec", cid="arg.subobject_arith.P")
fn("return AV<arr + 1>::sink();", expect="perspec", cid="arg.subobject_arith.AV")
fn(
    "return XS<S{&s}>::sink();",
    pre="struct S { int *p; }; template <S> struct XS { static void *sink(); };\n",
    cid="arg.class_value_addr.S",
)
fn(
    "return XS<S{arr}>::sink();",
    pre="struct S { int *p; }; template <S> struct XS { static void *sink(); };\n",
    expect="perspec",
    cid="arg.class_value_decay.S",
)
fn(
    "return P<id(&s)>::sink();",
    pre="constexpr int *id(int *p) { return p; }\n",
    cid="arg.through_call_addr.P",
)
fn(
    "return P<id(arr)>::sink();",
    pre="constexpr int *id(int *p) { return p; }\n",
    cid="arg.through_call_decay.P",
)
add(
    "arg.through_member_call.P",
    PRE
    + "template <class T> struct C { static int s; static constexpr int *addr() { return &s; }\n"
    + "  static void *c() { return P<addr()>::sink(); } };\ntemplate <class T> int C<T>::s;\n"
    + "void *u1 = C<int>::c(); void *u2 = C<long>::c();\n",
)
fn("return R<(s)>::sink();", cid="arg.paren.R")
fn("return P<(&s)>::sink();", cid="arg.paren_addr.P")
fn("return P<&(s)>::sink();", cid="arg.addr_paren.P")
fn("extern int e; return R<e>::sink();", pre="int e;\n", cid="arg.local_extern.R")
fn("extern int e; return P<&e>::sink();", pre="int e;\n", cid="arg.local_extern.P")
fn("return R<g>::sink();", pre="int g;\n", cid="arg.global_control.R")
fn("static thread_local int t; return P<&t>::sink();", expect="error", cid="arg.thread_local.P.neg")
fn("static thread_local int t; return R<t>::sink();", expect="error", cid="arg.thread_local.R.neg")
add(
    "arg.static_member_fn.PF",
    "template <void (*)()> struct PF { static void *sink(); };\n"
    "template <class T> struct C { static void sf(); static void *c() { return PF<sf>::sink(); } };\n"
    "void *u1 = C<int>::c(); void *u2 = C<long>::c();\n",
)
add(
    "arg.static_member_fn_addr.PF",
    "template <void (*)()> struct PF { static void *sink(); };\n"
    "template <class T> struct C { static void sf(); static void *c() { return PF<&sf>::sink(); } };\n"
    "void *u1 = C<int>::c(); void *u2 = C<long>::c();\n",
)
add(
    "arg.static_member_fn.RF",
    "template <void (&)()> struct RF { static void *sink(); };\n"
    "template <class T> struct C { static void sf(); static void *c() { return RF<sf>::sink(); } };\n"
    "void *u1 = C<int>::c(); void *u2 = C<long>::c();\n",
)
add(
    "arg.static_member_fn.AV",
    PRE
    + "template <class T> struct C { static void sf(); static void *c() { return AV<sf>::sink(); } };\n"
    "void *u1 = C<int>::c(); void *u2 = C<long>::c();\n",
)
add(
    "arg.member_fn_ptr.MF",
    "template <class T> struct C { void mf(); static void *c(); };\n"
    "template <auto> struct MF { static void *sink(); };\n"
    "template <class T> void *C<T>::c() { return MF<&C::mf>::sink(); }\n"
    "void *u1 = C<int>::c(); void *u2 = C<long>::c();\n",
)
fn(
    "struct L { static void lf() {} }; return PF<L::lf>::sink();",
    pre="template <void (*)()> struct PF { static void *sink(); };\n",
    cid="arg.local_class_fn.PF",
)
fn(
    "struct L { static void lf() {} }; return PF<&L::lf>::sink();",
    pre="template <void (*)()> struct PF { static void *sink(); };\n",
    cid="arg.local_class_fn_addr.PF",
)

# --- by-value controls: one value in every specialization ------------------
fn("static constexpr int N = 3; return V<N>::sink();", cid="ctl.value.constexpr")
fn("return V<cs>::sink();", cid="ctl.value.const")
fn("static constexpr int N = 3; return AV<N>::sink();", cid="ctl.value.auto")
fn("static constexpr int N = 3; return DA<N>::sink();", cid="ctl.value.decltype_auto")
fn("static constexpr int N = 3; return aAV<N>::sink();", cid="ctl.value.alias_auto")
add("ctl.value.member_const", PRE + CLS_IN.replace("USE", "V<cs>::sink()"))
# [temp.dep.constexpr]/2: a static data member not initialized in the class
# is value-dependent (a separate gap, in every revision).
add("gap.value.member_const_out_of_class", PRE + CLS.replace("USE", "V<cs>::sink()"))
fn(
    "static constexpr int N = 3; V<N> *p = (V<3> *)nullptr; return same(p, (V<3> *)nullptr);",
    pre="template <class U> void *same(U *, U *) { return U::sink(); }\n",
    cid="ctl.value.same_type_in_definition",
)
add(
    "ctl.value.declaration_matching",
    PRE
    + "template <class T> struct C { static constexpr int N = 3; static V<N> *c(); };\n"
    + "template <class T> V<3> *C<T>::c() { return (V<3> *)V<N>::sink(); }\n"
    + "void *u1 = C<int>::c(); void *u2 = C<long>::c();\n",
)
add(
    "mach.declaration_matching.R",
    PRE
    + "template <class T> struct C { static int s; static R<s> *c(); auto d() -> R<s> *; static P<&s> *e(); };\n"
    + "template <class T> int C<T>::s;\n"
    + "template <class T> R<C<T>::s> *C<T>::c() { return (R<C<T>::s> *)R<s>::sink(); }\n"
    + "template <class T> auto C<T>::d() -> R<s> * { return (R<C::s> *)R<s>::sink(); }\n"
    + "template <class T> P<&C<T>::s> *C<T>::e() { return (P<&s> *)P<&s>::sink(); }\n"
    + "void *u1 = C<int>::c(); void *u2 = C<long>::c(); void *u3 = C<int>::e(); void *u4 = C<long>::e();\n",
)
fn("return RC<3>::sink();", expect="error", cid="ctl.temporary.RC.neg")
fn("int a = 0; return R<a>::sink();", expect="error", cid="ctl.automatic.R.neg")


HEAD = """// Route matrix for template arguments that designate a templated entity
// ([temp.dep.temp]/3, [temp.dep.constexpr]/5): every way such an argument
// reaches a template-id (rows; one namespace each, named in `main`) for a
// class, alias, variable and function template with a reference, pointer,
// `auto`, `decltype(auto)` and pack parameter. Each `sink` is one object
// per specialization, so two instantiations of the enclosing template
// name different specializations exactly when their results differ.
"""


def identity(text):
    """The sinks defined, each returning an object of its specialization."""
    text = text.replace("static void *sink();", "static void *sink() { static char c; return &c; }")
    return re.sub(r"(void \*sinkf_\w+\(\)) \{ return nullptr; \}", r"\1 { static char c; return &c; }", text)


def body(src):
    for pre in (PRE, PRE_H):
        if src.startswith(pre):
            return src[len(pre):]
    return src


def checks(ns, src):
    """The relations a row checks: its results in pairs."""
    us = re.findall(r"void \*(u\d) =", src)
    pairs = [("u1", "u2")]
    if "u4" in us:
        pairs.append(("u3", "u4"))
    elif "u3" in us:
        pairs += [("u1", "u3"), ("u2", "u3")]
    return [f"{ns}::{a} != {ns}::{b}" for a, b in pairs]


def emit_tu(rows, main_of=None):
    out = [identity(PRE), identity(PRE_H)]
    for i, (cid, src, _) in enumerate(rows):
        out.append(f"namespace r{i} {{ // {cid}\n{identity(body(src))}}}")
    text = "\n".join(out) + "\n"
    if main_of is not None:
        text += main_of(rows)
    return text


def probe_main(rows):
    lines = ["int main() {"]
    for i, (cid, src, _) in enumerate(rows):
        for c in checks(f"r{i}", src):
            lines.append(f'  std::printf("%d", {c});')
    lines.append("}\n")
    return "\n".join(lines)


def emit(dirname):
    """Writes the matrix as corpus tests into `dirname`."""
    os.makedirs(dirname, exist_ok=True)
    agree = [c for c in CASES if c[2] == "clang" and not c[0].startswith("gap.")]
    own = [c for c in CASES if c[2] == "perspec"]
    # What clang answers for each relation of the rows it decides.
    probe = os.path.join(dirname, "probe.cpp")
    with open(probe, "w") as f:
        f.write("#include <cstdio>\n" + emit_tu(agree, probe_main))
    exe = os.path.join(dirname, "probe.out")
    answers = {}
    for cc in ("clang++-19", "clang++-22"):
        subprocess.run([cc, "-std=c++20", "-w", probe, "-o", exe], check=True)
        answers[cc] = subprocess.run([exe], capture_output=True, text=True, check=True).stdout
    assert answers["clang++-19"] == answers["clang++-22"], "the oracles disagree"
    bits = iter(answers["clang++-22"])

    def final_main(expected):
        def gen(rows):
            lines = [
                "static int failed;",
                'static void row(const char *name, bool distinct, bool expected) {',
                '  if (distinct != expected) { std::printf("%s\\n", name); ++failed; }',
                "}",
                "int main() {",
            ]
            for i, (cid, src, _) in enumerate(rows):
                for c in checks(f"r{i}", src):
                    lines.append(f'  row("{cid}", {c}, {expected()});')
            lines.append('  std::printf("%d\\n", failed);')
            lines.append("}\n")
            return "\n".join(lines)
        return gen

    with open(os.path.join(dirname, "templated-entity-argument-matrix-run.cpp"), "w") as f:
        f.write(HEAD)
        f.write("// These rows agree with clang 19 and 22 (the same symbols too:\n// tests/mangle/templated_entity_template_arguments.cpp).\n")
        f.write("//@ expect: run\n//@ std: c++20\n//@ strict-diags\n//@ args: -w\n//@ stdout: 0\n#include <cstdio>\n")
        f.write(emit_tu(agree, final_main(lambda: "true" if next(bits) == "1" else "false")))
    with open(os.path.join(dirname, "templated-entity-argument-matrix-per-specialization-run.cpp"), "w") as f:
        f.write(HEAD)
        f.write(
            "// These rows are one specialization per instantiation in kiln and one\n"
            "// for all in clang 19 and 22: an explicit argument of a function\n"
            "// template, a subobject, pointer arithmetic, a class value holding a\n"
            "// decayed array.\n"
        )
        f.write("//@ expect: run\n//@ std: c++20\n//@ strict-diags\n//@ args: -w\n//@ oracle: none\n")
        f.write("//@ xfail(clang): one specialization for every instantiation of the enclosing template\n")
        f.write("//@ stdout: 0\n#include <cstdio>\n")
        f.write(emit_tu(own, final_main(lambda: "true")))
    with open(os.path.join(dirname, "templated_entity_template_arguments.cpp"), "w") as f:
        f.write(HEAD + "// The rows clang decides the same way: its symbols are the oracle.\n")
        f.write(emit_tu(agree))
    os.remove(probe)
    os.remove(exe)
    print(len(agree), "rows agree with clang,", len(own), "are kiln's own decision")


def syms(text):
    return sorted(set(m for m in re.findall(r"@(_Z[A-Za-z0-9_.$]*)", text) if "sink" in m))


def run(cmd, src):
    try:
        p = subprocess.run(cmd + ["-std=c++20", "-w", "-S", "-emit-llvm", "-o", "-", src], capture_output=True, text=True, timeout=120)
    except subprocess.TimeoutExpired:
        return ("TIMEOUT", [], "")
    err = p.stderr
    if "internal compiler error" in err or "panicked" in err:
        return ("ICE", [], err)
    if p.returncode != 0:
        return ("ERR", [], err)
    return ("ok", syms(p.stdout), err)


PATTERN = re.compile(r"ZZ1cvE|ZZ1cIT_|N1C[0-9]|N1CIT_")


def verdict(expect, k, c22):
    st, ks, _ = k
    cst, cs, _ = c22
    if expect == "error":
        return "ok" if st == "ERR" else ("ICE" if st == "ICE" else "ACCEPTS")
    if st != "ok":
        return st
    if expect == "clang":
        if cst != "ok":
            return "?clang-" + cst
        if ks == cs:
            return "ok"
        if len(ks) < len(cs) or any(PATTERN.search(s) for s in ks):
            return "SHARED"
        return "DIFF"
    # per specialization, whatever clang does
    if any(PATTERN.search(s) for s in ks) or len(ks) < 2:
        return "SHARED"
    return "ok"


def main():
    args = sys.argv[1:]
    if args and args[0] == "--emit":
        return emit(args[1])
    only = None
    if args and args[0] == "--only":
        only = re.compile(args[1])
        args = args[2:]
    verbose = False
    if args and args[0] == "-v":
        verbose = True
        args = args[1:]
    kilns = [a.split("=", 1) for a in args]
    os.makedirs(OUT, exist_ok=True)
    tally = {n: {} for n, _ in kilns}
    bad = {n: [] for n, _ in kilns}
    print("case".ljust(40), "c19=22", *[n.ljust(8) for n, _ in kilns])
    for cid, src, expect in CASES:
        if only and not only.search(cid):
            continue
        path = os.path.join(OUT, cid + ".cpp")
        with open(path, "w") as f:
            f.write(src)
        c19 = run(["clang++-19"], path)
        c22 = run(["clang++-22"], path)
        agree = "yes" if (c19[0], c19[1]) == (c22[0], c22[1]) else "NO"
        if expect == "error":
            agree += "" if c22[0] == "ERR" else "!acc"
        elif c22[0] != "ok":
            agree += "!" + c22[0]
        row = []
        for n, k in kilns:
            r = run([k], path)
            v = verdict(expect, r, c22)
            tally[n][v] = tally[n].get(v, 0) + 1
            if v != "ok":
                bad[n].append(cid)
            row.append(v.ljust(8))
            if verbose:
                print("   ", n, r[0], r[1], r[2].strip().splitlines()[:2])
        tag = "" if expect == "clang" else f" [{expect}]"
        print((cid + tag).ljust(40), agree.ljust(6), *row)
        if verbose:
            print("    clang22", c22[0], c22[1], c22[2].strip().splitlines()[:2])
    print()
    for n, _ in kilns:
        total = sum(tally[n].values())
        print(n, f"{tally[n].get('ok', 0)}/{total}", {k: v for k, v in sorted(tally[n].items()) if k != "ok"})


main()
