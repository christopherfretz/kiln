//! The first name of a member access's qualifier in the object's class
//! ([basic.lookup.qual.general]/2-3; spec/sema-templates.md "The first name
//! of a member access's qualifier", WP-5792).

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprFlags, ExprKind, UnaryOp};
use kiln_ast::ids::NnsId;
use kiln_ast::types::TypeView;
use kiln_ast::written_refs::DependentBaseAnswer;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::lookup::{Found, LookupKind};

/// What the lookup of the first name `N` of `x.N::...::m` in the class of
/// the object `x` finds ([`Sema::lookup_object_class_qualifier`]).
#[derive(Clone, Debug)]
pub(crate) enum ObjectClassQualifier {
    /// The class and its bases declare no `N` that is a type, a template or
    /// a namespace: the definition context's `N` stands.
    NotFound,
    /// `N` is this declaration of the class or a base.
    Found {
        /// The class, enumeration or template `N` names, through typedefs
        /// and using-declarations.
        entity: DeclId,
        /// The lookup's result: the declaration found, and the class it was
        /// looked up in.
        found: Found,
    },
    /// `N` is found in two base classes as different entities
    /// ([class.member.lookup]/6).
    Ambiguous(Found),
    /// Not decided here: the object's type is dependent or no class, or its
    /// class is incomplete or still has a dependent base.
    NotKnown,
}

/// The object of a member access in a template's pattern, for the lookup
/// of its qualifier's first component in the instantiation
/// ([`Sema::pattern_object`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum PatternObject {
    /// A known class: the definition's qualifier stands.
    Known,
    /// Type-dependent, no class known.
    Dependent,
    /// A member or local class of the template: known, but another one in a
    /// specialization ([`Sema::is_open_object_class`]).
    Class,
    /// The same for `x` of `x->` when `x` itself has the class.
    ArrowClass,
    /// A class template specialization written out (`C<T>`, `C<T *>`; the
    /// type as written): the current instantiation inside the template or
    /// partial specialization that it names.
    Spec(QualType),
}

impl Sema<'_, '_> {
    /// Looks up `name`, the first name of a member access's qualifier, in
    /// the class of an object of type `obj` (the pointee for `->`)
    /// ([basic.lookup.qual.general]/2). A pure query: it completes and
    /// instantiates nothing and diagnoses nothing. The member access itself
    /// completes the object's class ([expr.ref]/4), so a caller that acts on
    /// the answer asks after that; before it an incomplete class answers
    /// [`ObjectClassQualifier::NotKnown`].
    pub(crate) fn lookup_object_class_qualifier(
        &self,
        obj: QualType,
        name: Symbol,
    ) -> ObjectClassQualifier {
        if self.ast.types.is_dependent(obj) {
            return ObjectClassQualifier::NotKnown;
        }
        let Some(rec) = self.ast.types.as_record(obj) else {
            return ObjectClassQualifier::NotKnown;
        };
        let Some(def) = self.ast.definition(rec) else {
            return ObjectClassQualifier::NotKnown;
        };
        // Defensive: a class that still has such a base is asked again by the
        // instantiation that knows it.
        if self.has_dependent_bases_fail_closed(def, 0) {
            return ObjectClassQualifier::NotKnown;
        }
        self.lookup_qualifier_in_class(def, name)
    }

    /// [`Sema::lookup_object_class_qualifier`] for the object of a member
    /// access that is being substituted, whose class `c` may be one of a
    /// template that is still to be instantiated (a local class in a
    /// generic lambda, `struct L : T`, once `T` is known): unless another
    /// instantiation can change the answer ([`Sema::is_open_object_class`]),
    /// it is the class's.
    pub(crate) fn lookup_substituted_object_qualifier(
        &self,
        obj: QualType,
        name: Symbol,
    ) -> ObjectClassQualifier {
        match self.lookup_object_class_qualifier(obj, name) {
            ObjectClassQualifier::NotKnown => {}
            known => return known,
        }
        let Some(c) = self.plain_object_class(obj, false) else {
            return ObjectClassQualifier::NotKnown;
        };
        match self.ast.definition(c) {
            Some(def) if !self.is_open_object_class(c, None) => {
                self.lookup_qualifier_in_class(def, name)
            }
            _ => ObjectClassQualifier::NotKnown,
        }
    }

    /// `name` before `::` in the class defined by `def`, whose bases are
    /// all known.
    fn lookup_qualifier_in_class(&self, def: DeclId, name: Symbol) -> ObjectClassQualifier {
        let found = self.lookup_in_class(def, name, LookupKind::Nested);
        // Defensive: forming the specifier from the same result diagnoses it too.
        if found.ambiguity.is_some() || self.is_ambiguous_nested_lookup(&found) {
            return ObjectClassQualifier::Ambiguous(found);
        }
        match found.decls.first() {
            Some(&d) => {
                ObjectClassQualifier::Found { entity: self.qualifier_name_entity(d), found }
            }
            // A member declared later may still be named `name`. Defensive: the
            // callers treat `NotKnown` and `NotFound` alike.
            None if self.is_being_defined(def) => ObjectClassQualifier::NotKnown,
            None => ObjectClassQualifier::NotFound,
        }
    }

    /// Whether the first name of the qualifier of `x.N::m` (`arrow`:
    /// `x->N::m`) is looked up again in the object's class at instantiation
    /// although that class is known: `x` is of a member or local class of a
    /// template in which the instantiation can find another `N`
    /// ([`Sema::is_open_object_class`]), or was reached in a way that an
    /// instantiation can change ([`Sema::is_unsettled_object`]). `qual` is
    /// the qualifier as the definition resolved it. An object of a type that
    /// names no class yet (`T`) is not this query's.
    pub(crate) fn object_class_qualifier_open(&self, x: ExprId, arrow: bool, qual: NnsId) -> bool {
        let unsettled = self.is_unsettled_object(x, arrow);
        let class = self.plain_object_class(self.ety(x), arrow);
        if !unsettled && class.is_none() {
            return false;
        }
        let mut root = qual;
        while let Some(p) = self.ast.types.nns_prefix(root) {
            root = p;
        }
        // `::N::m`, `TB<int>::m`, `decltype(e)::m`: no name that the class is
        // searched for again.
        self.nns_component_decl(root).is_some_and(|n| {
            unsettled || class.is_some_and(|c| self.is_open_object_class(c, Some(n)))
        })
    }

    /// Whether the object of `x.` (`arrow`: `x->`), of a class of a template,
    /// is one whose type clang does not know at the definition, although it
    /// is computed here ([`Self::is_unsettled_expr`]).
    pub(crate) fn is_unsettled_object(&self, x: ExprId, arrow: bool) -> bool {
        self.is_unsettled_object_in(x, arrow, &|ty| {
            self.current_instantiation_record(ty)
                .is_some_and(|c| self.is_template_pattern_class(c) || self.encloses(c, self.ctx))
        })
    }

    /// [`Sema::is_unsettled_object`] with `current` telling which dependent
    /// class types are the current instantiation: an instantiation asks for
    /// its pattern's expression, whose classes do not enclose the context.
    pub(crate) fn is_unsettled_object_in(
        &self,
        x: ExprId,
        arrow: bool,
        current: &dyn Fn(QualType) -> bool,
    ) -> bool {
        if self.is_err_expr(x) {
            return false;
        }
        let t = &self.ast.types;
        let bt = self.ety(x);
        let obj = match t.pointee(bt).or_else(|| t.element(bt)) {
            Some(o) if arrow => o,
            _ => bt,
        };
        t.is_dependent(obj) && self.is_unsettled_expr(x, current)
    }

    /// Whether expression `e` has clang's `<dependent type>` although its
    /// type is computed here (clang's `LookupMemberExpr`,
    /// `CreateOverloadedUnaryOp`, `CreateOverloadedBinOp`):
    ///
    /// - a member `x.m` of an `x` that is itself such an expression, or whose
    ///   class is not the current instantiation (`h.p` with a member class
    ///   `H` or a local class): a specialization of `H` can declare another
    ///   `m` ([temp.dep.type]/10.3);
    /// - the result of `&` or of a binary or conditional operator on an
    ///   operand of dependent type or itself such an expression;
    /// - an element at such an index.
    ///
    /// Parentheses, `*`, `++`, `--` and a statement expression keep the
    /// property of their operand. `false` for what names its type: `this`,
    /// a variable, a cast, a new-expression.
    fn is_unsettled_expr(&self, mut e: ExprId, current: &dyn Fn(QualType) -> bool) -> bool {
        let x = &self.ast.exprs;
        let t = &self.ast.types;
        let type_dependent =
            |e: ExprId| t.is_dependent(self.ety(e)) || self.is_unsettled_expr(e, current);
        loop {
            e = match x.get(e).kind() {
                ExprKind::UnaryOperator if x.unary_op(e) == UnaryOp::AddrOf => {
                    return type_dependent(x.operand(e));
                }
                ExprKind::UnaryOperator
                | ExprKind::ParenExpr
                | ExprKind::ConstantExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups => x.operand(e),
                ExprKind::BinaryOperator => return x.operands(e).into_iter().any(type_dependent),
                ExprKind::ConditionalOperator => {
                    return x.cond_arms(e).into_iter().any(type_dependent);
                }
                ExprKind::CompoundAssignOperator | ExprKind::BinaryConditionalOperator => {
                    return t.is_dependent(self.ety(e));
                }
                ExprKind::ArraySubscriptExpr => {
                    let [a, b] = x.operands(e);
                    let is_index = |i: ExprId| {
                        let ty = self.ety(i);
                        !t.is_pointer(ty) && !t.is_array(ty)
                    };
                    let (array, index) = if is_index(a) { (b, a) } else { (a, b) };
                    if type_dependent(index) {
                        return true;
                    }
                    array
                }
                ExprKind::StmtExpr => match self.stmt_expr_result(x.stmt_expr_body(e)) {
                    Some(r) => r,
                    None => return false,
                },
                ExprKind::GenericSelectionExpr => match x.selected_operand(e) {
                    Some(r) => r,
                    None => return false,
                },
                ExprKind::MemberExpr => {
                    let b = x.operand(e);
                    let bt = self.ety(b);
                    let class = if x.get(e).has(ExprFlags::ARROW) {
                        t.pointee(bt).unwrap_or(bt)
                    } else {
                        bt
                    };
                    // `m` of an anonymous union is a member of its class.
                    let anonymous =
                        t.as_record(class).is_some_and(|c| self.ast.is_anonymous_record(c));
                    if !anonymous && t.is_dependent(class) && !current(class) {
                        return true;
                    }
                    b
                }
                _ => return false,
            };
        }
    }

    /// Whether the unsettled object `x` ([`Self::is_unsettled_object`]) has
    /// the class computed for it in every instantiation: `x` is reached from a settled
    /// expression through data members, `*` and built-in subscripts only,
    /// and each member is declared in the class of its object, or that class
    /// has no base of dependent type and is no member class that an explicit
    /// specialization can replace. `e.p` with `struct Dep : T, virtual K`
    /// and `p` in `K` is not such an object: a `p` of `T` can hide it
    /// ([class.member.lookup]/4).
    pub(crate) fn is_object_through_members(&self, x: ExprId) -> bool {
        let t = &self.ast.types;
        let current = |ty| {
            self.current_instantiation_record(ty)
                .is_some_and(|c| self.is_template_pattern_class(c) || self.encloses(c, self.ctx))
        };
        let unsettled = |e| self.is_unsettled_expr(e, &current);
        let ex = &self.ast.exprs;
        let mut e = x;
        loop {
            e = match ex.get(e).kind() {
                ExprKind::ParenExpr | ExprKind::ImplicitCastExpr => ex.operand(e),
                ExprKind::UnaryOperator if ex.unary_op(e) == UnaryOp::Deref => ex.operand(e),
                ExprKind::ArraySubscriptExpr => {
                    let [a, b] = ex.operands(e);
                    let plain = |i: ExprId| !t.is_dependent(self.ety(i)) && !unsettled(i);
                    match (plain(a), plain(b)) {
                        (false, true) => a,
                        (true, false) => b,
                        _ => return false,
                    }
                }
                ExprKind::MemberExpr => {
                    let mut b = ex.operand(e);
                    // The object as written, not converted to the member's class.
                    while ex.get(b).kind() == ExprKind::ImplicitCastExpr {
                        b = ex.operand(b);
                    }
                    let bt = self.ety(b);
                    let class = t.pointee(bt).or_else(|| t.element(bt)).unwrap_or(bt);
                    let Some(c) = self.current_instantiation_record(class).or(t.as_record(class))
                    else {
                        return false;
                    };
                    let def = self.ast.definition(c).unwrap_or(c);
                    if self.is_specializable_member_class(def) && !self.encloses(def, self.ctx) {
                        return false;
                    }
                    let own = self
                        .ast
                        .decls
                        .get(ex.decl(e))
                        .ctx()
                        .is_some_and(|x| self.ast.first(x) == self.ast.first(c));
                    if !own && self.dependent_base_answer(def, 0) != DependentBaseAnswer::No {
                        return false;
                    }
                    b
                }
                _ => return !unsettled(e),
            };
        }
    }

    /// What the class of the object of `x.N::m` (`arrow`: `x->N::m`), with
    /// `x` of type `bt` in a template's pattern and not
    /// [unsettled](Sema::is_unsettled_object), is to the lookup of `N` in
    /// an instantiation.
    ///
    /// `x->` on a class object `x` is decided by the class of `x`, not by
    /// what its `operator->` returns (as clang's
    /// `ActOnStartCXXMemberReference`): the current instantiation keeps the
    /// definition's `N`, any other object is looked up again.
    pub(crate) fn pattern_object(&self, bt: QualType, arrow: bool) -> PatternObject {
        let t = &self.ast.types;
        let of_class = arrow && !t.is_pointer(bt);
        // As written: canonical arguments do not name the parameters.
        let obj = if arrow && !of_class { self.pointee_sugared(bt).unwrap_or(bt) } else { bt };
        if !t.is_dependent(obj) {
            return PatternObject::Known;
        }
        if t.as_record(obj).is_some() {
            // `None`: the current instantiation (`*this`, an object of the
            // enclosing class or of a friend's).
            return match self.plain_object_class(obj, false) {
                Some(_) if of_class => PatternObject::ArrowClass,
                Some(_) => PatternObject::Class,
                None => PatternObject::Known,
            };
        }
        let canon = t.canonical(obj);
        let spec = [obj, canon].into_iter().any(|ty| {
            matches!(t.view(ty.ty()), TypeView::TemplateSpecialization { name, .. }
                if t.template_decl(name).is_some_and(|d| self.kind_of(d) == DeclKind::ClassTemplate))
        });
        if spec { PatternObject::Spec(obj) } else { PatternObject::Dependent }
    }

    /// Whether the current context is in class `c`, or in a friend defined in
    /// it (whose own context is the namespace).
    pub(crate) fn encloses_with_friends(&self, c: DeclId) -> bool {
        let c = self.ast.first(c);
        let mut cur = Some(self.ctx);
        for _ in 0..10_000 {
            let Some(d) = cur else { return false };
            if self.ast.first(d) == c {
                return true;
            }
            // A specialization of a friend template: the template is in `c`.
            let d = self.ast.spec_info(d).map_or(d, |(_, i)| i.template);
            cur = self.ast.decls.lexical_ctx(d);
        }
        false
    }

    /// The class an object of type `bt` (its pointee for `arrow`) has, when
    /// its type is a class that is neither a template's pattern nor a
    /// specialization.
    pub(crate) fn plain_object_class(&self, bt: QualType, arrow: bool) -> Option<DeclId> {
        let t = &self.ast.types;
        let obj = if !arrow {
            bt
        } else if t.is_pointer(bt) {
            t.pointee(bt)?
        } else {
            // Defensive: the elements of a vector or `_Complex` are no class.
            t.element(bt).filter(|_| t.is_array(bt))?
        };
        match t.view(t.canonical(obj).ty()) {
            TypeView::Record(c) => Some(c),
            _ => None,
        }
    }

    /// Whether a specialization can find another entity than the definition
    /// does for a name looked up in class `c`, the class of a member
    /// access's object ([temp.dep.type]): `c` is declared in a template, is
    /// not the current instantiation here (`self.ctx` is not in it), and
    ///
    /// - is incomplete, or
    /// - is (or is nested in) a named member class of a class template, which
    ///   can be explicitly specialized ([temp.dep.type]/10.3,
    ///   [temp.expl.spec]/1), or
    /// - has a base, at any depth, that is dependent or itself such a class.
    ///
    /// A complete local class without such a base has the same members in
    /// every instantiation: the definition's lookup is final. `name`, if
    /// known, is what the definition found: a member that a local class
    /// declares itself hides the bases' ([class.member.lookup]/4).
    pub(crate) fn is_open_object_class(&self, c: DeclId, name: Option<DeclId>) -> bool {
        self.open_object_class(c, name, 0)
    }

    fn open_object_class(&self, c: DeclId, name: Option<DeclId>, depth: u32) -> bool {
        if depth > 64 {
            return true;
        }
        let templated =
            |d: DeclId| self.ast.decls.get(d).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX);
        let def = self.ast.definition(c);
        if !templated(self.ast.first(c)) && !def.is_some_and(templated) {
            return false;
        }
        // The pattern of a class template or partial specialization is named
        // as a class only as the current instantiation, also in the body of
        // a friend, whose context is the namespace.
        if self.is_template_pattern_class(c) || self.encloses(c, self.ctx) {
            // The object itself: the definition's answer stands. As a base
            // class, its own bases decide.
            return depth > 0 && def.is_none_or(|d| self.has_open_base(d, depth));
        }
        let Some(def) = def else { return true };
        if self.is_specializable_member_class(def) {
            return true;
        }
        if let Some(n) = name
            && self.ast.decls.get(n).ctx().is_some_and(|x| self.ast.first(x) == self.ast.first(c))
        {
            return false;
        }
        self.has_open_base(def, depth)
    }

    /// Whether `c` is the pattern of a class template or of a class template
    /// partial specialization.
    pub(crate) fn is_template_pattern_class(&self, c: DeclId) -> bool {
        [Some(self.ast.first(c)), self.ast.definition(c)].into_iter().flatten().any(|d| {
            self.ast.described_template(d).is_some() || self.ast.partial_spec_info(d).is_some()
        })
    }

    fn has_open_base(&self, def: DeclId, depth: u32) -> bool {
        self.ast.decls.bases(def, &self.ast.lists).any(|b| {
            // A class template's pattern named here (`struct L : C` in `C`).
            match self.current_instantiation_record(b.ty) {
                Some(r) => self.open_object_class(r, None, depth + 1),
                None => self.is_dependent_type(b.ty),
            }
        })
    }

    /// Whether `c`, or a class it is nested in that does not enclose
    /// `self.ctx`, is a named member class of a class template (not of a
    /// local class): an explicit specialization can replace it.
    fn is_specializable_member_class(&self, c: DeclId) -> bool {
        if self.is_local_class(c) {
            return false;
        }
        let mut cur = c;
        for _ in 0..1024 {
            let Some(outer) = self.ast.decls.get(cur).ctx() else { return false };
            if self.kind_of(outer) != DeclKind::CXXRecord {
                return false;
            }
            if !self.ast.decls.get(cur).name().is_empty() {
                return true;
            }
            cur = outer;
            if self.encloses(cur, self.ctx) {
                return false;
            }
        }
        true
    }

    /// The entity declaration `d`, found for a name before `::`, names.
    fn qualifier_name_entity(&self, d: DeclId) -> DeclId {
        match self.kind_of(d) {
            DeclKind::Namespace => self.ast.first(d),
            // Defensive: a class has no such member.
            DeclKind::NamespaceAlias => self.ast.resolve_alias(d),
            DeclKind::CXXRecord | DeclKind::Enum => self.ast.definition(d).unwrap_or(d),
            _ => self.type_name_qualifier(d),
        }
    }
}
