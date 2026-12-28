//! The first name of a destructor call on a dependent object, in units that
//! got its rows from a header, a PCH or a module's declaration image (WP-5770).

use std::path::Path;
use std::process::Command;

use kiln_ast::ns_lookup::NsCounterfactual;
use kiln_ast::written_refs::RefRole;
use kiln_driver::{RequalReason, RequalSession};

use super::Sources;
use super::wp5231::{Unit, with_restored_pch};

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// Rows before, in and behind the call, some with another innermost
/// declaration (`J x`).
fn template(name: &str) -> String {
    format!(
        "template <class T> void {name}(T *p) {{\n\
         typedef int J;\n(J)1; J x = 2;\n(J)3; p->J::~J(); (J)4;\n}}\n"
    )
}

/// `<line> <answer>` for every row of a type `J`, those of destructor names left out.
fn owners(unit: &Unit<'_>) -> Vec<String> {
    let refs = &unit.ast.written_refs;
    let session = RequalSession::new(unit.ast, unit.sm, unit.pp, &NsCounterfactual::NONE);
    let rows = refs.iter().filter(|(id, row)| {
        row.role == RefRole::Type
            && refs.tilde(*id).is_none()
            && unit.sm.span_text(row.range) == Some("J")
    });
    rows.map(|(id, row)| {
        let line = unit.sm.line_col(unit.sm.spelling_loc(row.range.lo)).unwrap().line;
        let answer = session.projected_ref_owner(id).map(|_| ());
        format!("{line} {}", answer.map_or_else(|r| format!("{r:?}"), |()| "Ok".to_owned()))
    })
    .collect()
}

/// Only the name in front of `::~J` is a qualifier of the member access, in
/// the unit that has the template and in one that restores it, and also for
/// the unit's own template behind the restored one.
#[test]
fn a_destructor_name_behind_restored_rows() {
    let (header, own) = (template("carried"), template("own"));
    let reasons = [
        (3, RequalReason::NotNamespaceMember),
        (3, RequalReason::NotNamespaceMember),
        (4, RequalReason::NotNamespaceMember),
        (4, RequalReason::DependentMemberQualifier),
        (4, RequalReason::NotNamespaceMember),
    ];
    let lines = |first: u32| reasons.map(|(line, reason)| format!("{} {reason:?}", first + line));
    let compiler = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for compat in ["19", "22"] {
        let text = Sources::new(&header, &format!("#include \"lookup.h\"\n{own}"));
        text.check(compat, |fe| {
            let want = [lines(0), lines(1)].concat();
            assert_eq!(owners(&Unit::from_front_end(fe)), want, "c{compat} text");
        });

        let pch = Sources::new(&header, &own);
        with_restored_pch(&pch.0, &header, &own, compat, |unit| {
            assert_eq!(owners(&unit), [lines(0), lines(0)].concat(), "c{compat} PCH");
        });

        let image = Sources::new("", &format!("import m;\n{own}"));
        let interface = format!("export module m; export {{\n{header}}}\n");
        std::fs::write(image.0.join("m.cppm"), interface).unwrap();
        let pcm = image.0.join("m.pcm");
        let level = format!("-fclang-compat={compat}");
        let module = format!("-fmodule-file=m={}", pcm.display());
        let common = ["-std=c++20", TARGET, &level, "-fkiln-written-refs", "-fkiln-bmi-image"];
        let kiln = |args: &[&str]| {
            let mut command = Command::new(&compiler);
            let output = command.current_dir(&image.0).args(common).args(args).output().unwrap();
            let notes = String::from_utf8_lossy(&output.stderr).into_owned();
            assert!(output.status.success(), "c{compat} {args:?}: {notes}");
            notes
        };
        kiln(&["--precompile", "m.cppm", "-o", pcm.to_str().unwrap()]);
        let notes = kiln(&["-v", "-fsyntax-only", &module, "main.cpp"]);
        assert!(notes.contains("imported 'm' from its declaration image"), "c{compat}: {notes}");
        let args = ["-std=c++20", TARGET, "-fkiln-bmi-image", &module];
        image.check_with_args(compat, &args, |fe| {
            let want = [lines(1), lines(1)].concat();
            assert_eq!(owners(&Unit::from_front_end(fe)), want, "c{compat} image");
        });
    }
}

/// The text between the two macros' names reads like one name, and only the
/// declarations around the rows tell that `(HEAD)1` is no part of the call.
/// The call on an `int` keeps its answer beside one on a dependent object.
#[test]
fn a_row_of_no_dependent_call_keeps_its_answer() {
    let source = "\
typedef int J;
#define HEAD J
#define TAIL ::~J
void g() { (HEAD)1; }
template <class T> void f(T *p) { p->J TAIL (); }
void i(int *p) { p->J::~J(); }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check(compat, |fe| {
            let got = owners(&Unit::from_front_end(fe));
            assert_eq!([&got[0], &got[2]], ["2 Ok", "6 Ok"], "c{compat}: {got:?}");
        });
    }
}
