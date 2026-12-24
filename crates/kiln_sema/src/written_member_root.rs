//! Per-specialization rows of a member access's qualifier whose names the
//! instantiation leaves as the definition found them (spec/ast.md §18.9.1,
//! WP-5661).
//!
//! `x.legacy::B::m()` with `x` of a dependent type: the definition finds
//! `legacy`, and each specialization looks it up in the class of its object
//! first ([basic.lookup.qual.general]/2-3). When the class has no `legacy`,
//! the definition's lookup is that specialization's lookup, and its routes,
//! which prove nothing on the pattern entry (§18.16.9), hold for the row.
//! When the class names the same entity, the name written there is the
//! class's: the row has no route.

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::{
    PatternNode, QualLink, REF_DEPENDENT, REF_MEMBER, RefLookup, RefUdirPath, WrittenRef,
    WrittenRefId,
};
use kiln_ast::{DeclId, ExprId, NnsId};

use crate::Sema;
use crate::written_keys::RowKeys;

/// How the first name of a member access's qualifier, which the definition
/// found and the instantiation keeps, relates to the class of the
/// substituted object.
#[derive(Clone, Copy, Debug)]
pub(crate) enum MemberRoot {
    /// The class and its bases declare no such name.
    Definition,
    /// The class finds the same type by the name.
    InClass {
        /// The object's class, in which the name was looked up.
        class: DeclId,
        /// What the name is there: the type, or the class's typedef of it.
        entity: DeclId,
        /// The using-declaration's shadow the class lookup returned.
        found: Option<DeclId>,
    },
    /// The class finds something else, or more than one thing, and the
    /// access keeps the definition's: the object is the current instantiation, whose
    /// qualifier is bound at the definition.
    Kept,
}

/// What the class of the substituted object, asked before the scopes of the
/// definition, says of the first name of the access's qualifier.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ObjectClassAnswer {
    /// The name was looked up in this class and its bases and not found.
    Missed(DeclId),
    /// This class or a base of it has the name, and the access uses it.
    Found(DeclId),
}

/// What is known of the first component of the qualifier of the member
/// access being substituted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MemberRootState {
    /// The component's entry.
    root: WrittenRefId,
    /// Set when the access keeps the definition's qualifier.
    kept: Option<MemberRoot>,
    /// `None` when the name was not looked up in the object's class.
    object: Option<ObjectClassAnswer>,
}

/// [`MemberRootState`] of the access being substituted.
pub(crate) type MemberRootOf = Option<MemberRootState>;

impl Sema<'_, '_> {
    /// The first component of `w`'s qualifier, `None` for no qualifier and
    /// one that starts with `::`, `decltype(e)::` or a splice.
    fn written_qualifier_root(&self, w: WrittenRefId) -> Option<WrittenRefId> {
        let mut root = None;
        let mut link = self.ast.written_refs.get(w).qualifier;
        for _ in 0..64 {
            match link.link() {
                QualLink::Entry(q) => {
                    root = Some(q);
                    link = self.ast.written_refs.get(q).qualifier;
                }
                QualLink::None => return root,
                QualLink::Global | QualLink::Specifier => return None,
            }
        }
        None
    }

    /// The entity entry `q` bound at the definition, unless it is one of the
    /// template itself (a template parameter, a member of the template's
    /// class): a specialization has another in its place, and no row says
    /// which.
    fn definition_bound(&self, q: &WrittenRef) -> Option<DeclId> {
        let d = q.entity.filter(|_| q.flags & (REF_DEPENDENT | REF_MEMBER) == 0)?;
        let decl = q.found.unwrap_or(d);
        let own = self.ast.decls.get(decl).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
            || matches!(
                self.kind_of(decl),
                DeclKind::TemplateTypeParm | DeclKind::TemplateTemplateParm
            );
        (!own).then_some(d)
    }

    /// The [`MemberRoot`] of member access `pattern` with qualifier `nns` as
    /// the definition resolved it, on the substituted object `base`. `None`
    /// when the qualifier gets no such rows: nothing is recorded, its first
    /// component was not bound at the definition, its routes hold at the
    /// definition already, it names a template, or the object's class is
    /// not known.
    pub(crate) fn member_root_of(
        &self,
        pattern: ExprId,
        nns: NnsId,
        base: ExprId,
        arrow: bool,
    ) -> Option<MemberRoot> {
        let refs = &self.ast.written_refs;
        if !refs.has_pattern_nodes() {
            return None;
        }
        let root = self.written_qualifier_root(refs.pattern_entry(PatternNode::Expr(pattern))?)?;
        let entity = self.definition_bound(refs.get(root))?;
        if refs.route_set_id(root).is_some() {
            return None;
        }
        let t = &self.ast.types;
        let bt = self.ety(base);
        let obj = if arrow { t.pointee(bt).or_else(|| t.element(bt))? } else { bt };
        if t.is_dependent(obj) {
            return None;
        }
        let class = self.ast.definition(t.as_record(obj)?)?;
        if self.is_being_defined(class) {
            return None;
        }
        let mut first = nns;
        while let Some(p) = t.nns_prefix(first) {
            first = p;
        }
        // A template named first is not looked up in the object's class, and
        // has no definition-only record: no rows.
        let name = self.nns_component_name(first)?;
        // Not a lookup of the program: it is not noted as one. What it read
        // of the class decides the row, so those reads are.
        let found = self.lookup_in_class_with(
            class,
            DeclName::ident(name),
            LookupKind::Nested,
            false,
            false,
        );
        self.note_member_bits_read(&found.decls, &found.found);
        if found.ambiguity.is_some() {
            return Some(MemberRoot::Kept);
        }
        let (Some(&d), Some(&via)) = (found.decls.first(), found.found.first()) else {
            return Some(MemberRoot::Definition);
        };
        let answer = if self.qualifier_target(d) == self.qualifier_target(entity) {
            MemberRoot::InClass {
                class,
                entity: self.ast.definition(d).unwrap_or(d),
                found: (via != d).then_some(via),
            }
        } else {
            MemberRoot::Kept
        };
        Some(answer)
    }

    /// The namespace, class, enumeration or template the declaration `d`
    /// names before `::`, by its first declaration.
    fn qualifier_target(&self, d: DeclId) -> DeclId {
        let d = self.ast.strip_shadow(d);
        self.ast.first(match self.kind_of(d) {
            DeclKind::NamespaceAlias => self.ast.resolve_alias(d),
            _ => self.type_name_qualifier(d),
        })
    }

    /// The [`MemberRoot`] for the qualifier chain that ends at `w`'s
    /// qualifier, when the access being substituted is the one it is in.
    pub(crate) fn member_root_for(&self, w: WrittenRefId) -> Option<MemberRoot> {
        let state = self.templ.member_root?;
        (self.written_qualifier_root(w) == Some(state.root)).then_some(state.kept?)
    }

    /// The state of member access `pattern` for its rows: `kept` from
    /// [`Self::member_root_of`] and what the object's class answered.
    pub(crate) fn member_root_state(
        &self,
        pattern: ExprId,
        kept: Option<MemberRoot>,
        object: Option<ObjectClassAnswer>,
    ) -> MemberRootOf {
        if kept.is_none() && object.is_none() {
            return None;
        }
        let refs = &self.ast.written_refs;
        if !refs.has_pattern_nodes() {
            return None;
        }
        let root = self.written_qualifier_root(refs.pattern_entry(PatternNode::Expr(pattern))?)?;
        Some(MemberRootState { root, kept, object })
    }

    /// What the class of the object answered for the name of entry `w`, when
    /// `w` is the first component of the qualifier being substituted. Every
    /// row of a first component gets its `missed_class` from here.
    pub(crate) fn object_class_answer(&self, w: WrittenRefId) -> Option<ObjectClassAnswer> {
        let state = self.templ.member_root?;
        (state.root == w).then_some(state.object?)
    }

    /// The row of the first component of the qualifier `nns` of the pseudo
    /// destructor access `pattern` (`p->S::F::~Q()`), which the class of the
    /// object, `class`, was asked for without a result.
    pub(crate) fn note_written_spec_root_missed(
        &mut self,
        pattern: ExprId,
        nns: NnsId,
        (base, arrow): (ExprId, bool),
        class: DeclId,
    ) {
        let kept = self.member_root_of(pattern, nns, base, arrow);
        let object = Some(ObjectClassAnswer::Missed(class));
        let Some(state) = self.member_root_state(pattern, kept, object) else { return };
        let node = PatternNode::Expr(pattern);
        let Some(w) = self.ast.written_refs.pattern_entry(node) else { return };
        let keys = self.written_row_keys(w, Some(node));
        if keys.spec.is_none() && keys.key.is_none() {
            return;
        }
        let mut first = nns;
        while let Some(p) = self.ast.types.nns_prefix(first) {
            first = p;
        }
        let saved = self.templ.member_root.replace(state);
        if let Some(answer) = kept {
            self.push_member_root_row(state.root, first, answer, keys);
        }
        self.templ.member_root = saved;
    }

    /// The row of qualifier component `qid`, which the definition bound and
    /// the substitution left as `c`, under `keys`: what the same component
    /// of the same access on an object of the specialization's class is
    /// recorded as.
    pub(crate) fn push_member_root_row(
        &mut self,
        qid: WrittenRefId,
        c: NnsId,
        answer: MemberRoot,
        keys: RowKeys,
    ) {
        let q = *self.ast.written_refs.get(qid);
        let Some(entity) = self.definition_bound(&q) else { return };
        let is_root = q.qualifier.link() == QualLink::None;
        if let MemberRoot::InClass { class, entity, found } = answer
            && is_root
        {
            let how = Some(RefLookup::Member);
            self.push_written_spec_with(
                qid,
                keys,
                Some(entity),
                found,
                0,
                how,
                Some(class),
                None,
                None,
            );
            return;
        }
        let prefix_cls = self.ast.types.nns_prefix(c).and_then(|p| self.written_nns_class(p));
        let decl = q.found.unwrap_or(entity);
        let routes = if matches!(answer, MemberRoot::Definition) {
            let name = self.ast.decls.get(decl).name();
            self.ast.written_refs.confirmed_def_only_routes(qid, name)
        } else {
            None
        };
        // The using-directive is part of the entry; a row reads the
        // candidates of the definition's lookup.
        let udir = self.ast.written_refs.using_directive(qid);
        let path = self.ast.written_refs.ref_udir_path_status(qid);
        if udir.is_some() || path != RefUdirPath::Absent {
            let key = self.ast.first(self.ast.strip_shadow(decl));
            if let Some(d) = udir {
                self.ast.written_refs.note_pattern_udir(qid, key, d);
            }
            self.ast.written_refs.note_pattern_udir_path(qid, key, path);
        }
        self.push_written_spec_with(
            qid,
            keys,
            Some(entity),
            q.found,
            0,
            None,
            prefix_cls,
            None,
            routes,
        );
    }
}
