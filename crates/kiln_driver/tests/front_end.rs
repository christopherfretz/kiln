//! The front-end library entry (`kiln_driver::front_end`, spec/driver.md
//! "Front-end library entry", WP-2120 for tooling clients): one `-fsyntax-only` parse
//! as a call, the closure seeing the parsed unit. Every test writes its
//! files to its own temporary directory and names them by absolute path.
#![forbid(unsafe_code)]

mod scratch;

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::Ast;
use kiln_ast::ids::DeclId;
use kiln_diag::{DiagId, SharedBuffer};
use kiln_driver::SharedWriter;
use kiln_driver::env::Environment;
use kiln_driver::front_end::{
    Consulted, ConsultedKind, Content, CutCause, FrontEnd, FrontEndError, FrontEndOptions,
    FrontEndReport, content_digest, run_front_end, std_config,
};
use kiln_pp::{DirGroup, DropReason, DroppedDir, Found, LookupForm, LookupLog, SearchDirOrigin};
use kiln_sema::Oven;
use kiln_source::{FileOrigin, Overlay};

// What a caller may move to another thread or share: the AST is both;
// the constant evaluator's state is `Send` but not `Sync` (its caches
// are `RefCell`s), so a caller shares it only by moving it.
const _: () = {
    const fn send<T: Send>() {}
    const fn sync<T: Sync>() {}
    send::<Ast>();
    sync::<Ast>();
    send::<Oven>();
    send::<FrontEndOptions>();
};

/// A fresh temporary directory, removed when dropped.
struct Scratch(scratch::ScratchDir);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = scratch::scratch(name);
        Scratch(dir)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

#[test]
fn spelling_provenance_checks_header_unit_source() {
    use kiln_pp::{IncContext, IncOutcome, Origin, SpelledIn};

    let s = Scratch::new("header-unit-spelling");
    let original = b"#define HUV 7\n#define HU_JOIN(a, b) a##b\n";
    let header = s.write("hu.h", original);
    let main = s.write("main.cpp", b"import \"hu.h\";\nint n = HUV + HU_JOIN(4, 2);\n");
    let pcm = s.path("hu.pcm");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let built = Command::new(kilnpp)
        .args(["-std=c++20", "-fmodule-header", &header, "-o", &pcm])
        .current_dir(&*s.0)
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let import = format!("-fmodule-file={pcm}");

    let check = |prebuilt, replayed, value, use_overlay| {
        let mut args = argv(&["-std=c++20", "-fsyntax-only", &main]);
        if prebuilt {
            args.push(import.clone());
        }
        let mut opts = in_dir(&s.0);
        opts.pp_record = true;
        if use_overlay {
            let mut overlay = Overlay::new();
            overlay.replace(&s.0.join("hu.h"), Arc::from(original.as_slice())).unwrap();
            opts.overlay = Some(Arc::new(overlay));
        }
        let r = run_front_end("kiln++", &args, opts, |fe| {
            if fe.diags.error_count() != 0 {
                return;
            }
            let rec = fe.pp.record().unwrap();
            let body = rec
                .exps()
                .iter()
                .find(|e| fe.interner.as_str(rec.def(e.def).def.name()) == "HUV")
                .unwrap();
            let def = rec.def(body.def);
            let IncContext::Inclusion(inc) = rec.inclusion_of(fe.sm, def.hash) else {
                panic!("the definition's file instance must be recorded");
            };
            assert_eq!(matches!(rec.inc(inc).outcome, IncOutcome::Imported), replayed);
            let loc = fe.sm.spelling_loc(body.entry);
            let (file, offset) = fe.sm.offset_of(loc).unwrap();
            assert_eq!(fe.sm.text(file).as_bytes()[offset as usize], value);
            let (made, join, kind) = rec
                .mades()
                .find_map(|loc| match rec.origin(fe.sm, loc) {
                    Origin::Made { exp: Some(exp), kind, .. }
                        if fe.interner.as_str(rec.def(rec.exp(exp).def).def.name())
                            == "HU_JOIN" =>
                    {
                        Some((loc, rec.exp(exp).def, kind))
                    }
                    _ => None,
                })
                .unwrap();
            for (at, expected) in [
                (def.hash, SpelledIn::File(def.hash)),
                (body.entry, SpelledIn::Body(body.def, loc)),
                (made, SpelledIn::Made(join, kind)),
            ] {
                assert_eq!(
                    rec.spelled_in(fe.sm, at),
                    expected,
                    "prebuilt={prebuilt}, value={value}, overlay={use_overlay}",
                );
            }
        })
        .unwrap();
        if prebuilt && use_overlay {
            assert_eq!(r.errors, 1);
            assert_eq!(r.first_error.unwrap().id, Some(DiagId::drv_front_end_overlay_input),);
            return;
        }
        assert_eq!(r.errors, 0, "{:?}", r.first_error);
    };

    check(false, false, b'7', false);
    check(true, true, b'7', false);
    s.write("hu.h", b"#define HUV 8\n#define HU_JOIN(a, b) a##b\n");
    check(true, false, b'8', false);
    check(false, false, b'8', false);
    check(true, false, b'7', true);
    check(false, false, b'7', true);
}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|&s| s.to_owned()).collect()
}

fn ident(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

fn has_decl(ast: &Ast, name: &str) -> bool {
    ast.decls.ids().any(|d| ident(ast, d) == name)
}

fn quiet() -> FrontEndOptions {
    FrontEndOptions::default()
}

fn captured() -> (FrontEndOptions, SharedBuffer) {
    let buf = SharedBuffer::new();
    let mut o = FrontEndOptions::default();
    o.stderr = Some(SharedWriter::new(buf.clone()));
    (o, buf)
}

#[test]
fn argv_visibility_options_match_emitted_visibility() {
    use kiln_ast::visibility::{Visibility, VisibilityOptions, VisibilityQuery};
    use kiln_driver::args::Args;
    use kiln_driver::{Io, run, visibility_options};

    let s = Scratch::new("visibility-options");
    let main = s.write(
        "visibility.cpp",
        b"inline int inlined() { return 1; }
          int normal() { return inlined(); }
          struct Widget { virtual int value(); };
          int Widget::value() { return normal(); }",
    );
    let visibility = |line: &str| {
        line.split_whitespace()
            .find_map(|word| match word {
                "hidden" => Some(Visibility::Hidden),
                "protected" => Some(Visibility::Protected),
                _ => None,
            })
            .unwrap_or(Visibility::Default)
    };
    for target in ["--target=aarch64-unknown-linux-gnu", "--target=x86_64-unknown-linux-gnu"] {
        for (flag, compat, expected) in [
            (
                "-fvisibility=hidden",
                "-fclang-compat=19",
                (Visibility::Hidden, Visibility::Hidden, false, 19),
            ),
            (
                "-fvisibility-inlines-hidden",
                "-fclang-compat=22",
                (Visibility::Default, Visibility::Default, true, 22),
            ),
            (
                "-fvisibility-ms-compat",
                "-fclang-compat=19",
                (Visibility::Hidden, Visibility::Default, false, 19),
            ),
            (
                "-fvisibility=protected",
                "-fclang-compat=22",
                (Visibility::Protected, Visibility::Protected, false, 22),
            ),
        ] {
            let common = [target, flag, compat, &main];
            let parse_argv = argv(&[&["-fsyntax-only"], common.as_slice()].concat());
            let args = Args::parse(&parse_argv);
            assert!(args.errors.is_empty(), "{:?}", args.errors);
            let opts = visibility_options(&args);
            let (value, ty, inlines_hidden, clang_compat) = expected;
            assert_eq!(opts, VisibilityOptions { value, ty, inlines_hidden, clang_compat });
            let parsed = run_front_end("kiln++", &parse_argv, quiet(), |fe| {
                let query = VisibilityQuery::new(fe.ast, opts);
                let decl = |name| fe.ast.decls.ids().find(|&d| ident(fe.ast, d) == name).unwrap();
                [
                    query.value_lv(decl("normal")).vis,
                    query.value_lv(decl("inlined")).vis,
                    query.class_lv(decl("Widget")).vis,
                ]
            })
            .unwrap();
            assert_eq!(parsed.errors, 0, "{target} {flag}");

            let emit_argv = argv(&[&["-S", "-emit-llvm", "-o", "-"], common.as_slice()].concat());
            let out = SharedBuffer::new();
            let err = SharedBuffer::new();
            let io = Io {
                stdout: Box::new(out.clone()),
                stderr: SharedWriter::new(err.clone()),
                stdin: Box::new(std::io::empty()),
            };
            assert_eq!(run(&emit_argv, io), 0, "{target} {flag}: {}", err.contents());
            let ir = out.contents();
            let definition = |name: &str| {
                ir.lines().find(|line| line.starts_with("define ") && line.contains(name)).unwrap()
            };
            let vtable = ir.lines().find(|line| line.starts_with("@_ZTV6Widget =")).unwrap();
            let emitted = [
                visibility(definition("@_Z6normalv(")),
                visibility(definition("@_Z7inlinedv(")),
                visibility(vtable),
            ];
            assert_eq!(parsed.value, Some(emitted), "{target} {flag}");
        }
    }
}

/// What a test compares across runs: the declarations' names, the
/// files and their origins, the tokens and the consulted paths.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    decls: Vec<String>,
    files: Vec<(String, FileOrigin)>,
    tokens: u64,
    consulted: Vec<Consulted>,
}

fn seen(fe: &FrontEnd<'_, '_>) -> Seen {
    Seen {
        decls: fe.ast.decls.ids().map(|d| ident(fe.ast, d).to_owned()).collect(),
        files: fe
            .sm
            .file_ids()
            .map(|f| (fe.sm.file_name(f).to_owned(), fe.sm.file_origin(f)))
            .collect(),
        tokens: fe.tokens,
        consulted: fe.consulted.to_vec(),
    }
}

/// Test 1: two headers, one starting with a byte-order mark, one holding
/// invalid UTF-8; the declarations, the files, their bytes, the tokens.
#[test]
fn two_headers_files_bytes_and_tokens() {
    let s = Scratch::new("headers");
    let a_bytes: &[u8] = b"\xEF\xBB\xBF#define A 1\nint a_decl;\n";
    let b_bytes: &[u8] = b"// bad \xFF\xFE bytes\nint b_decl;\n#define B 2\n";
    let a = s.write("a.h", a_bytes);
    let b = s.write("b.h", b_bytes);
    let main_bytes = format!("#include \"{a}\"\n#include \"{b}\"\nint main_v = A + B;\n");
    let main = s.write("main.cpp", main_bytes.as_bytes());
    let cl = argv(&["-fsyntax-only", &main]);
    let run = || {
        run_front_end("kiln++", &cl, quiet(), |fe| {
            assert!(has_decl(fe.ast, "a_decl"));
            assert!(has_decl(fe.ast, "b_decl"));
            assert!(has_decl(fe.ast, "main_v"));
            assert!(fe.main_file.is_some());
            for (path, bytes) in [(&main, main_bytes.as_bytes()), (&a, a_bytes), (&b, b_bytes)] {
                let f = fe
                    .sm
                    .file_ids()
                    .find(|&f| fe.sm.file_name(f) == path.as_str())
                    .unwrap_or_else(|| panic!("{path} is a buffer"));
                assert_eq!(fe.sm.file_origin(f), FileOrigin::Disk);
                assert_eq!(fe.sm.original_bytes(f).as_deref(), Some(bytes), "{path}");
            }
            seen(fe)
        })
        .unwrap()
    };
    let r = run();
    assert_eq!((r.errors, r.fatal, r.driver_errors), (0, false, 0), "{:?}", r.first_error);
    let first = r.value.unwrap();
    // By hand: `int a_decl ;` (3), `int b_decl ;` (3),
    // `int main_v = 1 + 2 ;` (7).
    assert_eq!(first.tokens, 13);
    assert_eq!(run().value.unwrap(), first, "the same on a second run");
}

/// Test 2: `__has_include` of a file never included and an `#embed`
/// resource are consulted, once each; an included file is not, even
/// when `__has_include` found it first.
#[test]
fn has_include_and_embed_are_consulted() {
    let s = Scratch::new("consulted");
    let probe = s.write("probe.h", b"int never;\n");
    let used = s.write("used.h", b"int used;\n");
    let data = s.write("data.bin", b"\x01\x02\x03");
    let main = s.write(
        "main.cpp",
        format!(
            "#if __has_include(\"{probe}\")\n#endif\n#if __has_include(\"{probe}\")\n#endif\n\
             #if __has_include(\"{used}\")\n#include \"{used}\"\n#endif\n\
             const unsigned char d[] = {{\n#embed \"{data}\"\n}};\n\
             static_assert(sizeof d == 3);\n"
        )
        .as_bytes(),
    );
    let r =
        run_front_end("kiln++", &argv(&["-fsyntax-only", "-std=c++26", &main]), quiet(), |fe| {
            fe.consulted.to_vec()
        })
        .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    assert_eq!(
        r.value.unwrap(),
        vec![
            Consulted {
                kind: ConsultedKind::Probe,
                path: probe,
                content: Some(Content::of(b"int never;\n")),
                bytes: None,
            },
            Consulted {
                kind: ConsultedKind::Embed,
                path: data,
                content: Some(Content { size: 3, digest: content_digest(b"\x01\x02\x03") }),
                bytes: None,
            },
        ]
    );
}

/// WP-3692 (a): `#include` and `#embed` of the same file (in either order)
/// still report one `Embed` entry for the `#embed` read, while a
/// `__has_include` / `__has_embed` probe of an entered file stays dropped.
#[test]
fn consulted_include_and_embed_same_file() {
    let s = Scratch::new("inc-embed");
    let hdr_bytes = b"constexpr int from_hdr = 7;\n";
    let hdr = s.write("d.h", hdr_bytes);
    let probe_only = s.write("only_entered.h", b"constexpr int entered_v = 1;\n");
    for (name, src) in [
        (
            "inc_then_embed.cpp",
            format!(
                "#include \"{hdr}\"\n\
                 #if __has_include(\"{probe_only}\") && __has_embed(\"{probe_only}\")\n\
                 #include \"{probe_only}\"\n#endif\n\
                 constexpr unsigned char e[] = {{\n#embed \"{hdr}\"\n}};\n\
                 static_assert(from_hdr == 7 && entered_v == 1 && sizeof e == {});\n",
                hdr_bytes.len()
            ),
        ),
        (
            "embed_then_inc.cpp",
            format!(
                "constexpr unsigned char e[] = {{\n#embed \"{hdr}\"\n}};\n\
                 #include \"{hdr}\"\n\
                 #include \"{probe_only}\"\n\
                 #if __has_include(\"{probe_only}\") && __has_embed(\"{probe_only}\")\n#endif\n\
                 static_assert(from_hdr == 7 && entered_v == 1 && sizeof e == {});\n",
                hdr_bytes.len()
            ),
        ),
    ] {
        let main = s.write(name, src.as_bytes());
        let r = run_front_end(
            "kiln++",
            &argv(&["-fsyntax-only", "-std=c++26", &main]),
            quiet(),
            |fe| fe.consulted.to_vec(),
        )
        .unwrap();
        assert_eq!(r.errors, 0, "{name}: {:?}", r.first_error);
        let got: Vec<_> =
            r.value.unwrap().into_iter().map(|c| (c.kind, c.path, c.content)).collect();
        assert_eq!(
            got,
            vec![(ConsultedKind::Embed, hdr.clone(), Some(Content::of(hdr_bytes)))],
            "{name}"
        );
    }
}

/// WP-3692 (b): two `#embed`s of one path with the file rewritten between
/// them (triggered deterministically by an `Overlay::create_with` lazy
/// loader on an included header between the two directives) report both
/// contents in order; likewise a `__has_include` probe followed by a
/// rewrite and an `#embed`.
#[test]
fn consulted_rewritten_file_reports_each_read() {
    let s = Scratch::new("rewrite");
    let data_path = s.0.join("data.bin");
    let data = s.write("data.bin", b"FIRST");
    let trigger_path = s.0.join("trigger.h");
    let mut ov = Overlay::new();
    let rewrite_target = data_path.clone();
    ov.create_with(
        &trigger_path,
        Box::new(move || {
            std::fs::write(&rewrite_target, b"SECOND")?;
            Ok(Arc::from(b"".as_slice()))
        }),
    )
    .unwrap();
    let trigger = trigger_path.to_string_lossy().into_owned();
    let main = s.write(
        "main.cpp",
        format!(
            "constexpr unsigned char a[] = {{\n#embed \"{data}\"\n}};\n\
             #include \"{trigger}\"\n\
             constexpr unsigned char b[] = {{\n#embed \"{data}\"\n}};\n\
             static_assert(sizeof a == 5 && a[0] == 'F');\n\
             static_assert(sizeof b == 6 && b[0] == 'S');\n"
        )
        .as_bytes(),
    );
    let mut opts = quiet();
    opts.overlay = Some(Arc::new(ov));
    let r = run_front_end("kiln++", &argv(&["-fsyntax-only", "-std=c++26", &main]), opts, |fe| {
        fe.consulted.to_vec()
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let got: Vec<_> = r.value.unwrap().into_iter().map(|c| (c.kind, c.path, c.content)).collect();
    assert_eq!(
        got,
        vec![
            (ConsultedKind::Embed, data.clone(), Some(Content::of(b"FIRST"))),
            (ConsultedKind::Embed, data, Some(Content::of(b"SECOND"))),
        ]
    );

    // Probe then rewrite then embed: two distinct contents, both reported in order.
    let probe_path = s.0.join("probe_rewrite.h");
    let probe = s.write("probe_rewrite.h", b"int before;\n");
    let trigger2_path = s.0.join("trigger2.h");
    let mut ov2 = Overlay::new();
    let rewrite_probe = probe_path.clone();
    ov2.create_with(
        &trigger2_path,
        Box::new(move || {
            std::fs::write(&rewrite_probe, b"AFTER")?;
            Ok(Arc::from(b"".as_slice()))
        }),
    )
    .unwrap();
    let trigger2 = trigger2_path.to_string_lossy().into_owned();
    let main2 = s.write(
        "main2.cpp",
        format!(
            "#if __has_include(\"{probe}\")\n#endif\n\
             #include \"{trigger2}\"\n\
             constexpr unsigned char e[] = {{\n#embed \"{probe}\"\n}};\n\
             static_assert(sizeof e == 5 && e[0] == 'A');\n"
        )
        .as_bytes(),
    );
    let mut opts2 = quiet();
    opts2.overlay = Some(Arc::new(ov2));
    let r2 =
        run_front_end("kiln++", &argv(&["-fsyntax-only", "-std=c++26", &main2]), opts2, |fe| {
            fe.consulted.to_vec()
        })
        .unwrap();
    assert_eq!(r2.errors, 0, "{:?}", r2.first_error);
    let got2: Vec<_> = r2.value.unwrap().into_iter().map(|c| (c.kind, c.path, c.content)).collect();
    assert_eq!(
        got2,
        vec![
            (ConsultedKind::Probe, probe.clone(), Some(Content::of(b"int before;\n"))),
            (ConsultedKind::Embed, probe, Some(Content::of(b"AFTER"))),
        ]
    );
}

/// WP-3692 (c): reading the same file twice with identical content merges
/// into one entry in first-met order (upgrading Probe to Embed).
#[test]
fn consulted_identical_reads_merge() {
    let s = Scratch::new("same-reads");
    let a = s.write("a.bin", b"SAME");
    let b = s.write("b.h", b"int b;\n");
    let main = s.write(
        "main.cpp",
        format!(
            "#if __has_include(\"{a}\")\n#endif\n\
             #if __has_include(\"{b}\")\n#endif\n\
             constexpr unsigned char x[] = {{\n#embed \"{a}\"\n}};\n\
             constexpr unsigned char y[] = {{\n#embed \"{a}\"\n}};\n\
             static_assert(sizeof x == 4 && sizeof y == 4);\n"
        )
        .as_bytes(),
    );
    let r =
        run_front_end("kiln++", &argv(&["-fsyntax-only", "-std=c++26", &main]), quiet(), |fe| {
            fe.consulted.to_vec()
        })
        .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let got: Vec<_> = r.value.unwrap().into_iter().map(|c| (c.kind, c.path, c.content)).collect();
    assert_eq!(
        got,
        vec![
            (ConsultedKind::Embed, a, Some(Content::of(b"SAME"))),
            (ConsultedKind::Probe, b, Some(Content::of(b"int b;\n"))),
        ]
    );
}

/// WP-3692 (d): `FrontEndOptions::consulted_bytes` defaults to `false`
/// (`bytes == None`); when `true`, each entry carries the shared bytes of
/// that read (`Arc::ptr_eq` with `SourceManager::shared_original_bytes` for
/// a loaded `__has_include` hit, and with an `Overlay` buffer for an
/// overlaid `#embed` or `__has_include`).
#[test]
fn consulted_bytes_switch_shares_buffers_and_defaults_to_none() {
    let s = Scratch::new("consulted-bytes");
    let probe_bytes = b"int probed_only;\n";
    let probe = s.write("probe.h", probe_bytes);
    let ov_probe_disk = s.0.join("ov_probe.h");
    let ov_probe = s.write("ov_probe.h", b"int disk;\n");
    let embed_bytes = b"\x00\x01\x02\xFFbinary";
    let embed = s.write("data.bin", embed_bytes);
    let ov_embed_disk = s.0.join("ov_data.bin");
    let ov_embed = s.write("ov_data.bin", b"disk");
    let main = s.write(
        "main.cpp",
        format!(
            "#if __has_include(\"{probe}\") && __has_include(\"{ov_probe}\")\n#endif\n\
             constexpr unsigned char a[] = {{\n#embed \"{embed}\"\n}};\n\
             constexpr unsigned char b[] = {{\n#embed \"{ov_embed}\"\n}};\n\
             static_assert(sizeof a == {} && sizeof b == 7);\n",
            embed_bytes.len()
        )
        .as_bytes(),
    );

    let ov_probe_arc: Arc<[u8]> = Arc::from(b"int from_overlay;\n".as_slice());
    let ov_embed_arc: Arc<[u8]> = Arc::from(b"OVERLAY".as_slice());
    let mut ov = Overlay::new();
    ov.replace(&ov_probe_disk, Arc::clone(&ov_probe_arc)).unwrap();
    ov.replace(&ov_embed_disk, Arc::clone(&ov_embed_arc)).unwrap();
    let ov = Arc::new(ov);

    let cl = argv(&["-fsyntax-only", "-std=c++26", &main]);

    // Default (consulted_bytes: false): bytes are None on every entry.
    let mut off = quiet();
    assert!(!off.consulted_bytes);
    off.overlay = Some(Arc::clone(&ov));
    let r_off = run_front_end("kiln++", &cl, off, |fe| fe.consulted.to_vec()).unwrap();
    assert_eq!(r_off.errors, 0, "{:?}", r_off.first_error);
    let c_off = r_off.value.unwrap();
    assert_eq!(c_off.len(), 4);
    assert!(c_off.iter().all(|c| c.bytes.is_none()));

    // Opt-in (consulted_bytes: true): shared bytes on every entry.
    let mut on = quiet();
    on.consulted_bytes = true;
    on.overlay = Some(Arc::clone(&ov));
    let r_on = run_front_end("kiln++", &cl, on, |fe| {
        let probe_id = fe.sm.loaded_file(std::path::Path::new(&probe)).unwrap();
        let ov_probe_id = fe.sm.loaded_file(std::path::Path::new(&ov_probe)).unwrap();
        let sm_probe = fe.sm.shared_original_bytes(probe_id).unwrap();
        let sm_ov_probe = fe.sm.shared_original_bytes(ov_probe_id).unwrap();
        let c = fe.consulted;
        assert_eq!(c.len(), 4);

        // Disk __has_include hit: matches file bytes and shares SourceManager's Arc.
        assert_eq!(c[0].kind, ConsultedKind::Probe);
        assert_eq!(c[0].path, probe);
        assert_eq!(c[0].content, Some(Content::of(probe_bytes)));
        let b0 = c[0].bytes.as_ref().unwrap();
        assert_eq!(&**b0, probe_bytes);
        assert!(Arc::ptr_eq(b0, &sm_probe));

        // Overlaid __has_include hit: shares both SourceManager's Arc and Overlay's Arc.
        assert_eq!(c[1].kind, ConsultedKind::Probe);
        assert_eq!(c[1].path, ov_probe);
        assert_eq!(c[1].content, Some(Content::of(&ov_probe_arc)));
        let b1 = c[1].bytes.as_ref().unwrap();
        assert_eq!(&**b1, &*ov_probe_arc);
        assert!(Arc::ptr_eq(b1, &sm_ov_probe));
        assert!(Arc::ptr_eq(b1, &ov_probe_arc));

        // Disk #embed: matches file bytes (arbitrary binary bytes).
        assert_eq!(c[2].kind, ConsultedKind::Embed);
        assert_eq!(c[2].path, embed);
        assert_eq!(c[2].content, Some(Content::of(embed_bytes)));
        assert_eq!(c[2].bytes.as_deref(), Some(&embed_bytes[..]));

        // Overlaid #embed: shares the Overlay's Arc without copying.
        assert_eq!(c[3].kind, ConsultedKind::Embed);
        assert_eq!(c[3].path, ov_embed);
        assert_eq!(c[3].content, Some(Content::of(&ov_embed_arc)));
        let b3 = c[3].bytes.as_ref().unwrap();
        assert_eq!(&**b3, &*ov_embed_arc);
        assert!(Arc::ptr_eq(b3, &ov_embed_arc));
    })
    .unwrap();
    assert_eq!(r_on.errors, 0, "{:?}", r_on.first_error);
}

/// Test 3: one error. The closure runs, and the first error is what the
/// text sink and the `kiln` executable print.
#[test]
fn one_error_matches_the_text_sink() {
    let s = Scratch::new("error");
    let main = s.write("main.cpp", b"int ok;\n#line 40 \"named.cpp\"\nint bad = undeclared;\n");
    let (opts, buf) = captured();
    let r = run_front_end("kiln++", &argv(&["-fsyntax-only", &main]), opts, |fe| {
        has_decl(fe.ast, "ok")
    })
    .unwrap();
    assert_eq!(r.value, Some(true));
    assert_eq!((r.errors, r.driver_errors, r.fatal), (1, 0, false));
    let first = r.first_error.unwrap();
    assert_eq!(first.id, Some(DiagId::sema_undeclared_var_use));
    let at = first.at.unwrap();
    let header = format!("{}:{}:{}: error: {}", at.file, at.line, at.column, first.message);
    let text = buf.contents();
    assert_eq!(text.lines().next(), Some(header.as_str()), "{text}");
    assert_eq!((at.file.as_str(), at.line, at.column), ("named.cpp", 40, 11));
    assert!(text.ends_with("1 error generated.\n"), "{text}");
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["-x", "c++", "-fsyntax-only", &main])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stderr), text, "as the executable prints it");
}

/// Test 4: no parse, and the command lines the entry refuses.
#[test]
fn no_parse_and_refusals() {
    let s = Scratch::new("refuse");
    let main = s.write("main.cpp", b"int x;\n");
    let never = |_: &FrontEnd<'_, '_>| -> u8 { panic!("not called") };

    let r =
        run_front_end("kiln++", &argv(&["-fsyntax-only", "-std=c++99x", &main]), quiet(), never)
            .unwrap();
    assert_eq!(r.value, None);
    assert!(r.driver_errors >= 1 && r.driver_errors == r.errors, "{r:?}");
    assert!(r.first_error.unwrap().message.contains("c++99x"));

    let missing = s.path("missing.cpp");
    let r = run_front_end("kiln++", &argv(&["-fsyntax-only", &missing]), quiet(), never).unwrap();
    assert_eq!(r.value, None);
    // As `kiln`: `no such file or directory`, then `no input files`.
    assert_eq!((r.driver_errors, r.errors), (2, 2));
    let first = r.first_error.unwrap();
    assert_eq!(first.id, Some(DiagId::drv_no_such_file));
    assert!(first.message.contains(&missing), "{first:?}");
    assert_eq!(first.at, None);

    let e = run_front_end("kiln++", &argv(&["-c", &main]), quiet(), never).unwrap_err();
    assert!(matches!(e, FrontEndError::NotSyntaxOnly), "{e:?}");
    let e = run_front_end("kiln++", &argv(&["-E", &main]), quiet(), never).unwrap_err();
    assert!(matches!(e, FrontEndError::NotSyntaxOnly), "{e:?}");
    let e = run_front_end("kiln++", &argv(&["-fsyntax-only", &main, &main]), quiet(), never)
        .unwrap_err();
    assert!(matches!(e, FrontEndError::NotOneInput), "{e:?}");
    let e = run_front_end("kiln++", &argv(&["-fsyntax-only"]), quiet(), never).unwrap_err();
    assert!(matches!(e, FrontEndError::NotOneInput), "{e:?}");
    let e = run_front_end("kiln++", &argv(&["-fsyntax-only", "-"]), quiet(), never).unwrap_err();
    assert!(matches!(e, FrontEndError::NotOneInput), "{e:?}");

    for cl in [
        argv(&["-fsyntax-only", "-verify", &main]),
        argv(&["-fsyntax-only", "-include-pch", &s.path("none.pch"), &main]),
    ] {
        let r = run_front_end("kiln++", &cl, quiet(), never).unwrap();
        assert_eq!(r.value, None, "{cl:?}");
        assert!(r.driver_errors >= 1, "{cl:?}");
        let refusals =
            r.first_error.iter().filter(|e| e.id == Some(DiagId::drv_front_end_unsupported));
        assert_eq!(refusals.count(), 1, "{cl:?}: {r:?}");
    }
}

/// Worker CPU accounting (WP-4267, spec/driver.md "Front-end library entry").
#[cfg(target_os = "linux")]
mod worker_cpu {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use super::{Scratch, argv, quiet, run_front_end};

    fn thread_cpu() -> Option<u64> {
        let stats = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
        stats.split_ascii_whitespace().next()?.parse().ok()
    }

    /// Burns `budget` CPU nanoseconds on this thread, independent of scheduling.
    fn burn_cpu(budget: u64) -> u64 {
        let wall = Instant::now();
        let start = thread_cpu().expect("thread schedstat");
        loop {
            for step in 0..32_768 {
                std::hint::black_box(step);
            }
            let sample = thread_cpu().expect("thread schedstat");
            if sample.saturating_sub(start) >= budget {
                return sample;
            }
            assert!(wall.elapsed() < Duration::from_secs(15), "thread schedstat did not advance");
        }
    }

    #[test]
    fn reports_the_worker_cpu_on_success_and_parse_errors() {
        if thread_cpu().is_none() {
            return;
        }
        let scratch = Scratch::new("worker-cpu-parse");
        for (source, ok) in [("int x;\n", true), ("int x = ;\n", false)] {
            let main = scratch.write("main.cpp", source.as_bytes());
            let cl = argv(&["-fsyntax-only", &main]);
            let report = run_front_end("kiln++", &cl, quiet(), |fe| {
                assert_eq!(std::thread::current().name(), Some("kiln-front-end"));
                assert_eq!(fe.diags.error_count() == 0, ok);
                burn_cpu(8_000_000)
            })
            .unwrap();
            assert_eq!(report.errors == 0, ok);
            assert!(report.thread_cpu >= report.value.expect("the callback ran"), "{report:?}");
        }
    }

    #[test]
    fn reports_teardown_cpu_when_the_callback_does_not_run() {
        struct OnDrop(Arc<AtomicU64>);

        impl Drop for OnDrop {
            fn drop(&mut self) {
                assert_eq!(std::thread::current().name(), Some("kiln-front-end"));
                self.0.store(burn_cpu(8_000_000), Ordering::Relaxed);
            }
        }

        if thread_cpu().is_none() {
            return;
        }
        let scratch = Scratch::new("worker-cpu-no-callback");
        let main = scratch.write("main.cpp", b"int x;\n");
        let missing = scratch.path("missing.cpp");
        for cl in [argv(&["-fsyntax-only", "-verify", &main]), argv(&["-fsyntax-only", &missing])] {
            let dropped = Arc::new(AtomicU64::new(0));
            let owned = OnDrop(Arc::clone(&dropped));
            let report = run_front_end("kiln++", &cl, quiet(), move |_| -> bool {
                drop(owned);
                panic!("callback ran for a refused input");
            })
            .unwrap();
            assert!(report.value.is_none() && report.errors > 0, "{report:?}");
            let teardown = dropped.load(Ordering::Relaxed);
            assert!(teardown > 0 && report.thread_cpu >= teardown, "{teardown}, {report:?}");
        }
    }

    #[test]
    fn excludes_time_waiting_for_another_thread_that_is_using_cpu() {
        const OTHER_CPU: u64 = 120_000_000;
        if thread_cpu().is_none() {
            return;
        }
        let scratch = Scratch::new("worker-cpu-isolation");
        let main = scratch.write("main.cpp", b"int x;\n");
        let report = run_front_end("kiln++", &argv(&["-fsyntax-only", &main]), quiet(), |_| {
            let before = thread_cpu().expect("worker schedstat");
            let wall = Instant::now();
            std::thread::spawn(|| burn_cpu(OTHER_CPU)).join().unwrap();
            let after = thread_cpu().expect("worker schedstat");
            assert!(wall.elapsed() >= Duration::from_nanos(OTHER_CPU / 2));
            assert!(after - before < OTHER_CPU / 2, "{before}, {after}");
            after
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{report:?}");
        let sample = report.value.expect("the callback ran");
        assert!((sample..sample + OTHER_CPU / 2).contains(&report.thread_cpu), "{report:?}");
    }
}

/// Test 5: a panicking closure, on both thread settings; a later call
/// works.
#[test]
fn panics_come_back_and_a_later_call_works() {
    let s = Scratch::new("panic");
    let main = s.write("main.cpp", b"int x;\n");
    let cl = argv(&["-fsyntax-only", &main]);
    for own_thread in [true, false] {
        let mut o = quiet();
        o.own_thread = own_thread;
        let e = run_front_end("kiln++", &cl, o.clone(), |_| -> u8 { panic!("boom {}", 7) })
            .unwrap_err();
        assert!(matches!(&e, FrontEndError::Panicked(m) if m == "boom 7"), "{e:?}");
        let e =
            run_front_end("kiln++", &cl, o.clone(), |_| -> u8 { panic!("literal") }).unwrap_err();
        assert!(matches!(&e, FrontEndError::Panicked(m) if m == "literal"), "{e:?}");
        let r = run_front_end("kiln++", &cl, o, |fe| has_decl(fe.ast, "x")).unwrap();
        assert_eq!((r.value, r.errors), (Some(true), 0));
        if !own_thread {
            assert_eq!(r.thread_cpu, 0);
        }
    }
}

/// Test 6: a module interface unit with every side output asked for:
/// nothing is written.
#[test]
fn no_side_outputs() {
    let s = Scratch::new("outputs");
    let main = s.write("m.cppm", b"export module m;\nexport constexpr int f() { return 1; }\n");
    let report = s.path("report.jsonl");
    let dep = s.path("m.d");
    let out = s.path("m.o");
    let pcm = s.path("m.pcm");
    let cl = argv(&[
        "-fsyntax-only",
        "-std=c++20",
        &format!("-fconstexpr-report={report}"),
        "-MD",
        "-MF",
        &dep,
        "-o",
        &out,
        &format!("-fmodule-output={pcm}"),
        &main,
    ]);
    let r = run_front_end("kiln++", &cl, quiet(), |fe| has_decl(fe.ast, "f")).unwrap();
    assert_eq!(r.value, Some(true));
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let left: Vec<_> = std::fs::read_dir(&s.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, vec![std::ffi::OsString::from("m.cppm")], "nothing but the input");
}

/// Test 7: eight threads, twice; each report equals the one run alone.
#[test]
fn concurrent_calls_do_not_interfere() {
    let s = Scratch::new("threads");
    let mains: Vec<String> = (0..8)
        .map(|i| {
            let h = s.write(&format!("h{i}.h"), format!("int h{i}_decl;\n").as_bytes());
            let err = if i % 2 == 1 { "int bad = nope;\n" } else { "" };
            let text = format!(
                "#include \"{h}\"\n#if __has_include(\"{}\")\n#endif\n{err}int v{i} = {i};\n",
                s.path(&format!("absent{i}.h"))
            );
            s.write(&format!("m{i}.cpp"), text.as_bytes())
        })
        .collect();
    let run = |main: &str| -> FrontEndReport<Seen> {
        let cl = argv(&["-fsyntax-only", "-fkiln-stack-size=64M", main]);
        run_front_end("kiln++", &cl, quiet(), seen).unwrap()
    };
    let alone: Vec<_> = mains.iter().map(|m| run(m)).collect();
    for _ in 0..2 {
        let together: Vec<_> = std::thread::scope(|sc| {
            let hs: Vec<_> = mains.iter().map(|m| sc.spawn(|| run(m))).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(together, alone);
    }
    assert_eq!(alone[1].errors, 1);
    assert_eq!(alone[0].errors, 0);
}

/// Test 8: nesting deeper than the stack is a fatal diagnostic, not a
/// crash, on a thread of the entry's own.
#[test]
fn deep_nesting_is_fatal_on_own_thread() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/stress/stack-guard-parens.cpp");
    let file = std::fs::canonicalize(file).unwrap();
    let cl = argv(&["-fsyntax-only", "-fkiln-stack-size=8M", file.to_str().unwrap()]);
    let r = run_front_end("kiln++", &cl, quiet(), |fe| fe.tokens).unwrap();
    assert!(r.fatal, "{r:?}");
    // A unit cut short is withheld (WP-5444): the closure does not run.
    assert!(r.value.is_none(), "the closure does not run on a unit cut short");
    assert!(
        matches!(
            r.unit_end.cut_short().map(|c| c.cause),
            Some(CutCause::Fatal(DiagId::sema_stack_exhausted))
        ),
        "{:?}",
        r.unit_end
    );
    let first = r.first_error.unwrap();
    assert!(first.message.contains("stack exhausted during parsing"), "{first:?}");
    assert_eq!(first.at.map(|p| p.line), Some(22));
}

/// Test 9: `record_lookups` logs a `__has_include` key that was not
/// found.
#[test]
fn record_lookups_logs_a_missing_key() {
    let s = Scratch::new("lookups");
    let main = s.write("main.cpp", b"#if __has_include(\"no_such_header.h\")\n#endif\nint x;\n");
    let cl = argv(&["-fsyntax-only", &main]);
    let mut o = quiet();
    o.record_lookups = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        let log = fe.lookups.expect("a lookup log");
        log.lookups.iter().any(|l| {
            l.name == "no_such_header.h"
                && l.form == LookupForm::Include
                && l.found == Found::Missing
        })
    })
    .unwrap();
    assert_eq!(r.value, Some(true));
    let r = run_front_end("kiln++", &cl, quiet(), |fe| fe.lookups.is_none()).unwrap();
    assert_eq!(r.value, Some(true), "no log unless asked");
}

/// WP-2620 (spec/pp.md "Lookup log", [cpp.include]/2): a lookup of an
/// absolute name is recorded, found or not, with `-include` among the
/// forms; `check_absolute` repeats them over the disk and names a
/// header that appeared, or one that went.
#[test]
fn record_lookups_logs_absolute_names() {
    let s = Scratch::new("abs-lookups");
    let pre = s.write("pre.h", b"#define PRE 1\n");
    let h = s.write("h.h", b"int h;\n");
    let (absent, none) = (s.path("absent.h"), s.path("none.bin"));
    let text = format!(
        "#include \"{h}\"\n#if __has_include(\"{absent}\") || __has_embed(\"{none}\")\n#error\n#endif\nstatic_assert(PRE);\n"
    );
    let main = s.write("main.cpp", text.as_bytes());
    let cl = argv(&["-fsyntax-only", "-Wno-everything", "-include", &pre, &main]);
    let mut o = quiet();
    o.record_lookups = true;
    let r = run_front_end("kiln++", &cl, o, |fe| fe.lookups.cloned()).unwrap();
    assert_eq!(r.errors, 0, "{r:?}");
    let log = r.value.flatten().expect("a lookup log");
    let got: Vec<(&str, LookupForm, &Found)> = log
        .lookups
        .iter()
        .filter(|l| l.name.starts_with('/'))
        .map(|l| (l.name.as_str(), l.form, &l.found))
        .collect();
    assert_eq!(
        got,
        [
            (pre.as_str(), LookupForm::Include, &Found::Absolute),
            (h.as_str(), LookupForm::Include, &Found::Absolute),
            (absent.as_str(), LookupForm::Include, &Found::Missing),
            (none.as_str(), LookupForm::Embed, &Found::Missing),
        ]
    );
    let check = || log.check_absolute(&mut kiln_pp::RealFs::new(), &|_| false);
    assert_eq!(check(), Ok(()));
    s.write("absent.h", b"\n");
    assert_eq!(
        check(),
        Err(format!("lookup of \"{absent}\" now finds '{absent}' (was not found)"))
    );
    std::fs::remove_file(&absent).unwrap();
    std::fs::remove_file(&pre).unwrap();
    assert_eq!(check(), Err(format!("lookup of \"{pre}\" now finds nothing (was '{pre}')")));
}

/// The lookup log of a `-fsyntax-only` run of `cl` (WP-1403), in the
/// working directory `cwd` when given, with the error count.
fn lookup_log(cl: &[&str], cwd: Option<&str>) -> (LookupLog, u32) {
    let mut o = quiet();
    o.record_lookups = true;
    o.working_directory = cwd.map(PathBuf::from);
    // The log of a unit cut short too (a module file not found): the
    // lookup log is the preprocessor's, read on such a unit (WP-5444).
    o.call_on_cut_short = true;
    let r = run_front_end("kiln++", &argv(cl), o, |fe| fe.lookups.cloned()).unwrap();
    (r.value.flatten().expect("a lookup log"), r.errors)
}

/// The search directory at `position` of the log's list.
fn listed(log: &LookupLog, position: u32) -> &str {
    &log.dirs[log.list[position as usize] as usize]
}

/// WP-3275 (spec/driver.md "Header search"): the lookup log names the
/// search directories the command gave that the list does not search,
/// each with its group, its place in the command's order and in the
/// list, and why: a nonexistent `-I`, one that is a symbolic link to an
/// earlier `-I` (kept is the earlier one), a `-I` the same as a later
/// `-isystem` (the system one is searched). The list itself is clang's.
#[cfg(unix)]
#[test]
fn lookup_log_names_dropped_search_directories() {
    let s = Scratch::new("dropped-dirs");
    let (a, b, sys) = (s.path("a"), s.path("b"), s.path("sys"));
    for d in [&a, &b, &sys] {
        std::fs::create_dir(d).unwrap();
    }
    let lnk = s.path("lnk");
    std::os::unix::fs::symlink(&a, &lnk).unwrap();
    let nope = s.path("nope");
    let main = s.write("main.cpp", b"int m;\n");
    let cl = ["-fsyntax-only", "-I", &a, "-I", &nope, "-I", &lnk, "-I", &b, "-I", &sys];
    let cl: Vec<&str> = cl.into_iter().chain(["-isystem", &sys, &main]).collect();
    let (log, errors) = lookup_log(&cl, None);
    assert_eq!(errors, 0);
    assert_eq!((listed(&log, 0), listed(&log, 1), listed(&log, 2)), (&*a, &*b, &*sys));
    assert_eq!(log.angled_start, 0);
    let user: Vec<&DroppedDir> = log.dropped.iter().filter(|d| !d.toolchain).collect();
    let dropped = |path: &str, spec, position, reason, kept| DroppedDir {
        path: path.to_owned(),
        group: DirGroup::Angled,
        toolchain: false,
        spec,
        position,
        reason,
        kept,
    };
    assert_eq!(
        user,
        [
            &dropped(&nope, 1, 1, DropReason::Nonexistent, None),
            &dropped(&lnk, 2, 1, DropReason::Duplicate, Some(0)),
            &dropped(&sys, 4, 2, DropReason::DuplicatesSystem, Some(2)),
        ]
    );
    assert_eq!(log.validate(), Ok(()));
}

/// WP-3275: a toolchain directory that does not exist (here the resource
/// directory's `include`) is named as the toolchain's, in the system
/// group, after the user's directories.
#[test]
fn lookup_log_names_a_nonexistent_toolchain_directory() {
    let s = Scratch::new("dropped-toolchain");
    let inc = s.path("inc");
    std::fs::create_dir(&inc).unwrap();
    let res = s.path("no-resource-dir");
    let main = s.write("main.cpp", b"int m;\n");
    let cl = ["-fsyntax-only", "-nostdinc++", "-resource-dir", &res, "-I", &inc, &main];
    let (log, errors) = lookup_log(&cl, None);
    assert_eq!(errors, 0);
    assert_eq!(listed(&log, 0), inc);
    let want = format!("{res}/include");
    let d = log.dropped.iter().find(|d| d.path == want).expect("the resource directory");
    assert_eq!(
        (d.group, d.toolchain, d.reason, d.kept, d.spec, d.position),
        (DirGroup::System, true, DropReason::Nonexistent, None, 1, 1)
    );
    assert!(log.dropped.iter().all(|d| d.toolchain), "{:?}", log.dropped);
}

/// WP-4218 + WP-4220: `kiln++ -x c++ -fsyntax-only empty.cpp` with and without
/// `-nobuiltininc` differ by `<resource>/include-clang22` and
/// `<resource>/include`, both marked `SearchDirOrigin::ResourceDir`; user,
/// C++ stdlib, system, and extern-C system origins are recorded in
/// `LookupLog::list_origins` and match `kiln_driver::search_list`.
#[test]
fn lookup_log_records_search_dir_origins() {
    let s = Scratch::new("search-dir-origins");
    let user_i = s.path("inc");
    let user_sys = s.path("sys");
    std::fs::create_dir(&user_i).unwrap();
    std::fs::create_dir(&user_sys).unwrap();
    let empty = s.write("empty.cpp", b"");

    let base_cl = ["-x", "c++", "-fsyntax-only", "-I", &user_i, "-isystem", &user_sys, &empty];
    let nobuiltin_cl = [
        "-x",
        "c++",
        "-fsyntax-only",
        "-nobuiltininc",
        "-I",
        &user_i,
        "-isystem",
        &user_sys,
        &empty,
    ];
    let (with_bi, e1) = lookup_log(&base_cl, None);
    let (without_bi, e2) = lookup_log(&nobuiltin_cl, None);
    assert_eq!((e1, e2), (0, 0));
    assert_eq!(with_bi.validate(), Ok(()));
    assert_eq!(without_bi.validate(), Ok(()));

    let pairs = |log: &LookupLog| -> Vec<(String, SearchDirOrigin)> {
        assert_eq!(log.list.len(), log.list_origins.len());
        log.list
            .iter()
            .zip(&log.list_origins)
            .map(|(&idx, &origin)| (log.dirs[idx as usize].clone(), origin))
            .collect()
    };
    let p_with = pairs(&with_bi);
    let p_without = pairs(&without_bi);

    // Every entry in `kiln_driver::search_list` matches `LookupLog` 1-for-1.
    let args = kiln_driver::args::Args::parse(&argv(&base_cl));
    let sl = kiln_driver::search_list(&args);
    let p_sl: Vec<(String, SearchDirOrigin)> =
        sl.dirs().iter().map(|d| (d.path.clone(), d.origin)).collect();
    assert_eq!(p_with, p_sl);

    // `-nobuiltininc` drops exactly the `ResourceDir` entries:
    // `<resource>/include-clang22` and `<resource>/include`.
    let diff: Vec<&(String, SearchDirOrigin)> =
        p_with.iter().filter(|e| !p_without.contains(e)).collect();
    assert_eq!(diff.len(), 2, "expected 2 resource dirs in diff: {diff:?}");
    assert!(diff[0].0.ends_with("/include-clang22"), "{diff:?}");
    assert_eq!(diff[0].1, SearchDirOrigin::ResourceDir);
    assert!(diff[1].0.ends_with("/include"), "{diff:?}");
    assert_eq!(diff[1].1, SearchDirOrigin::ResourceDir);
    assert!(!p_without.iter().any(|(_, o)| *o == SearchDirOrigin::ResourceDir));

    // User `-I` and `-isystem` are marked `User`, and toolchain dirs carry
    // their exact origins.
    assert!(p_with.contains(&(user_i.clone(), SearchDirOrigin::User)));
    assert!(p_with.contains(&(user_sys.clone(), SearchDirOrigin::User)));
    assert!(p_with.iter().any(|(_, o)| *o == SearchDirOrigin::ExternCSystem));
    assert!(
        p_with
            .iter()
            .any(|(p, o)| p.ends_with("/usr/include") && *o == SearchDirOrigin::ExternCSystem)
    );
}

/// The module probes of the lookup log (WP-3276), as (name, found).
fn module_probes(log: &LookupLog) -> Vec<(&str, bool)> {
    log.lookups
        .iter()
        .filter(|l| l.form == LookupForm::Module)
        .map(|l| (l.name.as_str(), l.found == Found::Absolute))
        .collect()
}

/// WP-3276 (spec/modules.md §2): `import m;` with two
/// `-fprebuilt-module-path`s logs every candidate it asked about, in
/// order, as an absolute name (the relative directory joined onto the
/// working directory, `./` kept), up to the hit; each is repeated as an
/// absolute lookup is.
#[test]
fn lookup_log_names_module_probes_hit() {
    let s = Scratch::new("module-probes");
    std::fs::create_dir(s.path("empty")).unwrap();
    let src = s.write("m.cppm", b"export module m;\nexport int mv = 1;\n");
    s.write("main.cpp", b"import m;\nint x = mv;\n");
    let cl = ["-fsyntax-only", "-std=c++20", "-fprebuilt-module-path=empty"];
    let cl: Vec<&str> = cl.into_iter().chain(["-fprebuilt-module-path=.", "main.cpp"]).collect();
    let (log, errors) = lookup_log(&cl, s.0.to_str());
    assert_eq!(errors, 0);
    let p = |name: &str| s.path(name);
    let empty = ["pcm", "cppm", "ixx", "cpp"].map(|e| p(&format!("empty/m.{e}")));
    let (dot_pcm, dot_cppm) = (p("./m.pcm"), p("./m.cppm"));
    let mut want: Vec<(&str, bool)> = empty.iter().map(|n| (n.as_str(), false)).collect();
    want.extend([(dot_pcm.as_str(), false), (dot_cppm.as_str(), true)]);
    assert_eq!(module_probes(&log), want);
    assert!(log.absolute());
    assert_eq!(log.check_absolute(&mut kiln_pp::RealFs::new(), &|_| false), Ok(()));
    std::fs::remove_file(&src).unwrap();
    let was = &dot_cppm;
    assert_eq!(
        log.check_absolute(&mut kiln_pp::RealFs::new(), &|_| false),
        Err(format!("lookup of module file \"{was}\" now finds nothing (was '{was}')"))
    );
}

/// WP-3276: an `import` that finds nothing logs every candidate as a
/// miss; one created later is a difference.
#[test]
fn lookup_log_names_module_probes_miss() {
    let s = Scratch::new("module-probes-miss");
    let d = s.path("d");
    std::fs::create_dir(&d).unwrap();
    let main = s.write("main.cpp", b"import q;\n");
    let path = format!("-fprebuilt-module-path={d}");
    let (log, errors) = lookup_log(&["-fsyntax-only", "-std=c++20", &path, &main], None);
    assert_eq!(errors, 1);
    let want = ["pcm", "cppm", "ixx", "cpp"].map(|e| format!("{d}/q.{e}"));
    let want: Vec<(&str, bool)> = want.iter().map(|n| (n.as_str(), false)).collect();
    assert_eq!(module_probes(&log), want);
    let ixx = s.write("d/q.ixx", b"export module q;\n");
    assert_eq!(
        log.check_absolute(&mut kiln_pp::RealFs::new(), &|_| false),
        Err(format!("lookup of module file \"{ixx}\" now finds '{ixx}' (was not found)"))
    );
}

#[test]
fn options_default() {
    let o = FrontEndOptions::default();
    assert!(o.stderr.is_none() && !o.record_lookups && o.own_thread && o.pch_probe);
    assert!(o.response_files && !o.decl_extents && !o.clause_extents);
    assert!(o.environment.is_process());
}

/// Test 10 (WP-2120, the environment): the driver's variables come from
/// `options.environment`, never from the process: `SOURCE_DATE_EPOCH`
/// fixes `__DATE__`, `KILN_RESOURCE_DIR` moves the resource directory.
#[test]
fn environment_is_the_options() {
    let s = Scratch::new("env");
    let main = s.write(
        "main.cpp",
        b"constexpr char d[] = __DATE__;\n\
          static_assert(d[0] == 'J' && d[4] == ' ' && d[5] == '1' && d[10] == '0');\n",
    );
    let cl = argv(&["-fsyntax-only", &main]);
    let mut o = quiet();
    o.environment = Environment::fixed([("SOURCE_DATE_EPOCH", "0")]);
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!(r.errors, 0, "Jan  1 1970: {:?}", r.first_error);
    let mut o = quiet();
    o.environment = Environment::fixed([("SOURCE_DATE_EPOCH", "86400000")]);
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!(r.errors, 1, "Sep 27 1972: {:?}", r.first_error);
    let mut o = quiet();
    o.environment = Environment::fixed([("KILN_RESOURCE_DIR", s.path("no-resources"))]);
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!(r.value, None);
    assert_eq!(r.first_error.unwrap().id, Some(DiagId::drv_cannot_read_predefines));
}

/// Test 11 (WP-2120): with `pch_probe` off, `-include h` is the header
/// even when `h.pch` is next to it; with it on, the probe makes it
/// `-include-pch`, which the entry refuses.
#[test]
fn pch_probe_can_be_turned_off() {
    let s = Scratch::new("probe");
    let h = s.write(
        "h.h",
        b"int from_header;
",
    );
    s.write("h.h.pch", b"not a precompiled header");
    let main = s.write(
        "main.cpp",
        b"int x = from_header;
",
    );
    let cl = argv(&["-fsyntax-only", "-include", &h, &main]);
    let r = run_front_end("kiln++", &cl, quiet(), |_| ()).unwrap();
    assert_eq!(r.value, None);
    assert_eq!(r.first_error.unwrap().id, Some(DiagId::drv_front_end_unsupported));
    let mut o = quiet();
    o.pch_probe = false;
    let r = run_front_end("kiln++", &cl, o, |fe| has_decl(fe.ast, "from_header")).unwrap();
    assert_eq!((r.value, r.errors), (Some(true), 0), "{:?}", r.first_error);
}

/// Test 12 (WP-2120): the time trace and the statistics log are not
/// written either (spec/driver.md "Front-end library entry": suppressed,
/// not refused).
#[test]
fn no_time_trace_or_statistics_log() {
    let s = Scratch::new("trace");
    let main = s.write("main.cpp", b"constexpr int f() { return 1; }\nstatic_assert(f());\n");
    let cl = argv(&[
        "-fsyntax-only",
        "-ftime-trace",
        &format!("-ftime-trace={}", s.path("trace.json")),
        "-fconstexpr-profile",
        "-o",
        &s.path("main.o"),
        &main,
    ]);
    let mut o = quiet();
    o.environment = Environment::fixed([("KILN_STATS_LOG", s.path("stats.log"))]);
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!((r.value, r.errors), (Some(()), 0), "{:?}", r.first_error);
    let left: Vec<_> = std::fs::read_dir(&s.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, vec![std::ffi::OsString::from("main.cpp")], "nothing but the input");
}

/// Test 13 (WP-2120): the job configuration of `-std=c++26` with no
/// other flag is the one a parse with that command line uses.
#[test]
fn std_config_is_the_jobs() {
    let r = std_config("c++26", &quiet()).unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    assert_eq!(r.thread_cpu, 0);
    let c = r.value.unwrap();
    assert!(c.pp_options.predefines.contains("#define __cplusplus 202400L"));
    assert!(c.pp_options.parser_pragmas && !c.pp_options.preprocessed_output);
    assert!(c.pp_options.modules.is_none());
    assert!(kiln_pp::FeatureQueries::has_builtin(&c.features, "__builtin_expect") > 0);
    assert!(
        c.parse_options.exceptions && c.parse_options.rtti && !c.parse_options.complex_promoted
    );
    let s = Scratch::new("config");
    let main = s.write("main.cpp", b"int x;\n");
    let cl = argv(&["-fsyntax-only", "-std=c++26", &main]);
    let r =
        run_front_end("kiln++", &cl, quiet(), |fe| (format!("{:?}", fe.parse_options), *fe.lang))
            .unwrap();
    let (popts, lang) = r.value.unwrap();
    assert_eq!(popts, format!("{:?}", c.parse_options));
    assert_eq!(lang, c.lang);
    let r = std_config("c++99x", &quiet()).unwrap();
    assert_eq!(r.value.map(|_| ()), None);
    assert_eq!(r.thread_cpu, 0);
    assert!(r.first_error.unwrap().message.contains("c++99x"));
    let promoted =
        kiln_driver::args::Args::parse(&argv(&["-fcomplex-arithmetic=promoted", "a.cpp"]));
    assert!(promoted.complex_promoted());
}

/// WP-3699: `std_config` validates `FrontEndOptions::working_directory` the
/// same way `run_front_end` does (WP-3693), returning
/// `FrontEndError::WorkingDirectory` instead of falling back to the process
/// current directory.
#[test]
fn std_config_bad_working_directory_is_an_error() {
    let s = Scratch::new("std-config-cwd-missing");
    let file = s.write("a.txt", b"not a directory\n");
    let missing = s.0.join("does-not-exist");
    assert!(missing.is_absolute() && !missing.exists());
    match std_config("c++26", &in_dir(&missing)) {
        Err(FrontEndError::WorkingDirectory { path, source }) => {
            assert_eq!(path, missing);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => panic!("expected WorkingDirectory(NotFound), got {other:?}"),
    }
    let file_path = PathBuf::from(&file);
    match std_config("c++26", &in_dir(&file_path)) {
        Err(FrontEndError::WorkingDirectory { path, source }) => {
            assert_eq!(path, file_path);
            assert_eq!(source.kind(), std::io::ErrorKind::NotADirectory);
        }
        other => panic!("expected WorkingDirectory(NotADirectory), got {other:?}"),
    }
}

/// The file names under `dir` with their modification times, sorted
/// (empty when `dir` does not exist).
fn tree(dir: &std::path::Path) -> Vec<(PathBuf, std::time::SystemTime)> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return v };
    for e in rd {
        let p = e.unwrap().path();
        if p.is_dir() {
            v.extend(tree(&p));
        } else {
            v.push((p.clone(), std::fs::metadata(&p).unwrap().modified().unwrap()));
        }
    }
    v.sort();
    v
}

/// Test 14 (WP-2120): the module-file cache of `import std;` is read
/// only under the entry (spec/modules.md §11.12): a miss builds the
/// module in process and stores nothing, a hit uses the entry `kiln++`
/// stored and leaves the cache as it was (no use stamp, no pruning).
/// The libc++ is a miniature in a sysroot, as in `tests/module_cache.rs`.
#[test]
fn module_cache_is_read_only() {
    let s = Scratch::new("cache");
    let sys = s.0.join("sys/usr");
    for d in ["include/c++/v1", "share/libc++/v1", "lib"] {
        std::fs::create_dir_all(sys.join(d)).unwrap();
    }
    s.write("sys/usr/include/c++/v1/answer.h", b"inline int answer() { return 42; }\n");
    s.write(
        "sys/usr/share/libc++/v1/std.cppm",
        b"module;\n#include <answer.h>\nexport module std;\n\
          export namespace std { using ::answer; }\n",
    );
    s.write(
        "sys/usr/share/libc++/v1/std.compat.cppm",
        b"module;\n#include <answer.h>\nexport module std.compat;\n\
          export import std;\nexport using ::answer;\n",
    );
    s.write("sys/usr/lib/libc++.modules.json", b"{}\n");
    let main = s.write("u.cpp", b"import std;\nstatic_assert(sizeof(std::answer()) > 0);\n");
    let sysroot = format!("--sysroot={}", s.path("sys"));
    let cache = s.0.join("cache");
    let cache_flag = format!("-fmodules-cache-path={}", cache.display());
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(&kilnpp)
        .args([&sysroot, "-stdlib=libc++", "-print-file-name=libc++.modules.json"])
        .output()
        .unwrap();
    if String::from_utf8_lossy(&o.stdout).trim() != s.path("sys/usr/lib/libc++.modules.json") {
        eprintln!("libc++ does not come from the sysroot here; skipping");
        return;
    }
    let flags = ["-v", "-fsyntax-only", "-std=c++20", &sysroot, "-stdlib=libc++", &cache_flag];
    let cl = argv(&[&flags[..], &[main.as_str()]].concat());
    let remarks = |buf: &SharedBuffer| -> Vec<String> {
        buf.contents()
            .lines()
            .filter_map(|l| l.strip_prefix("kiln++: module cache: "))
            .map(str::to_owned)
            .collect()
    };
    let (o, buf) = captured();
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let r = remarks(&buf);
    let dir = r
        .iter()
        .find_map(|l| {
            l.strip_prefix("no entry in '")?
                .strip_suffix("' for 'std'; building it from its source")
        })
        .unwrap_or_else(|| panic!("{r:?}"))
        .to_owned();
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(!cache.exists(), "a miss stores nothing");
    // The key names the executable, so `kiln++`'s entry is copied to the
    // directory this program's key names.
    let o = Command::new(&kilnpp).args(&cl).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let theirs = tree(&cache);
    let pcm = &theirs.iter().find(|(p, _)| p.ends_with("std.pcm")).expect("kiln++ stored std").0;
    let ours = std::path::Path::new(&dir);
    std::fs::create_dir_all(ours).unwrap();
    std::fs::copy(pcm, ours.join("std.pcm")).unwrap();
    let stamp = std::fs::read_to_string(pcm.with_file_name("std.stamp")).unwrap();
    let stamp = stamp.replace(pcm.to_str().unwrap(), ours.join("std.pcm").to_str().unwrap());
    std::fs::write(ours.join("std.stamp"), stamp).unwrap();
    let stored = tree(&cache);
    let (o, buf) = captured();
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    assert_eq!(remarks(&buf), [format!("using '{}' for 'std'", ours.join("std.pcm").display())]);
    assert_eq!(tree(&cache), stored, "a hit changes nothing");
}

/// `FrontEndOptions::pp_record` (WP-2110, spec/pp.md "Preprocessing
/// record"): off, the preprocessor keeps no record; on, the closure reads
/// it, with one expansion per macro use, each naming its definition.
#[test]
fn preprocessing_record() {
    let s = Scratch::new("pp-record");
    let main = s.write(
        "main.cpp",
        b"#define SQ(x) ((x) * (x))\n#define TWO 2\nint a = SQ(TWO);\nint b = SQ(3) + TWO;\n",
    );
    let cl = argv(&["-fsyntax-only", &main]);
    let off = run_front_end("kiln++", &cl, quiet(), |fe| fe.pp.record().is_none()).unwrap();
    assert_eq!(off.errors, 0);
    assert_eq!(off.value, Some(true));
    let mut on = quiet();
    on.pp_record = true;
    let r = run_front_end("kiln++", &cl, on, |fe| {
        let rec = fe.pp.record().expect("a record with pp_record on");
        assert!(rec.is_complete());
        let interner = fe.pp.interner();
        let mut names: Vec<String> = rec
            .exps()
            .iter()
            .map(|e| interner.as_str(rec.def(e.def).def.name()).to_owned())
            .collect();
        names.sort();
        names
    })
    .unwrap();
    assert_eq!(r.errors, 0);
    assert_eq!(r.value.unwrap(), ["SQ", "SQ", "TWO", "TWO"]);

    // WP-3729: `FrontEndOptions::pp_record_scope = Structure` keeps conditionals
    // and inclusions while recording no macro definitions or expansions.
    let mut st = quiet();
    st.pp_record = true;
    st.pp_record_scope = kiln_pp::PpRecordScope::Structure;
    let r = run_front_end("kiln++", &cl, st, |fe| {
        let rec = fe.pp.record().expect("a record with pp_record on");
        assert_eq!(rec.scope(), kiln_pp::PpRecordScope::Structure);
        assert!(rec.is_complete());
        (rec.defs().len(), rec.exps().len())
    })
    .unwrap();
    assert_eq!(r.errors, 0);
    assert_eq!(r.value.unwrap(), (0, 0));
}

/// WP-2320: `FrontEndOptions::written_refs` records the written-reference
/// table (spec/ast.md §18) and prints nothing; the table the closure reads
/// on the finished tree renders exactly as the executable's
/// `-fkiln-dump-written-refs` output for the same input (spec/driver.md
/// "Front-end library entry"). Off, the table is empty.
#[test]
fn written_refs_equal_the_dump() {
    let s = Scratch::new("written-refs");
    s.write("h.h", b"namespace n { template <class T> T twice(T x) { return x + x; } }\n");
    let main = s.write(
        "main.cpp",
        b"#include \"h.h\"\n#define CALL(f) n::f(2)\nstruct S { int m; };\n\
          int g(S s) { return n::twice(s.m) + CALL(twice<long>); }\n",
    );
    let cl = argv(&["-std=c++26", "-fsyntax-only", &main]);
    let off = run_front_end("kiln++", &cl, quiet(), |fe| fe.ast.written_refs.len()).unwrap();
    assert_eq!((off.errors, off.value), (0, Some(0)));
    let (mut on, buf) = captured();
    on.written_refs = true;
    let r = run_front_end("kiln++", &cl, on, |fe| {
        assert!(fe.parse_options.written_refs);
        fe.ast.written_refs.dump(fe.ast, fe.sm, fe.main_file)
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    assert_eq!(buf.contents(), "", "the switch prints nothing");
    let table = r.value.unwrap();
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mut dump_cl = cl.clone();
    dump_cl.insert(2, "-fkiln-dump-written-refs".to_owned());
    let out = Command::new(&kilnpp).args(&dump_cl).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let dump = String::from_utf8(out.stdout).unwrap();
    assert!(dump.contains("'twice'") && dump.contains("h.h:"), "{dump}");
    assert_eq!(table, dump);
}

/// WP-2122: a developer switch that changes a run's result is read from
/// `FrontEndOptions::environment` (spec/driver.md "Front-end library
/// entry", the environment table). `KILN_WREF_RAW` prefixes each line of
/// the written-reference dump with the name's raw location: two runs in
/// one process with different environments dump differently, and the
/// process's own `KILN_WREF_RAW` reaches only a run under
/// `Environment::process()`. The process variable is set by running this
/// test again in a child (no `set_var`: it is `unsafe`).
#[test]
fn developer_switches_follow_the_environment() {
    if std::env::var_os("KILN_WREF_RAW").is_none() {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "developer_switches_follow_the_environment", "--nocapture"])
            .args(["--test-threads=1"])
            .env("KILN_WREF_RAW", "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{text}{}", String::from_utf8_lossy(&out.stderr));
        assert!(text.contains("1 passed"), "the child ran the test: {text}");
        return;
    }
    let s = Scratch::new("dev-switches");
    let main = s.write("main.cpp", b"int v;\nint w = v;\n");
    let cl = argv(&["-std=c++26", "-fsyntax-only", &main]);
    let dump = |environment: Environment| {
        let mut o = quiet();
        o.written_refs = true;
        o.environment = environment;
        let r = run_front_end("kiln++", &cl, o, |fe| {
            fe.ast.written_refs.dump(fe.ast, fe.sm, fe.main_file)
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{:?}", r.first_error);
        r.value.unwrap()
    };
    let raw = dump(Environment::fixed([("KILN_WREF_RAW", "1")]));
    let plain = dump(Environment::fixed::<&str, &str>([]));
    assert!(raw.starts_with('#') && raw.contains(" 2:9-2:10  expr  'v' -> v@1:5"), "{raw}");
    assert_eq!(
        plain, "2:9-2:10  expr  'v' -> v@1:5 in=w@2:5 routes=ord(::->v@1:5)\n",
        "the process's variable"
    );
    assert!(dump(Environment::process()).starts_with('#'), "the process environment");
}

/// The process's current directory, which no test of this file changes.
fn process_cwd() -> PathBuf {
    std::env::current_dir().unwrap()
}

/// `FrontEndOptions::working_directory` (WP-2121, spec/driver.md "Working
/// directory"): the options of a run in `dir`.
fn in_dir(dir: &std::path::Path) -> FrontEndOptions {
    let mut o = quiet();
    o.working_directory = Some(dir.to_owned());
    o
}

/// WP-2121: two runs of the same relative command line (`-I inc a.cpp`)
/// in two working directories, inside the front end at the same time,
/// each see their own files; the process's current directory is neither
/// used nor changed ([lex.header]: a quoted name searches the includer's
/// directory, then `-I`).
#[test]
fn working_directories_run_at_the_same_time() {
    let before = process_cwd();
    let dirs: Vec<Scratch> = ["one", "two"]
        .iter()
        .map(|n| {
            let s = Scratch::new(&format!("cwd-{n}"));
            std::fs::create_dir_all(s.0.join("inc")).unwrap();
            s.write("inc/h.h", format!("int from_{n};\n").as_bytes());
            s.write("a.cpp", format!("#include \"h.h\"\nint main_{n} = 1;\n").as_bytes());
            s
        })
        .collect();
    assert!(!std::path::Path::new("a.cpp").exists(), "no a.cpp in the process's directory");
    let cl = argv(&["-fsyntax-only", "-I", "inc", "a.cpp"]);
    let inside = AtomicU32::new(0);
    let run = |s: &Scratch| {
        run_front_end("kiln++", &cl, in_dir(&s.0), |fe| {
            // Wait (bounded) until the other run is inside its closure
            // too: both parses have happened, neither has returned.
            inside.fetch_add(1, Ordering::SeqCst);
            let start = std::time::Instant::now();
            while inside.load(Ordering::SeqCst) < 2 && start.elapsed().as_secs() < 60 {
                std::thread::yield_now();
            }
            let files: Vec<String> =
                fe.sm.file_ids().map(|f| fe.sm.file_name(f).to_owned()).collect();
            (inside.load(Ordering::SeqCst), seen(fe).decls, files)
        })
        .unwrap()
    };
    let reports: Vec<_> = std::thread::scope(|sc| {
        let hs: Vec<_> = dirs.iter().map(|s| sc.spawn(|| run(s))).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (r, n) in reports.into_iter().zip(["one", "two"]) {
        assert_eq!((r.errors, r.driver_errors), (0, 0), "{n}: {:?}", r.first_error);
        let (together, decls, files) = r.value.unwrap();
        assert_eq!(together, 2, "{n}: both runs were inside the front end at once");
        assert!(decls.contains(&format!("from_{n}")) && decls.contains(&format!("main_{n}")));
        let other = if n == "one" { "from_two" } else { "from_one" };
        assert!(!decls.iter().any(|d| d == other), "{n}: {decls:?}");
        // The buffers keep the names as written.
        assert!(files.iter().any(|f| f == "a.cpp"), "{files:?}");
        assert!(files.iter().any(|f| f == "inc/h.h"), "{files:?}");
    }
    assert_eq!(process_cwd(), before, "the process's directory is unchanged");
}

/// WP-2121: `__FILE__` and a diagnostic's path stay as written, relative
/// ([cpp.predefined]: `__FILE__` is the presumed name of the source
/// file; [cpp.line] names keep their spelling), while the files open in
/// the working directory.
#[test]
fn file_macro_and_diagnostics_stay_relative() {
    let s = Scratch::new("cwd-names");
    std::fs::create_dir_all(s.0.join("inc")).unwrap();
    s.write("inc/h.h", b"#define HF __FILE__\nint bad = nope;\n");
    s.write(
        "a.cpp",
        b"#include \"h.h\"\n\
          static_assert(__builtin_strcmp(__FILE__, \"a.cpp\") == 0);\n\
          static_assert(__builtin_strcmp(HF, \"a.cpp\") == 0);\n\
          #line 7 \"rel/x.cpp\"\n\
          static_assert(__builtin_strcmp(__FILE__, \"rel/x.cpp\") == 0);\n\
          int also = bad2;\n",
    );
    let cl = argv(&["-fsyntax-only", "-I", "inc", "a.cpp"]);
    let (mut o, buf) = captured();
    o.working_directory = Some(s.0.clone());
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!(r.errors, 2, "only the two undeclared names: {}", buf.contents());
    let at = r.first_error.unwrap().at.unwrap();
    assert_eq!((at.file.as_str(), at.line), ("inc/h.h", 2));
    let text = buf.contents();
    assert!(text.contains("inc/h.h:2:11: error: use of undeclared identifier 'nope'"), "{text}");
    assert!(text.contains("rel/x.cpp:8:12: error: use of undeclared identifier 'bad2'"), "{text}");
    assert!(!text.contains(s.0.to_str().unwrap()), "no absolute path: {text}");
}

/// WP-2121: a relative `-include`, `#embed` / `__has_embed` and
/// `--embed-dir=` ([cpp.embed]), and a module file named by a relative
/// `-fmodule-file=` ([module.import]) under the working directory.
#[test]
fn include_embed_and_module_file_in_the_working_directory() {
    let s = Scratch::new("cwd-more");
    std::fs::create_dir_all(s.0.join("res")).unwrap();
    s.write("pre.h", b"#define PRE 3\n");
    s.write("data.bin", b"AB");
    s.write("res/r.bin", b"xyz");
    s.write("m.cppm", b"export module m;\nexport constexpr int twice(int x) { return 2 * x; }\n");
    s.write(
        "a.cpp",
        b"import m;\n\
          constexpr unsigned char d[] = {\n#embed \"data.bin\"\n};\n\
          static_assert(sizeof d == 2 && d[0] == 'A');\n\
          #if __has_embed(<r.bin>) != __STDC_EMBED_FOUND__\n#error r.bin\n#endif\n\
          static_assert(twice(PRE) == 6);\n",
    );
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(&kilnpp)
        .args(["-std=c++26", "--precompile", "m.cppm", "-o", "m.pcm"])
        .current_dir(&s.0)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let cl = argv(&[
        "-fsyntax-only",
        "-std=c++26",
        "-Wno-c23-extensions",
        "-include",
        "pre.h",
        "--embed-dir=res",
        "-fmodule-file=m=m.pcm",
        "a.cpp",
    ]);
    let (mut o, buf) = captured();
    o.working_directory = Some(s.0.clone());
    let r = run_front_end("kiln++", &cl, o, |fe| fe.consulted.to_vec()).unwrap();
    assert_eq!(r.errors, 0, "{}", buf.contents());
    let consulted = r.value.unwrap();
    let kinds: Vec<(ConsultedKind, &str)> =
        consulted.iter().map(|c| (c.kind, c.path.as_str())).collect();
    // The names as found: the includer's directory (`.`) and `--embed-dir=`.
    assert_eq!(kinds, [(ConsultedKind::Embed, "./data.bin"), (ConsultedKind::Probe, "res/r.bin")]);
    assert_eq!(consulted[0].content, Some(Content::of(b"AB")));
}

/// WP-2121: the environment and the working directory are options of
/// the same run: `SOURCE_DATE_EPOCH` from the fixed set, the files from
/// the directory ([cpp.predefined] `__DATE__`).
#[test]
fn environment_and_working_directory_together() {
    let s = Scratch::new("cwd-env");
    std::fs::create_dir_all(s.0.join("inc")).unwrap();
    s.write("inc/d.h", b"constexpr char d[] = __DATE__;\n");
    s.write("a.cpp", b"#include <d.h>\nstatic_assert(d[0] == 'J' && d[10] == '0');\n");
    let cl = argv(&["-fsyntax-only", "-Iinc", "a.cpp"]);
    let mut o = in_dir(&s.0);
    o.environment = Environment::fixed([("SOURCE_DATE_EPOCH", "0")]);
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!(r.errors, 0, "Jan  1 1970: {:?}", r.first_error);
    // Without the directory, `a.cpp` is the process's: not there.
    let mut o = quiet();
    o.environment = Environment::fixed([("SOURCE_DATE_EPOCH", "0")]);
    let r = run_front_end("kiln++", &cl, o, |_| ()).unwrap();
    assert_eq!(r.value, None);
    assert_eq!(r.first_error.unwrap().id, Some(DiagId::drv_no_such_file));
}

/// WP-2121: the command line's `-working-directory` wins over the
/// option, a relative one relative to it (clang's rule: the command line
/// names the compile's directory); `@file`s are read from the option's.
#[test]
fn command_line_working_directory_wins() {
    let s = Scratch::new("cwd-cl");
    std::fs::create_dir_all(s.0.join("sub/inc")).unwrap();
    s.write("sub/inc/h.h", b"int in_sub;\n");
    s.write("sub/a.cpp", b"#include \"h.h\"\n");
    s.write("flags.rsp", b"-I inc a.cpp\n");
    for wd in ["-working-directory=sub", "-working-directory"] {
        let mut cl = argv(&["-fsyntax-only", wd]);
        if wd == "-working-directory" {
            cl.push(s.path("sub"));
        }
        cl.push("@flags.rsp".to_owned());
        let r = run_front_end("kiln++", &cl, in_dir(&s.0), |fe| has_decl(fe.ast, "in_sub"));
        let r = r.unwrap();
        assert_eq!(r.errors, 0, "{wd}: {:?}", r.first_error);
        assert_eq!(r.value, Some(true));
    }
}

/// WP-2411: with `response_files` off an `@file` word is an ordinary
/// word: `@defs.rsp` is a second input (so no single `-fsyntax-only`
/// job), never `-DV=5`; an input named `@b.cpp` is parsed. On (the
/// default), `@defs.rsp` is read as a response file, as the executable
/// reads it.
#[test]
fn response_files_can_be_turned_off() {
    let s = Scratch::new("no-rsp");
    s.write("defs.rsp", b"-DV=5\n");
    s.write("a.cpp", b"int v = V;\n");
    s.write("@b.cpp", b"int in_b;\n");
    let words = argv(&["-fsyntax-only", "@defs.rsp", "a.cpp"]);
    let on = run_front_end("kiln++", &words, in_dir(&s.0), |fe| has_decl(fe.ast, "v")).unwrap();
    assert_eq!(on.errors, 0, "{:?}", on.first_error);
    assert_eq!(on.value, Some(true));
    let off = || {
        let mut o = in_dir(&s.0);
        o.response_files = false;
        o
    };
    let r = run_front_end("kiln++", &words, off(), |_| ());
    assert!(matches!(r, Err(FrontEndError::NotOneInput)), "{r:?}");
    let words = argv(&["-fsyntax-only", "@b.cpp"]);
    let r = run_front_end("kiln++", &words, off(), |fe| has_decl(fe.ast, "in_b")).unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    assert_eq!(r.value, Some(true));
}

/// WP-2826: a response file that cannot be read, or that names itself,
/// is `FrontEndError::ResponseFile`, with clang's text; the names are
/// joined onto the working directory.
#[test]
fn response_file_errors() {
    let s = Scratch::new("rsp-err");
    std::fs::create_dir_all(s.0.join("dir")).unwrap();
    s.write("self.rsp", b"-fsyntax-only @self.rsp\n");
    for (arg, path) in [("@dir", s.path("dir")), ("@", s.0.display().to_string())] {
        let r = run_front_end("kiln++", &argv(&[arg]), in_dir(&s.0), |_| ());
        let Err(FrontEndError::ResponseFile(e)) = r else { panic!("{r:?}") };
        assert_eq!(e.to_string(), format!("cannot not open file '{path}': Is a directory"));
    }
    let r = run_front_end("kiln++", &argv(&["@self.rsp"]), in_dir(&s.0), |_| ());
    let Err(e @ FrontEndError::ResponseFile(_)) = r else { panic!("{r:?}") };
    assert_eq!(e.to_string(), format!("recursive expansion of: '{}'", s.path("self.rsp")));
}

/// WP-2121: the executable's `-working-directory`: inputs, `-I`, `-o`
/// and `-MF` resolve against it, the dependency file and the line
/// markers keep the names as written, and nothing appears in the
/// process's directory.
#[test]
fn executable_working_directory() {
    let s = Scratch::new("cwd-exe");
    let elsewhere = Scratch::new("cwd-exe-elsewhere");
    std::fs::create_dir_all(s.0.join("inc")).unwrap();
    std::fs::create_dir_all(s.0.join("out")).unwrap();
    s.write("inc/h.h", b"int h;\n");
    s.write("a.cpp", b"#include \"h.h\"\nconst char *f = __FILE__;\n");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let wd = format!("-working-directory={}", s.0.display());
    let run = |args: &[&str]| {
        let o = Command::new(&kilnpp).arg(&wd).args(args).current_dir(&elsewhere.0).output();
        let o = o.unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let e = run(&["-E", "-P", "-I", "inc", "a.cpp"]);
    assert!(e.contains("const char *f = \"a.cpp\";"), "{e}");
    let e = run(&["-E", "-I", "inc", "a.cpp"]);
    assert!(e.contains("# 1 \"inc/h.h\" 1"), "{e}");
    run(&["-fsyntax-only", "-I", "inc", "-MD", "-MF", "out/a.d", "-MT", "a.o", "a.cpp"]);
    let d = std::fs::read_to_string(s.0.join("out/a.d")).unwrap();
    assert_eq!(d, "a.o: a.cpp inc/h.h\n");
    run(&["-E", "-I", "inc", "a.cpp", "-o", "out/a.ii"]);
    assert!(s.0.join("out/a.ii").is_file());
    let left: Vec<_> = std::fs::read_dir(&elsewhere.0).unwrap().collect();
    assert!(left.is_empty(), "nothing in the process's directory: {left:?}");
}

/// WP-2173: the two corpus files whose enumeration's underlying type was
/// an alias of an invalid type ([dcl.typedef]/2, [dcl.enum]/2) panicked
/// in the constant evaluator. Through the entry they come back with the
/// diagnostics the `kiln` executable prints for the same command line:
/// the corpus run's arguments (`-verify` aside, which the entry refuses),
/// and with `-U__SIZE_TYPE__`, the predefined macro whose absence (a
/// parse without the target's predefines) made the alias invalid.
#[test]
fn invalid_alias_enum_base_matches_the_executable() {
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance")
        .canonicalize()
        .unwrap();
    let path = |rel: &str| corpus.join(rel).to_str().unwrap().to_owned();
    let aware = path("expr.const/type-aware-direct-call.cpp");
    let alias = path("dcl.enum/invalid-alias-base-constexpr-ice.cpp");
    let aware_args = ["-ferror-limit=0", "-Wno-ext-cxx-type-aware-allocators", "-fclang-compat=22"];
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let kilnpp = kilnpp.as_path();
    let cases: [(Vec<&str>, &str, u32); 3] = [
        (aware_args.to_vec(), &aware, 3),
        ([&aware_args[..], &["-U__SIZE_TYPE__"]].concat(), &aware, 12),
        (Vec::new(), &alias, 3),
    ];
    for (extra, file, errors) in cases {
        let mut cl = argv(&["-std=c++26", "-fsyntax-only", "-fno-crash-diagnostics"]);
        cl.extend(extra.iter().map(|&s| s.to_owned()));
        cl.push(file.to_owned());
        for own_thread in [true, false] {
            let (mut opts, buf) = captured();
            opts.own_thread = own_thread;
            let r = run_front_end("kiln++", &cl, opts, |fe| fe.main_file.is_some());
            let r = r.unwrap_or_else(|e| panic!("{cl:?}: {e}"));
            assert_eq!(r.value, Some(true), "{cl:?}");
            assert_eq!((r.errors, r.fatal), (errors, false), "{cl:?}: {}", buf.contents());
            let out = Command::new(kilnpp).args(&cl).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{cl:?}");
            assert_eq!(String::from_utf8_lossy(&out.stderr), buf.contents(), "{cl:?}");
        }
    }
}

/// The explicitly defaulted constructor or destructor of class `class`
/// (`dtor`: the destructor).
fn defaulted_member(ast: &Ast, class: &str, dtor: bool) -> DeclId {
    use kiln_ast::decl::{DeclKind, Defaulted};
    let kind = if dtor { DeclKind::CXXDestructor } else { DeclKind::CXXConstructor };
    let mut found = ast.decls.ids().filter(|&d| {
        let n = ast.decls.get(d);
        n.kind() == kind
            && n.ctx().is_some_and(|c| ident(ast, c) == class)
            && ast.decls.function(d).is_some_and(|f| f.spec.defaulted() == Defaulted::Explicit)
    });
    let d = found.next().unwrap_or_else(|| panic!("no defaulted member of {class}"));
    assert!(found.next().is_none(), "one defaulted member of {class}");
    d
}

/// The source of `exception_spec_computed_vs_written`: `W`'s default
/// constructor is written `noexcept(false)`, `C`'s copy constructor is
/// computed to be `noexcept(false)` (the `static_assert` resolves it),
/// `D`'s destructor's specification is computed and left unresolved.
const EXC_SPEC_SRC: &str = "struct M { M(); M(const M &) noexcept(false); };\n\
     struct W { M m; W() noexcept(false) = default; };\n\
     struct C { M m; C(); C(const C &) = default; };\n\
     struct D { ~D() = default; };\n\
     static_assert(!noexcept(C(*static_cast<const C *>(nullptr))));\n";

/// Checks `exception_spec_computed` on `EXC_SPEC_SRC`'s classes.
fn check_exc_spec_computed(ast: &Ast) {
    let w = defaulted_member(ast, "W", false);
    let c = defaulted_member(ast, "C", false);
    let d = defaulted_member(ast, "D", true);
    let nothrow = |f: DeclId| {
        let ty = ast.decls.get(f).ty().unwrap();
        let p = ast.types.proto(ty).unwrap();
        ast.types.exc_spec(p)
    };
    // Written `noexcept(false)` and computed `noexcept(false)`: the same
    // specification, told apart only by the query.
    assert_eq!(nothrow(w), nothrow(c));
    assert!(!ast.exception_spec_computed(w), "written");
    assert!(ast.exception_spec_computed(c), "computed and resolved");
    assert!(ast.exception_spec_computed(d), "computed");
}

/// Test (WP-2505, spec/ast.md §4.2): a tooling client tells an explicitly
/// defaulted function's written exception specification from a computed
/// one, in the unit itself and through a module image of it (the unit's
/// source blanked, so the importer cannot replay it). PCH snapshots
/// carry `FnSpec` whole (`kiln_snap::Snap`), so the bit needs no code there.
#[test]
fn exception_spec_computed_vs_written() {
    let s = Scratch::new("excspec");
    let main = s.write("main.cpp", EXC_SPEC_SRC.as_bytes());
    let r =
        run_front_end("kiln++", &argv(&["-fsyntax-only", "-std=c++26", &main]), quiet(), |fe| {
            check_exc_spec_computed(fe.ast);
        })
        .unwrap();
    assert_eq!((r.value, r.errors), (Some(()), 0), "{:?}", r.first_error);

    let unit = format!("export module m;\nexport {{\n{EXC_SPEC_SRC}}}\n");
    let cppm = s.write("m.cppm", unit.as_bytes());
    let pcm = s.path("m.pcm");
    let out =
        Command::new(std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .args([
                "-v",
                "-std=c++26",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                &cppm,
                "-o",
                &pcm,
            ])
            .output()
            .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("with a declaration image of "), "{stderr}");
    // The unit's source blanked (same length): only an importer that
    // builds the unit from its image still compiles.
    let mut c = kiln_pp::bmi::read(&std::fs::read(&pcm).unwrap()).unwrap();
    let text = &mut c.files[0].text;
    *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
    let blank = s.write("blank.pcm", &kiln_pp::bmi::write(&c));
    let user = s.write("user.cpp", b"import m;\nC *p;\n");
    let cl = argv(&[
        "-fsyntax-only",
        "-std=c++26",
        "-fkiln-bmi-image",
        &format!("-fmodule-file=m={blank}"),
        &user,
    ]);
    let r = run_front_end("kiln++", &cl, quiet(), |fe| check_exc_spec_computed(fe.ast)).unwrap();
    assert_eq!((r.value, r.errors), (Some(()), 0), "{:?}", r.first_error);
}

/// `FrontEndOptions::token_table` (spec/parse.md §2.6, WP-2825): the
/// tokens of the main file and of an included one, the split `>>` of the
/// header as two `>`s, nothing in a skipped group; off, no table.
#[test]
fn token_table_of_two_files() {
    let s = Scratch::new("token-table");
    let h_src = "template <class T> struct A {};\nA<A<int>> in_header;\n";
    let main_src = "#include \"h.h\"\nint m = 1;\n#if 0\nint skipped;\n#endif\n";
    s.write("h.h", h_src.as_bytes());
    let main = s.write("main.cpp", main_src.as_bytes());
    let cl = argv(&["-std=c++26", "-fsyntax-only", &main]);
    let off = run_front_end("kiln++", &cl, quiet(), |fe| {
        assert!(!fe.parse_options.token_table);
        (fe.token_table.is_none(), fe.tokens)
    })
    .unwrap();
    assert_eq!((off.errors, off.value), (0, Some((true, 23))), "{:?}", off.first_error);
    let mut on = quiet();
    on.token_table = true;
    let r = run_front_end("kiln++", &cl, on, |fe| {
        assert!(fe.parse_options.token_table);
        let t = fe.token_table.expect("the table");
        assert_eq!(t.delivered(), fe.tokens);
        assert_eq!(t.len() as u64, fe.tokens + 1, "the header's `>>` is two rows");
        let file = |name: &str| {
            fe.sm.file_ids().find(|&f| fe.sm.file_name(f).ends_with(name)).expect(name)
        };
        let (h, m) = (file("/h.h"), file("/main.cpp"));
        let at = |src: &str, n: &str| u32::try_from(src.find(n).unwrap()).unwrap();
        let gg = at(h_src, ">> in_header");
        for o in [0, at(h_src, "A<A"), at(h_src, "<A<"), gg, gg + 1, at(h_src, "in_header")] {
            assert!(t.starts_token(h, o), "h.h:{o}");
        }
        assert!(!t.starts_token(h, at(h_src, "in_header") + 1));
        assert!(!t.starts_token(m, gg), "the query is per file");
        for o in [at(main_src, "int m"), at(main_src, "m ="), at(main_src, "1;")] {
            assert!(t.starts_token(m, o), "main.cpp:{o}");
        }
        for o in [0, 1, at(main_src, "\"h.h\""), at(main_src, "int skipped")] {
            assert!(!t.starts_token(m, o), "main.cpp:{o}: a directive or a skipped group");
        }
        (t.file_tokens(h).count(), t.file_tokens(m).count())
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    // `template < class T > struct A { } ;` (10) and `A < A < int > > in_header ;`
    // (9, the `>>` split) in h.h; `int m = 1 ;` (5) in main.cpp.
    assert_eq!(r.value, Some((19, 5)));
}

/// `#embed` data (spec/parse.md §2.6): the bytes are delivered to the
/// parser as numbers and commas spelled in a scratch buffer behind an
/// `#embed` expansion entry, so they are rows, from a macro expansion,
/// and no file token of the file holding the directive.
#[test]
fn token_table_embed_data_are_macro_rows() {
    let s = Scratch::new("token-table-embed");
    s.write("d.bin", b"\x01\x02\x03");
    let main_src = "const unsigned char e[] = {\n#embed \"d.bin\"\n};\n";
    let main = s.write("main.cpp", main_src.as_bytes());
    let cl = argv(&["-std=c++26", "-fsyntax-only", &main]);
    let mut on = quiet();
    on.token_table = true;
    let r = run_front_end("kiln++", &cl, on, |fe| {
        let t = fe.token_table.expect("the table");
        assert_eq!(t.len() as u64, fe.tokens);
        let m = fe.main_file.unwrap();
        let embed: Vec<_> = t.rows().iter().filter(|r| r.from_macro()).collect();
        let lens: Vec<u32> = embed.iter().map(|r| r.len()).collect();
        assert_eq!(lens, [1, 1, 1, 1, 1], "`1 , 2 , 3`");
        assert!(embed.iter().all(|r| !r.from_macro_arg()));
        let at = |n: &str| u32::try_from(main_src.find(n).unwrap()).unwrap();
        assert!(!t.starts_token(m, at("#embed")));
        assert!(!t.starts_token(m, at("\"d.bin\"")));
        assert!(t.starts_token(m, at("};")));
        t.file_tokens(m).count()
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    // `const unsigned char e [ ] = {` (8) and `} ;` (2).
    assert_eq!(r.value, Some(10));
}

/// The token table's cost on one large unit (spec/parse.md §2.6 "Cost"):
/// six libstdc++ headers at `-std=c++26`. A measurement, not a check:
/// `cargo test -p kiln_driver --test front_end token_table_cost --
/// --ignored --nocapture` prints the tokens, the rows, the file tokens
/// and the bytes.
#[test]
#[ignore = "a measurement; needs the system's libstdc++"]
fn token_table_cost() {
    let s = Scratch::new("token-table-cost");
    let main = s.write(
        "main.cpp",
        b"#include <algorithm>\n#include <vector>\n#include <string>\n#include <map>\n\
          #include <memory>\n#include <iostream>\nint main() {}\n",
    );
    let cl = argv(&["-std=c++26", "-fsyntax-only", &main]);
    let mut on = quiet();
    on.token_table = true;
    let r = run_front_end("kiln++", &cl, on, |fe| {
        let t = fe.token_table.expect("the table");
        let files: usize = fe.sm.file_ids().map(|f| t.file_tokens(f).count()).sum();
        (fe.tokens, t.len(), files, t.heap_bytes())
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let (tokens, rows, files, bytes) = r.value.unwrap();
    eprintln!("tokens {tokens} rows {rows} file-tokens {files} bytes {bytes}");
}

/// Pattern constructors of every kind (spec/ast.md §8.6, WP-3026); a
/// designated braced list is refused by the image writer (the source
/// fallback), so it is not here. Compiles with clang 19 and 22.
const PATTERN_INITS_SRC: &str = "\
struct B { B(int); };
template <class T> struct Base { Base(T); };
template <class T> struct Field { T x; Field(T a) : x(a) {} };
template <class T> struct Anon { union { int i; T t; }; Anon() : i(0) {} };
template <class T> struct NonDep : B { NonDep() : B(1) {} };
template <class T> struct Dep : Base<T> { Dep(T t) : Base<T>(t) {} };
template <class T> struct DelegA { DelegA(int); DelegA() : DelegA(0) {} };
template <class T> struct DelegB { DelegB(int); DelegB() : DelegB<T>(0) {} };
template <class... Bs> struct Pack : Bs... { Pack(int a) : Bs(a)... {} };
template <class T> struct Braced { T x; int a[2]; Braced() : x{1}, a{1, {2}} {} };
template <class T> struct MemTmpl { T x; template <class U> MemTmpl(U u) : x(u) {} };
template <class T> struct Outer { struct Inner { T v; Inner() : v() {} }; };
struct NonTmpl { int v; template <class U> NonTmpl(U u) : v(u) {} };
template <class T> struct Empty { T m; Empty() {} template <class U> Empty(U) {} };
";

/// The shape of a braced list: its clauses' kinds, nested lists in braces.
fn list(ast: &Ast, e: kiln_ast::ExprId) -> String {
    let items: Vec<String> = ast
        .lists
        .iter::<kiln_ast::ExprId>(ast.exprs.init_list_inits(e))
        .map(|x| match ast.exprs.get(x).kind() {
            kiln_ast::expr::ExprKind::InitListExpr => list(ast, x),
            k => format!("{k:?}"),
        })
        .collect();
    format!("{{{}}}", items.join(" "))
}

/// Every pattern constructor's record, one string each, sorted: its
/// class, the `:`, and per mem-initializer the id, range, pack flag and
/// the initializer's expression kinds (lists nested), by line and column.
fn pattern_inits_of(ast: &Ast, sm: &kiln_source::SourceManager) -> Vec<String> {
    use std::fmt::Write as _;

    use kiln_ast::templates::{PatternMemInitArgs, PatternMemInitId};
    let names = kiln_ast::diag_names::DiagNames::new(ast, Some(sm), 19);
    let lc = |l: kiln_source::Loc| {
        sm.line_col(sm.spelling_loc(l))
            .map_or_else(|| "?".to_owned(), |x| format!("{}:{}", x.line, x.col))
    };
    let ident =
        |d: DeclId| ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s));
    let mut out: Vec<String> = ast
        .decls
        .ids()
        .filter_map(|d| {
            let p = ast.pattern_mem_inits(d)?;
            let class = ast.decls.get(d).ctx().map_or("", ident);
            let colon = p.colon.map_or_else(|| "no-colon".to_owned(), lc);
            let mut s = format!("{class} {colon}{}", if p.failed { " failed" } else { "" });
            for m in &p.inits {
                let id = match m.id {
                    PatternMemInitId::Member(f) => {
                        format!("{:?} {}", ast.decls.get(f).kind(), ident(f))
                    }
                    PatternMemInitId::Type { ty, ident } => format!(
                        "'{}'{}",
                        kiln_ast::types::print_type(
                            &ast.types,
                            &names,
                            ty,
                            kiln_ast::types::PrintOptions::SUGARED
                        ),
                        ident.map_or(String::new(), |s| format!(" as {}", ast.symbols().as_str(s)))
                    ),
                    PatternMemInitId::Ident(s) => format!("ident {}", ast.symbols().as_str(s)),
                };
                let init = match &m.init {
                    PatternMemInitArgs::Paren { args, lparen, rparen } => {
                        let k: Vec<String> = args
                            .iter()
                            .map(|&a| format!("{:?}", ast.exprs.get(a).kind()))
                            .collect();
                        format!("({})@{}..{}", k.join(" "), lc(*lparen), lc(*rparen))
                    }
                    PatternMemInitArgs::List(e) => list(ast, *e),
                };
                let pack = if m.pack_expansion { " ..." } else { "" };
                let _ = write!(s, "; {id} [{}..{}]{pack} {init}", lc(m.loc), lc(m.end));
            }
            Some(s)
        })
        .collect();
    out.sort();
    out
}

/// The mem-initializer records of pattern constructors through a module
/// image with the unit's source blanked (the importer builds them from
/// the image alone) equal the records of the unit itself.
#[test]
fn pattern_mem_inits_through_a_module_image() {
    let s = Scratch::new("pattern-inits");
    let unit = format!("export module m;\nexport {{\n{PATTERN_INITS_SRC}}}\n");
    let cppm = s.write("m.cppm", unit.as_bytes());
    let cl = argv(&["-fsyntax-only", "-std=c++26", "-x", "c++-module", &cppm]);
    let r = run_front_end("kiln++", &cl, quiet(), |fe| pattern_inits_of(fe.ast, fe.sm)).unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let direct = r.value.unwrap();
    // Two of them empty (`Empty() {}` and its constructor template,
    // WP-3200).
    assert_eq!(direct.len(), 13, "{direct:#?}");
    assert_eq!(direct.iter().filter(|r| r.ends_with(" no-colon")).count(), 2, "{direct:#?}");
    let pcm = s.path("m.pcm");
    let out =
        Command::new(std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .args([
                "-v",
                "-std=c++26",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                &cppm,
                "-o",
                &pcm,
            ])
            .output()
            .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("with a declaration image of "), "{stderr}");
    let mut c = kiln_pp::bmi::read(&std::fs::read(&pcm).unwrap()).unwrap();
    let text = &mut c.files[0].text;
    *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
    let blank = s.write("blank.pcm", &kiln_pp::bmi::write(&c));
    let user = s.write("user.cpp", b"import m;\n");
    let cl = argv(&[
        "-fsyntax-only",
        "-std=c++26",
        "-fkiln-bmi-image",
        &format!("-fmodule-file=m={blank}"),
        &user,
    ]);
    let r = run_front_end("kiln++", &cl, quiet(), |fe| pattern_inits_of(fe.ast, fe.sm)).unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    assert_eq!(r.value.unwrap(), direct);
}

/// WP-3694: `FrontEndOptions::decl_extents` enables the declaration-extent
/// table without `-fkiln-decl-extents` on argv, prints nothing, and matches
/// `-fkiln-dump-decl-extents`; with neither set, the table stays off and empty.
#[test]
fn decl_extents_option_matches_the_flag() {
    let s = Scratch::new("decl-extents");
    let main = s.write("main.cpp", b"struct S { int x; };\nint f(S s) { return s.x; }\n");
    let cl = argv(&["-std=c++26", "-fsyntax-only", &main]);
    // Neither option nor flag: off and empty.
    let off = run_front_end("kiln++", &cl, quiet(), |fe| {
        assert!(!fe.parse_options.decl_extents);
        (fe.ast.decl_extents.is_on(), fe.ast.decl_extents.len())
    })
    .unwrap();
    assert_eq!((off.errors, off.value), (0, Some((false, 0))));
    // Option set, flag absent from argv: on, populated, prints nothing.
    let (mut on, buf) = captured();
    on.decl_extents = true;
    let r = run_front_end("kiln++", &cl, on, |fe| {
        assert!(fe.parse_options.decl_extents);
        assert!(fe.ast.decl_extents.is_on() && !fe.ast.decl_extents.is_empty());
        fe.ast.decl_extents.dump(fe.ast, fe.sm, fe.main_file)
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    assert_eq!(buf.contents(), "", "the switch prints nothing");
    let table = r.value.unwrap();
    // Flag on argv alone also enables it with the same dump.
    let mut flag_cl = cl.clone();
    flag_cl.insert(2, "-fkiln-decl-extents".to_owned());
    let via_flag = run_front_end("kiln++", &flag_cl, quiet(), |fe| {
        assert!(fe.parse_options.decl_extents && fe.ast.decl_extents.is_on());
        fe.ast.decl_extents.dump(fe.ast, fe.sm, fe.main_file)
    })
    .unwrap();
    assert_eq!(via_flag.errors, 0, "{:?}", via_flag.first_error);
    assert_eq!(table, via_flag.value.unwrap());
    // Matches `kiln++ -fkiln-dump-decl-extents`.
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mut dump_cl = cl.clone();
    dump_cl.insert(2, "-fkiln-dump-decl-extents".to_owned());
    let out = Command::new(&kilnpp).args(&dump_cl).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(table, String::from_utf8(out.stdout).unwrap());
}

/// WP-3703: `FrontEndOptions::clause_extents` enables the clause-extent table
/// without `-fkiln-clause-extents` on argv, stays off and empty by default, and
/// carries clause extents across a C++20 module image (`IMAGE_VERSION` 107).
#[test]
fn clause_extents_option_and_module_image() {
    let s = Scratch::new("clause-extents");
    let main = s.write(
        "main.cpp",
        b"struct A { int x; A(int v) : x(v) {} };\n\
          struct [[maybe_unused]] B : public A { B(int v) : A(v) {} };\n\
          template<class T> struct Box { T v; };\n\
          Box<Box<int>> bb;\n\
          int f(int x) { auto lam = [x, y = 1]() { return x + y; }; return lam(); }\n",
    );
    let cl = argv(&["-std=c++23", "-fsyntax-only", &main]);
    // Off by default: zero entries recorded.
    let off = run_front_end("kiln++", &cl, quiet(), |fe| {
        assert!(!fe.parse_options.clause_extents);
        assert!(!fe.ast.clause_extents.is_on());
        (
            fe.ast.clause_extents.mem_init_entries().len(),
            fe.ast.clause_extents.base_entries().len(),
            fe.ast.clause_extents.template_arg_lists().len(),
            fe.ast.clause_extents.lambda_entries().len(),
            fe.ast.clause_extents.attr_specifiers().len(),
        )
    })
    .unwrap();
    assert_eq!((off.errors, off.value), (0, Some((0, 0, 0, 0, 0))));
    // Option on: all five clause kinds recorded and queryable via ClauseExtents.
    let mut on = quiet();
    on.clause_extents = true;
    let slice = |sm: &kiln_source::SourceManager, (f, lo, hi): (kiln_source::FileId, u32, u32)| {
        sm.text(f)[lo as usize..hi as usize].to_owned()
    };
    let r = run_front_end("kiln++", &cl, on, |fe| {
        assert!(fe.parse_options.clause_extents && fe.ast.clause_extents.is_on());
        let ce = kiln_parse::clause_extent::ClauseExtents::new(
            fe.ast,
            fe.sm,
            fe.interner,
            kiln_lex::LexOptions::new(fe.parse_options.std),
        );
        assert!(fe.ast.clause_extents.mem_init_entries().len() >= 2);
        assert_eq!(fe.ast.clause_extents.base_entries().len(), 1);
        assert_eq!(fe.ast.clause_extents.template_arg_lists().len(), 2);
        assert_eq!(fe.ast.clause_extents.lambda_entries().len(), 1);
        assert!(!fe.ast.clause_extents.attr_specifiers().is_empty());
        // Verify split `>>` in `Box<Box<int>>` through the client view.
        let mut rangles = Vec::new();
        for id in ce.template_arg_list_ids() {
            if let Some(rng) = ce.template_arg_rangle_range(id) {
                rangles.push(slice(fe.sm, rng));
            }
        }
        rangles
    })
    .unwrap();
    assert_eq!((r.errors, r.value), (0, Some(vec![">".to_owned(), ">".to_owned()])));
}

/// WP-3703: clause extents survive a C++20 module image round-trip (`IMAGE_VERSION` 107).
#[test]
fn clause_extents_module_image() {
    let s = Scratch::new("clause-extents-mod");
    let slice = |sm: &kiln_source::SourceManager, (f, lo, hi): (kiln_source::FileId, u32, u32)| {
        sm.text(f)[lo as usize..hi as usize].to_owned()
    };
    let mod_src = s.write(
        "m.cppm",
        b"export module m;\n\
          export struct Base { int x; Base(int v) : x(v) {} };\n\
          export struct [[maybe_unused]] Derived : public Base {\n\
              int y;\n\
              Derived(int v) : Base(v), y(v) {}\n\
          };\n\
          export template<class T> struct Wrap { T v; };\n\
          export template<> struct Wrap<int> { int v; };\n\
          export inline int run(int x) { auto g = [x, y = 2]() { return x + y; }; return g(); }\n",
    );
    let pcm = s.path("m.pcm");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let build = Command::new(&kilnpp)
        .args([
            "-std=c++23",
            "-fkiln-clause-extents",
            "--precompile",
            "-x",
            "c++-module",
            &mod_src,
            "-o",
            &pcm,
        ])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "module build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    let use_src =
        s.write("use.cpp", b"import m;\nint z = Derived(3).y + Wrap<int>{1}.v + run(4);\n");
    let use_cl = argv(&[
        "-std=c++23",
        "-fsyntax-only",
        "-fkiln-clause-extents",
        &format!("-fmodule-file=m={pcm}"),
        &use_src,
    ]);
    let imp = run_front_end("kiln++", &use_cl, quiet(), |fe| {
        let ce = kiln_parse::clause_extent::ClauseExtents::new(
            fe.ast,
            fe.sm,
            fe.interner,
            kiln_lex::LexOptions::new(fe.parse_options.std),
        );
        let derived = (1..=fe.ast.decls.len())
            .map(|i| DeclId::new(i as u32))
            .find(|&d| {
                fe.ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::CXXRecord
                    && fe.ast.definition(d) == Some(d)
                    && fe
                        .ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|sym| fe.ast.symbols().as_str(sym) == "Derived")
            })
            .expect("imported Derived record");
        let base_txt = ce.base_range(derived, 0).map(|rng| slice(fe.sm, rng));
        let attr_txts: Vec<String> = ce
            .attr_specifiers_of_decl(derived)
            .into_iter()
            .filter_map(|sp| ce.attr_specifier_range(sp).map(|rng| slice(fe.sm, rng)))
            .collect();
        let ctor = fe
            .ast
            .decls
            .members(derived)
            .find(|&m| fe.ast.decls.get(m).kind() == kiln_ast::decl::DeclKind::CXXConstructor)
            .expect("imported Derived ctor");
        let init0 = ce.mem_init_range(ctor, 0).map(|rng| slice(fe.sm, rng));
        let init1 = ce.mem_init_range(ctor, 1).map(|rng| slice(fe.sm, rng));
        (base_txt, attr_txts, init0, init1, fe.ast.clause_extents.lambda_entries().len())
    })
    .unwrap();
    assert_eq!(imp.errors, 0, "{:?}", imp.first_error);
    let (base_txt, attr_txts, init0, init1, lam_count) = imp.value.unwrap();
    assert_eq!(base_txt.as_deref(), Some("public Base"));
    assert_eq!(attr_txts, vec!["[[maybe_unused]]".to_owned()]);
    assert_eq!(init0.as_deref(), Some("Base(v)"));
    assert_eq!(init1.as_deref(), Some("y(v)"));
    assert!(lam_count >= 1, "imported lambda capture list should be carried");
}

/// WP-3693: a nonexistent or non-directory `FrontEndOptions::working_directory`
/// returns `FrontEndError::WorkingDirectory` instead of silently falling back
/// to the process's current directory; an unset `working_directory` still uses
/// the process cwd.
#[test]
fn nonexistent_working_directory_is_an_error() {
    let s = Scratch::new("cwd-missing");
    let main = s.write("main.cpp", b"int ok = 1;\n");
    let missing = s.0.join("does-not-exist");
    assert!(missing.is_absolute() && !missing.exists());
    let cl = argv(&["-fsyntax-only", &main]);
    match run_front_end("kiln++", &cl, in_dir(&missing), |_| ()) {
        Err(FrontEndError::WorkingDirectory { path, source }) => {
            assert_eq!(path, missing);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
            let msg = FrontEndError::WorkingDirectory { path, source }.to_string();
            assert!(msg.contains("does-not-exist"), "{msg}");
        }
        other => panic!("expected WorkingDirectory(NotFound), got {other:?}"),
    }
    // An existing regular file is also rejected.
    let file_path = PathBuf::from(&main);
    match run_front_end("kiln++", &cl, in_dir(&file_path), |_| ()) {
        Err(FrontEndError::WorkingDirectory { path, source }) => {
            assert_eq!(path, file_path);
            assert_eq!(source.kind(), std::io::ErrorKind::NotADirectory);
        }
        other => panic!("expected WorkingDirectory(NotADirectory), got {other:?}"),
    }
    // Unset `working_directory` still reads the process cwd and succeeds.
    let ok = run_front_end("kiln++", &cl, quiet(), |fe| has_decl(fe.ast, "ok")).unwrap();
    assert_eq!((ok.errors, ok.value), (0, Some(true)));
}

/// WP-3736: dependent `_BitInt(expr)` written width sugar and dependent
/// `__typeof_unqual__(T)` survive PCH snapshots (`-fkiln-pch-snapshot=check`
/// compares restored vs replayed AST/sema, and `-fdump-ast=all-files` checks
/// each restored alias keeps its own written width expression).
#[test]
fn dependent_bit_int_and_typeof_unqual_pch_round_trip() {
    let s = Scratch::new("dep-bitint-pch");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");

    let hdr = s.write(
        "h.h",
        b"template <int N> using A = _BitInt(N + 1);\n\
          template <int M> using B = _BitInt(M + 1);\n\
          template <class T> using U = __typeof_unqual__(T);\n\
          template <class T> struct gb { using t = _BitInt(8 + __is_same(T, int)); };\n\
          template <class T> struct ga { using t = _BitInt(8 + __is_same(U<T>, int)); };\n",
    );
    let pch = s.path("h.pch");
    let build = Command::new(&kilnpp)
        .args(["-std=c++23", "-x", "c++-header", &hdr, "-o", &pch])
        .output()
        .expect("build pch");
    assert!(build.status.success(), "pch build failed: {}", String::from_utf8_lossy(&build.stderr));

    let use_pch = s.write(
        "use_pch.cpp",
        b"static_assert(__is_same(A<7>, _BitInt(8)));\n\
          static_assert(__is_same(B<7>, _BitInt(8)));\n\
          static_assert(__is_same(gb<const int>::t, _BitInt(8)));\n\
          static_assert(__is_same(ga<const int>::t, _BitInt(9)));\n",
    );
    let check_pch = Command::new(&kilnpp)
        .args([
            "-std=c++23",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            &pch,
            "-fsyntax-only",
            &use_pch,
        ])
        .env("KILN_SNAP_TIMING", "1")
        .output()
        .expect("check pch");
    let check_err = String::from_utf8_lossy(&check_pch.stderr);
    assert!(check_pch.status.success(), "pch check failed: {check_err}");
    assert!(
        check_err.contains("snapshot-timing: restore"),
        "pch snapshot was not restored: {check_err}"
    );
    let dump_pch = Command::new(&kilnpp)
        .args([
            "-std=c++23",
            "-fkiln-pch-snapshot=load",
            "-include-pch",
            &pch,
            "-fdump-ast=all-files",
            "-fsyntax-only",
            &use_pch,
        ])
        .output()
        .expect("dump pch");
    assert!(
        dump_pch.status.success(),
        "pch dump failed: {}",
        String::from_utf8_lossy(&dump_pch.stderr)
    );
    let dump_out = String::from_utf8_lossy(&dump_pch.stdout);
    assert!(dump_out.contains("'_BitInt(N + 1)'"), "missing A written width in dump:\n{dump_out}");
    assert!(dump_out.contains("'_BitInt(M + 1)'"), "missing B written width in dump:\n{dump_out}");
}

/// WP-3736: dependent `_BitInt(expr)` written width sugar and dependent
/// `__typeof_unqual__(T)` survive C++20 module declaration images
/// (`IMAGE_VERSION` 109).
#[test]
fn dependent_bit_int_and_typeof_unqual_bmi_round_trip() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::types::{ExprOperand, PrintOptions, TypeView, print_type};
    let s = Scratch::new("dep-bitint-bmi");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");

    let mod_src = s.write(
        "m.cppm",
        b"export module m;\n\
          export template <int N> using MA = _BitInt(N + 1);\n\
          export template <int M> using MB = unsigned _BitInt(M + 2);\n\
          export template <class T> using MU = __typeof_unqual__(T);\n",
    );
    let pcm = s.path("m.pcm");
    let build_mod = Command::new(&kilnpp)
        .args([
            "-v",
            "-std=c++23",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            &mod_src,
            "-o",
            &pcm,
        ])
        .output()
        .expect("build pcm");
    let build_mod_err = String::from_utf8_lossy(&build_mod.stderr);
    assert!(build_mod.status.success(), "pcm build failed: {build_mod_err}");
    assert!(
        build_mod_err.contains("with a declaration image of "),
        "no declaration image written: {build_mod_err}"
    );

    let use_mod = s.write(
        "use_mod.cpp",
        b"import m;\n\
          static_assert(__is_same(MA<7>, _BitInt(8)));\n\
          static_assert(__is_same(MB<6>, unsigned _BitInt(8)));\n\
          static_assert(__is_same(MU<_Atomic int>, int));\n",
    );
    let mod_flag = format!("-fmodule-file=m={pcm}");
    let import_mod = Command::new(&kilnpp)
        .args(["-v", "-std=c++23", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod])
        .output()
        .expect("import pcm");
    let import_mod_err = String::from_utf8_lossy(&import_mod.stderr);
    assert!(import_mod.status.success(), "pcm import failed: {import_mod_err}");
    assert!(
        import_mod_err.contains("imported 'm' from its declaration image"),
        "did not import from declaration image: {import_mod_err}"
    );
    let mod_res = run_front_end(
        "kiln++",
        &argv(&["-std=c++23", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod]),
        quiet(),
        |fe| {
            let find = |name: &str| {
                fe.ast
                    .decls
                    .ids()
                    .find(|&d| {
                        fe.ast.decls.get(d).kind() == DeclKind::TypeAlias
                            && fe
                                .ast
                                .decls
                                .get(d)
                                .name()
                                .as_ident()
                                .is_some_and(|sym| fe.ast.symbols().as_str(sym) == name)
                    })
                    .expect("imported alias")
            };
            let ta = fe.ast.decls.typedef(find("MA")).expect("MA typedef").underlying;
            let tb = fe.ast.decls.typedef(find("MB")).expect("MB typedef").underlying;
            assert!(matches!(
                fe.ast.types.view(ta.ty()),
                TypeView::DependentBitInt { signed: true, width: ExprOperand::Expr(_) }
            ));
            assert!(matches!(
                fe.ast.types.view(tb.ty()),
                TypeView::DependentBitInt { signed: false, width: ExprOperand::Expr(_) }
            ));
            (
                print_type(&fe.ast.types, fe.ast, ta, PrintOptions::SUGARED),
                print_type(&fe.ast.types, fe.ast, tb, PrintOptions::SUGARED),
            )
        },
    )
    .unwrap();
    assert_eq!(mod_res.errors, 0, "{:?}", mod_res.first_error);
    assert_eq!(
        mod_res.value,
        Some(("_BitInt(N + 1)".to_owned(), "unsigned _BitInt(M + 2)".to_owned()))
    );
}

/// Collects every `(ExprKind, Option<written text>)` in `fn_decl`'s body.
fn body_extent_texts(
    fe: &FrontEnd<'_, '_>,
    fn_decl: DeclId,
) -> Vec<(kiln_ast::expr::ExprKind, Option<String>)> {
    use kiln_ast::stmt::StmtKind;
    use kiln_ast::{ExprId, StmtId};
    use kiln_lex::LexOptions;
    use kiln_parse::ExprExtents;

    let body = fe.ast.decls.function(fn_decl).and_then(|f| f.body).expect("body");
    let extents =
        ExprExtents::new(fe.ast, fe.sm, fe.interner, LexOptions::new(fe.parse_options.std));
    let mut out = Vec::new();
    let mut expr_stack: Vec<ExprId> = Vec::new();
    let mut stmt_stack: Vec<StmtId> = vec![body];
    let mut kids = Vec::new();
    while let Some(s) = stmt_stack.pop() {
        match fe.ast.stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                stmt_stack.extend(fe.ast.lists.iter::<StmtId>(fe.ast.stmts.compound_body(s)));
            }
            StmtKind::ReturnStmt => {
                if let Some(e) = fe.ast.stmts.return_value(s) {
                    expr_stack.push(e);
                }
            }
            StmtKind::ExprStmt => expr_stack.push(fe.ast.stmts.expr_stmt_expr(s)),
            other => panic!("unexpected stmt kind in test body: {other:?}"),
        }
    }
    while let Some(e) = expr_stack.pop() {
        let txt = extents
            .written_range(e)
            .map(|(f, b, end)| fe.sm.text(f)[b as usize..end as usize].to_owned());
        out.push((fe.ast.exprs.get(e).kind(), txt));
        kids.clear();
        fe.ast.exprs.children_into(e, &fe.ast.lists, &mut kids);
        expr_stack.extend_from_slice(&kids);
    }
    out
}

/// WP-3724: a dependent `T(a, b)` imported from a C++20 module declaration
/// image keeps its `(` so its instantiated aggregate `CXXParenListInitExpr`
/// has extent `"(a, b)"`.
#[test]
fn dependent_construct_paren_extent_bmi_round_trip() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let s = Scratch::new("dep-construct-bmi");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");

    let mod_src = s.write(
        "m.cppm",
        b"export module m;\n\
          export struct A { int x, y; };\n\
          export template <class T> T make(int a, int b) { return T(a, b); }\n",
    );
    let pcm = s.path("m.pcm");
    let build_mod = Command::new(&kilnpp)
        .args([
            "-v",
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            &mod_src,
            "-o",
            &pcm,
        ])
        .output()
        .expect("build pcm");
    let build_mod_err = String::from_utf8_lossy(&build_mod.stderr);
    assert!(build_mod.status.success(), "pcm build failed: {build_mod_err}");
    assert!(
        build_mod_err.contains("with a declaration image of "),
        "no declaration image written: {build_mod_err}"
    );

    let use_mod = s.write(
        "use_mod.cpp",
        b"import m;\n\
          int main() { return make<A>(1, 2).y - 2; }\n",
    );
    let mod_flag = format!("-fmodule-file=m={pcm}");
    let import_mod = Command::new(&kilnpp)
        .args(["-v", "-std=c++20", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod])
        .output()
        .expect("import pcm");
    let import_mod_err = String::from_utf8_lossy(&import_mod.stderr);
    assert!(import_mod.status.success(), "pcm import failed: {import_mod_err}");
    assert!(
        import_mod_err.contains("imported 'm' from its declaration image"),
        "did not import from declaration image: {import_mod_err}"
    );

    let res = run_front_end(
        "kiln++",
        &argv(&["-std=c++20", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod]),
        quiet(),
        |fe| {
            let tmpl = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    fe.ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                        && fe
                            .ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|sym| fe.ast.symbols().as_str(sym) == "make")
                })
                .expect("imported make template");
            let spec = fe.ast.templates.specs_of(tmpl)[0];
            body_extent_texts(fe, spec)
        },
    )
    .unwrap();
    assert_eq!(res.errors, 0, "{:?}", res.first_error);
    let nodes = res.value.expect("spec nodes");
    assert!(
        nodes
            .iter()
            .any(|(k, t)| *k == ExprKind::CXXFunctionalCastExpr && t.as_deref() == Some("T(a, b)")),
        "missing CXXFunctionalCastExpr `T(a, b)` in {nodes:?}"
    );
    assert!(
        nodes
            .iter()
            .any(|(k, t)| *k == ExprKind::CXXParenListInitExpr && t.as_deref() == Some("(a, b)")),
        "missing CXXParenListInitExpr `(a, b)` in {nodes:?}"
    );
}

/// WP-5465: an instantiated `sizeof...(ts)` (an `IntegerLiteral`) keeps its
/// pattern's written extent, `)` included, in an importer of a C++20 module
/// declaration image holding the template and a use of it, for every
/// specialization the importer has (spec/ast.md §21.2; the literal's closing
/// token is its cold `end_loc`, which the image carries).
#[test]
fn sizeof_pack_extent_bmi_round_trip() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let s = Scratch::new("sizeof-pack-bmi");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mod_src = s.write(
        "m.cppm",
        b"export module m;\n\
          export template <class... T> int cnt(T... ts) { return 1 + sizeof...(ts); }\n\
          export inline int two() { return cnt(1, 2); }\n",
    );
    let pcm = s.path("m.pcm");
    let build_mod = Command::new(&kilnpp)
        .args([
            "-v",
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            &mod_src,
            "-o",
            &pcm,
        ])
        .output()
        .expect("build pcm");
    let build_mod_err = String::from_utf8_lossy(&build_mod.stderr);
    assert!(build_mod.status.success(), "pcm build failed: {build_mod_err}");
    assert!(
        build_mod_err.contains("with a declaration image of "),
        "no declaration image written: {build_mod_err}"
    );
    let use_mod =
        s.write("use_mod.cpp", b"import m;\nint main() { return two() + cnt(1, 2) - 6; }\n");
    let mod_flag = format!("-fmodule-file=m={pcm}");
    let import_mod = Command::new(&kilnpp)
        .args(["-v", "-std=c++20", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod])
        .output()
        .expect("import pcm");
    let import_mod_err = String::from_utf8_lossy(&import_mod.stderr);
    assert!(import_mod.status.success(), "pcm import failed: {import_mod_err}");
    assert!(
        import_mod_err.contains("imported 'm' from its declaration image"),
        "did not import from declaration image: {import_mod_err}"
    );
    let res = run_front_end(
        "kiln++",
        &argv(&["-std=c++20", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod]),
        quiet(),
        |fe| {
            let tmpl = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    fe.ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                        && fe
                            .ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|sym| fe.ast.symbols().as_str(sym) == "cnt")
                })
                .expect("imported cnt template");
            let specs = fe.ast.templates.specs_of(tmpl).to_vec();
            specs.into_iter().map(|d| body_extent_texts(fe, d)).collect::<Vec<_>>()
        },
    )
    .unwrap();
    assert_eq!(res.errors, 0, "{:?}", res.first_error);
    let specs = res.value.expect("spec nodes");
    assert!(!specs.is_empty(), "no specialization of cnt");
    for nodes in specs {
        for (kind, text) in [
            (ExprKind::IntegerLiteral, "sizeof...(ts)"),
            (ExprKind::BinaryOperator, "1 + sizeof...(ts)"),
            (ExprKind::ImplicitCastExpr, "1 + sizeof...(ts)"),
        ] {
            assert!(
                nodes.iter().any(|(k, t)| *k == kind && t.as_deref() == Some(text)),
                "missing {kind:?} `{text}` in {nodes:?}"
            );
        }
        assert!(
            nodes.iter().all(|(_, t)| t.as_deref() != Some("sizeof")),
            "a cut `sizeof` in {nodes:?}"
        );
    }
}

/// WP-3716: concatenated string literal token locations survive PCH snapshots
/// (`-fkiln-pch-snapshot=check` compares restored vs replayed state and
/// `-fkiln-memory-report` confirms `cold.string_token_locs` entries survive).
#[test]
fn string_token_locs_pch_round_trip() {
    let s = Scratch::new("string-tok-locs-pch");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");

    let hdr = s.write(
        "h.h",
        b"#define MID \"mid\"\n\
          inline const char *one() { return \"solo\"; }\n\
          inline const char *three() { return \"p1\" \"p2\" \"p3\"; }\n\
          inline const char *with_macro() { return \"a\" MID \"b\"; }\n\
          static_assert(true, \"sa1\" \"sa2\");\n",
    );
    let pch = s.path("h.pch");
    let build = Command::new(&kilnpp)
        .args(["-std=c++23", "-x", "c++-header", &hdr, "-o", &pch])
        .output()
        .expect("build pch");
    assert!(build.status.success(), "pch build failed: {}", String::from_utf8_lossy(&build.stderr));

    let use_pch = s.write(
        "use.cpp",
        b"const char *u1 = one();\n\
          const char *u2 = three();\n\
          const char *u3 = with_macro();\n",
    );
    let check_pch = Command::new(&kilnpp)
        .args([
            "-std=c++23",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            &pch,
            "-fsyntax-only",
            &use_pch,
        ])
        .env("KILN_SNAP_TIMING", "1")
        .output()
        .expect("check pch");
    let check_err = String::from_utf8_lossy(&check_pch.stderr);
    assert!(check_pch.status.success(), "pch check failed: {check_err}");
    assert!(
        check_err.contains("snapshot-timing: restore"),
        "pch snapshot was not restored: {check_err}"
    );

    let mem_pch = Command::new(&kilnpp)
        .args([
            "-std=c++23",
            "-fkiln-pch-snapshot=load",
            "-fkiln-memory-report",
            "-include-pch",
            &pch,
            "-fsyntax-only",
            &use_pch,
        ])
        .env("KILN_SNAP_TIMING", "1")
        .output()
        .expect("load pch with memory report");
    let mem_err = String::from_utf8_lossy(&mem_pch.stderr);
    assert!(mem_pch.status.success(), "pch load failed: {mem_err}");
    assert!(
        mem_err.contains("snapshot-timing: restore"),
        "pch snapshot was not restored on load: {mem_err}"
    );
    assert!(
        mem_err.contains("memory: exprs.cold.string_token_locs count=3 "),
        "restored PCH should keep 3 concatenated string entries (three, with_macro, static_assert):\n{mem_err}"
    );
}

/// WP-3716: concatenated string literal token locations survive C++20 module
/// declaration images (`COLD_STR_TOKS`, `IMAGE_VERSION` 111).
#[test]
fn string_token_locs_module_image_round_trip() {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::ids::ExprId;
    let s = Scratch::new("string-tok-locs-bmi");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");

    let mod_src = s.write(
        "m.cppm",
        b"export module m;\n\
          #define MID \"mid\"\n\
          export inline const char *m_one() { return \"solo\"; }\n\
          export inline const char *m_three() { return \"m1\" \"m2\" \"m3\"; }\n\
          export inline const char *m_lines() {\n\
          \x20\x20return \"l1\"\n\
          \x20\x20\x20\x20\"l2\";\n\
          }\n\
          export inline const char *m_macro() { return \"x\" MID \"y\"; }\n",
    );
    let pcm = s.path("m.pcm");
    let build_mod = Command::new(&kilnpp)
        .args([
            "-v",
            "-std=c++23",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            &mod_src,
            "-o",
            &pcm,
        ])
        .output()
        .expect("build pcm");
    let build_err = String::from_utf8_lossy(&build_mod.stderr);
    assert!(build_mod.status.success(), "pcm build failed: {build_err}");
    assert!(
        build_err.contains("with a declaration image of "),
        "no declaration image written: {build_err}"
    );

    let use_mod = s.write(
        "use.cpp",
        b"import m;\n\
          const char *a = m_one();\n\
          const char *b = m_three();\n\
          const char *c = m_lines();\n\
          const char *d = m_macro();\n",
    );
    let mod_flag = format!("-fmodule-file=m={pcm}");
    let import_mod = Command::new(&kilnpp)
        .args(["-v", "-std=c++23", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod])
        .output()
        .expect("import pcm");
    let import_err = String::from_utf8_lossy(&import_mod.stderr);
    assert!(import_mod.status.success(), "pcm import failed: {import_err}");
    assert!(
        import_err.contains("imported 'm' from its declaration image"),
        "did not import from declaration image: {import_err}"
    );

    let res = run_front_end(
        "kiln++",
        &argv(&["-std=c++23", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod]),
        quiet(),
        |fe| {
            let find = |want: &str| {
                (1..=fe.ast.exprs.len())
                    .map(|i| ExprId::new(i as u32))
                    .find(|&e| {
                        fe.ast.exprs.get(e).kind() == ExprKind::StringLiteral
                            && fe.ast.strings.get(fe.ast.exprs.string_lit(e)).1 == want.as_bytes()
                    })
                    .unwrap_or_else(|| panic!("missing StringLiteral {want:?}"))
            };
            let lc = |l: kiln_source::Loc| {
                let x = fe.sm.line_col(l).expect("file loc");
                (x.line, x.col)
            };

            let e_solo = find("solo");
            assert_eq!(fe.ast.string_token_count(e_solo), 1);
            assert!(fe.ast.exprs.cold.string_token_locs.get(e_solo).is_none());

            let e_three = find("m1m2m3");
            assert_eq!(fe.ast.string_token_count(e_three), 3);
            let l_three: Vec<_> = fe.ast.string_token_locs(e_three).map(lc).collect();
            assert_eq!(l_three, vec![(4, 46), (4, 51), (4, 56)]);

            let e_lines = find("l1l2");
            assert_eq!(fe.ast.string_token_count(e_lines), 2);
            let l_lines: Vec<_> = fe.ast.string_token_locs(e_lines).map(lc).collect();
            assert_eq!(l_lines, vec![(6, 10), (7, 5)]);

            let e_macro = find("xmidy");
            assert_eq!(fe.ast.string_token_count(e_macro), 3);
            let l_macro: Vec<_> = fe.ast.string_token_locs(e_macro).collect();
            assert_eq!(lc(l_macro[0]), (9, 46));
            assert!(fe.sm.is_macro_loc(l_macro[1]));
            assert_eq!(lc(fe.sm.spelling_loc(l_macro[1])), (2, 13));
            assert_eq!(lc(fe.sm.expansion_loc(l_macro[1])), (9, 50));
            assert_eq!(lc(l_macro[2]), (9, 54));
            true
        },
    )
    .unwrap();
    assert_eq!((res.errors, res.value), (0, Some(true)));
}

/// WP-3863 (LOW 4): a named module whose GMF enters `"b.h"` keeps `#import`
/// isolated from the main TU (so main `#import "b.h"` still enters `"b.h"`),
/// while `Preprocessor::was_entered` and `FrontEnd::consulted` STILL count
/// `"b.h"` as entered (not a consulted `Probe` when main runs `__has_include`).
#[test]
fn named_module_gmf_keeps_was_entered_while_isolating_hash_import() {
    let s = Scratch::new("wp3863-low4");
    let b_h = s.write("b.h", b"inline int from_b() { return 42; }\n");
    let m_cppm = s.write(
        "m.cppm",
        b"module;\n#include \"b.h\"\nexport module M;\nexport int from_m() { return from_b(); }\n",
    );
    let probe_cpp = s.write(
        "probe.cpp",
        b"import M;\n#if __has_include(\"b.h\")\nint has_b = from_m();\n#endif\n",
    );
    let import_cpp =
        s.write("import_b.cpp", b"import M;\n#import \"b.h\"\nint both = from_b() + from_m();\n");
    let mod_flag = format!("-fmodule-file=M={m_cppm}");
    let inc_flag = format!("-I{}", s.0.display());

    // 1. Named module GMF entered `b.h` -> main TU `__has_include("b.h")` sees
    //    `was_entered(b_fid) == true` and does NOT report `b.h` as a consulted Probe!
    let r_probe = run_front_end(
        "kiln++",
        &argv(&["-std=c++26", &inc_flag, &mod_flag, "-fsyntax-only", &probe_cpp]),
        quiet(),
        |fe| {
            let b_fid = fe.sm.loaded_file(std::path::Path::new(&b_h)).expect("b.h loaded");
            assert!(
                fe.pp.was_entered(b_fid),
                "named module GMF entry must keep Preprocessor::was_entered true"
            );
            assert!(
                !fe.consulted
                    .iter()
                    .any(|c| c.kind == ConsultedKind::Probe && c.path.ends_with("b.h")),
                "b.h was entered in named module GMF and must not be reported as a Probe: {:?}",
                fe.consulted
            );
            has_decl(fe.ast, "has_b")
        },
    )
    .unwrap();
    assert_eq!((r_probe.errors, r_probe.value), (0, Some(true)));

    // 2. Named module GMF entered `b.h` -> main TU `#import "b.h"` STILL enters
    //    `b.h` (`#import` isolation preserved, so `from_b()` is declared in main TU).
    let r_imp = run_front_end(
        "kiln++",
        &argv(&[
            "-std=c++26",
            "-Wno-import-preprocessor-directive-pedantic",
            &inc_flag,
            &mod_flag,
            "-fsyntax-only",
            &import_cpp,
        ]),
        quiet(),
        |fe| has_decl(fe.ast, "both"),
    )
    .unwrap();
    assert_eq!((r_imp.errors, r_imp.value), (0, Some(true)));
}

/// WP-4702: function-prototype `ParmVar` text-owner links survive a PCH
/// snapshot round-trip (`FORMAT_VERSION` 265): `-fkiln-pch-snapshot=check`
/// compares the canonical restored snapshot (including `proto_param_owners`)
/// against fresh replay, `-fkiln-dump-written-refs` matches `-include`, and
/// a consumer with written-refs off skips the section cleanly.
#[test]
fn prototype_param_owners_pch_round_trip() {
    let s = Scratch::new("proto-param-owners-pch");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");

    let hdr = s.write(
        "h.h",
        b"namespace legacy {\n\
          struct Num {};\n\
          struct Arg {};\n\
          struct Ret {};\n\
          constexpr int operator*(Num) { return 5; }\n\
          template<class T> T value();\n\
          template<class T, typename Pred = bool (*)(const decltype(*value<T>()) &)>\n\
          bool has() { return true; }\n\
          template<class T> using PredAlias = bool (*)(const decltype(*value<T>()) &);\n\
          template<class Sig> struct Fn {};\n\
          struct Holder { Fn<Ret(Arg &)> handler; };\n\
          template<class T> void sort_cb(T *, int (*cmp)(const T *, const T *));\n\
          }\n",
    );
    let pch = s.path("h.pch");
    let build = Command::new(&kilnpp)
        .args(["-std=c++20", "-fkiln-written-refs", "-x", "c++-header", &hdr, "-o", &pch])
        .output()
        .expect("build pch");
    assert!(build.status.success(), "pch build failed: {}", String::from_utf8_lossy(&build.stderr));

    let use_pch = s.write("use.cpp", b"bool ok = legacy::has<legacy::Num>();\n");

    // 1. `check` verifies the restored snapshot (including `WrittenRefsSection::proto_param_owners`)
    //    matches a fresh header parse byte-for-byte.
    let check_pch = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "-fkiln-written-refs",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            &pch,
            "-fsyntax-only",
            &use_pch,
        ])
        .env("KILN_SNAP_TIMING", "1")
        .output()
        .expect("check pch");
    let check_err = String::from_utf8_lossy(&check_pch.stderr);
    assert!(check_pch.status.success(), "pch check failed: {check_err}");
    assert!(
        check_err.contains("snapshot-timing: restore"),
        "pch snapshot was not restored: {check_err}"
    );

    // 2. Restored dump equals direct `-include` dump.
    let load_dump = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "-fkiln-dump-written-refs",
            "-fkiln-pch-snapshot=load",
            "-include-pch",
            &pch,
            "-fsyntax-only",
            &use_pch,
        ])
        .output()
        .expect("load pch dump");
    assert!(
        load_dump.status.success(),
        "pch load dump failed: {}",
        String::from_utf8_lossy(&load_dump.stderr)
    );
    let direct_dump = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "-fkiln-dump-written-refs",
            "-include",
            &hdr,
            "-fsyntax-only",
            &use_pch,
        ])
        .output()
        .expect("direct include dump");
    assert!(
        direct_dump.status.success(),
        "direct include dump failed: {}",
        String::from_utf8_lossy(&direct_dump.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&load_dump.stdout),
        String::from_utf8_lossy(&direct_dump.stdout),
        "restored PCH written-refs dump differed from direct -include"
    );

    // 3. Consumer with written-refs off skips the written-refs section cleanly.
    let off_load = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "-fkiln-pch-snapshot=load",
            "-include-pch",
            &pch,
            "-fsyntax-only",
            &use_pch,
        ])
        .output()
        .expect("load pch with written-refs off");
    assert!(
        off_load.status.success(),
        "pch load with written-refs off failed: {}",
        String::from_utf8_lossy(&off_load.stderr)
    );
}

/// WP-4702: function-prototype `ParmVar`s and their canonical text-owner links
/// survive a C++20 module declaration image round-trip (`IMAGE_VERSION` 170)
/// with `-fkiln-written-refs` on.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "end-to-end BMI precompile, import, and prototype-owner inspection"
)]
fn prototype_param_owners_bmi_round_trip() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::RefRole;

    let s = Scratch::new("proto-param-owners-bmi");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");

    let mod_src = s.write(
        "m.cppm",
        b"export module m;\n\
          export namespace legacy {\n\
          struct Arg {};\n\
          struct Ret {};\n\
          template<class Sig> struct Fn {};\n\
          using PlainAlias = Ret (*)(const Arg &);\n\
          struct Holder {\n\
            Ret (*callback)(long, const Arg &);\n\
            Fn<Ret(Arg &)> handler;\n\
          };\n\
          void sort_cb(int *, int (*cmp)(const Arg *, const Arg *));\n\
          }\n",
    );
    let pcm = s.path("m.pcm");
    let build_mod = Command::new(&kilnpp)
        .args([
            "-v",
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            &mod_src,
            "-o",
            &pcm,
        ])
        .output()
        .expect("build pcm");
    let build_err = String::from_utf8_lossy(&build_mod.stderr);
    assert!(build_mod.status.success(), "pcm build failed: {build_err}");
    assert!(
        build_err.contains("with a declaration image of "),
        "no declaration image written: {build_err}"
    );

    let use_mod = s.write(
        "use.cpp",
        b"import m;\n\
          legacy::PlainAlias p = nullptr;\n\
          legacy::Holder h{};\n",
    );
    let mod_flag = format!("-fmodule-file=m={pcm}");
    let import_mod = Command::new(&kilnpp)
        .args([
            "-v",
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            &mod_flag,
            "-fsyntax-only",
            &use_mod,
        ])
        .output()
        .expect("import pcm");
    let import_err = String::from_utf8_lossy(&import_mod.stderr);
    assert!(import_mod.status.success(), "pcm import failed: {import_err}");
    assert!(
        import_err.contains("imported 'm' from its declaration image"),
        "did not import from declaration image: {import_err}"
    );

    let mut fe_opts = quiet();
    fe_opts.written_refs = true;
    let res = run_front_end(
        "kiln++",
        &argv(&["-std=c++20", "-fkiln-bmi-image", &mod_flag, "-fsyntax-only", &use_mod]),
        fe_opts,
        |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let find = |name: &str, kind: DeclKind| {
                ast.decls
                    .ids()
                    .find(|&d| {
                        let n = ast.decls.get(d);
                        n.kind() == kind
                            && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
                    })
                    .unwrap_or_else(|| panic!("missing {kind:?} '{name}'"))
            };
            let plain_alias = find("PlainAlias", DeclKind::TypeAlias);
            let callback = find("callback", DeclKind::Field);
            let handler = find("handler", DeclKind::Field);
            let sort_cb = find("sort_cb", DeclKind::Function);

            let arg_owners: Vec<_> = refs
                .iter()
                .filter(|(_, r)| r.role == RefRole::Type && fe.sm.span_text(r.range) == Some("Arg"))
                .map(|(_, r)| {
                    let enc = r.enclosing.expect("Arg row has enclosing");
                    assert_eq!(ast.decls.get(enc).kind(), DeclKind::ParmVar);
                    refs.prototype_param_owner(enc).expect("imported prototype param has owner")
                })
                .collect();
            assert!(arg_owners.contains(&plain_alias), "missing PlainAlias in {arg_owners:?}");
            assert!(arg_owners.contains(&callback), "missing callback in {arg_owners:?}");
            assert!(arg_owners.contains(&handler), "missing handler in {arg_owners:?}");
            assert_eq!(
                arg_owners.iter().filter(|&&o| o == sort_cb).count(),
                2,
                "expected 2 Arg prototype params owned by sort_cb in {arg_owners:?}"
            );
        },
    )
    .unwrap();
    assert_eq!(res.errors, 0, "unexpected error: {:?}", res.first_error);
}

/// WP-3930: `DeclExtent::locus` survives PCH snapshot restore
/// (`FORMAT_VERSION` 277): `-fkiln-pch-snapshot=check` proves the restored
/// snapshot (including `DeclExtent::locus`) matches a fresh parse, and
/// `-fkiln-pch-snapshot=load` with `KILN_DECL_ORDER_VERIFY=1` verifies exact
/// loci across the restored prefix and consumer TU.
#[test]
fn decl_extent_locus_pch_round_trip() {
    let s = Scratch::new("decl-extent-locus-pch");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let hdr = s.write(
        "h.h",
        b"#define PAIR(a, b) int a; int b;\n\
          PAIR(px, py)\n\
          struct P { int u; int v; };\n\
          inline int helper() {\n\
            int arr[2] = {1, 2};\n\
            int sum = 0;\n\
            for (int rx : [&]() -> int (&)[2] { int rk = 1; (void)rk; return arr; }()) { sum += rx; }\n\
            if (int cx = [] { int ck = 1; return ck; }()) { sum += cx; }\n\
            auto [ba, bb] = P{1, 2};\n\
            return sum + ba + bb;\n\
          }\n",
    );
    let pch = s.path("h.pch");
    let build_pch = Command::new(&kilnpp)
        .args(["-std=c++20", "-fkiln-decl-extents", "-x", "c++-header", &hdr, "-o", &pch])
        .output()
        .expect("build pch");
    assert!(build_pch.status.success(), "{}", String::from_utf8_lossy(&build_pch.stderr));

    let use_pch = s.write("use_pch.cpp", b"int main_v = px + py + helper();\n");
    let check_pch = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "-fkiln-decl-extents",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            &pch,
            "-fsyntax-only",
            &use_pch,
        ])
        .env("KILN_SNAP_TIMING", "1")
        .env("KILN_DECL_ORDER_VERIFY", "1")
        .output()
        .expect("check pch");
    let check_err = String::from_utf8_lossy(&check_pch.stderr);
    assert!(check_pch.status.success(), "pch check failed: {check_err}");
    assert!(
        check_err.contains("snapshot-timing: restore"),
        "pch snapshot was not restored: {check_err}"
    );

    let load_pch = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "-fkiln-decl-extents",
            "-fkiln-pch-snapshot=load",
            "-include-pch",
            &pch,
            "-fsyntax-only",
            &use_pch,
        ])
        .env("KILN_SNAP_TIMING", "1")
        .env("KILN_DECL_ORDER_VERIFY", "1")
        .output()
        .expect("load pch");
    let load_err = String::from_utf8_lossy(&load_pch.stderr);
    assert!(load_pch.status.success(), "pch load verify failed: {load_err}");
    assert!(load_err.contains("snapshot-timing: restore"), "pch snapshot not used: {load_err}");
}

/// WP-3930: `DeclExtent::locus` survives C++20 module declaration image import
/// (`IMAGE_VERSION` 185) for exported declarations and carried inner body
/// declarations (range-for, condition, and structured binding rows).
#[test]
fn decl_extent_locus_bmi_round_trip() {
    use kiln_ast::decl::DeclKind;

    let s = Scratch::new("decl-extent-locus-bmi");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mod_src = s.write(
        "locus_mod.cppm",
        b"export module locus_mod;\n\
          export struct MP { int u; int v; };\n\
          export inline int mfn() {\n\
            int arr[2] = {1, 2};\n\
            int sum = 0;\n\
            for (int mrx : arr) { sum += mrx; }\n\
            if (int mcx = 1) { sum += mcx; }\n\
            auto [mba, mbb] = MP{1, 2};\n\
            return sum + mba + mbb;\n\
          }\n",
    );
    let pcm = s.path("locus_mod.pcm");
    let build_mod = Command::new(&kilnpp)
        .args([
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-decl-extents",
            "--precompile",
            "-x",
            "c++-module",
            &mod_src,
            "-o",
            &pcm,
        ])
        .output()
        .expect("build pcm");
    assert!(build_mod.status.success(), "{}", String::from_utf8_lossy(&build_mod.stderr));

    let use_mod = s.write("use_mod.cpp", b"import locus_mod;\nint res = mfn();\n");
    let mod_flag = format!("-fmodule-file=locus_mod={pcm}");
    let mut fe_opts2 = quiet();
    fe_opts2.decl_extents = true;
    let r_bmi = run_front_end(
        "kiln++",
        &argv(&[
            "-std=c++20",
            "-fkiln-bmi-image",
            "-fkiln-decl-extents",
            &mod_flag,
            "-fsyntax-only",
            &use_mod,
        ]),
        fe_opts2,
        |fe| {
            let find = |k: DeclKind, n: &str| {
                fe.ast
                    .decls
                    .ids()
                    .find(|&d| {
                        let nd = fe.ast.decls.get(d);
                        nd.kind() == k
                            && nd.name().as_ident().is_some_and(|s| fe.ast.symbols().as_str(s) == n)
                    })
                    .unwrap_or_else(|| panic!("missing imported {k:?} {n}"))
            };
            for (k, n) in [
                (DeclKind::CXXRecord, "MP"),
                (DeclKind::Function, "mfn"),
                (DeclKind::Var, "mrx"),
                (DeclKind::Var, "mcx"),
                (DeclKind::Binding, "mba"),
            ] {
                let d = find(k, n);
                let ext = fe.ast.decl_extent(d).unwrap_or_else(|| panic!("{n} missing extent"));
                assert!(ext.locus.is_valid(), "imported {n} lost DeclExtent::locus");
            }
            let mrx = find(DeclKind::Var, "mrx");
            let ext = fe.ast.decl_extent(mrx).unwrap();
            assert!(
                fe.sm.offset_of(ext.locus).unwrap().1 > fe.sm.offset_of(ext.full.hi).unwrap().1,
                "imported range-for mrx locus must follow `: arr`"
            );
        },
    )
    .unwrap();
    assert_eq!(r_bmi.errors, 0, "{:?}", r_bmi.first_error);
}

/// WP-3930: a forced-included header (`-include h.h`, preprocessed from the
/// `<built-in>` / `<command line>` prefix before the main file) orders every
/// header declaration before every main-file declaration in both `tu_position`
/// (Tier (ii) `locus_order` and `decl_order_violations`) and CLI
/// `KILN_DECL_ORDER_VERIFY=1`.
#[test]
fn decl_order_forced_include_precedes_main_file() {
    use kiln_ast::decl::DeclKind;
    use std::cmp::Ordering;

    let s = Scratch::new("decl-order-forced-include");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let hdr = s.write("h.h", b"int hv;\nstruct HS { int a; };\n");
    let main = s.write("m.cpp", b"int mv = hv;\nHS mh;\n");

    // 1. CLI `KILN_DECL_ORDER_VERIFY=1` reports zero violations.
    let cli = Command::new(&kilnpp)
        .args(["-std=c++20", "-include", &hdr, "-fsyntax-only", &main])
        .env("KILN_DECL_ORDER_VERIFY", "1")
        .output()
        .expect("run kiln++ with -include");
    assert!(
        cli.status.success(),
        "KILN_DECL_ORDER_VERIFY=1 failed on -include: {}",
        String::from_utf8_lossy(&cli.stderr)
    );

    // 2. Front-end inspection: zero violations and strict `Some(Less)` order
    //    for both Tier (i) ordered declarations (`hv < mv`, `HS < mh`) and
    //    Tier (ii) exempt class members (`HS::a < mv`, `HS::a < mh`).
    let mut fe_opts = quiet();
    fe_opts.decl_extents = true;
    let res = run_front_end(
        "kiln++",
        &argv(&["-std=c++20", "-include", &hdr, "-fsyntax-only", &main]),
        fe_opts,
        |fe| {
            assert_eq!(fe.ast.decl_order_violations(fe.sm), Vec::<String>::new());
            let find = |k: DeclKind, n: &str| {
                fe.ast
                    .decls
                    .ids()
                    .find(|&d| {
                        let nd = fe.ast.decls.get(d);
                        nd.kind() == k
                            && nd.name().as_ident().is_some_and(|s| fe.ast.symbols().as_str(s) == n)
                    })
                    .unwrap_or_else(|| panic!("missing {k:?} {n}"))
            };
            let hv = find(DeclKind::Var, "hv");
            let hs = find(DeclKind::CXXRecord, "HS");
            let ha = find(DeclKind::Field, "a");
            let mv = find(DeclKind::Var, "mv");
            let mh = find(DeclKind::Var, "mh");

            let order = fe.ast.decl_order(fe.sm);
            assert!(order.contains(hv) && order.contains(hs));
            assert!(order.contains(mv) && order.contains(mh));
            assert!(!order.contains(ha), "HS::a is class-body exempt (exercises Tier (ii))");

            assert_eq!(order.locus_order(hv, mv), Some(Ordering::Less));
            assert_eq!(order.locus_order(mv, hv), Some(Ordering::Greater));
            assert_eq!(order.locus_order(hs, mh), Some(Ordering::Less));
            assert_eq!(order.locus_order(mh, hs), Some(Ordering::Greater));
            assert_eq!(order.locus_order(ha, mv), Some(Ordering::Less));
            assert_eq!(order.locus_order(mv, ha), Some(Ordering::Greater));
            assert_eq!(order.locus_order(ha, mh), Some(Ordering::Less));
            assert_eq!(order.locus_order(mh, ha), Some(Ordering::Greater));
        },
    )
    .unwrap();
    assert_eq!(res.errors, 0, "{:?}", res.first_error);
}

/// WP-5182 (Repro 2 native witness + Repro 1 end-to-end):
/// - On the native GNU include stack (`#include <cstdlib>` then
///   `#include <cstdarg>`, `-std=c++20`, compat 19 & 22), the live inclusion of
///   Kiln's resource `stddef.h` carries `PREDEFINE` ambient provenance; its
///   skipped `#if defined(__MVS__) && __has_include_next(<stddef.h>)` branch
///   keeps `PREDEFINE` in `cond_provenance` / `cond_ambient_provenance` while
///   its `cond_local_provenance` is `Provenance::EMPTY`.
/// - Repro 1 (`-DAMBIENT -DLOCAL`, `dep.h` entered under `#ifdef AMBIENT` with
///   `#ifndef LOCAL / #define ENABLE 1 / #endif / #ifdef ENABLE / #include "owned.h"`)
///   attributes `#ifdef ENABLE`'s local provenance to `CMDLINE` (excluding
///   ambient `PREDEFINE` when entered under `#ifdef _GNU_SOURCE`) and `EMPTY`
///   when the skipped `#define` is inside `#if 0`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5182_native_stddef_and_repro1_local_provenance() {
    use kiln_pp::{CondIx, CondKind, CondOutcome, Provenance};

    let s = Scratch::new("wp5182-local-prov");
    let native_main =
        s.write("native.cpp", b"#include <cstdlib>\n#include <cstdarg>\nint ok = 0;\n");
    let _owned = s.write("owned.h", b"int owned_v;\n");
    let _dep = s.write(
        "dep.h",
        b"#ifndef LOCAL\n#define ENABLE 1\n#endif\n#ifdef ENABLE\n#include \"owned.h\"\n#endif\n",
    );
    let _dep_if0 = s.write(
        "dep_if0.h",
        b"#if 0\n#define ENABLE0 1\n#endif\n#ifdef ENABLE0\n#include \"owned.h\"\n#endif\n",
    );
    let repro1_main = s.write(
        "repro1.cpp",
        b"#ifdef AMBIENT\n#include \"dep.h\"\n#include \"dep_if0.h\"\n#endif\nint ok = 0;\n",
    );
    let repro1_predef_main = s.write(
        "repro1_predef.cpp",
        b"#ifdef _GNU_SOURCE\n#include \"dep.h\"\n#endif\nint ok = 0;\n",
    );

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // 1. Repro 2 (native `<cstdlib>` + `<cstdarg>` witness).
        let mut fe_opts = quiet();
        fe_opts.pp_record = true;
        let cl = argv(&["-std=c++20", compat, "-fsyntax-only", &native_main]);
        let r = run_front_end("kiln++", &cl, fe_opts, |fe| {
            let rec = fe.pp.record().expect("pp_record enabled");
            assert!(rec.is_complete());
            let mut mvs_rows = Vec::new();
            for (i, c) in rec.conds().iter().enumerate() {
                if c.kind() != CondKind::If || c.outcome() != CondOutcome::NotTaken {
                    continue;
                }
                let Some((file, _)) = fe.sm.offset_of(fe.sm.spelling_loc(c.hash)) else {
                    continue;
                };
                let fname = fe.sm.file_name(file);
                if !fname.ends_with("/stddef.h") && fname != "stddef.h" {
                    continue;
                }
                let cond_text = fe.sm.span_text(c.condition()).unwrap_or("");
                if cond_text.contains("__MVS__") && cond_text.contains("__has_include_next") {
                    let ix = CondIx::from_index(i);
                    mvs_rows.push((
                        rec.cond_provenance(ix),
                        rec.cond_ambient_provenance(ix),
                        rec.cond_local_provenance(ix),
                    ));
                }
            }
            mvs_rows
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{compat}: {:?}", r.first_error);
        let mvs_rows = r.value.unwrap();
        assert!(
            !mvs_rows.is_empty(),
            "{compat}: expected at least one stddef.h __MVS__ skipped branch"
        );
        assert!(
            mvs_rows.iter().any(|&(agg, amb, loc)| {
                agg == Provenance::PREDEFINE
                    && amb == Provenance::PREDEFINE
                    && loc == Provenance::EMPTY
            }),
            "{compat}: expected stddef.h __MVS__ branch with agg=PREDEFINE, amb=PREDEFINE, local=EMPTY; got {mvs_rows:?}"
        );
        for &(agg, amb, loc) in &mvs_rows {
            assert_eq!(loc, Provenance::EMPTY, "{compat}: local prov must be EMPTY: {mvs_rows:?}");
            assert_eq!(agg, amb | loc, "{compat}: aggregate must equal ambient | local");
        }

        // 2. Repro 1 (`-DAMBIENT -DLOCAL`): `#ifdef ENABLE` has local CMDLINE,
        //    whereas `#ifdef ENABLE0` (skipped under `#if 0`) has local EMPTY.
        let mut fe_opts = quiet();
        fe_opts.pp_record = true;
        let cl =
            argv(&["-std=c++20", compat, "-DAMBIENT", "-DLOCAL", "-fsyntax-only", &repro1_main]);
        let r = run_front_end("kiln++", &cl, fe_opts, |fe| {
            let rec = fe.pp.record().expect("pp_record enabled");
            let mut found_enable = None;
            let mut found_enable0 = None;
            for (i, c) in rec.conds().iter().enumerate() {
                if c.kind() != CondKind::Ifdef {
                    continue;
                }
                let ix = CondIx::from_index(i);
                let text = fe.sm.span_text(c.condition()).unwrap_or("").trim();
                if text == "ENABLE" {
                    found_enable = Some((
                        rec.cond_local_provenance(ix),
                        rec.cond_ambient_provenance(ix),
                        rec.cond_provenance(ix),
                    ));
                } else if text == "ENABLE0" {
                    found_enable0 = Some((
                        rec.cond_local_provenance(ix),
                        rec.cond_ambient_provenance(ix),
                        rec.cond_provenance(ix),
                    ));
                }
            }
            (found_enable, found_enable0)
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{compat}: {:?}", r.first_error);
        let (found_enable, found_enable0) = r.value.unwrap();
        assert_eq!(
            found_enable,
            Some((Provenance::CMDLINE, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat}"
        );
        assert_eq!(
            found_enable0,
            Some((Provenance::EMPTY, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat}"
        );

        // 3. Repro 1 with ambient PREDEFINE (`_GNU_SOURCE`) and local CMDLINE (`-DLOCAL`):
        //    `#ifdef ENABLE` excludes ambient PREDEFINE from local provenance.
        let mut fe_opts = quiet();
        fe_opts.pp_record = true;
        let cl = argv(&["-std=c++20", compat, "-DLOCAL", "-fsyntax-only", &repro1_predef_main]);
        let r = run_front_end("kiln++", &cl, fe_opts, |fe| {
            let rec = fe.pp.record().expect("pp_record enabled");
            rec.conds().iter().enumerate().find_map(|(i, c)| {
                let ix = CondIx::from_index(i);
                (c.kind() == CondKind::Ifdef
                    && fe.sm.span_text(c.condition()).unwrap_or("").trim() == "ENABLE")
                    .then(|| {
                        (
                            rec.cond_local_provenance(ix),
                            rec.cond_ambient_provenance(ix),
                            rec.cond_provenance(ix),
                        )
                    })
            })
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{compat}: {:?}", r.first_error);
        assert_eq!(
            r.value.unwrap(),
            Some((Provenance::CMDLINE, Provenance::PREDEFINE, Provenance::ALL)),
            "{compat}"
        );
    }
}

/// WP-5182: local vs. ambient conditional provenance for `-U` + live `#undef`
/// under ambient `#ifdef`, skipped `#define` read across `#include_next`,
/// `-imacros`, and header-unit `import` inside an ambient `#ifdef`
/// (`begin_unit`/`end_unit` scope-stack save/restore), across compat 19 & 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5182_undef_include_next_imacros_and_header_unit_local_provenance() {
    use kiln_pp::{CondIx, CondKind, IncContext, Provenance};

    let s = Scratch::new("wp5182-forms");
    std::fs::create_dir_all(s.0.join("inc1")).unwrap();
    std::fs::create_dir_all(s.0.join("inc2")).unwrap();

    // (a) `-U` + live `#undef` under ambient `#ifdef`.
    let _dep_a = s.write(
        "dep_a.h",
        b"#ifdef LOCAL\n#undef ENABLE\n#endif\n#ifdef ENABLE\n#endif\n#ifndef GONE\n#endif\n#ifdef UNBOUND\n#endif\n",
    );
    let main_a = s.write(
        "main_a.cpp",
        b"#define ENABLE 1\n#ifdef AMBIENT\n#include \"dep_a.h\"\n#endif\nint ok = 0;\n",
    );

    // (b) Skipped `#define` read in an `#include_next`'d header.
    let _inc1_h =
        s.write("inc1/h.h", b"#ifndef LOCAL\n#define ENABLE 1\n#endif\n#include_next <h.h>\n");
    let _inc2_h = s.write("inc2/h.h", b"#ifdef ENABLE\n#endif\n#ifdef UNBOUND\n#endif\n");
    let main_b = s.write("main_b.cpp", b"#ifdef AMBIENT\n#include <h.h>\n#endif\nint ok = 0;\n");
    let inc1_arg = format!("-I{}", s.path("inc1"));
    let inc2_arg = format!("-I{}", s.path("inc2"));

    // (c) `-imacros`: skipped `#define` in `-imacros` header, tested both at
    // top-level and inside an ambient `#ifdef`.
    let imac_h = s.write("m.h", b"#ifndef LOCAL\n#define ENABLE 1\n#endif\n");
    let main_c_plain = s.write("main_c_plain.cpp", b"#ifdef ENABLE\n#endif\nint ok = 0;\n");
    let main_c_amb = s.write(
        "main_c_amb.cpp",
        b"#ifdef AMBIENT\n#ifdef ENABLE\n#endif\n#ifdef UNBOUND\n#endif\n#endif\nint ok = 0;\n",
    );

    // (d) Header-unit `import` inside ambient `#ifdef` (`begin_unit`/`end_unit`
    // saves and restores the importer's active scope stack, isolates the header
    // unit from ambient importer conditionals, and defers `scope_state` pruning
    // while `unit_depth > 0` so an importer macro defined inside `#ifdef AMBIENT`
    // before the import still sees `local = EMPTY` inside `#ifdef AMBIENT`).
    let _hu_h = s.write(
        "hu.h",
        b"#ifndef LOCAL\n#define ENABLE 1\n#endif\n#if 0\n#define ENABLE0 1\n#endif\n",
    );
    let main_d = s.write(
        "main_d.cpp",
        b"#ifdef AMBIENT\n#define OUTER_M 1\nimport \"hu.h\";\n#ifdef OUTER_M\n#endif\n#ifdef ENABLE\n#endif\n#ifdef ENABLE0\n#endif\n#ifdef UNBOUND\n#endif\n#endif\n#ifdef OUTER_M\n#endif\nint ok = 0;\n",
    );

    let find_cond =
        |fe: &FrontEnd<'_, '_>, kind: CondKind, want_text: &str, file_suffix: Option<&str>| {
            let rec = fe.pp.record().expect("pp_record enabled");
            rec.conds().iter().enumerate().find_map(|(i, c)| {
                if c.kind() != kind {
                    return None;
                }
                if let Some(suffix) = file_suffix {
                    let (file, _) = fe.sm.offset_of(fe.sm.spelling_loc(c.hash))?;
                    let fname = fe.sm.file_name(file);
                    if !fname.ends_with(suffix) {
                        return None;
                    }
                } else if rec.inclusion_of(fe.sm, c.hash) != IncContext::Main {
                    return None;
                }
                let text = fe.sm.span_text(c.condition()).unwrap_or("").trim();
                (text == want_text).then(|| {
                    let ix = CondIx::from_index(i);
                    (
                        rec.cond_local_provenance(ix),
                        rec.cond_ambient_provenance(ix),
                        rec.cond_provenance(ix),
                    )
                })
            })
        };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // (a) `-DAMBIENT -DLOCAL -UGONE`: `#ifndef GONE` and `#ifdef ENABLE`
        // have `local = CMDLINE, ambient = CMDLINE`; `#ifdef UNBOUND` has
        // `local = EMPTY, ambient = CMDLINE`.
        let mut opts = in_dir(&s.0);
        opts.pp_record = true;
        let cl = argv(&[
            "-std=c++20",
            compat,
            "-DAMBIENT",
            "-DLOCAL",
            "-UGONE",
            "-fsyntax-only",
            &main_a,
        ]);
        let r = run_front_end("kiln++", &cl, opts, |fe| {
            let rec = fe.pp.record().expect("pp_record enabled");
            let dump = rec.dump(fe.sm, fe.pp.interner(), &[]);
            (
                find_cond(fe, CondKind::Ifdef, "ENABLE", Some("dep_a.h")),
                find_cond(fe, CondKind::Ifndef, "GONE", Some("dep_a.h")),
                find_cond(fe, CondKind::Ifdef, "UNBOUND", Some("dep_a.h")),
                dump,
            )
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{compat} (a): {:?}", r.first_error);
        let (enable, gone, unbound, dump) = r.value.unwrap();
        assert_eq!(
            enable,
            Some((Provenance::CMDLINE, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (a) ENABLE"
        );
        assert_eq!(
            gone,
            Some((Provenance::CMDLINE, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (a) GONE"
        );
        assert_eq!(
            unbound,
            Some((Provenance::EMPTY, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (a) UNBOUND"
        );
        assert!(
            dump.contains("ifndef taken prov cmdline local-prov cmdline"),
            "{compat} (a):\n{dump}"
        );
        assert!(
            dump.contains("ifdef not-taken prov cmdline local-prov none"),
            "{compat} (a):\n{dump}"
        );

        // (b) `#include_next <h.h>`: `inc2/h.h`'s `#ifdef ENABLE` gets
        // `local = CMDLINE`; `#ifdef UNBOUND` gets `local = EMPTY`.
        let mut opts = in_dir(&s.0);
        opts.pp_record = true;
        let cl = argv(&[
            "-std=c++20",
            compat,
            "-DAMBIENT",
            "-DLOCAL",
            &inc1_arg,
            &inc2_arg,
            "-fsyntax-only",
            &main_b,
        ]);
        let r = run_front_end("kiln++", &cl, opts, |fe| {
            let rec = fe.pp.record().expect("pp_record enabled");
            let dump = rec.dump(fe.sm, fe.pp.interner(), &[]);
            (
                find_cond(fe, CondKind::Ifdef, "ENABLE", Some("inc2/h.h")),
                find_cond(fe, CondKind::Ifdef, "UNBOUND", Some("inc2/h.h")),
                dump,
            )
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{compat} (b): {:?}", r.first_error);
        let (enable, unbound, dump) = r.value.unwrap();
        assert_eq!(
            enable,
            Some((Provenance::CMDLINE, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (b) ENABLE"
        );
        assert_eq!(
            unbound,
            Some((Provenance::EMPTY, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (b) UNBOUND"
        );
        assert!(
            dump.contains("ifdef not-taken prov cmdline local-prov cmdline"),
            "{compat} (b):\n{dump}"
        );
        assert!(
            dump.contains("ifdef not-taken prov cmdline local-prov none"),
            "{compat} (b):\n{dump}"
        );

        // (c1) `-DLOCAL -imacros m.h` at top level: `#ifdef ENABLE` has
        // `local = CMDLINE, ambient = EMPTY`.
        let mut opts = in_dir(&s.0);
        opts.pp_record = true;
        let cl = argv(&[
            "-std=c++20",
            compat,
            "-DLOCAL",
            "-imacros",
            &imac_h,
            "-fsyntax-only",
            &main_c_plain,
        ]);
        let r =
            run_front_end("kiln++", &cl, opts, |fe| find_cond(fe, CondKind::Ifdef, "ENABLE", None))
                .unwrap();
        assert_eq!(r.errors, 0, "{compat} (c1): {:?}", r.first_error);
        assert_eq!(
            r.value.unwrap(),
            Some((Provenance::CMDLINE, Provenance::EMPTY, Provenance::CMDLINE)),
            "{compat} (c1) ENABLE"
        );

        // (c2) `-DAMBIENT -DLOCAL -imacros m.h` inside `#ifdef AMBIENT`:
        // `#ifdef ENABLE` has `local = CMDLINE`, `#ifdef UNBOUND` has `local = EMPTY`.
        let mut opts = in_dir(&s.0);
        opts.pp_record = true;
        let cl = argv(&[
            "-std=c++20",
            compat,
            "-DAMBIENT",
            "-DLOCAL",
            "-imacros",
            &imac_h,
            "-fsyntax-only",
            &main_c_amb,
        ]);
        let r = run_front_end("kiln++", &cl, opts, |fe| {
            let rec = fe.pp.record().expect("pp_record enabled");
            let dump = rec.dump(fe.sm, fe.pp.interner(), &[]);
            (
                find_cond(fe, CondKind::Ifdef, "ENABLE", None),
                find_cond(fe, CondKind::Ifdef, "UNBOUND", None),
                dump,
            )
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{compat} (c2): {:?}", r.first_error);
        let (enable, unbound, dump) = r.value.unwrap();
        assert_eq!(
            enable,
            Some((Provenance::CMDLINE, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (c2) ENABLE"
        );
        assert_eq!(
            unbound,
            Some((Provenance::EMPTY, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (c2) UNBOUND"
        );
        assert!(
            dump.contains("ifdef not-taken prov cmdline local-prov cmdline"),
            "{compat} (c2):\n{dump}"
        );
        assert!(
            dump.contains("ifdef not-taken prov cmdline local-prov none"),
            "{compat} (c2):\n{dump}"
        );

        // (d) Header-unit `import "hu.h";` inside `#ifdef AMBIENT`:
        // - inside `hu.h`, `#if 0` has `ambient = EMPTY` (isolated from importer's AMBIENT);
        // - back in `main_d.cpp` (still inside `#ifdef AMBIENT`), `#ifdef ENABLE`
        //   has `local = CMDLINE, ambient = CMDLINE`, while `#ifdef ENABLE0` and
        //   `#ifdef UNBOUND` have `local = EMPTY, ambient = CMDLINE`.
        let mut opts = in_dir(&s.0);
        opts.pp_record = true;
        let cl = argv(&[
            "-std=c++20",
            compat,
            "-Wno-experimental-header-units",
            "-DAMBIENT",
            "-DLOCAL",
            "-fsyntax-only",
            &main_d,
        ]);
        let r = run_front_end("kiln++", &cl, opts, |fe| {
            let rec = fe.pp.record().expect("pp_record enabled");
            let dump = rec.dump(fe.sm, fe.pp.interner(), &[]);
            let outer_m_rows: Vec<_> = rec
                .conds()
                .iter()
                .enumerate()
                .filter_map(|(i, c)| {
                    if c.kind() != CondKind::Ifdef
                        || rec.inclusion_of(fe.sm, c.hash) != IncContext::Main
                    {
                        return None;
                    }
                    let text = fe.sm.span_text(c.condition()).unwrap_or("").trim();
                    (text == "OUTER_M").then(|| {
                        let ix = CondIx::from_index(i);
                        (
                            rec.cond_local_provenance(ix),
                            rec.cond_ambient_provenance(ix),
                            rec.cond_provenance(ix),
                        )
                    })
                })
                .collect();
            (
                find_cond(fe, CondKind::If, "0", Some("hu.h")),
                outer_m_rows,
                find_cond(fe, CondKind::Ifdef, "ENABLE", None),
                find_cond(fe, CondKind::Ifdef, "ENABLE0", None),
                find_cond(fe, CondKind::Ifdef, "UNBOUND", None),
                dump,
            )
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{compat} (d): {:?}", r.first_error);
        let (hu_if0, outer_m_rows, enable, enable0, unbound, dump) = r.value.unwrap();
        assert_eq!(
            hu_if0,
            Some((Provenance::EMPTY, Provenance::EMPTY, Provenance::EMPTY)),
            "{compat} (d) hu.h #if 0"
        );
        // `OUTER_M` inside `#ifdef AMBIENT` after `import "hu.h";` must STILL
        // have `local = EMPTY` (proving `hu.h`'s closing `#endif` did not
        // prematurely prune the importer's saved scope state); after `#endif`
        // of `#ifdef AMBIENT`, `OUTER_M` has `local = CMDLINE, ambient = EMPTY`.
        assert_eq!(
            outer_m_rows,
            vec![
                (Provenance::EMPTY, Provenance::CMDLINE, Provenance::CMDLINE),
                (Provenance::CMDLINE, Provenance::EMPTY, Provenance::CMDLINE),
            ],
            "{compat} (d) OUTER_M inside vs outside AMBIENT"
        );
        assert_eq!(
            enable,
            Some((Provenance::CMDLINE, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (d) ENABLE"
        );
        assert_eq!(
            enable0,
            Some((Provenance::EMPTY, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (d) ENABLE0"
        );
        assert_eq!(
            unbound,
            Some((Provenance::EMPTY, Provenance::CMDLINE, Provenance::CMDLINE)),
            "{compat} (d) UNBOUND"
        );
        assert!(
            dump.contains("ifdef not-taken prov cmdline local-prov cmdline"),
            "{compat} (d):\n{dump}"
        );
        assert!(
            dump.contains("ifdef not-taken prov cmdline local-prov none"),
            "{compat} (d):\n{dump}"
        );
    }
}

/// WP-5181: `probe_skipped` logs each probed skipped-group `HeaderName` lookup
/// (quoted, angled, `#include_next`) in `LookupLog` without opening target
/// files, at both compat 19 and compat 22:
/// - Creating or removing a skipped target (or shadowing it in an earlier `-I`
///   directory) changes the `LookupLog` digest and `first_difference`.
/// - Creating or removing an unrelated file (or adding a shadowed target in a
///   lower-precedence `-I` directory) leaves the `LookupLog` digest unchanged.
/// - A target found without being opened stays out of content inputs
///   (`!is_loaded`, `FileOrigin::Identified`, `original_bytes().is_none()`,
///   `!was_entered`, absent from `fe.consulted`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5181_probe_skipped_lookup_log_digest_and_content_inputs() {
    #[derive(Debug)]
    struct SkippedTargetInfo {
        name: String,
        is_loaded: bool,
        origin: FileOrigin,
        has_bytes: bool,
        entered: bool,
    }

    let digest = |log: &LookupLog| -> u64 {
        let mut w = kiln_snap::Writer::new();
        w.put(log);
        kiln_pp::bmi::checksum(&w.into_bytes())
    };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let s = Scratch::new(&format!("wp5181-{compat}"));
        let d1 = s.path("d1");
        let d2 = s.path("d2");
        let d3 = s.path("d3");
        for dir in [&d1, &d2, &d3] {
            std::fs::create_dir_all(dir).unwrap();
        }
        s.write(
            "d1/chain.h",
            b"#if 0\n#include_next \"chain.h\"\n#endif\ninline int from_chain() { return 1; }\n",
        );
        let main = s.write(
            "main.cpp",
            b"#include \"chain.h\"\n#if 0\n#include \"x.h\"\n#include <y.h>\n#endif\nint v = from_chain();\n",
        );
        let cl =
            argv(&[compat, "-std=c++20", "-I", &d1, "-I", &d2, "-I", &d3, "-fsyntax-only", &main]);

        let run_once = |resolve_skipped: bool| {
            let mut o = quiet();
            o.record_lookups = true;
            o.pp_record = true;
            o.pp_record_resolve_skipped = resolve_skipped;
            let r = run_front_end("kiln++", &cl, o, |fe| {
                let log = fe.lookups.expect("lookup log").clone();
                let rec = fe.pp.record().expect("pp record");
                let skipped: Vec<(String, Option<SkippedTargetInfo>)> = rec
                    .skipped_inclusions()
                    .iter()
                    .map(|row| {
                        let info = row.resolved_file().map(|fid| SkippedTargetInfo {
                            name: fe.sm.file_name(fid).to_owned(),
                            is_loaded: fe.sm.is_loaded(fid),
                            origin: fe.sm.file_origin(fid),
                            has_bytes: fe.sm.original_bytes(fid).is_some(),
                            entered: fe.pp.was_entered(fid),
                        });
                        (row.written.to_string(), info)
                    })
                    .collect();
                let consulted_paths: Vec<String> =
                    fe.consulted.iter().map(|c| c.path.clone()).collect();
                let loaded_names: Vec<String> = fe
                    .sm
                    .file_ids()
                    .filter(|&fid| fe.sm.is_loaded(fid))
                    .map(|fid| fe.sm.file_name(fid).to_owned())
                    .collect();
                (log, skipped, consulted_paths, loaded_names)
            })
            .unwrap();
            assert_eq!(r.errors, 0, "{compat}: {:?}", r.first_error);
            r.value.expect("front end result")
        };

        // 0. Opt-in OFF records zero skipped lookups.
        let (log_off, skipped_off, _, _) = run_once(false);
        assert!(skipped_off.iter().all(|(_, info)| info.is_none()));
        assert!(!log_off.lookups.iter().any(|l| l.name == "x.h" || l.name == "y.h"));

        // 1. Baseline: `x.h`, `y.h`, and next `chain.h` are all missing.
        let (log0, skipped0, consulted0, loaded0) = run_once(true);
        let hash_base = digest(&log0);
        assert!(skipped0.iter().all(|(_, info)| info.is_none()), "{compat}: {skipped0:?}");
        assert!(consulted0.is_empty(), "{compat}: {consulted0:?}");
        assert!(log0.lookups.iter().any(|l| {
            l.name == "x.h"
                && l.form == LookupForm::Include
                && !l.angled
                && l.found == Found::Missing
        }));
        assert!(log0.lookups.iter().any(|l| {
            l.name == "y.h"
                && l.form == LookupForm::Include
                && l.angled
                && l.found == Found::Missing
        }));
        assert!(log0.lookups.iter().any(|l| {
            l.name == "chain.h" && l.form == LookupForm::Next && l.found == Found::Missing
        }));

        // 2. Creating and removing an unrelated file does NOT change the LookupLog digest.
        let unrelated = s.write("d1/unrelated.h", b"int u;\n");
        let (log_unrel_add, _, _, _) = run_once(true);
        assert_eq!(digest(&log_unrel_add), hash_base, "{compat}: unrelated create changed digest");
        assert_eq!(log0.first_difference(&log_unrel_add), None);
        std::fs::remove_file(&unrelated).unwrap();
        let (log_unrel_rm, _, _, _) = run_once(true);
        assert_eq!(digest(&log_unrel_rm), hash_base, "{compat}: unrelated remove changed digest");
        assert_eq!(log0.first_difference(&log_unrel_rm), None);

        // 3. Creating skipped targets in `d3` changes the LookupLog digest, while
        //    keeping every unopened target out of content inputs!
        let d3_x = s.write("d3/x.h", b"#error MUST_NOT_OPEN_X\n");
        let (log_x, skipped_x, consulted_x, loaded_x) = run_once(true);
        let hash_x = digest(&log_x);
        assert_ne!(hash_x, hash_base, "{compat}: creating x.h must change LookupLog digest");
        assert!(log0.first_difference(&log_x).is_some());
        assert!(consulted_x.is_empty(), "{compat}: skipped x.h leaked into consulted");
        assert_eq!(loaded_x, loaded0, "{compat}: skipped x.h must not enter loaded content inputs");
        let (_, x_info) = skipped_x.iter().find(|(w, _)| w == "\"x.h\"").expect("x.h row");
        let x_info = x_info.as_ref().expect("x.h resolved");
        assert!(x_info.name.ends_with("d3/x.h"), "{}", x_info.name);
        assert!(!x_info.is_loaded, "{compat}: x.h must not be loaded");
        assert_eq!(x_info.origin, FileOrigin::Identified);
        assert!(!x_info.has_bytes, "{compat}: x.h must have zero original bytes");
        assert!(!x_info.entered, "{compat}: x.h must not be entered");

        // Also test angled `<y.h>` and `#include_next "chain.h"` appearing in `d3`.
        let d3_y = s.write("d3/y.h", b"#error MUST_NOT_OPEN_Y\n");
        let d3_chain = s.write("d3/chain.h", b"#error MUST_NOT_OPEN_CHAIN\n");
        let (log_all_d3, skipped_d3, consulted_d3, loaded_d3) = run_once(true);
        let hash_all_d3 = digest(&log_all_d3);
        assert_ne!(
            hash_all_d3, hash_x,
            "{compat}: creating <y.h> / next chain.h must change digest"
        );
        assert!(consulted_d3.is_empty());
        assert_eq!(
            loaded_d3, loaded0,
            "{compat}: unopened skipped targets must stay out of loaded"
        );
        for (w, info) in &skipped_d3 {
            let info = info.as_ref().unwrap_or_else(|| panic!("{compat}: {w} should resolve"));
            assert!(
                !info.is_loaded
                    && !info.has_bytes
                    && !info.entered
                    && info.origin == FileOrigin::Identified
            );
        }

        // 4. Higher-precedence `d2` adding shadowing `x.h` and `chain.h` changes the digest.
        let d2_x = s.write("d2/x.h", b"#error SHADOW_X\n");
        let (log_shadow_x, _, _, loaded_shadow_x) = run_once(true);
        let hash_shadow_x = digest(&log_shadow_x);
        assert_ne!(hash_shadow_x, hash_all_d3, "{compat}: shadowing x.h in d2 must change digest");
        assert_eq!(loaded_shadow_x, loaded0);

        let d2_chain = s.write("d2/chain.h", b"#error SHADOW_CHAIN\n");
        let (log_shadow_chain, _, _, _) = run_once(true);
        let hash_shadow_chain = digest(&log_shadow_chain);
        assert_ne!(
            hash_shadow_chain, hash_shadow_x,
            "{compat}: shadowing #include_next chain.h in d2 must change digest"
        );

        // 5. Removing lower-precedence `d3/x.h` behind winning `d2/x.h` does NOT change digest.
        std::fs::remove_file(&d3_x).unwrap();
        let (log_rm_shadowed, _, _, _) = run_once(true);
        assert_eq!(
            digest(&log_rm_shadowed),
            hash_shadow_chain,
            "{compat}: removing shadowed d3/x.h behind d2/x.h must not change digest"
        );

        // 6. Removing winning targets restores the original baseline digest.
        std::fs::remove_file(&d2_x).unwrap();
        std::fs::remove_file(&d2_chain).unwrap();
        std::fs::remove_file(&d3_y).unwrap();
        std::fs::remove_file(&d3_chain).unwrap();
        let (log_back, _, _, _) = run_once(true);
        assert_eq!(
            digest(&log_back),
            hash_base,
            "{compat}: removing all targets must restore digest"
        );
        assert_eq!(log0.first_difference(&log_back), None);
    }
}

/// WP-5610: an ill-formed function template that argument-dependent lookup
/// finds is no candidate, and passing it over does not mark the function
/// ordinary lookup found, a candidate before it, as found by
/// argument-dependent lookup (nor, for `!=`, as rewritten from the
/// template's `==`). At compat level 19, where templates are not deferred,
/// the dump had ` adl` on the call and a `CXXRewrittenBinaryOperator`. The
/// one diagnostic is clang's; no conformance test can hold the dump of a
/// program with an error.
#[test]
fn invalid_template_passed_over_leaves_the_candidate_before_it() {
    let s = Scratch::new("invalid-template-dump");
    let kilnpp = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let programs: [(&str, &str, &str); 3] = [
        (
            "call.cpp",
            "struct I;\nnamespace n { struct M {}; template <class T> I f(T, char*) { throw 0; } }\n\
             int f(n::M, int);\nint k = f(n::M{}, 1);\n",
            "`-CallExpr 'int'",
        ),
        (
            "oper.cpp",
            "struct I;\n\
             namespace n { struct M {}; template <class T> I operator+(T, char*) { throw 0; } }\n\
             int operator+(n::M, long);\nint k = n::M{} + 1;\n",
            "`-CXXOperatorCallExpr 'int' '+'",
        ),
        (
            "rewritten.cpp",
            "struct I;\nstruct M { int operator!=(long) const;\n\
             template <class T> I operator==(T*) const { throw 0; } };\nint k = M{} != 1;\n",
            "`-CXXOperatorCallExpr 'int' '!='",
        ),
    ];
    for (name, text, call) in programs {
        let file = s.write(name, text.as_bytes());
        for level in ["19", "22"] {
            let out = Command::new(&kilnpp)
                .args([
                    "-std=c++20",
                    "--target=x86_64-unknown-linux-gnu",
                    &format!("-fclang-compat={level}"),
                    "-fsyntax-only",
                    "-fdump-ast",
                    &file,
                ])
                .output()
                .expect("run kiln++");
            let (dump, err) =
                (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            let errors: Vec<&str> = err.lines().filter(|l| l.contains(" error: ")).collect();
            assert!(!out.status.success(), "{name} at {level}: accepted");
            assert!(
                matches!(errors[..], [e] if e.ends_with("incomplete result type 'I' in function definition")),
                "{name} at {level}:\n{err}"
            );
            let k = dump.split_once("k 'int'").map_or("", |(_, k)| k);
            assert!(k.lines().any(|l| l.trim_start() == call), "{name} at {level}:\n{dump}");
            assert!(!k.contains("CXXRewrittenBinaryOperator"), "{name} at {level}:\n{dump}");
        }
    }
}
