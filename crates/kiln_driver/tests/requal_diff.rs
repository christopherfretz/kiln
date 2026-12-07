//! Generated differential harness for namespace-declarator requalification
//! certificates (WP-4744, `docs/design/own-signature-coverage.md`).
//!
//! Matrix dimensions:
//! 1. Indirection kind: `using` alias (plain, function-type, chained),
//!    `typedef` (single, declarator group), `constexpr` variable (typed,
//!    declarator group, `sizeof(W)`, arithmetic + ternary), class content &
//!    identity (`sizeof(W)`, `alignof(W)`, member typedef `W::type`,
//!    identity-only `W*`), enum (`sizeof(E)`, cast/signedness, enumerator
//!    value), and template ADL & defaults (alias template ADL, class template
//!    default arg, variable template ADL, non-ADL `PlainBox<T>`).
//! 2. How the name is written: plain, object-like macro, function-like macro
//!    argument, and `#include`.
//! 3. Counterfactual paste: direct rebinding declaration, rebinding
//!    `using namespace` directive donor, benign direct declaration, and benign
//!    `using namespace` directive donor.
//! 4. Declarator form: all 5 forms (`respell_admissible` unrooted keep,
//!    `respell_admissible` rooted, and `respell_namespace_declarator_admissible`
//!    with `Unrooted`, `ParenthesizedRooted`, and `TrailingReturn`).
//!
//! Property checked for every certified `(cell, form)` at compat 19 and 22:
//! applying both the counterfactual paste and the certified declarator edit
//! yields a program where (a) Kiln re-elaboration at compat 19 and 22 succeeds
//! with 0 errors and binds the out-of-line definition to the exact original
//! entity and canonical signature, and (b) `clang++-19` and `clang++-22`
//! compile, link, and execute `main()` (which takes an exact function pointer
//! to the original overload and checks its runtime side effect) with exit 0.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    MemberDeclaratorEdit, MemberDeclaratorForm, RequalSession, respell_admissible,
    respell_namespace_declarator_admissible,
};
use kiln_source::Span;
use kiln_source::symbol::Symbol;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("kiln-requal-diff-{tag}-{}-{serial}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, src: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, src).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum IndirectionKind {
    UsingAlias,
    UsingFnType,
    UsingChained,
    TypedefSingle,
    TypedefGroup,
    ConstexprTyped,
    ConstexprGroup,
    ConstexprSizeofClass,
    ConstexprArithTernary,
    ClassSizeof,
    ClassPreFrontSizeof,
    ClassAlignof,
    ClassMemberTypedef,
    ClassIdentityPtr,
    EnumSizeof,
    EnumPreFrontSizeof,
    EnumCastSignedness,
    EnumValue,
    EnumPreFrontValue,
    AliasTemplateAdl,
    GlobalAdlAlias,
    ClassTemplateDefault,
    VarTemplateAdl,
    GlobalAdlVar,
    ClassTemplateNonAdl,
}

impl IndirectionKind {
    const ALL: [Self; 25] = [
        Self::UsingAlias,
        Self::UsingFnType,
        Self::UsingChained,
        Self::TypedefSingle,
        Self::TypedefGroup,
        Self::ConstexprTyped,
        Self::ConstexprGroup,
        Self::ConstexprSizeofClass,
        Self::ConstexprArithTernary,
        Self::ClassSizeof,
        Self::ClassPreFrontSizeof,
        Self::ClassAlignof,
        Self::ClassMemberTypedef,
        Self::ClassIdentityPtr,
        Self::EnumSizeof,
        Self::EnumPreFrontSizeof,
        Self::EnumCastSignedness,
        Self::EnumValue,
        Self::EnumPreFrontValue,
        Self::AliasTemplateAdl,
        Self::GlobalAdlAlias,
        Self::ClassTemplateDefault,
        Self::VarTemplateAdl,
        Self::GlobalAdlVar,
        Self::ClassTemplateNonAdl,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::UsingAlias => "using_alias",
            Self::UsingFnType => "using_fn_type",
            Self::UsingChained => "using_chained",
            Self::TypedefSingle => "typedef_single",
            Self::TypedefGroup => "typedef_group",
            Self::ConstexprTyped => "constexpr_typed",
            Self::ConstexprGroup => "constexpr_group",
            Self::ConstexprSizeofClass => "constexpr_sizeof_class",
            Self::ConstexprArithTernary => "constexpr_arith_ternary",
            Self::ClassSizeof => "class_sizeof",
            Self::ClassPreFrontSizeof => "class_pre_front_sizeof",
            Self::ClassAlignof => "class_alignof",
            Self::ClassMemberTypedef => "class_member_typedef",
            Self::ClassIdentityPtr => "class_identity_ptr",
            Self::EnumSizeof => "enum_sizeof",
            Self::EnumPreFrontSizeof => "enum_pre_front_sizeof",
            Self::EnumCastSignedness => "enum_cast_signedness",
            Self::EnumValue => "enum_value",
            Self::EnumPreFrontValue => "enum_pre_front_value",
            Self::AliasTemplateAdl => "alias_template_adl",
            Self::GlobalAdlAlias => "global_adl_alias",
            Self::ClassTemplateDefault => "class_template_default",
            Self::VarTemplateAdl => "var_template_adl",
            Self::GlobalAdlVar => "global_adl_var",
            Self::ClassTemplateNonAdl => "class_template_non_adl",
        }
    }

    const fn category(self) -> &'static str {
        match self {
            Self::UsingAlias | Self::UsingFnType | Self::UsingChained => "using",
            Self::TypedefSingle | Self::TypedefGroup => "typedef",
            Self::ConstexprTyped
            | Self::ConstexprGroup
            | Self::ConstexprSizeofClass
            | Self::ConstexprArithTernary => "constexpr",
            Self::ClassSizeof
            | Self::ClassPreFrontSizeof
            | Self::ClassAlignof
            | Self::ClassMemberTypedef
            | Self::ClassIdentityPtr => "class",
            Self::EnumSizeof
            | Self::EnumPreFrontSizeof
            | Self::EnumCastSignedness
            | Self::EnumValue
            | Self::EnumPreFrontValue => "enum",
            Self::AliasTemplateAdl
            | Self::GlobalAdlAlias
            | Self::ClassTemplateDefault
            | Self::VarTemplateAdl
            | Self::GlobalAdlVar
            | Self::ClassTemplateNonAdl => "template",
        }
    }

    /// Whether the indirection definition sits before the counterfactual edit
    /// front `/*Q*/` (so the paste cannot rebind its tokens).
    const fn is_pre_front(self) -> bool {
        matches!(
            self,
            Self::ClassPreFrontSizeof | Self::EnumPreFrontSizeof | Self::EnumPreFrontValue
        )
    }

    /// Whether a given rebinding paste changes the semantic signature of `P::N::f`.
    const fn rebind_changes_signature(self, paste: PasteKind) -> bool {
        if !paste.is_rebind() || self.is_pre_front() || matches!(self, Self::ClassIdentityPtr) {
            return false;
        }
        // Pure ADL (`GlobalAdlAlias` / `GlobalAdlVar`) ignores using-directives
        // ([basic.lookup.argdep]/3.2), so only a direct declaration in `P`
        // changes the ADL result.
        if matches!(self, Self::GlobalAdlAlias | Self::GlobalAdlVar) && paste.is_directive() {
            return false;
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum WrittenMode {
    Plain,
    ObjMacro,
    FnMacro,
    Include,
}

impl WrittenMode {
    const ALL: [Self; 4] = [Self::Plain, Self::ObjMacro, Self::FnMacro, Self::Include];

    const fn label(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::ObjMacro => "obj_macro",
            Self::FnMacro => "fn_macro",
            Self::Include => "include",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum PasteKind {
    RebindDirect,
    RebindDirective,
    BenignDirect,
    BenignDirective,
}

impl PasteKind {
    const ALL: [Self; 4] =
        [Self::RebindDirect, Self::RebindDirective, Self::BenignDirect, Self::BenignDirective];

    const fn label(self) -> &'static str {
        match self {
            Self::RebindDirect => "rebind_direct",
            Self::RebindDirective => "rebind_directive",
            Self::BenignDirect => "benign_direct",
            Self::BenignDirective => "benign_directive",
        }
    }

    const fn is_rebind(self) -> bool {
        matches!(self, Self::RebindDirect | Self::RebindDirective)
    }

    const fn is_directive(self) -> bool {
        matches!(self, Self::RebindDirective | Self::BenignDirective)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum FormKind {
    Keep,
    PlainRooted,
    Unrooted,
    ParenthesizedRooted,
    TrailingReturn,
}

impl FormKind {
    const ALL: [Self; 5] = [
        Self::Keep,
        Self::PlainRooted,
        Self::Unrooted,
        Self::ParenthesizedRooted,
        Self::TrailingReturn,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::PlainRooted => "plain_rooted",
            Self::Unrooted => "unrooted",
            Self::ParenthesizedRooted => "paren_rooted",
            Self::TrailingReturn => "trailing_return",
        }
    }
}

struct GeneratedCase {
    id: String,
    kind: IndirectionKind,
    mode: WrittenMode,
    paste: PasteKind,
    main_src: String,
    header: Option<(String, String)>,
    paste_text: String,
}

#[derive(Clone, Copy)]
enum RebindSpec {
    TypeLong,
    TypeUnsigned,
    VarEight,
    FnPickLong,
    FnPickPTagLong,
}

impl RebindSpec {
    const fn decl(self) -> &'static str {
        match self {
            Self::TypeLong => "using T = long;",
            Self::TypeUnsigned => "using T = unsigned int;",
            Self::VarEight => "constexpr int V = 8;",
            Self::FnPickLong => "long pick(Tag);",
            Self::FnPickPTagLong => "long pick(PTag);",
        }
    }

    fn matches_kind(self, kind: DeclKind) -> bool {
        match self {
            Self::TypeLong | Self::TypeUnsigned => {
                matches!(kind, DeclKind::TypeAlias | DeclKind::Typedef)
            }
            Self::VarEight => kind == DeclKind::Var,
            Self::FnPickLong | Self::FnPickPTagLong => kind == DeclKind::Function,
        }
    }
}

struct KindSpec {
    rebind: RebindSpec,
    pre_n: &'static str,
    n_decls: &'static str,
    indirection_tpl: &'static str,
    def_param: &'static str,
    main_call: &'static str,
}

#[allow(clippy::too_many_lines, reason = "data table over all 25 indirection variants")]
fn kind_spec(kind: IndirectionKind) -> KindSpec {
    match kind {
        IndirectionKind::UsingAlias => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int); void f(long);",
            indirection_tpl: "using T2 = $T;",
            def_param: "P::T2 x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndirectionKind::UsingFnType => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(void(*)(int)); void f(void(*)(long));",
            indirection_tpl: "using F = void($T);",
            def_param: "P::F* x",
            main_call: "void (*fp)(void(*)(int)) = &P::N::f; fp(nullptr);",
        },
        IndirectionKind::UsingChained => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int); void f(long);",
            indirection_tpl: "using T1 = $T;\n  using T2 = T1;",
            def_param: "P::T2 x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndirectionKind::TypedefSingle => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int); void f(long);",
            indirection_tpl: "typedef $T T2;",
            def_param: "P::T2 x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndirectionKind::TypedefGroup => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int); void f(long);",
            indirection_tpl: "typedef $T T2, T3;",
            def_param: "P::T3 x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndirectionKind::ConstexprTyped => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int (&)[sizeof(int)]); void f(int (&)[sizeof(long)]);",
            indirection_tpl: "constexpr $T K = 0;",
            def_param: "int (&x)[sizeof(P::K)]",
            main_call: "void (*fp)(int (&)[sizeof(int)]) = &P::N::f; int a[sizeof(int)] = {}; fp(a);",
        },
        IndirectionKind::ConstexprGroup => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int (&)[sizeof(int)]); void f(int (&)[sizeof(long)]);",
            indirection_tpl: "constexpr $T J = 0, K0 = 0;",
            def_param: "int (&x)[sizeof(P::K0)]",
            main_call: "void (*fp)(int (&)[sizeof(int)]) = &P::N::f; int a[sizeof(int)] = {}; fp(a);",
        },
        IndirectionKind::ConstexprSizeofClass => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int (&)[sizeof(int)]); void f(int (&)[sizeof(long)]);",
            indirection_tpl: "struct W { $T m; };\n  constexpr int K = sizeof(W);",
            def_param: "int (&x)[P::K]",
            main_call: "void (*fp)(int (&)[sizeof(int)]) = &P::N::f; int a[sizeof(int)] = {}; fp(a);",
        },
        IndirectionKind::ConstexprArithTernary => KindSpec {
            rebind: RebindSpec::VarEight,
            pre_n: "",
            n_decls: "void f(int (&)[4]); void f(int (&)[10]);",
            indirection_tpl: "constexpr int K = $V;",
            def_param: "int (&x)[P::K + (P::K > 4 ? 2 : 0)]",
            main_call: "void (*fp)(int (&)[4]) = &P::N::f; int a[4] = {}; fp(a);",
        },
        IndirectionKind::ClassSizeof | IndirectionKind::ClassPreFrontSizeof => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int (&)[sizeof(int)]); void f(int (&)[sizeof(long)]);",
            indirection_tpl: "struct W { $T m; };",
            def_param: "int (&x)[sizeof(P::W)]",
            main_call: "void (*fp)(int (&)[sizeof(int)]) = &P::N::f; int a[sizeof(int)] = {}; fp(a);",
        },
        IndirectionKind::ClassAlignof => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int (&)[alignof(int)]); void f(int (&)[alignof(long)]);",
            indirection_tpl: "struct W { $T m; };",
            def_param: "int (&x)[alignof(P::W)]",
            main_call: "void (*fp)(int (&)[alignof(int)]) = &P::N::f; int a[alignof(int)] = {}; fp(a);",
        },
        IndirectionKind::ClassMemberTypedef => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int); void f(long);",
            indirection_tpl: "struct W { using type = $T; };",
            def_param: "P::W::type x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndirectionKind::ClassIdentityPtr => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "struct W;\n  ",
            n_decls: "void f(P::W*);",
            indirection_tpl: "struct W { $T m; };",
            def_param: "P::W* x",
            main_call: "void (*fp)(P::W*) = &P::N::f; fp(nullptr);",
        },
        IndirectionKind::EnumSizeof | IndirectionKind::EnumPreFrontSizeof => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int (&)[sizeof(int)]); void f(int (&)[sizeof(long)]);",
            indirection_tpl: "enum E : $T { e = 1 };",
            def_param: "int (&x)[sizeof(P::E)]",
            main_call: "void (*fp)(int (&)[sizeof(int)]) = &P::N::f; int a[sizeof(int)] = {}; fp(a);",
        },
        IndirectionKind::EnumCastSignedness => KindSpec {
            rebind: RebindSpec::TypeUnsigned,
            pre_n: "",
            n_decls: "void f(int (&)[4]); void f(int (&)[8]);",
            indirection_tpl: "enum E : $T { e = 1 };",
            def_param: "int (&x)[(P::E)-1 < (P::E)0 ? 4 : 8]",
            main_call: "void (*fp)(int (&)[4]) = &P::N::f; int a[4] = {}; fp(a);",
        },
        IndirectionKind::EnumValue | IndirectionKind::EnumPreFrontValue => KindSpec {
            rebind: RebindSpec::VarEight,
            pre_n: "",
            n_decls: "void f(int (&)[4]); void f(int (&)[8]);",
            indirection_tpl: "enum E { e = $V };",
            def_param: "int (&x)[P::e]",
            main_call: "void (*fp)(int (&)[4]) = &P::N::f; int a[4] = {}; fp(a);",
        },
        IndirectionKind::AliasTemplateAdl => KindSpec {
            rebind: RebindSpec::FnPickLong,
            pre_n: "",
            n_decls: "void f(int); void f(long);",
            indirection_tpl: "template<class X> using AT = decltype(pick(X{}));\n  using T2 = AT<$TAG>;",
            def_param: "P::T2 x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndirectionKind::GlobalAdlAlias => KindSpec {
            rebind: RebindSpec::FnPickPTagLong,
            pre_n: "",
            n_decls: "void f(int); void f(long);",
            indirection_tpl: "using T2 = GlobalAT<$PTAG>;",
            def_param: "P::T2 x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndirectionKind::ClassTemplateDefault => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "template<class X, class Y> struct Box;\n  ",
            n_decls: "void f(P::Box<int, int>); void f(P::Box<int, long>);",
            indirection_tpl: "template<class X, class Y = $T> struct Box {};",
            def_param: "P::Box<int> x",
            main_call: "void (*fp)(P::Box<int, int>) = &P::N::f; P::Box<int, int> b{}; fp(b);",
        },
        IndirectionKind::VarTemplateAdl => KindSpec {
            rebind: RebindSpec::FnPickLong,
            pre_n: "",
            n_decls: "void f(int (&)[sizeof(int)]); void f(int (&)[sizeof(long)]);",
            indirection_tpl: "template<class X> constexpr int VT = sizeof(pick(X{}));\n  constexpr int K = VT<$TAG>;",
            def_param: "int (&x)[P::K]",
            main_call: "void (*fp)(int (&)[sizeof(int)]) = &P::N::f; int a[sizeof(int)] = {}; fp(a);",
        },
        IndirectionKind::GlobalAdlVar => KindSpec {
            rebind: RebindSpec::FnPickPTagLong,
            pre_n: "",
            n_decls: "void f(int (&)[sizeof(int)]); void f(int (&)[sizeof(long)]);",
            indirection_tpl: "constexpr int K = GlobalVT<$PTAG>;",
            def_param: "int (&x)[P::K]",
            main_call: "void (*fp)(int (&)[sizeof(int)]) = &P::N::f; int a[sizeof(int)] = {}; fp(a);",
        },
        IndirectionKind::ClassTemplateNonAdl => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(PlainBox<int>); void f(PlainBox<long>);",
            indirection_tpl: "using BoxT = PlainBox<$T>;",
            def_param: "P::BoxT x",
            main_call: "void (*fp)(PlainBox<int>) = &P::N::f; PlainBox<int> b{}; fp(b);",
        },
    }
}

fn generate_case(kind: IndirectionKind, mode: WrittenMode, paste: PasteKind) -> GeneratedCase {
    let spec = kind_spec(kind);
    let id = format!("{}__{}__{}", kind.label(), mode.label(), paste.label());
    let (tok_t, tok_v, tok_tag, tok_inner_tag, macro_defs) = match mode {
        WrittenMode::Plain | WrittenMode::Include => ("T", "V", "Tag", "PTag", ""),
        WrittenMode::ObjMacro => (
            "M_T",
            "M_V",
            "M_TAG",
            "M_PTAG",
            "#define M_T T\n#define M_V V\n#define M_TAG Tag\n#define M_PTAG PTag\n",
        ),
        WrittenMode::FnMacro => ("ID(T)", "ID(V)", "ID(Tag)", "ID(PTag)", "#define ID(x) x\n"),
    };
    let indirection_body = spec
        .indirection_tpl
        .replace("$PTAG", tok_inner_tag)
        .replace("$TAG", tok_tag)
        .replace("$T", tok_t)
        .replace("$V", tok_v);

    let (header, indirection_in_p) = if mode == WrittenMode::Include {
        let hdr_name = format!("ind_{id}.h");
        let hdr_src = format!("{indirection_body}\n");
        (Some((hdr_name.clone(), hdr_src)), format!("#include \"{hdr_name}\""))
    } else {
        (None, indirection_body)
    };

    let (pre_q_ind, post_q_ind) = if kind.is_pre_front() {
        (format!("{indirection_in_p}\n  "), String::new())
    } else {
        (String::new(), format!("{indirection_in_p}\n"))
    };

    let rebind_decl = spec.rebind.decl();
    let (plan_decl, paste_text) = match paste {
        PasteKind::RebindDirect => (rebind_decl, format!("{rebind_decl}\n")),
        PasteKind::RebindDirective => {
            ("using namespace rebind_ns;", "using namespace rebind_ns;\n".to_owned())
        }
        PasteKind::BenignDirect => {
            ("using Unrelated = double;", "using Unrelated = double;\n".to_owned())
        }
        PasteKind::BenignDirective => {
            ("using namespace harmless_ns;", "using namespace harmless_ns;\n".to_owned())
        }
    };

    let main_src = format!(
        "int g = 0;\n\
         using T = int;\n\
         constexpr int V = 4;\n\
         struct Tag {{}};\n\
         template<class X> int pick(X);\n\
         template<class X> using GlobalAT = decltype(pick(X{{}}));\n\
         template<class X> constexpr int GlobalVT = sizeof(pick(X{{}}));\n\
         template<class X> struct PlainBox {{}};\n\
         {macro_defs}\
         namespace P {{\n\
           struct PTag {{}};\n\
           namespace harmless_ns {{ using Unrelated = double; }}\n\
           namespace rebind_ns {{ {rebind_decl} }}\n\
           namespace plan {{ {plan_decl} }}\n\
           {pre_n}namespace N {{ {n_decls} }}\n\
           {pre_q_ind}/*Q*/\n\
           {post_q_ind}\
         }}\n\
         void P::N::f({def_param}) {{ (void)x; g = 42; }}\n\
         int main() {{ {main_call} return g == 42 ? 0 : 1; }}\n",
        pre_n = spec.pre_n,
        n_decls = spec.n_decls,
        def_param = spec.def_param,
        main_call = spec.main_call,
    );

    GeneratedCase { id, kind, mode, paste, main_src, header, paste_text }
}

fn fe_options() -> FrontEndOptions {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.record_lookups = true;
    opts
}

fn ns_decl(ast: &Ast, path: &[&str]) -> DeclId {
    path.iter().fold(ast.tu, |scope, part| {
        let dn = DeclName::ident(ast.symbols().intern(part));
        ast.first(ast.lookup_local(scope, dn).single().unwrap_or_else(|| panic!("one {part}")))
    })
}

fn offsets(fe: &FrontEnd<'_, '_>, span: Span) -> Range<usize> {
    let (_, lo) = fe.sm.offset_of(span.lo).unwrap();
    let (_, hi) = fe.sm.offset_of(span.hi).unwrap();
    usize::try_from(lo).unwrap()..usize::try_from(hi).unwrap()
}

fn spell_prefix(ast: &Ast, prefix: &[Symbol], rooted: bool) -> String {
    let mut out = String::new();
    if rooted {
        out.push_str("::");
    }
    for &sym in prefix {
        out.push_str(ast.symbols().as_str(sym));
        out.push_str("::");
    }
    out
}

fn apply_edits(src: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_unstable_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut rewritten = src.to_owned();
    let mut prev = src.len();
    for (span, repl) in edits {
        assert!(span.end <= prev, "overlapping edits: {span:?} vs {prev}");
        prev = span.start;
        rewritten.replace_range(span, &repl);
    }
    rewritten
}

fn member_edit_text(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    edit: &MemberDeclaratorEdit,
    form: MemberDeclaratorForm,
    q_off: usize,
    paste_text: &str,
) -> String {
    let id = offsets(fe, edit.declarator_id);
    let written = &src[id.clone()];
    assert_eq!(written, "P::N::f", "unexpected declarator id {written:?}");
    let skip = written.rfind("::").unwrap() + 2;
    let prefix =
        spell_prefix(fe.ast, &edit.namespace_prefix, form != MemberDeclaratorForm::Unrooted);
    let mut qual = format!("{prefix}{}", &written[skip..]);
    if form == MemberDeclaratorForm::ParenthesizedRooted {
        qual = format!("({qual})");
    }
    let mut edits = vec![(id, qual), (q_off..(q_off + "/*Q*/".len()), paste_text.to_owned())];
    if let Some((ret_span, insert)) = edit.trailing_return {
        let ret = offsets(fe, ret_span);
        let ins = usize::try_from(fe.sm.offset_of(insert).unwrap().1).unwrap();
        edits.push((ins..ins, format!(" -> {}", &src[ret.clone()])));
        edits.push((ret, "auto".to_owned()));
    }
    apply_edits(src, edits)
}

fn plain_edit_text(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    prefix: &[Symbol],
    rooted: bool,
    f_id: WrittenRefId,
    q_off: usize,
    paste_text: &str,
) -> String {
    let q_edit = (q_off..(q_off + "/*Q*/".len()), paste_text.to_owned());
    if !rooted && prefix.is_empty() {
        return apply_edits(src, vec![q_edit]);
    }
    let decl_off = src.find("P::N::f(").expect("P::N::f(");
    let _ = f_id;
    let replacement = format!("{}f", spell_prefix(fe.ast, prefix, rooted));
    apply_edits(src, vec![q_edit, (decl_off..(decl_off + "P::N::f".len()), replacement)])
}

fn verify_kiln_reelaboration(scratch: &Scratch, label: &str, edited_src: &str, compat: u8) {
    let file = scratch.write(&format!("re_{label}_c{compat}.cpp"), edited_src);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        format!("-I{}", scratch.0.display()),
        file.to_str().unwrap().to_owned(),
    ];
    let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
        let ast = fe.ast;
        let inner_ns = ns_decl(ast, &["P", "N"]);
        let f_sym = ast.symbols().intern("f");
        let orig_decl = ast
            .members(inner_ns)
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast.decls.get(d).name().as_ident() == Some(f_sym)
            })
            .unwrap_or_else(|| panic!("{label}: missing P::N::f decl"));
        let def_decl = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast.decls.get(d).name().as_ident() == Some(f_sym)
                    && ast.decls.function(d).is_some_and(|f| f.body.is_some())
            })
            .unwrap_or_else(|| panic!("{label}: missing P::N::f body after edit"));
        assert_eq!(
            ast.first(def_decl),
            ast.first(orig_decl),
            "{label} c{compat}: SOUNDNESS VIOLATION — certified edit bound definition to a DIFFERENT entity!"
        );
        assert_eq!(
            ast.types.canonical(ast.decls.get(def_decl).ty().unwrap()),
            ast.types.canonical(ast.decls.get(orig_decl).ty().unwrap()),
            "{label} c{compat}: SOUNDNESS VIOLATION — certified edit changed canonical signature!"
        );
    })
    .unwrap();
    assert_eq!(
        rep.errors, 0,
        "{label} c{compat}: SOUNDNESS VIOLATION — certified edit failed Kiln re-elaboration: {:?}\n{edited_src}",
        rep.first_error
    );
}

fn run_clang_oracle(scratch: &Scratch, compiler: &str, tag: &str, src: &str) -> Result<(), String> {
    let cpp = scratch.write(&format!("{tag}_{compiler}.cpp"), src);
    let bin = scratch.0.join(format!("{tag}_{compiler}.out"));
    let build = Command::new(compiler)
        .args(["-std=c++20", "-I"])
        .arg(&scratch.0)
        .arg("-o")
        .arg(&bin)
        .arg(&cpp)
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn {compiler}: {e}"));
    if !build.status.success() {
        return Err(format!(
            "{compiler} compile/link failed:\n{}",
            String::from_utf8_lossy(&build.stderr)
        ));
    }
    let run = Command::new(&bin)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", bin.display()));
    if !run.status.success() {
        return Err(format!("{compiler} binary exited with {:?}", run.status.code()));
    }
    Ok(())
}

/// WP-4744 differential harness: generates the 4-dimensional matrix
/// (`IndirectionKind` x `WrittenMode` x `PasteKind` x 5 declarator forms)
/// and verifies `certified => same entity` against both Kiln re-elaboration
/// (compat 19 and 22) and `clang++-19`/`clang++-22` compile+link+run.
#[test]
#[allow(clippy::too_many_lines)]
fn requal_certificate_differential_matrix() {
    let start = Instant::now();
    let scratch = Scratch::new("matrix");

    let mut cases = Vec::new();
    for kind in IndirectionKind::ALL {
        for mode in WrittenMode::ALL {
            for paste in PasteKind::ALL {
                let c = generate_case(kind, mode, paste);
                if let Some((hdr_name, hdr_src)) = &c.header {
                    scratch.write(hdr_name, hdr_src);
                }
                cases.push(c);
            }
        }
    }

    let mut total_queries = 0usize;
    let mut total_certified = 0usize;
    let mut certified_by_form: BTreeMap<FormKind, usize> = BTreeMap::new();
    let mut certified_by_mode: BTreeMap<WrittenMode, usize> = BTreeMap::new();
    let mut certified_by_cat: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut certified_by_paste: BTreeMap<PasteKind, usize> = BTreeMap::new();
    let mut refused_rebind_samples: BTreeMap<IndirectionKind, (String, String)> = BTreeMap::new();
    // Deduplicate unique edited source texts for clang compile+link+run while
    // retaining one descriptive label per unique edited source.
    let mut unique_clang_jobs: BTreeMap<String, String> = BTreeMap::new();
    let mut kiln_reelab_checked = 0usize;

    for case in &cases {
        let src_path = scratch.write(&format!("case_{}.cpp", case.id), &case.main_src);
        let spec = kind_spec(case.kind);

        for compat in [19u8, 22u8] {
            let args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                format!("-fclang-compat={compat}"),
                format!("-I{}", scratch.0.display()),
                src_path.to_str().unwrap().to_owned(),
            ];
            let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
                let ast = fe.ast;
                let tu = NsRef::Real(ast.tu);
                let p_ns = NsRef::Real(ns_decl(ast, &["P"]));
                let inner_ns = NsRef::Real(ns_decl(ast, &["P", "N"]));
                let plan_ns = ns_decl(ast, &["P", "plan"]);
                let added = ast
                    .members(plan_ns)
                    .find(|&d| {
                        let dk = ast.decls.get(d).kind();
                        if case.paste.is_directive() {
                            dk == DeclKind::UsingDirective
                        } else if case.paste.is_rebind() {
                            spec.rebind.matches_kind(dk)
                        } else {
                            matches!(dk, DeclKind::TypeAlias | DeclKind::Typedef)
                        }
                    })
                    .unwrap_or_else(|| panic!("{}: missing plan decl", case.id));
                let q_off = case.main_src.find("/*Q*/").unwrap();
                let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q_off).unwrap());
                let cf = NsCounterfactual { add: &[(p_ns, added)], ..NsCounterfactual::NONE };
                let places = [(added, q_loc)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap_or_else(|e| panic!("{}: session error {e:?}", case.id));

                let f_id = ast
                    .written_refs
                    .iter()
                    .find(|&(_, r)| {
                        r.role == RefRole::Redecl
                            && r.entity.is_some_and(|e| {
                                ast.decls
                                    .get(e)
                                    .name()
                                    .as_ident()
                                    .is_some_and(|s| ast.symbols().as_str(s) == "f")
                            })
                    })
                    .map_or_else(|| panic!("{}: missing P::N::f row", case.id), |(id, _)| id);

                let mut certified_edits: Vec<(FormKind, String)> = Vec::new();
                for form in FormKind::ALL {
                    let edited = match form {
                        FormKind::Keep => {
                            respell_admissible(&session, f_id, 0, tu, false).ok().map(|p| {
                                plain_edit_text(
                                    fe,
                                    &case.main_src,
                                    &p,
                                    false,
                                    f_id,
                                    q_off,
                                    &case.paste_text,
                                )
                            })
                        }
                        FormKind::PlainRooted => {
                            respell_admissible(&session, f_id, 2, inner_ns, true).ok().map(|p| {
                                plain_edit_text(
                                    fe,
                                    &case.main_src,
                                    &p,
                                    true,
                                    f_id,
                                    q_off,
                                    &case.paste_text,
                                )
                            })
                        }
                        FormKind::Unrooted => respell_namespace_declarator_admissible(
                            &session,
                            f_id,
                            2,
                            inner_ns,
                            MemberDeclaratorForm::Unrooted,
                        )
                        .ok()
                        .map(|e| {
                            member_edit_text(
                                fe,
                                &case.main_src,
                                &e,
                                MemberDeclaratorForm::Unrooted,
                                q_off,
                                &case.paste_text,
                            )
                        }),
                        FormKind::ParenthesizedRooted => respell_namespace_declarator_admissible(
                            &session,
                            f_id,
                            2,
                            inner_ns,
                            MemberDeclaratorForm::ParenthesizedRooted,
                        )
                        .ok()
                        .map(|e| {
                            member_edit_text(
                                fe,
                                &case.main_src,
                                &e,
                                MemberDeclaratorForm::ParenthesizedRooted,
                                q_off,
                                &case.paste_text,
                            )
                        }),
                        FormKind::TrailingReturn => respell_namespace_declarator_admissible(
                            &session,
                            f_id,
                            2,
                            inner_ns,
                            MemberDeclaratorForm::TrailingReturn,
                        )
                        .ok()
                        .map(|e| {
                            member_edit_text(
                                fe,
                                &case.main_src,
                                &e,
                                MemberDeclaratorForm::TrailingReturn,
                                q_off,
                                &case.paste_text,
                            )
                        }),
                    };
                    if let Some(text) = edited {
                        certified_edits.push((form, text));
                    }
                }
                certified_edits
            })
            .unwrap();
            assert_eq!(
                rep.errors, 0,
                "{}: original TU failed c{compat}: {:?}",
                case.id, rep.first_error
            );
            let certified_edits = rep.value.unwrap();

            total_queries += FormKind::ALL.len();
            if case.kind.rebind_changes_signature(case.paste)
                && certified_edits.is_empty()
                && !refused_rebind_samples.contains_key(&case.kind)
            {
                let adversarial = case.main_src.replacen("/*Q*/", &case.paste_text, 1);
                refused_rebind_samples.insert(case.kind, (case.id.clone(), adversarial));
            }

            let mut kiln_seen_this_cell: BTreeSet<String> = BTreeSet::new();
            for (form, edited_src) in certified_edits {
                assert!(
                    !case.kind.rebind_changes_signature(case.paste),
                    "SOUNDNESS VIOLATION: {} c{compat} form={} certified a signature-changing rebind!\n{edited_src}",
                    case.id,
                    form.label()
                );
                total_certified += 1;
                *certified_by_form.entry(form).or_default() += 1;
                *certified_by_mode.entry(case.mode).or_default() += 1;
                *certified_by_cat.entry(case.kind.category()).or_default() += 1;
                *certified_by_paste.entry(case.paste).or_default() += 1;

                let label = format!("{}_{}", case.id, form.label());
                if kiln_seen_this_cell.insert(edited_src.clone()) {
                    verify_kiln_reelaboration(&scratch, &label, &edited_src, compat);
                    kiln_reelab_checked += 1;
                }
                unique_clang_jobs.entry(edited_src).or_insert(label);
            }
        }
    }

    // Run clang++-19 and clang++-22 compile + link + execute oracle in parallel
    // across all unique certified edited sources.
    let jobs: Vec<(usize, String, String)> = unique_clang_jobs
        .into_iter()
        .enumerate()
        .map(|(idx, (src, label))| (idx, label, src))
        .collect();
    let clang_unique = jobs.len();
    let workers = 6usize;
    let chunk_size = jobs.len().div_ceil(workers).max(1);
    std::thread::scope(|s| {
        for chunk in jobs.chunks(chunk_size) {
            let scratch_ref = &scratch;
            s.spawn(move || {
                for (idx, label, src) in chunk {
                    for compiler in ["clang++-19", "clang++-22"] {
                        if let Err(err) =
                            run_clang_oracle(scratch_ref, compiler, &format!("c{idx}_{label}"), src)
                        {
                            panic!(
                                "SOUNDNESS VIOLATION: certified {label} failed {compiler} oracle:\n{err}\n--- source ---\n{src}"
                            );
                        }
                    }
                }
            });
        }
    });

    // Adversarial non-vacuity: verify that applying the uncertified rebinding
    // edit for every rebind-sensitive indirection kind actually breaks under
    // BOTH clang++-19 and clang++-22.
    let adversarial_jobs: Vec<(IndirectionKind, String, String)> =
        refused_rebind_samples.into_iter().map(|(k, (id, src))| (k, id, src)).collect();
    let expected_rebind_kinds = IndirectionKind::ALL
        .iter()
        .filter(|k| k.rebind_changes_signature(PasteKind::RebindDirect))
        .count();
    assert_eq!(
        adversarial_jobs.len(),
        expected_rebind_kinds,
        "expected an adversarial refused sample for every rebind-sensitive indirection kind"
    );
    std::thread::scope(|s| {
        for chunk in adversarial_jobs.chunks(adversarial_jobs.len().div_ceil(workers).max(1)) {
            let scratch_ref = &scratch;
            s.spawn(move || {
                for (kind, id, src) in chunk {
                    for compiler in ["clang++-19", "clang++-22"] {
                        let res =
                            run_clang_oracle(scratch_ref, compiler, &format!("adv_{id}"), src);
                        assert!(
                            res.is_err(),
                            "NON-VACUITY FAILURE: adversarial rebind {id} ({kind:?}) unexpectedly passed {compiler}!"
                        );
                    }
                }
            });
        }
    });

    // Non-vacuity assertions across all 4 matrix dimensions.
    for form in FormKind::ALL {
        assert!(
            certified_by_form.get(&form).copied().unwrap_or(0) > 0,
            "form {form:?} never certified"
        );
    }
    for mode in WrittenMode::ALL {
        assert!(
            certified_by_mode.get(&mode).copied().unwrap_or(0) > 0,
            "written mode {mode:?} never certified"
        );
    }
    for cat in ["using", "typedef", "constexpr", "class", "enum", "template"] {
        assert!(
            certified_by_cat.get(cat).copied().unwrap_or(0) > 0,
            "indirection category {cat} never certified"
        );
    }
    for paste in [PasteKind::BenignDirect, PasteKind::BenignDirective] {
        assert!(
            certified_by_paste.get(&paste).copied().unwrap_or(0) > 0,
            "benign paste {paste:?} never certified"
        );
    }
    // Identity-only ClassIdentityPtr certifies even under rebinding pastes!
    for paste in [PasteKind::RebindDirect, PasteKind::RebindDirective] {
        assert!(
            certified_by_paste.get(&paste).copied().unwrap_or(0) > 0,
            "identity-only rebind paste {paste:?} should certify"
        );
    }

    eprintln!(
        "requal_diff summary: cells={} queries={} certified={} kiln_reelab={} clang_unique={} (x2 clang-19/22 = {}) adversarial_refused={} elapsed={:.2}s\n  by_form={certified_by_form:?}\n  by_mode={certified_by_mode:?}\n  by_cat={certified_by_cat:?}\n  by_paste={certified_by_paste:?}",
        cases.len(),
        total_queries,
        total_certified,
        kiln_reelab_checked,
        clang_unique,
        clang_unique * 2,
        adversarial_jobs.len(),
        start.elapsed().as_secs_f64(),
    );
}

/// Companion differential matrix covering (a) whole declarations expanded from
/// function-like macros (`ALIAS(T2, T)`, `TD(T, T2)`, `DEF_K(K, V)`) and
/// (b) non-void return-type indirections (`P::T2 P::N::f(int)`,
/// `P::W::type P::N::f(int)`) that exercise `TrailingReturn` return-type
/// relocation and `PlainRooted` gluing across all 4 pastes and all 5 forms.
#[test]
#[allow(clippy::too_many_lines)]
fn requal_diff_macro_declared_and_return_type_matrix() {
    struct ExtraSpec {
        label: &'static str,
        rebind: RebindSpec,
        macros: &'static str,
        n_decls: &'static str,
        indirection: &'static str,
        def_header: &'static str,
        def_body: &'static str,
        main_call: &'static str,
    }

    const EXTRAS: [ExtraSpec; 7] = [
        ExtraSpec {
            label: "macro_decl_alias",
            rebind: RebindSpec::TypeLong,
            macros: "#define ALIAS(A, B) using A = B;\n",
            n_decls: "void f(int); void f(long);",
            indirection: "ALIAS(T2, T)",
            def_header: "void P::N::f(P::T2 x)",
            def_body: "{ (void)x; g = 42; }",
            main_call: "void (*fp)(int) = &P::N::f; fp(1); return g == 42 ? 0 : 1;",
        },
        ExtraSpec {
            label: "macro_decl_typedef",
            rebind: RebindSpec::TypeLong,
            macros: "#define TD(B, A) typedef B A;\n",
            n_decls: "void f(int); void f(long);",
            indirection: "TD(T, T2)",
            def_header: "void P::N::f(P::T2 x)",
            def_body: "{ (void)x; g = 42; }",
            main_call: "void (*fp)(int) = &P::N::f; fp(1); return g == 42 ? 0 : 1;",
        },
        ExtraSpec {
            label: "macro_decl_constexpr",
            rebind: RebindSpec::VarEight,
            macros: "#define DEF_K(Name, Val) constexpr int Name = Val;\n",
            n_decls: "void f(int (&)[4]); void f(int (&)[8]);",
            indirection: "DEF_K(K, V)",
            def_header: "void P::N::f(int (&x)[P::K])",
            def_body: "{ (void)x; g = 42; }",
            main_call: "void (*fp)(int (&)[4]) = &P::N::f; int a[4] = {}; fp(a); return g == 42 ? 0 : 1;",
        },
        ExtraSpec {
            label: "return_using_alias",
            rebind: RebindSpec::TypeLong,
            macros: "",
            n_decls: "int f(int);",
            indirection: "using T2 = T;",
            def_header: "P::T2 P::N::f(int x)",
            def_body: "{ g = x + 41; return g; }",
            main_call: "int (*fp)(int) = &P::N::f; return fp(1) == 42 && g == 42 ? 0 : 1;",
        },
        ExtraSpec {
            label: "return_typedef",
            rebind: RebindSpec::TypeLong,
            macros: "",
            n_decls: "int f(int);",
            indirection: "typedef T T2;",
            def_header: "P::T2 P::N::f(int x)",
            def_body: "{ g = x + 41; return g; }",
            main_call: "int (*fp)(int) = &P::N::f; return fp(1) == 42 && g == 42 ? 0 : 1;",
        },
        ExtraSpec {
            label: "return_chained_alias",
            rebind: RebindSpec::TypeLong,
            macros: "",
            n_decls: "int f(int);",
            indirection: "using T1 = T;\n  using T2 = T1;",
            def_header: "P::T2 P::N::f(int x)",
            def_body: "{ g = x + 41; return g; }",
            main_call: "int (*fp)(int) = &P::N::f; return fp(1) == 42 && g == 42 ? 0 : 1;",
        },
        ExtraSpec {
            label: "return_class_member_typedef",
            rebind: RebindSpec::TypeLong,
            macros: "",
            n_decls: "int f(int);",
            indirection: "struct W { using type = T; };",
            def_header: "P::W::type P::N::f(int x)",
            def_body: "{ g = x + 41; return g; }",
            main_call: "int (*fp)(int) = &P::N::f; return fp(1) == 42 && g == 42 ? 0 : 1;",
        },
    ];

    let start = Instant::now();
    let scratch = Scratch::new("macro-ret");

    let mut total_certified = 0usize;
    let mut trailing_return_certified = 0usize;
    let mut unique_clang_jobs: BTreeMap<String, String> = BTreeMap::new();
    let mut adversarial_samples: Vec<(String, String)> = Vec::new();

    for extra in &EXTRAS {
        for paste in PasteKind::ALL {
            let rebind_decl = extra.rebind.decl();
            let (plan_decl, paste_text) = match paste {
                PasteKind::RebindDirect => (rebind_decl, format!("{rebind_decl}\n")),
                PasteKind::RebindDirective => {
                    ("using namespace rebind_ns;", "using namespace rebind_ns;\n".to_owned())
                }
                PasteKind::BenignDirect => {
                    ("using Unrelated = double;", "using Unrelated = double;\n".to_owned())
                }
                PasteKind::BenignDirective => {
                    ("using namespace harmless_ns;", "using namespace harmless_ns;\n".to_owned())
                }
            };
            let id = format!("{}__{}", extra.label, paste.label());
            let src = format!(
                "int g = 0;\n\
                 using T = int;\n\
                 constexpr int V = 4;\n\
                 {macros}\
                 namespace P {{\n\
                   namespace harmless_ns {{ using Unrelated = double; }}\n\
                   namespace rebind_ns {{ {rebind_decl} }}\n\
                   namespace plan {{ {plan_decl} }}\n\
                   namespace N {{ {n_decls} }}\n\
                   /*Q*/\n\
                   {indirection}\n\
                 }}\n\
                 {def_header} {def_body}\n\
                 int main() {{ {main_call} }}\n",
                macros = extra.macros,
                n_decls = extra.n_decls,
                indirection = extra.indirection,
                def_header = extra.def_header,
                def_body = extra.def_body,
                main_call = extra.main_call,
            );
            let file = scratch.write(&format!("ex_{id}.cpp"), &src);

            for compat in [19u8, 22u8] {
                let args = [
                    "-std=c++20".to_owned(),
                    "-fsyntax-only".to_owned(),
                    format!("-fclang-compat={compat}"),
                    file.to_str().unwrap().to_owned(),
                ];
                let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
                    let ast = fe.ast;
                    let tu = NsRef::Real(ast.tu);
                    let p_ns = NsRef::Real(ns_decl(ast, &["P"]));
                    let inner_ns = NsRef::Real(ns_decl(ast, &["P", "N"]));
                    let plan_ns = ns_decl(ast, &["P", "plan"]);
                    let added = ast
                        .members(plan_ns)
                        .find(|&d| {
                            let dk = ast.decls.get(d).kind();
                            if paste.is_directive() {
                                dk == DeclKind::UsingDirective
                            } else if paste.is_rebind() {
                                extra.rebind.matches_kind(dk)
                            } else {
                                matches!(dk, DeclKind::TypeAlias | DeclKind::Typedef)
                            }
                        })
                        .unwrap();
                    let q_off = src.find("/*Q*/").unwrap();
                    let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q_off).unwrap());
                    let cf = NsCounterfactual { add: &[(p_ns, added)], ..NsCounterfactual::NONE };
                    let places = [(added, q_loc)];
                    let session = RequalSession::with_placements(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &cf,
                        &places,
                    )
                    .unwrap();
                    let f_id = ast
                        .written_refs
                        .iter()
                        .find(|&(_, r)| {
                            r.role == RefRole::Redecl
                                && r.entity.is_some_and(|e| {
                                    ast.decls
                                        .get(e)
                                        .name()
                                        .as_ident()
                                        .is_some_and(|s| ast.symbols().as_str(s) == "f")
                                })
                        })
                        .map(|(id, _)| id)
                        .unwrap();
                    let mut out = Vec::new();
                    for form in FormKind::ALL {
                        let edited = match form {
                            FormKind::Keep => {
                                respell_admissible(&session, f_id, 0, tu, false).ok().map(|p| {
                                    plain_edit_text(fe, &src, &p, false, f_id, q_off, &paste_text)
                                })
                            }
                            FormKind::PlainRooted => respell_admissible(
                                &session, f_id, 2, inner_ns, true,
                            )
                            .ok()
                            .map(|p| plain_edit_text(fe, &src, &p, true, f_id, q_off, &paste_text)),
                            FormKind::Unrooted => respell_namespace_declarator_admissible(
                                &session,
                                f_id,
                                2,
                                inner_ns,
                                MemberDeclaratorForm::Unrooted,
                            )
                            .ok()
                            .map(|e| {
                                member_edit_text(
                                    fe,
                                    &src,
                                    &e,
                                    MemberDeclaratorForm::Unrooted,
                                    q_off,
                                    &paste_text,
                                )
                            }),
                            FormKind::ParenthesizedRooted => {
                                respell_namespace_declarator_admissible(
                                    &session,
                                    f_id,
                                    2,
                                    inner_ns,
                                    MemberDeclaratorForm::ParenthesizedRooted,
                                )
                                .ok()
                                .map(|e| {
                                    member_edit_text(
                                        fe,
                                        &src,
                                        &e,
                                        MemberDeclaratorForm::ParenthesizedRooted,
                                        q_off,
                                        &paste_text,
                                    )
                                })
                            }
                            FormKind::TrailingReturn => respell_namespace_declarator_admissible(
                                &session,
                                f_id,
                                2,
                                inner_ns,
                                MemberDeclaratorForm::TrailingReturn,
                            )
                            .ok()
                            .map(|e| {
                                member_edit_text(
                                    fe,
                                    &src,
                                    &e,
                                    MemberDeclaratorForm::TrailingReturn,
                                    q_off,
                                    &paste_text,
                                )
                            }),
                        };
                        if let Some(text) = edited {
                            out.push((form, text));
                        }
                    }
                    out
                })
                .unwrap();
                assert_eq!(rep.errors, 0, "{id} c{compat}: {:?}", rep.first_error);
                let edits = rep.value.unwrap();
                if paste == PasteKind::RebindDirect && compat == 22 {
                    assert!(edits.is_empty(), "{id}: rebind must refuse all forms");
                    adversarial_samples.push((id.clone(), src.replacen("/*Q*/", &paste_text, 1)));
                }
                for (form, edited) in edits {
                    assert!(!paste.is_rebind(), "SOUNDNESS VIOLATION: {id} c{compat} {form:?}");
                    total_certified += 1;
                    if extra.label.starts_with("return_") && form == FormKind::TrailingReturn {
                        assert!(
                            edited.contains("auto ::P::N::f(int x) -> "),
                            "{id}: expected trailing return relocation:\n{edited}"
                        );
                        trailing_return_certified += 1;
                    }
                    let label = format!("{id}_{}", form.label());
                    verify_kiln_reelaboration(&scratch, &label, &edited, compat);
                    unique_clang_jobs.entry(edited).or_insert(label);
                }
            }
        }
    }

    let jobs: Vec<(usize, String, String)> =
        unique_clang_jobs.into_iter().enumerate().map(|(i, (s, l))| (i, l, s)).collect();
    std::thread::scope(|s| {
        for chunk in jobs.chunks(jobs.len().div_ceil(6).max(1)) {
            let scratch_ref = &scratch;
            s.spawn(move || {
                for (i, label, src) in chunk {
                    for compiler in ["clang++-19", "clang++-22"] {
                        run_clang_oracle(scratch_ref, compiler, &format!("ex{i}_{label}"), src)
                            .unwrap_or_else(|e| {
                                panic!(
                                    "SOUNDNESS VIOLATION on {label} under {compiler}:\n{e}\n{src}"
                                )
                            });
                    }
                }
            });
        }
    });

    for (id, adv) in &adversarial_samples {
        for compiler in ["clang++-19", "clang++-22"] {
            assert!(
                run_clang_oracle(&scratch, compiler, &format!("exadv_{id}"), adv).is_err(),
                "NON-VACUITY: {id} passed {compiler}"
            );
        }
    }
    assert!(total_certified > 0);
    assert!(
        trailing_return_certified >= 6,
        "expected return-type TrailingReturn certificates across compat 19 & 22, got {trailing_return_certified}"
    );
    eprintln!(
        "requal_diff extra summary: cells={} certified={} return_trailing={} clang_unique={} adversarial_refused={} elapsed={:.2}s",
        EXTRAS.len() * PasteKind::ALL.len(),
        total_certified,
        trailing_return_certified,
        jobs.len(),
        adversarial_samples.len(),
        start.elapsed().as_secs_f64(),
    );
}
