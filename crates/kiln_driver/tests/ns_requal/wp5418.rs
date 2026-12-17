//! WP-5418: macro bodies across units (KM-3, spec/ast.md "Placement
//! certificates"). A certificate names the `#define` whose replacement
//! list holds the edited bytes (`MacroDefinitionWitness`), a namespace
//! prefix row of a using-declaration certifies as its member step
//! ([namespace.udecl]), and a plain body qualifier before a pasted
//! declarator-id certifies at its written prefix ([cpp.concat]).

use std::process::Command;

use kiln_driver::{
    LandingReason, OpeningWrapSegment, PlacementCertificate, SplitSide, placement_certificate,
    projected_respell_target, respell_admissible_projected,
};

use super::*;
use crate::macro_witness::expected;

const DECLS: &str = "namespace lib { namespace Detail { struct E {}; \
                     inline E operator&(E, E) { return {}; } \
                     inline E operator|(E, E) { return {}; } } }\n";
const ENABLE: &str =
    "#define ENABLE_IN_NS using ::lib::Detail::operator&; using ::lib::Detail::operator|;\n";
const USES: &str = "#include \"h.h\"\n\
                    namespace lib { namespace a { ENABLE_IN_NS } }\n\
                    namespace lib { namespace b { ENABLE_IN_NS } }\n\
                    namespace other { ENABLE_IN_NS }\n";

/// One translation unit `main` with `extra` arguments before it.
fn unit<T: Send>(
    main: &Path,
    extra: &[String],
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let mut args = vec![
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
    ];
    args.extend(extra.iter().cloned());
    args.push(main.to_str().unwrap().to_owned());
    let report = run_front_end("kiln++", &args, options(), check).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.expect("no translation unit")
}

/// Rows whose first token is spelled at byte `offset` of the file named
/// `file`, in received order.
fn spelled_in(fe: &FrontEnd<'_, '_>, file: &str, offset: usize) -> Vec<(WrittenRefId, RefRole)> {
    let offset = u32::try_from(offset).unwrap();
    let mut rows: Vec<_> = fe
        .ast
        .written_refs
        .iter()
        .filter(|(_, r)| {
            !r.range.lo.is_file()
                && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)).is_some_and(|(f, o)| {
                    o == offset && Path::new(fe.sm.file_name(f)).file_name().unwrap() == file
                })
        })
        .map(|(id, r)| (r.range.lo, id, r.role))
        .collect();
    rows.sort_unstable_by_key(|&(lo, id, _)| (lo, id));
    rows.into_iter().map(|(_, id, role)| (id, role)).collect()
}

/// The first received row of `role` spelled at `offset` of `file`.
fn first(fe: &FrontEnd<'_, '_>, file: &str, offset: usize, role: RefRole) -> WrittenRefId {
    spelled_in(fe, file, offset)
        .into_iter()
        .find_map(|(id, r)| (r == role).then_some(id))
        .unwrap_or_else(|| panic!("no {role:?} row at {file}:{offset}"))
}

/// The renaming session of every `lib` opening to `acme`.
fn whole_root<'a>(fe: &'a FrontEnd<'_, '_>) -> Result<RequalSession<'a, 'static>, RequalReason> {
    let lib = ns(fe.ast, &["lib"]);
    let openings: Vec<_> = fe
        .ast
        .namespace_defs()
        .filter(|d| d.parent == fe.ast.tu && fe.ast.primary_context(d.decl) == lib)
        .map(|d| d.decl)
        .collect();
    RequalSession::with_retained_openings(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &openings,
        fe.ast.symbols().intern("acme"),
        &[],
    )
}

/// The projected `acme` and `acme::Detail` of a whole-root session, from
/// the owner of a row naming a member of `Detail`.
fn acme(session: &RequalSession<'_, '_>, row: WrittenRefId) -> (NsRef, NsRef) {
    let detail = session.projected_ref_owner(row).unwrap();
    (session.projected_namespace(detail).unwrap().parent.unwrap(), detail)
}

/// The certificate for replacing `::lib::` in the first `using` of
/// `ENABLE_IN_NS`, asked on the `lib` prefix row as a client does.
fn lib_certificate(
    fe: &FrontEnd<'_, '_>,
    file: &str,
    text: &str,
    rooted: bool,
) -> Result<PlacementCertificate, RequalReason> {
    let session = whole_root(fe)?;
    let at = text.find("lib::Detail::operator&").unwrap();
    let lib = first(fe, file, at, RefRole::Nns);
    let (acme, _) = acme(&session, lib);
    placement_certificate(&session, lib, 1, acme, rooted)
}

/// `placement_certificate` and `respell_admissible` on one query: they
/// must give the same answer, down to the refusal reason.
fn agree(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
) -> Result<(), RequalReason> {
    let cert = placement_certificate(session, row, replaced, target, rooted)
        .and_then(|cert| cert.admissible());
    let respell = respell_admissible(session, row, replaced, target, rooted).map(|_| ());
    assert_eq!(cert, respell, "certificate and spelling query disagree on {row:?}");
    respell
}

fn compiles(dir: &Scratch, compat: u8, name: &str, files: &[(&str, &str)]) {
    for &(file, text) in files {
        dir.write(file, text);
    }
    let main = dir.0.join(name);
    let compiler = format!("clang++-{compat}");
    let output =
        match Command::new(&compiler).arg("-std=c++20").arg("-fsyntax-only").arg(&main).output() {
            Ok(output) => output,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => panic!("{compiler}: {e}"),
        };
    assert!(
        output.status.success(),
        "{compiler}: {}\n{files:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// (b) The client's repro: a using-declaration body expanded in two
/// namespaces of the renamed root and outside it. The `lib` prefix row,
/// the `Detail` prefix row and the using-declaration row itself give one
/// certificate for one edit ([namespace.udecl]/1: the nested-name-specifier
/// names the same namespace at every landing when rooted).
#[test]
fn using_declaration_prefix_rows_certify_every_expansion() {
    let header = format!("{DECLS}{ENABLE}");
    for compat in [19, 22] {
        let dir = Scratch::new();
        dir.write("h.h", &header);
        let main = dir.write("main.cpp", USES);
        let edited = unit(&main, &[], compat, |fe| {
            let session = whole_root(fe).unwrap();
            let mut edits = Vec::new();
            for needle in ["lib::Detail::operator&", "lib::Detail::operator|"] {
                let at = header.find(needle).unwrap();
                let lib = first(fe, "h.h", at, RefRole::Nns);
                let detail = first(fe, "h.h", at + "lib::".len(), RefRole::Nns);
                let using = first(fe, "h.h", at + "lib::Detail::".len(), RefRole::UsingDecl);
                assert_ne!(lib, using);
                let (acme, acme_detail) = acme(&session, using);
                for rooted in [false, true] {
                    let cert = placement_certificate(&session, lib, 1, acme, rooted).unwrap();
                    assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
                    assert_eq!(cert.landings.len(), 3, "{cert:?}");
                    assert_eq!(
                        cert.definition,
                        expected(&dir.0.join("h.h"), &header, cert.site.lo as usize)
                    );
                    assert!(cert.definition.is_some());
                    let site = &header[cert.site.lo as usize..cert.site.hi as usize];
                    assert_eq!(site, "::lib::Detail");
                    // The prefix rows certify as the row they qualify.
                    assert_eq!(
                        placement_certificate(&session, detail, 1, acme, rooted),
                        Ok(cert.clone())
                    );
                    assert_eq!(
                        placement_certificate(&session, using, 1, acme, rooted),
                        Ok(cert.clone())
                    );
                    // The certificate agrees with the spelling query.
                    for row in [lib, detail, using] {
                        assert_eq!(agree(&session, row, 1, acme, rooted), Ok(()));
                    }
                    let path = respell_admissible(&session, lib, 1, acme, rooted).unwrap();
                    let spelled = spell(fe.ast, &path, rooted);
                    assert_eq!(spelled, if rooted { "::acme::" } else { "acme::" });
                    // Replacing both components, on the using-declaration row.
                    let both =
                        placement_certificate(&session, using, 2, acme_detail, rooted).unwrap();
                    assert_eq!(both.admissible(), Ok(()), "{both:?}");
                    assert_eq!(both.landings.len(), 3);
                    assert_eq!(both.definition, cert.definition);
                    if rooted {
                        edits.push((cert.site.lo as usize..cert.site.hi as usize, spelled));
                    }
                }
            }
            let mut text = header.clone();
            for (range, spelled) in edits.into_iter().rev() {
                text.replace_range(range, &format!("{spelled}Detail"));
            }
            text.replace("namespace lib", "namespace acme")
        });
        let main = USES.replace("namespace lib", "namespace acme")
            + "int use() { acme::Detail::E e; (void)(e & e); (void)(e | e); return 0; }\n";
        compiles(&dir, compat, "main.cpp", &[("h.h", &edited), ("main.cpp", &main)]);
    }
}

/// (b) negative twin: an unrooted `Detail::` names `lib::Detail` at one
/// landing and `lib::a::Detail` at the other, so the copies have
/// different targets and the certificate refuses.
#[test]
fn using_declaration_copies_with_different_targets_refuse() {
    let src = "namespace lib { namespace Detail { struct E {}; inline E operator&(E, E) { return {}; } } }\n\
               #define ENABLE using Detail::operator&;\n\
               namespace lib { ENABLE }\n\
               namespace lib { namespace a { namespace Detail { struct E {}; \
               inline E operator&(E, E) { return {}; } } ENABLE } }\n";
    for compat in [19, 22] {
        let dir = Scratch::new();
        let main = dir.write("main.cpp", src);
        unit(&main, &[], compat, |fe| {
            let session = whole_root(fe).unwrap();
            let at = src.find("Detail::operator&;").unwrap();
            let detail = first(fe, "main.cpp", at, RefRole::Nns);
            let using = first(fe, "main.cpp", at + "Detail::".len(), RefRole::UsingDecl);
            let (acme, _) = acme(&session, using);
            for rooted in [false, true] {
                // Insert `acme::` before `Detail`: right for the first
                // copy, a different namespace for the second.
                let cert = placement_certificate(&session, detail, 0, acme, rooted).unwrap();
                assert_eq!(cert.landings.len(), 2, "{cert:?}");
                assert!(cert.admissible().is_err(), "{cert:?}");
                assert_eq!(cert.landings[0].verdict, Ok(()), "{cert:?}");
                assert_eq!(cert.landings[1].verdict, Err(RequalReason::QualifierUnstable));
                // The spelling query refuses for the same reason, on both rows.
                for row in [detail, using] {
                    assert_eq!(
                        agree(&session, row, 0, acme, rooted),
                        Err(RequalReason::QualifierUnstable)
                    );
                }
            }
        });
    }
}

/// (b) negative twin: an unrooted `acme::` finds a local `acme` in one
/// expansion's scope ([basic.lookup.qual]); rooted it does not.
#[test]
fn using_declaration_copy_where_the_new_name_finds_something_else_refuses() {
    let header = format!("{DECLS}{ENABLE}");
    let uses = "#include \"h.h\"\n\
                namespace lib { namespace a { ENABLE_IN_NS } }\n\
                namespace lib { namespace c { namespace acme {} ENABLE_IN_NS } }\n";
    for compat in [19, 22] {
        let dir = Scratch::new();
        dir.write("h.h", &header);
        let main = dir.write("main.cpp", uses);
        unit(&main, &[], compat, |fe| {
            let unrooted = lib_certificate(fe, "h.h", &header, false).unwrap();
            assert_eq!(unrooted.landings.len(), 2);
            assert_eq!(unrooted.landings[0].verdict, Ok(()));
            assert_eq!(unrooted.landings[1].verdict, Err(RequalReason::QualifierUnstable));
            let rooted = lib_certificate(fe, "h.h", &header, true).unwrap();
            assert_eq!(rooted.admissible(), Ok(()), "{rooted:?}");
            // The spelling query agrees on the reason, on every row.
            let session = whole_root(fe).unwrap();
            let at = header.find("lib::Detail::operator&").unwrap();
            let lib = first(fe, "h.h", at, RefRole::Nns);
            let (acme, _) = acme(&session, lib);
            for row in [
                lib,
                first(fe, "h.h", at + "lib::".len(), RefRole::Nns),
                first(fe, "h.h", at + "lib::Detail::".len(), RefRole::UsingDecl),
            ] {
                assert_eq!(
                    agree(&session, row, 1, acme, false),
                    Err(RequalReason::QualifierUnstable)
                );
                assert_eq!(agree(&session, row, 1, acme, true), Ok(()));
            }
        });
    }
}

/// (a) Two units including one header agree; a header changed between
/// the units (one token added), the same text at another offset and the
/// same text in another file all give unequal witnesses.
#[test]
fn witnesses_compare_definitions_across_units() {
    let header = format!("{DECLS}{ENABLE}");
    for compat in [19, 22] {
        let dir = Scratch::new();
        let path = dir.write("h.h", &header);
        let a = dir.write("a.cpp", USES);
        let b = dir.write("b.cpp", &USES.replace("namespace other", "namespace another"));
        let witness = |main: &Path, text: &str| {
            unit(main, &[], compat, |fe| {
                let cert = lib_certificate(fe, "h.h", text, true).unwrap();
                assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
                cert.definition.unwrap()
            })
        };
        let same = witness(&a, &header);
        assert_eq!(
            Some(same.clone()),
            expected(&path, &header, header.find("lib::Detail").unwrap())
        );
        assert_eq!(witness(&b, &header), same);

        // One token more in the definition (same file, same offsets).
        let changed = header.replace("operator|;\n", "operator|;;\n");
        dir.write("h.h", &changed);
        let other = witness(&b, &changed);
        assert_ne!(other, same);
        assert_eq!(
            (other.define_offset, other.name_offset),
            (same.define_offset, same.name_offset)
        );
        assert_ne!(other.content_id, same.content_id);

        // The same definition text one line lower.
        let moved = format!("\n{header}");
        dir.write("h.h", &moved);
        let other = witness(&b, &moved);
        assert_ne!(other, same);
        assert_eq!(other.content_id, same.content_id);
        assert_eq!(other.define_offset, same.define_offset + 1);

        // The same file contents in another directory.
        dir.write("h.h", &header);
        let sub = Scratch::new();
        sub.write("h.h", &header);
        let c = sub.write("c.cpp", USES);
        let other = witness(&c, &header);
        assert_ne!(other, same);
        assert_eq!(
            (other.file_hash, other.define_offset, other.content_id),
            (same.file_hash, same.define_offset, same.content_id)
        );
    }
}

/// (a) "Same file" is the file as `#pragma once` sees it: one header
/// reached through `-I dir`, `-I dir/../dir` and a symlinked directory
/// gives equal witnesses.
#[test]
fn witnesses_use_the_canonical_file() {
    let header = format!("{DECLS}{ENABLE}");
    let uses = USES.replace("\"h.h\"", "<h.h>");
    for compat in [19, 22] {
        let dir = Scratch::new();
        std::fs::create_dir_all(dir.0.join("inc")).unwrap();
        dir.write("inc/h.h", &header);
        let main = dir.write("main.cpp", &uses);
        let mut spellings = vec![dir.0.join("inc"), dir.0.join("inc/../inc")];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.0.join("inc"), dir.0.join("link")).unwrap();
            spellings.push(dir.0.join("link"));
        }
        let witnesses: Vec<_> = spellings
            .iter()
            .map(|inc| {
                let flag = format!("-I{}", inc.display());
                unit(&main, &[flag], compat, |fe| {
                    let cert = lib_certificate(fe, "h.h", &header, true).unwrap();
                    let opened = fe.sm.file_name(cert.site.file).to_owned();
                    assert!(opened.starts_with(inc.to_str().unwrap()), "{opened}");
                    cert.definition.unwrap()
                })
            })
            .collect();
        let want = expected(&dir.0.join("inc/h.h"), &header, header.find("lib::Detail").unwrap());
        for w in &witnesses {
            assert_eq!(Some(w), want.as_ref());
        }
    }
}

/// (a) An `#undef` and a redefinition in one unit: each `#define` is its
/// own site, with its own landings and a witness at its own offset.
#[test]
fn a_redefinition_after_undef_is_another_definition() {
    let def = "#define ENABLE_IN_NS using ::lib::Detail::operator&;\n";
    let src = format!(
        "{DECLS}{def}namespace lib {{ namespace a {{ ENABLE_IN_NS }} }}\n\
         #undef ENABLE_IN_NS\n{def}namespace lib {{ namespace b {{ ENABLE_IN_NS }} }}\n"
    );
    for compat in [19, 22] {
        let dir = Scratch::new();
        let main = dir.write("main.cpp", &src);
        unit(&main, &[], compat, |fe| {
            let session = whole_root(fe).unwrap();
            let certs: Vec<_> = src
                .match_indices("lib::Detail::operator&")
                .map(|(at, _)| {
                    let lib = first(fe, "main.cpp", at, RefRole::Nns);
                    let (acme, _) = acme(&session, lib);
                    let cert = placement_certificate(&session, lib, 1, acme, true).unwrap();
                    assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
                    assert_eq!(cert.landings.len(), 1, "{cert:?}");
                    assert_eq!(cert.definition, expected(&main, &src, at));
                    cert
                })
                .collect();
            let [one, two] = &certs[..] else { panic!("{certs:?}") };
            assert_ne!(one.landings[0].at, two.landings[0].at);
            let (w1, w2) = (one.definition.clone().unwrap(), two.definition.clone().unwrap());
            assert_ne!(w1, w2);
            assert_eq!(w1.content_id, w2.content_id);
            assert!(w1.define_offset < w2.define_offset);
        });
    }
}

/// (a) A site in argument text has no definition witness.
#[test]
fn an_argument_site_has_no_witness() {
    let src = format!(
        "{DECLS}#define WRAP(...) __VA_ARGS__\n\
         namespace lib {{ namespace a {{ WRAP(using ::lib::Detail::operator&;) }} }}\n"
    );
    for compat in [19, 22] {
        let dir = Scratch::new();
        let main = dir.write("main.cpp", &src);
        unit(&main, &[], compat, |fe| {
            let cert = lib_certificate(fe, "main.cpp", &src, true).unwrap();
            assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
            assert!(matches!(cert.site.place, kiln_pp::Place::Arg { .. }), "{cert:?}");
            assert_eq!(cert.definition, None);
        });
    }
}

/// (a) negative twin: a `-D` definition has no file position, so no
/// witness and no certificate.
#[test]
fn a_command_line_definition_refuses() {
    let src = format!("{DECLS}namespace lib {{ namespace a {{ ENABLE_IN_NS }} }}\n");
    for compat in [19, 22] {
        let dir = Scratch::new();
        let main = dir.write("main.cpp", &src);
        let define = "-DENABLE_IN_NS=using ::lib::Detail::operator&;".to_owned();
        unit(&main, &[define], compat, |fe| {
            let session = whole_root(fe).unwrap();
            let using = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::UsingDecl && !r.range.lo.is_file()).then_some(id)
                })
                .unwrap();
            let (_, acme_detail) = acme(&session, using);
            let cert = placement_certificate(&session, using, 2, acme_detail, true);
            assert_eq!(cert, Err(RequalReason::Landing(LandingReason::Unrecorded)));
        });
    }
}

/// (a) negative twin: a record restored from a PCH that did not carry it
/// gives `Restored`, never a witness (a truncated record is refused by
/// the same record check, as `Unrecorded`).
#[test]
fn a_restored_record_refuses_before_any_witness() {
    let src = format!("{DECLS}{ENABLE}namespace lib {{ namespace a {{ ENABLE_IN_NS }} }}\n");
    for compat in [19, 22] {
        let dir = Scratch::new();
        let main = dir.write("main.cpp", &src);
        unit(&main, &[], compat, |fe| {
            let at = src.find("lib::Detail::operator&").unwrap();
            let using = first(fe, "main.cpp", at + "lib::Detail::".len(), RefRole::UsingDecl);
            let detail = NsRef::Real(ns(fe.ast, &["lib", "Detail"]));
            let live =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let cert = placement_certificate(&live, using, 2, detail, true).unwrap();
            assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
            assert_eq!(cert.definition, expected(&main, &src, at));

            let mut opts = kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20);
            opts.pp_record = true;
            let diags = kiln_diag::DiagEngine::new(
                fe.sm,
                &kiln_diag::DiagOptions::default(),
                kiln_diag::MemorySink::new(),
            );
            let mut pp = kiln_pp::Preprocessor::new(fe.sm, &diags, fe.ast.symbols(), opts);
            let bytes: Vec<u8> = Vec::new();
            let mut r = kiln_snap::Reader::new(&bytes);
            assert_eq!(pp.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::NotCarried);
            let record = pp.record().unwrap();
            let restored = RequalSession::new(fe.ast, fe.sm, record, &NsCounterfactual::NONE);
            assert_eq!(
                placement_certificate(&restored, using, 2, detail, true),
                Err(RequalReason::Landing(LandingReason::Restored))
            );
        });
    }
}

const INIT_PASS: &str = "namespace lib { void initializeFooPass(int); void initializeBarPass(int); }\n\
                         #define INIT_PASS(name) void lib::initialize##name##Pass(int) {}\n";

/// (d) `lib` is a plain replacement-list token before `::` and a declarator-id
/// made by `##` ([cpp.concat]). KM-3 certifies replacing `lib::` at its
/// written bytes, leaving the paste, on the declarator row and on the
/// `lib` prefix row alike. Pinned to that behaviour only.
#[test]
fn init_pass_qualifier_before_a_pasted_declarator_is_certified() {
    let src = format!("{INIT_PASS}INIT_PASS(Foo)\nINIT_PASS(Bar)\n");
    for compat in [19, 22] {
        let dir = Scratch::new();
        let main = dir.write("main.cpp", &src);
        let edited = unit(&main, &[], compat, |fe| {
            let session = whole_root(fe).unwrap();
            let at = src.find("lib::initialize").unwrap();
            let lib = first(fe, "main.cpp", at, RefRole::Nns);
            let decl = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::Redecl
                        && r.qualifier.link() == kiln_ast::written_refs::QualLink::Entry(lib))
                    .then_some(id)
                })
                .unwrap();
            let target = session.projected_ref_owner(decl).unwrap();
            let mut edited = String::new();
            for rooted in [false, true] {
                let cert = placement_certificate(&session, decl, 1, target, rooted).unwrap();
                assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
                assert_eq!(cert.landings.len(), 2, "{cert:?}");
                assert_eq!(&src[cert.site.lo as usize..cert.site.hi as usize], "lib::");
                assert_eq!(cert.definition, expected(&main, &src, at));
                assert_eq!(
                    placement_certificate(&session, lib, 1, target, rooted),
                    Ok(cert.clone())
                );
                let path = respell_admissible(&session, decl, 1, target, rooted).unwrap();
                let spelled = spell(fe.ast, &path, rooted);
                let mut text = src.clone();
                text.replace_range(cert.site.lo as usize..cert.site.hi as usize, &spelled);
                edited = text.replace("namespace lib", "namespace acme");
            }
            edited
        });
        let edited = edited
            + "int use() { acme::initializeFooPass(1); acme::initializeBarPass(2); return 0; }\n";
        compiles(&dir, compat, "edited.cpp", &[("edited.cpp", &edited)]);
    }
}

/// (d) negative twin: a redefinition ties the two replacement lists
/// ([cpp.replace.general]/2).
#[test]
fn init_pass_with_a_redefinition_refuses() {
    let def = INIT_PASS.lines().nth(1).unwrap();
    let src = format!("{INIT_PASS}{def}\nINIT_PASS(Foo)\nINIT_PASS(Bar)\n");
    for compat in [19, 22] {
        let dir = Scratch::new();
        let main = dir.write("main.cpp", &src);
        unit(&main, &[], compat, |fe| {
            let session = whole_root(fe).unwrap();
            let at = src.rfind("lib::initialize").unwrap();
            let lib = first(fe, "main.cpp", at, RefRole::Nns);
            let target = session.projected_ref_owner(lib).unwrap();
            assert_eq!(
                placement_certificate(&session, lib, 1, target, true),
                Err(RequalReason::Landing(LandingReason::MacroRedefined))
            );
        });
    }
}

/// The using-declaration body expanded twice under `lib`, in a header that
/// declares `lib::Detail` and a main file whose `lib` opening is cut
/// between the two expansions.
/// `ENABLE_IN_NS` with one using-declaration, so one certified edit
/// rewrites the whole body.
const ENABLE_ONE: &str = "#define ENABLE_IN_NS using ::lib::Detail::operator&;\n";

const SPLIT_MAIN: &str = "#include \"h.h\"\n\
                          namespace lib { namespace a { ENABLE_IN_NS } /*cut*/ \
                          namespace b { ENABLE_IN_NS } }\n";

/// The rows of the first `using` of `ENABLE_IN_NS` in `h.h`: `lib`,
/// `Detail` and the using-declaration.
fn using_rows(fe: &FrontEnd<'_, '_>, header: &str) -> [WrittenRefId; 3] {
    let at = header.find("lib::Detail::operator&").unwrap();
    [
        first(fe, "h.h", at, RefRole::Nns),
        first(fe, "h.h", at + "lib::".len(), RefRole::Nns),
        first(fe, "h.h", at + "lib::Detail::".len(), RefRole::UsingDecl),
    ]
}

/// (b) An opening split (`with_split_segments`): the header's `lib`
/// opening moves whole and the main file's opening is cut, so one
/// expansion stays in `lib` and one moves to `acme`. Both need
/// `acme::Detail`, and every row of the name gives the one certificate the
/// spelling query agrees with.
#[test]
fn using_declaration_prefix_rows_certify_in_an_opening_split() {
    let header = format!("{DECLS}{ENABLE_ONE}");
    for compat in [19, 22] {
        let dir = Scratch::new();
        dir.write("h.h", &header);
        let main = dir.write("main.cpp", SPLIT_MAIN);
        let site = unit(&main, &[], compat, |fe| {
            let lib = ns(fe.ast, &["lib"]);
            let openings: Vec<_> = fe
                .ast
                .namespace_defs()
                .filter(|d| d.parent == fe.ast.tu && fe.ast.primary_context(d.decl) == lib)
                .map(|d| d.decl)
                .collect();
            let [in_header, in_main] = openings[..] else { panic!("{openings:?}") };
            let cut = fe.sm.loc(
                fe.main_file.unwrap(),
                u32::try_from(SPLIT_MAIN.find("/*cut*/").unwrap()).unwrap(),
            );
            let segment =
                |opening, start, end, side| OpeningWrapSegment { opening, start, end, side };
            let session = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &openings,
                &[
                    segment(in_header, None, None, SplitSide::Moved),
                    segment(in_main, None, Some(cut), SplitSide::Retained),
                    segment(in_main, Some(cut), None, SplitSide::Moved),
                ],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let [lib_row, detail_row, using_row] = using_rows(fe, &header);
            let (acme, acme_detail) = acme(&session, using_row);
            assert_eq!(
                session.projected_ref_owner(lib_row),
                session.projected_ref_owner(using_row)
            );
            let mut site = None;
            for rooted in [false, true] {
                let cert = placement_certificate(&session, lib_row, 1, acme, rooted).unwrap();
                assert_eq!(cert.admissible(), Ok(()), "{cert:?}");
                assert_eq!(cert.landings.len(), 2, "{cert:?}");
                assert_eq!(&header[cert.site.lo as usize..cert.site.hi as usize], "::lib::Detail");
                assert!(cert.definition.is_some());
                for row in [lib_row, detail_row, using_row] {
                    assert_eq!(
                        placement_certificate(&session, row, 1, acme, rooted),
                        Ok(cert.clone())
                    );
                    assert_eq!(agree(&session, row, 1, acme, rooted), Ok(()));
                }
                assert_eq!(agree(&session, using_row, 2, acme_detail, rooted), Ok(()));
                let path = respell_admissible(&session, lib_row, 1, acme, rooted).unwrap();
                assert_eq!(
                    spell(fe.ast, &path, rooted),
                    if rooted { "::acme::" } else { "acme::" }
                );
                site = Some(cert.site.lo as usize..cert.site.hi as usize);
            }
            site.unwrap()
        });
        let mut edited = header.clone();
        edited.replace_range(site, "::acme::Detail");
        let edited = edited.replace("namespace lib", "namespace acme");
        let main = SPLIT_MAIN.replace("/*cut*/", "} namespace acme {")
            + "int use() { acme::Detail::E e; (void)(e & e); return 0; }\n";
        compiles(&dir, compat, "main.cpp", &[("h.h", &edited), ("main.cpp", &main)]);
    }
}

/// (b) A non-split session (`RequalSession::new` with a counterfactual
/// rename of `lib` to `mason`): the macro-written prefix rows answer as
/// the using-declaration, so the certificate and the spelling query
/// certify on every row, and refuse for one shared reason where an
/// expansion finds a local `mason`.
#[test]
fn using_declaration_prefix_rows_certify_in_a_counterfactual_rename() {
    let header = format!("{DECLS}{ENABLE_ONE}");
    let uses = "#include \"h.h\"\n\
                namespace lib { namespace a { ENABLE_IN_NS } }\n\
                namespace lib { namespace b { ENABLE_IN_NS } }\n";
    let shadowed =
        format!("{uses}namespace lib {{ namespace c {{ namespace mason {{}} ENABLE_IN_NS }} }}\n");
    for compat in [19, 22] {
        for (main_text, copies) in [(uses.to_owned(), 2), (shadowed.clone(), 3)] {
            let dir = Scratch::new();
            dir.write("h.h", &header);
            let main = dir.write("main.cpp", &main_text);
            let edited = unit(&main, &[], compat, |fe| {
                let lib = ns(fe.ast, &["lib"]);
                let mason = [fe.ast.symbols().intern("mason")];
                let cf =
                    NsCounterfactual { rename_ns: &[(lib, &mason[..])], ..NsCounterfactual::NONE };
                let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
                let rows = using_rows(fe, &header);
                let detail = NsRef::Real(ns(fe.ast, &["lib", "Detail"]));
                let target = NsRef::Real(lib);
                assert_eq!(session.projected_ref_owner(rows[2]), Ok(detail));
                // Each prefix row's own target for its components is the
                // target the member takes for the same `replaced`.
                assert_eq!(projected_respell_target(&session, rows[0], 1), Ok(target));
                assert_eq!(projected_respell_target(&session, rows[1], 1), Ok(target));
                let mut edits = None;
                for rooted in [false, true] {
                    let cert = placement_certificate(&session, rows[0], 1, target, rooted).unwrap();
                    assert_eq!(cert.landings.len(), copies, "{cert:?}");
                    assert_eq!(
                        &header[cert.site.lo as usize..cert.site.hi as usize],
                        "::lib::Detail"
                    );
                    for row in rows {
                        assert_eq!(
                            placement_certificate(&session, row, 1, target, rooted),
                            Ok(cert.clone())
                        );
                    }
                    let shadow = copies == 3 && !rooted;
                    let want = if shadow { Err(RequalReason::QualifierUnstable) } else { Ok(()) };
                    for row in rows {
                        assert_eq!(agree(&session, row, 1, target, rooted), want);
                    }
                    for row in &rows[..2] {
                        assert_eq!(
                            respell_admissible_projected(&session, *row, 1, rooted).map(|_| ()),
                            want
                        );
                    }
                    assert_eq!(agree(&session, rows[2], 2, detail, rooted), want);
                    if shadow {
                        assert_eq!(cert.landings[2].verdict, Err(RequalReason::QualifierUnstable));
                    } else {
                        let path =
                            respell_admissible(&session, rows[0], 1, target, rooted).unwrap();
                        let spelled = spell(fe.ast, &path, rooted);
                        assert_eq!(spelled, if rooted { "::mason::" } else { "mason::" });
                        if rooted {
                            edits = Some(cert.site.lo as usize..cert.site.hi as usize);
                        }
                    }
                }
                edits.unwrap()
            });
            let mut text = header.clone();
            text.replace_range(edited, "::mason::Detail");
            let text = text.replace("namespace lib", "namespace mason");
            let main = main_text.replace("namespace lib", "namespace mason")
                + "int use() { mason::Detail::E e; (void)(e & e); return 0; }\n";
            compiles(&dir, compat, "main.cpp", &[("h.h", &text), ("main.cpp", &main)]);
        }
    }
}

/// (d) negative twin: an opening split that moves only the namespace
/// declaring `initializeFooPass`. Replacing `lib::` with `acme::` is right
/// for the `Foo` expansion and finds no `initializeBarPass` for the `Bar`
/// expansion, so the certificate, on the declarator and on the `lib` row,
/// and the spelling query refuse with `QualifierUnstable`.
#[test]
fn init_pass_in_a_partial_split_refuses() {
    let src = "namespace lib { void initializeFooPass(int); }\n\
               namespace lib { void initializeBarPass(int); }\n\
               #define INIT_PASS(name) void lib::initialize##name##Pass(int) {}\n\
               INIT_PASS(Foo)\nINIT_PASS(Bar)\n";
    for compat in [19, 22] {
        let dir = Scratch::new();
        let main = dir.write("main.cpp", src);
        unit(&main, &[], compat, |fe| {
            let lib = ns(fe.ast, &["lib"]);
            let openings: Vec<_> = fe
                .ast
                .namespace_defs()
                .filter(|d| d.parent == fe.ast.tu && fe.ast.primary_context(d.decl) == lib)
                .map(|d| d.decl)
                .collect();
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &openings[..1],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let at = src.find("lib::initialize").unwrap();
            let lib_row = first(fe, "main.cpp", at, RefRole::Nns);
            let decl = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::Redecl
                        && r.qualifier.link() == kiln_ast::written_refs::QualLink::Entry(lib_row))
                    .then_some(id)
                })
                .unwrap();
            let target = session.projected_ref_owner(decl).unwrap();
            assert_eq!(target, NsRef::New(0));
            for rooted in [false, true] {
                for row in [decl, lib_row] {
                    let cert = placement_certificate(&session, row, 1, target, rooted).unwrap();
                    assert_eq!(cert.admissible(), Err(RequalReason::QualifierUnstable));
                    let verdicts: Vec<_> =
                        cert.landings.iter().map(|l| l.verdict.clone()).collect();
                    assert_eq!(verdicts, [Ok(()), Err(RequalReason::QualifierUnstable)]);
                    assert_eq!(
                        respell_admissible(&session, row, 1, target, rooted),
                        Err(RequalReason::QualifierUnstable)
                    );
                    assert_eq!(
                        agree(&session, row, 1, target, rooted),
                        Err(RequalReason::QualifierUnstable)
                    );
                }
            }
        });
    }
}
