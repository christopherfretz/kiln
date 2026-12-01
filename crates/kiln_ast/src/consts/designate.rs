//! Designators of constant pointers (spec/ast.md §9.1 "Designators",
//! WP-3869).
//!
//! A constant pointer is stored as `(base, offset)` plus the two
//! identity-bearing extras an offset cannot recover, each kept only when
//! needed: `past` (one past the end of an interior subobject) and the
//! union path (the union members entered off their default). Its full
//! designator, the steps from the base object to the object it
//! designates, is derived on demand by [`walk`], the one walk every
//! reader uses: printing, mangling, the union-path rules of
//! [`super::upath`], and clients through [`ConstStore::designator`].
//!
//! The walk is linear in the depth of the designated subobject: each
//! level enters exactly one member, chosen by whether it holds a
//! subobject of the target type (memoized per type and position for the
//! walk), never by trying members and backtracking.

use std::collections::HashMap;

use super::ConstStore;
use super::print::{Member, PrintEnv, Shape};
use super::value::{PtrBase, Scalar};
use crate::ids::{ConstValueId, DeclId, QualType};

/// How deep a walk descends at most (a bound on a malformed type; a real
/// object nests far less).
const MAX_DEPTH: u32 = 4096;

/// The `const` qualifier bit of [`QualType::quals_bits`].
const CONST: u8 = 1;

/// One step of a [`Designator`], from an object to one of its
/// subobjects.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Step {
    /// A base class subobject: one direct base (C1), or a virtual base of
    /// the enclosing most-derived object (`is_virtual`, C2).
    Base {
        /// The base class (its first declaration).
        class: DeclId,
        /// A virtual base.
        is_virtual: bool,
    },
    /// A non-static data member.
    Field {
        /// The `FieldDecl`.
        field: DeclId,
        /// For a member of a union, its position among the union's
        /// fields (the default member included, C4); `None` outside
        /// unions.
        union_index: Option<u32>,
    },
    /// An array element (or the real/imaginary part of a `_Complex`):
    /// always below the array's length (C3).
    Index(u64),
    /// The rest of the designator is not recoverable (C7): an incomplete
    /// type, a pointee without a size, a position no subobject holds.
    Opaque,
}

/// The designator of a pointer or reference constant (spec/ast.md §9.1
/// "Designators").
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Designator {
    /// The object the pointer points into.
    pub root: PtrBase,
    /// Its type.
    pub root_ty: QualType,
    /// The steps from the root to the designated object, outermost
    /// first.
    pub steps: Vec<Step>,
    /// One past the end of the object `steps` designates (C3).
    pub past: bool,
    /// The designated object's type, with the cv-qualifiers accumulated
    /// along the steps (a `mutable` member drops `const`), as the local
    /// qualifier bits of each type.
    pub object_ty: QualType,
    /// The pointer's pointee type is `object_ty` (unqualified): false for
    /// a `void *` (C5) and any other converted pointer, which the printer
    /// shows and the mangler encodes as a cast.
    pub natural: bool,
    /// The value's byte offset in the root: derived, not identity.
    pub offset: u64,
}

/// The result of [`walk`]: the designator's steps and what the readers
/// need beside them.
#[derive(Clone, Debug, Default)]
pub struct Walk {
    /// The steps, outermost first; the last is [`Step::Opaque`] when the
    /// walk stopped short.
    pub steps: Vec<Step>,
    /// Per step: a union member entered as its union's default member
    /// (the one a reader takes when the union path names none).
    pub default_member: Vec<bool>,
    /// Per step, when names were asked for: a field's name, a base's
    /// class name (clang `printName`), empty for an element.
    pub names: Vec<String>,
    /// One past the end of the designated object.
    pub past: bool,
    /// The designated object's type, cv accumulated (see
    /// [`Designator::object_ty`]); the root's type when the walk stopped
    /// at once.
    pub object_ty: Option<QualType>,
    /// The position the walk ran at: the offset, or the start of the
    /// object a past-the-end pointer is past.
    pub pos: u64,
    /// The length of the array the last [`Step::Index`] indexes.
    pub(crate) last_len: Option<u64>,
}

impl Walk {
    /// Whether the walk reached the designated object (no
    /// [`Step::Opaque`]).
    pub fn complete(&self) -> bool {
        self.steps.last() != Some(&Step::Opaque)
    }

    /// Whether the walk ends at an array element another element follows
    /// (a past-the-end pointer to it designates that element instead,
    /// C3).
    pub(crate) fn next_element(&self) -> bool {
        matches!(self.steps.last(), Some(&Step::Index(i)) if self.last_len.is_some_and(|n| i + 1 < n))
    }

    /// Appends `step` (`default`: a union's default member; `name` when
    /// names are kept).
    fn push(&mut self, step: Step, default: bool, names: bool, name: &str) {
        self.steps.push(step);
        self.default_member.push(default);
        if names {
            self.names.push(name.to_owned());
        }
    }

    /// Whether the walk enters every union member of `sel`.
    pub(crate) fn enters(&self, sel: &[DeclId]) -> bool {
        sel.iter().all(|&f| self.union_members().any(|(g, _)| g == f))
    }

    /// The union members the designator enters, outermost first, each
    /// with whether it is its union's default member.
    pub fn union_members(&self) -> impl Iterator<Item = (DeclId, bool)> + '_ {
        self.steps.iter().zip(&self.default_member).filter_map(|(s, &d)| match *s {
            Step::Field { field, union_index: Some(_) } => Some((field, d)),
            _ => None,
        })
    }
}

/// Whether member `m` of a record covers byte `off` of the record (a
/// non-bit-field at a byte offset; an empty member covers its offset).
pub(crate) fn covers(m: &Member, off: u64) -> bool {
    let at = m.offset_bits / 8;
    m.bit_width.is_none()
        && m.offset_bits.is_multiple_of(8)
        && at <= off
        && (off < at + m.size || (off == at && m.size == 0))
}

/// Whether member `m` may be entered from an object that is (`whole`) or
/// is not the most derived object: a virtual base only from the most
/// derived one (C2).
fn eligible(m: &Member, whole: bool) -> bool {
    whole || !m.is_virtual
}

/// The walk's memo of [`Holds::holds`]: `(type, position, most
/// derived)` to the answer, for one target type.
pub(crate) struct Holds<'e, E: PrintEnv + ?Sized> {
    env: &'e E,
    target: QualType,
    memo: HashMap<(QualType, u64, bool), bool>,
}

impl<'e, E: PrintEnv + ?Sized> Holds<'e, E> {
    pub(crate) fn new(env: &'e E, target: QualType) -> Self {
        Holds { env, target, memo: HashMap::new() }
    }

    /// Whether an object of type `ty` (`whole`: a most derived object)
    /// has a subobject of the target type, itself included, at byte
    /// `off`. Memoized: two members of one type at one position (`union
    /// { N a; N b; }`) are asked once.
    pub(crate) fn holds(&mut self, ty: QualType, off: u64, whole: bool, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        if off == 0 && self.env.same_unqualified(ty, self.target) {
            return true;
        }
        let key = (ty.without_quals(), off, whole);
        if let Some(&h) = self.memo.get(&key) {
            return h;
        }
        let h = match self.env.shape(ty) {
            Shape::Array { elem, stride, len } if stride != 0 => {
                let i = off / stride;
                i < len && self.holds(elem, off - i * stride, true, depth + 1)
            }
            Shape::Record { members, .. } => members.iter().any(|m| {
                eligible(m, whole)
                    && covers(m, off)
                    && self.holds(m.ty, off - m.offset_bits / 8, m.field.is_some(), depth + 1)
            }),
            _ => false,
        };
        self.memo.insert(key, h);
        h
    }
}

/// The default member of a union (`members`, its [`Shape::Record`]
/// members) for a designator through byte `off` of the union toward a
/// subobject of the target type: the first non-bit-field member in
/// declaration order whose bytes hold `off` and that has a subobject of
/// the target type there; without one (or without a target), the first
/// member whose bytes hold `off`.
pub(crate) fn default_member<'m, E: PrintEnv + ?Sized>(
    members: &'m [Member],
    off: u64,
    holds: Option<&mut Holds<'_, E>>,
) -> Option<&'m Member> {
    let mut hits = members.iter().filter(|m| m.field.is_some() && covers(m, off));
    let first = hits.clone().next();
    match holds {
        Some(h) => hits.find(|m| h.holds(m.ty, off - m.offset_bits / 8, true, 0)).or(first),
        None => first,
    }
}

/// The member of a union a designator through byte `off` enters: the
/// member union path `sel` names, if it names one of this union's that
/// holds `off` (and a subobject of the target type there), else the
/// [`default_member`]; with whether it is the default.
fn union_member<'m, E: PrintEnv + ?Sized>(
    members: &'m [Member],
    off: u64,
    sel: &[DeclId],
    mut holds: Option<&mut Holds<'_, E>>,
) -> Option<(&'m Member, bool)> {
    let def = default_member(members, off, holds.as_deref_mut())?;
    if !sel.is_empty()
        && let Some(m) = members.iter().find(|m| {
            m.field.is_some_and(|f| sel.contains(&f))
                && covers(m, off)
                && holds
                    .as_deref_mut()
                    .is_none_or(|h| h.holds(m.ty, off - m.offset_bits / 8, true, 0))
        })
        && m.field != def.field
    {
        return Some((m, false));
    }
    Some((def, true))
}

/// The member of a non-union class (`members`; `whole`: a most derived
/// object) a designator through byte `off` enters: the first eligible
/// one covering `off` that holds a subobject of the target type there
/// (C6), or without a target the first covering one.
fn class_member<'m, E: PrintEnv + ?Sized>(
    members: &'m [Member],
    off: u64,
    whole: bool,
    holds: Option<&mut Holds<'_, E>>,
) -> Option<&'m Member> {
    let mut it = members.iter().filter(|m| eligible(m, whole) && covers(m, off));
    match holds {
        Some(h) => it.find(|m| h.holds(m.ty, off - m.offset_bits / 8, m.field.is_some(), 0)),
        None => it.next(),
    }
}

/// The step entering member `m` of a class (`members`, a union when
/// `union`): a field with its union index, or a base; `None` for a
/// member that is neither.
fn member_step(members: &[Member], m: &Member, union: bool) -> Option<Step> {
    match (m.field, m.base_class) {
        (Some(field), _) => Some(Step::Field {
            field,
            union_index: union.then(|| {
                members
                    .iter()
                    .filter(|x| x.field.is_some())
                    .position(|x| x.field == Some(field))
                    .map_or(0, |i| i as u32)
            }),
        }),
        (None, Some(class)) => Some(Step::Base { class, is_virtual: m.is_virtual }),
        (None, None) => None,
    }
}

/// The designator walk (spec/ast.md §9.1 "Designators"): from an object
/// of type `root` to the object of type `pointee` a pointer at byte
/// `offset` designates, entering each union by the member union path
/// `sel` names (when it holds that object) or else its default member.
///
/// `past` is the value's stored bit; a pointer at the end of the root
/// (`offset` = `sizeof(root)`, not 0) is one past the end too, and both
/// designate the object of type `pointee` that ends at `offset` (C3).
/// Without a pointee (a `void *` that designates no type) or with one of
/// no size, the walk stops at offset 0 or descends to the scalar at the
/// offset. `names` asks for [`Walk::names`].
pub fn walk<E: PrintEnv + ?Sized>(
    env: &E,
    root: QualType,
    offset: u64,
    pointee: Option<QualType>,
    past: bool,
    sel: &[DeclId],
    names: bool,
) -> Walk {
    let target_size = pointee.and_then(|p| env.size_of(p)).filter(|&s| s > 0);
    // A pointee the environment knows nothing of (`void`, an incomplete
    // type) constrains nothing.
    let target =
        pointee.filter(|&p| target_size.is_some() || !matches!(env.shape(p), Shape::Unknown));
    let at_end = offset != 0 && env.size_of(root) == Some(offset);
    let mut w = Walk::default();
    let mut pos = offset;
    if past || at_end {
        match target_size {
            Some(s) if s <= offset => {
                pos = offset - s;
                w.past = true;
            }
            // One past the end of the whole object, of unknown type.
            _ if at_end => {
                w.past = true;
                w.object_ty = Some(root);
                return w;
            }
            _ => {
                w.push(Step::Opaque, false, names, "");
                return w;
            }
        }
    }
    w.pos = pos;
    let mut holds = target.map(|t| Holds::new(env, t));
    let (mut cur, mut whole, mut quals) = (root, true, root.quals_bits());
    let mut ok = false;
    for _ in 0..MAX_DEPTH {
        if pos == 0 && target.is_none_or(|t| env.same_unqualified(t, cur)) {
            ok = true;
            break;
        }
        match env.shape(cur) {
            Shape::Array { elem, stride, len } if stride != 0 => {
                let i = pos / stride;
                if i >= len {
                    break;
                }
                w.push(Step::Index(i), false, names, "");
                w.last_len = Some(len);
                pos -= i * stride;
                cur = elem;
                whole = true;
                quals |= elem.quals_bits();
            }
            Shape::Record { members, union } => {
                let pick = if union {
                    union_member(&members, pos, sel, holds.as_mut())
                } else {
                    class_member(&members, pos, whole, holds.as_mut()).map(|m| (m, false))
                };
                let Some((m, default)) = pick else { break };
                let Some(step) = member_step(&members, m, union) else { break };
                w.push(step, union && default, names, &m.name);
                pos -= m.offset_bits / 8;
                cur = m.ty;
                whole = m.field.is_some();
                if m.mutable {
                    quals &= !CONST;
                }
                quals |= m.ty.quals_bits();
            }
            // A scalar at the position (a converted pointer to it).
            _ => {
                ok = pos == 0;
                break;
            }
        }
    }
    if !ok {
        w.push(Step::Opaque, false, names, "");
        return w;
    }
    w.object_ty = Some(QualType::new(cur.ty(), quals));
    w
}

impl ConstStore {
    /// The designator of pointer or reference value `id` (spec/ast.md
    /// §9.1 "Designators"); `None` for any other value, and for a pointer
    /// whose base has no object type in `env` (a string literal, a
    /// label, an integer cast to a pointer, a `type_info` object). A
    /// function pointer designates its function with no steps.
    pub fn designator<E: PrintEnv + ?Sized>(
        &self,
        id: ConstValueId,
        env: &E,
    ) -> Option<Designator> {
        let Scalar::Pointer { ty, base, offset, designated, past, unions } = self.scalar(id)?
        else {
            return None;
        };
        let root_ty = match base {
            PtrBase::Decl(d) | PtrBase::Temporary(d) | PtrBase::Function(d) => env.decl_type(d)?,
            PtrBase::Const(c) => self.ty(c),
            _ => return None,
        };
        let pointee = match env.shape(ty) {
            Shape::Pointer { pointee, .. } => pointee,
            _ => None,
        };
        let w = if matches!(base, PtrBase::Function(_)) {
            Walk { object_ty: Some(root_ty), ..Walk::default() }
        } else {
            walk(env, root_ty, offset, designated.or(pointee), past, self.union_path(unions), false)
        };
        let object_ty = w.object_ty.unwrap_or(root_ty);
        let natural = designated.is_none()
            && w.complete()
            && pointee.is_some_and(|p| env.same_unqualified(p, object_ty));
        Some(Designator {
            root: base,
            root_ty,
            steps: w.steps,
            past: w.past,
            object_ty,
            natural,
            offset,
        })
    }
}

impl crate::Ast {
    /// Whether member pointer value `id` has its member's own type
    /// (spec/ast.md §9.1 "Designators"): no base/derived conversion on
    /// its path and a pointee type that is the member's declared type
    /// exactly; false for a converted one (`int const S::*` from `&S::x`
    /// of `int x`, `&B::f` as a `D` member), which a printer shows and a
    /// mangler encodes as a cast. Derived from the value, so not stored:
    /// two values equal as template arguments agree on it. `None` for
    /// any other value.
    pub fn member_pointer_natural(&self, id: ConstValueId) -> Option<bool> {
        let Scalar::MemberPtr { ty, member, path, .. } = self.consts.scalar(id)? else {
            return None;
        };
        let crate::types::TypeView::MemberPointer { pointee, .. } = self.types.canonical_view(ty)
        else {
            return Some(false);
        };
        let own = self.decls.get(member).ty();
        Some(path.is_empty() && own.is_some_and(|t| self.types.same_type(t, pointee)))
    }
}
