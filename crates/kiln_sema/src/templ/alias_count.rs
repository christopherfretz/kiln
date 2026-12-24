//! Count probe (not for merging): what the alias cache holds and who reads
//! it. `KILN_ALIAS_COUNT=1` prints one `kiln-alias-count:` line per
//! translation unit to stderr at its end.

use std::cell::RefCell;
use std::fmt::Write;
use std::sync::OnceLock;

use kiln_ast::decl::DeclFlags;
use kiln_ast::ids::ArgListId;
use kiln_ast::types::{ArgView, TypeFlags};
use kiln_ast::{DeclId, QualType};
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use crate::Sema;

type Key = (DeclId, ArgListId);

#[derive(Default)]
struct Row {
    /// Where this unit stored the entry; `None` for one a precompiled
    /// prefix stored.
    stored: Option<Loc>,
    reads: u64,
    /// The first read, and whether its own arguments were dependent.
    first: Option<(Loc, bool)>,
    /// The first read whose own arguments were not dependent.
    first_plain: Option<Loc>,
    /// The key has another argument that is dependent.
    partial: bool,
}

#[derive(Default)]
struct Counts {
    stored: u64,
    dependent: u64,
    instantiation_only: u64,
    pattern_members: u64,
    /// Entries whose key holds the value of an argument that was
    /// substituted as written, while another argument is dependent. An
    /// alias that does not use the first argument is counted too.
    partial: u64,
    partial_reads: u64,
    reads_dependent: u64,
    reads_plain_written: u64,
    reads_plain_substituted: u64,
    rows: FxHashMap<Key, Row>,
    order: Vec<Key>,
}

impl Counts {
    fn row(&mut self, key: Key) -> &mut Row {
        let order = &mut self.order;
        self.rows.entry(key).or_insert_with(|| {
            order.push(key);
            Row::default()
        })
    }
}

thread_local! {
    static COUNTS: RefCell<Counts> = RefCell::default();
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KILN_ALIAS_COUNT").is_some())
}

impl Sema<'_, '_> {
    /// Whether the entry `key` → `u` is unresolved: the stored type is
    /// dependent or instantiation-dependent, and no argument of its key is.
    /// The second value says it is an entry of a member alias template of
    /// a template pattern, whose aliased type may name the enclosing
    /// template's parameters.
    fn alias_entry_unresolved(&self, key: Key, u: QualType) -> (bool, bool) {
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        let t = &self.ast.types;
        let unresolved = t.flags(u.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            && !t.arg_list_flags(key.1).intersects(dep);
        let member = unresolved
            && (self.ast.decls.get(key.0).has(DeclFlags::DEPENDENT_CTX)
                || self
                    .ast
                    .decls
                    .get(key.0)
                    .ctx()
                    .is_some_and(|c| self.ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX)));
        (unresolved, member)
    }

    /// Whether an argument of `written` is an instantiation-dependent
    /// expression where the key `list` has its value.
    pub(super) fn alias_key_disagrees(&self, list: ArgListId, written: ArgListId) -> bool {
        let t = &self.ast.types;
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        list != written
            && t.args(written).iter().zip(t.args(list)).any(|(&w, &k)| match (w.view(), k.view()) {
                (ArgView::Pack(w), ArgView::Pack(k)) => self.alias_key_disagrees(k, w),
                (ArgView::Expr { .. }, _) => {
                    t.arg_flags(w).intersects(dep) && !t.arg_flags(k).intersects(dep)
                }
                _ => false,
            })
    }

    /// `u` was stored under `key`; `written` are the use's own converted
    /// arguments.
    pub(super) fn count_alias_store(&self, key: Key, written: ArgListId, u: QualType, loc: Loc) {
        if !on() {
            return;
        }
        let (unresolved, member) = self.alias_entry_unresolved(key, u);
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        if self.ast.types.arg_list_flags(key.1).intersects(dep)
            && self.alias_key_disagrees(key.1, written)
        {
            COUNTS.with_borrow_mut(|c| {
                c.stored += 1;
                c.partial += 1;
                let row = c.row(key);
                row.stored = Some(loc);
                row.partial = true;
            });
            return;
        }
        let from_written =
            self.ast.types.arg_list_flags(written).intersects(TypeFlags::DEPENDENT_INSTANTIATION);
        let dependent = self.ast.types.is_dependent(u);
        COUNTS.with_borrow_mut(|c| {
            c.stored += 1;
            if !unresolved {
                return;
            }
            if member && !from_written {
                c.pattern_members += 1;
                return;
            }
            if dependent {
                c.dependent += 1;
            } else {
                c.instantiation_only += 1;
            }
            c.row(key).stored = Some(loc);
        });
    }

    /// A use at `loc` read the entry `key` → `u`.
    pub(super) fn count_alias_read(&self, key: Key, dependent: bool, u: QualType, loc: Loc) {
        if !on() {
            return;
        }
        let (unresolved, member) = self.alias_entry_unresolved(key, u);
        if !unresolved {
            COUNTS.with_borrow_mut(|c| {
                if c.rows.get(&key).is_some_and(|r| r.partial) {
                    c.partial_reads += 1;
                    let row = c.row(key);
                    row.reads += 1;
                    let _ = row.first.get_or_insert((loc, dependent));
                }
            });
            return;
        }
        let substituted = self.subst_template_id;
        COUNTS.with_borrow_mut(|c| {
            if member && !c.rows.contains_key(&key) {
                return;
            }
            if dependent {
                c.reads_dependent += 1;
            } else if substituted {
                c.reads_plain_substituted += 1;
            } else {
                c.reads_plain_written += 1;
            }
            let row = c.row(key);
            row.reads += 1;
            let _ = row.first.get_or_insert((loc, dependent));
            if !dependent {
                let _ = row.first_plain.get_or_insert(loc);
            }
        });
    }

    /// Prints the unit's line and clears the counts.
    #[allow(clippy::disallowed_methods, clippy::print_stderr, reason = "count probe")]
    pub fn print_alias_counts(&self) {
        if !on() {
            return;
        }
        let c = COUNTS.take();
        let sm = self.diags.sm();
        let at = |l: Loc| {
            sm.presumed_line_col(sm.expansion_loc(l)).map_or_else(
                || "<no location>".to_owned(),
                |p| format!("{}:{}:{}", p.file_name, p.line, p.col),
            )
        };
        let mut s = format!(
            "kiln-alias-count: level={} stored={} unresolved={} unresolved-dependent={} \
             unresolved-instantiation-only={} keys={} reads-dependent={} reads-nondependent={} \
             nondependent-written={} nondependent-substituted={} partly-dependent={} \
             reads-partly-dependent={} pattern-members={}",
            self.clang_compat,
            c.stored,
            c.dependent + c.instantiation_only,
            c.dependent,
            c.instantiation_only,
            c.rows.values().filter(|r| !r.partial).count(),
            c.reads_dependent,
            c.reads_plain_written + c.reads_plain_substituted,
            c.reads_plain_written,
            c.reads_plain_substituted,
            c.partial,
            c.partial_reads,
            c.pattern_members,
        );
        // Entries that were read first, in the order they were stored.
        let mut keys = c.order.clone();
        keys.sort_by_key(|k| {
            let r = &c.rows[k];
            if r.first_plain.is_some() { 0 } else { u8::from(r.reads == 0) + 1 }
        });
        for k in keys.iter().take(10) {
            let r = &c.rows[k];
            let args: Vec<String> =
                self.ast.types.args(k.1).iter().map(|&a| self.arg_str(a)).collect();
            let _ = write!(
                s,
                " | {}<{}> stored={} reads={}",
                self.decl_name(k.0).as_str(),
                args.join(", "),
                r.stored.map_or_else(|| "prefix".to_owned(), at),
                r.reads
            );
            if let Some((l, dep)) = r.first {
                let _ = write!(s, " first-read={}{}", at(l), if dep { "(dependent)" } else { "" });
            }
            if let Some(l) = r.first_plain {
                let _ = write!(s, " first-nondependent-read={}", at(l));
            }
        }
        eprintln!("{}", s.replace('\n', " "));
    }
}
