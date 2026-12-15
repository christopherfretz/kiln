//! Final exception specifications of inherited and defaulted constructors.
#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::types::{ExcSpec, NoexceptValue};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const SOURCE: &str = "\
struct Root { explicit Root(int) noexcept {} };
struct Risky { Risky() noexcept(false) {} };

struct NamespaceIntermediate : Root { using Root::Root; };
struct NamespaceOuter : Risky, NamespaceIntermediate {
  using NamespaceIntermediate::NamespaceIntermediate;
};
static_assert(!noexcept(NamespaceOuter{1}));

void local() {
  struct LocalIntermediate : Root { using Root::Root; };
  struct LocalOuter : Risky, LocalIntermediate {
    using LocalIntermediate::LocalIntermediate;
  };
  static_assert(!noexcept(LocalOuter{1}));
}

template<class B> void templated_local() {
  struct TemplateIntermediate : B { using B::B; };
  struct TemplateOuter : Risky, TemplateIntermediate {
    using TemplateIntermediate::TemplateIntermediate;
  };
  static_assert(!noexcept(TemplateOuter{1}));
}
template void templated_local<Root>();
";

fn check_constructors(source: &str, select: fn(&Ast, DeclId) -> bool, expected: &[(&str, bool)]) {
    let dir = scratch::scratch("inherited-ctor-exception-specs");
    std::fs::write(dir.join("ctors.cpp"), source).unwrap();
    let expected: Vec<_> =
        expected.iter().map(|&(owner, nothrow)| (owner.to_owned(), Some(nothrow), true)).collect();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let args = ["-std=c++20", compat, "-fsyntax-only", "ctors.cpp"].map(str::to_owned);
        let mut options = FrontEndOptions::default();
        options.working_directory = Some(dir.to_path_buf());
        let report = run_front_end("kiln++", &args, options, |fe| {
            let ast = fe.ast;
            let mut ctors: Vec<_> = ast
                .decls
                .ids()
                .filter(|&ctor| select(ast, ctor))
                .map(|ctor| {
                    let decl = ast.decls.get(ctor);
                    let class = ast.decls.get(decl.ctx().unwrap());
                    let owner = ast.symbols().as_str(class.name().as_ident().unwrap());
                    let ty = decl.ty().unwrap();
                    let proto = ast.types.proto_of(ty.ty()).unwrap();
                    let spec = ast.types.exc_spec(proto);
                    let nothrow = match spec {
                        ExcSpec::BasicNoexcept => Some(true),
                        ExcSpec::NoexceptExpr { value: NoexceptValue::False, .. } => Some(false),
                        _ => None,
                    };
                    let computed = ast.decls.function(ctor).unwrap().spec.exc_spec_computed();
                    (owner.to_owned(), nothrow, computed)
                })
                .collect();
            ctors.sort_unstable();
            ctors
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{compat}: {:?}", report.diagnostics);
        assert_eq!(report.value.unwrap(), expected, "{compat}");
    }
}

#[test]
fn throwing_base_does_not_leave_an_inherited_constructor_deferred() {
    check_constructors(
        SOURCE,
        |ast, ctor| ast.decls.inherited_ctor(ctor).is_some(),
        &[
            ("LocalIntermediate", true),
            ("LocalOuter", false),
            ("NamespaceIntermediate", true),
            ("NamespaceOuter", false),
            ("TemplateIntermediate", true),
            ("TemplateOuter", false),
        ],
    );
}

#[test]
fn throwing_member_does_not_leave_a_later_defaulted_constructor_deferred() {
    check_constructors(
        include_str!("../../../tests/conformance/except.spec/later-defaulted-member.cpp"),
        |ast, ctor| {
            let decl = ast.decls.get(ctor);
            if decl.kind() != DeclKind::CXXConstructor {
                return false;
            }
            let class = ast.decls.get(decl.ctx().unwrap());
            !class.has(DeclFlags::DEPENDENT_CTX)
                && class
                    .name()
                    .as_ident()
                    .is_some_and(|name| matches!(ast.symbols().as_str(name), "LInner" | "TInner"))
                && ast.types.proto_of(decl.ty().unwrap().ty()).unwrap().num_params() == 0
        },
        &[("LInner", true), ("TInner", true)],
    );
}
