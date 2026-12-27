//! The lexical lists (spec/ast.md §6.1 "Lexical lists", WP-5596).
//!
//! A class first declared by an elaborated-type-specifier inside another
//! declaration (`struct Q *p;`) is a member of its semantic context, or of
//! nothing at block scope: that is what [`Ast::members`],
//! [`crate::decl::DeclArena::lexical_ctx`] and
//! [`crate::stmt::StmtArena::decl_stmt_decls`] say, and what the compiler
//! reads. Where such a class is *written* is an overlay on those lists,
//! [`LexicalLists`]: it holds an entry for each such class and nothing for any
//! other declaration. [`Ast::lexical_members`], [`Ast::lexical_owner`] and
//! [`Ast::stmt_lexical_decls`] are the complete lists with the overlay
//! applied, one for one in place of the three above.
//!
//! [`Ast::verify_lexical_lists`] (`KILN_VERIFY_LEXICAL_LISTS`) checks them
//! over the arenas, not by a walk from the translation unit, so a list no walk
//! reaches counts too:
//!
//! - no declaration is in two of them (or the side lists), or twice in one;
//! - a declaration in none is of one of the kinds [`Unlisted`] names, and
//!   never a class or enumeration the unit writes (a template's pattern
//!   counts through its template);
//! - every member of a scope's list has that scope as its lexical owner;
//! - the lists differ from the compiler's by the placed classes and by
//!   nothing else ([`Ast::is_lexically_placed_tag`]);
//! - where a class is listed agrees with the order of the points of
//!   declaration: everything before it in the list was declared before it,
//!   everything after it later. Declaration ids are given out in that order.
//!   An explicit specialization or instantiation is not compared: it is
//!   listed where it is written and has the id of its first mention
//!   (`X<int> *p; struct M {}; template<> struct X<int> {};`). The entries
//!   around it are compared with each other all the same.
//!
//! None of it holds for what a module's declaration image restored
//! ([`NotRecorded`]), which the check skips.

use std::collections::BTreeMap;
use std::collections::hash_map::Entry;

use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::ast::Ast;
use crate::decl::{DeclFlags, DeclKind, FriendKind, MemberIter};
use crate::ids::{DeclId, StmtId};
use crate::lexical_text::TextSkip;
use crate::mem::{MemReport, VecDims};
use crate::stmt::StmtKind;
use crate::templates::SpecKind;

/// The answer about a declaration or statement a module's declaration image
/// restored: the image does not carry its lexical lists (spec/ast.md §6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotRecorded;

/// A class listed by the class body or namespace around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
struct PlacedMember {
    /// The scope that lists it.
    owner: DeclId,
    /// The class or enumeration.
    tag: DeclId,
    /// The last entry of `owner`'s member list when it was declared.
    after: Option<DeclId>,
}

/// The declarations and statements one module image restored: the first id of
/// each and the first after them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
struct Restored {
    decls: (u32, u32),
    stmts: (u32, u32),
}

/// The overlay of the lexical lists over the member lists and `DeclStmt`s
/// (module comment).
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub struct LexicalLists {
    /// The lexical owner of every placed class.
    owners: FxHashMap<DeclId, DeclId>,
    /// The placed classes a class body or namespace lists, sorted by
    /// `(owner, tag)`.
    members: Vec<PlacedMember>,
    /// The placed classes a statement lists, sorted.
    stmt_tags: Vec<(StmtId, DeclId)>,
    /// What module images restored, in id order.
    restored: Vec<Restored>,
    /// The restored classes whose body this unit's text has, sorted: an
    /// explicit specialization is the declaration its first mention made.
    reopened: Vec<DeclId>,
    /// The result of the check against the text, if it was made
    /// ([`crate::lexical_text`]).
    #[snap(skip)]
    text: Option<TextCheck>,
}

/// What [`Ast::check_lexical_text`] compared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextCheck {
    /// The classes and enumerations compared with the text.
    pub compared: u32,
    /// Those that are not, by reason.
    pub skips: BTreeMap<TextSkip, u32>,
}

impl LexicalLists {
    /// The classes `scope` lists that are not in its member list.
    fn members_of(&self, scope: DeclId) -> &[PlacedMember] {
        let lo = self.members.partition_point(|m| m.owner < scope);
        let n = self.members[lo..].partition_point(|m| m.owner == scope);
        &self.members[lo..lo + n]
    }

    /// The classes statement `s` lists that are in no `DeclStmt`.
    fn tags_of(&self, s: StmtId) -> &[(StmtId, DeclId)] {
        let lo = self.stmt_tags.partition_point(|t| t.0 < s);
        let n = self.stmt_tags[lo..].partition_point(|t| t.0 == s);
        &self.stmt_tags[lo..lo + n]
    }

    /// Whether the lists of declaration `d` are recorded.
    fn has_decl(&self, d: DeclId) -> bool {
        !self.is_restored(d) || self.reopened.binary_search(&d).is_ok()
    }

    /// Whether a module image restored declaration `d`.
    fn is_restored(&self, d: DeclId) -> bool {
        let i = self.restored.partition_point(|r| r.decls.0 <= d.index());
        i != 0 && d.index() < self.restored[i - 1].decls.1
    }

    /// Whether the lists of statement `s` are recorded.
    fn has_stmt(&self, s: StmtId) -> bool {
        let i = self.restored.partition_point(|r| r.stmts.0 <= s.index());
        i == 0 || self.restored[i - 1].stmts.1 <= s.index()
    }

    /// The checks of a decoded table that no id range check makes.
    pub(crate) fn check_restored(&self) -> Result<(), &'static str> {
        let sorted = self.members.is_sorted_by(|a, b| (a.owner, a.tag) < (b.owner, b.tag))
            && self.stmt_tags.is_sorted_by(|a, b| a < b)
            && self.restored.is_sorted_by(|a, b| a.decls.1 <= b.decls.0 && a.stmts.1 <= b.stmts.0)
            && self.reopened.is_sorted_by(|a, b| a < b)
            && self.reopened.iter().all(|&d| self.is_restored(d));
        let owned = self.members.iter().all(|m| self.owners.get(&m.tag) == Some(&m.owner))
            && self.stmt_tags.iter().all(|t| self.owners.contains_key(&t.1))
            && self.owners.len() == self.members.len() + self.stmt_tags.len();
        if sorted && owned { Ok(()) } else { Err("lexical lists out of order") }
    }

    /// The memory of the tables.
    pub(crate) fn mem(&self) -> MemReport {
        let mut r = MemReport::new();
        r.push(crate::mem::MemRow::of_map("owners", &self.owners));
        r.push(VecDims::of("members", &self.members).row());
        r.push(VecDims::of("stmt_tags", &self.stmt_tags).row());
        r.push(VecDims::of("restored", &self.restored).row());
        r.push(VecDims::of("reopened", &self.reopened).row());
        r
    }
}

/// Iterator over the complete lexical members of a scope
/// ([`Ast::lexical_members`]).
#[derive(Clone, Debug)]
pub struct LexicalMembers<'a> {
    lists: &'a LexicalLists,
    members: std::iter::Take<MemberIter<'a>>,
    /// The placed classes of the scope not yet returned.
    placed: &'a [PlacedMember],
    /// The last member list entry passed.
    prev: Option<DeclId>,
}

impl Iterator for LexicalMembers<'_> {
    type Item = DeclId;
    fn next(&mut self) -> Option<DeclId> {
        loop {
            if let Some((m, rest)) = self.placed.split_first()
                && m.after == self.prev
            {
                self.placed = rest;
                return Some(m.tag);
            }
            let d = self.members.next()?;
            self.prev = Some(d);
            // A member list never holds a class its own scope places.
            if self.lists.owners.is_empty() || !self.lists.owners.contains_key(&d) {
                return Some(d);
            }
        }
    }
}

impl Ast {
    /// Everything `scope` lists lexically, in the order of the points of
    /// declaration: [`Ast::members`] with each class an
    /// elaborated-type-specifier first declares inside another declaration in
    /// the class body or statement it is written in, and in no other list
    /// (spec/ast.md §6.1 "Lexical lists"). `namespace n { struct S { struct Q
    /// *p; }; }`: `members(n)` is `S, Q` and `members(S)` is `p`; the lexical
    /// members are `S` and `Q, p`.
    ///
    /// Empty for the body of a `requires`-expression: the statements of a
    /// statement expression in it list what they declare.
    ///
    /// [`NotRecorded`] if a module image restored `scope`. The list of a
    /// recorded scope can hold members an image restored (a translation unit
    /// that imports): they are where [`Ast::members`] has them, and
    /// [`Ast::lexical_owner`] of each is [`NotRecorded`].
    pub fn lexical_members(&self, scope: DeclId) -> Result<LexicalMembers<'_>, NotRecorded> {
        if !self.lexical_lists.has_decl(scope) {
            return Err(NotRecorded);
        }
        let all = if self.has_lexical_member_list(scope) { usize::MAX } else { 0 };
        Ok(LexicalMembers {
            lists: &self.lexical_lists,
            members: self.decls.members(scope).take(all),
            placed: self.lexical_lists.members_of(scope),
            prev: None,
        })
    }

    /// The scope whose text `d` is written in, for every declaration: the one
    /// whose [`Ast::lexical_members`] hold it, if it has such a list.
    /// [`DeclArena::lexical_ctx`] for all but a placed class. For one in a
    /// class body it is that class and its `ctx` the namespace, as for a
    /// member defined out of line; at block scope both are the function.
    /// `None` for the translation unit.
    pub fn lexical_owner(&self, d: DeclId) -> Result<Option<DeclId>, NotRecorded> {
        if !self.lexical_lists.has_decl(d) {
            return Err(NotRecorded);
        }
        let placed = self.lexical_lists.owners.get(&d).copied();
        Ok(placed.or_else(|| self.decls.lexical_ctx(d)))
    }

    /// The declarations of `DeclStmt` `s` in the order of their points of
    /// declaration: [`crate::stmt::StmtArena::decl_stmt_decls`] and the classes
    /// first declared inside them.
    pub fn stmt_lexical_decls(
        &self,
        s: StmtId,
    ) -> Result<impl Iterator<Item = DeclId> + '_, NotRecorded> {
        let list = self.stmts.decl_stmt_decls(s);
        if !self.lexical_lists.has_stmt(s) {
            return Err(NotRecorded);
        }
        let mut own = self.lists.iter::<DeclId>(list).peekable();
        let mut placed = self.lexical_lists.tags_of(s).iter().map(|t| t.1).peekable();
        // Ids are given out in the order of declaration.
        Ok(std::iter::from_fn(move || match (own.peek(), placed.peek()) {
            (Some(d), Some(t)) if t < d => placed.next(),
            (None, _) => placed.next(),
            _ => own.next(),
        }))
    }

    /// The side list of `s`, a statement that is no `DeclStmt`: the classes
    /// first declared inside it and in no statement or class body within it,
    /// in the order of their points of declaration. Empty for a `DeclStmt`
    /// ([`Ast::stmt_lexical_decls`]).
    pub fn stmt_declared_classes(
        &self,
        s: StmtId,
    ) -> Result<impl Iterator<Item = DeclId> + '_, NotRecorded> {
        if !self.lexical_lists.has_stmt(s) {
            return Err(NotRecorded);
        }
        let side = self.stmts.get(s).kind() != StmtKind::DeclStmt;
        let tags = if side { self.lexical_lists.tags_of(s) } else { &[] };
        Ok(tags.iter().map(|t| t.1))
    }

    /// Every entry of the side lists, by statement. Those of statements a
    /// module image restored are not recorded.
    pub fn all_stmt_declared_classes(&self) -> impl Iterator<Item = (StmtId, DeclId)> + '_ {
        let side = |t: &(StmtId, DeclId)| self.stmts.get(t.0).kind() != StmtKind::DeclStmt;
        self.lexical_lists.stmt_tags.iter().copied().filter(side)
    }

    /// Whether `d` is a class the lexical lists place where the compiler's
    /// lists do not: its lexical owner is not its
    /// [`DeclArena::lexical_ctx`], or a statement lists it that no `DeclStmt`
    /// declares. False for what a module image restored.
    pub fn is_lexically_placed_tag(&self, d: DeclId) -> bool {
        self.lexical_lists.owners.contains_key(&d)
    }

    /// Whether the unit's text declares `d` by a qualified name
    /// (`void n::C::f() { }`, `int n::C::x = 1;`, `struct n::C::I { };`,
    /// `template<> struct n::X<int> { };`) in a declaration that is no friend
    /// and no using-declaration. Recorded for every declaration, one a module
    /// image restored included.
    ///
    /// This is how `d` is *named*, not where it stands: true also for `void
    /// n::f() { }` inside `n` and `void ::g() { }` in the unit, false for a
    /// member of a second block of its namespace. With
    /// [`Ast::is_lexically_placed_tag`] it gives the reasons for which
    /// `lexical_owner(d)` is not `ctx(d)`: placed, written out of line, or
    /// neither (a friend, a block reopened or in a linkage-specification, a tag
    /// in a C structure).
    pub fn is_written_out_of_line(&self, d: DeclId) -> bool {
        let named = !matches!(
            self.decls.get(d).kind(),
            DeclKind::Using
                | DeclKind::UsingEnum
                | DeclKind::UnresolvedUsingValue
                | DeclKind::UnresolvedUsingTypename
                | DeclKind::Friend
        );
        let friend = self.decls.get(d).misc().friend() != FriendKind::None;
        named && self.decl_qualifier(d).is_some() && !friend
    }

    /// Whether the lexical lists of `d` are recorded: not for a declaration a
    /// module image restored.
    pub fn has_lexical_lists(&self, d: DeclId) -> bool {
        self.lexical_lists.has_decl(d)
    }

    /// Lists `tag`, just declared, with `owner`, which owns a member list and
    /// is not the context whose list holds it.
    pub fn place_tag_in_scope(&mut self, owner: DeclId, tag: DeclId) {
        let after = self.decls.member_list(owner).and_then(|m| m.last);
        let l = &mut self.lexical_lists;
        let at = l.members.partition_point(|m| (m.owner, m.tag) < (owner, tag));
        l.members.insert(at, PlacedMember { owner, tag, after });
        l.owners.insert(tag, owner);
    }

    /// Lists `tag`, in no member list, with statement `s`, unless `s` is a
    /// `DeclStmt` that declares it.
    pub fn place_tag_in_stmt(&mut self, s: StmtId, tag: DeclId) {
        if self.stmts.get(s).kind() == StmtKind::DeclStmt
            && self.lists.iter::<DeclId>(self.stmts.decl_stmt_decls(s)).any(|d| d == tag)
        {
            return;
        }
        let Some(owner) = self.decls.lexical_ctx(tag) else { return };
        let l = &mut self.lexical_lists;
        let at = l.stmt_tags.partition_point(|&t| t < (s, tag));
        l.stmt_tags.insert(at, (s, tag));
        l.owners.insert(tag, owner);
    }

    /// Says that the body of class `c` is this unit's text. An image may have
    /// restored the declaration: that of an explicit specialization the module
    /// names (`X<int> *p;`) and this unit defines.
    pub fn note_class_body(&mut self, c: DeclId) {
        let l = &mut self.lexical_lists;
        if l.is_restored(c)
            && let Err(at) = l.reopened.binary_search(&c)
        {
            l.reopened.insert(at, c);
        }
    }

    /// The next declaration and statement ids, for
    /// [`Ast::note_restored_from_image`].
    pub fn image_mark(&self) -> (u32, u32) {
        (self.decls.next_id().index(), self.stmts.len() as u32 + 1)
    }

    /// Says that a module image restored every declaration and statement made
    /// since `from` ([`Ast::image_mark`]).
    pub fn note_restored_from_image(&mut self, from: (u32, u32)) {
        let to = self.image_mark();
        // An image built inside this one is part of it.
        let r = &mut self.lexical_lists.restored;
        while r.last().is_some_and(|l| l.decls.0 >= from.0 && l.stmts.0 >= from.1) {
            r.pop();
        }
        r.push(Restored { decls: (from.0, to.0), stmts: (from.1, to.1) });
    }
}

/// One lexical list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexicalList {
    /// The lexical members of a class, namespace, linkage-specification,
    /// `export` block or the translation unit.
    Members(DeclId),
    /// The declarations of a `DeclStmt`.
    DeclStmt(StmtId),
    /// The side list of any other statement.
    Stmt(StmtId),
}

impl Ast {
    /// The entries of `list`; none if it is not recorded.
    pub fn lexical_list(&self, list: LexicalList) -> Vec<DeclId> {
        match list {
            LexicalList::Members(c) => self.lexical_members(c).map(Iterator::collect),
            LexicalList::DeclStmt(s) => self.stmt_lexical_decls(s).map(Iterator::collect),
            LexicalList::Stmt(s) => self.stmt_declared_classes(s).map(Iterator::collect),
        }
        .unwrap_or_default()
    }

    /// The lists that hold a placed class, and the member lists that lost one
    /// to another list: those of scopes by id, then those of statements.
    pub fn changed_lexical_lists(&self) -> Vec<LexicalList> {
        let l = &self.lexical_lists;
        let mut scopes: Vec<DeclId> = l.members.iter().map(|m| m.owner).collect();
        let lost = l.members.iter().filter_map(|m| self.decls.lexical_ctx(m.tag));
        scopes.extend(lost.filter(|&c| self.has_lexical_member_list(c)));
        scopes.sort_unstable();
        scopes.dedup();
        let mut stmts: Vec<StmtId> = l.stmt_tags.iter().map(|t| t.0).collect();
        stmts.dedup();
        let of_stmt = |s| match self.stmts.get(s).kind() {
            StmtKind::DeclStmt => LexicalList::DeclStmt(s),
            _ => LexicalList::Stmt(s),
        };
        let scopes = scopes.into_iter().map(LexicalList::Members);
        scopes.chain(stmts.into_iter().map(of_stmt)).collect()
    }
}

/// Why a declaration is in no lexical list (the table of spec/ast.md §6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unlisted {
    /// A template parameter: its template's parameter list has it.
    TemplateParameter,
    /// The pattern of a template that is listed.
    TemplatePattern,
    /// A parameter of a function type that no function declaration has
    /// (`using F = void(int a);`).
    FunctionTypeParameter,
    /// The body of a requires-expression.
    RequiresBody,
    /// Owned by a function or another declaration without a member list, and
    /// not declared by a `DeclStmt`: a parameter, binding, label, handler,
    /// condition or range-`for` variable, init-capture, using-shadow.
    FunctionOwned,
    /// A closure type: its lambda-expression has it.
    ClosureType,
    /// A specialization that was named or instantiated implicitly.
    ImplicitSpecialization,
    /// What an instantiation makes and its class or function does not list:
    /// a template's pattern, a class first declared by an
    /// elaborated-type-specifier.
    Instantiated,
    /// A deduction guide the compiler forms, and its template.
    FormedGuide,
    /// Any other declaration the text does not have (a built-in template, a
    /// compound literal's variable, a lifetime-extended temporary).
    CompilerMade,
    /// GAP (WP-5646): a function whose first explicit instantiation is a
    /// declaration (`extern template void f(int);`), with a later definition
    /// or without.
    ExternTemplateFunction,
    /// GAP (WP-5646): a `using_if_exists` that finds nothing.
    UsingIfExists,
}

impl Unlisted {
    /// Whether the unit writes the declaration, so that a list should have it.
    pub fn is_gap(self) -> bool {
        matches!(self, Unlisted::ExternTemplateFunction | Unlisted::UsingIfExists)
    }
}

/// What is wrong with a declaration's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexicalListFault {
    /// `decl` is in no list.
    Unlisted {
        /// The declaration.
        decl: DeclId,
    },
    /// `decl` is listed again in `list`.
    Repeated {
        /// The declaration.
        decl: DeclId,
        /// The later place.
        list: LexicalList,
    },
    /// `decl` is on the wrong side of `neighbour` in `list`.
    Order {
        /// The class or enumeration.
        decl: DeclId,
        /// The list.
        list: LexicalList,
        /// The entry that was declared on the other side of it.
        neighbour: DeclId,
    },
    /// `decl` is in the list of a scope that is not its lexical owner.
    Owner {
        /// The declaration.
        decl: DeclId,
        /// The scope.
        scope: DeclId,
    },
    /// `decl` is placed and no list differs by it, or the other way round.
    Placed {
        /// The declaration.
        decl: DeclId,
    },
    /// `decl` is in no list, and the scope it is in has none recorded.
    OwnerNotRecorded {
        /// The declaration.
        decl: DeclId,
    },
    /// `decl` is not in the list of what its text is in.
    Text {
        /// The class or enumeration.
        decl: DeclId,
        /// The scope whose braces are the innermost around it; `None` for a
        /// statement or a function body.
        written_in: Option<DeclId>,
    },
}

impl LexicalListFault {
    /// Whether it is a fault in a unit with an error too. Recovery drops
    /// declarations and statements, so there the lists are best effort; but no
    /// declaration is in two of them.
    pub fn holds_after_errors(self) -> bool {
        matches!(self, LexicalListFault::Repeated { .. } | LexicalListFault::Owner { .. })
    }

    /// The declaration the fault is about.
    pub fn decl(self) -> DeclId {
        match self {
            LexicalListFault::Unlisted { decl }
            | LexicalListFault::Repeated { decl, .. }
            | LexicalListFault::Order { decl, .. }
            | LexicalListFault::Owner { decl, .. }
            | LexicalListFault::Placed { decl }
            | LexicalListFault::OwnerNotRecorded { decl }
            | LexicalListFault::Text { decl, .. } => decl,
        }
    }
}

impl Ast {
    /// Every fault of the lexical lists (module comment).
    pub fn verify_lexical_lists(&self) -> Vec<LexicalListFault> {
        self.check_lexical_lists().0
    }

    /// Every fault of the lexical lists, and how many declarations are in
    /// none for each reason.
    pub fn check_lexical_lists(&self) -> (Vec<LexicalListFault>, BTreeMap<Unlisted, u32>) {
        let (faults, unlisted, _) = self.check_lists();
        (faults, unlisted)
    }

    /// The first list each declaration is in.
    pub(crate) fn lexical_places(&self) -> FxHashMap<DeclId, LexicalList> {
        self.check_lists().2
    }

    fn check_lists(
        &self,
    ) -> (Vec<LexicalListFault>, BTreeMap<Unlisted, u32>, FxHashMap<DeclId, LexicalList>) {
        let mut faults = Vec::new();
        let mut unlisted = BTreeMap::new();
        let mut listed: FxHashMap<DeclId, LexicalList> = FxHashMap::default();
        // The entries by which a list differs from the compiler's.
        let mut moved: FxHashSet<DeclId> = FxHashSet::default();
        for d in self.decls.ids() {
            if !self.has_lexical_member_list(d) {
                continue;
            }
            let Ok(list) = self.lexical_members(d) else { continue };
            let entries: Vec<DeclId> = list.collect();
            for &e in &entries {
                if self.lexical_owner(e).is_ok_and(|o| o != Some(d)) {
                    faults.push(LexicalListFault::Owner { decl: e, scope: d });
                }
            }
            Self::note_moved(&entries, self.members(d), &mut moved);
            self.check_list(LexicalList::Members(d), &entries, &mut listed, &mut faults);
        }
        for s in (1..=self.stmts.len() as u32).map(StmtId::new) {
            if self.stmts.get(s).kind() == StmtKind::DeclStmt {
                let Ok(list) = self.stmt_lexical_decls(s) else { continue };
                let entries: Vec<DeclId> = list.collect();
                let own = self.lists.iter::<DeclId>(self.stmts.decl_stmt_decls(s));
                Self::note_moved(&entries, own, &mut moved);
                self.check_list(LexicalList::DeclStmt(s), &entries, &mut listed, &mut faults);
            } else if let Ok(list) = self.stmt_declared_classes(s) {
                let entries: Vec<DeclId> = list.collect();
                moved.extend(&entries);
                self.check_list(LexicalList::Stmt(s), &entries, &mut listed, &mut faults);
            }
        }
        for d in self.decls.ids().filter(|&d| self.has_lexical_lists(d)) {
            if !listed.contains_key(&d) && self.decls.lexical_ctx(d).is_some() {
                match self.unlisted_reason(d, |t| listed.contains_key(&t)) {
                    Some(why) => *unlisted.entry(why).or_insert(0) += 1,
                    None if self
                        .lexical_owner(d)
                        .is_ok_and(|o| o.is_some_and(|o| !self.has_lexical_lists(o))) =>
                    {
                        faults.push(LexicalListFault::OwnerNotRecorded { decl: d });
                    }
                    None => faults.push(LexicalListFault::Unlisted { decl: d }),
                }
            }
            if self.is_lexically_placed_tag(d) != moved.contains(&d) {
                faults.push(LexicalListFault::Placed { decl: d });
            }
        }
        (faults, unlisted, listed)
    }

    /// Whether `d` has a list of lexical members. The body of a
    /// `requires`-expression has none, though it has members: it is no
    /// container (spec/ast.md §6.1).
    fn has_lexical_member_list(&self, d: DeclId) -> bool {
        self.decls.member_list(d).is_some()
            && self.decls.get(d).kind() != DeclKind::RequiresExprBody
    }

    /// What the check against the text compared, if it was made
    /// (`KILN_VERIFY_LEXICAL_LISTS=1`).
    pub fn lexical_text_check(&self) -> Option<&TextCheck> {
        self.lexical_lists.text.as_ref()
    }

    /// Keeps `check` for [`Ast::lexical_text_check`].
    pub fn set_lexical_text_check(&mut self, check: TextCheck) {
        self.lexical_lists.text = Some(check);
    }

    /// Why no list has `d`, or `None` if one should. `listed` says whether a
    /// list has a declaration. A class or enumeration the unit writes has no
    /// reason but that its template is listed, so that a placed one never has.
    fn unlisted_reason(&self, d: DeclId, listed: impl Fn(DeclId) -> bool) -> Option<Unlisted> {
        let n = self.decls.get(d);
        let kind = n.kind();
        if self.described_template(d).is_some_and(listed) {
            return Some(Unlisted::TemplatePattern);
        }
        if self.is_written_tag(d) || self.is_lexically_placed_tag(d) {
            return None;
        }
        let owner = self.decls.lexical_ctx(d)?;
        let in_scope = self.has_lexical_member_list(owner);
        let spec = self.spec_info(d).map(|(_, s)| s.kind);
        match kind {
            DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm => return Some(Unlisted::TemplateParameter),
            DeclKind::RequiresExprBody => return Some(Unlisted::RequiresBody),
            DeclKind::UnresolvedUsingIfExists => return Some(Unlisted::UsingIfExists),
            DeclKind::ParmVar if in_scope => return Some(Unlisted::FunctionTypeParameter),
            _ => {}
        }
        if self.closure_lambda(d).is_some() {
            return Some(Unlisted::ClosureType);
        }
        match spec {
            Some(SpecKind::Undeclared | SpecKind::ImplicitInstantiation) => {
                let guide = self.is_formed_guide(d);
                return Some(if guide {
                    Unlisted::FormedGuide
                } else {
                    Unlisted::ImplicitSpecialization
                });
            }
            Some(SpecKind::ExplicitSpecialization) if !self.is_made_by_instantiation(d) => {
                return None;
            }
            Some(
                SpecKind::ExplicitInstantiationDeclaration
                | SpecKind::ExplicitInstantiationDefinition,
            ) => {
                // A definition is preceded by a declaration if there are two.
                let written = self.templates.explicit_inst_qualifiers(self.first(d)).len();
                let extern_first =
                    spec == Some(SpecKind::ExplicitInstantiationDeclaration) || written > 1;
                return (kind.is_function() && extern_first)
                    .then_some(Unlisted::ExternTemplateFunction);
            }
            _ => {}
        }
        if self.is_formed_guide(d) {
            return Some(Unlisted::FormedGuide);
        }
        if self.is_made_by_instantiation(d) {
            return Some(Unlisted::Instantiated);
        }
        if !in_scope {
            return Some(Unlisted::FunctionOwned);
        }
        let made = n.has(DeclFlags::IMPLICIT)
            || matches!(kind, DeclKind::LifetimeExtendedTemporary | DeclKind::TemplateParamObject);
        made.then_some(Unlisted::CompilerMade)
    }

    /// Whether `d` is a deduction guide the compiler formed from a
    /// constructor or another guide, or the template of one.
    fn is_formed_guide(&self, d: DeclId) -> bool {
        let guide = self.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
        let n = self.decls.get(guide);
        n.kind() == DeclKind::CXXDeductionGuide
            && (n.has(DeclFlags::IMPLICIT) || self.instantiated_from(guide).is_some())
    }

    /// Adds to `moved` the entries that are in only one of `lexical` and `own`.
    fn note_moved(
        lexical: &[DeclId],
        own: impl Iterator<Item = DeclId>,
        moved: &mut FxHashSet<DeclId>,
    ) {
        let own: FxHashSet<DeclId> = own.collect();
        let both: FxHashSet<DeclId> = lexical.iter().copied().collect();
        moved.extend(own.symmetric_difference(&both));
    }

    fn check_list(
        &self,
        list: LexicalList,
        entries: &[DeclId],
        listed: &mut FxHashMap<DeclId, LexicalList>,
        faults: &mut Vec<LexicalListFault>,
    ) {
        // The largest id up to each entry, and the smallest from each on.
        let mut before: Option<DeclId> = None;
        let mut after = vec![None; entries.len()];
        let mut least: Option<DeclId> = None;
        let ordered: Vec<bool> = entries
            .iter()
            .map(|&d| self.has_lexical_lists(d) && !self.is_listed_where_explicit(d))
            .collect();
        for (i, &d) in entries.iter().enumerate().rev() {
            after[i] = least;
            if !ordered[i] {
                continue;
            }
            least = Some(least.map_or(d, |l| l.min(d)));
        }
        for (i, &d) in entries.iter().enumerate() {
            if ordered[i] && self.is_written_tag(d) {
                let wrong = before.filter(|&b| b > d).or(after[i].filter(|&a| a < d));
                if let Some(neighbour) = wrong {
                    faults.push(LexicalListFault::Order { decl: d, list, neighbour });
                }
            }
            if ordered[i] {
                before = Some(before.map_or(d, |b| b.max(d)));
            }
            if !self.has_lexical_lists(d) {
                continue;
            }
            match listed.entry(d) {
                Entry::Vacant(e) => _ = e.insert(list),
                Entry::Occupied(_) => faults.push(LexicalListFault::Repeated { decl: d, list }),
            }
        }
    }

    /// Whether `d` is an explicit specialization or an explicitly
    /// instantiated one, which is listed where that is written but was
    /// declared at its first mention.
    fn is_listed_where_explicit(&self, d: DeclId) -> bool {
        let spec = self.spec_info(d).map(|(_, s)| s.kind);
        let kind = spec.or_else(|| self.member_spec_info(d).map(|(_, m)| m.kind));
        matches!(
            kind,
            Some(
                SpecKind::ExplicitSpecialization
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            )
        )
    }

    /// Whether `d` is a class or enumeration this unit's text declares: not
    /// an implicit one (an injected-class-name, a built-in type's record), a
    /// closure type, a friend declaration (its `Friend` declaration holds
    /// it) or what an instantiation makes.
    fn is_written_tag(&self, d: DeclId) -> bool {
        let n = self.decls.get(d);
        matches!(n.kind(), DeclKind::CXXRecord | DeclKind::Enum)
            && !n.has(DeclFlags::IMPLICIT)
            && n.misc().friend() == FriendKind::None
            && self.closure_lambda(d).is_none()
            && !self.is_made_by_instantiation(d)
    }

    /// Whether an instantiation made `d`: `d` or a declaration it is
    /// lexically in is a specialization that is not explicit, a member of
    /// one or instantiated from a pattern.
    ///
    /// The semantic context says less: the text may specialize a member of an
    /// implicit specialization (`template<> struct A<int>::B { };`), and the
    /// member the instantiation declared then counts as explicit too. Its
    /// lexical context is still the specialization, that of the text is not.
    pub(crate) fn is_made_by_instantiation(&self, d: DeclId) -> bool {
        let mut at = Some(d);
        while let Some(c) = at {
            // Not of the first declaration: the text may define a member an
            // instantiation declared.
            let spec = self.spec_info(c).map(|(_, s)| s.kind);
            match spec.or_else(|| self.member_spec_info(c).map(|(_, m)| m.kind)) {
                Some(SpecKind::ExplicitSpecialization) => {}
                Some(_) => return true,
                None if self.instantiated_from(c).is_some() => return true,
                None => {}
            }
            at = self.decls.lexical_ctx(c);
        }
        false
    }

    /// The report of `f`.
    pub fn describe_lexical_list_fault(&self, f: LexicalListFault) -> String {
        let name = |d: DeclId| {
            let n = self.decls.get(d);
            let id = n.name().as_ident().map_or("", |s| self.symbols().as_str(s));
            let spec = if self.spec_info(d).is_some() { " (specialization)" } else { "" };
            format!("{:?} {} '{id}'{spec}", n.kind(), d.index())
        };
        let of = |l: LexicalList| match l {
            LexicalList::Members(c) => format!("the members of {}", name(c)),
            LexicalList::DeclStmt(s) => format!("DeclStmt {}", s.index()),
            LexicalList::Stmt(s) => {
                format!("the side list of {:?} {}", self.stmts.get(s).kind(), s.index())
            }
        };
        match f {
            LexicalListFault::Unlisted { decl } => format!("{} is in no lexical list", name(decl)),
            LexicalListFault::Repeated { decl, list } => {
                format!("{} is listed again in {}", name(decl), of(list))
            }
            LexicalListFault::Order { decl, list, neighbour } => format!(
                "{} is on the wrong side of {} in {}",
                name(decl),
                name(neighbour),
                of(list)
            ),
            LexicalListFault::Owner { decl, scope } => {
                format!("{} is listed by {}, not its lexical owner", name(decl), name(scope))
            }
            LexicalListFault::Placed { decl } => {
                format!("{} is placed and in the compiler's list, or neither", name(decl))
            }
            LexicalListFault::OwnerNotRecorded { decl } => {
                format!("{} is in no lexical list: the scope around it has none", name(decl))
            }
            LexicalListFault::Text { decl, written_in } => {
                let around = written_in.map_or("a statement".to_owned(), name);
                format!("{} is written directly in {around} and not listed there", name(decl))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_snap::{Reader, Snap, Writer};
    use kiln_source::Loc;
    use kiln_source::symbol::Interner;

    use super::*;
    use crate::QualType;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::{FnSpec, TagKind};
    use crate::names::DeclName;
    use crate::types::{ExcSpec, FuncInfo, TargetTypes, TypeContext};

    /// A unit with function `f` and three classes in its scope that no list
    /// holds.
    fn unit() -> (Ast, [DeclId; 3]) {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(TargetTypes::default()));
        let tu = ast.tu;
        let ty = ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let mut b = AstBuilder::new(&mut ast);
        let head = |b: &mut AstBuilder<'_>, ctx, name: &str| {
            DeclHead::new(ctx, DeclName::ident(b.ast().symbols().intern(name)), Loc::INVALID)
        };
        let h = head(&mut b, tu, "f");
        let f = b.function(h, DeclKind::Function, ty, FnSpec::default(), None);
        let tags = ["A", "B", "C"].map(|n| {
            let h = head(&mut b, f, n);
            b.record(h, TagKind::Struct, None)
        });
        (ast, tags)
    }

    /// Each reason an unlisted declaration is accepted for, by a declaration
    /// that is one property away from a fault.
    #[test]
    fn an_unlisted_declaration_needs_a_reason() {
        let (mut ast, tags) = unit();
        AstBuilder::new(&mut ast).decl_stmt(&tags, Loc::INVALID);
        let tu = ast.tu;
        assert_eq!(ast.verify_lexical_lists(), []);
        let none = |_| false;
        let ty = ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let name = DeclName::ident(ast.symbols().intern("g"));
        let head = || DeclHead::new(tu, name, Loc::INVALID);
        let g = AstBuilder::new(&mut ast).function(
            head(),
            DeclKind::Function,
            ty,
            FnSpec::default(),
            None,
        );
        assert_eq!(ast.unlisted_reason(g, none), None);
        // An explicitly instantiated one: only after `extern template`.
        let spec = |ast: &mut Ast, kind, directives: u32| {
            let args = ast.types.arg_list(&[]);
            let s = AstBuilder::new(ast).function_spec(
                g,
                args,
                args,
                DeclKind::Function,
                ty,
                FnSpec::default(),
            );
            let (i, _) = ast.spec_info(s).unwrap();
            ast.templates.update_spec(i, |x| {
                x.kind = kind;
                x.from = s;
            });
            for k in 1..=directives {
                ast.templates.push_explicit_inst_qualifier(s, Loc::from_raw(k), None);
            }
            s
        };
        let gap = Some(Unlisted::ExternTemplateFunction);
        for (kind, directives, want) in [
            (SpecKind::ExplicitInstantiationDeclaration, 1, gap),
            (SpecKind::ExplicitInstantiationDefinition, 2, gap),
            (SpecKind::ExplicitInstantiationDefinition, 1, None),
            (SpecKind::ExplicitSpecialization, 0, None),
            (SpecKind::ImplicitInstantiation, 0, Some(Unlisted::ImplicitSpecialization)),
        ] {
            let s = spec(&mut ast, kind, directives);
            assert_eq!(ast.unlisted_reason(s, none), want, "{kind:?} {directives}");
        }
    }

    /// No reason covers a class the unit writes, placed or not: every class
    /// of `unit` is a fault as soon as no list has it.
    #[test]
    fn a_placed_class_has_no_reason_to_be_unlisted() {
        let (mut ast, tags) = unit();
        let s = AstBuilder::new(&mut ast).compound(&[], Loc::INVALID, Loc::INVALID);
        ast.place_tag_in_stmt(s, tags[0]);
        let name = DeclName::ident(ast.symbols().intern("S"));
        let head = DeclHead::new(ast.tu, name, Loc::INVALID);
        let r = AstBuilder::new(&mut ast).record(head, TagKind::Struct, None);
        ast.place_tag_in_scope(r, tags[1]);
        for d in [tags[0], tags[1], tags[2], r] {
            assert_eq!(ast.unlisted_reason(d, |_| false), None);
        }
        // The overlay entries lost, their owners kept.
        ast.lexical_lists.members.clear();
        ast.lexical_lists.stmt_tags.clear();
        let faults = ast.verify_lexical_lists();
        for d in tags {
            assert!(faults.contains(&LexicalListFault::Unlisted { decl: d }), "{faults:?}");
        }
    }

    #[test]
    fn an_unlisted_class_is_a_fault() {
        let (ast, [a, b, c]) = unit();
        let all = [a, b, c].map(|decl| LexicalListFault::Unlisted { decl });
        assert_eq!(ast.verify_lexical_lists(), all);
    }

    #[test]
    fn a_class_listed_twice_is_a_fault() {
        let (mut ast, tags) = unit();
        let s = AstBuilder::new(&mut ast).decl_stmt(&tags, Loc::INVALID);
        assert_eq!(ast.verify_lexical_lists(), []);
        let e = AstBuilder::new(&mut ast).compound(&[], Loc::INVALID, Loc::INVALID);
        ast.place_tag_in_stmt(e, tags[1]);
        let fault = LexicalListFault::Repeated { decl: tags[1], list: LexicalList::Stmt(e) };
        assert_eq!(ast.verify_lexical_lists(), [fault]);
        assert_ne!(s, e);
    }

    #[test]
    fn a_class_out_of_creation_order_is_a_fault() {
        let (mut ast, [a, b, c]) = unit();
        let s = AstBuilder::new(&mut ast).decl_stmt(&[a, c, b], Loc::INVALID);
        let list = LexicalList::DeclStmt(s);
        let order = |decl, neighbour| LexicalListFault::Order { decl, list, neighbour };
        assert_eq!(ast.verify_lexical_lists(), [order(c, b), order(b, c)]);
    }

    /// `A`, `B` and `C`, and an explicit specialization `A<>` made after them.
    fn unit_with_specialization() -> (Ast, [DeclId; 3], DeclId) {
        let (mut ast, tags) = unit();
        let args = ast.types.arg_list(&[]);
        let spec = AstBuilder::new(&mut ast).class_spec(tags[0], args, args, TagKind::Struct);
        let (i, _) = ast.spec_info(spec).unwrap();
        ast.templates.update_spec(i, |s| {
            s.kind = SpecKind::ExplicitSpecialization;
            // One the unit writes points to itself.
            s.from = spec;
        });
        (ast, tags, spec)
    }

    #[test]
    fn an_explicit_specialization_out_of_id_order_is_no_fault() {
        for at in 0..=3 {
            let (mut ast, tags, spec) = unit_with_specialization();
            let mut list = tags.to_vec();
            list.insert(at, spec);
            AstBuilder::new(&mut ast).decl_stmt(&list, Loc::INVALID);
            assert_eq!(ast.verify_lexical_lists(), [], "at {at}");
        }
        let kinds =
            [SpecKind::ExplicitInstantiationDeclaration, SpecKind::ExplicitInstantiationDefinition];
        for kind in kinds {
            let (mut ast, [a, b, c], spec) = unit_with_specialization();
            let (i, _) = ast.spec_info(spec).unwrap();
            ast.templates.update_spec(i, |s| s.kind = kind);
            AstBuilder::new(&mut ast).decl_stmt(&[spec, a, b, c], Loc::INVALID);
            assert_eq!(ast.verify_lexical_lists(), [], "{kind:?}");
        }
    }

    #[test]
    fn order_is_compared_across_an_explicit_specialization() {
        let (mut ast, [a, b, c], spec) = unit_with_specialization();
        let s = AstBuilder::new(&mut ast).decl_stmt(&[a, c, spec, b], Loc::INVALID);
        let list = LexicalList::DeclStmt(s);
        let order = |decl, neighbour| LexicalListFault::Order { decl, list, neighbour };
        assert_eq!(ast.verify_lexical_lists(), [order(c, b), order(b, c)]);
    }

    #[test]
    fn an_explicit_specialization_is_listed_exactly_once() {
        let (mut ast, [a, b, c], spec) = unit_with_specialization();
        AstBuilder::new(&mut ast).decl_stmt(&[a, b, c], Loc::INVALID);
        assert_eq!(ast.verify_lexical_lists(), [LexicalListFault::Unlisted { decl: spec }]);
        let (mut ast, [a, b, c], spec) = unit_with_specialization();
        let s = AstBuilder::new(&mut ast).decl_stmt(&[spec, a, b, spec, c], Loc::INVALID);
        let fault = LexicalListFault::Repeated { decl: spec, list: LexicalList::DeclStmt(s) };
        assert_eq!(ast.verify_lexical_lists(), [fault]);
    }

    /// `struct S { struct Q *p; struct R *q; }; struct Z;` with `Q` and `R`
    /// placed in `S`: the unit's list has them, the lexical list of `S` does.
    #[test]
    fn the_overlay_moves_a_class_into_the_class_body_around_it() {
        let (mut ast, tags) = unit();
        let tu = ast.tu;
        AstBuilder::new(&mut ast).decl_stmt(&tags, Loc::INVALID);
        let add = |ast: &mut Ast, ctx: DeclId, name: &str| {
            let name = DeclName::ident(ast.symbols().intern(name));
            AstBuilder::new(ast).record(
                DeclHead::new(ctx, name, Loc::INVALID),
                TagKind::Struct,
                None,
            )
        };
        let s = add(&mut ast, tu, "S");
        let q = add(&mut ast, tu, "Q");
        ast.place_tag_in_scope(s, q);
        let own = add(&mut ast, s, "P");
        let r = add(&mut ast, tu, "R");
        ast.place_tag_in_scope(s, r);
        let last = add(&mut ast, tu, "Z");

        let members = |ast: &Ast, c| ast.members(c).collect::<Vec<_>>();
        let lexical = |ast: &Ast, c| ast.lexical_members(c).unwrap().collect::<Vec<_>>();
        let all = members(&ast, tu);
        assert_eq!(all[all.len() - 4..], [s, q, r, last]);
        assert_eq!(members(&ast, s), [own]);
        assert_eq!(lexical(&ast, s), [q, own, r]);
        assert_eq!(lexical(&ast, tu)[all.len() - 4..], [s, last]);
        for (d, owner, ctx) in [(q, s, tu), (r, s, tu), (own, s, s), (last, tu, tu)] {
            assert_eq!(ast.lexical_owner(d), Ok(Some(owner)));
            assert_eq!(ast.decls.lexical_ctx(d), Some(ctx));
            assert_eq!(ast.is_lexically_placed_tag(d), owner != ctx);
        }
        assert_eq!(ast.lexical_owner(tu), Ok(None));
        assert_eq!(ast.verify_lexical_lists(), []);

        // An overlay entry the compiler's list has already.
        ast.place_tag_in_scope(s, own);
        let faults = ast.verify_lexical_lists();
        assert!(faults.contains(&LexicalListFault::Placed { decl: own }), "{faults:?}");
    }

    #[test]
    fn a_class_in_the_list_of_another_scope_is_a_fault() {
        let (mut ast, tags) = unit();
        AstBuilder::new(&mut ast).decl_stmt(&tags, Loc::INVALID);
        let tu = ast.tu;
        let name = DeclName::ident(ast.symbols().intern("S"));
        let head = DeclHead::new(tu, name, Loc::INVALID);
        let s = AstBuilder::new(&mut ast).record(head, TagKind::Struct, None);
        ast.lexical_lists.owners.insert(s, tags[0]);
        // Hidden from the unit's list, listed by no other.
        let faults = ast.verify_lexical_lists();
        assert_eq!(faults, [LexicalListFault::Unlisted { decl: s }]);
        ast.lexical_lists.members.push(PlacedMember { owner: tu, tag: s, after: None });
        let faults = ast.verify_lexical_lists();
        assert!(faults.contains(&LexicalListFault::Owner { decl: s, scope: tu }), "{faults:?}");
    }

    /// What a module image restored has no recorded lists, and the check
    /// leaves it out; what is made before and after it has them.
    #[test]
    fn what_an_image_restored_is_not_recorded() {
        let (mut ast, tags) = unit();
        AstBuilder::new(&mut ast).decl_stmt(&tags[..2], Loc::INVALID);
        let tu = ast.tu;
        let add = |ast: &mut Ast, ctx: DeclId, name: &str| {
            let name = DeclName::ident(ast.symbols().intern(name));
            AstBuilder::new(ast).record(
                DeclHead::new(ctx, name, Loc::INVALID),
                TagKind::Struct,
                None,
            )
        };
        let before = add(&mut ast, tu, "Before");
        let outer = ast.image_mark();
        let one = add(&mut ast, tu, "One");
        let inner = ast.image_mark();
        let two = add(&mut ast, tu, "Two");
        let e = AstBuilder::new(&mut ast).compound(&[], Loc::INVALID, Loc::INVALID);
        let list = AstBuilder::new(&mut ast).decl_stmt(&tags[2..], Loc::INVALID);
        ast.note_restored_from_image(inner);
        ast.note_restored_from_image(outer);
        let after = add(&mut ast, tu, "After");
        let s = AstBuilder::new(&mut ast).compound(&[], Loc::INVALID, Loc::INVALID);
        assert_eq!(ast.lexical_lists.restored.len(), 1);
        for (d, recorded) in [(before, true), (one, false), (two, false), (after, true)] {
            assert_eq!(ast.has_lexical_lists(d), recorded);
            let owner = if recorded { Ok(Some(tu)) } else { Err(NotRecorded) };
            assert_eq!(ast.lexical_owner(d), owner);
            assert_eq!(ast.lexical_members(d).is_ok(), recorded);
            assert!(!ast.is_lexically_placed_tag(d));
        }
        assert!(ast.stmt_declared_classes(e).is_err() && ast.stmt_lexical_decls(list).is_err());
        assert!(ast.stmt_declared_classes(s).is_ok());
        // A recorded scope lists what is restored into it.
        assert!(ast.lexical_members(tu).unwrap().any(|d| d == one));
        assert_eq!(
            ast.verify_lexical_lists(),
            [LexicalListFault::Unlisted { decl: tags[2] }],
            "its only list is a restored statement's"
        );
        // A class of this unit in a restored one is in no list, until the
        // unit's text has the body of that.
        let q = add(&mut ast, one, "Q");
        let unlisted = LexicalListFault::Unlisted { decl: tags[2] };
        let faults = ast.verify_lexical_lists();
        assert_eq!(faults, [unlisted, LexicalListFault::OwnerNotRecorded { decl: q }]);
        ast.note_class_body(one);
        ast.note_class_body(one);
        ast.note_class_body(after);
        assert_eq!(ast.lexical_lists.reopened, [one]);
        assert_eq!(ast.verify_lexical_lists(), [unlisted]);
        assert_eq!(ast.lexical_owner(one), Ok(Some(tu)));
        assert_eq!(ast.lexical_members(one).unwrap().collect::<Vec<_>>(), [q]);
        assert!(!ast.has_lexical_lists(two));
    }

    /// The faults of a unit with an error: the ones no recovery makes.
    #[test]
    fn recovery_is_no_excuse_for_two_lists() {
        let (ast, [d, ..]) = unit();
        let list = LexicalList::Members(ast.tu);
        for (fault, holds) in [
            (LexicalListFault::Repeated { decl: d, list }, true),
            (LexicalListFault::Owner { decl: d, scope: ast.tu }, true),
            (LexicalListFault::Order { decl: d, list, neighbour: d }, false),
            (LexicalListFault::Unlisted { decl: d }, false),
            (LexicalListFault::Placed { decl: d }, false),
            (LexicalListFault::OwnerNotRecorded { decl: d }, false),
            (LexicalListFault::Text { decl: d, written_in: None }, false),
        ] {
            assert_eq!((fault.holds_after_errors(), fault.decl()), (holds, d));
        }
    }

    /// `unit` with `A` and `D` placed in a class and `B`, `C` in a side list,
    /// and what a snapshot of it after `spoil` reads back as.
    fn restored(spoil: fn(&mut LexicalLists)) -> Result<Vec<Vec<DeclId>>, String> {
        let (mut ast, [a, b, c]) = unit();
        let stmt = AstBuilder::new(&mut ast).compound(&[], Loc::INVALID, Loc::INVALID);
        ast.place_tag_in_stmt(stmt, c);
        ast.place_tag_in_stmt(stmt, b);
        let name = DeclName::ident(ast.symbols().intern("S"));
        let head = DeclHead::new(ast.tu, name, Loc::INVALID);
        let class = AstBuilder::new(&mut ast).record(head, TagKind::Struct, None);
        let name = DeclName::ident(ast.symbols().intern("D"));
        let head = DeclHead::new(ast.tu, name, Loc::INVALID);
        let d = AstBuilder::new(&mut ast).record(head, TagKind::Struct, None);
        ast.place_tag_in_scope(class, a);
        ast.place_tag_in_scope(class, d);
        assert_eq!(ast.verify_lexical_lists(), []);
        spoil(&mut ast.lexical_lists);
        let mut image = Writer::new();
        ast.put(&mut image);
        let bytes = image.into_bytes();
        let back = Ast::get(&mut Reader::new(&bytes)).map_err(|e| e.to_string())?;
        Ok(vec![
            back.lexical_members(class).unwrap().collect(),
            back.stmt_declared_classes(stmt).unwrap().collect(),
        ])
    }

    #[test]
    fn a_snapshot_with_broken_lexical_lists_is_refused() {
        type Break = fn(&mut LexicalLists);
        let (_, [a, b, c]) = unit();
        let lists = restored(|_| ()).unwrap();
        assert_eq!((lists[0][0], lists[0].len(), &lists[1][..]), (a, 2, &[b, c][..]));
        let breaks: [(&str, Break); 17] = [
            ("a class out of range", |l| l.stmt_tags[1].1 = DeclId::new(9999)),
            ("a statement out of range", |l| l.stmt_tags[1].0 = StmtId::new(9999)),
            ("a member out of range", |l| l.members[0].tag = DeclId::new(9999)),
            ("an owner out of range", |l| l.members[0].owner = DeclId::new(9999)),
            ("a neighbour out of range", |l| l.members[0].after = Some(DeclId::new(9999))),
            ("statement entries out of order", |l| l.stmt_tags.swap(0, 1)),
            ("members out of order", |l| l.members.swap(0, 1)),
            ("restored ranges out of order", |l| {
                l.restored.push(Restored { decls: (8, 9), stmts: (2, 2) });
                l.restored.push(Restored { decls: (6, 7), stmts: (2, 2) });
            }),
            ("restored declarations that overlap", |l| {
                l.restored.push(Restored { decls: (5, 8), stmts: (2, 2) });
                l.restored.push(Restored { decls: (7, 9), stmts: (2, 2) });
            }),
            ("restored statements that overlap", |l| {
                l.restored.push(Restored { decls: (5, 6), stmts: (1, 3) });
                l.restored.push(Restored { decls: (6, 7), stmts: (2, 4) });
            }),
            ("a class whose body is the unit's and no image has", |l| {
                l.reopened.push(DeclId::new(5));
            }),
            ("reopened classes out of order", |l| {
                l.restored.push(Restored { decls: (5, 8), stmts: (2, 2) });
                l.reopened.extend([DeclId::new(6), DeclId::new(5)]);
            }),
            ("a reopened class repeated", |l| {
                l.restored.push(Restored { decls: (5, 8), stmts: (2, 2) });
                l.reopened.extend([DeclId::new(5), DeclId::new(5)]);
            }),
            ("statement entries repeated", |l| l.stmt_tags.push(l.stmt_tags[1])),
            ("a member with another owner", |l| {
                let tag = l.members[0].tag;
                l.owners.insert(tag, tag);
            }),
            ("a statement entry without an owner", |l| {
                let tag = l.stmt_tags[0].1;
                l.owners.remove(&tag);
            }),
            ("an owner without an entry", |l| {
                l.members.clear();
            }),
        ];
        for (what, spoil) in breaks {
            let e = restored(spoil).expect_err(what);
            assert!(!e.is_empty(), "{what}");
        }
    }
}
