//! WP-5132 differential matrix: respelling the qualifier of a dependent
//! call whose callee is qualified in a non-dependent namespace
//! (`sys::swapByteOrder(v)`, reduced from public LLVM code).
//!
//! Dimensions:
//! 1. Where the callee is declared: directly in `llvm::sys`, in its inline
//!    namespace `v1`, or in `impl` and brought in by `using
//!    impl::swapByteOrder;`.
//! 2. One function template, or the template beside a non-viable
//!    `swapByteOrder(int&)`.
//! 3. How the qualifier is written: `sys::` (through `using namespace
//!    llvm;`), `llvm::sys::`, `::llvm::sys::`, or a namespace alias `S::`.
//! 4. Plain callee or template-id callee (`swapByteOrder<T>`).
//! 5. A better non-template overload `swapByteOrder(long&)` declared in
//!    `llvm::sys` after the template, or not ([temp.res.general]/1,
//!    [temp.nondep]: neither spelling sees it).
//! 6. The view: unchanged, or `llvm::sys` renamed in place to `llvm::host`.
//! 7. The requested spelling: every written component replaced by the path
//!    of the callee's namespace (`llvm::sys` or, for the inline layout,
//!    also `llvm::sys::v1`), rooted and unrooted.
//!
//! Each source also holds a resolved twin, the same qualified call in a
//! non-template function (`twin(long)`); the dependent call's verdict must
//! equal the twin's for every request (a refusal of both, under the renaming
//! view of an overload set, is the view's, not this rule's).
//!
//! Property: every certified edit, applied with the view's own source
//! change, gives a program that Kiln re-elaborates with no error at compat
//! 19 and 22, and that `clang++-19` and `clang++-22` compile, link and run
//! with exit 0, where `main` checks that the template (not the later
//! overload, not an extra one) ran. A pinned parenthesized qualified callee
//! `(sys::swapByteOrder)(v)` certifies under the same oracle
//! ([basic.lookup.argdep]/1). Pinned refusals: the unqualified
//! respelling (`DependentName`), a call held by a mangled type whose
//! spelling changes (`DependentName`), and a qualifier that finds an extra
//! overload (`QualifierUnstable`), whose edit, applied anyway, fails the
//! clang oracle (non-vacuity).

use std::collections::BTreeMap;
use std::time::Instant;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{RequalReason, RequalSession, respell_admissible};
use kiln_source::symbol::Symbol;

use super::{Scratch, fe_options, ns_decl, run_clang_batch, spell_prefix};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Direct,
    Inline,
    Using,
}

const LAYOUTS: [Layout; 3] = [Layout::Direct, Layout::Inline, Layout::Using];

/// `(written qualifier, components replaced)`.
const WRITTEN: [(&str, u8); 4] =
    [("sys::", 1), ("llvm::sys::", 2), ("::llvm::sys::", 2), ("S::", 1)];

const MARK: &str = "/*CALL*/";
const TWIN: &str = "/*TWIN*/";

fn source(layout: Layout, overloaded: bool, later: bool, written: &str, targs: bool) -> String {
    let template = "template<class T> void swapByteOrder(T &) { g = 1; }";
    let extra = if overloaded { " void swapByteOrder(int &) { g = 2; }" } else { "" };
    let decls = match layout {
        Layout::Direct => format!("namespace llvm {{ namespace sys {{ {template}{extra} }} }}\n"),
        Layout::Inline => format!(
            "namespace llvm {{ namespace sys {{ inline namespace v1 {{ {template}{extra} }} }} }}\n"
        ),
        Layout::Using => format!(
            "namespace impl {{ {template}{extra} }}\n\
             namespace llvm {{ namespace sys {{ using impl::swapByteOrder; }} }}\n"
        ),
    };
    let (targs, twin_targs) = if targs { ("<T>", "<long>") } else { ("", "") };
    let later = if later {
        "namespace llvm { namespace sys { void swapByteOrder(long &) { g = 3; } } }\n"
    } else {
        ""
    };
    format!(
        "int g = 0;\n{decls}namespace llvm {{ namespace S = sys; }}\nusing namespace llvm;\n\
         template<class T> T getU(T v) {{ {MARK}{written}swapByteOrder{targs}(v); return v; }}\n\
         long twin(long v) {{ {TWIN}{written}swapByteOrder{twin_targs}(v); return v; }}\n\
         {later}int main() {{ getU(1L); return g == 1 ? 0 : 1; }}\n"
    )
}

fn callee(fe: &FrontEnd<'_, '_>, src: &str) -> WrittenRefId {
    row_after(fe, src, MARK)
}

fn row_after(fe: &FrontEnd<'_, '_>, src: &str, mark: &str) -> WrittenRefId {
    let at = src.find(mark).unwrap() + mark.len();
    let name = at + src[at..].find("swapByteOrder").unwrap();
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(name).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Expr && r.range.lo == loc).then_some(id))
        .expect("callee row")
}

/// Applies the spelling at the dependent call and at its resolved twin.
fn respelled(src: &str, written: &str, spelling: &str) -> String {
    [MARK, TWIN].iter().fold(src.to_owned(), |src, mark| {
        src.replacen(&format!("{mark}{written}"), &format!("{mark}{spelling}"), 1)
    })
}

/// The source change of the renaming view.
fn renamed(src: &str) -> String {
    src.replace("namespace sys", "namespace host").replace("S = sys;", "S = host;")
}

fn reelaborate(scratch: &Scratch, label: &str, src: &str) {
    let file = scratch.write(&format!("dep_{label}.cpp"), src);
    for compat in [19u8, 22] {
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fclang-compat={compat}"),
            file.to_str().unwrap().to_owned(),
        ];
        let rep = run_front_end("kiln++", &args, fe_options(), |_| {}).unwrap();
        assert_eq!(
            rep.errors, 0,
            "{label} c{compat}: SOUNDNESS VIOLATION — certified edit failed Kiln re-elaboration: \
             {:?}\n{src}",
            rep.first_error
        );
    }
}

/// `(form, dependent call's verdict, resolved twin's verdict)`.
type Verdicts = Vec<(String, Result<String, RequalReason>, Result<String, RequalReason>)>;

/// Every requested spelling's verdicts, and the unqualified respelling's
/// for the dependent call.
fn query(
    scratch: &Scratch,
    label: &str,
    src: &str,
    layout: Layout,
    replaced: u8,
    rename: bool,
) -> (Verdicts, Result<Vec<Symbol>, RequalReason>) {
    let file = scratch.write(&format!("q_{label}.cpp"), src);
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".to_owned(), file.display().to_string()];
    let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
        let ast = fe.ast;
        let call = callee(fe, src);
        let twin = row_after(fe, src, TWIN);
        let sys = ns_decl(ast, &["llvm", "sys"]);
        let host = [ast.symbols().intern("llvm"), ast.symbols().intern("host")];
        let cf = if rename {
            NsCounterfactual { rename_ns: &[(sys, &host)], ..NsCounterfactual::NONE }
        } else {
            NsCounterfactual::NONE
        };
        let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        let mut targets = vec![("sys", sys)];
        if layout == Layout::Inline {
            targets.push(("v1", ns_decl(ast, &["llvm", "sys", "v1"])));
        }
        let mut verdicts = Vec::new();
        for (name, target) in targets {
            for rooted in [false, true] {
                let verdict = |id| {
                    respell_admissible(&session, id, replaced, NsRef::Real(target), rooted)
                        .map(|path| spell_prefix(ast, &path, rooted))
                };
                let form = format!("{name}_{}", if rooted { "r" } else { "u" });
                verdicts.push((form, verdict(call), verdict(twin)));
            }
        }
        let unqualified = respell_admissible(&session, call, replaced, NsRef::Real(ast.tu), false);
        (verdicts, unqualified)
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "{label}: {:?}\n{src}", rep.first_error);
    rep.value.unwrap()
}

/// WP-5132: the generated matrix above, then the pinned refusals with
/// their non-vacuity checks.
#[test]
#[allow(clippy::too_many_lines)]
fn requal_diff_dependent_qualified_call_matrix() {
    let start = Instant::now();
    let scratch = Scratch::new("dependent-call");
    let mut jobs: BTreeMap<String, String> = BTreeMap::new();
    let mut cells = 0usize;
    let mut certified = 0usize;
    let mut refused = 0usize;
    for layout in LAYOUTS {
        for overloaded in [false, true] {
            for later in [false, true] {
                for (written, replaced) in WRITTEN {
                    for targs in [false, true] {
                        for rename in [false, true] {
                            cells += 1;
                            let src = source(layout, overloaded, later, written, targs);
                            let label = format!(
                                "{layout:?}_{}_{}_{}_{}_{}",
                                u8::from(overloaded),
                                u8::from(later),
                                written.replace("::", "_").trim_matches('_'),
                                u8::from(targs),
                                u8::from(rename),
                            )
                            .to_lowercase();
                            let (verdicts, unqualified) =
                                query(&scratch, &label, &src, layout, replaced, rename);
                            assert_eq!(
                                unqualified,
                                Err(RequalReason::DependentName),
                                "{label}: unqualified respelling"
                            );
                            for (form, verdict, twin) in verdicts {
                                // The dependent call certifies exactly where its
                                // resolved twin does.
                                assert_eq!(verdict, twin, "{label} {form}: parity\n{src}");
                                let Ok(spelling) = verdict else {
                                    refused += 1;
                                    assert!(rename, "UNEXPECTED REFUSAL: {label} {form}\n{src}");
                                    continue;
                                };
                                let base = if rename { renamed(&src) } else { src.clone() };
                                let edited = respelled(&base, written, &spelling);
                                let tag = format!("{label}_{form}");
                                reelaborate(&scratch, &tag, &edited);
                                certified += 1;
                                jobs.entry(edited).or_insert(tag);
                            }
                        }
                    }
                }
            }
        }
    }
    let jobs: Vec<_> = jobs.into_iter().enumerate().map(|(i, (s, l))| (i, l, s)).collect();
    run_clang_batch(&scratch, "dc", &jobs, true);

    // A parenthesized qualified callee `(sys::f)(v)` is not an
    // unqualified-id, so no argument-dependent lookup ([basic.lookup.argdep]/1):
    // certified, and its edit passes the same oracle.
    let paren = source(Layout::Direct, true, true, "sys::", false)
        .replace("/*CALL*/sys::swapByteOrder(v)", "(/*CALL*/sys::swapByteOrder)(v)");
    let file = scratch.write("paren.cpp", &paren);
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".to_owned(), file.display().to_string()];
    let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let sys = NsRef::Real(ns_decl(fe.ast, &["llvm", "sys"]));
        let call = callee(fe, &paren);
        assert_eq!(fe.ast.written_refs.get(call).held_by_mangled_type(), Some(false));
        [false, true].map(|rooted| {
            respell_admissible(&session, call, 1, sys, rooted)
                .map(|path| spell_prefix(fe.ast, &path, rooted))
        })
    })
    .unwrap();
    let paren_jobs: Vec<_> = rep
        .value
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(i, verdict)| {
            let spelling =
                verdict.unwrap_or_else(|e| panic!("UNEXPECTED REFUSAL: paren {i}: {e:?}"));
            let edited = respelled(&paren, "sys::", &spelling);
            assert!(edited.contains(&format!("(/*CALL*/{spelling}swapByteOrder)(v)")), "{edited}");
            reelaborate(&scratch, &format!("paren_{i}"), &edited);
            (i, format!("paren_{i}"), edited)
        })
        .collect();
    run_clang_batch(&scratch, "dcparen", &paren_jobs, true);

    // Pinned refusals. An extra overload: `sys::v1::` finds the template
    // only, `llvm::sys::` also finds the better `swapByteOrder(long&)`.
    let extra = "int g = 0;\n\
        namespace llvm { namespace sys { inline namespace v1 { \
        template<class T> void swapByteOrder(T &) { g = 1; } } \
        void swapByteOrder(long &) { g = 2; } } }\n\
        using namespace llvm;\n\
        template<class T> T getU(T v) { /*CALL*/sys::v1::swapByteOrder(v); return v; }\n\
        int main() { getU(1L); return g == 1 ? 0 : 1; }\n";
    // A held call: the trailing return type's `decltype` is mangled.
    let held = "int g = 0;\n\
        namespace llvm { namespace sys { template<class T> int swapByteOrder(T &) { g = 1; return 0; } } }\n\
        using namespace llvm;\n\
        template<class T> auto getU(T v) -> decltype(/*CALL*/sys::swapByteOrder(v)) \
        { return sys::swapByteOrder(v); }\n\
        int main() { getU(1L); return g == 1 ? 0 : 1; }\n";
    let file = scratch.write("pinned_extra.cpp", extra);
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".to_owned(), file.display().to_string()];
    let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let sys = NsRef::Real(ns_decl(fe.ast, &["llvm", "sys"]));
        respell_admissible(&session, callee(fe, extra), 2, sys, true)
    })
    .unwrap();
    assert_eq!(rep.value.unwrap(), Err(RequalReason::QualifierUnstable));
    let file = scratch.write("pinned_held.cpp", held);
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".to_owned(), file.display().to_string()];
    let rep = run_front_end("kiln++", &args, fe_options(), |fe| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let sys = NsRef::Real(ns_decl(fe.ast, &["llvm", "sys"]));
        let call = callee(fe, held);
        [
            respell_admissible(&session, call, 0, NsRef::Real(fe.ast.tu), false),
            respell_admissible(&session, call, 1, sys, true),
        ]
    })
    .unwrap();
    assert_eq!(rep.value.unwrap(), [Ok(vec![]), Err(RequalReason::DependentName)]);
    // Non-vacuity: the refused extra-overload edit, applied, selects the
    // later-found `swapByteOrder(long&)`.
    let adversarial =
        vec![(0, "extra_overload".to_owned(), extra.replace("sys::v1::", "::llvm::sys::"))];
    run_clang_batch(&scratch, "dcadv", &adversarial, false);

    // Every cell of the unchanged view certifies both requested forms.
    assert!(certified >= cells, "certified={certified} cells={cells}");
    eprintln!(
        "requal_diff dependent-call summary: cells={cells} certified={certified} \
         refused_with_twin={refused} clang_unique={} adversarial_refused={} elapsed={:.2}s",
        jobs.len(),
        adversarial.len(),
        start.elapsed().as_secs_f64(),
    );
}
