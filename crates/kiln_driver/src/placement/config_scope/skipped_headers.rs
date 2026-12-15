//! One skipped-source view for the annotation query and placement.
use super::{Ast, ConfigScopeIndex, NeutralityIndex, PpRecord, SourceManager, export_annotation};

pub(super) fn check(
    ast: &Ast,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
    scratch: Option<&SourceManager>,
) -> Option<()> {
    // While constructing the index, close_aliases supplies the scratch
    // manager directly. Looking up the cache there would recurse into its
    // own initializer. A standalone query initializes or reuses that cache.
    let sm = if scratch.is_some() {
        scratch
    } else {
        let placement = ast.placement_index(index.sm, std::ptr::from_ref(pp).addr(), || {
            super::super::source_instances(index.sm, pp)
        })?;
        let scope =
            placement.config_scope(|| ConfigScopeIndex::build(ast, index.sm, pp, placement));
        scope.skipped_sources.as_deref()
    };
    // The caller still checks skipped include receipts, including targets
    // not available as user text. A bad use in available text cannot be
    // laundered by that independent waiver.
    export_annotation::positions(ast, index, pp, name, sm, None).then_some(())
}
