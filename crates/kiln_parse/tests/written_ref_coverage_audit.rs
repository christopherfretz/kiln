//! Conformance audit over `tests/conformance/written_refs/`
//! (`[lex.phases]`, `[cpp.replace]`, `[dcl.meaning.general]`; WP-4707):
//! for every namespace-member declaration with a valid file/expansion extent,
//! verifies that `WrittenRefCoverage::interval_rows_for` and
//! `WrittenRefCoverage::holder_rows_for` produce the same set of rows
//! (reporting any discrepancy by file, declaration, and row id).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ids::DeclId;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_ref_coverage::{LocSource, WrittenRefCoverage};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

fn cpp_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_file() && path.extension().is_some_and(|ext| ext == "cpp") {
            out.push(path);
        }
    }
    out.sort();
    out
}

fn is_standalone_written_refs_tu(src: &str) -> bool {
    let mut seen_non_comment = false;
    for line in src.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with("//") {
            if !seen_non_comment
                && (t.contains("RUN:") || t.contains("EXPECT-ERR"))
                && (t.contains("-I")
                    || t.contains("Inputs/")
                    || t.contains("-x c")
                    || t.contains("-fmodule")
                    || t.contains("-fprebuilt-module-path")
                    || t.contains("EXPECT-ERR")
                    || t.contains("--compat"))
            {
                return false;
            }
            continue;
        }
        seen_non_comment = true;
        if t.starts_with("#include") || t.starts_with("import ") || t.starts_with("export module") {
            return false;
        }
    }
    true
}

fn parse_tu_checked(
    src: &str,
    reflection: bool,
) -> Result<(Ast, SourceManager, FileId), Vec<String>> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("audit.cpp", src.to_owned()).expect("add_virtual");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx26,
        written_refs: true,
        decl_extents: true,
        reflection,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let errs: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    drop(engine);
    if !errs.is_empty() {
        return Err(errs);
    }
    Ok((tu.ast, sm, file))
}

fn is_namespace_member(ast: &Ast, d: DeclId) -> bool {
    let decl = ast.decls.get(d);
    if decl.has(DeclFlags::IMPLICIT) {
        return false;
    }
    // Explicit instantiations declare nothing (`spec/ast.md` §18.3), and
    // implicit/undeclared specializations are not written namespace-member
    // declarations of their own. A member of a class template specialization
    // carries its kind in `member_spec_info`; its explicit instantiation
    // directive is a redeclaration whose lexical context is the namespace.
    let not_declared = |kind: SpecKind| {
        matches!(
            kind,
            SpecKind::ExplicitInstantiationDeclaration
                | SpecKind::ExplicitInstantiationDefinition
                | SpecKind::ImplicitInstantiation
                | SpecKind::Undeclared
        )
    };
    if ast.spec_info(d).is_some_and(|(_, info)| not_declared(info.kind))
        || ast.member_spec_info(d).is_some_and(|(_, info)| not_declared(info.kind))
    {
        return false;
    }
    if matches!(
        decl.kind(),
        DeclKind::Namespace
            | DeclKind::TranslationUnit
            | DeclKind::LinkageSpec
            | DeclKind::Export
            | DeclKind::StaticAssert
            | DeclKind::Empty
            | DeclKind::UsingDirective
            | DeclKind::UsingShadow
            | DeclKind::UsingPack
    ) {
        return false;
    }
    ast.decls.lexical_ctx(d).is_some_and(|c| {
        matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
    })
}

/// True when `id` is held by a member of a `CXXRecord` or `Enum` defined inline
/// inside `d`'s decl-specifier-seq (e.g. `struct Pair { Shape a; } p1, p2;`,
/// `spec/ast.md` §18.3.1: "a class the specifier defines keeps its own names").
fn is_inline_tag_specifier_row(
    ast: &Ast,
    d: DeclId,
    id: kiln_ast::written_refs::WrittenRefId,
) -> bool {
    if !matches!(
        ast.decls.get(d).kind(),
        DeclKind::Var | DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::Function
    ) {
        return false;
    }
    let holders = ast.written_refs.holders(id);
    !holders.is_empty()
        && holders.iter().all(|&h| {
            let mut cur = Some(h);
            for _ in 0..32 {
                let Some(c) = cur else { return false };
                let k = ast.decls.get(c).kind();
                if matches!(k, DeclKind::CXXRecord | DeclKind::Enum)
                    && ast.closure_owner(c).is_none()
                    && ast.decls.get(c).misc().is_definition()
                {
                    return ast.decls.lexical_ctx(c).is_some_and(|p| {
                        matches!(
                            ast.decls.get(p).kind(),
                            DeclKind::Namespace | DeclKind::TranslationUnit
                        )
                    });
                }
                if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
                    return false;
                }
                if let Some(owner) = ast.closure_owner(c)
                    && owner != c
                {
                    cur = Some(owner);
                    continue;
                }
                cur = ast.decls.lexical_ctx(c);
            }
            false
        })
}

#[test]
fn written_refs_corpus_interval_matches_holder_rows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/written_refs");
    let files = cpp_files(&root);
    let mut checked_tus = 0usize;
    let mut checked_decls = 0usize;
    let mut diffs: Vec<String> = Vec::new();

    for path in &files {
        let rel = path.strip_prefix(&root).unwrap_or(path).display().to_string();
        let src =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("failed to read {rel}: {e}"));
        if !is_standalone_written_refs_tu(&src) {
            continue;
        }
        let reflection = src.contains("-freflection");
        let Ok((ast, sm, _file)) = parse_tu_checked(&src, reflection) else {
            continue;
        };
        checked_tus += 1;
        let loc_src = LocSource::Sm(&sm);
        let cov = WrittenRefCoverage::build(&ast, loc_src);
        assert_eq!(cov.dropped_count(), 0, "{rel}: unexpected rows dropped from expansion index");

        for d in ast.decls.ids() {
            if !is_namespace_member(&ast, d) {
                continue;
            }
            // Skip the pattern of a template; audit the template declaration itself
            // (which shares `decl_self_ids` with its pattern).
            if ast.described_template(d).is_some() {
                continue;
            }
            let Some(ext) = ast.decl_extent(d).or_else(|| {
                ast.template_info(d).and_then(|i| i.pattern).and_then(|p| ast.decl_extent(p))
            }) else {
                continue;
            };
            if !ext.full.is_valid() {
                continue;
            }
            let Some(interval) = cov.interval_rows_for(&ast, loc_src, d, ext.full) else {
                continue;
            };
            let holder = cov.holder_rows_for(&ast, d);
            checked_decls += 1;

            let iset: BTreeSet<_> = interval
                .into_iter()
                .filter(|&id| !is_inline_tag_specifier_row(&ast, d, id))
                .collect();
            let hset: BTreeSet<_> = holder.into_iter().collect();
            if iset != hset {
                let name = ast.decls.get(d).name();
                let kind = ast.decls.get(d).kind();
                let only_interval: Vec<_> = iset
                    .difference(&hset)
                    .map(|&id| {
                        let r = ast.written_refs.get(id);
                        let lc = sm.line_col(sm.expansion_loc(r.range.lo)).map(|l| (l.line, l.col));
                        format!(
                            "id={} role={:?} enclosing={:?} holders={:?} lc={lc:?}",
                            id.index(),
                            r.role,
                            r.enclosing,
                            ast.written_refs.holders(id)
                        )
                    })
                    .collect();
                let only_holder: Vec<_> = hset
                    .difference(&iset)
                    .map(|&id| {
                        let r = ast.written_refs.get(id);
                        let lc = sm.line_col(sm.expansion_loc(r.range.lo)).map(|l| (l.line, l.col));
                        format!(
                            "id={} role={:?} enclosing={:?} holders={:?} lc={lc:?}",
                            id.index(),
                            r.role,
                            r.enclosing,
                            ast.written_refs.holders(id)
                        )
                    })
                    .collect();
                diffs.push(format!(
                    "{rel}: decl={d:?} ({kind:?} {name:?}): only_interval={only_interval:?}, only_holder={only_holder:?}"
                ));
            }
        }
    }

    assert!(checked_tus > 50, "expected substantial conformance corpus, checked {checked_tus}");
    assert!(checked_decls > 200, "expected many namespace-member decls, checked {checked_decls}");
    assert!(
        diffs.is_empty(),
        "interval vs holder mismatch across {checked_tus} TUs / {checked_decls} decls ({} diffs):\n{}",
        diffs.len(),
        diffs.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
}
