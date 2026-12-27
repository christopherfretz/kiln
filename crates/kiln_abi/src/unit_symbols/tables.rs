//! The symbols made for a class and its virtual functions: virtual
//! tables, type descriptors and thunks; and the temporaries a variable
//! extends (spec/abi.md "Unit symbols").

use kiln_ast::Ast;
use kiln_ast::class::SubobjectId;
use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits};
use kiln_ast::expr::{BinaryOp, ExprKind, TypeidOperand};
use kiln_ast::ids::{DeclId, ExprId, QualType, StmtId};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::{ExcSpec, TypeFlags, TypeView};
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::{Compiler, Family, Reason, Role, Subject, SymbolName, Unit, gnu};
use crate::layout::props;
use crate::mangle::{self, AnonIds, Structor};

/// An adjustment of a thunk: the non-virtual offset, and the offset of the
/// virtual one in the vtable (0: none).
type Offset = (i64, i64);

/// How many temporaries each variable extends.
pub(super) fn extended_counts(ast: &Ast) -> FxHashMap<DeclId, u32> {
    let mut out = FxHashMap::default();
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() == DeclKind::LifetimeExtendedTemporary
            && let Some(t) = ast.decls.lifetime_extended(d)
        {
            *out.entry(ast.first(t.extending)).or_insert(0) += 1;
        }
    }
    out
}

/// How many temporaries variable `d` extends, if its whole initializer has
/// one of the three shapes that every family extends and numbers alike
/// (spec/abi.md "Unit symbols"): a reference bound to one temporary, the
/// list of a `std::initializer_list`, the braced list of an aggregate.
/// What is not listed here is not proven.
fn proven_temporaries(ast: &Ast, d: DeclId) -> Option<u32> {
    let init = ast.redecls_of(d).find_map(|r| ast.decls.var(r).and_then(|v| v.init))?;
    let e = operand_of(ast, init, ExprKind::ExprWithCleanups).unwrap_or(init);
    let ty = ast.decls.get(d).ty()?;
    if ast.types.is_reference(ty) {
        // The list object is a temporary beside its array.
        let list = operand_of(ast, e, ExprKind::MaterializeTemporaryExpr)
            .and_then(|list| backing_array(ast, list));
        return list.map(|()| 2).or_else(|| temporary(ast, e).map(|()| 1));
    }
    let class = ast.definition(ast.types.as_record(ty)?)?;
    if ast.is_std_named(class, "initializer_list") {
        return backing_array(ast, e).map(|()| 1);
    }
    if ast.exprs.get(e).kind() != ExprKind::InitListExpr
        || ast.decls.bases(class, &ast.lists).next().is_some()
    {
        return None;
    }
    let mut count = 0;
    let mut last = ast.exprs.get(e).loc();
    for x in ast.lists.iter::<ExprId>(ast.exprs.init_list_inits(e)) {
        // clang numbers the temporaries as the elements are written, kiln
        // as the members are declared. An element that is not written is
        // at the closing brace, a list without its braces at the outer one.
        let at = ast.exprs.get(x).loc();
        if at <= last {
            return None;
        }
        last = at;
        if ast.exprs.get(x).kind() == ExprKind::MaterializeTemporaryExpr {
            temporary(ast, x)?;
            count += 1;
        } else if !holds_no_reference(ast, ast.exprs.get(x).ty()) || !extends_nothing(ast, x) {
            return None;
        }
    }
    // Locations in macro expansions are not in the order of the text.
    let end = ast.exprs.init_list(e).rbrace;
    (last < end && end.is_file()).then_some(count)
}

/// The operand of `e`, if `e` is of kind `kind`.
fn operand_of(ast: &Ast, e: ExprId, kind: ExprKind) -> Option<ExprId> {
    (ast.exprs.get(e).kind() == kind).then(|| ast.exprs.operand(e))
}

/// Whether `e` is a temporary that extends no other.
fn temporary(ast: &Ast, e: ExprId) -> Option<()> {
    let init = operand_of(ast, e, ExprKind::MaterializeTemporaryExpr)?;
    (holds_no_reference(ast, ast.exprs.get(e).ty()) && extends_nothing(ast, init)).then_some(())
}

/// Whether `e` is a `std::initializer_list` made from a braced list whose
/// elements extend nothing: its array is the one temporary.
fn backing_array(ast: &Ast, e: ExprId) -> Option<()> {
    let array = operand_of(ast, e, ExprKind::CXXStdInitializerListExpr)?;
    let list = operand_of(ast, array, ExprKind::MaterializeTemporaryExpr)?;
    let element = ast.types.element(ast.exprs.get(list).ty())?;
    (holds_no_reference(ast, element) && extends_nothing(ast, list)).then_some(())
}

/// Whether an object of type `q` holds no reference and no array of
/// classes, in its members and bases neither.
fn holds_no_reference(ast: &Ast, q: QualType) -> bool {
    let mut stack = vec![q];
    while let Some(q) = stack.pop() {
        if let Some(mut element) = ast.types.element(q) {
            while let Some(inner) = ast.types.element(element) {
                element = inner;
            }
            if ast.types.as_record(element).is_some() {
                return false;
            }
        }
        if ast.types.is_reference(q) {
            return false;
        }
        if let Some(class) = ast.types.as_record(q).and_then(|c| ast.definition(c)) {
            stack.extend(props::fields(ast, class).iter().map(|f| f.ty));
            stack.extend(ast.decls.bases(class, &ast.lists).map(|b| b.ty));
        }
    }
    true
}

/// Whether nothing in `e` is a temporary a family could extend. Only the
/// kinds named here are known.
fn extends_nothing(ast: &Ast, e: ExprId) -> bool {
    let mut stack = vec![e];
    while let Some(e) = stack.pop() {
        let known = match ast.exprs.get(e).kind() {
            ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::DeclRefExpr
            | ExprKind::MemberExpr
            | ExprKind::ParenExpr
            | ExprKind::UnaryOperator
            | ExprKind::ImplicitCastExpr
            | ExprKind::InitListExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr => true,
            ExprKind::BinaryOperator => ast.exprs.binary_op(e) != BinaryOp::Comma,
            // `A{1}`; a scalar's is a written conversion.
            ExprKind::CXXFunctionalCastExpr => ast.types.as_record(ast.exprs.get(e).ty()).is_some(),
            _ => false,
        };
        if !known {
            return false;
        }
        ast.exprs.children_into(e, &ast.lists, &mut stack);
    }
    true
}

/// Whether an object can hold a type descriptor of canonical type `q`.
fn has_descriptor(ast: &Ast, q: QualType) -> bool {
    match ast.types.canonical_view(q) {
        TypeView::Builtin(b) => !b.is_placeholder(),
        TypeView::Pointer(_)
        | TypeView::MemberPointer { .. }
        | TypeView::Record(_)
        | TypeView::Enum(_)
        | TypeView::Function(_)
        | TypeView::ConstantArray(_)
        | TypeView::IncompleteArray(_)
        | TypeView::Vector { .. }
        | TypeView::Complex(_)
        | TypeView::BitInt { .. }
        | TypeView::Atomic(_) => true,
        _ => false,
    }
}

/// The types whose descriptors the unit names beside those of its classes:
/// the operands of `typeid` and `throw`, the types of handlers and of
/// dynamic exception specifications, and what pointers among them point
/// to. A class with a definition has its rows already.
pub(super) fn named_types(ast: &Ast) -> Vec<QualType> {
    let mut stack = Vec::new();
    for e in (1..=ast.exprs.len() as u32).map(ExprId::new) {
        match ast.exprs.get(e).kind() {
            ExprKind::CXXTypeidExpr => stack.push(match ast.exprs.typeid_operand(e) {
                TypeidOperand::Type(t) => t,
                TypeidOperand::Expr(x) => ast.exprs.get(x).ty(),
            }),
            ExprKind::CXXThrowExpr => {
                stack.extend(ast.exprs.throw_operand(e).map(|x| ast.exprs.get(x).ty()));
            }
            _ => {}
        }
    }
    for s in (1..=ast.stmts.len() as u32).map(StmtId::new) {
        if ast.stmts.get(s).kind() == StmtKind::CXXCatchStmt {
            stack.extend(ast.stmts.catch_var(s).and_then(|v| ast.decls.get(v).ty()));
        }
    }
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if node.kind().is_function()
            && let Some(t) = node.ty()
            && let Some(p) = ast.types.proto_of(t.ty()).or_else(|| ast.types.proto(t))
            && let ExcSpec::Dynamic(list) = ast.types.exc_spec(p)
        {
            stack.extend(ast.types.type_list_types(list));
        }
    }
    stack.reverse();
    let mut seen = FxHashSet::default();
    let mut out = Vec::new();
    while let Some(q) = stack.pop() {
        let q = if ast.types.is_reference(q) { ast.types.pointee(q).unwrap_or(q) } else { q };
        let q = QualType::unqual(ast.types.canonical(q).ty());
        if ast
            .types
            .flags(q.ty())
            .intersects(TypeFlags::DEPENDENT | TypeFlags::INSTANTIATION_DEPENDENT)
            || !has_descriptor(ast, q)
            || !seen.insert(q)
        {
            continue;
        }
        let mut pointee = None;
        match ast.types.canonical_view(q) {
            TypeView::Record(d) if ast.definition(d).is_some() => continue,
            TypeView::Pointer(t) => pointee = Some(t),
            TypeView::MemberPointer { pointee: t, class } => {
                stack.push(QualType::unqual(class));
                pointee = Some(t);
            }
            _ => {}
        }
        // The descriptor of a pointer to a `noexcept` function points to
        // that of the function type without it, which the unit need not
        // have.
        if let Some(t) = pointee
            && !ast.types.proto(t).is_some_and(|p| ast.types.exc_spec(p).is_nothrow())
        {
            stack.push(t);
        }
        out.push(q);
    }
    out
}

impl Unit<'_> {
    // ---- classes -------------------------------------------------------

    /// Whether the family names class `d` as kiln does.
    fn agrees_class(&self, d: DeclId) -> Result<(), Reason> {
        match self.compiler.family {
            Family::Clang => Ok(()),
            Family::Gnu => gnu::agrees_class(self.ast, self.compiler.version, &self.anon, d),
        }
    }

    pub(super) fn class(&mut self, d: DeclId) {
        let ast = self.ast;
        let Some(def) = ast.definition(d) else { return };
        let Some(bits) = ast.decls.record(def).map(|r| r.defn) else { return };
        let subject = Subject::Decl(d);
        let state =
            if ast.decls.get(def).has(DeclFlags::DEPENDENT_CTX) || self.emit.is_templated(def) {
                Err(Reason::Dependent)
            } else {
                Ok(())
            };
        if bits.is_dynamic() {
            self.row(subject, Role::Vtable, state, |u| u.class_special(d, "_ZTV"));
        }
        if bits.contains(DefinitionBits::HAS_VIRTUAL_BASES) {
            self.row(subject, Role::Vtt, state, |u| u.class_special(d, "_ZTT"));
            self.construction_vtables(d, state);
        }
        let q = ast.tag_type(d);
        let ty = Subject::Type(q);
        self.row(ty, Role::Typeinfo, state, |u| u.type_special(d, q, "_ZTI"));
        self.row(ty, Role::TypeinfoName, state, |u| u.type_special(d, q, "_ZTS"));
    }

    /// The rows of the type descriptor of `q`, which is no defined class.
    pub(super) fn named_type(&mut self, q: QualType) {
        for (role, prefix) in [(Role::Typeinfo, "_ZTI"), (Role::TypeinfoName, "_ZTS")] {
            self.row(Subject::Type(q), role, Ok(()), |u| {
                // clang drops the qualifiers of an array's elements here,
                // kiln keeps them.
                if !u.ast.types.effective_quals(q).is_empty() {
                    return Err(Reason::KnownDivergence);
                }
                if u.is_gnu() {
                    gnu::agrees_type(u.ast, u.compiler.version, &u.anon, q)?;
                }
                u.spelled(|ast, anon| mangle::mangle_rtti(ast, anon, q, prefix))
            });
        }
    }

    fn class_special(&mut self, d: DeclId, prefix: &str) -> Result<SymbolName, Reason> {
        self.agrees_class(d)?;
        self.spelled(|ast, anon| mangle::mangle_class_special(ast, anon, prefix, d))
    }

    fn type_special(&mut self, d: DeclId, q: QualType, prefix: &str) -> Result<SymbolName, Reason> {
        self.agrees_class(d)?;
        let q = QualType::unqual(self.ast.types.canonical(q).ty());
        self.spelled(|ast, anon| mangle::mangle_rtti(ast, anon, q, prefix))
    }

    /// One row for each construction virtual table the VTT of `d` points
    /// into; one that says why there is none.
    fn construction_vtables(&mut self, d: DeclId, state: Result<(), Reason>) {
        let subject = Subject::Decl(d);
        let all = Role::ConstructionVtable { base_path: None };
        if state.is_err() || !self.compiler.is_modelled() {
            return self.uncomputed(subject, all, state);
        }
        let Ok(vtt) = self.tables.vtt(d) else { return self.uncomputed(subject, all, state) };
        let subobjects = self.tables.subobjects(d);
        let mut seen = Vec::new();
        // The first is the class's own virtual table.
        for &id in vtt.vtables.iter().skip(1) {
            let Some(&(sub, offset)) = subobjects.list.get(usize::from(id.0)) else {
                return self.uncomputed(subject, all, state);
            };
            let base = self.ast.first(sub.class);
            if seen.contains(&(base, offset)) {
                continue;
            }
            seen.push((base, offset));
            let mut path = Vec::new();
            let mut at = id;
            while at != SubobjectId::COMPLETE
                && let Some((s, _)) = subobjects.list.get(usize::from(at.0))
            {
                path.push(self.ast.first(s.class));
                at = s.parent;
            }
            path.reverse();
            let role = Role::ConstructionVtable { base_path: Some(path.into()) };
            self.row(subject, role, state, |u| {
                let offset = i64::try_from(offset).map_err(|_| Reason::NotComputed)?;
                u.agrees_class(d)?;
                u.agrees_class(base)?;
                let spell = |ast: &Ast, anon: &mut AnonIds| {
                    mangle::mangle_ctor_vtable(ast, anon, d, offset, base)
                };
                let name = u.spelled(spell)?;
                // clang 19 makes no substitution of the class's own name or
                // of the base's, and so numbers those after them otherwise.
                // The two agree where the base's name needs none.
                if u.compiler == Compiler::clang(19) {
                    let own = |ast: &Ast, anon: &mut AnonIds| {
                        mangle::mangle_class_special(ast, anon, "_ZTC", d)
                    };
                    let alone = |ast: &Ast, anon: &mut AnonIds| {
                        mangle::mangle_class_special(ast, anon, "", base)
                    };
                    let mut written = u.spelled(own)?.as_bytes().to_vec();
                    written.extend_from_slice(format!("{offset}_").as_bytes());
                    written.extend_from_slice(u.spelled(alone)?.as_bytes());
                    if name.as_bytes() != written {
                        return Err(Reason::KnownDivergence);
                    }
                }
                Ok(name)
            });
        }
        if seen.is_empty() {
            self.row(subject, all, state, |_| Err(Reason::NoSymbol));
        }
    }

    // ---- thunks --------------------------------------------------------

    /// The adjustments of the thunks of virtual function `d`, in the order
    /// code generation defines them; `None` when its class has no layout.
    fn adjustments(&mut self, d: DeclId) -> Option<Vec<(Offset, Offset)>> {
        let ast = self.ast;
        let layout = self.tables.vtable_layout(ast.decls.get(d).ctx()?).ok()?;
        let mut out: Vec<(Offset, Offset)> = Vec::new();
        for (_, t) in layout.method_thunks.iter().filter(|(m, _)| ast.first(*m) == d) {
            if !out.contains(&(t.this, t.ret)) {
                out.push((t.this, t.ret));
            }
        }
        // A thunk of g++ that adjusts `this` and the result calls one that
        // adjusts the result alone, which clang does not make.
        if self.is_gnu() {
            for i in 0..out.len() {
                let result = ((0, 0), out[i].1);
                if result.1 != (0, 0) && !out.contains(&result) {
                    out.push(result);
                }
            }
        }
        Some(out)
    }

    /// One row for each thunk of virtual function `d`; one that says why
    /// there is none. A destructor has those of the complete destructor
    /// first, then those of the deleting one.
    pub(super) fn thunks(&mut self, d: DeclId, state: Result<(), Reason>) {
        let subject = Subject::Decl(d);
        let all = Role::Thunk { slot: None };
        if state.is_err() || !self.compiler.is_modelled() {
            return self.uncomputed(subject, all, state);
        }
        let Some(adjustments) = self.adjustments(d) else {
            return self.uncomputed(subject, all, state);
        };
        if self.is_gnu() && self.tables.result_base_is_ambiguous(d) != Ok(false) {
            // Not even their number is known.
            return self.row(subject, all, state, |_| Err(Reason::KnownDivergence));
        }
        if adjustments.is_empty() {
            return self.row(subject, all, state, |_| Err(Reason::NoSymbol));
        }
        let variants: &[Structor] = if self.ast.decls.get(d).kind() == DeclKind::CXXDestructor {
            &[Structor::Complete, Structor::Deleting]
        } else {
            &[Structor::Complete]
        };
        let mut slot = 0;
        for &v in variants {
            for &(this, ret) in &adjustments {
                self.row(subject, Role::Thunk { slot: Some(slot) }, state, |u| {
                    u.thunk(d, v, this, ret)
                });
                slot += 1;
            }
        }
    }

    fn thunk(
        &mut self,
        d: DeclId,
        v: Structor,
        this: Offset,
        ret: Offset,
    ) -> Result<SymbolName, Reason> {
        // LLVM decorates the name of a `vectorcall` function.
        if mangle::is_vectorcall_fn(self.ast, d) {
            return Err(Reason::NotComputed);
        }
        // The name is the mangled one whatever the label is, which hides
        // from `agrees` whether g++ mangles the function as kiln does.
        if self.is_gnu() && mangle::asm_label_bytes(self.ast, d).is_some() {
            return Err(Reason::NotModelled);
        }
        if self.is_gnu() {
            gnu::agrees_plain(self.ast, self.compiler.version, &self.anon, d)?;
        }
        self.spelled(|ast, anon| mangle::mangle_thunk(ast, anon, d, v, this, ret))
    }

    // ---- temporaries ---------------------------------------------------

    /// Temporary `index` that variable `d` extends.
    pub(super) fn reference_temporary(&mut self, d: DeclId, index: u32) {
        let ast = self.ast;
        let state = self.variable_state(d);
        let role = Role::ReferenceTemporary { index };
        self.row(Subject::Decl(d), role, state, |u| {
            let is_variable = matches!(
                ast.decls.get(d).kind(),
                DeclKind::Var | DeclKind::VarTemplateSpecialization
            );
            let local = ast.is_function_local(d);
            if !is_variable || (local && !ast.is_static_local(d)) {
                // The temporary is on the stack.
                return Err(Reason::NoSymbol);
            }
            let count = u.extended.get(&d).copied().unwrap_or(0);
            let proven = *u.proven.entry(d).or_insert_with(|| proven_temporaries(ast, d));
            if proven != Some(count) {
                return Err(Reason::KnownDivergence);
            }
            let number = if local {
                u.counted_alike(d)?;
                u.local_index(d)?
            } else {
                u.derives(d)?;
                0
            };
            if u.is_gnu() {
                gnu::agrees_plain(ast, u.compiler.version, &u.anon, d)?;
            }
            u.derived_name(d, |ast, anon| mangle::mangle_ref_temporary(ast, anon, d, number, index))
        });
    }

    /// Template parameter object `d`.
    pub(super) fn parameter_object(&mut self, d: DeclId) {
        let ast = self.ast;
        self.row(Subject::Decl(d), Role::TemplateParameterObject, Ok(()), |u| {
            if ast.templates.param_object_value(d).is_none() {
                return Err(Reason::NotComputed);
            }
            if u.is_gnu() {
                let ty = ast.decls.get(d).ty().ok_or(Reason::NotComputed)?;
                gnu::agrees_object(ast, u.compiler.version, &u.anon, ty)?;
            }
            u.spelled(|ast, anon| mangle::mangle_param_object(ast, anon, d))
        });
    }
}
