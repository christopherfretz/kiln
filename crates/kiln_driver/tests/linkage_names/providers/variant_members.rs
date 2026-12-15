//! [class.union.anon], [class.copy.ctor]/10, [class.copy.assign]/7.
//! Check deletion at the union, its anonymous wrapper and the named owner.
use super::{Command, Emission, NoSymbol, parse, row, scratch, variants::deleted, with_bindings};
use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_ast::decl::{DeclKind, DefinitionBits, TagKind};

const COPY: &str = include_str!("variant-copy.cpp");
const ASSIGN: &str = include_str!("variant-assignment.cpp");

#[test]
fn deleted_operations_have_no_named_or_grouped_provider() {
    for (src, name, forbidden, survivors) in
        [(COPY, "legacy::W::W", "_C", 4), (ASSIGN, "legacy::W::operator=", "_aS", 10)]
    {
        with_bindings(src, |tu, bindings| {
            let mut count = 0;
            for entry in tu.entities.iter().filter(|e| e.qualified_name.as_ref() == name) {
                deleted(entry);
                count += 1;
            }
            assert_eq!(count, 2, "{name}");
            // Anonymous members are grouped under W, so deletion must
            // remove the entry itself, including any provider or unit.
            let children = row(tu, "legacy::W").symbols.as_deref().unwrap();
            assert_eq!(children.len(), survivors);
            for s in children {
                assert!(!s.name.contains(forbidden), "{s:?}");
            }
            assert!(!bindings.keys().any(|s| s.starts_with("_ZN6legacy1W")));
        });
    }
}

#[test]
fn anonymous_variant_operations_are_deleted_before_grouping() {
    let dir = scratch::scratch("abi-provider-variant");
    let path = dir.join("unit.cpp");
    for (src, kind) in [(COPY, DeclKind::CXXConstructor), (ASSIGN, DeclKind::CXXMethod)] {
        std::fs::write(&path, src).unwrap();
        for compat in [19, 22] {
            parse(&path, compat, None, &[], |fe| {
                let ast = fe.ast;
                let emit = Emit::new(
                    ast,
                    EmissionOpts {
                        c: false,
                        gnu89_inline: false,
                        clang_compat: fe.parse_options.clang_compat,
                    },
                );
                let mut counts = [0; 2];
                for class in ast.decls.ids() {
                    let Some(record) = ast.decls.record(class) else { continue };
                    if !record.defn.contains(DefinitionBits::ANONYMOUS) {
                        continue;
                    }
                    for member in ast.members(class) {
                        if ast.decls.get(member).kind() != kind {
                            continue;
                        }
                        let method = ast.decls.function(member).unwrap();
                        if ast.lists.is_empty(method.params) {
                            continue;
                        }
                        assert!(method.spec.is_deleted(), "{compat} {member:?}");
                        assert_eq!(emit.function(member), Emission::NoSymbol(NoSymbol::Deleted));
                        counts[usize::from(record.tag == TagKind::Union)] += 1;
                    }
                }
                assert_eq!(counts, [2, 2], "{compat} {kind:?}");
            });
        }
    }
}

#[test]
fn traits_and_call_diagnostics_agree_on_the_named_owner() {
    let dir = scratch::scratch("abi-provider-traits");
    let path = dir.join("unit.cpp");
    for (src, predicate, call, diagnostic) in [
        (
            COPY,
            "__is_constructible(legacy::W",
            COPY.replace("return", "W c(*p); return"),
            ":3:19: error: call to implicitly-deleted copy constructor of 'W'",
        ),
        (
            ASSIGN,
            "__is_assignable(legacy::W&",
            ASSIGN.replace("W *p)", "W *p, W *q)").replace("return", "*p = *q; return"),
            ":3:26: error: object of type 'W' cannot be assigned because its copy assignment operator is implicitly deleted",
        ),
    ] {
        let traits = format!(
            "{src}static_assert(!{predicate}, const legacy::W&));\nstatic_assert(!{predicate}, legacy::W&&));\n"
        );
        for compat in [19, 22] {
            std::fs::write(&path, &traits).unwrap();
            parse(&path, compat, None, &[], |_| ());
            std::fs::write(&path, &call).unwrap();
            let output = Command::new(env!("CARGO_BIN_EXE_kiln"))
                .args(["-std=c++20", "-fsyntax-only"])
                .arg(format!("-fclang-compat={compat}"))
                .arg(&path)
                .output()
                .unwrap();
            let diagnostics = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{call}");
            assert_eq!(diagnostics.matches(": error:").count(), 1, "{diagnostics}");
            assert!(diagnostics.contains(diagnostic), "{diagnostics}");
            assert!(diagnostics.contains(":2:12: note:"), "{diagnostics}");
        }
    }
}
