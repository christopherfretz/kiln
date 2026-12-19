//! WP-5374 (Parts A + B): macro-produced namespace openings refusal
//! (`NsViewError::MacroProducedOpening`, `-layout:macro-opening`) and
//! read-only pin report (`ns_macro_openings`, rules R1–R7).

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{
    NamespaceLookupAt, NewNs, NsCounterfactual, NsRef, NsViewError, resolve_ns_path, view_tally,
};
use kiln_ast::ns_macro_openings::{MacroPin, PinWhy, ns_macro_openings};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_source::Loc;

use super::Sources;

fn find_ns(fe: &FrontEnd<'_, '_>, path: &[&str]) -> DeclId {
    let mut cur = fe.ast.tu;
    for &seg in path {
        let sym = fe.ast.symbols().intern(seg);
        let found = fe
            .ast
            .redecls_of(cur)
            .flat_map(|c| fe.ast.members(c))
            .find(|&m| {
                fe.ast.decls.get(m).kind() == DeclKind::Namespace
                    && fe.ast.decls.get(m).name().as_ident() == Some(sym)
            })
            .unwrap_or_else(|| panic!("missing namespace segment {seg} in {path:?}"));
        cur = fe.ast.first(found);
    }
    cur
}

fn find_member(fe: &FrontEnd<'_, '_>, ns: DeclId, name: &str) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    let found = fe
        .ast
        .members(ns)
        .find(|&m| fe.ast.decls.get(m).name().as_ident() == Some(sym))
        .unwrap_or_else(|| panic!("missing member {name} in first opening of {ns:?}"));
    fe.ast.first(found)
}

fn file_loc(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let off = src.find(needle).unwrap_or_else(|| panic!("missing needle {needle:?}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
}

fn rfind_file_loc(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let off = src.rfind(needle).unwrap_or_else(|| panic!("missing needle {needle:?}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
}

fn rehome_sub_to_acme(fe: &FrontEnd<'_, '_>, sub: DeclId) -> Result<(), NsViewError> {
    let acme = fe.ast.symbols().intern("acme");
    let sub_name = fe.ast.decls.get(sub).name().as_ident().unwrap();
    let new_ns = [NewNs { parent: NsRef::Real(fe.ast.tu), name: acme, inline: false }];
    let rehome = [(sub, NsRef::New(0))];
    let cf = NsCounterfactual { new_ns: &new_ns, rehome_ns: &rehome, ..Default::default() };
    let _ = resolve_ns_path(fe.ast, &cf, NsRef::Real(fe.ast.tu), &[acme, sub_name])?;
    let _ = NamespaceLookupAt::new(fe.ast, fe.sm, &cf)?;
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5374_part_a_macro_produced_openings_and_controls() {
    for compat in ["19", "22"] {
        // A1: direct macro-produced opening.
        {
            let src = "\
namespace legacy { namespace sub { template<class T> struct Trait {}; } }
#define REGISTER(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
REGISTER(int)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let before = view_tally()
                    .into_iter()
                    .find(|&(k, _)| k == "-layout:macro-opening")
                    .map_or(0, |(_, n)| n);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let after = view_tally()
                    .into_iter()
                    .find(|&(k, _)| k == "-layout:macro-opening")
                    .map_or(0, |(_, n)| n);
                assert!(after > before, "compat {compat} A1: expected -layout:macro-opening tally");
                let expected_site = rfind_file_loc(fe, src, "REGISTER(int)");
                let expected_spelled = rfind_file_loc(fe, src, "sub { template<>");
                match err {
                    NsViewError::MacroProducedOpening { opening, macro_name, site, spelled } => {
                        assert_ne!(opening, sub, "must blame macro opening, not plain primary");
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "REGISTER");
                        assert_eq!(site, expected_site);
                        assert_eq!(spelled, expected_spelled);
                    }
                    other => {
                        panic!("compat {compat} A1: expected MacroProducedOpening, got {other:?}")
                    }
                }
            });
        }

        // A2: nested macro OUTER(T) -> REGISTER(T): outermost name is OUTER, spelled in REGISTER.
        {
            let src = "\
namespace legacy { namespace sub { template<class T> struct Trait {}; } }
#define REGISTER(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
#define OUTER(T) REGISTER(T)
OUTER(int)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let expected_site = rfind_file_loc(fe, src, "OUTER(int)");
                let expected_spelled = rfind_file_loc(fe, src, "sub { template<>");
                match err {
                    NsViewError::MacroProducedOpening { macro_name, site, spelled, .. } => {
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "OUTER");
                        assert_eq!(site, expected_site);
                        assert_eq!(spelled, expected_spelled);
                    }
                    other => {
                        panic!("compat {compat} A2: expected MacroProducedOpening, got {other:?}")
                    }
                }
            });
        }

        // A3: two macros, three expansions -> blames the FIRST opening in TU order.
        {
            let src = "\
namespace legacy { namespace sub { template<class T> struct Trait {}; } }
#define REG_A(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
#define REG_B(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
REG_B(int)
REG_A(long)
REG_B(short)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let expected_site = file_loc(fe, src, "REG_B(int)");
                match err {
                    NsViewError::MacroProducedOpening { opening, macro_name, site, .. } => {
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "REG_B");
                        assert_eq!(site, expected_site);
                        let latest_redecl = fe.ast.redecls_of(sub).next().unwrap();
                        assert_ne!(
                            opening, latest_redecl,
                            "compat {compat}: must blame earliest opening in TU order, not latest redecl"
                        );
                    }
                    other => {
                        panic!("compat {compat} A3: expected MacroProducedOpening, got {other:?}")
                    }
                }
            });
        }

        // A4: BEGIN / END macro pair around plain members -> blames BEGIN.
        {
            let src = "\
namespace legacy { namespace sub { struct Base {}; } }
#define BEGIN namespace legacy { namespace sub {
#define END } }
BEGIN
struct PlainMember {};
END
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let expected_site = rfind_file_loc(fe, src, "BEGIN\n");
                let expected_spelled = rfind_file_loc(fe, src, "sub {\n#define END");
                match err {
                    NsViewError::MacroProducedOpening { macro_name, site, spelled, .. } => {
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "BEGIN");
                        assert_eq!(site, expected_site);
                        assert_eq!(spelled, expected_spelled);
                    }
                    other => {
                        panic!("compat {compat} A4: expected MacroProducedOpening, got {other:?}")
                    }
                }
            });
        }

        // A4 closing-only variant: plain header closed strictly inside END macro -> blames END.
        {
            let src = "\
namespace legacy { namespace sub { struct Base {}; } }
#define END } }
namespace legacy { namespace sub {
struct PlainMember {};
END
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let expected_site = rfind_file_loc(fe, src, "END\n");
                match err {
                    NsViewError::MacroProducedOpening { macro_name, site, .. } => {
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "END");
                        assert_eq!(site, expected_site);
                    }
                    other => {
                        panic!(
                            "compat {compat} A4-end: expected MacroProducedOpening, got {other:?}"
                        )
                    }
                }
            });
        }

        // A5: macro-parameterized namespace names NS(legacy, sub) -> keyword/braces are body tokens.
        {
            let src = "\
namespace legacy { namespace sub { struct Base {}; } }
#define NS(a, b) namespace a { namespace b {
NS(legacy, sub)
struct Member {};
} }
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let expected_site = rfind_file_loc(fe, src, "NS(legacy, sub)");
                let expected_spelled = file_loc(fe, src, "namespace b {");
                match err {
                    NsViewError::MacroProducedOpening { macro_name, site, spelled, .. } => {
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "NS");
                        assert_eq!(site, expected_site);
                        assert_eq!(spelled, expected_spelled);
                    }
                    other => {
                        panic!("compat {compat} A5: expected MacroProducedOpening, got {other:?}")
                    }
                }
            });
        }

        // A6 control: opening is exactly one complete outermost invocation -> keeps plain run, Ok.
        {
            let src = "\
#define WHOLE namespace sub { struct A {}; }
namespace legacy {
WHOLE
}
namespace acme {}
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let acme = find_ns(fe, &["acme"]);
                let rehome = [(sub, NsRef::Real(acme))];
                let cf = NsCounterfactual { rehome_ns: &rehome, ..Default::default() };
                let acme_sym = fe.ast.symbols().intern("acme");
                let sub_sym = fe.ast.symbols().intern("sub");
                assert_eq!(
                    resolve_ns_path(fe.ast, &cf, NsRef::Real(fe.ast.tu), &[acme_sym, sub_sym]),
                    Ok(Some(NsRef::Real(sub))),
                    "compat {compat} A6"
                );
                assert!(NamespaceLookupAt::new(fe.ast, fe.sm, &cf).is_ok(), "compat {compat} A6");
                assert!(ns_macro_openings(fe.ast, sub).unwrap().is_empty());
            });
        }

        // A7 control: directive crossing inside a plain opening stays NotPlainText (even if a
        // complete keyword or brace macro sits at an endpoint).
        for src in [
            "namespace legacy { namespace sub {\n#if 1\nint x;\n#endif\n} }\n",
            "#define NS namespace\nNS legacy { NS sub {\n#if 1\nint x;\n#endif\n} }\n",
            "#define RB }\nnamespace legacy { namespace sub {\n#if 1\nint x;\n#endif\nRB }\n",
        ] {
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                assert_eq!(
                    rehome_sub_to_acme(fe, sub),
                    Err(NsViewError::NotPlainText(sub)),
                    "compat {compat} A7: {src}"
                );
                assert!(ns_macro_openings(fe.ast, sub).unwrap().is_empty());
            });
        }

        // A8 control: macro openings inside `other` or anonymous namespace create distinct
        // namespaces, NOT openings of `::legacy::sub`.
        {
            let src = "\
namespace legacy { namespace sub { struct Real {}; } }
#define DECL(T) namespace legacy { namespace sub { struct T {}; } }
namespace other { DECL(X) }
namespace { DECL(Y) }
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                assert_eq!(rehome_sub_to_acme(fe, sub), Ok(()), "compat {compat} A8");
                assert!(ns_macro_openings(fe.ast, sub).unwrap().is_empty());
            });
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5374_part_b_pin_report_rules_r1_through_r7() {
    for compat in ["19", "22"] {
        // B1: explicit specialization pins primary template (`Specializes`).
        {
            let src = "\
namespace legacy { namespace sub { template<class T> struct Trait {}; } }
#define REGISTER(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
REGISTER(int)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let trait_tmpl = find_member(fe, sub, "Trait");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                let op = &report[0];
                assert_eq!(fe.ast.symbols().as_str(op.macro_name), "REGISTER");
                assert_eq!(op.members.len(), 1);
                assert_eq!(op.pins.len(), 1);
                assert_eq!(op.pins[0].decl, trait_tmpl);
                assert_eq!(op.pins[0].why, PinWhy::Specializes);
            });
        }

        // B2: document-list partial specialization shape -> primary `Specializes`, base `NamedByBody`,
        // outer container `Vec` outside `sub` NOT pinned (R5).
        {
            let src = "\
namespace legacy {
template<class T, unsigned N> struct Vec {};
namespace sub {
template<class T> struct Doc {};
template<class T, bool Flow> struct Impl {};
}
}
#define DOC_LIST(T) \
  namespace legacy { namespace sub { \
  template<unsigned N> struct Doc<Vec<T, N>> : public Impl<Vec<T, N>, false> {}; \
  } }
DOC_LIST(int)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let doc_tmpl = find_member(fe, sub, "Doc");
                let impl_tmpl = find_member(fe, sub, "Impl");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                let pins = &report[0].pins;
                assert_eq!(pins.len(), 2, "expected only Doc + Impl pins, got {pins:?}");
                assert!(pins.iter().any(|p| p.decl == doc_tmpl && p.why == PinWhy::Specializes));
                assert!(pins.iter().any(|p| {
                    p.decl == impl_tmpl
                        && p.why == PinWhy::NamedByBody
                        && p.at == rfind_file_loc(fe, src, "Impl<Vec")
                }));
            });
        }

        // B3: macro declaring only new names (and a self-contained local template + spec) -> no pins.
        {
            let src = "\
namespace legacy { namespace sub { struct Existing {}; } }
#define FRESH namespace legacy { namespace sub { \
  struct Fresh {}; \
  template<class T> struct LocalTmpl {}; \
  template<> struct LocalTmpl<int> {}; \
} }
FRESH
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                assert_eq!(report[0].members.len(), 3);
                assert!(report[0].pins.is_empty(), "B3 unexpected pins: {:?}", report[0].pins);
            });
        }

        // B4: macro defining a function first declared in plain text -> `Redeclares`.
        {
            let src = "\
namespace legacy { namespace sub { void helper(); } }
#define DEF_HELPER namespace legacy { namespace sub { void helper() {} } }
DEF_HELPER
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let helper = find_member(fe, sub, "helper");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                assert_eq!(report[0].pins.len(), 1);
                assert_eq!(report[0].pins[0].decl, helper);
                assert_eq!(report[0].pins[0].why, PinWhy::Redeclares);
            });
        }

        // B5: out-of-line member definition `void S::m() {}` -> `Redeclares` `S`.
        {
            let src = "\
namespace legacy { namespace sub { struct S { void m(); }; } }
#define DEF_M namespace legacy { namespace sub { void S::m() {} } }
DEF_M
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let s_decl = find_member(fe, sub, "S");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                assert_eq!(report[0].pins.len(), 1, "B5 pins: {:?}", report[0].pins);
                assert_eq!(report[0].pins[0].decl, s_decl);
                assert_eq!(report[0].pins[0].why, PinWhy::Redeclares);
            });
        }

        // B6: explicit instantiation definition and declaration -> `Specializes`.
        {
            let src = "\
namespace legacy { namespace sub { template<class T> struct Trait { int v; }; } }
#define INST_DEF(T) namespace legacy { namespace sub { template struct Trait<T>; } }
#define INST_DECL(T) namespace legacy { namespace sub { extern template struct Trait<T>; } }
INST_DEF(int)
INST_DECL(long)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let trait_tmpl = find_member(fe, sub, "Trait");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 2);
                for op in &report {
                    assert_eq!(op.pins.len(), 1, "B6 pins: {:?}", op.pins);
                    assert_eq!(op.pins[0].decl, trait_tmpl);
                    assert_eq!(op.pins[0].why, PinWhy::Specializes);
                }
            });
        }

        // B7: macro argument naming a type in `sub` -> `NamedByArgument` at the file token
        // (including through forwarding macro `OUTER`), whereas a type baked into another macro's
        // replacement list (`WRAP_HEX`) is `NamedByBody`.
        {
            let src = "\
namespace legacy { namespace sub {
struct Hex64 {};
struct Hex32 {};
struct Hex16 {};
template<class T> struct Trait {};
} }
#define REGISTER(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
#define OUTER(T) REGISTER(T)
#define WRAP_HEX REGISTER(legacy::sub::Hex16)
REGISTER(legacy::sub::Hex64)
OUTER(legacy::sub::Hex32)
WRAP_HEX
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let trait_tmpl = find_member(fe, sub, "Trait");
                let hex64 = find_member(fe, sub, "Hex64");
                let hex32 = find_member(fe, sub, "Hex32");
                let hex16 = find_member(fe, sub, "Hex16");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 3);

                // 1. Direct REGISTER(legacy::sub::Hex64) -> NamedByArgument at file token Hex64.
                let direct_arg = {
                    let call = src.rfind("REGISTER(legacy::sub::Hex64)\n").unwrap();
                    let off = call + "REGISTER(legacy::sub::".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                assert_eq!(report[0].pins.len(), 2, "B7 direct: {:?}", report[0].pins);
                assert!(
                    report[0]
                        .pins
                        .iter()
                        .any(|p| p.decl == trait_tmpl && p.why == PinWhy::Specializes)
                );
                assert!(report[0].pins.contains(&MacroPin {
                    decl: hex64,
                    why: PinWhy::NamedByArgument,
                    at: direct_arg,
                }));

                // 2. Forwarding OUTER(legacy::sub::Hex32) -> NamedByArgument at file token Hex32.
                let outer_arg = {
                    let call = src.rfind("OUTER(legacy::sub::Hex32)\n").unwrap();
                    let off = call + "OUTER(legacy::sub::".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                assert!(report[1].pins.contains(&MacroPin {
                    decl: hex32,
                    why: PinWhy::NamedByArgument,
                    at: outer_arg,
                }));

                // 3. WRAP_HEX (Hex16 spelled inside `#define WRAP_HEX`) -> NamedByBody.
                let wrap_body = {
                    let def = src.find("#define WRAP_HEX REGISTER(legacy::sub::Hex16)").unwrap();
                    let off = def + "#define WRAP_HEX REGISTER(legacy::sub::".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                assert!(report[2].pins.contains(&MacroPin {
                    decl: hex16,
                    why: PinWhy::NamedByBody,
                    at: wrap_body,
                }));
            });
        }

        // B8: names resolving outside `sub` (qualified `legacy::StringRef` and unqualified
        // `StringRef`) are NOT pins (R5).
        {
            let src = "\
namespace ext { struct Foreign {}; }
namespace legacy {
struct StringRef {};
namespace sub { struct Anchor {}; }
}
#define USE_OUTSIDE namespace legacy { namespace sub { \
  struct Holder { legacy::StringRef a; StringRef b; ext::Foreign c; }; \
} }
USE_OUTSIDE
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                assert!(report[0].pins.is_empty(), "B8 unexpected pins: {:?}", report[0].pins);
            });
        }

        // B9: macro opening containing using-directive / using-declaration reports them as members;
        // external using target is not pinned while a target in `sub` is pinned (`NamedByBody`).
        {
            let src = "\
namespace ext { struct ExtType {}; }
namespace legacy { namespace sub {
namespace inner { struct LocalType {}; }
} }
#define WITH_USINGS namespace legacy { namespace sub { \
  using namespace ext; \
  using ext::ExtType; \
  using inner::LocalType; \
} }
WITH_USINGS
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let inner = find_ns(fe, &["legacy", "sub", "inner"]);
                let local_ty = find_member(fe, inner, "LocalType");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                assert!(
                    report[0]
                        .members
                        .iter()
                        .any(|&m| fe.ast.decls.get(m).kind() == DeclKind::UsingDirective)
                );
                assert!(
                    report[0]
                        .members
                        .iter()
                        .any(|&m| fe.ast.decls.get(m).kind() == DeclKind::Using)
                );
                assert_eq!(report[0].pins.len(), 2, "B9 pins: {:?}", report[0].pins);
                assert!(
                    report[0].pins.iter().any(|p| p.decl == inner && p.why == PinWhy::NamedByBody)
                );
                assert!(
                    report[0]
                        .pins
                        .iter()
                        .any(|p| p.decl == local_ty && p.why == PinWhy::NamedByBody)
                );
            });
        }

        // R2 member specialization: pins the outermost enclosing namespace-scope primary template.
        {
            let src = "\
namespace legacy { namespace sub {
template<class T> struct Outer {
  struct Inner { void run(); };
};
} }
#define SPEC_MEM namespace legacy { namespace sub { \
  template<> void Outer<int>::Inner::run() {} \
} }
SPEC_MEM
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let outer = find_member(fe, sub, "Outer");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                assert_eq!(report[0].pins.len(), 1, "member-spec pins: {:?}", report[0].pins);
                assert_eq!(report[0].pins[0].decl, outer);
                assert_eq!(report[0].pins[0].why, PinWhy::Specializes);
            });
        }

        // Nested namespace inside `ns`: macro opening of `legacy::sub::detail` is reported when
        // querying `legacy::sub`.
        {
            let src = "\
namespace legacy { namespace sub { namespace detail { template<class T> struct Helper {}; } } }
#define SUB_REG(T) namespace legacy { namespace sub { namespace detail { \
  template<> struct Helper<T> {}; \
} } }
SUB_REG(int)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let detail = find_ns(fe, &["legacy", "sub", "detail"]);
                let helper = find_member(fe, detail, "Helper");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                assert_eq!(report[0].pins.len(), 1);
                assert_eq!(report[0].pins[0].decl, helper);
                assert_eq!(report[0].pins[0].why, PinWhy::Specializes);
            });
        }

        // R7 fail-closed: when written_refs recording is disabled, `ns_macro_openings` returns
        // `MacroStateUnknown`.
        {
            let src = "\
namespace legacy { namespace sub { template<class T> struct Trait {}; } }
#define REGISTER(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
REGISTER(int)
";
            let sources = Sources::new("", src);
            let path = sources.0.join("main.cpp");
            let args = vec![
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                format!("-fclang-compat={compat}"),
                path.to_string_lossy().into_owned(),
            ];
            let mut opts = FrontEndOptions::default();
            opts.written_refs = false;
            opts.decl_extents = true;
            let report = run_front_end("kiln++", &args, opts, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                assert_eq!(ns_macro_openings(fe.ast, sub), Err(NsViewError::MacroStateUnknown));
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{:?}", report.first_error);
        }
    }
}

#[test]
fn wp5374_yaml_traits_flow_sequence_vector_shape() {
    let src = r#"namespace aux {
template<class T> inline constexpr bool is_fundamental_v = false;
template<class A, class B> inline constexpr bool is_same_v = false;
struct string {};
}
namespace llvm {
struct StringRef {};
namespace yaml {
struct Hex64 {};
struct Hex32 {};
struct Hex16 {};
struct Hex8 {};
template<class T> struct SequenceElementTraits {
  static const bool flow = false;
};
#define HELPER_STRONG_TYPEDEF(base, name) struct name { base v; };
}
}
#define LLVM_YAML_IS_SEQUENCE_VECTOR_IMPL(TYPE, FLOW) \
  namespace llvm { \
  namespace yaml { \
  static_assert( \
      !aux::is_fundamental_v<TYPE> && !aux::is_same_v<TYPE, aux::string> && \
          !aux::is_same_v<TYPE, llvm::StringRef>, \
      "only use LLVM_YAML_IS_SEQUENCE_VECTOR for types you control"); \
  template <> struct SequenceElementTraits<TYPE> { \
    static const bool flow = FLOW; \
  }; \
  } \
  }
#define LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(type) \
  LLVM_YAML_IS_SEQUENCE_VECTOR_IMPL(type, true)

LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(llvm::yaml::Hex64)
LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(llvm::yaml::Hex32)
LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(llvm::yaml::Hex16)
LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(llvm::yaml::Hex8)
"#;

    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let yaml = find_ns(fe, &["llvm", "yaml"]);
            let seq_traits = find_member(fe, yaml, "SequenceElementTraits");
            let hex_decls = [
                ("Hex64", find_member(fe, yaml, "Hex64")),
                ("Hex32", find_member(fe, yaml, "Hex32")),
                ("Hex16", find_member(fe, yaml, "Hex16")),
                ("Hex8", find_member(fe, yaml, "Hex8")),
            ];

            // Part A: re-home view refuses with MacroProducedOpening naming
            // `LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR` at the first invocation (`Hex64`),
            // with `spelled` inside `#define LLVM_YAML_IS_SEQUENCE_VECTOR_IMPL`.
            let err = rehome_sub_to_acme(fe, yaml).unwrap_err();
            let first_site =
                file_loc(fe, src, "LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(llvm::yaml::Hex64)");
            let impl_yaml = rfind_file_loc(fe, src, "yaml { \\");
            match err {
                NsViewError::MacroProducedOpening { opening, macro_name, site, spelled } => {
                    assert_ne!(opening, yaml);
                    assert_eq!(
                        fe.ast.symbols().as_str(macro_name),
                        "LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR"
                    );
                    assert_eq!(site, first_site);
                    assert_eq!(spelled, impl_yaml);
                }
                other => {
                    panic!(
                        "compat {compat} YAMLTraits: expected MacroProducedOpening, got {other:?}"
                    )
                }
            }

            // Part B: pin report lists all 4 expansions in TU order; each pins
            // `SequenceElementTraits` (`Specializes`) and its `HexNN` type (`NamedByArgument`)
            // at the exact argument file token, and pins no external `aux::`/`llvm::StringRef`
            // declarations.
            let openings = ns_macro_openings(fe.ast, yaml).unwrap();
            assert_eq!(openings.len(), 4);
            for (op, (hex_name, hex_decl)) in openings.iter().zip(hex_decls) {
                assert_eq!(
                    fe.ast.symbols().as_str(op.macro_name),
                    "LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR"
                );
                let call = format!("LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(llvm::yaml::{hex_name})");
                let call_off = src.find(&call).unwrap();
                assert_eq!(
                    op.site,
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(call_off).unwrap())
                );
                let arg_off = call_off + "LLVM_YAML_IS_FLOW_SEQUENCE_VECTOR(llvm::yaml::".len();
                let arg_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(arg_off).unwrap());
                assert_eq!(op.pins.len(), 2, "{hex_name} pins: {:?}", op.pins);
                assert!(
                    op.pins.iter().any(|p| p.decl == seq_traits && p.why == PinWhy::Specializes)
                );
                assert!(op.pins.contains(&MacroPin {
                    decl: hex_decl,
                    why: PinWhy::NamedByArgument,
                    at: arg_loc,
                }));
            }
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5374_nested_ns_template_args_member_specs_and_pasted_names() {
    for compat in ["19", "22"] {
        // Nested namespaces named by `using namespace`, namespace alias, and qualifiers
        // (both macro body and macro argument) are pinned while `sub` itself is not.
        {
            let src = "\
namespace legacy { namespace sub {
namespace detail { struct Item {}; }
namespace arg_ns { struct ArgItem {}; }
} }
#define BODY_NS namespace legacy { namespace sub { \
  using namespace detail; \
  namespace dd = detail; \
  detail::Item x; \
} }
#define ARG_NS(NS, TY) namespace legacy { namespace sub { \
  using namespace NS; \
  namespace aa = NS; \
  TY y; \
} }
BODY_NS
ARG_NS(arg_ns, arg_ns::ArgItem)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let detail = find_ns(fe, &["legacy", "sub", "detail"]);
                let item = find_member(fe, detail, "Item");
                let arg_ns = find_ns(fe, &["legacy", "sub", "arg_ns"]);
                let arg_item = find_member(fe, arg_ns, "ArgItem");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 2);

                // Body opening: `detail` pinned at using-directive, alias, and qualifier, plus `Item`.
                let body_pins = &report[0].pins;
                let detail_body_count = body_pins
                    .iter()
                    .filter(|p| p.decl == detail && p.why == PinWhy::NamedByBody)
                    .count();
                assert_eq!(
                    detail_body_count, 3,
                    "compat {compat}: expected 3 NamedByBody pins for detail (using-dir, alias, qualifier), got {body_pins:?}"
                );
                assert!(body_pins.iter().any(|p| p.decl == item && p.why == PinWhy::NamedByBody));
                assert!(!body_pins.iter().any(|p| p.decl == sub), "must not self-pin queried ns");

                // Argument opening: `arg_ns` and `ArgItem` pinned as `NamedByArgument` at file tokens.
                let arg_pins = &report[1].pins;
                let arg_ns_first = {
                    let call = src.rfind("ARG_NS(arg_ns, arg_ns::ArgItem)").unwrap();
                    let off = call + "ARG_NS(".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                let arg_ns_qual = {
                    let call = src.rfind("ARG_NS(arg_ns, arg_ns::ArgItem)").unwrap();
                    let off = call + "ARG_NS(arg_ns, ".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                let arg_item_loc = {
                    let call = src.rfind("ARG_NS(arg_ns, arg_ns::ArgItem)").unwrap();
                    let off = call + "ARG_NS(arg_ns, arg_ns::".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                assert!(arg_pins.contains(&MacroPin {
                    decl: arg_ns,
                    why: PinWhy::NamedByArgument,
                    at: arg_ns_first,
                }));
                assert!(arg_pins.contains(&MacroPin {
                    decl: arg_ns,
                    why: PinWhy::NamedByArgument,
                    at: arg_ns_qual,
                }));
                assert!(arg_pins.contains(&MacroPin {
                    decl: arg_item,
                    why: PinWhy::NamedByArgument,
                    at: arg_item_loc,
                }));
                assert!(!arg_pins.iter().any(|p| p.decl == sub));
            });
        }

        // Template-id macro arguments (`ext::V<int>`, `legacy::sub::v1::IT<int>`,
        // `legacy::sub::Trait<int>*`) certify cleanly without false `MacroStateUnknown`.
        {
            let src = "\
namespace ext { template<class T> struct V {}; }
namespace legacy { namespace sub {
namespace v1 { template<class T> struct IT {}; }
template<class T> struct Trait {};
} }
#define REGA(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
REGA(ext::V<int>)
REGA(legacy::sub::v1::IT<int>)
REGA(legacy::sub::Trait<int>*)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let v1 = find_ns(fe, &["legacy", "sub", "v1"]);
                let it_tmpl = find_member(fe, v1, "IT");
                let trait_tmpl = find_member(fe, sub, "Trait");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 3);

                // 1. `REGA(ext::V<int>)`: pins only `Trait` (`Specializes`); `ext::V` is outside `sub`.
                assert_eq!(report[0].pins.len(), 1, "REGA(ext::V<int>): {:?}", report[0].pins);
                assert_eq!(report[0].pins[0].decl, trait_tmpl);
                assert_eq!(report[0].pins[0].why, PinWhy::Specializes);

                // 2. `REGA(legacy::sub::v1::IT<int>)`: pins `Trait` (`Specializes`), `v1` and `IT` (`NamedByArgument`).
                assert!(
                    report[1]
                        .pins
                        .iter()
                        .any(|p| p.decl == trait_tmpl && p.why == PinWhy::Specializes)
                );
                assert!(
                    report[1].pins.iter().any(|p| p.decl == v1 && p.why == PinWhy::NamedByArgument)
                );
                assert!(
                    report[1]
                        .pins
                        .iter()
                        .any(|p| p.decl == it_tmpl && p.why == PinWhy::NamedByArgument)
                );

                // 3. `REGA(legacy::sub::Trait<int>*)`: pins `Trait` (`Specializes` + `NamedByArgument`).
                let arg_trait_loc = {
                    let call = src.rfind("REGA(legacy::sub::Trait<int>*)").unwrap();
                    let off = call + "REGA(legacy::sub::".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                assert!(
                    report[2]
                        .pins
                        .iter()
                        .any(|p| p.decl == trait_tmpl && p.why == PinWhy::Specializes)
                );
                assert!(report[2].pins.contains(&MacroPin {
                    decl: trait_tmpl,
                    why: PinWhy::NamedByArgument,
                    at: arg_trait_loc,
                }));
            });
        }

        // Three `#if`-guarded plain openings with no macro openings preserve base `redecls_of`
        // blame order for `NotPlainText`.
        {
            let src = "\
namespace legacy { namespace sub {
#if 1
int a;
#endif
} }
namespace legacy { namespace sub {
#if 1
int b;
#endif
} }
namespace legacy { namespace sub {
#if 1
int c;
#endif
} }
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let first_in_redecls = fe.ast.redecls_of(sub).next().unwrap();
                assert_ne!(first_in_redecls, sub);
                assert_eq!(
                    rehome_sub_to_acme(fe, sub),
                    Err(NsViewError::NotPlainText(first_in_redecls)),
                    "compat {compat}: non-macro NotPlainText must preserve redecls_of blame order"
                );
            });
        }

        // Two macro openings across an `#include` header and main file: TU order picks the
        // earlier included header opening over the later main-file opening.
        {
            let header = "\
namespace legacy { namespace sub { template<class T> struct Trait {}; } }
#define REG_H(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
REG_H(int)
";
            let main = "\
#include \"lookup.h\"
#define REG_M(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
REG_M(long)
";
            Sources::new(header, main).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                match err {
                    NsViewError::MacroProducedOpening { macro_name, .. } => {
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "REG_H");
                    }
                    other => panic!("compat {compat}: expected REG_H, got {other:?}"),
                }
            });
        }

        // Member explicit specializations (`Trait<int>::Inner` and `Trait<int>::v`) and member
        // template specializations (`Trait<int>::In<char>::g`) pin the outermost primary `Trait`
        // with `PinWhy::Specializes` (never `Redeclares`, never innermost `In`).
        {
            let src = "\
namespace legacy { namespace sub {
template<class T> struct Trait {
  struct Inner;
  static int v;
  template<class U> struct In { void g(); };
};
} }
#define SPEC_INNER namespace legacy { namespace sub { \
  template<> struct Trait<int>::Inner { int k; }; \
} }
#define SPEC_VAR namespace legacy { namespace sub { \
  template<> int Trait<int>::v = 1; \
} }
#define SPEC_NESTED_TMPL namespace legacy { namespace sub { \
  template<> template<> void Trait<int>::In<char>::g() {} \
} }
SPEC_INNER
SPEC_VAR
SPEC_NESTED_TMPL
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let trait_tmpl = find_member(fe, sub, "Trait");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 3);
                for (label, op) in
                    [("Inner", &report[0]), ("v", &report[1]), ("In<char>::g", &report[2])]
                {
                    assert_eq!(
                        op.pins.len(),
                        1,
                        "compat {compat} {label}: expected single Specializes pin, got {:?}",
                        op.pins
                    );
                    assert_eq!(op.pins[0].decl, trait_tmpl, "compat {compat} {label}");
                    assert_eq!(op.pins[0].why, PinWhy::Specializes, "compat {compat} {label}");
                }
            });
        }

        // Pasted namespace name (`s##ub`) falls back from `<scratch space>` to the real `#define`
        // spelling location of `namespace` (not `<scratch space>`).
        {
            let src = "\
namespace legacy { namespace sub { template<class T> struct Trait {}; } }
#define REG(T) namespace legacy { namespace s##ub { template<> struct Trait<T> {}; } }
REG(int)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let expected_site = rfind_file_loc(fe, src, "REG(int)");
                let expected_spelled = rfind_file_loc(fe, src, "namespace s##ub");
                match err {
                    NsViewError::MacroProducedOpening { opening, macro_name, site, spelled } => {
                        assert_ne!(opening, sub);
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "REG");
                        assert_eq!(site, expected_site);
                        assert!(
                            !fe.sm.is_written_in_scratch_space(spelled),
                            "compat {compat}: spelled must not lie in <scratch space>"
                        );
                        assert_eq!(spelled, expected_spelled);
                    }
                    other => {
                        panic!("compat {compat} pasted-name: expected MacroProducedOpening, got {other:?}")
                    }
                }
            });
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5374_aliases_exhaustive_r7_shapes_and_closing_macro_twins() {
    for compat in ["19", "22"] {
        // Namespace aliases (direct, chained, and external) and alias templates
        // (external and in-namespace) certify cleanly with exact pins.
        {
            let src = "\
namespace ext {
struct E {};
template<class T> struct V {};
template<class T> using AV = V<T>;
}
namespace xa = ext;
namespace legacy { namespace sub {
namespace detail { struct X {}; }
namespace pd = detail;
namespace pd2 = pd;
template<class T> struct Box {};
template<class T> using AT = Box<T>;
template<class T> struct Trait {};
} }
#define REG_PD namespace legacy { namespace sub { using namespace pd; using namespace pd2; } }
#define REG_XA namespace legacy { namespace sub { using namespace xa; } }
#define REGA(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
REG_PD
REG_XA
REGA(ext::AV<int>)
REGA(legacy::sub::AT<long>)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let pd = find_member(fe, sub, "pd");
                let pd2 = find_member(fe, sub, "pd2");
                let at_tmpl = find_member(fe, sub, "AT");
                let trait_tmpl = find_member(fe, sub, "Trait");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 4);

                // 1. `REG_PD`: pins `pd` and `pd2` (`NamedByBody`).
                assert!(
                    report[0].pins.iter().any(|p| p.decl == pd && p.why == PinWhy::NamedByBody),
                    "compat {compat} REG_PD: {:?}",
                    report[0].pins
                );
                assert!(
                    report[0].pins.iter().any(|p| p.decl == pd2 && p.why == PinWhy::NamedByBody),
                    "compat {compat} REG_PD: {:?}",
                    report[0].pins
                );

                // 2. `REG_XA`: external namespace alias -> no pins.
                assert!(
                    report[1].pins.is_empty(),
                    "compat {compat} REG_XA: expected empty pins, got {:?}",
                    report[1].pins
                );

                // 3. `REGA(ext::AV<int>)`: external alias template -> pins only `Trait`.
                assert_eq!(report[2].pins.len(), 1, "compat {compat} AV: {:?}", report[2].pins);
                assert_eq!(report[2].pins[0].decl, trait_tmpl);
                assert_eq!(report[2].pins[0].why, PinWhy::Specializes);

                // 4. `REGA(legacy::sub::AT<long>)`: pins `Trait` (`Specializes`) and `AT` (`NamedByArgument`).
                let arg_at_loc = {
                    let call = src.rfind("REGA(legacy::sub::AT<long>)").unwrap();
                    let off = call + "REGA(legacy::sub::".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                assert!(
                    report[3]
                        .pins
                        .iter()
                        .any(|p| p.decl == trait_tmpl && p.why == PinWhy::Specializes)
                );
                assert!(report[3].pins.contains(&MacroPin {
                    decl: at_tmpl,
                    why: PinWhy::NamedByArgument,
                    at: arg_at_loc,
                }));
            });
        }

        // Exhaustive R7 walk shapes: lambda body, member access, requires-expression,
        // concept constraint, decltype operand, explicit casts, and template-id
        // qualifier in macro argument all certify cleanly with exact pins.
        {
            let src = "\
namespace legacy { namespace sub {
extern int g;
struct Tag { int tag_id() const; };
struct Holder { int val; int get() const; };
template<class T> concept HasTagId = requires(T x) { { x.tag_id() }; };
template<class T> struct Outer { template<class U> struct In {}; };
template<class T> struct Trait {};
} }
#define BODY_SHAPES namespace legacy { namespace sub { \
  int use_shapes(Holder h, void* p) { \
    auto lam = [] { return g; }; \
    decltype(g) copy = lam(); \
    Tag* t1 = static_cast<Tag*>(p); \
    Tag* t2 = reinterpret_cast<Tag*>(p); \
    Tag* t3 = (Tag*)p; \
    static_assert(HasTagId<Tag>); \
    static_assert(requires(Holder x) { x.val; x.get(); }); \
    return copy + h.val + h.get() + (t1 == t2 && t2 == t3 ? 1 : 0); \
  } \
} }
#define REGA(T) namespace legacy { namespace sub { template<> struct Trait<T> {}; } }
BODY_SHAPES
REGA(legacy::sub::Outer<int>::In<char>)
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let g = find_member(fe, sub, "g");
                let tag = find_member(fe, sub, "Tag");
                let holder = find_member(fe, sub, "Holder");
                let has_tag_id = find_member(fe, sub, "HasTagId");
                let outer = find_member(fe, sub, "Outer");
                let trait_tmpl = find_member(fe, sub, "Trait");
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 2);

                let body_pins = &report[0].pins;
                for (name, decl) in
                    [("g", g), ("Tag", tag), ("Holder", holder), ("HasTagId", has_tag_id)]
                {
                    assert!(
                        body_pins.iter().any(|p| p.decl == decl && p.why == PinWhy::NamedByBody),
                        "compat {compat}: missing NamedByBody pin for {name} in {body_pins:?}"
                    );
                }

                // `REGA(legacy::sub::Outer<int>::In<char>)`: pins `Trait` (`Specializes`)
                // and `Outer` (`NamedByArgument` at both `Outer` and `In`).
                let arg_outer_loc = {
                    let call = src.rfind("REGA(legacy::sub::Outer<int>::In<char>)").unwrap();
                    let off = call + "REGA(legacy::sub::".len();
                    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
                };
                assert!(
                    report[1]
                        .pins
                        .iter()
                        .any(|p| p.decl == trait_tmpl && p.why == PinWhy::Specializes)
                );
                assert!(report[1].pins.contains(&MacroPin {
                    decl: outer,
                    why: PinWhy::NamedByArgument,
                    at: arg_outer_loc,
                }));
            });
        }

        // End-only macro closing: plain-opened namespace closed by a macro that
        // closes two namespaces blames that closing macro and points `spelled` to
        // its `}` inside `#define`.
        {
            let src = "\
namespace legacy { namespace sub { struct Stay {}; } }
#define CLOSE_BOTH } }
namespace legacy { namespace sub { int x;
CLOSE_BOTH
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let expected_site = rfind_file_loc(fe, src, "CLOSE_BOTH\n");
                let expected_spelled = rfind_file_loc(fe, src, "} }\nnamespace");
                match err {
                    NsViewError::MacroProducedOpening { opening, macro_name, site, spelled } => {
                        assert_ne!(opening, sub);
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "CLOSE_BOTH");
                        assert_eq!(site, expected_site);
                        assert_eq!(spelled, expected_spelled);
                    }
                    other => panic!(
                        "compat {compat} end-only: expected MacroProducedOpening, got {other:?}"
                    ),
                }
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 1);
                assert_eq!(fe.ast.symbols().as_str(report[0].macro_name), "CLOSE_BOTH");
                assert_eq!(report[0].spelled, expected_spelled);
            });
        }

        // Complete opening head macro + partial closing macro: only the closing
        // boundary lies strictly inside a macro, so blame picks the closing macro's
        // `}` (not the complete opening macro).
        {
            let src = "\
namespace legacy { namespace sub { struct Stay {}; } }
#define OPEN_HEAD namespace sub
#define CLOSE_BOTH } }
namespace legacy { OPEN_HEAD { int x;
CLOSE_BOTH
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let err = rehome_sub_to_acme(fe, sub).unwrap_err();
                let expected_site = rfind_file_loc(fe, src, "CLOSE_BOTH\n");
                let expected_spelled = rfind_file_loc(fe, src, "} }\nnamespace");
                match err {
                    NsViewError::MacroProducedOpening { macro_name, site, spelled, .. } => {
                        assert_eq!(fe.ast.symbols().as_str(macro_name), "CLOSE_BOTH");
                        assert_eq!(site, expected_site);
                        assert_eq!(spelled, expected_spelled);
                    }
                    other => panic!("compat {compat} boundary-rbrace: expected MacroProducedOpening, got {other:?}"),
                }
            });
        }

        // Helper declared ONLY inside macro-produced openings and referenced from
        // the same and another macro-produced opening is NOT pinned (stays retained
        // with the macro openings).
        {
            let src = "\
namespace legacy { namespace sub { struct Outside {}; } }
#define DEF_LOCAL namespace legacy { namespace sub { struct OnlyInMacro {}; OnlyInMacro inst1; } }
#define USE_LOCAL namespace legacy { namespace sub { OnlyInMacro inst2; } }
DEF_LOCAL
USE_LOCAL
";
            Sources::new("", src).check(compat, |fe| {
                let sub = find_ns(fe, &["legacy", "sub"]);
                let report = ns_macro_openings(fe.ast, sub).unwrap();
                assert_eq!(report.len(), 2);
                assert!(
                    report[0].pins.is_empty(),
                    "compat {compat} DEF_LOCAL: OnlyInMacro must not be pinned, got {:?}",
                    report[0].pins
                );
                assert!(
                    report[1].pins.is_empty(),
                    "compat {compat} USE_LOCAL: OnlyInMacro must not be pinned, got {:?}",
                    report[1].pins
                );
            });
        }
    }
}
