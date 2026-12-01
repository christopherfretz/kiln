//! Union paths of constant pointers (spec/ast.md §9.1 "Union paths",
//! WP-2200).
//!
//! A constant pointer is `(base, offset)`: the designator path from the
//! base's object to the subobject it designates is recovered from the
//! types and the offset, which cannot tell two members of one union apart
//! when both hold an object of the pointee type there (`union { int a;
//! int b; } u`: `&u.a` and `&u.b`). So a pointer stores the union members
//! its path enters that are not their union's **default member**, the
//! one a reader takes when the path names none
//! ([`union_default_member`]). Every rule here is a view of the one
//! designator walk ([`super::designate`], spec/ast.md §9.1
//! "Designators", WP-3869), so printing, mangling, substitution and the
//! Oven's freeze and thaw agree.

use super::designate::{self, Holds};
use super::print::{Member, PrintEnv};
use crate::ids::{DeclId, QualType};

/// The default member of a union (`members`, its [`super::Shape::Record`]
/// members) for a designator through byte `off` of the union toward a
/// subobject of type `pointee`: the first non-bit-field member in
/// declaration order whose bytes hold `off` and that has a subobject of
/// type `pointee` there; without one (or without a pointee), the first
/// member whose bytes hold `off`.
pub fn union_default_member<'m, E: PrintEnv + ?Sized>(
    env: &E,
    members: &'m [Member],
    off: u64,
    pointee: Option<QualType>,
) -> Option<&'m Member> {
    let mut holds = pointee.map(|p| Holds::new(env, p));
    designate::default_member(members, off, holds.as_mut())
}

/// The member of a union (`members`) a designator through byte `off`
/// enters: the member union path `sel` names, if it names one of this
/// union's that holds `off`, else [`union_default_member`].
pub fn union_path_member<'m, E: PrintEnv + ?Sized>(
    env: &E,
    members: &'m [Member],
    off: u64,
    pointee: Option<QualType>,
    sel: &[DeclId],
) -> Option<&'m Member> {
    if !sel.is_empty()
        && let Some(m) = members
            .iter()
            .find(|m| m.field.is_some_and(|f| sel.contains(&f)) && designate::covers(m, off))
    {
        return Some(m);
    }
    union_default_member(env, members, off, pointee)
}

/// The canonical union path ([`super::Scalar::Pointer`] `unions`) of a
/// pointer to the subobject of type `pointee` at byte `offset` of an
/// object of type `root` (`past`: the pointer's past-the-end bit; a
/// past-the-end pointer's path is that of the object it is past),
/// whose designator names the union members `sel` (in any order; at most
/// one per union): the union members [`designate::walk`] enters that are
/// not their union's default member. Outermost first.
pub fn canonical_union_path<E: PrintEnv + ?Sized>(
    env: &E,
    root: QualType,
    offset: u64,
    pointee: QualType,
    past: bool,
    sel: &[DeclId],
) -> Vec<DeclId> {
    if sel.is_empty() {
        return Vec::new();
    }
    let w = designate::walk(env, root, offset, Some(pointee), past, sel, false);
    w.union_members().filter(|&(_, default)| !default).map(|(f, _)| f).collect()
}

/// Every union member the designator of the pointer
/// [`canonical_union_path`] describes enters, outermost first: the members
/// `sel` (a union path) names and, at the other unions on the way, the
/// default members. The Oven tags a thawed pointer with them, so that a
/// pointer derived from it (`&p->x` of `p = &u.t`) still designates the
/// member `p` does.
pub fn union_members_entered<E: PrintEnv + ?Sized>(
    env: &E,
    root: QualType,
    offset: u64,
    pointee: QualType,
    past: bool,
    sel: &[DeclId],
) -> Vec<DeclId> {
    let w = designate::walk(env, root, offset, Some(pointee), past, sel, false);
    w.union_members().map(|(f, _)| f).collect()
}

/// The canonical form of a pointer into a union: its union path
/// ([`canonical_union_path`]) and its past-the-end bit, for a pointer
/// whose bit is `past` and whose designator names the union members
/// `sel`. A pointer formed by arithmetic within one member of a union
/// can come with the bit of another member's array at the same bytes
/// (the Oven's extent lookup takes the first array member that holds
/// the object): past the end of an element another element follows,
/// the pointer designates that element (C3); and a pointer the walk at
/// its offset cannot lead through `sel` but the walk past the end of
/// the object before it can is one past the end of that object.
pub fn canonical_union_pointer<E: PrintEnv + ?Sized>(
    env: &E,
    root: QualType,
    offset: u64,
    pointee: QualType,
    past: bool,
    sel: &[DeclId],
) -> (Vec<DeclId>, bool) {
    if sel.is_empty() {
        return (Vec::new(), past);
    }
    let at_end = env.size_of(root) == Some(offset);
    let mut w = designate::walk(env, root, offset, Some(pointee), past, sel, false);
    let mut past = past;
    if past && !at_end && w.complete() && w.next_element() {
        past = false;
        w = designate::walk(env, root, offset, Some(pointee), false, sel, false);
    } else if !past && !at_end && offset != 0 && !w.enters(sel) {
        let w1 = designate::walk(env, root, offset, Some(pointee), true, sel, false);
        if w1.complete() && w1.enters(sel) && !w1.next_element() {
            past = true;
            w = w1;
        }
    }
    (w.union_members().filter(|&(_, default)| !default).map(|(f, _)| f).collect(), past)
}
