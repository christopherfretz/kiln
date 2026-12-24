//! Unnamed member classes of class templates and the attributes of an
//! instantiated class (spec/sema-templates.md §4.6).
//!
//! An unnamed member class has no name to be found by, so it is defined
//! with its enclosing class: an anonymous struct or union
//! ([class.union.anon]) declares the unnamed member object and injects
//! its members' names as `IndirectField`s, as the parser does; an unnamed
//! class naming a member's type (`struct { int a; } s;`) is defined
//! before that member (clang `TemplateDeclInstantiator::VisitCXXRecordDecl`
//! for an anonymous record, `InstantiateClass` then
//! `BuildAnonymousStructOrUnion`).

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, TagKind, VarStorage};
use kiln_ast::ids::RawId;
use kiln_ast::types::TagKeyword;
use kiln_ast::{AttrId, DeclId, ExprId, QualType};

use super::{SubstFail, SubstResult, Substituter};
use crate::decl::TagUse;
use crate::declspec::{DeclSpec, StorageSpec};
use crate::templ::written::{WrittenScope, WrittenSide};

impl Substituter<'_, '_, '_> {
    /// True if `m` is an unnamed member class of the pattern.
    pub(crate) fn is_unnamed_member_class(&self, m: DeclId) -> bool {
        let n = self.sema.ast.decls.get(m);
        n.kind() == DeclKind::CXXRecord
            && n.name().is_empty()
            && self.sema.ast.definition(m) == Some(m)
    }

    /// Whether record `m` of the pattern is an anonymous struct or union.
    pub(crate) fn is_anonymous_record(&self, m: DeclId) -> bool {
        self.sema.ast.decls.record(m).is_some_and(|r| r.defn.contains(DefinitionBits::ANONYMOUS))
    }

    /// Unnamed member class `m` of the pattern: defined now with its
    /// members; an anonymous struct or union then declares its member
    /// object and injects its members' names into the class being
    /// instantiated. The instantiations are linked to their patterns
    /// here (the caller links nothing): the class as a member of the
    /// enclosing class, its object and injected names through the sparse
    /// map.
    pub(crate) fn unnamed_member_class(&mut self, m: DeclId) -> Result<(), SubstFail> {
        let loc = self.sema.ast.decls.get(m).loc();
        let Some(rec) = self.sema.ast.decls.record(m).copied() else { return Err(SubstFail) };
        let kw = match rec.tag {
            TagKind::Class => TagKeyword::Class,
            TagKind::Union => TagKeyword::Union,
            TagKind::Struct => TagKeyword::Struct,
        };
        let anonymous = rec.defn.contains(DefinitionBits::ANONYMOUS);
        let parent = self.entity;
        let x = self.sema.act_on_tag(kw, None, None, TagUse::Definition, 0, None, loc);
        // A member of the class being instantiated, as an unnamed member
        // enumeration is (`member_link`): `instantiated_from` reaches the
        // pattern's unnamed class, which is no specialization (spec/ast.md
        // §8.2, WP-3273). Linked before its body, whose member classes
        // find their enclosing pattern through it.
        match parent {
            Some(spec) => self.sema.builder().member_of_spec(spec, x, m),
            None => self.sema.ast.templates.set_instantiated_from(x, m),
        }
        self.class_body_with(x, m, None, anonymous);
        self.entity = parent;
        if !anonymous {
            return Ok(());
        }
        let mut ds = DeclSpec::new(loc);
        ds.keyword = kw;
        ds.tag = Some(x);
        ds.tag_declares = true;
        let Some(obj) = self.sema.act_on_decl_spec_only(&ds) else { return Err(SubstFail) };
        let Some(spec) = parent else { return Ok(()) };
        // The pattern's member object (implicit, of type `m`) and the
        // names it injected.
        let Some(pctx) = self.sema.ast.decls.get(m).ctx() else { return Ok(()) };
        let ast = &self.sema.ast;
        let pobj = ast.decls.members(pctx).find(|&f| {
            ast.decls.get(f).kind() == DeclKind::Field
                && ast.decls.get(f).ty().and_then(|t| ast.types.as_record(t)) == Some(m)
        });
        let heads = |ctx: DeclId, head: DeclId| -> Vec<DeclId> {
            ast.decls
                .members(ctx)
                .filter(|&f| {
                    ast.decls.get(f).kind() == DeclKind::IndirectField
                        && ast.lists.iter::<DeclId>(ast.indirect_field_chain(f)).next()
                            == Some(head)
                })
                .collect()
        };
        let mut links = Vec::new();
        if let Some(pobj) = pobj {
            links.push((pobj, obj));
            let new = heads(spec, obj);
            for p in heads(pctx, pobj) {
                let name = ast.decls.get(p).name();
                if let Some(&i) = new.iter().find(|&&i| ast.decls.get(i).name() == name) {
                    links.push((p, i));
                }
            }
        }
        for (p, i) in links {
            self.sema.builder().member_of_spec(spec, i, p);
        }
        Ok(())
    }

    /// Whether pattern variable `v` is the unnamed object of a
    /// block-scope anonymous union ([class.union.anon]/1).
    pub(crate) fn is_anonymous_object(&self, v: DeclId) -> bool {
        let n = self.sema.ast.decls.get(v);
        n.has(DeclFlags::IMPLICIT)
            && n.name().is_empty()
            && n.ty()
                .and_then(|t| self.sema.ast.types.as_record(t))
                .is_some_and(|r| self.is_anonymous_record(r))
    }

    /// The unnamed object `v` of a block-scope anonymous union of the
    /// pattern: declared again for the instantiated union (already
    /// defined by the declaration statement's preceding class), which
    /// injects its members' names into the block scope. The pattern
    /// names a member as `v.member`, so `v` alone is linked.
    pub(crate) fn local_anonymous_object(&mut self, v: DeclId) -> SubstResult<DeclId> {
        let n = *self.sema.ast.decls.get(v);
        let prec = n.ty().and_then(|t| self.sema.ast.types.as_record(t)).ok_or(SubstFail)?;
        let rec = self.find_instantiated_decl(prec, n.loc())?;
        let mut ds = DeclSpec::new(n.loc());
        ds.keyword = TagKeyword::Union;
        ds.tag = Some(rec);
        ds.tag_declares = true;
        if self.sema.ast.decls.var(v).is_some_and(|x| x.spec.storage() == VarStorage::Static) {
            ds.storage = Some((StorageSpec::Static, n.loc()));
        }
        let obj = self.sema.act_on_decl_spec_only(&ds).ok_or(SubstFail)?;
        self.copy_local_index(obj, v);
        self.locals.insert(v, super::DeclOrPack::Decl(obj));
        self.sema.note_odr_local_link(obj, v);
        Ok(obj)
    }

    /// The attributes of pattern class definition `def` on `spec`
    /// ([dcl.attr.grammar]/5 appertain to the class; clang
    /// `InstantiateAttrs`): copied, with a dependent `alignas` operand
    /// substituted. A failed operand drops the attribute (diagnosed).
    /// Also used for a data member's attributes (`field_decl`) and a
    /// function's (`function_decl`, `function_spec_signature`).
    pub(crate) fn class_attrs(&mut self, spec: DeclId, def: DeclId) {
        self.copy_attrs(spec, def, false);
    }

    /// `[[deprecated]]` / `__attribute__((deprecated))` /
    /// `__attribute__((unavailable))` of a pattern member class (or member
    /// class template pattern) declaration `pat` on its instantiation `spec`
    /// (clang `TemplateDeclInstantiator::VisitCXXRecordDecl`): other
    /// attributes (`alignas`, `packed`, `availability`, ...) wait until the
    /// definition is instantiated ([`Self::class_body_attrs`]).
    pub(crate) fn member_class_decl_attrs(&mut self, spec: DeclId, pat: DeclId) {
        let ast = &self.sema.ast;
        let nodes: Vec<(AttrId, AttrNode)> = ast
            .lists
            .iter::<AttrId>(ast.attrs.of_decl(pat))
            .map(|a| (a, *ast.attrs.get(a)))
            .filter(|(_, n)| matches!(n.kind, AttrKind::DEPRECATED | AttrKind::UNAVAILABLE))
            .collect();
        if nodes.is_empty() {
            return;
        }
        let existing: Vec<AttrKind> = ast
            .lists
            .iter::<AttrId>(ast.attrs.of_decl(spec))
            .map(|a| ast.attrs.get(a).kind)
            .collect();
        let nodes: Vec<(AttrId, AttrNode)> =
            nodes.into_iter().filter(|(_, n)| !existing.contains(&n.kind)).collect();
        if nodes.is_empty() {
            return;
        }
        let out = self.subst_attr_nodes(spec, pat, &nodes);
        self.sema.builder().append_attrs(spec, &out);
    }

    /// [`Self::class_attrs`] for a class body instantiation (`InstantiateClass`):
    /// when `spec` already carries attributes (for instance `deprecated` /
    /// `unavailable` copied onto a member class declaration or from a class
    /// template's primary declaration), appends `def`'s remaining attributes
    /// without duplicating an existing `deprecated` or `unavailable`.
    pub(crate) fn class_body_attrs(&mut self, spec: DeclId, def: DeclId) {
        let ast = &self.sema.ast;
        if ast.attrs.of_decl(spec) == kiln_ast::ids::ListId::EMPTY {
            self.copy_attrs(spec, def, false);
            return;
        }
        self.copy_annotations(spec, def);
        let ast = &self.sema.ast;
        let existing: Vec<AttrKind> = ast
            .lists
            .iter::<AttrId>(ast.attrs.of_decl(spec))
            .map(|a| ast.attrs.get(a).kind)
            .collect();
        let nodes: Vec<(AttrId, AttrNode)> = ast
            .lists
            .iter::<AttrId>(ast.attrs.of_decl(def))
            .map(|a| (a, *ast.attrs.get(a)))
            .filter(|(_, n)| {
                !matches!(n.kind, AttrKind::VISIBILITY | AttrKind::TYPE_VISIBILITY | AttrKind::MODE)
            })
            .filter(|(_, n)| {
                !matches!(n.kind, AttrKind::DEPRECATED | AttrKind::UNAVAILABLE)
                    || !existing.contains(&n.kind)
            })
            .collect();
        if nodes.is_empty() {
            return;
        }
        let mut out = self.subst_attr_nodes(spec, def, &nodes);
        self.instantiated_pure_const(spec, &mut out);
        self.sema.builder().append_attrs(spec, &out);
    }

    /// The attributes of member function `spec` of a class specialization,
    /// instantiated from pattern member `pat` (clang
    /// `InitFunctionInstantiation` → `InstantiateAttrs`): those of the
    /// pattern's definition when it has been seen, merged with the earlier
    /// declarations' ([`Self::merged_redecl_attrs`]); else `pat`'s own.
    /// `availability` is the chain's effective set. A definition seen
    /// later adds nothing; one whose body is being parsed counts (clang's
    /// `willHaveBody`): it is the latest declaration, as a member is
    /// redeclared outside its class only by a definition ([class.mfct]/1).
    /// spec/sema-templates.md "Attributes of a specialization" (WP-4468,
    /// WP-4505).
    pub(crate) fn member_function_attrs(&mut self, spec: DeclId, pat: DeclId) {
        let latest = self.sema.ast.latest(pat);
        let def = self.sema.ast.definition(pat).unwrap_or(latest);
        match Some(def).filter(|&d| d != pat) {
            None => self.class_attrs(spec, pat),
            Some(def) => {
                self.copy_annotations(spec, pat);
                let mut out = Vec::new();
                for (r, nodes) in self.merged_redecl_attrs(def) {
                    out.extend(self.subst_redecl_attr_nodes(spec, pat, r, &nodes));
                }
                self.instantiated_pure_const(spec, &mut out);
                self.sema.builder().append_attrs(spec, &out);
            }
        }
        self.copy_function_availability(spec, latest);
    }

    /// The attributes an instantiation takes from declaration `def` of a
    /// pattern and its earlier declarations, by declaration, the first one
    /// first: clang's `mergeDeclAttributes` carries an earlier
    /// declaration's attribute onto a later one that has none of its kind.
    /// The exceptions are listed in spec/sema-templates.md "Attributes of a
    /// specialization".
    fn merged_redecl_attrs(&self, def: DeclId) -> Vec<(DeclId, Vec<(AttrId, AttrNode)>)> {
        let ast = &self.sema.ast;
        let own = |d: DeclId| {
            ast.lists
                .iter::<AttrId>(ast.attrs.of_decl(d))
                .map(|a| (a, *ast.attrs.get(a)))
                .filter(|(_, n)| !Self::never_instantiated(n.kind))
        };
        let mut taken: Vec<AttrNode> = Vec::new();
        let mut by_decl: Vec<(DeclId, Vec<(AttrId, AttrNode)>)> = Vec::new();
        let mut cur = Some(def);
        while let Some(r) = cur {
            cur = ast.prev(r);
            let mut nodes: Vec<(AttrId, AttrNode)> = own(r).collect();
            if cur.is_some() {
                // A function type's GNU `noreturn` is the first
                // declaration's; a later one is not merged into it.
                nodes.retain(|(_, n)| !n.is_gnu_noreturn());
            }
            if r == def {
                taken.extend(nodes.iter().map(|&(_, n)| n));
            } else {
                let dependent_alignment = nodes
                    .iter()
                    .map(|(_, n)| n)
                    .chain(&taken)
                    .any(|n| n.kind == AttrKind::ALIGNED && self.dependent_alignment(n));
                nodes.retain(|(_, n)| {
                    let keep = match n.kind {
                        // The strictest alignment wins, so all are taken;
                        // clang `mergeAlignedAttrs` merges none when one is
                        // dependent.
                        AttrKind::ALIGNED => !dependent_alignment,
                        // Never left out, not even the same one (clang
                        // `InheritEvenIfAlreadyPresent`): a note names the
                        // first declaration's.
                        AttrKind::NONNULL | AttrKind::ENABLE_IF | AttrKind::DIAGNOSE_IF => true,
                        AttrKind::FORMAT | AttrKind::AVAILABILITY => {
                            !taken.iter().any(|t| (t.kind, t.a, t.b) == (n.kind, n.a, n.b))
                        }
                        _ => !taken.iter().any(|t| self.sema.same_inherited_attr(t, n)),
                    };
                    if keep {
                        taken.push(*n);
                    }
                    keep
                });
            }
            if !nodes.is_empty() {
                by_decl.push((r, nodes));
            }
        }
        by_decl.reverse();
        by_decl
    }

    /// Whether the operand of `aligned` attribute `n` is dependent.
    fn dependent_alignment(&self, n: &AttrNode) -> bool {
        QualType::from_raw(n.b).is_some_and(|t| self.sema.is_instantiation_dependent_type(t))
            || (n.b == 0
                && ExprId::from_raw(n.a).is_some_and(|e| self.sema.expr_is_value_dependent(e)))
    }

    /// Whether an instantiation never copies attribute kind `k`: clang does
    /// not clone a visibility attribute (`Clone = 0`; codegen reads the
    /// pattern's, spec/codegen.md "Symbol visibility"), and a `mode` is
    /// applied to the substituted type.
    fn never_instantiated(k: AttrKind) -> bool {
        matches!(k, AttrKind::VISIBILITY | AttrKind::TYPE_VISIBILITY | AttrKind::MODE)
    }

    /// [`Self::subst_attr_nodes`] for the attributes `nodes` of
    /// declaration `r` of pattern `pat`. An interned type operand of a later
    /// declaration's `aligned` can also occur in `pat` or in another
    /// attribute: its written occurrence is looked up inside the specifier.
    fn subst_redecl_attr_nodes(
        &mut self,
        spec: DeclId,
        pat: DeclId,
        r: DeclId,
        nodes: &[(AttrId, AttrNode)],
    ) -> Vec<AttrId> {
        if r == pat {
            return self.subst_attr_nodes(spec, r, nodes);
        }
        let mut attrs = Vec::with_capacity(nodes.len());
        let decl_loc = self.sema.ast.decls.get(r).loc();
        for (i, &(id, node)) in nodes.iter().enumerate() {
            if node.kind != AttrKind::ALIGNED {
                attrs.extend(self.subst_attr_nodes(spec, r, &[(id, node)]));
                continue;
            }
            let following = nodes.get(i + 1).map_or(decl_loc, |(_, n)| n.loc);
            let limit = if self.sema.expansion_loc_order(node.loc)
                < self.sema.expansion_loc_order(following)
            {
                following
            } else {
                kiln_source::Loc::INVALID
            };
            let scope = WrittenScope {
                anchor: node.loc,
                side: WrittenSide::Expansion { include_end: false, or_nearest: false },
                bound: node.loc,
                limit,
            };
            attrs.extend(
                self.with_written_scope(scope, |s| s.subst_attr_nodes(spec, r, &[(id, node)])),
            );
        }
        attrs
    }

    /// [`Self::class_attrs`] for function template specialization `spec`
    /// of pattern `pat`, plus every attribute written only on another
    /// declaration of the template seen so far: clang substitutes the
    /// specialization from the latest redeclaration, onto which
    /// `mergeDeclAttributes` carried every earlier one's, so an attribute
    /// added by a later declaration (libc++'s `get` and `any_cast`,
    /// forward-declared without `nodiscard`; a `cold` definition) or
    /// present only on the first applies to calls through any of them
    /// ([dcl.attr.nodiscard]/2). A specialization formed before such a
    /// declaration keeps what it had, as clang's does.
    ///
    /// For a member template instantiated with its class, clang
    /// substitutes from the member declaration made when the class
    /// specialization was instantiated, which carries the attributes of
    /// the declarations seen by then: no attribute written only on an
    /// out-of-line definition seen later applies (libstdc++'s
    /// `basic_string::__resize_and_overwrite` and its `always_inline`,
    /// WP-818; `nodiscard`, `pure`, `const`, `cold`, ..., WP-837).
    /// Declaration ids are allocated in creation order, so the
    /// declarations compare with the instantiated member template by id.
    /// Its function type is the declaration in the class's, so a GNU
    /// `noreturn` of another declaration, part of that type, does not
    /// apply (WP-4505); see [`Sema::drop_later_gnu_noreturn`] for the
    /// other templates.
    /// spec/sema-templates.md "Attributes of a specialization".
    pub(crate) fn function_spec_attrs(&mut self, spec: DeclId, pat: DeclId) {
        let member = self
            .sema
            .ast
            .spec_info(spec)
            .map(|(_, s)| s.template)
            .filter(|&t| self.sema.inst_template(t) != t);
        let late = |r: DeclId| member.is_some_and(|m| r > m);
        if !late(pat) {
            self.copy_attrs(spec, pat, false);
        }
        let ast = &self.sema.ast;
        let latest = ast.redecls_of(pat).take(4096).find(|&r| !late(r));
        let mut have: Vec<AttrKind> = ast
            .lists
            .iter::<AttrId>(ast.attrs.of_decl(spec))
            .map(|a| ast.attrs.get(a).kind)
            .collect();
        let mut extra = Vec::new();
        let mut align = Vec::new();
        for r in ast.redecls_of(pat).take(4096) {
            if r == pat || late(r) || !ast.decls.get(r).has(DeclFlags::HAS_ATTRS) {
                continue;
            }
            for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(r)) {
                let n = ast.attrs.get(a);
                if !have.contains(&n.kind) && !(member.is_some() && n.is_gnu_noreturn()) {
                    if n.kind == AttrKind::ALLOC_ALIGN {
                        have.push(n.kind);
                        align.push((a, *n));
                    } else if Self::merges_unsubstituted(n) {
                        have.push(n.kind);
                        extra.push(a);
                    }
                }
            }
        }
        extra.extend(self.subst_attr_nodes(spec, pat, &align));
        self.sema.builder().append_attrs(spec, &extra);
        if let Some(latest) = latest {
            self.copy_function_availability(spec, latest);
        }
    }

    /// Instantiate the effective availability, including every platform and
    /// the result of redeclaration merges. The instantiated declaration has
    /// no redeclaration chain of its own that could reconstruct this set.
    fn copy_function_availability(&mut self, spec: DeclId, latest: DeclId) {
        let ast = &self.sema.ast;
        if !ast.attrs.has_kind(AttrKind::AVAILABILITY) {
            return;
        }
        let effective = ast.chain_availability(latest);
        let copied: Vec<AttrId> = ast
            .lists
            .iter::<AttrId>(ast.attrs.of_decl(spec))
            .filter(|&a| ast.attrs.get(a).kind == AttrKind::AVAILABILITY)
            .collect();
        if copied.iter().map(|&a| ast.attrs.get(a)).eq(effective.iter().map(|a| &a.node)) {
            return;
        }
        for a in copied {
            self.sema.builder().remove_attr(spec, a);
        }
        let attrs: Vec<AttrId> =
            effective.into_iter().map(|a| self.sema.ast.attrs.push(a.node)).collect();
        self.sema.builder().append_attrs(spec, &attrs);
    }

    /// Whether attribute `n` of another declaration of a function
    /// template carries onto a specialization as written
    /// ([`Self::function_spec_attrs`]): not one [`Self::copy_attrs`]
    /// substitutes (its operands name the template's parameters) or
    /// never clones.
    fn merges_unsubstituted(n: &AttrNode) -> bool {
        let substituted = matches!(
            n.kind,
            AttrKind::ALIGNED
                | AttrKind::AVAILABILITY
                | AttrKind::ENABLE_IF
                | AttrKind::DIAGNOSE_IF
                | AttrKind::VISIBILITY
                | AttrKind::TYPE_VISIBILITY
                | AttrKind::MODE
        ) || (n.kind == AttrKind::ANNOTATE && n.b != 0);
        let dependent_priority = n.flags & AttrNode::PRIORITY_DEPENDENT != 0
            && matches!(n.kind, AttrKind::CONSTRUCTOR | AttrKind::DESTRUCTOR);
        !substituted && !dependent_priority
    }

    /// The `alignas` attributes of pattern variable `def` on its
    /// instantiation `spec` (clang `InstantiateAttrs` for a local
    /// variable; [dcl.align]/1).
    pub(crate) fn var_align_attrs(&mut self, spec: DeclId, def: DeclId) {
        self.copy_attrs(spec, def, true);
    }

    /// The attributes of a static data member's out-of-line definition
    /// `def` on its instantiation `spec`, a redeclaration of the member the
    /// class specialization declared with the earlier declaration's own
    /// (clang `InstantiateVariableDefinition` → `InstantiateAttrs`): taken
    /// whenever the definition is instantiated, also one written after the
    /// class was. spec/sema-templates.md "Attributes of a specialization"
    /// (WP-4505).
    pub(crate) fn static_member_def_attrs(&mut self, spec: DeclId, def: DeclId, member: DeclId) {
        let ast = &self.sema.ast;
        let nodes: Vec<(AttrId, AttrNode)> = ast
            .lists
            .iter::<AttrId>(ast.attrs.of_decl(def))
            .map(|a| (a, *ast.attrs.get(a)))
            .filter(|(_, n)| !Self::never_instantiated(n.kind))
            .collect();
        if nodes.is_empty() {
            return;
        }
        let mut out = self.subst_redecl_attr_nodes(spec, member, def, &nodes);
        if nodes.iter().any(|(_, n)| n.kind == AttrKind::ALIGNED) {
            self.sema.finish_decl_alignment(spec, &mut out);
        }
        self.sema.check_section_redecl(Some(spec), &out);
        self.sema.builder().append_attrs(spec, &out);
    }

    /// Copies `def`'s attributes onto `spec`: only `aligned`/`cleanup`/
    /// `annotate` when `only_aligned`. A `cleanup` function is found
    /// again in the instantiation ([`Self::subst_attr_nodes`]).
    fn copy_attrs(&mut self, spec: DeclId, def: DeclId, only_aligned: bool) {
        self.copy_annotations(spec, def);
        let ast = &self.sema.ast;
        let list = ast.attrs.of_decl(def);
        let nodes: Vec<(AttrId, AttrNode)> = ast
            .lists
            .iter::<AttrId>(list)
            .map(|a| (a, *ast.attrs.get(a)))
            // A local variable's `cleanup` names a function, not a dependent
            // entity (WP-807), found again in the instantiation (WP-5148);
            // clang's `annotate` is lowered on every instantiated variable
            // (WP-1113); a `#pragma clang section` one is cloned (WP-1744);
            // so is a member typedef's or a function pointer's
            // `warn_unused_result`, which a call through it reads (WP-1837).
            .filter(|(_, n)| {
                !only_aligned
                    || matches!(
                        n.kind,
                        AttrKind::ALIGNED
                            | AttrKind::CLEANUP
                            | AttrKind::ANNOTATE
                            | AttrKind::PRAGMA_CLANG_SECTION
                            | AttrKind::NODISCARD
                    )
            })
            // clang does not clone a visibility attribute (`Clone = 0`):
            // codegen reads the pattern's (spec/codegen.md "Symbol
            // visibility"); a `mode` is applied to the substituted type.
            .filter(|(_, n)| !Self::never_instantiated(n.kind))
            .collect();
        if nodes.is_empty() || ast.attrs.of_decl(spec) != kiln_ast::ids::ListId::EMPTY {
            return;
        }
        let mut out = self.subst_attr_nodes(spec, def, &nodes);
        self.instantiated_pure_const(spec, &mut out);
        let _ = self.sema.builder().attach_attrs(spec, &out);
    }

    /// The attributes of pattern parameter `p` for its instantiation
    /// `np` (clang `SubstParmVarDecl` → `InstantiateAttrs`, WP-2476):
    /// each copied, inherited ones too, with a dependent argument
    /// substituted ([`Self::subst_attr_nodes`]); not a `mode` (applied
    /// to the substituted type, `Sema::apply_pattern_mode`) or a
    /// visibility. Fresh nodes for every call, so the elements of an
    /// expanded pack have their own.
    pub(crate) fn param_attrs(&mut self, np: DeclId, p: DeclId) -> Vec<AttrId> {
        self.param_attrs_matching(np, p, |_| true)
    }

    /// Instantiates only the requested kinds of parameter attributes.
    pub(crate) fn param_attrs_matching(
        &mut self,
        np: DeclId,
        p: DeclId,
        keep: impl Fn(AttrKind) -> bool,
    ) -> Vec<AttrId> {
        let ast = &self.sema.ast;
        if !ast.decls.get(p).has(DeclFlags::HAS_ATTRS) {
            return Vec::new();
        }
        let nodes: Vec<(AttrId, AttrNode)> = ast
            .lists
            .iter::<AttrId>(ast.attrs.of_decl(p))
            .map(|a| (a, *ast.attrs.get(a)))
            .filter(|(_, n)| {
                keep(n.kind)
                    && !matches!(
                        n.kind,
                        AttrKind::VISIBILITY | AttrKind::TYPE_VISIBILITY | AttrKind::MODE
                    )
            })
            .collect();
        self.subst_attr_nodes(np, p, &nodes)
    }

    /// Runs `f` with an active CWG 1558 clang-divergence note on the
    /// innermost instantiation frame when `active` holds (WP-4191).
    pub(crate) fn with_cwg1558_clang_note<R>(
        &mut self,
        shape: &'static str,
        loc: kiln_source::Loc,
        active: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let idx = active.then(|| self.sema.inst.stack.frames.len().checked_sub(1)).flatten();
        if let Some(i) = idx {
            self.sema.inst.stack.frames[i].cwg1558_clang_notes.push((shape, loc));
        }
        let r = f(self);
        if let Some(i) = idx
            && let Some(frame) = self.sema.inst.stack.frames.get_mut(i)
        {
            frame.cwg1558_clang_notes.pop();
        }
        r
    }

    /// Fresh copies of the attribute `nodes` of pattern declaration `def`
    /// for its instantiation `spec`, each dependent argument substituted
    /// (clang `InstantiateAttrs`); one whose substitution fails is
    /// dropped (diagnosed).
    #[allow(
        clippy::too_many_lines,
        reason = "substitutes dependent attribute operands across alignas and GNU/C++ attrs"
    )]
    fn subst_attr_nodes(
        &mut self,
        spec: DeclId,
        def: DeclId,
        nodes: &[(AttrId, AttrNode)],
    ) -> Vec<AttrId> {
        let mut out = Vec::new();
        for &(id, node) in nodes {
            if node.kind == AttrKind::ALLOC_ALIGN
                && !self.sema.check_instantiated_alloc_align(spec, id, node)
            {
                continue;
            }
            if node.kind == AttrKind::ALIGNED {
                // An operand an image has not filled in yet (WP-1369,
                // bmi_image/alignfix.rs).
                if node.a == 0
                    && node.b == 0
                    && let Some(p) = self.image_aligned_placeholder(id, node)
                {
                    out.push(p);
                    continue;
                }
                // `alignas(Ts...)` is one attribute per element
                // ([dcl.align]/1, [temp.variadic]/5; clang
                // `instantiateDependentAlignedAttr`); the strictest wins.
                if let Some(t) = QualType::from_raw(node.b) {
                    let cwg1558 = self.sema.is_instantiation_dependent_type(t)
                        && !self.sema.ast.types.is_dependent(t);
                    let Ok(ts) = self.with_cwg1558_clang_note("alignas", node.loc, cwg1558, |s| {
                        s.expand_types(&[t], node.loc)
                    }) else {
                        continue;
                    };
                    for t in ts {
                        // [dcl.align]/3: each substituted type-id is an
                        // `alignof` operand, so it is complete; reported
                        // at the attribute (clang `CheckAlignasTypeArgument`
                        // from `instantiateDependentAlignedAttr`).
                        if !self.sema.with_selection_place(
                            Some(crate::performer::Performer::unswept(
                                crate::performer::SiteKind::SpecReplay,
                            )),
                            |s| s.check_alignas_type_operand(t, node.loc),
                        ) {
                            continue;
                        }
                        let n = AttrNode { b: t.to_raw(), ..node };
                        out.push(self.sema.ast.attrs.push(n));
                    }
                    continue;
                } else if let Some(e) = ExprId::from_raw(node.a) {
                    let deps = self.sema.ast.exprs.get(e).deps();
                    let cwg1558 = deps.contains(kiln_ast::expr::ExprDeps::INSTANTIATION)
                        && !deps.contains(kiln_ast::expr::ExprDeps::TYPE)
                        && !deps.contains(kiln_ast::expr::ExprDeps::VALUE);
                    let Ok(es) = self.with_cwg1558_clang_note("alignas", node.loc, cwg1558, |s| {
                        s.constant_expand_exprs(&[e])
                    }) else {
                        continue;
                    };
                    for e in es {
                        let Some(e) = self.sema.check_alignment_expr(e, node.loc, node.syntax)
                        else {
                            continue;
                        };
                        let n = AttrNode { a: e.raw(), ..node };
                        out.push(self.sema.ast.attrs.push(n));
                    }
                    continue;
                }
            }
            if node.flags & AttrNode::PRIORITY_DEPENDENT != 0
                && matches!(node.kind, AttrKind::CONSTRUCTOR | AttrKind::DESTRUCTOR)
            {
                // clang 22 `instantiateDependentConstructorAttr` (WP-807).
                let Some(e) = ExprId::from_raw(node.a) else { continue };
                let Ok(es) = self.constant_expand_exprs(&[e]) else { continue };
                if let [e] = es[..]
                    && let Some(n) = self.sema.instantiate_ctor_dtor_priority(node, e)
                {
                    out.push(self.sema.ast.attrs.push(n));
                }
                continue;
            }
            if matches!(node.kind, AttrKind::ENABLE_IF | AttrKind::DIAGNOSE_IF) {
                // Its condition names the instantiation's parameters.
                if let Some(n) = self.enable_if_cond(spec, def, node) {
                    out.push(self.sema.ast.attrs.push(n));
                }
                continue;
            }
            if node.kind == AttrKind::ANNOTATE && node.b != 0 {
                // clang `instantiateDependentAnnotationAttr`: the other
                // arguments are substituted, then constant-folded (WP-954).
                let args = self.sema.annotate_args(&node);
                if args.iter().any(|&e| self.sema.expr_is_value_dependent(e)) {
                    let Ok(es) = self.expand_exprs(&args) else { continue };
                    let shown = self.sema.attr_shown(&node, "annotate");
                    let Some(es) = self.sema.check_annotate_args(&shown, &es) else { continue };
                    let b = self.sema.ast.lists.push(&es).raw();
                    out.push(self.sema.ast.attrs.push(AttrNode { b, ..node }));
                    continue;
                }
            }
            if node.kind == AttrKind::ALIGN_VALUE
                && node.flags & AttrNode::ALIGN_VALUE_DEPENDENT != 0
            {
                // clang `instantiateDependentAlignValueAttr` (WP-2476).
                let Some(e) = ExprId::from_raw(node.a) else { continue };
                let Ok(e) = self.constant_operand(e) else { continue };
                if let Some(n) = self.sema.instantiate_align_value(node, e) {
                    out.push(self.sema.ast.attrs.push(n));
                }
                continue;
            }
            if node.kind == AttrKind::CLEANUP
                && node.is_checked()
                && let Some(f) = DeclId::from_raw(node.a)
            {
                // The function a checked `cleanup` names is the one the
                // instantiation declared from it ([temp.inst]/3: a
                // member of the current instantiation or of a local
                // class, a block-scope function declaration), not the
                // template definition's; a namespace-scope function is
                // itself. The scope's exit calls it, so it is referenced
                // and used, as at the check (`cleanup_function`): a
                // specialization's member is instantiated, and the use is
                // recorded `Implicit` (spec/ast.md §29.6.5, D3). When no
                // mapping is found the copy keeps the definition's function.
                let at = kiln_source::Loc::from_raw(node.b);
                let Ok(x) = self.instantiated_cleanup_fn(f, at) else { continue };
                let x = x.unwrap_or(f);
                if x != f {
                    // Checked as at the definition: a deleted function or
                    // unsatisfied constraints drop the copy.
                    if !self.sema.check_instantiated_cleanup_fn(x, at) {
                        continue;
                    }
                    self.sema.mark_function_referenced(x, at);
                    self.sema.mark_used_at(x, at, kiln_ast::odr_uses::OdrUseKind::Implicit);
                }
                out.push(self.sema.ast.attrs.push(AttrNode { a: x.raw(), ..node }));
                continue;
            }
            out.push(self.sema.ast.attrs.push(node));
        }
        out
    }

    /// The function the instantiation declared from pattern function `f`,
    /// named by a `cleanup` argument at `at` ([`Self::subst_attr_nodes`]),
    /// or `None` when there is no mapping. A specialization of a member
    /// function template of a templated class (`sf<char>`) is
    /// the specialization of the instantiation's member template for the
    /// substituted arguments ([temp.inst]/3, [temp.spec.general]/1): one
    /// that already exists (an explicit specialization, one an earlier use
    /// declared) is found, else it is declared, once its associated
    /// constraints are satisfied ([temp.names]/9; `Err` after "not a
    /// single function", as at the definition). Any other function is
    /// [`Self::find_instantiated_decl`]'s.
    fn instantiated_cleanup_fn(
        &mut self,
        f: DeclId,
        at: kiln_source::Loc,
    ) -> Result<Option<DeclId>, ()> {
        let Some((ft, args)) = self.sema.ast.spec_info(f).map(|(_, s)| (s.template, s.args)) else {
            return Ok(self.find_instantiated_decl(f, at).ok());
        };
        if self.sema.kind_of(ft) != DeclKind::FunctionTemplate
            || !self.sema.ast.decls.get(ft).has(DeclFlags::DEPENDENT_CTX)
        {
            return Ok(Some(f));
        }
        let Some(it) = self.find_instantiated_decl(ft, at).ok().filter(|&it| it != ft) else {
            return Ok(None);
        };
        let Ok(sugared) = self.args(args, at) else { return Ok(None) };
        let ty = &self.sema.ast.types;
        let canonical = ty.canonical_args(sugared);
        if ty.args(sugared).len() != self.sema.template_params(it).len()
            || ty.arg_list_flags(canonical).intersects(
                kiln_ast::types::TypeFlags::DEPENDENT | kiln_ast::types::TypeFlags::UNEXPANDED_PACK,
            )
        {
            return Ok(None);
        }
        match self.sema.function_template_args_satisfied(it, sugared, at) {
            Some(true) => {}
            Some(false) => {
                self.sema.diagnose_unsatisfied_cleanup_spec(it, at);
                return Err(());
            }
            None => return Err(()),
        }
        let conv = crate::templ::args::ConvertedArgs { sugared, canonical, by_address: false };
        Ok(self.sema.get_function_spec(it, &conv, at).ok())
    }

    /// A `const` / `pure` function whose substituted result is `void`
    /// (clang `CheckFunctionDeclaration` on the instantiation, in the
    /// specialization's own context when it is deduced; WP-1838).
    fn instantiated_pure_const(&mut self, spec: DeclId, out: &mut Vec<AttrId>) {
        if !self.sema.kind_of(spec).is_function() {
            return;
        }
        let mut done = false;
        let _ = self.sema.as_spec_instantiation(spec, |s| {
            s.check_pure_const(spec, out);
            done = true;
        });
        if !done {
            self.sema.check_pure_const(spec, out);
        }
    }
}
