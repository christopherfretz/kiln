//! WP-5997: a linkage specification or `export` block is no scope
//! ([dcl.link]/5, [module.interface]/1), so the answers for a name in an
//! out-of-line member of a class declared inside one are those for the same
//! program without the block: the row's target and owner, the certified
//! spellings, and the witnesses of a using-directive after the block.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::run_front_end;
use kiln_driver::{
    DirectiveLookup, Io, MovedDeclarations, RequalReason, SharedWriter, UsingDirectiveWitnessIndex,
    UsingDirectiveWitnesses, respell_admissible_projected,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, PpRecord, Preprocessor};
use kiln_sema::target::Target;
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

use super::{RequalSession, Scratch, lookup, ns, options, respell_admissible, spell};

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// The declarations, with `open` and `close` around the class.
fn declarations(open: &str, close: &str) -> String {
    format!(
        "namespace M {{ inline int g(double) {{ return 2; }} }}\n\
         {open} struct S {{ int f(); int h(); int p(); }};\n\
         inline int g(int) {{ return 1; }} {close}\n"
    )
}

/// `g(1.5)` calls `M::g`, `g(1)` and the pointer mean `::g`; `M::g` is a
/// candidate of all three through the directive.
const MEMBERS: &str = "\
using namespace M;
int S::f() { return g(1.5); }
int S::h() { return g(1); }
int S::p() { int (*q)(int) = g; return q(1); }
";

/// For each `g` of [`MEMBERS`]: the namespace of the declaration it means,
/// its owner, the spelling certified from the root, the projected spellings,
/// plain and from the root; then whether the directive's witness for it is
/// the selected declaration.
fn answers(
    ast: &Ast,
    sm: &SourceManager,
    record: &PpRecord,
    (main, src): (FileId, &str),
) -> Vec<String> {
    let session = RequalSession::new(ast, sm, record, &NsCounterfactual::NONE);
    let refs = &ast.written_refs;
    let shown = |n: NsRef| match n {
        NsRef::Real(d) if d == ast.tu => "::".to_owned(),
        NsRef::Real(d) if d == ns(ast, &["M"]) => "M".to_owned(),
        other => format!("{other:?}"),
    };
    let at = |needle: &str| {
        let offset = u32::try_from(src.find(needle).unwrap()).unwrap();
        let mut rows = refs.iter().filter(|(_, r)| {
            r.role == RefRole::Expr && sm.offset_of(r.range.lo) == Some((main, offset))
        });
        let (id, _) = rows.next().unwrap_or_else(|| panic!("no row for {needle}"));
        id
    };
    let rows = [at("g(1.5)"), at("g(1)"), at("g; return")];
    let directive = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::UsingDirective
                && ast.using_target(d).map(|n| ast.first(n)) == Some(ns(ast, &["M"]))
        })
        .unwrap();
    let moved = [lookup(ast, ns(ast, &["M"]), "g")];
    let witnesses = match UsingDirectiveWitnessIndex::new(ast, sm, MovedDeclarations::Decls(&moved))
        .query(directive)
    {
        UsingDirectiveWitnesses::Exact(list) => Ok(list),
        UsingDirectiveWitnesses::Unknown(gaps) => Err(format!("{:?}", gaps[0].reason)),
    };
    let named = |r: Result<Vec<_>, RequalReason>, rooted| match r {
        Ok(path) => format!("{}g", spell(ast, &path, rooted)),
        Err(reason) => format!("{reason:?}"),
    };
    let row = |id| {
        let entity = ast.strip_shadow(refs.get(id).entity.unwrap());
        let holder = ast.redecl_context(ast.decls.get(entity).ctx().unwrap());
        let witness = match &witnesses {
            Ok(list) => {
                let of = list.iter().filter(|w| w.lookup == DirectiveLookup::Written(id));
                format!("{:?}", of.map(|w| w.selected).collect::<Vec<_>>())
            }
            Err(reason) => reason.clone(),
        };
        format!(
            "{} {} root={} projected={},{} through={witness}",
            shown(NsRef::Real(ast.first(holder))),
            session.projected_ref_owner(id).map_or_else(|e| format!("{e:?}"), shown),
            named(respell_admissible(&session, id, 0, NsRef::Real(ast.tu), true), true),
            named(respell_admissible_projected(&session, id, 0, false), false),
            named(respell_admissible_projected(&session, id, 0, true), true),
        )
    };
    rows.map(row).to_vec()
}

/// `::g(1.5)` would call the block's `g(int)`: refused. `::g` for the
/// pointer means the same function but leaves the overload set, which is
/// refused outside a block too.
const WANT: [&str; 3] = [
    "M M root=QualifierUnstable projected=M::g,::M::g through=[true]",
    ":: :: root=::g projected=g,::g through=[false]",
    ":: :: root=QualifierUnstable projected=g,QualifierUnstable through=[false]",
];

fn run(args: &[&str]) {
    let args: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
    let io = Io {
        stdout: Box::new(std::io::sink()),
        stderr: SharedWriter::new(std::io::sink()),
        stdin: Box::new(std::io::empty()),
    };
    assert_eq!(kiln_driver::run(&args, io), 0, "{args:?}");
}

/// The answers for `src` parsed by the library entry with `args`.
fn parsed(scratch: &Scratch, src: &str, keys: bool, args: &[&str]) -> Vec<String> {
    let main = scratch.write("use.cpp", src);
    let mut words = vec!["-std=c++20".to_owned(), TARGET.to_owned(), "-fsyntax-only".to_owned()];
    words.extend(args.iter().map(|&a| a.to_owned()));
    words.push(main.to_str().unwrap().to_owned());
    let mut opts = options();
    opts.written_ref_keys = keys;
    let report = run_front_end("kiln++", &words, opts, |fe| {
        answers(fe.ast, fe.sm, fe.pp.record().unwrap(), (fe.main_file.unwrap(), src))
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{args:?}: {:?}", report.first_error);
    report.value.unwrap()
}

#[test]
fn text_answers_are_those_without_the_block() {
    let scratch = Scratch::new();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in [false, true] {
            for (open, close) in [
                ("", ""),
                ("extern \"C++\" {", "}"),
                ("extern \"C\" {", "}"),
                ("extern \"C++\" { extern \"C\" { extern \"C++\" {", "} } }"),
            ] {
                let src = declarations(open, close) + MEMBERS;
                let got = parsed(&scratch, &src, keys, &[compat]);
                assert_eq!(got, WANT, "{compat} keys={keys} {open}");
            }
        }
    }
}

/// A C++ header included inside the block, and a namespace opened inside the
/// block and again outside it, whose class is declared only outside.
#[test]
fn included_header_and_reopened_namespace() {
    let scratch = Scratch::new();
    let header = "#ifdef __cplusplus\nstruct S { int f(); int h(); int p(); };\n#endif\n\
                  inline int g(int) { return 1; }\n";
    scratch.write("legacy_api.h", header);
    let util = "namespace M { inline int g(double) { return 2; } }\n";
    let included = format!("extern \"C\" {{\n#include \"legacy_api.h\"\n}}\n{util}{MEMBERS}");
    let reopened = format!(
        "extern \"C++\" {{ namespace N {{ }} inline int g(int) {{ return 1; }} }}\n{util}\
         namespace N {{ struct S {{ int f(); int h(); int p(); }}; }}\n{}",
        MEMBERS.replace("int S::", "int N::S::")
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in [false, true] {
            for src in [&included, &reopened] {
                assert_eq!(parsed(&scratch, src, keys, &[compat]), WANT, "{compat} {src}");
            }
        }
    }
}

/// The class and the block come from a module: from the replayed unit and
/// from its declaration image. An `export` block's class is completed by an
/// implementation unit. No spelling of a declaration from a module is
/// certified, in a block or not, so beside the target, owner and witness of
/// [`WANT`], the answers are those for the unit that exports its
/// declarations one by one.
#[test]
fn module_answers_are_those_without_the_block() {
    let scratch = Scratch::new();
    let pcm = scratch.0.join("m.pcm");
    let pcm = pcm.to_str().unwrap();
    let file = format!("-fmodule-file=m={pcm}");
    let kiln = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let single = "namespace M { export inline int g(double) { return 2; } }\n\
                  export struct S { int f(); int h(); int p(); };\n\
                  export inline int g(int) { return 1; }\n";
    let units = [
        (single.to_owned(), "module m;"),
        (format!("export {}", declarations("export {", "}")), "module m;"),
        (format!("export {}", declarations("export extern \"C++\" {", "}")), "import m;"),
    ];
    let ends = |answer: &str| {
        let (named, rest) = answer.split_once(" root=").unwrap();
        format!("{named} {}", rest.split_once(" through=").unwrap().1)
    };
    for (compat, image) in ["-fclang-compat=19", "-fclang-compat=22"]
        .into_iter()
        .flat_map(|c| [(c, &[][..]), (c, &["-fkiln-bmi-image"][..])])
    {
        let mut unblocked = None;
        for (unit, first) in &units {
            let what = format!("{compat} {image:?} {unit}");
            let unit = scratch.write("m.cppm", &format!("export module m;\n{unit}"));
            let unit = unit.to_str().unwrap();
            let base = [&["-std=c++20", TARGET, compat][..], image].concat();
            run(&[&base[..], &["-fkiln-written-refs", "--precompile", unit, "-o", pcm]].concat());
            let src = format!("{first}\n{MEMBERS}");
            let main = scratch.write("use.cpp", &src);
            let out = std::process::Command::new(&kiln)
                .args(&base)
                .args(["-v", "-fsyntax-only", &file])
                .arg(main)
                .output()
                .unwrap();
            let from_image = String::from_utf8_lossy(&out.stderr)
                .contains("imported 'm' from its declaration image");
            assert_eq!(from_image, !image.is_empty(), "{what}");
            let args = [image, &[compat, &file][..]].concat();
            for keys in [false, true] {
                let got = parsed(&scratch, &src, keys, &args);
                let named: Vec<String> = got.iter().map(|a| ends(a)).collect();
                assert_eq!(named, WANT.map(ends), "{what} keys={keys}");
                assert_eq!(&got, unblocked.get_or_insert_with(|| got.clone()), "{what}");
            }
        }
    }
}

/// The class and the block come from a precompiled header. The library entry
/// refuses `-include-pch`, so the unit is continued from the snapshot here.
#[test]
fn pch_answers_are_those_of_the_text() {
    let scratch = Scratch::new();
    let pch = scratch.0.join("h.pch");
    for (compat, open) in
        [19, 22].into_iter().flat_map(|c| [(c, "extern \"C++\" {"), (c, "extern \"C\" {")])
    {
        let header = scratch.write("h.h", &declarations(open, "}"));
        run(&[
            "-std=c++20",
            TARGET,
            &format!("-fclang-compat={compat}"),
            "-fkiln-written-refs",
            "-fkiln-decl-extents",
            "-fkiln-pch-snapshot",
            "-x",
            "c++-header",
            header.to_str().unwrap(),
            "-o",
            pch.to_str().unwrap(),
        ]);
        let bytes = std::fs::read(&pch).unwrap();
        let layout = kiln_driver::pch_fuzz::layout(&bytes).expect("layout");
        let section = &bytes[layout.snapshot().expect("snapshot")];
        let roots = kiln_driver::pch_fuzz::lookup_log_range(section).expect("log range").end;
        let mut reader = kiln_snap::Reader::new(&section[roots..]);
        let sm: SourceManager = reader.get().expect("SourceManager");
        let interner: Arc<Interner> = reader.get().expect("Interner");
        let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        engine.snap_restore(&mut reader).expect("DiagEngine");
        let mut pp_opts = PpOptions::new(Std::Cxx20);
        pp_opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
        pp.snap_restore(&mut reader).expect("Preprocessor");
        let mut popts = ParseOptions {
            std: Std::Cxx20,
            written_refs: true,
            decl_extents: true,
            ..ParseOptions::default()
        };
        popts.clang_compat = compat;
        let target = Target::from_triple("x86_64-unknown-linux-gnu").expect("target");
        let limits = ConstexprLimits::default();
        let mut sema =
            kiln_parse::new_sema(Arc::clone(&interner), &engine, target.clone(), &popts, limits);
        sema.snap_restore(&mut reader).expect("Sema");
        sema.ast.written_refs.begin_ns_layout();
        let main = sm.add_virtual("use.cpp", MEMBERS.to_owned()).expect("main file");
        pp.enter_next_main_file(main).expect("enter main file");
        pp.record_directive_sites();
        let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        assert_eq!(engine.error_count(), 0, "{compat} {open}");
        let got = answers(&tu.ast, &sm, pp.record().expect("record"), (main, MEMBERS));
        assert_eq!(got, WANT, "{compat} {open}");
    }
}
