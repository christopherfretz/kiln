//! Move-normalized per-member identities within an enclosing `LinkageEntity`.
//!
//! Each key starts with a distinct domain tag byte so nested declarations and
//! auxiliary objects never collide with each other or with the enclosing
//! entity's own direct symbols (`member_key = None`). Referenced external
//! declarations are encoded through the caller's move-normalized identity
//! closure (`decl_identity_key(..., rename)` or `DeclIdentityMove::entity_key`),
//! so pre- and post-move translation units produce identical keys without
//! embedding raw namespace spellings or mangled text.

use kiln_abi::mangle::Structor;
use kiln_ast::consts::{ConstValue, MemberKind, PtrBase, Scalar};
use kiln_ast::decl::{DeclFlags, DeclKind, PayloadClass};
use kiln_ast::ids::{ArgListId, ConstValueId, TemplateNameId};
use kiln_ast::names::DeclNameView;
use kiln_ast::types::{ArgView, TemplateName, TypeView};
use kiln_ast::{Ast, DeclId, QualType};
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;

const MAX_DEPTH: u32 = 64;

const TAG_NESTED_DECL: u8 = b'M';
const TAG_NESTED_AUX: u8 = b'N';
const TAG_THUNK: u8 = b'H';
const TAG_STATIC_LOCAL: u8 = b'S';
const TAG_REF_TEMP: u8 = b'G';
const TAG_CTOR_VTABLE: u8 = b'C';
const TAG_POINTER_RTTI: u8 = b'P';
const TAG_PARAM_OBJECT: u8 = b'O';

/// Declaration-order discriminators for local and unnamed tags, built lazily
/// once per `TuLinkage` collection.
#[derive(Default)]
pub(super) struct TagNumbers {
    local_tags: Option<FxHashMap<DeclId, u32>>,
    unnamed_tags: Option<FxHashMap<DeclId, u32>>,
    closure_order: Option<FxHashMap<DeclId, u32>>,
    local_vars: Option<FxHashMap<DeclId, u32>>,
}

impl TagNumbers {
    fn local_tag(&mut self, ast: &Ast, d: DeclId) -> u32 {
        let first = ast.first(d);
        let table = self.local_tags.get_or_insert_with(|| {
            let mut counts: FxHashMap<(DeclId, Symbol), u32> = FxHashMap::default();
            let mut map = FxHashMap::default();
            for x in ast.decls.ids() {
                if ast.first(x) != x {
                    continue;
                }
                let node = ast.decls.get(x);
                if !matches!(node.kind(), DeclKind::CXXRecord | DeclKind::Enum)
                    || ast.closure_lambda(x).is_some()
                {
                    continue;
                }
                let Some(parent) = ast.semantic_parent(x).map(|p| ast.first(p)) else {
                    continue;
                };
                let sym = match ast.names.view(node.name()) {
                    DeclNameView::Identifier(s) => Some(s),
                    DeclNameView::Empty => ast
                        .decls
                        .typedef_for_anon(x)
                        .and_then(|td| ast.decls.get(td).name().as_ident()),
                    _ => None,
                };
                if let Some(sym) = sym {
                    let c = counts.entry((parent, sym)).or_insert(0);
                    map.insert(x, *c);
                    *c += 1;
                }
            }
            map
        });
        table.get(&first).copied().unwrap_or(0)
    }

    fn unnamed_tag(&mut self, ast: &Ast, d: DeclId) -> u32 {
        let first = ast.first(d);
        let table = self.unnamed_tags.get_or_insert_with(|| {
            let mut counts: FxHashMap<DeclId, u32> = FxHashMap::default();
            let mut map = FxHashMap::default();
            for x in ast.decls.ids() {
                if ast.first(x) != x {
                    continue;
                }
                let node = ast.decls.get(x);
                if !matches!(node.kind(), DeclKind::CXXRecord | DeclKind::Enum)
                    || ast.closure_lambda(x).is_some()
                    || !matches!(ast.names.view(node.name()), DeclNameView::Empty)
                    || ast.decls.typedef_for_anon(x).is_some()
                {
                    continue;
                }
                let Some(parent) = ast.semantic_parent(x).map(|p| ast.first(p)) else {
                    continue;
                };
                let c = counts.entry(parent).or_insert(0);
                map.insert(x, *c);
                *c += 1;
            }
            map
        });
        table.get(&first).copied().unwrap_or(0)
    }

    fn closure_ordinal(&mut self, ast: &Ast, d: DeclId) -> u32 {
        let first = ast.first(d);
        let table = self.closure_order.get_or_insert_with(|| {
            let mut counts: FxHashMap<DeclId, u32> = FxHashMap::default();
            let mut map = FxHashMap::default();
            for x in ast.decls.ids() {
                if ast.first(x) != x || ast.closure_lambda(x).is_none() {
                    continue;
                }
                let Some(parent) =
                    ast.closure_owner(x).or_else(|| ast.semantic_parent(x)).map(|p| ast.first(p))
                else {
                    continue;
                };
                let c = counts.entry(parent).or_insert(0);
                map.insert(x, *c);
                *c += 1;
            }
            map
        });
        table.get(&first).copied().unwrap_or(0)
    }

    fn local_var_ordinal(&mut self, ast: &Ast, d: DeclId) -> u32 {
        let first = ast.first(d);
        let table = self.local_vars.get_or_insert_with(|| {
            let mut counts: FxHashMap<(DeclId, Option<Symbol>), u32> = FxHashMap::default();
            let mut map = FxHashMap::default();
            for x in ast.decls.ids() {
                if ast.first(x) != x {
                    continue;
                }
                let node = ast.decls.get(x);
                if !matches!(
                    node.kind(),
                    DeclKind::Var | DeclKind::VarTemplateSpecialization | DeclKind::Field
                ) {
                    continue;
                }
                let Some(parent) = ast.semantic_parent(x).map(|p| ast.first(p)) else {
                    continue;
                };
                let c = counts.entry((parent, node.name().as_ident())).or_insert(0);
                map.insert(x, *c);
                *c += 1;
            }
            map
        });
        table.get(&first).copied().unwrap_or(0)
    }
}

/// Encode the move-normalized identity of nested declaration `child` relative
/// to its enclosing ABI owner `owner`.
pub(super) fn nested_member_key(
    ast: &Ast,
    tags: &mut TagNumbers,
    owner: DeclId,
    child: DeclId,
    key_of: &dyn Fn(DeclId) -> Option<Box<[u8]>>,
) -> Option<Box<[u8]>> {
    let mut enc = Encoder { ast, tags, owner: ast.first(owner), key_of, out: Vec::new() };
    enc.out.push(TAG_NESTED_DECL);
    enc.encode_relative_path(enc.owner, ast.first(child), 0)?;
    Some(enc.out.into_boxed_slice())
}

/// Scope an auxiliary sub-key (`thunk`, `static_local`, `ctor_vtable`, etc.)
/// beneath a nested declaration's key so nested auxiliaries never collide with
/// top-level auxiliaries or with the nested declaration's own symbols.
pub(super) fn scope_under(parent_key: &[u8], aux_key: &[u8]) -> Box<[u8]> {
    let mut out = Vec::with_capacity(1 + 4 + parent_key.len() + aux_key.len());
    out.push(TAG_NESTED_AUX);
    put_bytes(&mut out, parent_key);
    out.extend_from_slice(aux_key);
    out.into_boxed_slice()
}

pub(super) fn thunk_key(variant: Structor, this: (i64, i64), ret: (i64, i64)) -> Box<[u8]> {
    let mut out = Vec::with_capacity(1 + 1 + 32);
    out.push(TAG_THUNK);
    out.push(match variant {
        Structor::Complete => 0,
        Structor::Base => 1,
        Structor::Deleting => 2,
    });
    out.extend_from_slice(&this.0.to_le_bytes());
    out.extend_from_slice(&this.1.to_le_bytes());
    out.extend_from_slice(&ret.0.to_le_bytes());
    out.extend_from_slice(&ret.1.to_le_bytes());
    out.into_boxed_slice()
}

pub(super) fn static_local_key(name: &str, index: u32) -> Box<[u8]> {
    let mut out = Vec::with_capacity(1 + 4 + name.len() + 4);
    out.push(TAG_STATIC_LOCAL);
    put_bytes(&mut out, name.as_bytes());
    put_u32(&mut out, index);
    out.into_boxed_slice()
}

pub(super) fn ref_temp_key(local: Option<(&str, u32)>, mangling_index: u32) -> Box<[u8]> {
    let mut out = Vec::with_capacity(16);
    out.push(TAG_REF_TEMP);
    match local {
        Some((name, idx)) => {
            out.push(1);
            put_bytes(&mut out, name.as_bytes());
            put_u32(&mut out, idx);
        }
        None => out.push(0),
    }
    put_u32(&mut out, mangling_index);
    out.into_boxed_slice()
}

pub(super) fn ctor_vtable_key(
    ast: &Ast,
    tags: &mut TagNumbers,
    owner: DeclId,
    offset: i64,
    sub_class: DeclId,
    key_of: &dyn Fn(DeclId) -> Option<Box<[u8]>>,
) -> Option<Box<[u8]>> {
    let mut enc = Encoder { ast, tags, owner: ast.first(owner), key_of, out: Vec::new() };
    enc.out.push(TAG_CTOR_VTABLE);
    enc.out.extend_from_slice(&offset.to_le_bytes());
    enc.encode_decl_ref(ast.first(sub_class), 0)?;
    Some(enc.out.into_boxed_slice())
}

pub(super) fn pointer_rtti_key(
    ast: &Ast,
    tags: &mut TagNumbers,
    owner: DeclId,
    ty: QualType,
    key_of: &dyn Fn(DeclId) -> Option<Box<[u8]>>,
) -> Option<Box<[u8]>> {
    let mut enc = Encoder { ast, tags, owner: ast.first(owner), key_of, out: Vec::new() };
    enc.out.push(TAG_POINTER_RTTI);
    enc.encode_type(ty, 0)?;
    Some(enc.out.into_boxed_slice())
}

pub(super) fn param_object_key(
    ast: &Ast,
    tags: &mut TagNumbers,
    owner: DeclId,
    obj: DeclId,
    key_of: &dyn Fn(DeclId) -> Option<Box<[u8]>>,
) -> Option<Box<[u8]>> {
    let val = ast.templates.param_object_value(obj)?;
    let ty = ast.decls.get(obj).ty()?;
    let mut enc = Encoder { ast, tags, owner: ast.first(owner), key_of, out: Vec::new() };
    enc.out.push(TAG_PARAM_OBJECT);
    enc.encode_type(ty, 0)?;
    enc.encode_const_value(val, 0)?;
    Some(enc.out.into_boxed_slice())
}

struct Encoder<'a> {
    ast: &'a Ast,
    tags: &'a mut TagNumbers,
    owner: DeclId,
    key_of: &'a dyn Fn(DeclId) -> Option<Box<[u8]>>,
    out: Vec<u8>,
}

impl Encoder<'_> {
    fn relative_chain(&self, anchor: DeclId, target: DeclId) -> Option<Vec<DeclId>> {
        let ast = self.ast;
        let anchor = ast.first(anchor);
        let mut cur = ast.first(target);
        let mut steps = Vec::new();
        for _ in 0..MAX_DEPTH {
            if cur == anchor {
                steps.reverse();
                return Some(steps);
            }
            steps.push(cur);
            let parent = ast.closure_owner(cur).or_else(|| ast.semantic_parent(cur))?;
            let parent = ast.first(parent);
            if parent == cur {
                return None;
            }
            cur = parent;
        }
        None
    }

    fn encode_relative_path(&mut self, anchor: DeclId, target: DeclId, depth: u32) -> Option<()> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let steps = self.relative_chain(anchor, target)?;
        if steps.is_empty() {
            return None;
        }
        put_u32(&mut self.out, u32::try_from(steps.len()).ok()?);
        for step in steps {
            self.encode_step(step, depth + 1)?;
        }
        Some(())
    }

    fn encode_step(&mut self, d: DeclId, depth: u32) -> Option<()> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let ast = self.ast;
        if let Some(lambda) = ast.closure_lambda(d) {
            return self.encode_lambda_step(d, lambda, depth);
        }
        let node = ast.decls.get(d);
        let kind = node.kind();
        if kind.is_function() {
            return self.encode_function_step(d, depth);
        }
        if matches!(
            kind,
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization | DeclKind::Enum
        ) {
            self.out.push(b'T');
            self.out.push(kind as u8);
            match ast.names.view(node.name()) {
                DeclNameView::Identifier(sym) => {
                    self.out.push(1);
                    put_bytes(&mut self.out, ast.symbols().as_str(sym).as_bytes());
                    let disc = self.tags.local_tag(ast, d);
                    put_u32(&mut self.out, disc);
                }
                DeclNameView::Empty => {
                    if let Some(td) = ast
                        .decls
                        .typedef_for_anon(d)
                        .and_then(|td| ast.decls.get(td).name().as_ident())
                    {
                        self.out.push(2);
                        put_bytes(&mut self.out, ast.symbols().as_str(td).as_bytes());
                        let disc = self.tags.local_tag(ast, d);
                        put_u32(&mut self.out, disc);
                    } else {
                        self.out.push(3);
                        let disc = self.tags.unnamed_tag(ast, d);
                        put_u32(&mut self.out, disc);
                    }
                }
                _ => return None,
            }
            if let Some((_, spec)) = ast.spec_info(d) {
                self.out.push(1);
                self.encode_args(spec.args, depth + 1)?;
            } else {
                self.out.push(0);
            }
            return Some(());
        }
        if matches!(kind, DeclKind::Field | DeclKind::Var | DeclKind::VarTemplateSpecialization) {
            self.out.push(if kind == DeclKind::Field { b'D' } else { b'V' });
            if let Some(sym) = node.name().as_ident() {
                self.out.push(1);
                put_bytes(&mut self.out, ast.symbols().as_str(sym).as_bytes());
            } else {
                self.out.push(0);
            }
            let ord = self.tags.local_var_ordinal(ast, d);
            put_u32(&mut self.out, ord);
            return Some(());
        }
        if kind == DeclKind::ParmVar
            && let Some(owner) = node.ctx()
            && let Some(func) = ast.decls.function(owner)
            && let Some(slot) = ast.lists.iter::<DeclId>(func.params).position(|p| p == d)
        {
            self.out.push(b'A');
            put_u32(&mut self.out, u32::try_from(slot).ok()?);
            return Some(());
        }
        None
    }

    fn encode_lambda_step(
        &mut self,
        d: DeclId,
        lambda: kiln_ast::ids::LambdaId,
        depth: u32,
    ) -> Option<()> {
        let ast = self.ast;
        let data = ast.exprs.lambdas.get(lambda);
        self.out.push(b'L');
        if let Some(param) = data.mangling.context
            && ast.decls.get(param).kind() == DeclKind::ParmVar
        {
            let owner = ast.decls.get(param).ctx()?;
            let params = ast.decls.function(owner)?.params;
            let slot = ast.lists.iter::<DeclId>(params).position(|p| p == param)?;
            self.out.push(1);
            put_u32(&mut self.out, u32::try_from(slot).ok()?);
        } else {
            self.out.push(0);
        }
        if data.mangling.number != 0 {
            self.out.push(1);
            put_u32(&mut self.out, data.mangling.number);
        } else {
            self.out.push(0);
            let ord = self.tags.closure_ordinal(ast, d);
            put_u32(&mut self.out, ord);
        }
        if let Some(call) = data.call_op {
            self.out.push(1);
            let template = ast.described_template(call).and_then(|t| ast.template_info(t));
            if let Some(t) = template {
                let list = ast.templates.param_list(t.params);
                let params: Vec<_> = ast.lists.iter::<DeclId>(list.params).collect();
                self.out.push(1);
                put_u32(&mut self.out, u32::try_from(params.len()).ok()?);
                for p in params {
                    self.out.push(ast.decls.get(p).kind() as u8);
                    self.out.push(u8::from(ast.decls.get(p).has(DeclFlags::IMPLICIT)));
                }
            } else {
                self.out.push(0);
            }
            // Encode the lambda's non-dependent call signature when concrete
            // (generic lambda call_op has dependent parameter types).
            if !ast.decls.get(call).has(DeclFlags::DEPENDENT_CTX) && template.is_none() {
                self.out.push(1);
                self.encode_fn_signature(call, false, depth + 1)?;
            } else {
                self.out.push(0);
            }
        } else {
            self.out.push(0);
        }
        Some(())
    }

    fn encode_function_step(&mut self, d: DeclId, depth: u32) -> Option<()> {
        let ast = self.ast;
        let node = ast.decls.get(d);
        self.out.push(b'F');
        self.out.push(node.kind() as u8);
        match ast.names.view(node.name()) {
            DeclNameView::Identifier(sym) => {
                self.out.push(1);
                put_bytes(&mut self.out, ast.symbols().as_str(sym).as_bytes());
            }
            DeclNameView::Operator(op) => {
                self.out.push(2);
                self.out.push(op as u8);
            }
            DeclNameView::Constructor(_) => self.out.push(3),
            DeclNameView::Destructor(_) => self.out.push(4),
            DeclNameView::Conversion(ty) => {
                self.out.push(5);
                self.encode_type(ty, depth + 1)?;
            }
            DeclNameView::LiteralOperator(sym) => {
                self.out.push(6);
                put_bytes(&mut self.out, ast.symbols().as_str(sym).as_bytes());
            }
            _ => return None,
        }
        let templated = if let Some((_, spec)) = ast.spec_info(d) {
            self.out.push(1);
            self.encode_args(spec.args, depth + 1)?;
            true
        } else {
            self.out.push(0);
            false
        };
        self.encode_fn_signature(d, templated, depth + 1)
    }

    fn encode_fn_signature(&mut self, d: DeclId, include_ret: bool, depth: u32) -> Option<()> {
        let ast = self.ast;
        let decl = ast.decls.get(d);
        let func = ast.decls.function(d)?;
        let ty = ast.types.canonical(decl.ty()?);
        let TypeView::Function(proto) = ast.types.view(ty.ty()) else {
            return None;
        };
        let info = proto.info();
        if info.param_abis() != 0 {
            return None;
        }
        self.out.extend_from_slice(&info.bits().to_le_bytes());
        self.out.push(u8::from(func.spec.has_explicit_object()));
        if include_ret || decl.kind() == DeclKind::CXXConversion {
            self.encode_type(proto.ret(), depth + 1)?;
        }
        let params = ast.types.params(&proto);
        put_u32(&mut self.out, u32::try_from(params.len()).ok()?);
        for &p in params {
            self.encode_type(p, depth + 1)?;
        }
        Some(())
    }

    fn encode_decl_ref(&mut self, d: DeclId, depth: u32) -> Option<()> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let first = self.ast.first(d);
        if first == self.owner {
            self.out.push(b'0');
            return Some(());
        }
        if self.relative_chain(self.owner, first).is_some() {
            self.out.push(b'R');
            return self.encode_relative_path(self.owner, first, depth + 1);
        }
        if let Some(k) = (self.key_of)(first) {
            self.out.push(b'K');
            put_bytes(&mut self.out, &k);
            return Some(());
        }
        // Local type nested inside a different externally-keyed owner (for
        // example, a local class returned via deduced `auto` from another
        // inline function).
        let mut cur = first;
        for _ in 0..MAX_DEPTH {
            let parent = self
                .ast
                .closure_owner(cur)
                .or_else(|| self.ast.semantic_parent(cur))
                .map(|p| self.ast.first(p))?;
            if parent == cur || parent == self.ast.tu || parent == self.owner {
                break;
            }
            if let Some(owner_key) = (self.key_of)(parent) {
                self.out.push(b'X');
                put_bytes(&mut self.out, &owner_key);
                return self.encode_relative_path(parent, first, depth + 1);
            }
            cur = parent;
        }
        None
    }

    fn encode_type(&mut self, q: QualType, depth: u32) -> Option<()> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let ast = self.ast;
        let q = ast.types.canonical(q);
        self.out.push(q.quals().bits());
        match ast.types.view(q.ty()) {
            TypeView::Builtin(b) => {
                self.out.push(1);
                self.out.push(b as u8);
            }
            TypeView::BitInt { signed, width, .. } => {
                self.out.push(2);
                self.out.push(u8::from(signed));
                put_u32(&mut self.out, width);
            }
            TypeView::Pointer(inner) => {
                self.out.push(3);
                self.encode_type(inner, depth + 1)?;
            }
            TypeView::LValueRef(inner) => {
                self.out.push(4);
                self.encode_type(inner, depth + 1)?;
            }
            TypeView::RValueRef(inner) => {
                self.out.push(5);
                self.encode_type(inner, depth + 1)?;
            }
            TypeView::MemberPointer { pointee, class } => {
                self.out.push(6);
                self.encode_type(QualType::unqual(class), depth + 1)?;
                self.encode_type(pointee, depth + 1)?;
            }
            TypeView::ConstantArray(arr) => {
                self.out.push(7);
                self.out.extend_from_slice(&arr.size.to_le_bytes());
                self.encode_type(arr.elem, depth + 1)?;
            }
            TypeView::IncompleteArray(elem) => {
                self.out.push(8);
                self.encode_type(elem, depth + 1)?;
            }
            TypeView::Function(proto) => {
                let info = proto.info();
                if info.param_abis() != 0 {
                    return None;
                }
                self.out.push(9);
                self.out.extend_from_slice(&info.bits().to_le_bytes());
                self.encode_type(proto.ret(), depth + 1)?;
                let params = ast.types.params(&proto);
                put_u32(&mut self.out, u32::try_from(params.len()).ok()?);
                for &p in params {
                    self.encode_type(p, depth + 1)?;
                }
            }
            TypeView::Record(rd) => {
                self.out.push(10);
                self.encode_decl_ref(rd, depth + 1)?;
            }
            TypeView::Enum(ed) => {
                self.out.push(11);
                self.encode_decl_ref(ed, depth + 1)?;
            }
            TypeView::Paren(inner) => {
                self.encode_type(inner, depth + 1)?;
            }
            TypeView::Complex(inner) => {
                self.out.push(12);
                self.encode_type(inner, depth + 1)?;
            }
            TypeView::Atomic(inner) => {
                self.out.push(13);
                self.encode_type(inner, depth + 1)?;
            }
            TypeView::Vector { elem, count, kind, .. } => {
                self.out.push(14);
                self.out.push(kind as u8);
                put_u32(&mut self.out, count);
                self.encode_type(elem, depth + 1)?;
            }
            TypeView::ExtQual { base, word } => {
                self.out.push(15);
                put_u32(&mut self.out, word);
                self.encode_type(base, depth + 1)?;
            }
            _ => return None,
        }
        Some(())
    }

    fn encode_args(&mut self, list: ArgListId, depth: u32) -> Option<()> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let args = self.ast.types.args(list);
        put_u32(&mut self.out, u32::try_from(args.len()).ok()?);
        for arg in args {
            match arg.view() {
                ArgView::Null => self.out.push(0),
                ArgView::Type(q) => {
                    self.out.push(1);
                    self.encode_type(q, depth + 1)?;
                }
                ArgView::Value { ty, value } => {
                    self.out.push(2);
                    self.encode_type(ty, depth + 1)?;
                    self.encode_const_value(value, depth + 1)?;
                }
                ArgView::Template(tn) => {
                    self.out.push(3);
                    self.encode_template_name(tn, depth + 1)?;
                }
                ArgView::Pack(inner) => {
                    self.out.push(4);
                    self.encode_args(inner, depth + 1)?;
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn encode_template_name(&mut self, mut tn: TemplateNameId, depth: u32) -> Option<()> {
        if depth >= MAX_DEPTH {
            return None;
        }
        loop {
            match self.ast.types.template_name_view(tn) {
                TemplateName::Template(d) => return self.encode_decl_ref(d, depth + 1),
                TemplateName::Qualified { underlying, .. } => tn = underlying,
                _ => return None,
            }
        }
    }

    fn encode_const_value(&mut self, v: ConstValueId, depth: u32) -> Option<()> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let store = &self.ast.consts;
        match store.get(v) {
            ConstValue::Scalar(Scalar::Int { ty, signed, bits }) => {
                self.out.push(1);
                self.out.push(u8::from(signed));
                self.encode_type(ty, depth + 1)?;
                put_u32(&mut self.out, bits.width());
                let words = bits.words();
                put_u32(&mut self.out, u32::try_from(words.len()).ok()?);
                for &w in words {
                    self.out.extend_from_slice(&w.to_le_bytes());
                }
            }
            ConstValue::Scalar(Scalar::Bool { ty, value }) => {
                self.out.push(2);
                self.encode_type(ty, depth + 1)?;
                self.out.push(u8::from(value));
            }
            ConstValue::Scalar(Scalar::Float { ty, kind, bits }) => {
                self.out.push(3);
                self.encode_type(ty, depth + 1)?;
                self.out.push(kind as u8);
                self.out.extend_from_slice(&bits.to_le_bytes());
            }
            ConstValue::Scalar(Scalar::Null { ty, kind }) => {
                self.out.push(4);
                self.encode_type(ty, depth + 1)?;
                self.out.push(kind as u8);
            }
            ConstValue::Scalar(Scalar::Pointer { ty, base, offset, designated, past, unions }) => {
                self.out.push(5);
                self.encode_type(ty, depth + 1)?;
                self.out.push(u8::from(past));
                self.out.extend_from_slice(&offset.to_le_bytes());
                self.encode_ptr_base(base, depth + 1)?;
                if let Some(q) = designated {
                    self.out.push(1);
                    self.encode_type(q, depth + 1)?;
                } else {
                    self.out.push(0);
                }
                let union_path = store.union_path(unions);
                put_u32(&mut self.out, u32::try_from(union_path.len()).ok()?);
                for &f in union_path {
                    self.encode_decl_ref(f, depth + 1)?;
                }
            }
            ConstValue::Scalar(Scalar::MemberPtr { ty, member, kind, derived, path }) => {
                self.out.push(6);
                self.encode_type(ty, depth + 1)?;
                self.out.push(u8::from(kind == MemberKind::Function) | u8::from(derived) << 1);
                self.encode_decl_ref(member, depth + 1)?;
                put_u32(&mut self.out, u32::try_from(path.len()).ok()?);
                for &p in path {
                    self.encode_decl_ref(p, depth + 1)?;
                }
            }
            ConstValue::Aggregate(img) => {
                self.out.push(7);
                self.encode_type(img.ty, depth + 1)?;
                put_bytes(&mut self.out, img.bytes);
                put_u32(&mut self.out, u32::try_from(img.padding.len()).ok()?);
                for pad in img.padding {
                    put_u32(&mut self.out, pad.start);
                    put_u32(&mut self.out, pad.len);
                }
                put_u32(&mut self.out, u32::try_from(img.unions.len()).ok()?);
                for u in img.unions {
                    put_u32(&mut self.out, u.at);
                    self.encode_decl_ref(u.field, depth + 1)?;
                }
                put_u32(&mut self.out, u32::try_from(img.relocs.len()).ok()?);
                for r in img.relocs {
                    put_u32(&mut self.out, r.at);
                    self.encode_const_value(r.value, depth + 1)?;
                }
            }
            ConstValue::Scalar(_) => return None,
        }
        Some(())
    }

    fn encode_ptr_base(&mut self, base: PtrBase, depth: u32) -> Option<()> {
        match base {
            PtrBase::Decl(d) => {
                self.out.push(1);
                if self.ast.decls.get(d).kind() == DeclKind::TemplateParamObject {
                    let v = self.ast.templates.param_object_value(d)?;
                    self.out.push(1);
                    self.encode_const_value(v, depth + 1)?;
                } else {
                    self.out.push(0);
                    self.encode_decl_ref(d, depth + 1)?;
                }
            }
            PtrBase::Function(f) => {
                self.out.push(2);
                self.encode_decl_ref(f, depth + 1)?;
            }
            PtrBase::Const(v) => {
                self.out.push(3);
                self.encode_const_value(v, depth + 1)?;
            }
            _ => return None,
        }
        Some(())
    }
}

/// Whether `d` is a member function of a local class (`[class.local]/2`),
/// including a class nested inside a local class. Friend functions declared
/// inside a local class have a namespace/TU semantic parent and return `false`.
pub(super) fn is_local_class_member(ast: &Ast, d: DeclId) -> bool {
    let Some(parent) = ast.semantic_parent(d) else {
        return false;
    };
    ast.decls.get(parent).kind().payload() == PayloadClass::Record
        && kiln_abi::mangle::enclosing_function(ast, parent).is_some()
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_u32(out, u32::try_from(bytes.len()).unwrap_or(u32::MAX));
    out.extend_from_slice(bytes);
}
