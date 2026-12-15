//! Platform definitions are lexed once per file. Their liveness and
//! translation order, however, belong to individual entered instances.

use kiln_ast::ns_placement::PlacementIndex;
use kiln_pp::PpRecord;
use kiln_source::fx::FxHashMap;
use kiln_source::{FileId, Loc, SourceManager};

use super::super::tu_path;
use crate::placement::is_live;

#[derive(Clone, Copy)]
pub(in super::super) enum Platform {
    Builtin,
    Header(Loc),
}

impl Platform {
    /// A predefine binds without an include path. For a header, project
    /// the directive into each system inclusion before consulting its
    /// conditional rows. A later live instance cannot bind an earlier test.
    pub(in super::super) fn live_paths(
        self,
        sm: &SourceManager,
        index: &PlacementIndex,
        pp: &PpRecord,
        instances: &FxHashMap<FileId, Vec<Loc>>,
    ) -> Vec<Vec<(Loc, Loc)>> {
        let Self::Header(hash) = self else { return Vec::new() };
        let Some((file, offset)) = sm.offset_of(hash) else { return Vec::new() };
        let Some(bases) = instances.get(&file) else { return Vec::new() };
        bases
            .iter()
            .filter_map(|&base| {
                let at = sm.loc_in_range_of(base, offset)?;
                is_live(sm, pp, base, at).then(|| tu_path(sm, index, base, at))
            })
            .collect()
    }
}
