//! Count probe (not for merging), two more lines per translation unit.
//!
//! `KILN_ALIAS_USE_COUNT=1` prints `kiln-alias-use-count:` : every use of an
//! alias template whose key holds the value of an instantiation-dependent
//! expression, by what the use did with its type.
//!
//! `KILN_TEMPLATE_ID_COUNT=1` prints `kiln-template-id-count:` : every
//! resolved name of a function template specialization whose written
//! template arguments are instantiation-dependent and which itself is not,
//! so an instantiation shares it and does not substitute the arguments; and
//! the signatures and partial specializations that were formed although
//! substituting those arguments fails.

use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::sync::OnceLock;

use kiln_ast::ids::ArgListId;
use kiln_ast::types::TypeFlags;
use kiln_ast::{DeclId, ExprId};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use super::args::{LevelMode, MultiLevelArgs};
use super::subst::Substituter;
use crate::Sema;
use crate::scope::ScopeKind;

/// What an alias use did with its type.
#[derive(Clone, Copy)]
pub(super) enum AliasUse {
    /// The use.
    Use,
    /// It read the cache.
    Read,
    /// It stored its type.
    Stored,
    /// It returned its type without storing it.
    Unstored(&'static str),
}

/// One resolved template-id that instantiation shares.
struct Shared {
    list: ArgListId,
    loc: Loc,
    /// Locations of the parameters of the innermost template around it.
    params: Vec<Loc>,
    /// The depth of those parameters.
    depth: u16,
    in_body: bool,
}

/// A template whose arguments were deduced or matched with success.
struct Formed {
    shared: usize,
    owner: DeclId,
    args: ArgListId,
    loc: Loc,
}

#[derive(Default)]
struct Counts {
    uses: u64,
    read: u64,
    stored: u64,
    unstored: Vec<(&'static str, u64, Loc)>,
    shared: Vec<Shared>,
    seen: FxHashSet<(Loc, ArgListId)>,
    formed: Vec<Formed>,
    formed_seen: FxHashSet<(usize, DeclId, ArgListId)>,
}

thread_local! {
    static COUNTS: RefCell<Counts> = RefCell::default();
    /// The trials at the end of the unit are not counted.
    static CLOSED: Cell<bool> = const { Cell::new(false) };
}

fn uses_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KILN_ALIAS_USE_COUNT").is_some()) && !CLOSED.get()
}

fn ids_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KILN_TEMPLATE_ID_COUNT").is_some()) && !CLOSED.get()
}

impl Sema<'_, '_> {
    /// Whether the use of an alias with these converted arguments counts.
    pub(super) fn counted_alias_use(&self, canonical: ArgListId, sugared: ArgListId) -> bool {
        uses_on() && self.alias_key_disagrees(canonical, sugared)
    }

    /// Counts what a counted use did.
    pub(super) fn count_alias_use(&self, counted: bool, what: AliasUse, loc: Loc) {
        if !counted {
            return;
        }
        COUNTS.with_borrow_mut(|c| match what {
            AliasUse::Use => c.uses += 1,
            AliasUse::Read => c.read += 1,
            AliasUse::Stored => c.stored += 1,
            AliasUse::Unstored(why) => {
                if let Some(x) = c.unstored.iter_mut().find(|x| x.0 == why) {
                    x.1 += 1;
                } else {
                    c.unstored.push((why, 1, loc));
                }
            }
        });
    }

    /// The function name at `loc` was resolved with the written arguments
    /// `list`; `e` is the reference when it exists already.
    pub(crate) fn count_shared_template_id(&self, list: ArgListId, loc: Loc, e: Option<ExprId>) {
        if !ids_on() {
            return;
        }
        let flags = self.ast.types.arg_list_flags(list);
        if !flags.contains(TypeFlags::INSTANTIATION_DEPENDENT)
            || flags.contains(TypeFlags::DEPENDENT)
            || e.is_some_and(|e| self.expr_needs_template_rebuild(e))
        {
            return;
        }
        // The innermost template being parsed. None while a template is
        // instantiated: the scopes are then those of the use.
        let mut params = Vec::new();
        let mut depth = 0;
        if self.inst.stack.frames.is_empty()
            && let Some(s) = self.scopes.iter().rev().find(|s| s.kind == ScopeKind::TemplateParams)
        {
            for &(_, d, _) in &s.locals {
                if let Some(p) = self.ast.template_parm(d) {
                    depth = p.depth;
                    params.push(self.ast.decls.get(d).loc());
                }
            }
        }
        let in_body = self.enclosing_function(self.ctx).is_some();
        COUNTS.with_borrow_mut(|c| {
            if c.seen.insert((loc, list)) {
                c.shared.push(Shared { list, loc, params, depth, in_body });
            }
        });
    }

    /// The signature of function template `owner`, or the partial
    /// specialization `owner`, was formed with `args`.
    pub(super) fn note_formed(&self, owner: DeclId, params: &[DeclId], args: ArgListId, loc: Loc) {
        if !ids_on() {
            return;
        }
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        if self.ast.types.arg_list_flags(args).intersects(dep) {
            return;
        }
        COUNTS.with_borrow_mut(|c| {
            for i in 0..c.shared.len() {
                let s = &c.shared[i];
                if !s.in_body
                    && params.iter().any(|&p| s.params.contains(&self.ast.decls.get(p).loc()))
                    && c.formed_seen.insert((i, owner, args))
                {
                    c.formed.push(Formed { shared: i, owner, args, loc });
                }
            }
        });
    }

    /// Prints the unit's two lines and clears the counts.
    #[allow(clippy::disallowed_methods, clippy::print_stderr, reason = "count probe")]
    pub fn print_use_counts(&mut self) {
        let (uses, ids) = (uses_on(), ids_on());
        if !uses && !ids {
            return;
        }
        let c = COUNTS.take();
        let level = self.clang_compat;
        if uses {
            let n = |why: &str| c.unstored.iter().find(|x| x.0 == why).map_or(0, |x| x.1);
            let unstored: u64 = c.unstored.iter().map(|x| x.1).sum();
            let mut s = format!(
                "kiln-alias-use-count: level={level} uses={} stored={} read={} unstored={unstored} \
                 access={} error={} lambda={} availability={} other={} failed={}",
                c.uses,
                c.stored,
                c.read,
                n("access"),
                n("error"),
                n("lambda"),
                n("availability"),
                n("other"),
                // Every path that returned no type.
                c.uses - c.stored - c.read - unstored,
            );
            for (why, _, l) in &c.unstored {
                let _ = write!(s, " | first {why} {}", self.count_place(*l));
            }
            eprintln!("{}", s.replace('\n', " "));
        }
        if !ids {
            return;
        }
        CLOSED.set(true);
        let mut lost = Vec::new();
        for f in &c.formed {
            let s = &c.shared[f.shared];
            let mut levels: MultiLevelArgs = Self::outer_levels(f.owner, s.depth);
            levels.push(f.args, f.owner, LevelMode::Substitute);
            let r = self.in_constraint_trial(f.loc, |x| {
                x.in_template_context(f.owner, |x| {
                    Substituter::new(x, &levels).args(s.list, s.loc).is_ok()
                })
            });
            if !matches!(r, Some((true, Ok(())))) {
                lost.push(f);
            }
        }
        CLOSED.set(false);
        let body = c.shared.iter().filter(|s| s.in_body).count();
        let unowned = c.shared.iter().filter(|s| !s.in_body && s.params.is_empty()).count();
        let mut s = format!(
            "kiln-template-id-count: level={level} reached={} in-signature={} in-body={body} \
             no-template={unowned} formed={} lost={}",
            c.shared.len(),
            c.shared.len() - body - unowned,
            c.formed.len(),
            lost.len(),
        );
        for x in c.shared.iter().take(5) {
            let _ = write!(s, " | name {}", self.count_place(x.loc));
        }
        for f in lost.iter().take(5) {
            let args: Vec<String> =
                self.ast.types.args(f.args).iter().map(|&a| self.arg_str(a)).collect();
            let _ = write!(
                s,
                " | lost {}<{}> name={} use={}",
                self.decl_name(f.owner).as_str(),
                args.join(", "),
                self.count_place(c.shared[f.shared].loc),
                self.count_place(f.loc),
            );
        }
        eprintln!("{}", s.replace('\n', " "));
    }

    fn count_place(&self, l: Loc) -> String {
        let sm = self.diags.sm();
        sm.presumed_line_col(sm.expansion_loc(l)).map_or_else(
            || "<no location>".to_owned(),
            |p| format!("{}:{}:{}", p.file_name, p.line, p.col),
        )
    }
}
