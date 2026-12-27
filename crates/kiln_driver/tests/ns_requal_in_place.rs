//! Qualification of a namespace definition at its original lexical site.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::DeclId;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NewNs, NsCounterfactual, NsRef, NsViewError};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{RequalReason, RequalSession, respell_out_of_line_in_place};

const MAIN: &str = "
#include \"lookup.h\"
namespace legacy::detail {
  struct Number { int n; };
  inline Number &operator+=(Number &a, int b) { a.n -= b; return a; }
  Number &operator+=(Number &, long);
  int hash_value(Number);
}
Number &detail::operator+=(Number &a, long b) { a.n += int(b); return a; }
int detail::hash_value(Number a) { return a.n; }
";

struct Sources(PathBuf);

impl Sources {
    fn new(header: &str, source: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("kiln-requal-in-place-{}-{serial}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lookup.h"), header).unwrap();
        std::fs::write(dir.join("main.cpp"), source).unwrap();
        Self(dir)
    }

    fn check(&self, compat: &str, check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
        self.check_with_args(compat, &["-std=c++20"], check);
    }

    fn check_with_args(
        &self,
        compat: &str,
        std_args: &[&str],
        check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
    ) {
        self.check_with_record_scope(compat, std_args, kiln_pp::PpRecordScope::Full, check);
    }

    fn check_with_record_scope(
        &self,
        compat: &str,
        std_args: &[&str],
        scope: kiln_pp::PpRecordScope,
        check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
    ) {
        let path = self.0.join("main.cpp");
        let mut args: Vec<String> = std_args.iter().map(|s| (*s).to_owned()).collect();
        args.push("-fsyntax-only".to_owned());
        args.push(format!("-fclang-compat={compat}"));
        args.push(path.to_string_lossy().into_owned());
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.decl_extents = true;
        opts.pp_record = true;
        opts.pp_record_scope = scope;
        opts.token_table = true;
        opts.record_lookups = true;
        let report = run_front_end("kiln++", &args, opts, |fe| check(fe)).unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }
}

impl Drop for Sources {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn row(fe: &FrontEnd<'_, '_>, source: &str, declarator: &str) -> WrittenRefId {
    let offset = source.rfind(declarator).unwrap() + declarator.rfind("::").unwrap() + 2;
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing declarator row for {declarator}"))
}

fn opening(fe: &FrontEnd<'_, '_>, file: &str, name: &str) -> DeclId {
    fe.ast
        .namespace_defs()
        .find(|n| {
            let Some((id, _)) = fe.sm.offset_of(n.namespace_kw) else { return false };
            Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == file)
                && fe
                    .ast
                    .decls
                    .get(n.decl)
                    .name()
                    .as_ident()
                    .is_some_and(|s| fe.ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("missing {name} opening in {file}"))
        .decl
}

#[test]
fn namespace_definition_keeps_position_with_a_retained_reopening() {
    for compat in ["19", "22"] {
        for guarded in [false, true] {
            let fixed = if guarded {
                "#if 1\ninline int fixed() { return 0; }\n#endif"
            } else {
                "inline int fixed() { return 0; }"
            };
            let header = format!(
                "namespace legacy::detail {{\n{fixed}\n}}\nusing namespace legacy;\nusing namespace detail;\n"
            );
            Sources::new(&header, MAIN).check(compat, |fe| {
                let ast = fe.ast;
                let retained = opening(fe, "lookup.h", "detail");
                let chosen = opening(fe, "main.cpp", "detail");
                let new_root = ast.symbols().intern("acme");
                let detail = ast.symbols().intern("detail");
                let cf = NsCounterfactual {
                    new_ns: &[NewNs { parent: NsRef::Real(ast.tu), name: new_root, inline: false }],
                    rehome_ns: &[(chosen, NsRef::New(0))],
                    ..Default::default()
                };
                let whole = NamespaceLookupAt::new(ast, fe.sm, &cf);
                if guarded {
                    assert!(
                        matches!(whole, Err(NsViewError::NotPlainText(d)) if d == retained),
                        "{whole:?}"
                    );
                } else {
                    assert!(whole.is_ok(), "{whole:?}");
                }
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                for declarator in ["detail::operator+=", "detail::hash_value"] {
                    let terminal = row(fe, MAIN, declarator);
                    assert_eq!(
                        respell_out_of_line_in_place(&session, terminal, &[chosen], new_root),
                        Ok(vec![new_root, detail]),
                        "{compat}, guard={guarded}, {declarator}"
                    );
                    assert_eq!(
                        respell_out_of_line_in_place(&session, terminal, &[retained], new_root),
                        Err(RequalReason::QualifierUnstable),
                        "{compat}, guard={guarded}, {declarator}"
                    );
                }
            });
        }
    }
}

#[test]
fn in_place_qualification_accepts_out_of_line_variable_definitions() {
    let header = "namespace legacy::detail {}\nusing namespace legacy;\n";
    for compat in ["19", "22"] {
        for declarator in ["legacy::detail::v", "detail::v"] {
            let source = format!(
                "#include \"lookup.h\"\nnamespace legacy::detail {{ extern int v; }}\nint {declarator} = 3;\n"
            );
            Sources::new(header, &source).check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let chosen = opening(fe, "main.cpp", "detail");
                let new_root = ast.symbols().intern("acme");
                assert_eq!(
                    respell_out_of_line_in_place(
                        &session,
                        row(fe, &source, declarator),
                        &[chosen],
                        new_root,
                    ),
                    Ok(vec![new_root, ast.symbols().intern("detail")]),
                    "{compat}, {declarator}"
                );
            });
            let edited = source
                .replacen("namespace legacy::detail", "namespace acme::detail", 1)
                .replace(declarator, "::acme::detail::v");
            Sources::new(header, &edited).check(compat, |_| {});
        }
    }
}

#[test]
fn in_place_qualification_checks_the_entire_overload_set_at_the_definition() {
    let using = "using namespace legacy; using namespace detail;\n";
    let overload = "struct Retained {}; Retained &operator+=(Retained &, int);";
    for compat in ["19", "22"] {
        for earlier in [false, true] {
            let reopening = format!("namespace legacy::detail {{ {overload} }}\n");
            let header = if earlier {
                format!("{reopening}{using}")
            } else {
                format!("namespace legacy::detail {{}}\n{using}")
            };
            let source = if earlier { MAIN.to_owned() } else { format!("{MAIN}{reopening}") };
            Sources::new(&header, &source).check(compat, |fe| {
                let ast = fe.ast;
                let chosen = opening(fe, "main.cpp", "detail");
                let new_root = ast.symbols().intern("acme");
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let terminal = row(fe, &source, "detail::operator+=");
                let detail = ast.symbols().intern("detail");
                let expected = if earlier {
                    Err(RequalReason::QualifierUnstable)
                } else {
                    Ok(vec![new_root, detail])
                };
                assert_eq!(
                    respell_out_of_line_in_place(&session, terminal, &[chosen], new_root),
                    expected,
                    "{compat}, earlier={earlier}"
                );
            });
        }
    }
}

#[test]
fn in_place_qualification_checks_the_projected_namespace_path() {
    let source = "
namespace legacy {
  namespace detail { void f(); }
  namespace alias = detail;
  inline namespace Hidden { namespace detail {} }
}
void legacy::alias::f() {}
";
    for compat in ["19", "22"] {
        Sources::new("", source).check(compat, |fe| {
            let ast = fe.ast;
            let base =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let r = row(fe, source, "alias::f");
            assert_eq!(
                respell_out_of_line_in_place(
                    &base,
                    r,
                    &[opening(fe, "main.cpp", "legacy")],
                    ast.symbols().intern("acme"),
                ),
                Err(RequalReason::QualifierUnstable),
            );
        });
    }
}

#[test]
fn in_place_qualification_checks_the_new_root_at_the_opening_token() {
    let header = "namespace legacy::detail {}\nusing namespace legacy; using namespace detail;\n";
    let source = MAIN
        .replace("namespace legacy::detail", "#define acme hidden\nnamespace legacy::detail")
        .replace("Number &detail::operator+=", "#undef acme\nNumber &detail::operator+=");
    for compat in ["19", "22"] {
        Sources::new(header, &source).check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let base =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for declarator in ["detail::operator+=", "detail::hash_value"] {
                assert_eq!(
                    respell_out_of_line_in_place(
                        &base,
                        row(fe, &source, declarator),
                        &[opening(fe, "main.cpp", "detail")],
                        acme,
                    ),
                    Err(RequalReason::QualifierIsMacro(acme)),
                    "{compat}, {declarator}"
                );
            }
        });
    }
}

#[path = "ns_requal_in_place/forwarders.rs"]
mod forwarders;
#[path = "ns_requal_in_place/linkage_and_friends.rs"]
mod linkage_and_friends;
#[path = "ns_requal_in_place/macro_openings.rs"]
mod macro_openings;
mod macro_witness;
#[path = "ns_requal_in_place/member.rs"]
mod member;
#[path = "ns_requal_in_place/nested_rename.rs"]
mod nested_rename;
#[path = "ns_requal_in_place/projected_owner.rs"]
mod projected_owner;
#[path = "ns_requal_in_place/retained.rs"]
mod retained;
#[path = "ns_requal_in_place/segments.rs"]
mod segments;
#[path = "ns_requal_in_place/wp4653.rs"]
mod wp4653;
#[path = "ns_requal_in_place/wp4780.rs"]
mod wp4780;
#[path = "ns_requal_in_place/wp4781.rs"]
mod wp4781;
#[path = "ns_requal_in_place/wp4800.rs"]
mod wp4800;
#[path = "ns_requal_in_place/wp4984.rs"]
mod wp4984;
#[path = "ns_requal_in_place/wp5136.rs"]
mod wp5136;
#[path = "ns_requal_in_place/wp5160.rs"]
mod wp5160;
#[path = "ns_requal_in_place/wp5162.rs"]
mod wp5162;
#[path = "ns_requal_in_place/wp5169.rs"]
mod wp5169;
#[path = "ns_requal_in_place/wp5172.rs"]
mod wp5172;
#[path = "ns_requal_in_place/wp5173.rs"]
mod wp5173;
#[path = "ns_requal_in_place/wp5176.rs"]
mod wp5176;
#[path = "ns_requal_in_place/wp5177.rs"]
mod wp5177;
#[path = "ns_requal_in_place/wp5178.rs"]
mod wp5178;
#[path = "ns_requal_in_place/wp5180.rs"]
mod wp5180;
#[path = "ns_requal_in_place/wp5191.rs"]
mod wp5191;
#[path = "ns_requal_in_place/wp5192.rs"]
mod wp5192;
#[path = "ns_requal_in_place/wp5198.rs"]
mod wp5198;
#[path = "ns_requal_in_place/wp5205.rs"]
mod wp5205;
#[path = "ns_requal_in_place/wp5219.rs"]
mod wp5219;
#[path = "ns_requal_in_place/wp5228.rs"]
mod wp5228;
#[path = "ns_requal_in_place/wp5231.rs"]
mod wp5231;
#[path = "ns_requal_in_place/wp5235.rs"]
mod wp5235;
#[path = "ns_requal_in_place/wp5248.rs"]
mod wp5248;
#[path = "ns_requal_in_place/wp5254.rs"]
mod wp5254;
#[path = "ns_requal_in_place/wp5273.rs"]
mod wp5273;
#[path = "ns_requal_in_place/wp5275.rs"]
mod wp5275;
#[path = "ns_requal_in_place/wp5278.rs"]
mod wp5278;
#[path = "ns_requal_in_place/wp5282.rs"]
mod wp5282;
#[path = "ns_requal_in_place/wp5315.rs"]
mod wp5315;
#[path = "ns_requal_in_place/wp5366.rs"]
mod wp5366;
#[path = "ns_requal_in_place/wp5378.rs"]
mod wp5378;
#[path = "ns_requal_in_place/wp5398.rs"]
mod wp5398;
#[path = "ns_requal_in_place/wp5403.rs"]
mod wp5403;
#[path = "ns_requal_in_place/wp5408.rs"]
mod wp5408;
#[path = "ns_requal_in_place/wp5415.rs"]
mod wp5415;
#[path = "ns_requal_in_place/wp5418.rs"]
mod wp5418;
#[path = "ns_requal_in_place/wp5426.rs"]
mod wp5426;
#[path = "ns_requal_in_place/wp5428.rs"]
mod wp5428;
#[path = "ns_requal_in_place/wp5432.rs"]
mod wp5432;
#[path = "ns_requal_in_place/wp5433.rs"]
mod wp5433;
#[path = "ns_requal_in_place/wp5435.rs"]
mod wp5435;
#[path = "ns_requal_in_place/wp5578.rs"]
mod wp5578;
#[path = "ns_requal_in_place/wp5587.rs"]
mod wp5587;
#[path = "ns_requal_in_place/wp5642.rs"]
mod wp5642;
#[path = "ns_requal_in_place/wp5642_random.rs"]
mod wp5642_random;
#[path = "ns_requal_in_place/wp5770.rs"]
mod wp5770;
#[path = "ns_requal_in_place/wp6068.rs"]
mod wp6068;
