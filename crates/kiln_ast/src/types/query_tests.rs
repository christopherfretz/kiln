//! WP-655: the `TypeContext` kind queries read the canonical node
//! directly. Each must agree with the `TypeView` match it replaced, on a
//! node of every `TypeKind`.

use super::context::{TypeContext, TypeView};
use super::func::{ExcSpec, FuncInfo};
use super::kinds::{BuiltinType, Quals, TypeFlags, TypeKind};
use super::layout::TargetTypes;
use super::node::{ConstArray, Key, Shape, shape};

use crate::ids::{ArgListId, DeclId, ExprId, QualType, RawId, TypeId};

/// The pre-WP-655 bodies, kept as the reference.
mod reference {
    use super::*;

    pub fn builtin(c: &TypeContext, q: QualType) -> Option<BuiltinType> {
        match c.canonical_view(q) {
            TypeView::Builtin(b) => Some(b),
            _ => None,
        }
    }

    pub fn pointee(c: &TypeContext, q: QualType) -> Option<QualType> {
        match c.canonical_view(q) {
            TypeView::Pointer(p) | TypeView::LValueRef(p) | TypeView::RValueRef(p) => Some(p),
            TypeView::MemberPointer { pointee, .. } => Some(pointee),
            _ => None,
        }
    }

    pub fn element(c: &TypeContext, q: QualType) -> Option<QualType> {
        match c.canonical_view(q) {
            TypeView::ConstantArray(a) => Some(a.elem),
            TypeView::IncompleteArray(e)
            | TypeView::Complex(e)
            | TypeView::VariableArray { elem: e, .. }
            | TypeView::DependentSizedArray { elem: e, .. }
            | TypeView::Vector { elem: e, .. }
            | TypeView::DependentVector { elem: e, .. } => Some(e),
            _ => None,
        }
    }

    pub fn array_size(c: &TypeContext, q: QualType) -> Option<u64> {
        match c.canonical_view(q) {
            TypeView::ConstantArray(a) => Some(a.size),
            _ => None,
        }
    }

    pub fn as_atomic(c: &TypeContext, q: QualType) -> Option<QualType> {
        match c.canonical_view(q) {
            TypeView::Atomic(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_complex(c: &TypeContext, q: QualType) -> Option<QualType> {
        match c.canonical_view(q) {
            TypeView::Complex(e) => Some(e),
            _ => None,
        }
    }

    pub fn as_record(c: &TypeContext, q: QualType) -> Option<DeclId> {
        match c.canonical_view(q) {
            TypeView::Record(d) => Some(d),
            TypeView::TemplateSpecialization { .. } => {
                let mut t = q;
                loop {
                    if let TypeView::InjectedClassName { pattern, .. } = c.view(t.ty()) {
                        return Some(pattern);
                    }
                    let n = c.desugar_once(t);
                    if n == t {
                        return None;
                    }
                    t = n;
                }
            }
            _ => None,
        }
    }

    pub fn as_enum(c: &TypeContext, q: QualType) -> Option<DeclId> {
        match c.canonical_view(q) {
            TypeView::Enum(d) => Some(d),
            _ => None,
        }
    }

    pub fn is_integral(c: &TypeContext, q: QualType) -> bool {
        match c.canonical_view(q) {
            TypeView::Builtin(b) => b.is_integral(),
            TypeView::BitInt { .. } => true,
            _ => false,
        }
    }

    pub fn effective_quals(c: &TypeContext, q: QualType) -> Quals {
        let mut x = c.canonical(q);
        loop {
            match c.view(x.ty()) {
                TypeView::ConstantArray(a) => x = a.elem,
                TypeView::IncompleteArray(e)
                | TypeView::VariableArray { elem: e, .. }
                | TypeView::DependentSizedArray { elem: e, .. } => x = e,
                _ => return x.quals(),
            }
            x = c.canonical(x);
        }
    }
}

/// Raw operand words: zero (decodes to the fallbacks), a valid
/// qualified type, and a valid declaration id.
fn words() -> [u32; 3] {
    let cint = QualType::new(TypeId::INT, Quals::CONST.bits());
    [0, cint.raw(), DeclId::new(7).raw()]
}

/// Builds nodes of `kind` (none for `Func`, which `function` covers).
fn nodes_of(c: &mut TypeContext, kind: TypeKind) -> Vec<TypeId> {
    let w = words();
    let mut keys: Vec<Key<'static>> = Vec::new();
    match shape(kind) {
        Shape::Inline => {
            for aux in [0u16, 1, 0x100] {
                for &d in &w {
                    keys.push(Key::inline(kind, aux, d));
                }
            }
            if kind == TypeKind::Builtin {
                for b in BuiltinType::ALL {
                    keys.push(Key::inline(kind, 0, b as u32));
                }
                keys.push(Key::inline(kind, 0, 10_000));
            }
        }
        Shape::Pair => {
            for &a in &w {
                for &b in &w {
                    keys.push(Key::pair(kind, 0, a, b));
                    keys.push(Key::pair(kind, 0x100, a, b));
                }
            }
        }
        Shape::Triple => {
            for &a in &w {
                for &b in &w {
                    keys.push(Key::triple(kind, 0, a, b, 0));
                    keys.push(Key::triple(kind, 0, a, b, w[1]));
                }
            }
        }
        Shape::Array => {
            for elem in [QualType::INT, QualType::new(TypeId::CHAR, Quals::VOLATILE.bits())] {
                keys.push(Key::Array(ConstArray { elem, size: 3, size_expr: None }));
                keys.push(Key::Array(ConstArray {
                    elem,
                    size: 0,
                    size_expr: Some(ExprId::new(1)),
                }));
            }
        }
        Shape::Func => {}
    }
    keys.iter().map(|k| c.create(k, TypeFlags::NONE, None, None)).collect()
}

fn check(c: &TypeContext, q: QualType) {
    let what = || format!("{:?} {q:?}", c.kind(c.canonical(q).ty()));
    assert_eq!(c.builtin(q), reference::builtin(c, q), "builtin {}", what());
    assert_eq!(
        c.is_error(q),
        reference::builtin(c, q) == Some(BuiltinType::Error),
        "is_error {}",
        what()
    );
    assert_eq!(c.pointee(q), reference::pointee(c, q), "pointee {}", what());
    assert_eq!(c.element(q), reference::element(c, q), "element {}", what());
    assert_eq!(c.array_size(q), reference::array_size(c, q), "array_size {}", what());
    assert_eq!(c.as_atomic(q), reference::as_atomic(c, q), "as_atomic {}", what());
    assert_eq!(c.as_complex(q), reference::as_complex(c, q), "as_complex {}", what());
    assert_eq!(c.as_record(q), reference::as_record(c, q), "as_record {}", what());
    assert_eq!(c.as_enum(q), reference::as_enum(c, q), "as_enum {}", what());
    assert_eq!(c.is_integral(q), reference::is_integral(c, q), "is_integral {}", what());
    assert_eq!(
        c.effective_quals(q),
        reference::effective_quals(c, q),
        "effective_quals {}",
        what()
    );
    for k in all_kinds() {
        let t = c.canonical(q).ty();
        let expect = (c.kind(t) == k).then(|| c.view(t));
        assert_eq!(c.view_if(t, k), expect, "view_if {k:?} {}", what());
    }
}

fn all_kinds() -> impl Iterator<Item = TypeKind> {
    (0..=u8::MAX)
        .map(TypeKind::from_u8)
        .enumerate()
        .filter_map(|(i, k)| (k as usize == i).then_some(k))
}

#[test]
fn queries_agree_with_view_on_every_kind() {
    let mut c = TypeContext::new(TargetTypes::default());
    let mut covered = Vec::new();
    let mut ids = Vec::new();
    for k in all_kinds() {
        let made = nodes_of(&mut c, k);
        if !made.is_empty() || shape(k) == Shape::Func {
            covered.push(k);
        }
        ids.extend(made);
    }
    let f = c.function(QualType::INT, &[QualType::DOUBLE], FuncInfo::default(), ExcSpec::None);
    ids.push(f.ty());
    assert_eq!(covered.len(), TypeKind::COUNT, "a kind without a test node");
    // Every builtin at its fixed id, and every node as a sugar-free
    // canonical type, plain and cv-qualified.
    ids.extend(BuiltinType::ALL.iter().map(|b| b.type_id()));
    for t in ids {
        for quals in [Quals::NONE, Quals::CONST, Quals::ALL] {
            check(&c, QualType::new(t, quals.bits()));
        }
    }
    // Sugar over each interesting canonical node: a pointer to it, an
    // array of it and a typedef-like `Paren` node are canonical-preserving
    // through `canonical`.
    let base = [QualType::INT, QualType::ERROR, QualType::new(TypeId::CHAR, Quals::CONST.bits())];
    for b in base {
        let p = c.pointer_to(b);
        check(&c, p);
        let r = c.lvalue_ref_to(b);
        check(&c, r);
    }
}

/// WP-4824: `canonical_keeping_arg_exprs` strips use-site sugar (typedefs,
/// alias specializations, parameter decls) with identical canonical type
/// identity while preserving `ArgView::Expr` + profile (and restoring an
/// `ArgView::Profile` whose profile records an expression).
#[test]
fn canonical_keeping_arg_exprs_preserves_expr_and_identity() {
    use super::args::{ArgView, TemplateArg};
    use super::kinds::TagKeyword;
    use super::nns::Nns;
    use crate::ids::{DeclId, ExprId};
    use kiln_source::symbol::Symbol;

    let mut c = TypeContext::new(TargetTypes::default());
    let expr = ExprId::new(7);
    let profile = c.profile(&[1, 2, 3], expr, TypeFlags::DEPENDENT_INSTANTIATION);
    let td = QualType::unqual(c.typedef_type(DeclId::new(10), QualType::VOID));
    let en = c.template_name_of(DeclId::new(20));
    let args = c.arg_list(&[TemplateArg::expr(expr, Some(profile)), TemplateArg::ty(td)]);
    let en_spec = c.template_specialization(en, args, None, false);
    let nns = c.nns(Nns::Type { prefix: None, ty: en_spec, template_kw: false });
    let dep = c.dependent_name(TagKeyword::Typename, nns, Symbol::from_index(5));
    let ifs = c.template_name_of(DeclId::new(21));
    let ttp = QualType::unqual(c.template_type_parm(DeclId::new(22), 0, 0, false));
    let ifs_args = c.arg_list(&[TemplateArg::ty(ttp)]);
    let alias_ty = c.template_specialization(ifs, ifs_args, Some(dep), true);
    let ptr_alias = c.pointer_to(alias_ty);

    let kept = c.canonical_keeping_arg_exprs(ptr_alias);
    assert_eq!(c.canonical(kept), c.canonical(ptr_alias));

    let TypeView::Pointer(inner) = c.view(kept.ty()) else {
        panic!("expected pointer, got {:?}", c.view(kept.ty()));
    };
    let TypeView::DependentName { nns: kept_nns, .. } = c.view(inner.ty()) else {
        panic!("expected DependentName, got {:?}", c.view(inner.ty()));
    };
    let Nns::Type { ty: kept_en, .. } = c.nns_view(kept_nns) else {
        panic!("expected Nns::Type, got {:?}", c.nns_view(kept_nns));
    };
    let TypeView::TemplateSpecialization { args: kept_args, .. } = c.view(kept_en.ty()) else {
        panic!("expected TemplateSpecialization, got {:?}", c.view(kept_en.ty()));
    };
    let list = c.args(kept_args);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].view(), ArgView::Expr { expr, profile: Some(profile) });
    assert_eq!(c.canonical_arg(list[0]), TemplateArg::profile(profile));
    assert_eq!(list[1].view(), ArgView::Type(QualType::VOID));

    // Also restores `ArgView::Profile(profile)` back to `ArgView::Expr`.
    let restored = c.canonical_keeping_arg_exprs(c.canonical(ptr_alias));
    assert_eq!(restored, kept);
}

#[test]
fn alias_converted_info_tracks_written_defaults_and_snap() {
    use super::args::TemplateArg;
    use super::context::AliasConvertedArgs;
    use super::names::TemplateName;
    use super::nns::Nns;
    use crate::ids::{DeclId, ExprId};

    let mut c = TypeContext::new(TargetTypes::default());
    let tmpl = c.template_name_of(DeclId::new(10));
    let ttp = QualType::unqual(c.template_type_parm(DeclId::new(11), 0, 0, false));
    let expr = ExprId::new(1);
    let profile = c.profile(&[1, 2], expr, TypeFlags::DEPENDENT_INSTANTIATION);

    // 1. Substituted alias with 1 written + 1 defaulted arg.
    let written = c.arg_list(&[TemplateArg::expr(expr, Some(profile))]);
    let converted_raw =
        c.arg_list(&[TemplateArg::profile(profile), TemplateArg::ty(QualType::INT)]);
    let converted = c.canonical_args(converted_raw);
    let spec = c.template_specialization(tmpl, written, Some(ttp), true);
    // WP-5440: the written expression and the default as substituted.
    let spelled =
        c.arg_list(&[TemplateArg::expr(expr, Some(profile)), TemplateArg::ty(QualType::INT)]);
    c.note_alias_converted(spec.ty(), written, converted, spelled, 1);

    let info = c.alias_converted_info(spec.ty()).expect("substituted alias");
    assert_eq!(info, AliasConvertedArgs { args: converted, written: 1, spelled });
    assert_eq!(c.alias_converted(spec.ty(), written), converted);
    let elems = c.args(info.args);
    assert_eq!(elems.len(), 2);
    assert!(!info.is_defaulted(0, elems[0]));
    assert!(info.is_defaulted(1, elems[1]));

    // 2. Trailing empty pack is never considered defaulted, even past `written`.
    let empty_pack = TemplateArg::pack(c.arg_list(&[]));
    assert!(!info.is_defaulted(1, empty_pack));
    let none = AliasConvertedArgs { args: converted, written: 0, spelled: ArgListId::EMPTY };
    assert!(!none.is_defaulted(0, empty_pack));

    // 3. All-written canonical alias omits map entry but reconstructs full info.
    let all_written =
        c.arg_list(&[TemplateArg::ty(QualType::INT), TemplateArg::ty(QualType::LONG)]);
    let spec_all = c.template_specialization(tmpl, all_written, Some(QualType::INT), true);
    c.note_alias_converted(spec_all.ty(), all_written, all_written, all_written, 2);
    assert_eq!(c.alias_converted_entry(spec_all.ty()), None);
    let info_all = c.alias_converted_info(spec_all.ty()).expect("all-written alias");
    assert_eq!(
        info_all,
        AliasConvertedArgs { args: all_written, written: 2, spelled: all_written }
    );

    // 3b. WP-5440: all written and canonical, but spelled otherwise (a
    // written argument the conversion replaced): the entry is stored.
    let as_written = c.arg_list(&[TemplateArg::ty(QualType::INT), TemplateArg::expr(expr, None)]);
    let spec_sp = c.template_specialization(tmpl, all_written, Some(QualType::LONG), true);
    c.note_alias_converted(spec_sp.ty(), all_written, all_written, as_written, 2);
    let info_sp = AliasConvertedArgs { args: all_written, written: 2, spelled: as_written };
    assert_eq!(c.alias_converted_entry(spec_sp.ty()), Some(info_sp));
    assert!(!info_all.is_defaulted(0, c.args(info_all.args)[0]));
    assert!(!info_all.is_defaulted(1, c.args(info_all.args)[1]));

    // 4. `copy_alias_converted` preserves entry across qualified wrapper.
    let nns = c.nns(Nns::Global);
    let qn = c.template_name(TemplateName::Qualified { nns, template_kw: true, underlying: tmpl });
    let qspec = c.template_specialization(qn, written, Some(ttp), true);
    c.copy_alias_converted(spec.ty(), qspec.ty());
    assert_eq!(c.alias_converted_info(qspec.ty()), Some(info));

    // 5. Non-alias and unsubstitutable (`underlying: None`) return `None`.
    let cls = c.template_specialization(tmpl, written, None, false);
    assert_eq!(c.alias_converted_info(cls.ty()), None);
    let unsub = c.template_specialization(tmpl, written, None, true);
    assert_eq!(c.alias_converted_info(unsub.ty()), None);
    assert_eq!(c.alias_converted_info(QualType::INT.ty()), None);

    // 6. Snapshot round-trip preserves `alias_converted` entries.
    let bytes = kiln_snap::to_bytes(&c);
    let restored: TypeContext = kiln_snap::from_bytes(&bytes).expect("valid snapshot");
    assert_eq!(restored.alias_converted_info(spec.ty()), Some(info));
    assert_eq!(restored.alias_converted_info(qspec.ty()), Some(info));
    assert_eq!(restored.alias_converted_info(spec_all.ty()), Some(info_all));
    assert_eq!(restored.alias_converted_info(spec_sp.ty()), Some(info_sp));
    assert_eq!(restored.alias_converted_info(unsub.ty()), None);

    // 7. WP-5440: a snapshot whose spelled list does not have the converted
    // list's positions is refused; an empty one (no spelling known) is not.
    let mut empty: TypeContext = kiln_snap::from_bytes(&bytes).expect("valid snapshot");
    empty.note_alias_converted(spec.ty(), written, converted, ArgListId::EMPTY, 1);
    let empty_bytes = kiln_snap::to_bytes(&empty);
    let back: TypeContext = kiln_snap::from_bytes(&empty_bytes).expect("empty spelling is valid");
    assert_eq!(back.alias_converted_info(spec.ty()).map(|i| i.spelled), Some(ArgListId::EMPTY));
    let mut short = restored;
    let one = short.arg_list(&[TemplateArg::ty(QualType::INT)]);
    short.note_alias_converted(spec.ty(), written, converted, one, 1);
    let short_bytes = kiln_snap::to_bytes(&short);
    assert!(kiln_snap::from_bytes::<TypeContext>(&short_bytes).is_err(), "misaligned spelling");
    let far = ArgListId::new(1_000_000);
    short.note_alias_converted(spec.ty(), written, converted, far, 1);
    let far_bytes = kiln_snap::to_bytes(&short);
    assert!(kiln_snap::from_bytes::<TypeContext>(&far_bytes).is_err(), "spelling out of range");
}
