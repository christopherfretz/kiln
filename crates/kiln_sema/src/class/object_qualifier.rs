//! The first name of a member access's qualifier in the object's class
//! ([basic.lookup.qual.general]/2-3; spec/sema-templates.md "The first name
//! of a member access's qualifier", WP-5792).

use kiln_ast::decl::{DeclKind, VarPlaceholder};
use kiln_ast::expr::{ExprFlags, ExprKind, UnaryOp};
use kiln_ast::ids::NnsId;
use kiln_ast::types::{Nns, TypeView};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::lookup::{Found, LookupKind};
use crate::using::Qualifier;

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
    /// `x->N::m`), with `x` of type `bt`, is looked up again in the object's
    /// class at instantiation although that class is known: `x` is of a
    /// member or local class of a template in which the instantiation can
    /// find another `N` ([`Sema::is_open_object_class`]). `qual` is the
    /// qualifier as the definition resolved it. An object of a type that
    /// names no class yet (`T`) is not this query's.
    pub(crate) fn object_class_qualifier_open(
        &self,
        bt: QualType,
        arrow: bool,
        qual: NnsId,
    ) -> bool {
        let Some(c) = self.plain_object_class(bt, arrow) else { return false };
        let mut root = qual;
        while let Some(p) = self.ast.types.nns_prefix(root) {
            root = p;
        }
        // `::N::m`, `TB<int>::m`, `decltype(e)::m`: no name that the class is
        // searched for again.
        self.nns_component_decl(root).is_some_and(|n| self.is_open_object_class(c, Some(n)))
    }

    /// What the class of the object of `x.N::m` (`arrow`: `x->N::m`), with
    /// `x` of type `bt` in a template's pattern, is to the lookup of `N` in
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

    /// Whether class `c`, the class of a member access's object, is the
    /// current instantiation ([temp.dep.type]/1), or a declarator qualified
    /// with it is being parsed. In the body of a friend defined in a member
    /// class, whose scope is open too, that class is not (as clang, which
    /// goes by the friend's own context; g++ says it is).
    pub(crate) fn is_current_object_class(&self, c: DeclId) -> bool {
        self.is_template_pattern_class(c)
            || self.encloses(c, self.ctx)
            // The second half is a safeguard: no program is known that needs it.
            || self.in_declarator_scope_of(c) && !self.encloses_with_friends(c)
    }

    /// Whether an instantiation can find, in the class `c` of a member
    /// access's object, a name that the definition does not find there
    /// ([temp.dep.type]/5.2, /5.4; clang's `computeDeclContext` and
    /// `hasAnyDependentBases`): the class of a template through a dependent
    /// base only, any other class in a template always. For an object that
    /// is known to be of the current instantiation
    /// [`Sema::check_member_qualifier`] then asks more.
    pub(crate) fn object_class_can_gain_member(&self, c: DeclId) -> bool {
        if self.is_template_pattern_class(c) {
            self.has_unknown_base(c, 0)
        } else {
            self.is_dependent_type(self.tag_type(c))
        }
    }

    /// Checks the qualifier `q` of `base.q::m` or `base->q::m` (`arrow`) when
    /// it is parsed ([`Sema::end_member_qualifier`]). A first name that the
    /// definition did not find is an error if no instantiation can find it
    /// either: on an object of a member or local class that is the current
    /// instantiation and has no dependent base (`this->A::m()`). `false` after
    /// that error.
    pub fn check_member_qualifier(
        &mut self,
        base: ExprId,
        arrow: bool,
        q: Option<Qualifier>,
    ) -> bool {
        if let Some(q) = q
            && let Some(name) = self.nns_unknown_root(q.nns)
            && self.is_closed_current_object(base, arrow)
        {
            // The ordinary lookup, which found nothing, says what is wrong.
            self.nns_start = Some(q.loc);
            let found = self.act_on_nested_name_component(None, name, q.loc, false);
            self.nns_start = None;
            return found.is_some();
        }
        true
    }

    /// The first name of the specifier `n` if the definition did not find it,
    /// or found it without a later name of `n`, which leaves the whole
    /// specifier dependent ([`Sema::act_on_nested_name_component`]).
    fn nns_unknown_root(&self, mut n: NnsId) -> Option<Symbol> {
        loop {
            match self.ast.types.nns_view(n) {
                Nns::Identifier { prefix: None, name } => return Some(name),
                Nns::Identifier { prefix: Some(p), .. } => n = p,
                _ => return None,
            }
        }
    }

    /// Whether the object of `base.` or `base->` (`arrow`) is known to be of
    /// a member or local class that is the current instantiation and has no
    /// dependent base.
    fn is_closed_current_object(&self, base: ExprId, arrow: bool) -> bool {
        if self.is_err_expr(base) {
            return false;
        }
        let bt = self.ety(base);
        let obj = if arrow {
            // For clang an array's `->` has no known class.
            if !self.ast.types.is_pointer(bt) {
                return false;
            }
            self.pointee_sugared(bt)
        } else {
            Some(bt)
        };
        obj.and_then(|o| self.current_instantiation_record(o)).is_some_and(|c| {
            !self.is_template_pattern_class(c)
                && self.is_current_object_class(c)
                && !self.has_unknown_base(c, 0)
        }) && self.is_known_object(base)
    }

    /// Whether the type of `e` surely is the same in every instantiation up
    /// to the classes of the template: `this`, a cast, a variable or a member
    /// of a known object, declared without a deduced or computed type, and
    /// `*` and parentheses on these. What a member of another class of
    /// the template has or returns is not (`h.p` with a member class `H`): a
    /// specialization of that class can declare it differently. `false` for
    /// all other expressions, whose qualifier is then not rejected at the
    /// definition.
    fn is_known_object(&self, mut e: ExprId) -> bool {
        let x = &self.ast.exprs;
        loop {
            match x.get(e).kind() {
                ExprKind::CXXThisExpr => return true,
                ExprKind::ParenExpr | ExprKind::ImplicitCastExpr => e = x.operand(e),
                ExprKind::UnaryOperator if x.unary_op(e) == UnaryOp::Deref => e = x.operand(e),
                k if k.is_explicit_cast() => return self.is_plainly_written(self.ety(e)),
                ExprKind::DeclRefExpr => return self.is_plainly_declared(x.decl(e)),
                ExprKind::MemberExpr if self.is_plainly_declared(x.decl(e)) => {
                    if !self.is_member_of_current(e) {
                        return false;
                    }
                    e = x.operand(e);
                }
                _ => return false,
            }
        }
    }

    /// Whether the member access `e` (`b.m`, `b->m`) is on an object of the
    /// current instantiation.
    fn is_member_of_current(&self, e: ExprId) -> bool {
        let bt = self.ety(self.ast.exprs.operand(e));
        let obj = if self.ast.exprs.get(e).has(ExprFlags::ARROW) {
            self.pointee_sugared(bt)
        } else {
            Some(bt)
        };
        obj.and_then(|o| self.current_instantiation_record(o))
            .is_some_and(|c| self.is_current_object_class(c))
    }

    /// Whether `x` in `x->N::m()` is an object of the current instantiation
    /// for clang, so that its own `operator->` gives the object: its type is
    /// that class, and clang knows it ([`Sema::has_known_type`]).
    /// `decltype(e)` and `__typeof__(e)` are dependent types here too, so no
    /// current record.
    pub(crate) fn is_own_arrow_object(&self, x: ExprId) -> bool {
        !self.is_err_expr(x)
            && self
                .current_instantiation_record(self.ety(x))
                .is_some_and(|c| self.is_current_object_class(self.ast.definition(c).unwrap_or(c)))
            && self.has_known_type(x)
    }

    /// Whether the type of `x` is not `<dependent type>` for clang. kiln has
    /// the type of some expressions for which clang has not: `h.z` with a
    /// member class `H`, a call of a member function, what is made from
    /// these. This is an approximation: clang stores the answer when it
    /// builds the expression, which is to replace this walk (WP-6424).
    ///
    /// By default an expression has a known type if each operand has one that
    /// is not dependent, so one such operand, condition or argument, at any
    /// depth, makes the whole unknown. The exceptions are the arms:
    ///
    /// - what names its type, or has the same type whatever the operand is
    ///   (`this`, a cast, a new object, `sizeof`, `noexcept`);
    /// - what has the type of an operand, the class itself included
    ///   (parentheses, `*`, `++`, `--`, an element, a statement expression,
    ///   the selected operand of `_Generic` and `__builtin_choose_expr`);
    /// - a name, if it is not declared with `auto`, and a member of such an
    ///   object if its class is the current instantiation or not dependent;
    /// - a call: always unknown here, so that nothing is an error that clang
    ///   accepts. clang knows a call if the arguments are known and the
    ///   function is named without an object and is no overloaded or
    ///   non-static member.
    fn has_known_type(&self, x: ExprId) -> bool {
        let ex = &self.ast.exprs;
        let t = &self.ast.types;
        // The expressions left, and whether a dependent type is enough to
        // make the one around it unknown.
        let mut todo = vec![(x, false)];
        let mut kids = Vec::new();
        while let Some((e, operand)) = todo.pop() {
            if operand && t.is_dependent(self.ety(e)) {
                return false;
            }
            match ex.get(e).kind() {
                k if k.is_explicit_cast() => {}
                ExprKind::CXXThisExpr
                | ExprKind::CXXNewExpr
                | ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXScalarValueInitExpr
                | ExprKind::CXXUnresolvedConstructExpr
                | ExprKind::CompoundLiteralExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::CXXTypeidExpr
                | ExprKind::OffsetOfExpr => {}
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr => return false,
                ExprKind::DeclRefExpr => {
                    if !self.is_declared_with_type(ex.decl(e)) {
                        return false;
                    }
                }
                ExprKind::MemberExpr => {
                    let b = ex.operand(e);
                    if !self.is_declared_with_type(ex.decl(e))
                        || t.is_dependent(self.ety(b))
                            && !self.is_member_of_current(e)
                            && !self.is_member_of_anonymous(e)
                    {
                        return false;
                    }
                    todo.push((b, false));
                }
                ExprKind::ParenExpr | ExprKind::ImplicitCastExpr => {
                    todo.push((ex.operand(e), false));
                }
                ExprKind::UnaryOperator => {
                    let same = matches!(
                        ex.unary_op(e),
                        UnaryOp::Deref
                            | UnaryOp::PreInc
                            | UnaryOp::PreDec
                            | UnaryOp::PostInc
                            | UnaryOp::PostDec
                            | UnaryOp::Extension
                    );
                    todo.push((ex.operand(e), !same));
                }
                ExprKind::ArraySubscriptExpr => {
                    let [a, b] = ex.operands(e);
                    let is_index = |i| !t.is_pointer(self.ety(i)) && !t.is_array(self.ety(i));
                    let (array, index) = if is_index(a) { (b, a) } else { (a, b) };
                    todo.extend([(array, false), (index, true)]);
                }
                ExprKind::StmtExpr => match self.stmt_expr_result(ex.stmt_expr_body(e)) {
                    Some(r) => todo.push((r, false)),
                    None => return false,
                },
                ExprKind::GenericSelectionExpr | ExprKind::ChooseExpr => {
                    let Some(r) = ex.selected_operand(e) else { return false };
                    todo.push((r, false));
                    // The controlling expression or condition; a type operand is
                    // no child.
                    ex.children_into(e, &self.ast.lists, &mut kids);
                    if !ex.get(e).has(ExprFlags::ARG_IS_TYPE) {
                        todo.extend(kids.first().map(|&c| (c, true)));
                    }
                    kids.clear();
                }
                // An operand's type is checked above; this is `x` itself.
                _ if t.is_dependent(self.ety(e)) => return false,
                // An operand of dependent type makes the whole unknown. Each
                // kind seen here has a dependent type itself then (`delete p`,
                // `throw t`), so the arm above answers; the flag is for a kind
                // that has not.
                _ => {
                    ex.children_into(e, &self.ast.lists, &mut kids);
                    todo.extend(kids.drain(..).map(|c| (c, true)));
                }
            }
        }
        true
    }

    /// Whether the member access `e` names a member of an anonymous union or
    /// structure, which is a member of the class or block around it.
    fn is_member_of_anonymous(&self, e: ExprId) -> bool {
        let class = self.ast.types.as_record(self.ety(self.ast.exprs.operand(e)));
        class.is_some_and(|c| self.ast.is_anonymous_record(c))
    }

    /// Whether `d` is not a variable declared with `auto` or a name of a
    /// structured binding.
    fn is_declared_with_type(&self, d: DeclId) -> bool {
        self.kind_of(d) != DeclKind::Binding
            && self.ast.decls.var(d).is_none_or(|v| v.spec.placeholder() == VarPlaceholder::None)
    }

    /// Whether `d` is a variable or data member declared with a type that
    /// [`Sema::is_plainly_written`].
    fn is_plainly_declared(&self, d: DeclId) -> bool {
        // A safeguard: `is_plainly_written` already refuses a deduced type.
        let deduced =
            self.ast.decls.var(d).is_some_and(|v| v.spec.placeholder() != VarPlaceholder::None)
                || self.ast.decls.written_decl_type(d).is_some();
        matches!(self.kind_of(d), DeclKind::Var | DeclKind::ParmVar | DeclKind::Field)
            && !deduced
            && self.ast.decls.get(d).ty().is_some_and(|t| self.is_plainly_written(t))
    }

    /// Whether `ty` is a class, or pointers and references to one, written
    /// without `auto`, `decltype` or a template parameter.
    fn is_plainly_written(&self, mut ty: QualType) -> bool {
        loop {
            ty = match self.ast.types.view(ty.ty()) {
                TypeView::Record(_) | TypeView::InjectedClassName { .. } => return true,
                TypeView::Pointer(t)
                | TypeView::LValueRef(t)
                | TypeView::RValueRef(t)
                | TypeView::Paren(t)
                | TypeView::Typedef { underlying: t, .. }
                | TypeView::Using { underlying: t, .. }
                | TypeView::Elaborated { named: t, .. }
                | TypeView::ExtQual { base: t, .. } => t,
                _ => return false,
            };
        }
    }

    /// Whether class `c` has, at any depth, a dependent base. A base that is
    /// itself the current instantiation (`struct L : C` in `C`) counts for
    /// clang 19; clang 22 looks at the bases it has.
    fn has_unknown_base(&self, c: DeclId, depth: u32) -> bool {
        if self.clang_compat < 22 {
            return self.has_dependent_bases(c);
        }
        if depth > 64 {
            return true;
        }
        let Some(def) = self.ast.definition(c) else { return false };
        self.ast.decls.bases(def, &self.ast.lists).any(|b| {
            match self.current_instantiation_record(b.ty) {
                Some(r) if !self.is_dependent_type(b.ty) || self.encloses(r, def) => {
                    self.has_unknown_base(r, depth + 1)
                }
                _ => self.is_dependent_type(b.ty),
            }
        })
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
