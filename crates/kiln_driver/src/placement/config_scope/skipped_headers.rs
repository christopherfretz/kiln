//! One skipped-source view for the annotation query and placement.
use super::{
    A6Deps, Ast, CondArmMap, ConfigScopeIndex, NeutralityIndex, PpRecord, SourceManager,
    export_annotation,
};

pub(super) fn check(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    _arms: &CondArmMap,
    name: &str,
    scratch: Option<&SourceManager>,
    _deps: &mut A6Deps,
) -> Option<()> {
    // While constructing the index, close_aliases supplies the scratch
    // manager directly. Looking up the cache there would recurse into its
    // own initializer. A standalone query initializes or reuses that cache.
    let sm = match scratch {
        Some(sm) => sm,
        None => {
            let placement = ast.placement_index(index.sm, std::ptr::from_ref(pp).addr(), || {
                super::super::source_instances(index.sm, pp)
            })?;
            let scope =
                placement.config_scope(|| ConfigScopeIndex::build(ast, index.sm, pp, placement));
            let Some(sm) = scope.skipped_sources.as_deref() else { return Some(()) };
            sm
        }
    };
    // The caller still checks skipped include receipts, including targets
    // not available as user text. A bad use in available text cannot be
    // laundered by that independent waiver.
    sm.file_ids()
        .all(|file| export_annotation::scratch_positions(index, pp, name, sm, file))
        .then_some(())
}
