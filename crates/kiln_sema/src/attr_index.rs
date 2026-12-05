//! Parameter indices in Clang declaration attributes (spec/sema.md, WP-4467).

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprDeps, ExprKind};
use kiln_ast::ids::RawId;
use kiln_ast::types::{BuiltinType, FuncProto};
use kiln_ast::{AttrId, DeclId, ExprId, ListId, QualType};
use kiln_diag::DiagId;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::decl::AttrArg;

/// The slots visible to a one-based attribute index.
#[derive(Clone, Copy)]
pub(crate) struct ParamSlots {
    named: usize,
    pub(crate) implicit_object: bool,
    variadic: bool,
}

impl ParamSlots {
    pub(crate) fn total(self) -> usize {
        self.named + usize::from(self.implicit_object)
    }

    /// Callback numbers positive indices from the first declared parameter.
    pub(crate) fn has_named(self, index: usize) -> bool {
        (1..=self.named).contains(&index)
    }
}

/// The role of an operand in the attribute's index convention.
#[derive(Clone, Copy)]
pub(crate) enum ParamIndexUse {
    Named,
    /// The handler needs a type. Clang 19's shared checker accepts an
    /// unnamed variadic slot, then the handler must obtain a type.
    TypeChecked,
    Variadic,
    FormatString,
    XrayCount,
}

/// A checked one-based index, converted to an offset in the prototype's
/// parameter array when it names a stored parameter.
pub(crate) enum ParamSlot {
    Named(usize),
    ImplicitObject,
    Variadic,
}

impl ParamSlot {
    pub(crate) fn parameter(self) -> Option<usize> {
        match self {
            Self::Named(index) => Some(index),
            Self::ImplicitObject | Self::Variadic => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct IndexOperand<'a> {
    pub(crate) name: &'a str,
    pub(crate) loc: Loc,
    pub(crate) number: usize,
    pub(crate) range: Option<Span>,
}

impl IndexOperand<'_> {
    pub(crate) fn out_of_bounds(self, sema: &mut Sema<'_, '_>) {
        self.emit(sema, DiagId::sema_attribute_param_out_of_bounds);
    }

    fn emit(self, sema: &mut Sema<'_, '_>, id: DiagId) {
        let mut diagnostic = sema.diag(id, self.loc);
        if id != DiagId::sema_format_attribute_implicit_this {
            diagnostic = diagnostic.arg(self.name);
        }
        if matches!(
            id,
            DiagId::sema_attribute_param_out_of_bounds | DiagId::sema_attribute_param_not_ice
        ) {
            diagnostic = diagnostic.arg(self.number.to_string());
        }
        if let Some(range) = self.range {
            diagnostic = diagnostic.range(range);
        }
        sema.emit(diagnostic);
    }
}

impl Sema<'_, '_> {
    /// A K&R definition provides parameter types even though its function
    /// type has no prototype. An unprototyped declaration has no such types.
    pub(crate) fn attr_has_param_types(&self, decl: DeclId, proto: FuncProto) -> bool {
        !proto.info().no_proto() || self.kind_of(decl).is_function() && proto.num_params() != 0
    }

    pub(crate) fn attr_param_slots(&self, decl: DeclId, proto: FuncProto) -> ParamSlots {
        // Clang checks an out-of-line static method's written attributes
        // before inheriting the storage class from its prior declaration.
        let inherited_static = self.attr_inherited_static(decl);
        let implicit_object = if self.clang_compat < 22 {
            // Clang 19's isInstanceMethod counts explicit object members
            // as instance methods here. Clang 22 uses hasImplicitObjectParameter.
            inherited_static || self.is_instance_member(decl) && self.kind_of(decl).is_function()
        } else {
            inherited_static
                || self.kind_of(decl).is_function() && self.is_implicit_object_member(decl)
        };
        ParamSlots {
            named: if self.attr_has_param_types(decl, proto) {
                proto.num_params() as usize
            } else {
                0
            },
            implicit_object,
            variadic: !proto.info().no_proto() && proto.variadic(),
        }
    }

    pub(crate) fn attr_inherited_static(&self, decl: DeclId) -> bool {
        self.kind_of(decl) == DeclKind::CXXMethod
            && self.ast.decls.function(decl).is_some_and(|f| f.spec.storage_inherited())
    }

    pub(crate) fn check_attr_param_index(
        &mut self,
        slots: ParamSlots,
        operand: IndexOperand<'_>,
        index: u64,
        usage: ParamIndexUse,
    ) -> Option<ParamSlot> {
        let variadic = slots.variadic
            && (matches!(usage, ParamIndexUse::Variadic)
                || self.clang_compat < 22
                    && matches!(usage, ParamIndexUse::TypeChecked | ParamIndexUse::XrayCount));
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        if index == 0 || index > slots.total() && !variadic {
            operand.out_of_bounds(self);
            return None;
        }
        if index > slots.total() {
            return Some(ParamSlot::Variadic);
        }
        if slots.implicit_object && index == 1 {
            if matches!(usage, ParamIndexUse::XrayCount) {
                return Some(ParamSlot::ImplicitObject);
            }
            let id = if matches!(usage, ParamIndexUse::FormatString) {
                DiagId::sema_format_attribute_implicit_this
            } else {
                DiagId::sema_attribute_implicit_this_arg
            };
            operand.emit(self, id);
            return None;
        }
        Some(ParamSlot::Named(index - 1 - usize::from(slots.implicit_object)))
    }

    pub(crate) fn attr_index_integer(
        &mut self,
        operand: IndexOperand<'_>,
        expr: Option<ExprId>,
    ) -> Option<i128> {
        let integer = expr.and_then(|expr| {
            let dependent =
                self.ast.exprs.get(expr).deps().intersects(ExprDeps::TYPE | ExprDeps::VALUE);
            if dependent { None } else { self.fold_int(expr) }
        });
        if integer.is_none() {
            operand.emit(self, DiagId::sema_attribute_param_not_ice);
        }
        integer
    }

    /// Clang's checkUInt32Argument preserves the bit pattern of a signed
    /// 32-bit integer unless the caller asks it to reject negatives.
    pub(crate) fn attr_index_u32(&mut self, value: i128, at: Loc) -> Option<u32> {
        if let Ok(number) = u32::try_from(value) {
            return Some(number);
        }
        if let Ok(number) = i32::try_from(value) {
            return Some(number.cast_unsigned());
        }
        let msg =
            self.diag(DiagId::sema_ice_too_large_unsigned, at).arg(value.to_string()).arg("32");
        self.emit(msg);
        None
    }

    pub(crate) fn attr_index_literal(&mut self, value: u32, at: Loc) -> ExprId {
        let ty = self.size_type();
        self.builder().int_literal(ty, u64::from(value), kiln_ast::expr::Radix::Decimal, at)
    }

    pub(crate) fn alloc_index_value(
        &mut self,
        node: AttrNode,
        operand: IndexOperand<'_>,
        expr: Option<ExprId>,
    ) -> Option<u32> {
        let value = self.attr_index_integer(operand, expr)?;
        if node.kind == AttrKind::ALLOC_ALIGN {
            return Some(u32::try_from(value).unwrap_or(u32::MAX));
        }
        let at = expr.map_or(node.loc, |e| self.ast.exprs.get(e).loc());
        let value = self.attr_index_u32(value, at)?;
        if i32::try_from(value).is_err() {
            let msg =
                self.diag(DiagId::sema_ice_too_large_signed, at).arg(value.to_string()).arg("32");
            self.emit(msg);
            return None;
        }
        Some(value)
    }

    /// A GCC probe checks operand values without a declaration subject.
    pub(crate) fn fold_allocation_probe(&mut self, attr: AttrId, node: AttrNode) -> bool {
        let name = if node.kind == AttrKind::ALLOC_SIZE { "'alloc_size'" } else { "'alloc_align'" };
        let mut indices = [0; 2];
        for (i, raw) in [node.a, node.b].into_iter().enumerate() {
            if i == 1 && raw == 0 {
                continue;
            }
            let (operand, expr) = self.attr_index_operand(name, node.loc, i + 1, raw);
            let Some(value) = self.alloc_index_value(node, operand, expr) else { return false };
            let at = expr.map_or(node.loc, |e| self.ast.exprs.get(e).loc());
            indices[i] = self.attr_index_literal(value, at).raw();
        }
        self.ast.attrs.set_args(attr, indices[0], indices[1]);
        self.ast.attrs.set_flags(attr, node.flags & !AttrNode::WRITTEN_PARAMETER_INDICES);
        true
    }

    /// Clang 22 checks the deallocator's prototype in the argument-taking
    /// GNU malloc spelling and warns that the signature is ignored.
    pub(crate) fn check_malloc_deallocator(
        &mut self,
        attr: AttrId,
        node: AttrNode,
        name: &str,
    ) -> bool {
        let Some(expr) = ExprId::from_raw(node.a) else { return false };
        let at = self.ast.exprs.get(expr).loc();
        if self.ast.exprs.get(expr).kind() != ExprKind::DeclRefExpr {
            self.error(DiagId::sema_malloc_deallocator_not_function, at);
            return false;
        }
        let deallocator = self.ast.exprs.decl(expr);
        let decl_name = self.decl_name(deallocator);
        if !self.kind_of(deallocator).is_function() {
            let msg =
                self.diag(DiagId::sema_malloc_deallocator_not_named_function, at).arg(decl_name);
            self.emit(msg);
            return false;
        }
        let Some(proto) = self
            .decl_function_type(deallocator, self.kind_of(deallocator))
            .and_then(|ty| self.ast.types.proto(ty))
            .copied()
        else {
            return false;
        };
        let slots = self.attr_param_slots(deallocator, proto);
        if node.b == 0 {
            if slots.implicit_object
                || !slots.has_named(1)
                || !self.ast.types.is_pointer(self.ast.types.params(&proto)[0])
            {
                let msg =
                    self.diag(DiagId::sema_malloc_deallocator_requires_pointer, at).arg(decl_name);
                self.emit(msg);
                return false;
            }
        } else {
            let (operand, expr) = self.attr_index_operand(name, node.loc, 2, node.b);
            let Some(value) = self.attr_index_integer(operand, expr) else { return false };
            let index = u32::try_from(value).unwrap_or(u32::MAX);
            let Some(parameter) = self
                .check_attr_param_index(slots, operand, u64::from(index), ParamIndexUse::Named)
                .and_then(ParamSlot::parameter)
            else {
                return false;
            };
            let ty = self.ast.types.params(&proto)[parameter];
            if !self.ast.types.is_pointer(ty) {
                let msg = self
                    .diag(DiagId::sema_malloc_deallocator_not_pointer, at)
                    .arg(index.to_string())
                    .arg(self.ty_arg(ty))
                    .arg(decl_name);
                self.emit(msg);
                return false;
            }
        }
        let msg = self.diag(DiagId::sema_attribute_form_ignored, node.loc).arg(name);
        self.emit(msg);
        self.ast.attrs.set_args(attr, 0, 0);
        self.ast.attrs.set_flags(attr, node.flags & !AttrNode::WRITTEN_PARAMETER_INDICES);
        true
    }

    pub(crate) fn written_index_u32(
        &mut self,
        operand: IndexOperand<'_>,
        expr: Option<ExprId>,
    ) -> Option<u32> {
        let at = expr.map_or(operand.loc, |e| self.ast.exprs.get(e).loc());
        self.attr_index_integer(operand, expr).and_then(|value| self.attr_index_u32(value, at))
    }

    pub(crate) fn format_string_type(&self, ty: QualType) -> bool {
        let types = &self.ast.types;
        if !types.is_pointer(ty) {
            return false;
        }
        types.pointee(ty).is_some_and(|pointee| {
            matches!(
                types.builtin(types.canonical(pointee).without_quals()),
                Some(BuiltinType::Char | BuiltinType::SChar | BuiltinType::UChar)
            )
        })
    }
}

pub(crate) fn raw_index_expr(arg: &AttrArg) -> u32 {
    match *arg {
        AttrArg::Expr(expr) => expr.raw(),
        _ => 0,
    }
}

impl Sema<'_, '_> {
    pub(crate) fn retain_triaged_index_operands(&mut self, name: &str, args: &[AttrArg]) -> u32 {
        if !crate::attr_args::retains_index_operands(name) {
            return 0;
        }
        let head = match args.first() {
            Some(AttrArg::Ident(symbol, _)) => symbol.index() + 1,
            _ => 0,
        };
        let words: Vec<u32> =
            std::iter::once(head).chain(args.iter().map(raw_index_expr)).collect();
        self.ast.lists.push_raw(&words).raw()
    }

    pub(crate) fn check_triaged_index_operands(
        &mut self,
        decl: DeclId,
        node: &AttrNode,
        name: &str,
    ) {
        let Some(list) = ListId::from_raw(node.b) else { return };
        let kind = self.kind_of(decl);
        let ty = self.decl_function_type(decl, kind).or_else(|| {
            (name == "format_matches")
                .then(|| self.ast.types.pointee(self.decl_value_type(decl, kind)?))
                .flatten()
        });
        let Some(proto) = ty.and_then(|ty| self.ast.types.proto(ty)).copied() else { return };
        let shown = format!("'{}'", self.attr_shown(node, name));
        if !self.attr_has_param_types(decl, proto) && name != "swift_async" {
            let (id, description) = match name {
                "argument_with_type_tag" | "pointer_with_type_tag" => {
                    (DiagId::sema_attribute_wrong_decl_type_error, "non-K&R-style functions")
                }
                "format_arg" => (
                    DiagId::sema_attribute_wrong_decl_type,
                    "Objective-C methods and non-K&R-style functions",
                ),
                "format_matches" => (
                    DiagId::sema_attribute_wrong_decl_type,
                    "Objective-C methods, blocks, and non-K&R-style functions",
                ),
                _ => (DiagId::sema_attribute_wrong_decl_type, "non-K&R-style functions"),
            };
            let msg = self.diag(id, node.loc).arg(shown).arg(description);
            self.emit(msg);
            return;
        }
        let words = self.ast.lists.get(list).to_vec();
        let Some((&head, words)) = words.split_first() else { return };
        let ident = head.checked_sub(1).map(Symbol::from_index);
        if name != "format_arg" && ident.is_none() {
            let msg =
                self.diag(DiagId::sema_attribute_param_not_ident, node.loc).arg(shown).arg("1");
            self.emit(msg);
            return;
        }
        let slots = self.attr_param_slots(decl, proto);
        match name {
            "argument_with_type_tag" | "pointer_with_type_tag" => self.check_type_tag_indices(
                node,
                &shown,
                name == "pointer_with_type_tag",
                words,
                (slots, proto),
            ),
            "format_arg" | "format_matches" => self.check_format_indices(
                node,
                &shown,
                name == "format_matches",
                words,
                (slots, proto),
            ),
            "swift_async" => {
                if let Some(ident) = ident {
                    self.check_swift_async_index(
                        decl,
                        &shown,
                        node.loc,
                        (ident, words),
                        (slots, proto),
                    );
                }
            }
            _ => self.check_ownership_indices(
                node,
                &shown,
                name == "ownership_returns",
                words,
                (slots, proto),
            ),
        }
    }

    pub(crate) fn attr_index_operand<'a>(
        &self,
        name: &'a str,
        loc: Loc,
        number: usize,
        raw: u32,
    ) -> (IndexOperand<'a>, Option<ExprId>) {
        let expr = ExprId::from_raw(raw);
        let range = expr.map(|id| self.expr_range(id));
        (IndexOperand { name, loc, number, range }, expr)
    }

    fn check_type_tag_indices(
        &mut self,
        node: &AttrNode,
        name: &str,
        pointer: bool,
        words: &[u32],
        (slots, proto): (ParamSlots, FuncProto),
    ) {
        let [_, arg, tag] = words else { return };
        let mut argument = None;
        for (number, raw) in [(2, *arg), (3, *tag)] {
            let (operand, expr) = self.attr_index_operand(name, node.loc, number, raw);
            let Some(value) = self.attr_index_integer(operand, expr) else { return };
            let index = u64::from(u32::try_from(value).unwrap_or(u32::MAX));
            let Some(slot) =
                self.check_attr_param_index(slots, operand, index, ParamIndexUse::Variadic)
            else {
                return;
            };
            if number == 2 {
                argument = slot.parameter();
            }
        }
        let types = &self.ast.types;
        if pointer && !argument.is_some_and(|index| types.is_pointer(types.params(&proto)[index])) {
            let msg = self.diag(DiagId::sema_attribute_pointer_args_only_error, node.loc).arg(name);
            self.emit(msg);
        }
    }

    fn check_format_indices(
        &mut self,
        node: &AttrNode,
        name: &str,
        matches: bool,
        words: &[u32],
        (slots, proto): (ParamSlots, FuncProto),
    ) {
        let index = usize::from(matches);
        let Some(&raw) = words.get(index) else { return };
        let (operand, expr) = self.attr_index_operand(name, node.loc, index + 1, raw);
        let Some(value) = self.attr_index_integer(operand, expr) else { return };
        let (value, usage) = if matches {
            let at = expr.map_or(node.loc, |e| self.ast.exprs.get(e).loc());
            let Some(number) = self.attr_index_u32(value, at) else { return };
            (number, ParamIndexUse::FormatString)
        } else {
            (u32::try_from(value).unwrap_or(u32::MAX), ParamIndexUse::TypeChecked)
        };
        let Some(slot) = self.check_attr_param_index(slots, operand, u64::from(value), usage)
        else {
            return;
        };
        if !slot
            .parameter()
            .is_some_and(|index| self.format_string_type(self.ast.types.params(&proto)[index]))
        {
            self.error(DiagId::sema_format_attribute_not_string, node.loc);
        } else if !matches && !self.format_string_type(proto.ret()) {
            self.error(DiagId::sema_format_attribute_result_not_string, node.loc);
        }
    }

    fn check_ownership_indices(
        &mut self,
        node: &AttrNode,
        name: &str,
        returns: bool,
        words: &[u32],
        (slots, proto): (ParamSlots, FuncProto),
    ) {
        if returns && words.len() > 2 {
            let max = if self.clang_compat >= 22 { "2" } else { "1" };
            let msg =
                self.diag(DiagId::sema_attribute_too_many_arguments, node.loc).arg(name).arg(max);
            self.emit(msg);
            return;
        }
        if !returns && words.len() < 2 {
            let msg =
                self.diag(DiagId::sema_attribute_too_few_arguments, node.loc).arg(name).arg("2");
            self.emit(msg);
            return;
        }
        if returns && self.clang_compat >= 22 && !self.ast.types.is_pointer(proto.ret()) {
            let msg = self.diag(DiagId::sema_ownership_returns_pointer, node.loc).arg(name);
            self.emit(msg);
            return;
        }
        for (i, &raw) in words[1..].iter().enumerate() {
            // Clang numbers ownership operands starting after the resource name.
            let (operand, expr) = self.attr_index_operand(name, node.loc, i + 1, raw);
            let Some(value) = self.attr_index_integer(operand, expr) else { return };
            let index = u64::from(u32::try_from(value).unwrap_or(u32::MAX));
            let Some(slot) =
                self.check_attr_param_index(slots, operand, index, ParamIndexUse::TypeChecked)
            else {
                return;
            };
            let valid = slot.parameter().is_some_and(|index| {
                let ty = self.ast.types.params(&proto)[index];
                if returns { self.ast.types.is_integral(ty) } else { self.ast.types.is_pointer(ty) }
            });
            if !valid {
                let id = if returns {
                    DiagId::sema_ownership_integer_args
                } else {
                    DiagId::sema_attribute_pointer_args_only_error
                };
                let mut msg = self.diag(id, node.loc).arg(name);
                if let Some(range) = operand.range {
                    msg = msg.range(range);
                }
                self.emit(msg);
                return;
            }
        }
    }

    fn check_swift_async_index(
        &mut self,
        decl: DeclId,
        name: &str,
        loc: Loc,
        (ident, words): (Symbol, &[u32]),
        (slots, proto): (ParamSlots, FuncProto),
    ) {
        match self.ast.symbols().as_str(ident) {
            "none" => {
                if words.len() != 1 {
                    let msg = self
                        .diag(DiagId::parse_attribute_wrong_arg_count, loc)
                        .arg(name.trim_matches('\''))
                        .arg("1");
                    self.emit(msg);
                }
                return;
            }
            "swift_private" | "not_swift_private" => {}
            _ => {
                let msg = self.diag(DiagId::sema_swift_async_bad_convention, loc).arg(name);
                self.emit(msg);
                return;
            }
        }
        let [_, raw] = words else {
            let msg =
                self.diag(DiagId::sema_attribute_wrong_number_arguments, loc).arg(name).arg("2");
            self.emit(msg);
            return;
        };
        let (operand, expr) = self.attr_index_operand(name, loc, 2, *raw);
        let Some(value) = self.attr_index_integer(operand, expr) else { return };
        let index = u64::from(u32::try_from(value).unwrap_or(u32::MAX));
        let Some(index) = self
            .check_attr_param_index(slots, operand, index, ParamIndexUse::Named)
            .and_then(ParamSlot::parameter)
        else {
            return;
        };
        // Kiln has no block pointer types. An ordinary function pointer
        // cannot stand in for Clang's completion block.
        let ty = self.ast.types.params(&proto)[index];
        let at = self.param_decls(decl).get(index).map_or(loc, |&p| self.ast.decls.get(p).loc());
        let msg = self.diag(DiagId::sema_swift_async_bad_block_type, at).arg(self.ty_arg(ty));
        self.emit(msg);
    }
}
