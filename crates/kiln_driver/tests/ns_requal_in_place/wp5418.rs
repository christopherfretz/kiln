//! WP-5418 (c): a whole-root rename session (every opening of `lib` moves
//! to `acme`) renames a namespace header written in a macro body that
//! opens namespaces, at its one written site, and names that `#define`
//! (`RenamedHeader::definition`) so a client can require the same
//! definition in every unit ([cpp.replace], [namespace.def]).

use kiln_driver::{LandingReason, MacroDefinitionWitness, RenamedHeader};
use kiln_source::hash::content_hash;

use super::member::clang;
use super::*;

const NS_MACROS: &str = "#define NS_BEGIN namespace lib { namespace yaml {\n#define NS_END }}\n";

/// The witness a `#define` on the line holding byte `site` of `text` must
/// have, computed from the text alone; `None` when that line is not a
/// `#define` (file or argument text).
pub(super) fn expected(path: &Path, text: &str, site: usize) -> Option<MacroDefinitionWitness> {
    let start = text[..site].rfind('\n').map_or(0, |n| n + 1);
    let end = text[site..].find('\n').map_or(text.len(), |n| site + n);
    if !text[start..].starts_with("#define ") {
        return None;
    }
    let name = start + "#define ".len();
    Some(MacroDefinitionWitness {
        path: std::fs::canonicalize(path).unwrap(),
        file_len: u32::try_from(text.len()).unwrap(),
        file_hash: content_hash(text.as_bytes()),
        define_offset: u32::try_from(start).unwrap(),
        name_offset: u32::try_from(name).unwrap(),
        content_id: content_hash(&text.as_bytes()[name..end]),
    })
}

fn lib_openings(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    let lib = fe.interner.intern("lib");
    fe.ast
        .namespace_defs()
        .filter(|d| {
            d.parent == fe.ast.tu && fe.ast.decls.get(d.decl).name().as_ident() == Some(lib)
        })
        .map(|d| d.decl)
        .collect()
}

fn whole_root<'a>(fe: &'a FrontEnd<'_, '_>) -> Result<RequalSession<'a, 'static>, RequalReason> {
    RequalSession::with_retained_openings(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &lib_openings(fe),
        fe.interner.intern("acme"),
        &[],
    )
}

/// The renamed headers of one unit, after checking that they share the
/// one site at byte `offset` of `lookup.h`, which certifies `copies`.
fn headers(fe: &FrontEnd<'_, '_>, offset: usize, copies: usize) -> Vec<RenamedHeader> {
    let session = whole_root(fe).unwrap();
    let headers = session.renamed_headers().to_vec();
    assert_eq!(headers.len(), lib_openings(fe).len());
    for header in &headers {
        let (file, at) = fe.sm.offset_of(header.site).unwrap();
        assert!(fe.sm.file_name(file).ends_with("lookup.h"));
        assert_eq!(at as usize, offset);
        assert_eq!(session.header_site(header.site), Ok(copies));
    }
    headers
}

/// `NS_BEGIN`/`NS_END` used in the header and twice in the main file: one
/// edit of `lib` in the `#define`, certified for all three copies, and two
/// units including the header give equal witnesses.
#[test]
fn ns_begin_end_bodies_rename_at_their_definition() {
    let header = format!("{NS_MACROS}NS_BEGIN struct A {{ int v = 1; }}; NS_END\n");
    let main = "#include \"lookup.h\"\n\
                NS_BEGIN struct B { int v = 2; }; NS_END\n\
                NS_BEGIN inline int f() { return A{}.v + B{}.v; } NS_END\n";
    let other = "#include \"lookup.h\"\nNS_BEGIN inline int g() { return A{}.v; } NS_END\n";
    let site = header.find("lib").unwrap();
    for compat in ["19", "22"] {
        let sources = Sources::new(&header, main);
        let want = expected(&sources.0.join("lookup.h"), &header, site);
        assert!(want.is_some());
        let mut first = Vec::new();
        sources.check(compat, |fe| {
            first = headers(fe, site, 3);
            assert_eq!(first.len(), 3);
            for h in &first {
                assert_eq!(h.definition, want);
            }
        });
        // A second unit: another main file including the same header.
        std::fs::write(sources.0.join("main.cpp"), other).unwrap();
        sources.check(compat, |fe| {
            let second = headers(fe, site, 2);
            // Another unit, other openings: the same definition.
            assert_eq!(second[0].definition, first[0].definition);
        });
        std::fs::write(sources.0.join("main.cpp"), main).unwrap();
        let mut edited = header.clone();
        edited.replace_range(site..site + "lib".len(), "acme");
        std::fs::write(sources.0.join("lookup.h"), &edited).unwrap();
        clang(
            &sources,
            compat,
            &format!("{main}int main() {{ return acme::yaml::f() - 3; }}\n"),
            None,
        );
    }
}

/// The one-site begin/end pair: one expansion, one certified copy.
#[test]
fn a_one_site_begin_end_pair_renames_at_its_definition() {
    let header = "#define DEMANGLE_NAMESPACE_BEGIN namespace lib { namespace itanium_demangle {\n\
                  #define DEMANGLE_NAMESPACE_END } }\n";
    let main = "#include \"lookup.h\"\nDEMANGLE_NAMESPACE_BEGIN\n\
                struct Node { int k = 3; };\nDEMANGLE_NAMESPACE_END\n";
    let site = header.find("lib").unwrap();
    for compat in ["19", "22"] {
        let sources = Sources::new(header, main);
        sources.check(compat, |fe| {
            let [h] = &headers(fe, site, 1)[..] else { panic!() };
            assert_eq!(h.definition, expected(&sources.0.join("lookup.h"), header, site));
            assert!(h.definition.is_some());
        });
        let edited = header.replacen("lib", "acme", 1);
        std::fs::write(sources.0.join("lookup.h"), edited).unwrap();
        clang(
            &sources,
            compat,
            &format!("{main}int main() {{ return acme::itanium_demangle::Node{{}}.k - 3; }}\n"),
            None,
        );
    }
}

/// Negative twin: an expansion outside the renamed root opens
/// `other::lib`, which the edit would also rename.
#[test]
fn a_namespace_body_expanded_outside_the_root_refuses() {
    let main = "#include \"lookup.h\"\nNS_BEGIN struct B { int v = 2; }; NS_END\n\
                namespace other { NS_BEGIN int f(); NS_END }\n";
    for compat in ["19", "22"] {
        Sources::new(NS_MACROS, main).check(compat, |fe| {
            assert_eq!(
                whole_root(fe).unwrap_err(),
                RequalReason::Landing(LandingReason::LandingDiffers)
            );
        });
    }
}

/// A header name written in argument text has no definition witness.
#[test]
fn an_argument_header_site_has_no_witness() {
    let header = "#define BEGIN(n) namespace n { namespace yaml {\n#define END }}\n\
                  BEGIN(lib) int a = 1; END\n";
    let site = header.rfind("lib").unwrap();
    for compat in ["19", "22"] {
        Sources::new(header, "#include \"lookup.h\"\n").check(compat, |fe| {
            let [h] = &headers(fe, site, 1)[..] else { panic!() };
            assert_eq!(h.definition, None);
        });
    }
}

/// Negative twin: a `-D` definition has no file position: no witness, and
/// the header rename refuses.
#[test]
fn a_command_line_namespace_body_refuses() {
    let main = "NS_BEGIN int a = 1; }}\n";
    for compat in ["19", "22"] {
        Sources::new("", main).check_with_args(
            compat,
            &["-std=c++20", "-DNS_BEGIN=namespace lib { namespace yaml {"],
            |fe| {
                assert_eq!(
                    whole_root(fe).unwrap_err(),
                    RequalReason::Landing(LandingReason::Unrecorded)
                );
            },
        );
    }
}
