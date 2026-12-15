//! Generated differential harness for namespace-declarator requalification
//! certificates (WP-4744, `docs/design/own-signature-coverage.md`).
//!
//! Matrix dimensions:
//! 1. Indirection kind: `using` alias (plain, function-type, chained),
//!    `typedef` (single, declarator group), `constexpr` variable (typed,
//!    declarator group, pre/post-front value, pre/post-front `UnaryOperator`,
//!    `sizeof(W)`, arithmetic + ternary, full admitted `ExprKind` coverage),
//!    class content & identity (`sizeof(W)` pre/post-front, `alignof(W)`
//!    pre/post-front, member typedef `W::type`, identity-only `W*`), enum
//!    (`sizeof(E)` pre/post-front, cast/signedness, enumerator value
//!    pre/post-front), and template ADL & defaults (alias template ADL, class
//!    template default arg, variable template ADL, non-ADL `PlainBox<T>`).
//! 2. How the name is written: plain, object-like macro, function-like macro
//!    argument, `#include`, and own-signature macro shapes (`DEFP(P::T2 x)`,
//!    `SIGT x`, `NOINL void ...`, `VOID ...`, `DEFP(P::T2) x`, plus macro
//!    refusal controls for `InsideMacroInvocation` and `QualifierIsMacro`).
//! 3. Counterfactual paste: direct rebinding declaration, rebinding
//!    `using namespace` directive donor, benign direct declaration, benign
//!    `using namespace` directive donor, and qualifier-rebinding pastes.
//! 4. Definition scope & declarator form: global and in-namespace definitions
//!    across all 5 forms (`Keep`, `PlainRooted`, `Unrooted`,
//!    `ParenthesizedRooted`, `TrailingReturn`).
//!
//! Property checked for every certified `(cell, form)` at compat 19 and 22:
//! applying both the counterfactual paste and the certified declarator edit
//! yields a program where (a) Kiln re-elaboration at compat 19 and 22 succeeds
//! with 0 errors and binds the out-of-line definition to the exact original
//! entity and canonical signature, and (b) `clang++-19` and `clang++-22`
//! compile, link, and execute `main()` (which takes an exact function pointer
//! to the original overload and checks its runtime side effect) with exit 0.
//!
//! A separate matrix (`requal_diff_adl_call_qualification_matrix`, WP-5135)
//! qualifies unqualified calls whose overload resolution ran
//! argument-dependent lookup and checks every certified edit the same way.
//!
//! `requal_diff/dependent_calls.rs` (WP-5132) runs the same oracle over
//! `respell_admissible` for dependent calls qualified in a non-dependent
//! namespace (its own matrix is described there).

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprKind, TraitKind};
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::types::{ArgView, ExcSpec, TypeView};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId, ExprId, QualType};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    CHECK_SIG_EXPR_ADMITTED_KINDS, MemberDeclaratorEdit, MemberDeclaratorForm, RequalReason,
    RequalSession, respell_admissible, respell_namespace_declarator_admissible,
};
use kiln_source::Span;
use kiln_source::symbol::Symbol;

const CLANG_MAX_CONCURRENT: usize = 4;
const CLANG_COMPILE_TIMEOUT: Duration = Duration::from_secs(30);
const CLANG_RUN_TIMEOUT: Duration = Duration::from_secs(10);

struct Semaphore {
    slots: Mutex<usize>,
    cvar: Condvar,
}

impl Semaphore {
    const fn new(max: usize) -> Self {
        Self { slots: Mutex::new(max), cvar: Condvar::new() }
    }

    fn acquire(&self) -> SemaphoreGuard<'_> {
        let mut avail = self.slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while *avail == 0 {
            avail = self.cvar.wait(avail).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *avail -= 1;
        SemaphoreGuard(self)
    }
}

struct SemaphoreGuard<'a>(&'a Semaphore);

impl Drop for SemaphoreGuard<'_> {
    fn drop(&mut self) {
        let mut avail = self.0.slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *avail += 1;
        self.0.cvar.notify_one();
    }
}

static CLANG_SLOTS: Semaphore = Semaphore::new(CLANG_MAX_CONCURRENT);

/// Available clang oracles (`clang++-19`, `clang++-22`), skipping any binary
/// absent on `PATH` (`NotFound`) cleanly as in `tests/code_model.rs`.
fn available_clangs() -> &'static [&'static str] {
    static CLANGS: OnceLock<Vec<&'static str>> = OnceLock::new();
    CLANGS.get_or_init(|| {
        let mut found = Vec::new();
        for cc in ["clang++-19", "clang++-22"] {
            match Command::new(cc).arg("--version").output() {
                Ok(o) if o.status.success() => found.push(cc),
                Ok(_) => eprintln!("requal_diff: skipping {cc} (--version failed)"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    eprintln!("requal_diff: skipping absent oracle {cc}");
                }
                Err(e) => panic!("failed to probe {cc}: {e}"),
            }
        }
        found
    })
}

fn run_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
    err_path: &PathBuf,
    desc: &str,
) -> Result<(), String> {
    let err_file = std::fs::File::create(err_path)
        .unwrap_or_else(|e| panic!("failed to create {}: {e}", err_path.display()));
    cmd.stdout(Stdio::null()).stderr(Stdio::from(err_file));
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("{desc}: binary not found ({e})"));
        }
        Err(e) => panic!("{desc}: failed to spawn: {e}"),
    };
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) =
            child.try_wait().unwrap_or_else(|e| panic!("{desc}: try_wait failed: {e}"))
        {
            if status.success() {
                return Ok(());
            }
            let stderr = std::fs::read_to_string(err_path).unwrap_or_default();
            return Err(format!("{desc} exited with {:?}:\n{stderr}", status.code()));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let stderr = std::fs::read_to_string(err_path).unwrap_or_default();
            panic!("{desc} timed out after {timeout:?}:\n{stderr}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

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
    ConstexprPreFrontValue,
    ConstexprPostFrontValue,
    ConstexprPreFrontUnary,
    ConstexprPostFrontUnary,
    ConstexprSizeofClass,
    ConstexprArithTernary,
    ConstexprAllExprKinds,
    ClassSizeof,
    ClassPreFrontSizeof,
    ClassAlignof,
    ClassPreFrontAlignof,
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
    const ALL: [Self; 31] = [
        Self::UsingAlias,
        Self::UsingFnType,
        Self::UsingChained,
        Self::TypedefSingle,
        Self::TypedefGroup,
        Self::ConstexprTyped,
        Self::ConstexprGroup,
        Self::ConstexprPreFrontValue,
        Self::ConstexprPostFrontValue,
        Self::ConstexprPreFrontUnary,
        Self::ConstexprPostFrontUnary,
        Self::ConstexprSizeofClass,
        Self::ConstexprArithTernary,
        Self::ConstexprAllExprKinds,
        Self::ClassSizeof,
        Self::ClassPreFrontSizeof,
        Self::ClassAlignof,
        Self::ClassPreFrontAlignof,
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
            Self::ConstexprPreFrontValue => "constexpr_pre_front_value",
            Self::ConstexprPostFrontValue => "constexpr_post_front_value",
            Self::ConstexprPreFrontUnary => "constexpr_pre_front_unary",
            Self::ConstexprPostFrontUnary => "constexpr_post_front_unary",
            Self::ConstexprSizeofClass => "constexpr_sizeof_class",
            Self::ConstexprArithTernary => "constexpr_arith_ternary",
            Self::ConstexprAllExprKinds => "constexpr_all_expr_kinds",
            Self::ClassSizeof => "class_sizeof",
            Self::ClassPreFrontSizeof => "class_pre_front_sizeof",
            Self::ClassAlignof => "class_alignof",
            Self::ClassPreFrontAlignof => "class_pre_front_alignof",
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
            | Self::ConstexprPreFrontValue
            | Self::ConstexprPostFrontValue
            | Self::ConstexprPreFrontUnary
            | Self::ConstexprPostFrontUnary
            | Self::ConstexprSizeofClass
            | Self::ConstexprArithTernary
            | Self::ConstexprAllExprKinds => "constexpr",
            Self::ClassSizeof
            | Self::ClassPreFrontSizeof
            | Self::ClassAlignof
            | Self::ClassPreFrontAlignof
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
            Self::ConstexprPreFrontValue
                | Self::ConstexprPreFrontUnary
                | Self::ConstexprAllExprKinds
                | Self::ClassPreFrontSizeof
                | Self::ClassPreFrontAlignof
                | Self::EnumPreFrontSizeof
                | Self::EnumPreFrontValue
        )
    }

    /// Post-front kinds that the checker intentionally refuses on every paste
    /// (class/enum content, explicit casts, member typedefs in post-front
    /// classes, or post-front template instantiations/ADL).
    const fn is_refusal_only_post_front(self) -> bool {
        matches!(
            self,
            Self::ConstexprSizeofClass
                | Self::ClassSizeof
                | Self::ClassAlignof
                | Self::ClassMemberTypedef
                | Self::EnumSizeof
                | Self::EnumCastSignedness
                | Self::EnumValue
                | Self::AliasTemplateAdl
                | Self::GlobalAdlAlias
                | Self::ClassTemplateDefault
                | Self::VarTemplateAdl
                | Self::GlobalAdlVar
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

    /// Exact expected certify/refuse verdict for `(self, mode, paste)` across
    /// all 5 declarator forms at compat 19 and 22. Pinning every cell catches
    /// regressions in either direction (silent over-refusal OR unsound
    /// over-certification).
    const fn expected_certifies(self, mode: WrittenMode, paste: PasteKind) -> bool {
        if self.is_pre_front() || matches!(self, Self::ClassIdentityPtr) {
            // Pre-front definitions and identity-only class pointers are
            // unaffected by any paste at `/*Q*/`.
            return true;
        }
        if self.is_refusal_only_post_front() {
            return false;
        }
        // Remaining post-front kinds (`using`, `typedef`, `constexpr`, and
        // non-ADL `PlainBox<T>` alias):
        if paste.is_rebind() {
            return false;
        }
        match paste {
            PasteKind::BenignDirect => true,
            // Under a `using namespace` directive, `lookup.decl_stable` for
            // post-front `using`/`typedef` (and macro-located RHS rows via
            // `ΔNames`) conservatively refuses; plain/`#include` post-front
            // `constexpr` variables run exact positioned lookup per row and
            // certify!
            PasteKind::BenignDirective => match mode {
                WrittenMode::Plain | WrittenMode::Include => matches!(
                    self,
                    Self::ConstexprTyped
                        | Self::ConstexprGroup
                        | Self::ConstexprPostFrontValue
                        | Self::ConstexprPostFrontUnary
                        | Self::ConstexprArithTernary
                ),
                WrittenMode::ObjMacro | WrittenMode::FnMacro => false,
            },
            PasteKind::RebindDirect | PasteKind::RebindDirective => false,
        }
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

#[derive(Clone, Copy, Debug)]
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

#[allow(clippy::too_many_lines, reason = "data table over all 31 indirection variants")]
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
        IndirectionKind::ConstexprPreFrontValue | IndirectionKind::ConstexprPostFrontValue => {
            KindSpec {
                rebind: RebindSpec::VarEight,
                pre_n: "",
                n_decls: "void f(int (&)[4]); void f(int (&)[8]);",
                indirection_tpl: "constexpr int K = $V;",
                def_param: "int (&x)[P::K]",
                main_call: "void (*fp)(int (&)[4]) = &P::N::f; int a[4] = {}; fp(a);",
            }
        }
        IndirectionKind::ConstexprPreFrontUnary => KindSpec {
            rebind: RebindSpec::VarEight,
            pre_n: "",
            n_decls: "void f(int (&)[9]); void f(int (&)[17]);",
            indirection_tpl: "constexpr int K = $V;",
            def_param: "int (&x)[-(-P::K) + (~(~P::K) - P::K) + (+P::K) + !(!P::K)]",
            main_call: "void (*fp)(int (&)[9]) = &P::N::f; int a[9] = {}; fp(a);",
        },
        IndirectionKind::ConstexprPostFrontUnary => KindSpec {
            rebind: RebindSpec::VarEight,
            pre_n: "",
            n_decls: "void f(int (&)[5]); void f(int (&)[9]);",
            indirection_tpl: "constexpr int K = $V;",
            def_param: "int (&x)[-(-P::K) + !(!P::K)]",
            main_call: "void (*fp)(int (&)[5]) = &P::N::f; int a[5] = {}; fp(a);",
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
        // Exercises every literal/leaf/operator/trait `ExprKind` in
        // `CHECK_SIG_EXPR_ADMITTED_KINDS` (including `FloatingLiteral`,
        // `CharacterLiteral`, `StringLiteral`, `CXXBoolLiteralExpr`,
        // `CXXNullPtrLiteralExpr`, `GNUNullExpr`, `ConstantExpr` via
        // `noexcept(P::K > 0)`, and `SubstNonTypeTemplateParmExpr` via
        // `PreArr` = `PreBox<6>::Arr`).
        IndirectionKind::ConstexprAllExprKinds => KindSpec {
            rebind: RebindSpec::VarEight,
            pre_n: "",
            n_decls: "void f(int (&)[6], PreArr, void (*)() noexcept(true)); void f(int (&)[10], PreArr, void (*)() noexcept(true));",
            indirection_tpl: "constexpr int K = $V;",
            def_param: "int (&x)[P::K + (true ? 1 : 0) + ('b' - 'a') + (sizeof(1.0) - sizeof(1.0)) + (sizeof(\"abc\") - sizeof(\"abc\")) + (sizeof(nullptr) - sizeof(nullptr)) + (sizeof(__null) - sizeof(__null))], PreArr y, void (*cb)() noexcept(P::K > 0)",
            main_call: "void (*fp)(int (&)[6], PreArr, void (*)() noexcept(true)) = &P::N::f; int a[6] = {}; fp(a, a, nullptr);",
        },
        IndirectionKind::ClassSizeof | IndirectionKind::ClassPreFrontSizeof => KindSpec {
            rebind: RebindSpec::TypeLong,
            pre_n: "",
            n_decls: "void f(int (&)[sizeof(int)]); void f(int (&)[sizeof(long)]);",
            indirection_tpl: "struct W { $T m; };",
            def_param: "int (&x)[sizeof(P::W)]",
            main_call: "void (*fp)(int (&)[sizeof(int)]) = &P::N::f; int a[sizeof(int)] = {}; fp(a);",
        },
        IndirectionKind::ClassAlignof | IndirectionKind::ClassPreFrontAlignof => KindSpec {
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
         template<int N> struct PreBox {{ using Arr = int (&)[N]; }};\n\
         using PreArr = PreBox<6>::Arr;\n\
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
         void P::N::f({def_param}) {{ (void)x; {extra_void}g = 42; }}\n\
         int main() {{ {main_call} return g == 42 ? 0 : 1; }}\n",
        pre_n = spec.pre_n,
        n_decls = spec.n_decls,
        def_param = spec.def_param,
        extra_void =
            if kind == IndirectionKind::ConstexprAllExprKinds { "(void)y; (void)cb; " } else { "" },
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

fn find_f_redecl(ast: &Ast) -> WrittenRefId {
    ast.written_refs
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
        .map_or_else(|| panic!("missing f Redecl row"), |(id, _)| id)
}

fn find_f_body(ast: &Ast) -> DeclId {
    let f_sym = ast.symbols().intern("f");
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Function
                && ast.decls.get(d).name().as_ident() == Some(f_sym)
                && ast.decls.function(d).is_some_and(|f| f.body.is_some())
        })
        .expect("missing f body")
}

/// Walks every signature expression reachable from function definition
/// `def_decl` (matching `check_sig_type` / `check_sig_expr`: function type
/// `ConstantArray::size_expr`, `NoexceptExpr`, `TemplateSpecialization`
/// underlying & template-argument expressions, and `Var` initializers
/// referenced by `DeclRefExpr`), recording every [`ExprKind`] and
/// [`TraitKind`] encountered in certified edits (F4 tripwire).
#[allow(clippy::too_many_lines, reason = "AST type and expression traversal for F4 tripwire")]
fn collect_certified_sig_expr_kinds(
    ast: &Ast,
    def_decl: DeclId,
    kinds: &mut HashSet<ExprKind>,
    traits: &mut HashSet<TraitKind>,
) {
    fn visit_expr(
        ast: &Ast,
        expr: ExprId,
        kinds: &mut HashSet<ExprKind>,
        traits: &mut HashSet<TraitKind>,
        seen_exprs: &mut BTreeSet<ExprId>,
        seen_vars: &mut BTreeSet<DeclId>,
        seen_tys: &mut BTreeSet<QualType>,
    ) {
        if !seen_exprs.insert(expr) {
            return;
        }
        let node = ast.exprs.get(expr);
        let k = node.kind();
        kinds.insert(k);
        if k == ExprKind::UnaryExprOrTypeTraitExpr {
            traits.insert(ast.exprs.trait_kind(expr));
            if let Some(t) = ast.exprs.trait_type_arg(expr) {
                visit_ty(ast, t, kinds, traits, seen_exprs, seen_vars, seen_tys);
            }
        }
        if k == ExprKind::DeclRefExpr {
            let target = ast.exprs.decl(expr);
            if ast.decls.get(target).kind() == DeclKind::Var
                && seen_vars.insert(target)
                && let Some(init) = ast.decls.var(target).and_then(|v| v.init)
            {
                visit_expr(ast, init, kinds, traits, seen_exprs, seen_vars, seen_tys);
            }
        }
        let mut children = Vec::new();
        ast.exprs.children_into(expr, &ast.lists, &mut children);
        for c in children {
            visit_expr(ast, c, kinds, traits, seen_exprs, seen_vars, seen_tys);
        }
    }

    fn visit_ty(
        ast: &Ast,
        qt: QualType,
        kinds: &mut HashSet<ExprKind>,
        traits: &mut HashSet<TraitKind>,
        seen_exprs: &mut BTreeSet<ExprId>,
        seen_vars: &mut BTreeSet<DeclId>,
        seen_tys: &mut BTreeSet<QualType>,
    ) {
        if !seen_tys.insert(qt) {
            return;
        }
        match ast.types.view(qt.ty()) {
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::IncompleteArray(p)
            | TypeView::Paren(p)
            | TypeView::Attributed { modified: p, .. }
            | TypeView::Decayed { original: p, .. }
            | TypeView::SubstTemplateTypeParm { replacement: p, .. }
            | TypeView::PackExpansion { pattern: p, .. } => {
                visit_ty(ast, p, kinds, traits, seen_exprs, seen_vars, seen_tys);
            }
            TypeView::QualifiedArray { base, .. } => {
                visit_ty(
                    ast,
                    QualType::new(base, 0),
                    kinds,
                    traits,
                    seen_exprs,
                    seen_vars,
                    seen_tys,
                );
            }
            TypeView::MemberPointer { pointee, class } => {
                visit_ty(ast, pointee, kinds, traits, seen_exprs, seen_vars, seen_tys);
                visit_ty(
                    ast,
                    QualType::new(class, 0),
                    kinds,
                    traits,
                    seen_exprs,
                    seen_vars,
                    seen_tys,
                );
            }
            TypeView::ConstantArray(a) => {
                visit_ty(ast, a.elem, kinds, traits, seen_exprs, seen_vars, seen_tys);
                if let Some(expr) = a.size_expr {
                    visit_expr(ast, expr, kinds, traits, seen_exprs, seen_vars, seen_tys);
                }
            }
            TypeView::Elaborated { named, .. } => {
                visit_ty(ast, named, kinds, traits, seen_exprs, seen_vars, seen_tys);
            }
            TypeView::Typedef { underlying, .. } => {
                visit_ty(ast, underlying, kinds, traits, seen_exprs, seen_vars, seen_tys);
            }
            TypeView::Function(p) => {
                if let ExcSpec::NoexceptExpr { expr, .. } = ast.types.exc_spec(&p) {
                    visit_expr(ast, expr, kinds, traits, seen_exprs, seen_vars, seen_tys);
                }
                visit_ty(ast, p.ret(), kinds, traits, seen_exprs, seen_vars, seen_tys);
                for &param in ast.types.params(&p) {
                    visit_ty(ast, param, kinds, traits, seen_exprs, seen_vars, seen_tys);
                }
            }
            TypeView::TemplateSpecialization { args, underlying, .. } => {
                for arg in ast.types.args(args) {
                    match arg.view() {
                        ArgView::Type(t) | ArgView::Value { ty: t, .. } => {
                            visit_ty(ast, t, kinds, traits, seen_exprs, seen_vars, seen_tys);
                        }
                        ArgView::Expr { expr, .. } => {
                            visit_expr(ast, expr, kinds, traits, seen_exprs, seen_vars, seen_tys);
                        }
                        _ => {}
                    }
                }
                if let Some(u) = underlying {
                    visit_ty(ast, u, kinds, traits, seen_exprs, seen_vars, seen_tys);
                }
            }
            _ => {}
        }
    }

    let mut seen_exprs = BTreeSet::new();
    let mut seen_vars = BTreeSet::new();
    let mut seen_tys = BTreeSet::new();
    if let Some(ty) = ast.decls.get(def_decl).ty() {
        visit_ty(ast, ty, kinds, traits, &mut seen_exprs, &mut seen_vars, &mut seen_tys);
    }
    if let Some(f) = ast.decls.function(def_decl) {
        for p in ast.lists.iter::<DeclId>(f.params) {
            if let Some(ty) = ast.decls.get(p).ty() {
                visit_ty(ast, ty, kinds, traits, &mut seen_exprs, &mut seen_vars, &mut seen_tys);
            }
        }
    }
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

fn retained_suffix(written: &str, skip_components: u8) -> &str {
    let mut s = written.strip_prefix("::").unwrap_or(written);
    for _ in 0..skip_components {
        let idx = s.find("::").unwrap_or_else(|| panic!("expected :: in {written:?}"));
        s = &s[(idx + 2)..];
    }
    s
}

#[allow(clippy::too_many_arguments)]
fn member_edit_text(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    edit: &MemberDeclaratorEdit,
    form: MemberDeclaratorForm,
    q_off: usize,
    paste_text: &str,
    expected_written_id: &str,
    skip_components: u8,
) -> String {
    let id = offsets(fe, edit.declarator_id);
    let written = &src[id.clone()];
    assert_eq!(written, expected_written_id, "unexpected declarator id {written:?}");
    let suffix = retained_suffix(written, skip_components);
    let prefix =
        spell_prefix(fe.ast, &edit.namespace_prefix, form != MemberDeclaratorForm::Unrooted);
    let mut qual = format!("{prefix}{suffix}");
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

#[allow(clippy::too_many_arguments)]
fn plain_edit_text(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    prefix: &[Symbol],
    rooted: bool,
    q_off: usize,
    paste_text: &str,
    written_id: &str,
    skip_components: u8,
) -> String {
    let q_edit = (q_off..(q_off + "/*Q*/".len()), paste_text.to_owned());
    if !rooted && prefix.is_empty() {
        return apply_edits(src, vec![q_edit]);
    }
    let needle = format!("{written_id}(");
    let decl_off = src.find(&needle).unwrap_or_else(|| panic!("missing {needle:?} in:\n{src}"));
    let suffix = retained_suffix(written_id, skip_components);
    let replacement = format!("{}{suffix}", spell_prefix(fe.ast, prefix, rooted));
    apply_edits(src, vec![q_edit, (decl_off..(decl_off + written_id.len()), replacement)])
}

#[allow(clippy::too_many_arguments)]
fn query_all_forms(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    f_id: WrittenRefId,
    skip_components: u8,
    keep_scope: NsRef,
    target_ns: NsRef,
    src: &str,
    q_off: usize,
    paste_text: &str,
    written_id: &str,
) -> Vec<(FormKind, Result<String, RequalReason>)> {
    FormKind::ALL
        .into_iter()
        .map(|form| {
            let res = match form {
                FormKind::Keep => respell_admissible(session, f_id, 0, keep_scope, false)
                    .map(|p| plain_edit_text(fe, src, &p, false, q_off, paste_text, written_id, 0)),
                FormKind::PlainRooted => {
                    respell_admissible(session, f_id, skip_components, target_ns, true).map(|p| {
                        plain_edit_text(
                            fe,
                            src,
                            &p,
                            true,
                            q_off,
                            paste_text,
                            written_id,
                            skip_components,
                        )
                    })
                }
                FormKind::Unrooted => respell_namespace_declarator_admissible(
                    session,
                    f_id,
                    skip_components,
                    target_ns,
                    MemberDeclaratorForm::Unrooted,
                )
                .map(|e| {
                    member_edit_text(
                        fe,
                        src,
                        &e,
                        MemberDeclaratorForm::Unrooted,
                        q_off,
                        paste_text,
                        written_id,
                        skip_components,
                    )
                }),
                FormKind::ParenthesizedRooted => respell_namespace_declarator_admissible(
                    session,
                    f_id,
                    skip_components,
                    target_ns,
                    MemberDeclaratorForm::ParenthesizedRooted,
                )
                .map(|e| {
                    member_edit_text(
                        fe,
                        src,
                        &e,
                        MemberDeclaratorForm::ParenthesizedRooted,
                        q_off,
                        paste_text,
                        written_id,
                        skip_components,
                    )
                }),
                FormKind::TrailingReturn => respell_namespace_declarator_admissible(
                    session,
                    f_id,
                    skip_components,
                    target_ns,
                    MemberDeclaratorForm::TrailingReturn,
                )
                .map(|e| {
                    member_edit_text(
                        fe,
                        src,
                        &e,
                        MemberDeclaratorForm::TrailingReturn,
                        q_off,
                        paste_text,
                        written_id,
                        skip_components,
                    )
                }),
            };
            (form, res)
        })
        .collect()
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
        let def_decl = find_f_body(ast);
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
    let _permit = CLANG_SLOTS.acquire();
    let cpp = scratch.write(&format!("{tag}_{compiler}.cpp"), src);
    let bin = scratch.0.join(format!("{tag}_{compiler}.out"));
    let build_err = scratch.0.join(format!("{tag}_{compiler}.build.err"));
    let mut build = Command::new(compiler);
    build.args(["-std=c++20", "-I"]).arg(&scratch.0).arg("-o").arg(&bin).arg(&cpp);
    run_with_timeout(&mut build, CLANG_COMPILE_TIMEOUT, &build_err, &format!("{compiler} build"))?;

    let run_err = scratch.0.join(format!("{tag}_{compiler}.run.err"));
    let mut run = Command::new(&bin);
    run_with_timeout(&mut run, CLANG_RUN_TIMEOUT, &run_err, &format!("{compiler} run"))
}

fn run_clang_batch(
    scratch: &Scratch,
    prefix: &str,
    jobs: &[(usize, String, String)],
    expect_ok: bool,
) {
    let clangs = available_clangs();
    if clangs.is_empty() || jobs.is_empty() {
        return;
    }
    let workers = CLANG_MAX_CONCURRENT.min(jobs.len()).max(1);
    let chunk_size = jobs.len().div_ceil(workers).max(1);
    std::thread::scope(|s| {
        for chunk in jobs.chunks(chunk_size) {
            s.spawn(move || {
                for (idx, label, src) in chunk {
                    for &compiler in clangs {
                        let res = run_clang_oracle(
                            scratch,
                            compiler,
                            &format!("{prefix}{idx}_{label}"),
                            src,
                        );
                        if expect_ok {
                            if let Err(err) = res {
                                panic!(
                                    "SOUNDNESS VIOLATION: certified {label} failed {compiler} oracle:\n{err}\n--- source ---\n{src}"
                                );
                            }
                        } else {
                            assert!(
                                res.is_err(),
                                "NON-VACUITY FAILURE: adversarial rebind {label} unexpectedly passed {compiler}!\n--- source ---\n{src}"
                            );
                        }
                    }
                }
            });
        }
    });
}

/// WP-4744 differential harness: generates the 4-dimensional matrix
/// (`IndirectionKind` x `WrittenMode` x `PasteKind` x 5 declarator forms),
/// pins the exact certify/refuse verdict per `(kind, mode, paste)`, checks
/// per-kind non-vacuity, asserts every `ExprKind` in
/// `CHECK_SIG_EXPR_ADMITTED_KINDS` (plus `SizeOf` and `AlignOf`) appears in
/// certified signature ASTs, and verifies `certified => same entity` against
/// both Kiln re-elaboration (compat 19 and 22) and `clang++-19`/`clang++-22`
/// compile+link+run (plus mode-wide adversarial clang failure checks).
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
    let mut certified_by_kind: BTreeMap<IndirectionKind, usize> = BTreeMap::new();
    let mut refused_by_kind: BTreeMap<IndirectionKind, usize> = BTreeMap::new();
    let mut covered_expr_kinds: HashSet<ExprKind> = HashSet::new();
    let mut covered_traits: HashSet<TraitKind> = HashSet::new();

    // Mode-wide adversarial samples: at least one refused `RebindDirect` cell
    // per `(kind, mode)` AND one refused `RebindDirective` cell per
    // directive-sensitive `kind`.
    let mut refused_mode_samples: BTreeMap<(IndirectionKind, WrittenMode), (String, String)> =
        BTreeMap::new();
    let mut refused_directive_samples: BTreeMap<IndirectionKind, (String, String)> =
        BTreeMap::new();

    // Deduplicate unique edited source texts for clang compile+link+run while
    // retaining one descriptive label per unique edited source.
    let mut unique_clang_jobs: BTreeMap<String, String> = BTreeMap::new();
    let mut kiln_reelab_checked = 0usize;

    for case in &cases {
        let src_path = scratch.write(&format!("case_{}.cpp", case.id), &case.main_src);
        let spec = kind_spec(case.kind);
        let expected_certify = case.kind.expected_certifies(case.mode, case.paste);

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

                let f_id = find_f_redecl(ast);
                let results = query_all_forms(
                    fe,
                    &session,
                    f_id,
                    2,
                    tu,
                    inner_ns,
                    &case.main_src,
                    q_off,
                    &case.paste_text,
                    "P::N::f",
                );
                let mut expr_kinds = HashSet::new();
                let mut expr_traits = HashSet::new();
                if results.iter().any(|(_, r)| r.is_ok()) {
                    let def_decl = find_f_body(ast);
                    collect_certified_sig_expr_kinds(
                        ast,
                        def_decl,
                        &mut expr_kinds,
                        &mut expr_traits,
                    );
                }
                (results, expr_kinds, expr_traits)
            })
            .unwrap();
            assert_eq!(
                rep.errors, 0,
                "{}: original TU failed c{compat}: {:?}",
                case.id, rep.first_error
            );
            let (results, expr_kinds, expr_traits) = rep.value.unwrap();

            total_queries += FormKind::ALL.len();
            let certified_edits: Vec<(FormKind, String)> = results
                .iter()
                .filter_map(|(f, r)| r.as_ref().ok().map(|s| (*f, s.clone())))
                .collect();

            // Pin exact expected certify/refuse verdict per `(kind, mode, paste)`.
            if expected_certify {
                assert_eq!(
                    certified_edits.len(),
                    FormKind::ALL.len(),
                    "UNEXPECTED REFUSAL: {} c{compat} expected all 5 forms to certify, got {results:?}",
                    case.id
                );
            } else {
                assert!(
                    certified_edits.is_empty(),
                    "UNEXPECTED CERTIFICATION: {} c{compat} expected all 5 forms to refuse, got {} certified",
                    case.id,
                    certified_edits.len()
                );
            }

            if certified_edits.is_empty() {
                *refused_by_kind.entry(case.kind).or_default() += FormKind::ALL.len();
                if compat == 22 && case.kind.rebind_changes_signature(case.paste) {
                    let adversarial = case.main_src.replacen("/*Q*/", &case.paste_text, 1);
                    if case.paste == PasteKind::RebindDirect {
                        refused_mode_samples
                            .entry((case.kind, case.mode))
                            .or_insert_with(|| (case.id.clone(), adversarial));
                    } else if case.paste == PasteKind::RebindDirective
                        && case.mode == WrittenMode::Plain
                    {
                        refused_directive_samples
                            .entry(case.kind)
                            .or_insert_with(|| (case.id.clone(), adversarial));
                    }
                }
            } else {
                covered_expr_kinds.extend(expr_kinds);
                covered_traits.extend(expr_traits);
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
                *certified_by_kind.entry(case.kind).or_default() += 1;

                let label = format!("{}_{}", case.id, form.label());
                if kiln_seen_this_cell.insert(edited_src.clone()) {
                    verify_kiln_reelaboration(&scratch, &label, &edited_src, compat);
                    kiln_reelab_checked += 1;
                }
                unique_clang_jobs.entry(edited_src).or_insert(label);
            }
        }
    }

    // Run clang++-19 and clang++-22 compile + link + execute oracle across all
    // unique certified edited sources (bounded by `CLANG_SLOTS`).
    let jobs: Vec<(usize, String, String)> = unique_clang_jobs
        .into_iter()
        .enumerate()
        .map(|(idx, (src, label))| (idx, label, src))
        .collect();
    let clang_unique = jobs.len();
    run_clang_batch(&scratch, "c", &jobs, true);

    // Mode-wide adversarial non-vacuity: verify that applying the uncertified
    // rebinding edit fails under BOTH clang++-19 and clang++-22 for EVERY
    // `(rebind-sensitive kind, mode)` AND for EVERY directive-sensitive kind.
    let expected_direct_rebind_pairs = IndirectionKind::ALL
        .iter()
        .filter(|k| k.rebind_changes_signature(PasteKind::RebindDirect))
        .count()
        * WrittenMode::ALL.len();
    assert_eq!(
        refused_mode_samples.len(),
        expected_direct_rebind_pairs,
        "expected an adversarial RebindDirect sample for every (rebind-sensitive kind, written mode)"
    );
    let expected_dir_rebind_kinds = IndirectionKind::ALL
        .iter()
        .filter(|k| k.rebind_changes_signature(PasteKind::RebindDirective))
        .count();
    assert_eq!(
        refused_directive_samples.len(),
        expected_dir_rebind_kinds,
        "expected an adversarial RebindDirective sample for every directive-sensitive kind"
    );

    let adv_jobs: Vec<(usize, String, String)> = refused_mode_samples
        .into_values()
        .chain(refused_directive_samples.into_values())
        .enumerate()
        .map(|(idx, (id, src))| (idx, id, src))
        .collect();
    let adv_count = adv_jobs.len();
    run_clang_batch(&scratch, "adv", &adv_jobs, false);

    // Per-kind non-vacuity assertions (F2).
    for kind in IndirectionKind::ALL {
        let cert = certified_by_kind.get(&kind).copied().unwrap_or(0);
        let refu = refused_by_kind.get(&kind).copied().unwrap_or(0);
        if kind.is_refusal_only_post_front() {
            assert_eq!(cert, 0, "refusal-only kind {kind:?} unexpectedly certified {cert} cells");
            assert_eq!(
                refu,
                WrittenMode::ALL.len() * PasteKind::ALL.len() * FormKind::ALL.len() * 2,
                "refusal-only kind {kind:?} missing refused cells"
            );
        } else {
            assert!(cert > 0, "certifying kind {kind:?} never certified any cell");
        }
    }

    // Non-vacuity across all forms, modes, categories, and pastes.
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
    for paste in PasteKind::ALL {
        assert!(
            certified_by_paste.get(&paste).copied().unwrap_or(0) > 0,
            "paste {paste:?} never certified"
        );
    }

    // Real tripwire (F4): EVERY admitted `ExprKind` in `check_sig_expr` (plus
    // both `TraitKind::SizeOf` and `TraitKind::AlignOf`) must appear in the
    // parsed AST of at least one certified edit!
    for &admitted in CHECK_SIG_EXPR_ADMITTED_KINDS {
        assert!(
            covered_expr_kinds.contains(&admitted),
            "TRIPWIRE FAILURE (F4): admitted ExprKind::{admitted:?} in check_sig_expr was NEVER exercised in any certified edit! covered={covered_expr_kinds:?}"
        );
    }
    for required_trait in [TraitKind::SizeOf, TraitKind::AlignOf] {
        assert!(
            covered_traits.contains(&required_trait),
            "TRIPWIRE FAILURE (F4): admitted TraitKind::{required_trait:?} was NEVER exercised in any certified edit! covered={covered_traits:?}"
        );
    }

    eprintln!(
        "requal_diff matrix: cells={} queries={} certified={} kiln_reelab={} clang_unique={} (x{} oracles) adversarial_refused={} covered_expr_kinds={}/{} elapsed={:.2}s\n  by_form={certified_by_form:?}\n  by_mode={certified_by_mode:?}\n  by_cat={certified_by_cat:?}\n  by_paste={certified_by_paste:?}",
        cases.len(),
        total_queries,
        total_certified,
        kiln_reelab_checked,
        clang_unique,
        available_clangs().len(),
        adv_count,
        CHECK_SIG_EXPR_ADMITTED_KINDS.len(),
        covered_expr_kinds.len(),
        start.elapsed().as_secs_f64(),
    );
}

/// Companion differential matrix covering (a) whole declarations expanded from
/// function-like macros (`ALIAS(T2, T)`, `TD(T, T2)`, `DEF_K(K, V)`) and
/// (b) non-void return-type indirections (`P::T2 P::N::f(int)`,
/// `P::W::type P::N::f(int)`) with pinned per-(extra, paste) verdicts across
/// all 4 pastes and all 5 forms.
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
        certifies_benign_direct: bool,
        certifies_benign_directive: bool,
        return_glues_plain_rooted: bool,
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
            certifies_benign_direct: true,
            certifies_benign_directive: false,
            return_glues_plain_rooted: false,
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
            certifies_benign_direct: true,
            certifies_benign_directive: false,
            return_glues_plain_rooted: false,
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
            certifies_benign_direct: true,
            certifies_benign_directive: false,
            return_glues_plain_rooted: false,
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
            certifies_benign_direct: true,
            certifies_benign_directive: false,
            return_glues_plain_rooted: true,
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
            certifies_benign_direct: true,
            certifies_benign_directive: false,
            return_glues_plain_rooted: true,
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
            certifies_benign_direct: true,
            certifies_benign_directive: false,
            return_glues_plain_rooted: true,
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
            certifies_benign_direct: false,
            certifies_benign_directive: false,
            return_glues_plain_rooted: true,
        },
    ];

    let start = Instant::now();
    let scratch = Scratch::new("macro-ret");

    let mut total_certified = 0usize;
    let mut trailing_return_certified = 0usize;
    let mut unique_clang_jobs: BTreeMap<String, String> = BTreeMap::new();
    let mut adversarial_samples: Vec<(usize, String, String)> = Vec::new();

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

            let base_certifies = match paste {
                PasteKind::BenignDirect => extra.certifies_benign_direct,
                PasteKind::BenignDirective => extra.certifies_benign_directive,
                PasteKind::RebindDirect | PasteKind::RebindDirective => false,
            };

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
                    let f_id = find_f_redecl(ast);
                    query_all_forms(
                        fe,
                        &session,
                        f_id,
                        2,
                        tu,
                        inner_ns,
                        &src,
                        q_off,
                        &paste_text,
                        "P::N::f",
                    )
                })
                .unwrap();
                assert_eq!(rep.errors, 0, "{id} c{compat}: {:?}", rep.first_error);
                let results = rep.value.unwrap();

                if paste.is_rebind() && compat == 22 {
                    let idx = adversarial_samples.len();
                    adversarial_samples.push((
                        idx,
                        id.clone(),
                        src.replacen("/*Q*/", &paste_text, 1),
                    ));
                }

                for (form, res) in results {
                    let expect_ok = base_certifies
                        && !(extra.return_glues_plain_rooted && form == FormKind::PlainRooted);
                    if expect_ok {
                        let edited = res.unwrap_or_else(|e| {
                            panic!("UNEXPECTED REFUSAL: {id} c{compat} {form:?}: {e:?}")
                        });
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
                    } else {
                        assert!(res.is_err(), "UNEXPECTED CERTIFICATION: {id} c{compat} {form:?}");
                    }
                }
            }
        }
    }

    let jobs: Vec<(usize, String, String)> =
        unique_clang_jobs.into_iter().enumerate().map(|(i, (s, l))| (i, l, s)).collect();
    run_clang_batch(&scratch, "ex", &jobs, true);
    run_clang_batch(&scratch, "exadv", &adversarial_samples, false);

    assert!(total_certified > 0);
    assert_eq!(
        trailing_return_certified, 6,
        "expected 3 return kinds x 1 benign direct paste x 2 compats = 6 TrailingReturn certs"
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

/// F1: Own-signature macro shapes (`check_sig_row_binding`'s macro-located
/// branch, `InsideMacroInvocation`, and `QualifierIsMacro`) across `using`,
/// `typedef`, and `constexpr` indirections x all 4 pastes x all 5 forms x
/// compat 19/22.
#[test]
#[allow(clippy::too_many_lines)]
fn requal_diff_own_signature_macro_matrix() {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum SigMacroShape {
        WholeParamFnMacro,
        ObjMacroParamType,
        PrefixAttrMacro,
        MacroReturnType,
        FnMacroParamType,
    }

    impl SigMacroShape {
        const ALL: [Self; 5] = [
            Self::WholeParamFnMacro,
            Self::ObjMacroParamType,
            Self::PrefixAttrMacro,
            Self::MacroReturnType,
            Self::FnMacroParamType,
        ];

        const fn label(self) -> &'static str {
            match self {
                Self::WholeParamFnMacro => "whole_param_fn_macro",
                Self::ObjMacroParamType => "obj_macro_param_type",
                Self::PrefixAttrMacro => "prefix_attr_macro",
                Self::MacroReturnType => "macro_return_type",
                Self::FnMacroParamType => "fn_macro_param_type",
            }
        }

        /// Whether this shape puts the signature's `P::T2`/`P::K` token inside
        /// a macro (exercising `check_sig_row_binding`'s macro-located branch,
        /// which conservatively refuses `using namespace` directives).
        const fn sig_ref_in_macro(self) -> bool {
            matches!(
                self,
                Self::WholeParamFnMacro | Self::ObjMacroParamType | Self::FnMacroParamType
            )
        }
    }

    #[derive(Clone, Copy, Debug)]
    struct IndCase {
        label: &'static str,
        rebind: RebindSpec,
        n_decls: &'static str,
        indirection: &'static str,
        sig_macro_def: &'static str,
        plain_param: &'static str,
        whole_param_macro: &'static str,
        obj_macro_param: &'static str,
        fn_macro_type_param: &'static str,
        main_call: &'static str,
    }

    const INDS: [IndCase; 3] = [
        IndCase {
            label: "using",
            rebind: RebindSpec::TypeLong,
            n_decls: "void f(int); void f(long);",
            indirection: "using T2 = T;",
            sig_macro_def: "#define SIGT P::T2\n",
            plain_param: "P::T2 x",
            whole_param_macro: "DEFP(P::T2 x)",
            obj_macro_param: "SIGT x",
            fn_macro_type_param: "DEFP(P::T2) x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndCase {
            label: "typedef",
            rebind: RebindSpec::TypeLong,
            n_decls: "void f(int); void f(long);",
            indirection: "typedef T T2;",
            sig_macro_def: "#define SIGT P::T2\n",
            plain_param: "P::T2 x",
            whole_param_macro: "DEFP(P::T2 x)",
            obj_macro_param: "SIGT x",
            fn_macro_type_param: "DEFP(P::T2) x",
            main_call: "void (*fp)(int) = &P::N::f; fp(1);",
        },
        IndCase {
            label: "constexpr",
            rebind: RebindSpec::VarEight,
            n_decls: "void f(int (&)[4]); void f(int (&)[8]);",
            indirection: "constexpr int K = V;",
            sig_macro_def: "#define SIGK P::K\n",
            plain_param: "int (&x)[P::K]",
            whole_param_macro: "DEFP(int (&x)[P::K])",
            obj_macro_param: "int (&x)[SIGK]",
            fn_macro_type_param: "int (&x)[DEFP(P::K)]",
            main_call: "void (*fp)(int (&)[4]) = &P::N::f; int a[4] = {}; fp(a);",
        },
    ];

    let start = Instant::now();
    let scratch = Scratch::new("own-sig-macro");
    let mut total_certified = 0usize;
    let mut certified_by_shape: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut unique_clang_jobs: BTreeMap<String, String> = BTreeMap::new();
    let mut adversarial_jobs: Vec<(usize, String, String)> = Vec::new();

    for ind in &INDS {
        for shape in SigMacroShape::ALL {
            for paste in PasteKind::ALL {
                let rebind_decl = ind.rebind.decl();
                let (plan_decl, paste_text) = match paste {
                    PasteKind::RebindDirect => (rebind_decl, format!("{rebind_decl}\n")),
                    PasteKind::RebindDirective => {
                        ("using namespace rebind_ns;", "using namespace rebind_ns;\n".to_owned())
                    }
                    PasteKind::BenignDirect => {
                        ("using Unrelated = double;", "using Unrelated = double;\n".to_owned())
                    }
                    PasteKind::BenignDirective => (
                        "using namespace harmless_ns;",
                        "using namespace harmless_ns;\n".to_owned(),
                    ),
                };
                let def_line = match shape {
                    SigMacroShape::WholeParamFnMacro => {
                        format!("void P::N::f({}) {{ (void)x; g = 42; }}", ind.whole_param_macro)
                    }
                    SigMacroShape::ObjMacroParamType => {
                        format!("void P::N::f({}) {{ (void)x; g = 42; }}", ind.obj_macro_param)
                    }
                    SigMacroShape::PrefixAttrMacro => {
                        format!("NOINL void P::N::f({}) {{ (void)x; g = 42; }}", ind.plain_param)
                    }
                    SigMacroShape::MacroReturnType => {
                        format!("VOID P::N::f({}) {{ (void)x; g = 42; }}", ind.plain_param)
                    }
                    SigMacroShape::FnMacroParamType => {
                        format!("void P::N::f({}) {{ (void)x; g = 42; }}", ind.fn_macro_type_param)
                    }
                };
                let id = format!("{}__{}__{}", ind.label, shape.label(), paste.label());
                let src = format!(
                    "int g = 0;\n\
                     using T = int;\n\
                     constexpr int V = 4;\n\
                     #define DEFP(x) x\n\
                     #define NOINL __attribute__((noinline))\n\
                     #define VOID void\n\
                     {sig_macro_def}\
                     namespace P {{\n\
                       namespace harmless_ns {{ using Unrelated = double; }}\n\
                       namespace rebind_ns {{ {rebind_decl} }}\n\
                       namespace plan {{ {plan_decl} }}\n\
                       namespace N {{ {n_decls} }}\n\
                       /*Q*/\n\
                       {indirection}\n\
                     }}\n\
                     {def_line}\n\
                     int main() {{ {main_call} return g == 42 ? 0 : 1; }}\n",
                    sig_macro_def = ind.sig_macro_def,
                    n_decls = ind.n_decls,
                    indirection = ind.indirection,
                    main_call = ind.main_call,
                );
                let file = scratch.write(&format!("sm_{id}.cpp"), &src);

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
                                    ind.rebind.matches_kind(dk)
                                } else {
                                    matches!(dk, DeclKind::TypeAlias | DeclKind::Typedef)
                                }
                            })
                            .unwrap();
                        let q_off = src.find("/*Q*/").unwrap();
                        let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q_off).unwrap());
                        let cf =
                            NsCounterfactual { add: &[(p_ns, added)], ..NsCounterfactual::NONE };
                        let places = [(added, q_loc)];
                        let session = RequalSession::with_placements(
                            ast,
                            fe.sm,
                            fe.pp.record().unwrap(),
                            &cf,
                            &places,
                        )
                        .unwrap();
                        let f_id = find_f_redecl(ast);
                        query_all_forms(
                            fe,
                            &session,
                            f_id,
                            2,
                            tu,
                            inner_ns,
                            &src,
                            q_off,
                            &paste_text,
                            "P::N::f",
                        )
                    })
                    .unwrap();
                    assert_eq!(rep.errors, 0, "{id} c{compat}: {:?}", rep.first_error);
                    let results = rep.value.unwrap();

                    if paste == PasteKind::RebindDirect && compat == 22 {
                        let idx = adversarial_jobs.len();
                        adversarial_jobs.push((
                            idx,
                            id.clone(),
                            src.replacen("/*Q*/", &paste_text, 1),
                        ));
                    }

                    for (form, res) in results {
                        // Exact expected verdict per `(ind, shape, paste, form)`:
                        let base_ok = match paste {
                            PasteKind::BenignDirect => true,
                            PasteKind::BenignDirective => {
                                ind.label == "constexpr" && !shape.sig_ref_in_macro()
                            }
                            PasteKind::RebindDirect | PasteKind::RebindDirective => false,
                        };
                        // `ParenthesizedRooted` and `TrailingReturn` lex the
                        // parameter list via `lex_written_name`, which refuses
                        // `InsideMacroInvocation` whenever a macro invocation
                        // sits inside the parameter list; `PrefixAttrMacro`
                        // (`NOINL void ...`) refuses `TrailingReturn`
                        // (`InsideMacroInvocation`); `MacroReturnType`
                        // (`VOID P::N::f(...)`) refuses `TrailingReturn`
                        // (`InsideMacroInvocation`), `ParenthesizedRooted`
                        // (`QualifierIsMacro` on `VOID` before inserted `(`),
                        // and `PlainRooted` (gluing after `VOID`).
                        let form_blocked = (shape.sig_ref_in_macro()
                            && matches!(
                                form,
                                FormKind::ParenthesizedRooted | FormKind::TrailingReturn
                            ))
                            || (shape == SigMacroShape::PrefixAttrMacro
                                && form == FormKind::TrailingReturn)
                            || (shape == SigMacroShape::MacroReturnType
                                && matches!(
                                    form,
                                    FormKind::TrailingReturn
                                        | FormKind::ParenthesizedRooted
                                        | FormKind::PlainRooted
                                ));
                        if base_ok && !form_blocked {
                            let edited = res.unwrap_or_else(|e| {
                                panic!("UNEXPECTED REFUSAL: {id} c{compat} {form:?}: {e:?}")
                            });
                            total_certified += 1;
                            *certified_by_shape.entry(shape.label()).or_default() += 1;
                            let label = format!("{id}_{}", form.label());
                            verify_kiln_reelaboration(&scratch, &label, &edited, compat);
                            unique_clang_jobs.entry(edited).or_insert(label);
                        } else {
                            let err = res.expect_err(&format!(
                                "UNEXPECTED CERTIFICATION: {id} c{compat} {form:?}"
                            ));
                            if base_ok && shape == SigMacroShape::MacroReturnType {
                                if form == FormKind::TrailingReturn {
                                    assert_eq!(
                                        err,
                                        RequalReason::InsideMacroInvocation,
                                        "{id} c{compat}: macro return type TrailingReturn must refuse InsideMacroInvocation"
                                    );
                                } else if form == FormKind::ParenthesizedRooted {
                                    assert!(
                                        matches!(err, RequalReason::QualifierIsMacro(_)),
                                        "{id} c{compat}: macro return type before parens must refuse QualifierIsMacro, got {err:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Macro-refusal controls: (1) declarator inside a macro invocation refuses
    // `InsideMacroInvocation` in the rooted forms (the unrooted form is
    // certified by its landing, KM-3); (2) active macro naming qualifier component `P`
    // refuses `QualifierIsMacro`.
    for (ctrl_name, ctrl_src, expect_reason) in [
        (
            "ctrl_inside_macro_invocation",
            "int g = 0;\n\
             using T = int;\n\
             #define DECL_F void P::N::f(P::T2 x)\n\
             namespace P {\n\
               namespace plan { using Unrelated = double; }\n\
               namespace N { void f(int); void f(long); }\n\
               /*Q*/\n\
               using T2 = T;\n\
             }\n\
             DECL_F { (void)x; g = 42; }\n",
            RequalReason::InsideMacroInvocation,
        ),
        (
            "ctrl_qualifier_is_macro",
            "int g = 0;\n\
             using T = int;\n\
             namespace P {\n\
               namespace plan { using Unrelated = double; }\n\
               namespace N { void f(int); void f(long); }\n\
               /*Q*/\n\
               using T2 = T;\n\
             }\n\
             #define P P\n\
             void P::N::f(P::T2 x) { (void)x; g = 42; }\n",
            RequalReason::QualifierIsMacro(Symbol::from_index(0)),
        ),
    ] {
        let file = scratch.write(&format!("{ctrl_name}.cpp"), ctrl_src);
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            file.to_str().unwrap().to_owned(),
        ];
        let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
            let ast = fe.ast;
            let p_ns = NsRef::Real(ns_decl(ast, &["P"]));
            let inner_ns = NsRef::Real(ns_decl(ast, &["P", "N"]));
            let plan_ns = ns_decl(ast, &["P", "plan"]);
            let added = ast
                .members(plan_ns)
                .find(|&d| matches!(ast.decls.get(d).kind(), DeclKind::TypeAlias | DeclKind::Typedef))
                .unwrap();
            let q_off = ctrl_src.find("/*Q*/").unwrap();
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
            let f_id = find_f_redecl(ast);
            for form in [
                MemberDeclaratorForm::Unrooted,
                MemberDeclaratorForm::ParenthesizedRooted,
                MemberDeclaratorForm::TrailingReturn,
            ] {
                let res = respell_namespace_declarator_admissible(&session, f_id, 2, inner_ns, form);
                // KM-3: the unrooted edit of a name written in the
                // object-like body lands once and is certified (WP-5025).
                if expect_reason == RequalReason::InsideMacroInvocation
                    && form == MemberDeclaratorForm::Unrooted
                {
                    let edit = res.unwrap_or_else(|e| panic!("{ctrl_name} {form:?}: {e:?}"));
                    let prefix: Vec<_> =
                        edit.namespace_prefix.iter().map(|&s| ast.symbols().as_str(s)).collect();
                    assert_eq!(prefix, ["P", "N"], "{ctrl_name} {form:?}");
                    continue;
                }
                let err = res.expect_err(&format!("{ctrl_name} {form:?} must refuse"));
                match expect_reason {
                    RequalReason::InsideMacroInvocation => {
                        assert_eq!(err, RequalReason::InsideMacroInvocation, "{ctrl_name} {form:?}");
                    }
                    RequalReason::QualifierIsMacro(_) => {
                        assert!(
                            matches!(
                                err,
                                RequalReason::QualifierIsMacro(_)
                                    | RequalReason::InsideMacroInvocation
                            ),
                            "{ctrl_name} {form:?}: expected QualifierIsMacro/InsideMacroInvocation, got {err:?}"
                        );
                    }
                    _ => unreachable!(),
                }
            }
        })
        .unwrap();
        assert_eq!(rep.errors, 0, "{ctrl_name}: {:?}", rep.first_error);
    }

    for shape in SigMacroShape::ALL {
        assert!(
            certified_by_shape.get(shape.label()).copied().unwrap_or(0) > 0,
            "own-signature macro shape {} never certified",
            shape.label()
        );
    }

    let jobs: Vec<(usize, String, String)> =
        unique_clang_jobs.into_iter().enumerate().map(|(i, (s, l))| (i, l, s)).collect();
    run_clang_batch(&scratch, "sm", &jobs, true);
    run_clang_batch(&scratch, "smadv", &adversarial_jobs, false);

    eprintln!(
        "requal_diff own-sig macro summary: certified={} by_shape={certified_by_shape:?} clang_unique={} adversarial_refused={} elapsed={:.2}s",
        total_certified,
        jobs.len(),
        adversarial_jobs.len(),
        start.elapsed().as_secs_f64(),
    );
}

/// F3: Definition-scope dimension (global vs in-namespace definitions) and
/// qualifier-rebinding pastes (`namespace P {}` / `using namespace shadow_p;`
/// inside an enclosing namespace), verifying:
/// - `Unrooted` produces genuinely distinct output from `Keep` (`N::f` vs `::P::N::f`),
/// - `Keep` / `Unrooted` / `PlainRooted` refuse while `ParenthesizedRooted` and
///   `TrailingReturn` certify (and compile/link/run under clang-19/22) when an
///   inner shadow breaks unrooted spelling and a typedef return glues `::`,
/// - all 5 forms produce pairwise-distinct certified edits across the suite.
#[test]
#[allow(clippy::too_many_lines)]
fn requal_diff_definition_scope_and_qualifier_rebind_matrix() {
    struct ScopeCase {
        label: &'static str,
        src: &'static str,
        paste_ns_path: &'static [&'static str],
        target_ns_path: &'static [&'static str],
        written_id: &'static str,
        skip_components: u8,
        paste_text: &'static str,
        added_is_directive: bool,
        added_is_ns_alias: bool,
        expected_ok_forms: &'static [FormKind],
        adversarial_should_fail: bool,
    }

    const CASES: [ScopeCase; 5] = [
        ScopeCase {
            label: "global_benign",
            src: "int g = 0;\n\
                  using T = int;\n\
                  namespace P {\n\
                    namespace plan { using Unrelated = double; }\n\
                    namespace N { void f(int); void f(long); }\n\
                    /*Q*/\n\
                    using T2 = T;\n\
                  }\n\
                  void P::N::f(P::T2 x) { (void)x; g = 42; }\n\
                  int main() { void (*fp)(int) = &P::N::f; fp(1); return g == 42 ? 0 : 1; }\n",
            paste_ns_path: &["P"],
            target_ns_path: &["P", "N"],
            written_id: "P::N::f",
            skip_components: 2,
            paste_text: "using Unrelated = double;\n",
            added_is_directive: false,
            added_is_ns_alias: false,
            expected_ok_forms: &FormKind::ALL,
            adversarial_should_fail: false,
        },
        ScopeCase {
            label: "in_p_rooted_written_unrooted_shortens",
            src: "int g = 0;\n\
                  using T = int;\n\
                  namespace P {\n\
                    namespace plan { using Unrelated = double; }\n\
                    namespace N { void f(int); void f(long); }\n\
                    /*Q*/\n\
                    using T2 = T;\n\
                    void ::P::N::f(T2 x) { (void)x; g = 42; }\n\
                  }\n\
                  int main() { void (*fp)(int) = &P::N::f; fp(1); return g == 42 ? 0 : 1; }\n",
            paste_ns_path: &["P"],
            target_ns_path: &["P", "N"],
            written_id: "::P::N::f",
            skip_components: 2,
            paste_text: "using Unrelated = double;\n",
            added_is_directive: false,
            added_is_ns_alias: false,
            expected_ok_forms: &FormKind::ALL,
            adversarial_should_fail: false,
        },
        ScopeCase {
            label: "in_p_qual_rebind_direct_rooted_param",
            src: "int g = 0;\n\
                  using T = int;\n\
                  using Ret = int;\n\
                  namespace fake_p { namespace N {} }\n\
                  namespace P {\n\
                    namespace N { Ret f(int); }\n\
                    using T2 = T;\n\
                    namespace plan { namespace P = fake_p; }\n\
                    /*Q*/\n\
                    Ret P::N::f(::P::T2 x) { g = x + 41; return g; }\n\
                  }\n\
                  int main() { Ret (*fp)(int) = &P::N::f; return fp(1) == 42 && g == 42 ? 0 : 1; }\n",
            paste_ns_path: &["P"],
            target_ns_path: &["P"],
            written_id: "P::N::f",
            skip_components: 1,
            paste_text: "namespace P = fake_p;\n",
            added_is_directive: false,
            added_is_ns_alias: true,
            expected_ok_forms: &[FormKind::ParenthesizedRooted, FormKind::TrailingReturn],
            adversarial_should_fail: true,
        },
        ScopeCase {
            label: "in_p_qual_rebind_directive_rooted_param",
            src: "int g = 0;\n\
                  using T = int;\n\
                  using Ret = int;\n\
                  namespace shadow_p { namespace P { namespace N {} } }\n\
                  namespace P {\n\
                    namespace N { Ret f(int); }\n\
                    using T2 = T;\n\
                    namespace plan { using namespace shadow_p; }\n\
                    /*Q*/\n\
                    Ret P::N::f(::P::T2 x) { g = x + 41; return g; }\n\
                  }\n\
                  int main() { Ret (*fp)(int) = &P::N::f; return fp(1) == 42 && g == 42 ? 0 : 1; }\n",
            paste_ns_path: &["P"],
            target_ns_path: &["P"],
            written_id: "P::N::f",
            skip_components: 1,
            paste_text: "using namespace shadow_p;\n",
            added_is_directive: true,
            added_is_ns_alias: false,
            expected_ok_forms: &[FormKind::ParenthesizedRooted, FormKind::TrailingReturn],
            adversarial_should_fail: true,
        },
        ScopeCase {
            label: "in_p_qual_rebind_direct_unrooted_param_refuses_all",
            src: "int g = 0;\n\
                  using T = int;\n\
                  using Ret = int;\n\
                  namespace fake_p { namespace N {} }\n\
                  namespace P {\n\
                    namespace N { Ret f(int); }\n\
                    using T2 = T;\n\
                    namespace plan { namespace P = fake_p; }\n\
                    /*Q*/\n\
                    Ret P::N::f(P::T2 x) { g = x + 41; return g; }\n\
                  }\n\
                  int main() { Ret (*fp)(int) = &P::N::f; return fp(1) == 42 && g == 42 ? 0 : 1; }\n",
            paste_ns_path: &["P"],
            target_ns_path: &["P"],
            written_id: "P::N::f",
            skip_components: 1,
            paste_text: "namespace P = fake_p;\n",
            added_is_directive: false,
            added_is_ns_alias: true,
            expected_ok_forms: &[],
            adversarial_should_fail: true,
        },
    ];

    let start = Instant::now();
    let scratch = Scratch::new("def-scope");

    let mut unique_clang_jobs: BTreeMap<String, String> = BTreeMap::new();
    let mut adversarial_jobs: Vec<(usize, String, String)> = Vec::new();
    // Track per-cell certified text by form so we can assert every pair of
    // forms produces genuinely distinct edited outputs on at least one cell.
    let mut per_cell_form_outputs: Vec<BTreeMap<FormKind, String>> = Vec::new();

    for case in &CASES {
        let file = scratch.write(&format!("sc_{}.cpp", case.label), case.src);
        for compat in [19u8, 22u8] {
            let args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                format!("-fclang-compat={compat}"),
                file.to_str().unwrap().to_owned(),
            ];
            let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
                let ast = fe.ast;
                let paste_ns = NsRef::Real(ns_decl(ast, case.paste_ns_path));
                let keep_scope = NsRef::Real(ast.tu);
                let target_ns = NsRef::Real(ns_decl(ast, case.target_ns_path));
                let mut plan_path = case.paste_ns_path.to_vec();
                plan_path.push("plan");
                let plan_ns = ns_decl(ast, &plan_path);
                let added = ast
                    .members(plan_ns)
                    .find(|&d| {
                        let dk = ast.decls.get(d).kind();
                        if case.added_is_directive {
                            dk == DeclKind::UsingDirective
                        } else if case.added_is_ns_alias {
                            dk == DeclKind::NamespaceAlias
                        } else {
                            matches!(dk, DeclKind::TypeAlias | DeclKind::Typedef)
                        }
                    })
                    .unwrap_or_else(|| panic!("{}: missing plan decl", case.label));
                let q_off = case.src.find("/*Q*/").unwrap();
                let q_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(q_off).unwrap());
                let cf = NsCounterfactual { add: &[(paste_ns, added)], ..NsCounterfactual::NONE };
                let places = [(added, q_loc)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap();
                let f_id = find_f_redecl(ast);
                query_all_forms(
                    fe,
                    &session,
                    f_id,
                    case.skip_components,
                    keep_scope,
                    target_ns,
                    case.src,
                    q_off,
                    case.paste_text,
                    case.written_id,
                )
            })
            .unwrap();
            assert_eq!(rep.errors, 0, "{} c{compat}: {:?}", case.label, rep.first_error);
            let results = rep.value.unwrap();

            let mut cell_outputs: BTreeMap<FormKind, String> = BTreeMap::new();
            for (form, res) in results {
                let expect_ok = case.expected_ok_forms.contains(&form);
                if expect_ok {
                    let edited = res.unwrap_or_else(|e| {
                        panic!("UNEXPECTED REFUSAL: {} c{compat} {form:?}: {e:?}", case.label)
                    });
                    let label = format!("{}_{}", case.label, form.label());
                    verify_kiln_reelaboration(&scratch, &label, &edited, compat);
                    unique_clang_jobs.entry(edited.clone()).or_insert(label);
                    cell_outputs.insert(form, edited);
                } else {
                    assert!(
                        res.is_err(),
                        "UNEXPECTED CERTIFICATION: {} c{compat} {form:?}",
                        case.label
                    );
                }
            }
            if compat == 22 {
                if case.label == "in_p_rooted_written_unrooted_shortens" {
                    assert!(
                        cell_outputs[&FormKind::Keep].contains("void ::P::N::f(T2 x)"),
                        "expected Keep inside P to stay ::P::N::f:\n{}",
                        cell_outputs[&FormKind::Keep]
                    );
                    assert!(
                        cell_outputs[&FormKind::Unrooted].contains("void P::N::f(T2 x)"),
                        "expected Unrooted inside P to drop leading :: to P::N::f:\n{}",
                        cell_outputs[&FormKind::Unrooted]
                    );
                    assert_ne!(
                        cell_outputs[&FormKind::Keep],
                        cell_outputs[&FormKind::Unrooted],
                        "Unrooted inside P must differ from Keep"
                    );
                }
                if case.adversarial_should_fail {
                    let idx = adversarial_jobs.len();
                    adversarial_jobs.push((
                        idx,
                        case.label.to_owned(),
                        case.src.replacen("/*Q*/", case.paste_text, 1),
                    ));
                }
                per_cell_form_outputs.push(cell_outputs);
            }
        }
    }

    // Assert every unordered pair of the 5 `FormKind`s produces genuinely
    // distinct certified edited outputs on at least one cell in the suite.
    for (i, &f1) in FormKind::ALL.iter().enumerate() {
        for &f2 in &FormKind::ALL[(i + 1)..] {
            let differs = per_cell_form_outputs
                .iter()
                .any(|m| matches!((m.get(&f1), m.get(&f2)), (Some(a), Some(b)) if a != b));
            assert!(
                differs,
                "NON-VACUITY (F3): forms {f1:?} and {f2:?} produced identical output on every certified cell!"
            );
        }
    }

    let jobs: Vec<(usize, String, String)> =
        unique_clang_jobs.into_iter().enumerate().map(|(i, (s, l))| (i, l, s)).collect();
    run_clang_batch(&scratch, "sc", &jobs, true);
    run_clang_batch(&scratch, "scadv", &adversarial_jobs, false);

    eprintln!(
        "requal_diff def-scope summary: cases={} clang_unique={} adversarial_refused={} all_5_forms_pairwise_distinct=true elapsed={:.2}s",
        CASES.len(),
        jobs.len(),
        adversarial_jobs.len(),
        start.elapsed().as_secs_f64(),
    );
}

/// WP-5135 differential harness: qualifying an unqualified non-dependent call
/// whose overload resolution ran argument-dependent lookup
/// ([basic.lookup.argdep], [over.match], [namespace.memdef]/3). Each cell
/// pins the exact verdict of `requal_admissible` (rooted, before the last
/// written `callee(`) at compat 19 and 22. A certified edit must re-elaborate
/// in Kiln at compat 19 and 22 with 0 errors and its `static_assert`s (the
/// selected function's value) holding, and `clang++-19`/`clang++-22` must
/// compile, link and run it with exit 0. A refused cell marked adversarial
/// has its qualifier forced in, which must fail both clang oracles
/// (non-vacuity: the qualified set selects another function or none, or
/// calls it with another default argument). Round 2 adds C language linkage
/// declarations in two namespaces with different default arguments
/// ([dcl.fct.default]/4), on the argument-dependent path and on the
/// ordinary path, a non-dependent call in a template, and a more
/// constrained template outside the qualified set. Round 3 adds a qualified
/// lookup that reaches both declarations through two using-directives or
/// through an inline namespace (refused; clang accepts the forced edit, g++
/// rejects it, [over.match.best]/4).
#[test]
#[allow(clippy::too_many_lines)]
fn requal_diff_adl_call_qualification_matrix() {
    struct AdlCase {
        label: &'static str,
        src: &'static str,
        callee: &'static str,
        target: &'static [&'static str],
        expect: Result<&'static str, RequalReason>,
        adversarial: bool,
    }

    const REPRO: &str = "namespace llvm { struct Style {};\n\
          bool is_separator(char c, Style) { return c == '/'; } }\n\
        bool f(llvm::Style s) { return is_separator('/', s); }\n\
        int main() { return f({}) ? 0 : 1; }\n";
    const HIDDEN_FRIEND: &str = "namespace llvm { struct Style {\n\
          friend constexpr int is_separator(char, Style) { return 1; } }; }\n\
        constexpr int f(llvm::Style s) { return is_separator('/', s); }\n\
        static_assert(f({}) == 1);\n\
        int main() { return f({}) == 1 ? 0 : 1; }\n";
    const LOSING_FRIEND: &str = "namespace llvm { struct Style {\n\
          friend constexpr int g(Style, long) { return 2; } };\n\
          constexpr int g(Style, int) { return 1; } }\n\
        constexpr int f(llvm::Style s) { return g(s, 0); }\n\
        static_assert(f({}) == 1);\n\
        int main() { return f({}) == 1 ? 0 : 1; }\n";
    const TWO_NAMESPACES: &str = "namespace a { struct A {}; }\n\
        namespace b { struct B {}; }\n\
        namespace a { constexpr int f(A, b::B, int) { return 1; } }\n\
        namespace b { constexpr int f(a::A, B, long) { return 2; } }\n\
        constexpr int call(a::A x, b::B y) { return f(x, y, 0); }\n\
        static_assert(call({}, {}) == 1);\n\
        int main() { return call({}, {}) == 1 ? 0 : 1; }\n";
    const ORDINARY_WINNER: &str = "namespace assoc { struct Arg {}; constexpr long f(Arg, long) { return 2; } }\n\
        constexpr int f(assoc::Arg, int) { return 1; }\n\
        constexpr int original() { return f(assoc::Arg{}, 0); }\n\
        static_assert(original() == 1);\n\
        int main() { return original() == 1 ? 0 : 1; }\n";
    const USING_DECL: &str = "namespace llvm { struct Style {};\n\
          constexpr int is_separator(char, Style) { return 1; } }\n\
        namespace app { using llvm::is_separator;\n\
          constexpr int f(llvm::Style s) { return is_separator('/', s); } }\n\
        static_assert(app::f({}) == 1);\n\
        int main() { return app::f({}) == 1 ? 0 : 1; }\n";
    const TEMPLATE: &str = "namespace llvm { struct Style {};\n\
          template<class C> constexpr int is_separator(C, Style) { return 1; } }\n\
        constexpr int f(llvm::Style s) { return is_separator('/', s); }\n\
        static_assert(f({}) == 1);\n\
        int main() { return f({}) == 1 ? 0 : 1; }\n";
    const DIRECTIVES: &str = "namespace impl { struct S {}; template<class T> constexpr int g(T, S) { return 1; } }\n\
        namespace other { template<class T> constexpr int g(T *, impl::S) { return 2; } }\n\
        namespace facade { using namespace impl; using namespace other; }\n\
        namespace same { using namespace impl; }\n\
        constexpr int h(impl::S s) { int *p = nullptr; return g(p, s); }\n\
        static_assert(h({}) == 1);\n\
        int main() { return h({}) == 1 ? 0 : 1; }\n";
    const INLINE: &str = "namespace llvm { inline namespace v1 { struct Style {};\n\
          constexpr int is_separator(char, Style) { return 1; } } }\n\
        constexpr int f(llvm::Style s) { return is_separator('/', s); }\n\
        static_assert(f({}) == 1);\n\
        int main() { return f({}) == 1 ? 0 : 1; }\n";
    const TEMPLATE_ID: &str = "namespace llvm { struct T {}; template<int I> constexpr int get(T) { return I; } }\n\
        constexpr int f(llvm::T t) { return get<3>(t); }\n\
        static_assert(f({}) == 3);\n\
        int main() { return f({}) == 3 ? 0 : 1; }\n";
    const LATER: &str = "namespace llvm { struct Style {}; constexpr int is_separator(long, Style) { return 1; } }\n\
        constexpr int f(llvm::Style s) { return is_separator('/', s); }\n\
        namespace llvm { constexpr int is_separator (char, Style) { return 2; } }\n\
        static_assert(f({}) == 1);\n\
        int main() { return f({}) == 1 ? 0 : 1; }\n";

    // Round 2: C language linkage declarations in two namespaces with their
    // own default arguments ([dcl.fct.default]/4, [over.match.best]/4).
    const C_LINKAGE_RUN: &str = "namespace a { struct A {}; extern \"C\" int kf(A, int v = 1) { return v; } }\n\
        namespace b { extern \"C\" int kf(a::A, int v = 2); }\n\
        namespace c { using b::kf; }\n\
        int main() { return kf(a::A{}) == 1 ? 0 : 1; }\n";
    const C_LINKAGE_CONST: &str = "namespace a { struct A {}; extern \"C\" constexpr int kf(A, int v = 1) { return v; } }\n\
        namespace b { extern \"C\" constexpr int kf(a::A, int v = 2); }\n\
        namespace d { using a::kf; }\n\
        constexpr int g(a::A v) { return kf(v); }\n\
        static_assert(g({}) == 1);\n\
        int main() { return g({}) == 1 ? 0 : 1; }\n";
    const C_LINKAGE_ORDINARY: &str = "namespace a { extern \"C\" constexpr int kf(int, int v = 1) { return v; } }\n\
        namespace b { extern \"C\" constexpr int kf(int, int v = 2); }\n\
        namespace a { constexpr int g() { return kf(0); } }\n\
        static_assert(a::g() == 1);\n\
        int main() { return a::g() == 1 ? 0 : 1; }\n";
    const IN_TEMPLATE: &str = "namespace llvm { struct Style {}; constexpr int sep(long, Style) { return 1; } }\n\
        template<class T> constexpr int t(T) { return sep('/', llvm::Style{}); }\n\
        namespace llvm { constexpr int sep (char, Style) { return 2; } }\n\
        static_assert(t(0) == 1);\n\
        int main() { return t(0) == 1 ? 0 : 1; }\n";
    const CONSTRAINED: &str = "namespace a { struct A {}; template<class T> constexpr int g(T, A) { return 1; } }\n\
        namespace facade { using a::g; }\n\
        namespace a { template<class T> requires true constexpr int g(T, A) { return 2; } }\n\
        constexpr int h(a::A x) { return g(0, x); }\n\
        static_assert(h({}) == 2);\n\
        int main() { return h({}) == 2 ? 0 : 1; }\n";
    // Round 3: qualified lookup in `c` reaches both declarations through
    // its using-directives, in `a` through its inline namespace. The
    // forced edits keep the value under clang, which accepts them; g++
    // rejects them ([over.match.best]/4), so these refused cells are not
    // adversarial here.
    const TWO_DIRECTIVES: &str = "namespace b { extern \"C\" int kf(int, int v = 2); }\n\
        namespace a { extern \"C\" int kf(int, int v = 1) { return v; } }\n\
        namespace c { using namespace b; using namespace a; }\n\
        namespace a { int g() { return kf(0); } }\n\
        int main() { return a::g() == 1 ? 0 : 1; }\n";
    const INLINE_SET: &str = "namespace a { extern \"C\" int kf(int, int v = 1);\n\
          inline namespace v { extern \"C\" int kf(int, int v = 2) { return v; }\n\
            int g() { return kf(0); } } }\n\
        int main() { return a::g() == 2 ? 0 : 1; }\n";

    use RequalReason as R;
    let cases = [
        AdlCase {
            label: "repro",
            src: REPRO,
            callee: "is_separator",
            target: &["llvm"],
            expect: Ok("::llvm::"),
            adversarial: false,
        },
        AdlCase {
            label: "hidden_friend",
            src: HIDDEN_FRIEND,
            callee: "is_separator",
            target: &["llvm"],
            expect: Err(R::HiddenEntity),
            adversarial: true,
        },
        AdlCase {
            label: "losing_hidden_friend",
            src: LOSING_FRIEND,
            callee: "g",
            target: &["llvm"],
            expect: Ok("::llvm::"),
            adversarial: false,
        },
        AdlCase {
            label: "two_ns_same_winner",
            src: TWO_NAMESPACES,
            callee: "f",
            target: &["a"],
            expect: Ok("::a::"),
            adversarial: false,
        },
        AdlCase {
            label: "two_ns_other_winner",
            src: TWO_NAMESPACES,
            callee: "f",
            target: &["b"],
            expect: Err(R::QualifierUnstable),
            adversarial: true,
        },
        AdlCase {
            label: "ordinary_winner_global",
            src: ORDINARY_WINNER,
            callee: "f",
            target: &[],
            expect: Ok("::"),
            adversarial: false,
        },
        AdlCase {
            label: "ordinary_winner_assoc",
            src: ORDINARY_WINNER,
            callee: "f",
            target: &["assoc"],
            expect: Err(R::QualifierUnstable),
            adversarial: true,
        },
        AdlCase {
            label: "using_decl_llvm",
            src: USING_DECL,
            callee: "is_separator",
            target: &["llvm"],
            expect: Ok("::llvm::"),
            adversarial: false,
        },
        AdlCase {
            label: "using_decl_app",
            src: USING_DECL,
            callee: "is_separator",
            target: &["app"],
            expect: Ok("::app::"),
            adversarial: false,
        },
        AdlCase {
            label: "template",
            src: TEMPLATE,
            callee: "is_separator",
            target: &["llvm"],
            expect: Ok("::llvm::"),
            adversarial: false,
        },
        AdlCase {
            label: "directives_better_template",
            src: DIRECTIVES,
            callee: "g",
            target: &["facade"],
            expect: Err(R::QualifierUnstable),
            adversarial: true,
        },
        AdlCase {
            label: "directives_same_template",
            src: DIRECTIVES,
            callee: "g",
            target: &["same"],
            expect: Ok("::same::"),
            adversarial: false,
        },
        AdlCase {
            label: "directives_declaring_ns",
            src: DIRECTIVES,
            callee: "g",
            target: &["impl"],
            expect: Ok("::impl::"),
            adversarial: false,
        },
        AdlCase {
            label: "inline_ns",
            src: INLINE,
            callee: "is_separator",
            target: &["llvm"],
            expect: Ok("::llvm::"),
            adversarial: false,
        },
        AdlCase {
            label: "template_id",
            src: TEMPLATE_ID,
            callee: "get<3>",
            target: &["llvm"],
            expect: Ok("::llvm::"),
            adversarial: false,
        },
        AdlCase {
            label: "later_overload",
            src: LATER,
            callee: "is_separator",
            target: &["llvm"],
            expect: Ok("::llvm::"),
            adversarial: false,
        },
        AdlCase {
            label: "c_linkage_run_b",
            src: C_LINKAGE_RUN,
            callee: "kf",
            target: &["b"],
            expect: Err(R::QualifierUnstable),
            adversarial: true,
        },
        AdlCase {
            label: "c_linkage_run_c_using_b",
            src: C_LINKAGE_RUN,
            callee: "kf",
            target: &["c"],
            expect: Err(R::QualifierUnstable),
            adversarial: true,
        },
        AdlCase {
            label: "c_linkage_run_a",
            src: C_LINKAGE_RUN,
            callee: "kf",
            target: &["a"],
            expect: Ok("::a::"),
            adversarial: false,
        },
        AdlCase {
            label: "c_linkage_const_b",
            src: C_LINKAGE_CONST,
            callee: "kf",
            target: &["b"],
            expect: Err(R::QualifierUnstable),
            adversarial: true,
        },
        AdlCase {
            label: "c_linkage_const_d_using_a",
            src: C_LINKAGE_CONST,
            callee: "kf",
            target: &["d"],
            expect: Ok("::d::"),
            adversarial: false,
        },
        AdlCase {
            label: "c_linkage_ordinary_b",
            src: C_LINKAGE_ORDINARY,
            callee: "kf",
            target: &["b"],
            expect: Err(R::QualifierUnstable),
            adversarial: true,
        },
        AdlCase {
            label: "c_linkage_ordinary_a",
            src: C_LINKAGE_ORDINARY,
            callee: "kf",
            target: &["a"],
            expect: Ok("::a::"),
            adversarial: false,
        },
        AdlCase {
            label: "in_template_bound",
            src: IN_TEMPLATE,
            callee: "sep",
            target: &["llvm"],
            expect: Ok("::llvm::"),
            adversarial: false,
        },
        AdlCase {
            label: "constrained_facade",
            src: CONSTRAINED,
            callee: "g",
            target: &["facade"],
            expect: Err(R::QualifierUnstable),
            adversarial: true,
        },
        AdlCase {
            label: "constrained_a",
            src: CONSTRAINED,
            callee: "g",
            target: &["a"],
            expect: Ok("::a::"),
            adversarial: false,
        },
        AdlCase {
            label: "two_directives_c",
            src: TWO_DIRECTIVES,
            callee: "kf",
            target: &["c"],
            expect: Err(R::QualifierUnstable),
            adversarial: false,
        },
        AdlCase {
            label: "two_directives_a",
            src: TWO_DIRECTIVES,
            callee: "kf",
            target: &["a"],
            expect: Ok("::a::"),
            adversarial: false,
        },
        AdlCase {
            label: "inline_set_a",
            src: INLINE_SET,
            callee: "kf",
            target: &["a"],
            expect: Err(R::QualifierUnstable),
            adversarial: false,
        },
    ];

    let start = Instant::now();
    let scratch = Scratch::new("adl-call");
    let insert = |src: &str, callee: &str, qualifier: &str| {
        let at = src.rfind(&format!("{callee}(")).unwrap();
        format!("{}{qualifier}{}", &src[..at], &src[at..])
    };
    let mut certified_jobs = Vec::new();
    let mut adversarial_jobs = Vec::new();
    let mut certified_cells = 0usize;
    for case in &cases {
        let at = case.src.rfind(&format!("{}(", case.callee)).unwrap();
        let file = scratch.write(&format!("adl_{}.cpp", case.label), case.src);
        for compat in [19u8, 22u8] {
            let args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                format!("-fclang-compat={compat}"),
                file.to_str().unwrap().to_owned(),
            ];
            let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
                let ast = fe.ast;
                let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(at).unwrap());
                let call = ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Expr && r.range.lo == loc).then_some(id)
                    })
                    .unwrap_or_else(|| panic!("{}: no call row", case.label));
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let target = NsRef::Real(ns_decl(ast, case.target));
                kiln_driver::requal_admissible(&session, call, target, true)
                    .map(|path| spell_prefix(ast, &path, true))
            })
            .unwrap();
            assert_eq!(rep.errors, 0, "{} c{compat}: {:?}", case.label, rep.first_error);
            let verdict = rep.value.unwrap();
            assert_eq!(
                verdict.as_deref().map_err(Clone::clone),
                case.expect.clone(),
                "{} c{compat}: unexpected verdict",
                case.label
            );
            if let Ok(qualifier) = verdict {
                certified_cells += 1;
                let edited = insert(case.src, case.callee, &qualifier);
                for recompat in [19u8, 22u8] {
                    let re = scratch
                        .write(&format!("re_{}_c{compat}_{recompat}.cpp", case.label), &edited);
                    let args = [
                        "-std=c++20".to_owned(),
                        "-fsyntax-only".to_owned(),
                        format!("-fclang-compat={recompat}"),
                        re.to_str().unwrap().to_owned(),
                    ];
                    let rep = run_front_end("kiln++", &args, fe_options(), |_| {}).unwrap();
                    assert_eq!(
                        rep.errors, 0,
                        "{} c{compat}->c{recompat}: SOUNDNESS VIOLATION: certified edit failed Kiln re-elaboration: {:?}\n{edited}",
                        case.label, rep.first_error
                    );
                }
                if compat == 22 {
                    certified_jobs.push((certified_jobs.len(), case.label.to_owned(), edited));
                }
            } else if case.adversarial && compat == 22 {
                let forced = format!("::{}::", case.target.join("::")).replace("::::", "::");
                adversarial_jobs.push((
                    adversarial_jobs.len(),
                    case.label.to_owned(),
                    insert(case.src, case.callee, &forced),
                ));
            }
        }
    }
    run_clang_batch(&scratch, "adl", &certified_jobs, true);
    run_clang_batch(&scratch, "adladv", &adversarial_jobs, false);
    eprintln!(
        "requal_diff adl-call summary: cases={} cells={} certified_cells={certified_cells} clang_certified={} adversarial_refused={} clangs={} elapsed={:.2}s",
        cases.len(),
        cases.len() * 2,
        certified_jobs.len(),
        adversarial_jobs.len(),
        available_clangs().len(),
        start.elapsed().as_secs_f64(),
    );
}

#[path = "requal_diff/dependent_calls.rs"]
mod dependent_calls;
