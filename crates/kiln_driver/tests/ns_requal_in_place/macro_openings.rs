//! Macro-delivered root openings in `respell_member_declarator_in_place`
//! (`[cpp.replace]`, `[cpp.subst]`, `[cpp.rescan]`, `[namespace.def]`).

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use kiln_driver::{
    InPlaceMemberDeclaratorEdit, LandingReason, MemberDeclaratorForm, OpeningWrapSegment,
    SplitSide, respell_member_declarator_in_place,
};
use kiln_source::{FileId, Loc};

use super::member::clang;
use super::*;

use LandingReason as L;
use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};
use RequalReason as R;

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];

const A_H: &str = "namespace llvm { namespace yaml { struct Reader {}; } }\n";
const B_H: &str = "\
namespace llvm { namespace yaml {
struct IO { void get(); };
struct Hex8 {};
template<class T> struct Traits;
} }
";
const FLOW_H: &str = "\
#define FLOW(T) namespace llvm { namespace yaml { template<> struct Traits<T> {}; } }
FLOW(llvm::yaml::Hex8)
";
const IO_CPP: &str = "\
#include \"a.h\"
#include \"b.h\"
#include \"flow.h\"
using namespace llvm;
using namespace yaml;
void IO::get() {}
";

pub(super) fn multi_file_sources(headers: &[(&str, &str)], main: &str) -> Sources {
    let sources = Sources::new("", main);
    for &(name, text) in headers {
        std::fs::write(sources.0.join(name), text).unwrap();
    }
    sources
}

pub(super) fn root_openings_in(fe: &FrontEnd<'_, '_>, file: &str, name: &str) -> Vec<DeclId> {
    let sym = fe.interner.intern(name);
    fe.ast
        .namespace_defs()
        .filter(|def| {
            if def.parent != fe.ast.tu || fe.ast.decls.get(def.decl).name().as_ident() != Some(sym)
            {
                return false;
            }
            let at = fe.sm.expansion_loc(def.namespace_kw);
            let Some((fid, _)) = fe.sm.offset_of(at) else { return false };
            Path::new(fe.sm.file_name(fid)).file_name().is_some_and(|f| f == file)
        })
        .map(|def| def.decl)
        .collect()
}

fn file_loc(fe: &FrontEnd<'_, '_>, loc: Loc) -> (String, usize) {
    let (fid, offset) = fe.sm.offset_of(loc).expect("file edit location");
    let name = Path::new(fe.sm.file_name(fid)).file_name().unwrap().to_string_lossy().into_owned();
    (name, usize::try_from(offset).unwrap())
}

fn file_id(fe: &FrontEnd<'_, '_>, name: &str) -> FileId {
    fe.sm
        .file_ids()
        .find(|&fid| Path::new(fe.sm.file_name(fid)).file_name().is_some_and(|f| f == name))
        .unwrap_or_else(|| panic!("missing file {name}"))
}

pub(super) fn apply_edits(
    fe: &FrontEnd<'_, '_>,
    files: &[(&str, &str)],
    old_root: &str,
    new_root: &str,
    form: MemberDeclaratorForm,
    fix: &InPlaceMemberDeclaratorEdit,
) -> HashMap<String, String> {
    let ast = fe.ast;
    let mut by_file: HashMap<String, Vec<(Range<usize>, String)>> = HashMap::new();
    let mut header_sites = HashSet::new();
    for header in &fix.renamed_headers {
        let (file, start) = file_loc(fe, header.site);
        if header_sites.insert((file.clone(), start)) {
            by_file.entry(file).or_default().push((start..start + old_root.len(), new_root.into()));
        }
    }
    for arg in &fix.macro_argument_edits {
        let (file, start) = file_loc(fe, arg.replace.lo);
        let (end_file, end) = file_loc(fe, arg.replace.hi);
        assert_eq!(file, end_file);
        let prefix = arg
            .namespace_prefix
            .iter()
            .map(|s| s.as_str(ast.symbols()))
            .collect::<Vec<_>>()
            .join("::");
        let rooted = if arg.rooted { "::" } else { "" };
        by_file.entry(file).or_default().push((start..end, format!("{rooted}{prefix}::")));
    }

    let edit = &fix.declarator;
    let (main_name, id_start) = file_loc(fe, edit.declarator_id.lo);
    let (_, id_end) = file_loc(fe, edit.declarator_id.hi);
    let (_, rep_start) = file_loc(fe, fix.replace_namespace.lo);
    let (_, rep_end) = file_loc(fe, fix.replace_namespace.hi);
    assert_eq!(rep_start, id_start);
    let main_src = files.iter().find(|&&(n, _)| n == main_name).unwrap().1;
    let ns_prefix = edit
        .namespace_prefix
        .iter()
        .map(|s| s.as_str(ast.symbols()))
        .collect::<Vec<_>>()
        .join("::");
    let rooted = if form == Unrooted { "" } else { "::" };
    let mut declarator = format!("{rooted}{ns_prefix}::{}", &main_src[rep_end..id_end]);
    if form == ParenthesizedRooted {
        declarator = format!("({declarator})");
    }
    let main_edits = by_file.entry(main_name).or_default();
    main_edits.push((id_start..id_end, declarator));
    if let Some((ty, insert)) = edit.trailing_return {
        assert_eq!(form, TrailingReturn);
        let (_, ty_start) = file_loc(fe, ty.lo);
        let (_, ty_end) = file_loc(fe, ty.hi);
        let (_, ins) = file_loc(fe, insert);
        main_edits.push((ins..ins, format!(" -> {}", &main_src[ty_start..ty_end])));
        main_edits.push((ty_start..ty_end, "auto".to_owned()));
    } else {
        assert_ne!(form, TrailingReturn);
    }

    let mut out = HashMap::new();
    for &(name, text) in files {
        let mut edited = text.to_owned();
        if let Some(mut reps) = by_file.remove(name) {
            reps.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
            let mut prev = edited.len();
            for (range, replacement) in reps {
                assert!(range.end <= prev, "overlapping edit in {name}: {range:?} > {prev}");
                prev = range.start;
                edited.replace_range(range, &replacement);
            }
        }
        out.insert(name.to_owned(), edited);
    }
    out
}

pub(super) fn run_edited_with_clang(
    compat: &str,
    headers: &[(&str, &str)],
    edited: &HashMap<String, String>,
    main_tail: &str,
    error: Option<&str>,
) {
    let edited_dir = Sources::new("", "");
    for &(name, _) in headers {
        std::fs::write(edited_dir.0.join(name), &edited[name]).unwrap();
    }
    // Using-directives are certified separately by the using-directive queries;
    // update `using namespace llvm; using namespace yaml;` so the edited TU
    // remains well-formed after all `llvm` openings move to `mason`.
    let main = edited["main.cpp"].replace(
        "using namespace llvm;\nusing namespace yaml;\n",
        "using namespace mason::yaml;\n",
    );
    clang(&edited_dir, compat, &format!("{main}\n{main_tail}"), error);
}

#[test]
fn repro_macro_opening_certifies_full_selection_and_runs_on_clang() {
    let headers = [("a.h", A_H), ("b.h", B_H), ("flow.h", FLOW_H)];
    let all_files = [("a.h", A_H), ("b.h", B_H), ("flow.h", FLOW_H), ("main.cpp", IO_CPP)];
    for compat in ["19", "22"] {
        let sources = multi_file_sources(&headers, IO_CPP);
        let mut applied: Vec<HashMap<String, String>> = Vec::new();
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!("a.h opening") };
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!("b.h opening") };
            let [flow] = root_openings_in(fe, "flow.h", "llvm")[..] else {
                panic!("flow.h opening")
            };
            let mason = ast.symbols().intern("mason");
            let yaml = ast.symbols().intern("yaml");

            // Subsets that split `IO`, `Traits`, or `Hex8` refuse `QualifierUnstable`
            // (and `[flow]` no longer refuses `InsideMacroInvocation`).
            for partial in [&[a][..], &[b][..], &[a, b][..], &[flow][..]] {
                assert_eq!(
                    respell_member_declarator_in_place(
                        &session, terminal, partial, mason, Unrooted
                    ),
                    Err(R::QualifierUnstable),
                    "c{compat} partial={partial:?}"
                );
            }

            let define_llvm = FLOW_H.find("llvm").unwrap();
            let arg_prefix_lo = FLOW_H.rfind("llvm::yaml::").unwrap();
            let arg_prefix_hi = arg_prefix_lo + "llvm::yaml::".len();
            for form in FORMS {
                let fix = respell_member_declarator_in_place(
                    &session,
                    terminal,
                    &[a, b, flow],
                    mason,
                    form,
                )
                .unwrap_or_else(|e| panic!("c{compat} {form:?}: {e:?}"));
                assert_eq!(fix.declarator.namespace_prefix, [mason, yaml]);
                assert_eq!(fix.renamed_headers.len(), 3);
                assert_eq!(
                    file_loc(fe, fix.renamed_headers[2].site),
                    ("flow.h".into(), define_llvm)
                );
                assert_eq!(fix.macro_argument_edits.len(), 1);
                let arg = &fix.macro_argument_edits[0];
                assert_eq!(file_loc(fe, arg.replace.lo), ("flow.h".into(), arg_prefix_lo));
                assert_eq!(file_loc(fe, arg.replace.hi), ("flow.h".into(), arg_prefix_hi));
                assert!(!arg.rooted);
                assert_eq!(arg.namespace_prefix, [mason, yaml]);
                applied.push(apply_edits(fe, &all_files, "llvm", "mason", form, &fix));
            }
        });
        for edited in applied {
            run_edited_with_clang(
                compat,
                &headers,
                &edited,
                "int main() { mason::yaml::IO io; io.get(); \
                 mason::yaml::Traits<mason::yaml::Hex8> t; (void)t; return 0; }\n",
                None,
            );
        }
    }
}

#[test]
fn control_macro_opening_defining_struct_parameter_certifies_without_arg_edit() {
    let flow = "#define FLOW(T) namespace llvm { namespace yaml { struct T { int get(); }; } }\n\
                FLOW(IO)\n";
    let main = "#include \"flow.h\"\nusing namespace llvm;\nusing namespace yaml;\n\
                int IO::get() { return 11; }\n";
    let headers = [("flow.h", flow)];
    let all_files = [("flow.h", flow), ("main.cpp", main)];
    for compat in ["19", "22"] {
        let sources = multi_file_sources(&headers, main);
        let mut applied = Vec::new();
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, main, "IO::get");
            let [op] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");
            for form in FORMS {
                let fix =
                    respell_member_declarator_in_place(&session, terminal, &[op], mason, form)
                        .unwrap_or_else(|e| panic!("c{compat} {form:?}: {e:?}"));
                assert_eq!(fix.renamed_headers.len(), 1);
                assert_eq!(
                    file_loc(fe, fix.renamed_headers[0].site),
                    ("flow.h".into(), flow.find("llvm").unwrap())
                );
                assert!(fix.macro_argument_edits.is_empty());
                applied.push(apply_edits(fe, &all_files, "llvm", "mason", form, &fix));
            }
        });
        for edited in applied {
            run_edited_with_clang(
                compat,
                &headers,
                &edited,
                "int main() { return mason::yaml::IO{}.get() == 11 ? 0 : 1; }\n",
                None,
            );
        }
    }
}

#[test]
fn single_brace_opener_macro_is_admitted_per_rule_h() {
    let header = "#define OPEN namespace llvm {\n#define CLOSE }\n\
                  OPEN namespace yaml { struct IO { int get(); }; } CLOSE\n";
    let main = "#include \"open.h\"\nusing namespace llvm;\nusing namespace yaml;\n\
                int IO::get() { return 19; }\n";
    let headers = [("open.h", header)];
    let all_files = [("open.h", header), ("main.cpp", main)];
    for compat in ["19", "22"] {
        let sources = multi_file_sources(&headers, main);
        let mut applied = Vec::new();
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, main, "IO::get");
            let [op] = root_openings_in(fe, "open.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");
            let fix =
                respell_member_declarator_in_place(&session, terminal, &[op], mason, Unrooted)
                    .unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            assert_eq!(fix.renamed_headers.len(), 1);
            assert_eq!(
                file_loc(fe, fix.renamed_headers[0].site),
                ("open.h".into(), header.find("llvm").unwrap())
            );
            assert!(fix.macro_argument_edits.is_empty());
            applied.push(apply_edits(fe, &all_files, "llvm", "mason", Unrooted, &fix));
        });
        for edited in applied {
            run_edited_with_clang(
                compat,
                &headers,
                &edited,
                "int main() { return mason::yaml::IO{}.get() == 19 ? 0 : 1; }\n",
                None,
            );
        }
    }
}

#[test]
fn multi_use_argument_with_identical_lookup_certifies_once() {
    let flow = "#define FLOW(T) namespace llvm { namespace yaml { \
                template<> struct Traits<T> { using type = T; }; } }\n\
                FLOW(llvm::yaml::Hex8)\n";
    let headers = [("a.h", A_H), ("b.h", B_H), ("flow.h", flow)];
    let all_files = [("a.h", A_H), ("b.h", B_H), ("flow.h", flow), ("main.cpp", IO_CPP)];
    for compat in ["19", "22"] {
        let sources = multi_file_sources(&headers, IO_CPP);
        let mut edited = HashMap::new();
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");
            let fix = respell_member_declarator_in_place(
                &session,
                terminal,
                &[a, b, fl],
                mason,
                Unrooted,
            )
            .unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            assert_eq!(fix.macro_argument_edits.len(), 1);
            edited = apply_edits(fe, &all_files, "llvm", "mason", Unrooted, &fix);
        });
        run_edited_with_clang(
            compat,
            &headers,
            &edited,
            "int main() { mason::yaml::Traits<mason::yaml::Hex8>::type h; (void)h; \
             mason::yaml::IO{}.get(); return 0; }\n",
            None,
        );
    }
}

#[test]
fn refuses_stringized_and_pasted_arguments() {
    // `[cpp.stringize]` (`#T`) and `[cpp.concat]` (`x##T`) refuse under Rule H / KM-3.
    let stringized = "#define FLOW(T) namespace llvm { namespace yaml { \
                      template<> struct Traits<T> { static constexpr const char *s = #T; }; } }\n\
                      FLOW(llvm::yaml::Hex8)\n";
    let pasted = "namespace xllvm { namespace yaml { struct Hex8 {}; } }\n\
                  #define FLOW(T) namespace llvm { namespace yaml { \
                  template<> struct Traits<T> { using P = x##T; }; } }\n\
                  FLOW(llvm::yaml::Hex8)\n";
    for compat in ["19", "22"] {
        for (flow, expected) in
            [(stringized, R::Landing(L::Stringized)), (pasted, R::Landing(L::Pasted))]
        {
            let headers = [("a.h", A_H), ("b.h", B_H), ("flow.h", flow)];
            let sources = multi_file_sources(&headers, IO_CPP);
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let terminal = row(fe, IO_CPP, "IO::get");
                let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
                let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
                let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
                let mason = ast.symbols().intern("mason");
                assert_eq!(
                    respell_member_declarator_in_place(
                        &session,
                        terminal,
                        &[a, b, fl],
                        mason,
                        Unrooted
                    ),
                    Err(expected),
                    "c{compat} {flow}"
                );
            });
        }
    }
}

#[test]
fn refuses_multi_use_argument_with_differing_lookups() {
    // Second use of `T` inside a nested namespace where `mason` is already declared
    // rebinds `mason` (`[basic.lookup.unqual]`).
    let b_shadow = format!(
        "namespace llvm {{ namespace yaml {{ namespace inner {{ struct mason {{}}; }} }} }}\n{B_H}"
    );
    let flow_shadow = "#define FLOW(T) namespace llvm { namespace yaml { \
                       template<> struct Traits<T> {}; \
                       namespace inner { using Bad = T; } } }\n\
                       FLOW(llvm::yaml::Hex8)\n";
    // Second use of `T` inside an unrelated macro-opened namespace refuses `EarlierInExpansion`.
    let flow_other = "namespace other { namespace llvm { namespace yaml { struct Hex8 {}; } } }\n\
                      #define FLOW(T) namespace llvm { namespace yaml { \
                      template<> struct Traits<T> {}; } } \
                      namespace other { using Bad = T; }\n\
                      FLOW(llvm::yaml::Hex8)\n";
    for compat in ["19", "22"] {
        let headers = [("a.h", A_H), ("b.h", b_shadow.as_str()), ("flow.h", flow_shadow)];
        let sources = multi_file_sources(&headers, IO_CPP);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let bs = root_openings_in(fe, "b.h", "llvm");
            let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mut openings = vec![a, fl];
            openings.extend(bs);
            let mason = ast.symbols().intern("mason");
            assert_eq!(
                respell_member_declarator_in_place(&session, terminal, &openings, mason, Unrooted),
                Err(R::QualifierUnstable),
                "c{compat} shadow base"
            );
        });
        // Confirm Clang rejects the naively edited shadow-base image.
        let edited = HashMap::from([
            ("a.h".into(), A_H.replace("llvm", "mason")),
            ("b.h".into(), b_shadow.replace("llvm", "mason")),
            ("flow.h".into(), flow_shadow.replace("llvm", "mason")),
            ("main.cpp".into(), IO_CPP.replace("void IO::get()", "void mason::yaml::IO::get()")),
        ]);
        run_edited_with_clang(
            compat,
            &headers,
            &edited,
            "int main() { return 0; }\n",
            Some("yaml"),
        );

        let headers_other = [("a.h", A_H), ("b.h", B_H), ("flow.h", flow_other)];
        let sources_other = multi_file_sources(&headers_other, IO_CPP);
        sources_other.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");
            assert_eq!(
                respell_member_declarator_in_place(
                    &session,
                    terminal,
                    &[a, b, fl],
                    mason,
                    Unrooted
                ),
                Err(R::Landing(L::EarlierInExpansion)),
                "c{compat} other namespace"
            );
        });
    }
}

#[test]
fn refuses_rule_h_root_hazards_and_redefinition() {
    // `[cpp.replace.general]/2`, `[cpp.stringize]`, `[cpp.concat]`, `[cpp.subst]`, `[cpp.rescan]`.
    let redefined = "\
#define FLOW(T) namespace llvm { namespace yaml { template<> struct Traits<T> {}; } }
#define FLOW(T) namespace llvm { namespace yaml { template<> struct Traits<T> {}; } }
FLOW(llvm::yaml::Hex8)
";
    let stringized_root = "\
#define FLOW(N, T) namespace N { namespace yaml { template<> struct Traits<T> {}; } } \
constexpr const char *root_name = #N;
FLOW(llvm, llvm::yaml::Hex8)
";
    let pasted_root = "\
#define FLOW(N, T) namespace N { namespace yaml { template<> struct Traits<T> {}; } } \
int N##_tag;
FLOW(llvm, llvm::yaml::Hex8)
";
    let param_collision = "\
#define FLOW(mason) namespace llvm { namespace yaml { template<> struct Traits<mason> {}; } }
FLOW(llvm::yaml::Hex8)
";
    let rescan_macro = "\
#define FLOW(T) namespace llvm { namespace yaml { template<> struct Traits<T> {}; } }
#define mason 1
FLOW(llvm::yaml::Hex8)
#undef mason
";
    for compat in ["19", "22"] {
        for (label, flow, expected) in [
            ("redefined", redefined, None),
            ("stringized_root", stringized_root, Some(R::Landing(L::Stringized))),
            ("pasted_root", pasted_root, Some(R::Landing(L::Pasted))),
            ("param_collision", param_collision, Some(R::Landing(L::QualifierIsParameter))),
            ("rescan_macro", rescan_macro, None),
        ] {
            let headers = [("a.h", A_H), ("b.h", B_H), ("flow.h", flow)];
            let sources = multi_file_sources(&headers, IO_CPP);
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let terminal = row(fe, IO_CPP, "IO::get");
                let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
                let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
                let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
                let mason = ast.symbols().intern("mason");
                let want = match expected {
                    Some(r) => r,
                    None if label == "redefined" => R::Landing(L::MacroRedefined),
                    None => R::QualifierIsMacro(mason),
                };
                assert_eq!(
                    respell_member_declarator_in_place(
                        &session,
                        terminal,
                        &[a, b, fl],
                        mason,
                        Unrooted
                    ),
                    Err(want),
                    "c{compat} {label}"
                );
            });
        }
    }
}

#[test]
fn refuses_mixed_split_and_certifies_when_all_invocations_move() {
    let b_two = "\
namespace llvm { namespace yaml {
struct IO { void get(); };
struct Hex8 {};
struct Hex16 {};
template<class T> struct Traits;
} }
";
    let flow_two = "\
#define FLOW(T) namespace llvm { namespace yaml { template<> struct Traits<T> {}; } }
FLOW(llvm::yaml::Hex8)
FLOW(llvm::yaml::Hex16)
";
    let headers = [("a.h", A_H), ("b.h", b_two), ("flow.h", flow_two)];
    let all_files = [("a.h", A_H), ("b.h", b_two), ("flow.h", flow_two), ("main.cpp", IO_CPP)];
    for compat in ["19", "22"] {
        let sources = multi_file_sources(&headers, IO_CPP);
        let mut edited = HashMap::new();
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let [fl1, fl2] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");

            // Leaving the second invocation retained refuses `LandingDiffers` under Rule H.
            assert_eq!(
                respell_member_declarator_in_place(
                    &session,
                    terminal,
                    &[a, b, fl1],
                    mason,
                    Unrooted
                ),
                Err(R::Landing(L::LandingDiffers)),
                "c{compat} mixed split"
            );

            // Moving both invocations certifies one shared header edit and two argument edits.
            let fix = respell_member_declarator_in_place(
                &session,
                terminal,
                &[a, b, fl1, fl2],
                mason,
                Unrooted,
            )
            .unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            assert_eq!(fix.renamed_headers.len(), 4);
            assert_eq!(fix.renamed_headers[2].site, fix.renamed_headers[3].site);
            assert_eq!(fix.macro_argument_edits.len(), 2);
            edited = apply_edits(fe, &all_files, "llvm", "mason", Unrooted, &fix);
        });
        run_edited_with_clang(
            compat,
            &headers,
            &edited,
            "int main() { mason::yaml::Traits<mason::yaml::Hex8> t8; \
             mason::yaml::Traits<mason::yaml::Hex16> t16; (void)t8; (void)t16; \
             mason::yaml::IO{}.get(); return 0; }\n",
            None,
        );
    }
}

#[test]
fn refuses_unstable_body_names_even_when_all_openings_move() {
    // Case A: body writes `llvm::yaml::Reader` directly inside `#define` while all openings move.
    let flow_old_qual = "#define FLOW(T) namespace llvm { namespace yaml { \
                         template<> struct Traits<T> { llvm::yaml::Reader r; }; } }\n\
                         FLOW(llvm::yaml::Hex8)\n";
    // Case B: body references a type in a retained opening of `llvm::yaml`.
    let retained_h = "namespace llvm { namespace yaml { struct RetainedOnly {}; } }\n";
    let flow_retained = "#include \"retained.h\"\n\
                         #define FLOW(T) namespace llvm { namespace yaml { \
                         template<> struct Traits<T> { RetainedOnly r; }; } }\n\
                         FLOW(llvm::yaml::Hex8)\n";
    for compat in ["19", "22"] {
        let sources_a =
            multi_file_sources(&[("a.h", A_H), ("b.h", B_H), ("flow.h", flow_old_qual)], IO_CPP);
        sources_a.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");
            assert_eq!(
                respell_member_declarator_in_place(
                    &session,
                    terminal,
                    &[a, b, fl],
                    mason,
                    Unrooted
                ),
                Err(R::QualifierUnstable),
                "c{compat} body old-root qualifier"
            );
        });

        let sources_b = multi_file_sources(
            &[("a.h", A_H), ("b.h", B_H), ("retained.h", retained_h), ("flow.h", flow_retained)],
            IO_CPP,
        );
        sources_b.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");
            assert_eq!(
                respell_member_declarator_in_place(
                    &session,
                    terminal,
                    &[a, b, fl],
                    mason,
                    Unrooted
                ),
                Err(R::QualifierUnstable),
                "c{compat} body retained ref"
            );
        });
    }
}

#[test]
fn cross_tu_header_site_detects_other_unit_invocations() {
    let define_only = "#define FLOW(T) namespace llvm { namespace yaml { \
                       template<> struct Traits<T> {}; } }\n";
    let define_offset = u32::try_from(define_only.find("llvm").unwrap()).unwrap();
    for compat in ["19", "22"] {
        // Another unit includes the macro and expands `FLOW` as retained -> `LandingDiffers`.
        let expanding = format!("{define_only}FLOW(llvm::yaml::Hex8)\n");
        let tu_exp = "#include \"b.h\"\n#include \"flow.h\"\n";
        let sources_exp = multi_file_sources(&[("b.h", B_H), ("flow.h", &expanding)], tu_exp);
        sources_exp.check(compat, |fe| {
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let kept = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[b],
                &[OpeningWrapSegment {
                    opening: b,
                    start: None,
                    end: None,
                    side: SplitSide::Retained,
                }],
                fe.interner.intern("mason"),
                &[],
            )
            .unwrap();
            let site = fe.sm.loc(file_id(fe, "flow.h"), define_offset);
            assert_eq!(kept.header_site(site), Err(R::Landing(L::LandingDiffers)));
        });

        // Another unit includes the macro without expanding it -> `Ok(0)`.
        let tu_unused = "#include \"b.h\"\n#include \"flow.h\"\n";
        let sources_unused =
            multi_file_sources(&[("b.h", B_H), ("flow.h", define_only)], tu_unused);
        sources_unused.check(compat, |fe| {
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let kept = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[b],
                &[OpeningWrapSegment {
                    opening: b,
                    start: None,
                    end: None,
                    side: SplitSide::Retained,
                }],
                fe.interner.intern("mason"),
                &[],
            )
            .unwrap();
            let site = fe.sm.loc(file_id(fe, "flow.h"), define_offset);
            assert_eq!(kept.header_site(site), Ok(0));
        });
    }
}

#[test]
fn macro_brace_containment_certifies_split_parent_open_close_and_whole() {
    // With a retained sibling opening of `llvm::yaml`, `llvm::yaml` exists on
    // both `Real` and `New` sides, so projected scope lookup inside a
    // macro-delivered brace invocation (`[namespace.def]`, `[cpp.rescan]`)
    // depends on opening containment matching the opening and closing macro
    // brace expansion sites directly.
    let retained_h = "namespace llvm { namespace yaml { struct Unrelated {}; } }\n";
    let main = "\
#include \"retained.h\"
#include \"a.h\"
#include \"b.h\"
#include \"flow.h\"
void llvm::yaml::IO::get() {}
";
    let whole_macro = FLOW_H;
    let open_brace_macro = "\
#define OPEN_FLOW(T) namespace llvm { namespace yaml { template<> struct Traits<T> {};
OPEN_FLOW(llvm::yaml::Hex8)
} }
";
    let close_brace_macro = "\
#define CLOSE_FLOW(T) template<> struct Traits<T> {}; } }
namespace llvm { namespace yaml {
CLOSE_FLOW(llvm::yaml::Hex8)
";
    for compat in ["19", "22"] {
        for (label, flow) in [
            ("whole", whole_macro),
            ("open_brace", open_brace_macro),
            ("close_brace", close_brace_macro),
        ] {
            let headers =
                [("retained.h", retained_h), ("a.h", A_H), ("b.h", B_H), ("flow.h", flow)];
            let all_files = [
                ("retained.h", retained_h),
                ("a.h", A_H),
                ("b.h", B_H),
                ("flow.h", flow),
                ("main.cpp", main),
            ];
            let sources = multi_file_sources(&headers, main);
            let mut edited = HashMap::new();
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let terminal = row(fe, main, "llvm::yaml::IO::get");
                let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
                let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
                let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
                let mason = ast.symbols().intern("mason");
                let yaml = ast.symbols().intern("yaml");
                let fix = respell_member_declarator_in_place(
                    &session,
                    terminal,
                    &[a, b, fl],
                    mason,
                    Unrooted,
                )
                .unwrap_or_else(|e| panic!("c{compat} {label}: {e:?}"));
                assert_eq!(fix.declarator.namespace_prefix, [mason, yaml]);
                assert_eq!(fix.renamed_headers.len(), 3);
                assert_eq!(fix.macro_argument_edits.len(), 1);
                edited = apply_edits(fe, &all_files, "llvm", "mason", Unrooted, &fix);
            });
            run_edited_with_clang(
                compat,
                &headers,
                &edited,
                "int main() { llvm::yaml::Unrelated u; (void)u; \
                 mason::yaml::IO io; io.get(); \
                 mason::yaml::Traits<mason::yaml::Hex8> t; (void)t; return 0; }\n",
                None,
            );
        }
    }
}

#[test]
fn refuses_enclosing_nested_opening_colliding_with_leader_or_name() {
    // An enclosing nested namespace opened earlier in the same expansion
    // cannot be exempted when its name collides with an unrooted qualifier
    // leader or the row's own name (`[namespace.def]`, `[basic.lookup.unqual]`).
    let flow_leader = "\
#define FLOW(T) namespace llvm { namespace yaml { template<> struct Traits<T> {}; } }
FLOW(yaml::Hex8)
";
    // The row named like the nested opening is a redeclaration: a namespace
    // alias of a namespace the split renames whole would take the renamed
    // nomination path, which refuses a macro-written alias first.
    let b_sub =
        format!("{B_H}namespace llvm {{ namespace yaml {{ namespace sub {{ void sub(); }} }} }}\n");
    let flow_name = "\
#define FLOW(T) namespace llvm { namespace yaml { \
namespace sub { void sub(); } template<> struct Traits<T> {}; } }
FLOW(llvm::yaml::Hex8)
";
    for compat in ["19", "22"] {
        let sources_leader =
            multi_file_sources(&[("a.h", A_H), ("b.h", B_H), ("flow.h", flow_leader)], IO_CPP);
        sources_leader.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");
            assert_eq!(
                respell_member_declarator_in_place(
                    &session,
                    terminal,
                    &[a, b, fl],
                    mason,
                    Unrooted
                ),
                Err(R::Landing(L::EarlierInExpansion)),
                "c{compat} unrooted leader collision"
            );
        });

        let sources_name = multi_file_sources(
            &[("a.h", A_H), ("b.h", b_sub.as_str()), ("flow.h", flow_name)],
            IO_CPP,
        );
        sources_name.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let bs = root_openings_in(fe, "b.h", "llvm");
            let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mut openings = vec![a, fl];
            openings.extend(bs);
            let mason = ast.symbols().intern("mason");
            assert_eq!(
                respell_member_declarator_in_place(&session, terminal, &openings, mason, Unrooted),
                Err(R::Landing(L::EarlierInExpansion)),
                "c{compat} terminal name collision"
            );
        });
    }
}

#[test]
fn refuses_inline_enclosing_namespace_inside_macro_opening() {
    // An enclosing `inline` namespace opened in the same expansion alters
    // enclosing lookup (`[namespace.def]`, `[basic.lookup.unqual]`) and must
    // stay refused as `EarlierInExpansion`.
    let b_inline = "\
namespace llvm { namespace yaml {
struct IO { void get(); };
struct Hex8 {};
inline namespace v1 {
template<class T> struct Traits;
}
} }
";
    let flow_inline = "\
#define FLOW(T) namespace llvm { namespace yaml { \
inline namespace v1 { template<> struct Traits<T> {}; } } }
FLOW(llvm::yaml::Hex8)
";
    for compat in ["19", "22"] {
        let sources =
            multi_file_sources(&[("a.h", A_H), ("b.h", b_inline), ("flow.h", flow_inline)], IO_CPP);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let terminal = row(fe, IO_CPP, "IO::get");
            let [a] = root_openings_in(fe, "a.h", "llvm")[..] else { panic!() };
            let [b] = root_openings_in(fe, "b.h", "llvm")[..] else { panic!() };
            let [fl] = root_openings_in(fe, "flow.h", "llvm")[..] else { panic!() };
            let mason = ast.symbols().intern("mason");
            assert_eq!(
                respell_member_declarator_in_place(
                    &session,
                    terminal,
                    &[a, b, fl],
                    mason,
                    Unrooted
                ),
                Err(R::Landing(L::EarlierInExpansion)),
                "c{compat} inline enclosing namespace"
            );
        });
    }
}

#[test]
fn later_opening_refusal_precedes_the_object_check() {
    let src = "#define NS(...) namespace legacy { __VA_ARGS__ }
namespace legacy { template <class T> struct V { ~V() {} }; struct IO { void get(); }; }
struct X : legacy::V<int> {};
namespace legacy { template <class T> struct C { struct M : X {} u; void f(); }; }
NS(template <class T> void C<T>::f() { this->u.legacy::V<int>::~T(); })
void legacy::IO::get() {}
int main() {}";
    for compat in ["19", "22"] {
        Sources::new("", src).check_with_record_scope(
            compat,
            &["-std=c++20"],
            kiln_pp::PpRecordScope::Full,
            |fe| {
                let op = fe.ast.namespace_defs().find(|o| !o.namespace_kw.is_file()).unwrap().decl;
                let terminal = row(fe, src, "IO::get");
                let session = RequalSession::new(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let acme = fe.ast.symbols().intern("acme");
                assert_eq!(
                    respell_member_declarator_in_place(&session, terminal, &[op], acme, Unrooted),
                    Err(R::QualifierUnstable),
                    "level {compat}"
                );
            },
        );
    }
}
