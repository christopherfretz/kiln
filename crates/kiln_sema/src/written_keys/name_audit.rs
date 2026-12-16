//! Debug audit of named extent reads (spec/ast.md §18.14.11, WP-5093).

use kiln_ast::decl::DeclKind;
use kiln_ast::ids::DeclId;
use kiln_ast::templates::SpecKind;
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use super::ExtentHolder;
use crate::Sema;

/// The key scopes and the entity/attempt holders have separate serial spaces.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Holder {
    Key(u32),
    Entity(u32),
    Attempt(u32),
}

#[derive(Debug)]
enum NameRead {
    Probed,
    Rows { count: u64, at: Loc, source: &'static str },
}

#[derive(Debug, Default)]
pub(super) struct NameAudit {
    reads: FxHashMap<(Holder, DeclId), NameRead>,
}

impl Sema<'_, '_> {
    fn name_audit_holder(&self, d: DeclId) -> Option<Holder> {
        if !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || self.key_scopes.image_builds != 0
            || self.key_scopes.shadow_alias_replays != 0
            || self.no_extent_bits()
            || matches!(
                self.kind_of(d),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
                    | DeclKind::ClassTemplate
                    | DeclKind::Namespace
            )
        {
            return None;
        }
        // Class names read their bits through completion, not the name probe.
        if !self.named_extent_missed(d)
            && !self.ast.spec_info(d).is_some_and(|(_, i)| {
                i.kind != SpecKind::ExplicitSpecialization
                    && self.named_extent_missed(self.ast.first(i.template))
            })
        {
            return None;
        }
        let target = self.charge_target();
        if target.suppressed {
            return None;
        }
        match target.holder {
            ExtentHolder::Key(_) => Some(Holder::Key(target.serial)),
            ExtentHolder::Extent => Some(Holder::Entity(target.serial)),
            ExtentHolder::Attempt => Some(Holder::Attempt(target.serial)),
            ExtentHolder::Blocked | ExtentHolder::None | ExtentHolder::Repeat => None,
        }
    }

    pub(super) fn note_extent_name_probe(&mut self, d: DeclId) {
        let d = self.ast.first(self.ast.strip_shadow(d));
        if let Some(holder) = self.name_audit_holder(d) {
            self.key_scopes.name_audit.reads.insert((holder, d), NameRead::Probed);
        }
    }

    pub(crate) fn audit_extent_name_row(
        &mut self,
        entity: Option<DeclId>,
        at: Loc,
        source: &'static str,
    ) {
        let Some(d) = entity else { return };
        let d = self.ast.first(self.ast.strip_shadow(d));
        let Some(holder) = self.name_audit_holder(d) else { return };
        let read = self.key_scopes.name_audit.reads.entry((holder, d)).or_insert(NameRead::Rows {
            count: 0,
            at,
            source,
        });
        if let NameRead::Rows { count, .. } = read {
            *count = count.saturating_add(1);
        }
    }

    /// A row can precede its probe, as for a nested-name-specifier whose class
    /// must be completed before it is used. The holder serial lets the probe
    /// settle that row and prevents a probe in another holder from settling it.
    pub fn finish_extent_name_audit(&mut self) {
        let reads = std::mem::take(&mut self.key_scopes.name_audit.reads);
        let trace = std::env::var_os("KILN_TRACE_WP5093").is_some();
        let mut rows = 0u64;
        for ((holder, d), read) in reads {
            if let NameRead::Rows { count, at, source } = read {
                rows = rows.saturating_add(count);
                if trace {
                    let at = self.diags.sm().spelling_loc(at);
                    let loc = self.diags.sm().presumed_line_col(at);
                    eprintln!(
                        "name-audit {holder:?} {source} {count} {} {:?} at {loc:?}",
                        self.kind_of(d).name(),
                        self.ast.decls.get(d).name(),
                    );
                }
            }
        }
        self.ast.written_refs.set_unprobed_extent_names(rows);
    }
}
