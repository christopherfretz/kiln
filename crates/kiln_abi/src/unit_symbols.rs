//! The symbols a compiler emits for a finished unit (spec/abi.md "Unit
//! symbols"): [`unit_symbols`] lists each declaration and type with its
//! symbols, by role, as `clang` or `g++` of a given version names them.
//!
//! A wrong name is worse than none: where the unit does not settle a
//! name, the row holds the [`Reason`]. Every name comes from
//! [`crate::mangle`], the path code generation names its symbols with.

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, TlsKind, VarStorage};
use kiln_ast::ids::{DeclId, QualType};
use kiln_ast::static_init::{StaticDestruction, StaticInit};
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::emission::{Always, Emission, EmissionOpts, Emit, NoSymbol, VariableInstantiation};
use crate::mangle::{self, AnonIds, Structor};

mod closures;
mod gnu;
mod gnu_closures;
mod initializer;
mod locals;
mod marks;
mod places;

use gnu::Spelling;

/// A family of compilers that share a mangler.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// `clang++`: versions 19 and 22 are modelled.
    Clang,
    /// `g++`: versions 13, 14 and 16 are modelled, for the declarations
    /// whose names a test proves equal.
    Gnu,
}

/// The flags of a command that select an older mangling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AbiFlags {
    /// `-fabi-version=<n>` (`g++`); `None` when not given.
    pub fabi_version: Option<u32>,
    /// `-fclang-abi-compat=<n>` (`clang++`); `None` when not given, or
    /// `latest`.
    pub clang_abi_compat: Option<u32>,
}

/// The compiler whose symbols are asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Compiler {
    /// The family.
    pub family: Family,
    /// The major version.
    pub version: u32,
    /// The ABI flags of the command.
    pub abi: AbiFlags,
}

impl Compiler {
    /// `clang++` of major version `version` without ABI flags.
    #[must_use]
    pub fn clang(version: u32) -> Self {
        Compiler { family: Family::Clang, version, abi: AbiFlags::default() }
    }

    /// `g++` of major version `version` without ABI flags.
    #[must_use]
    pub fn gnu(version: u32) -> Self {
        Compiler { family: Family::Gnu, version, abi: AbiFlags::default() }
    }

    /// Whether the mangling of this compiler with these flags is modelled:
    /// a known version, whose flags do not select an older mangling.
    fn is_modelled(self) -> bool {
        match self.family {
            Family::Clang => {
                matches!(self.version, 19 | 22)
                    && self.abi.fabi_version.is_none()
                    && self.abi.clang_abi_compat.is_none_or(|v| v >= self.version)
            }
            // `-fabi-version=0` is the newest, the default.
            Family::Gnu => {
                matches!(self.version, 13 | 14 | 16)
                    && matches!(self.abi.fabi_version, None | Some(0))
                    && self.abi.clang_abi_compat.is_none()
            }
        }
    }
}

/// What a symbol belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Subject {
    /// A declaration (its first one).
    Decl(DeclId),
    /// A type, for its type descriptor.
    Type(QualType),
}

/// What a symbol is to its subject. The list is closed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// The function or variable itself.
    Declaration,
    /// A constructor or destructor variant (`C1`, `C2`; `D0`, `D1`, `D2`).
    StructorVariant(Structor),
    /// The comdat the variants of a constructor or destructor share (`C5`,
    /// `D5`): the name of a section group, not of a symbol.
    StructorComdat,
    /// A `static` or `thread_local` variable of a function.
    StaticLocal,
    /// The guard variable of a static local, or of an inline or
    /// instantiated variable (`_ZGV`).
    Guard,
    /// The wrapper function of a `thread_local` variable (`_ZTW`).
    TlsWrapper,
    /// The initialization function of a `thread_local` variable (`_ZTH`).
    TlsInit,
    /// The virtual table of a class (`_ZTV`).
    Vtable,
    /// The virtual table table of a class (`_ZTT`).
    Vtt,
    /// A construction virtual table of a class (`_ZTC`).
    ConstructionVtable {
        /// The bases from the class to the subobject; `None` for all the
        /// construction virtual tables of the class, not told apart.
        base_path: Option<Box<[DeclId]>>,
    },
    /// The type descriptor of a type (`_ZTI`).
    Typeinfo,
    /// The name string of a type descriptor (`_ZTS`).
    TypeinfoName,
    /// A thunk of a virtual function (`_ZTh`, `_ZTv`, `_ZTc`).
    Thunk {
        /// The thunk's place among the function's thunks; `None` for all
        /// of them, not told apart.
        slot: Option<u32>,
    },
    /// A temporary whose lifetime a variable extends (`_ZGR`).
    ReferenceTemporary {
        /// The temporary's number in the variable's initializer.
        index: u32,
    },
    /// A template parameter object (`_ZTA`).
    TemplateParameterObject,
}

/// Why a name is not given. The list is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    /// The compiler's family or version, its ABI flags, or (`g++`) this
    /// form of declaration is not modelled.
    NotModelled,
    /// The compiler is known to name this form otherwise than kiln does.
    KnownDivergence,
    /// The name holds an expression that has no encoding.
    Unmangleable,
    /// The compiler emits no symbol in this role.
    NoSymbol,
    /// A templated entity: only its instantiations have symbols.
    Dependent,
    /// The accessor does not compute the name: the role is not computed
    /// yet, or the name depends on what the unit does not record (the
    /// order code is generated in, an initialization not decided).
    NotComputed,
}

/// The raw bytes of a symbol name, as the object file holds them.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymbolName(Box<[u8]>);

impl SymbolName {
    /// The bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for SymbolName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "\"{}\"", self.0.escape_ascii())
    }
}

/// One row of [`unit_symbols`].
pub type UnitSymbol = (Subject, Role, Result<SymbolName, Reason>);

/// The symbols `compiler` emits for the finished unit `ast`, in the order
/// of the declarations they belong to (spec/abi.md "Unit symbols").
///
/// `Ok` is the name of the subject's symbol in every object file in which
/// the compiler emits or references it; whether this unit's object does is
/// the emission query's answer ([`crate::emission`]).
///
/// Parse the unit at the level that is asked for (`-fclang-compat=19` for
/// clang 19), and with the static-initialization facts recorded: without
/// them guards and TLS initialization functions answer
/// [`Reason::NotComputed`].
#[must_use]
pub fn unit_symbols(ast: &Ast, compiler: Compiler) -> Vec<UnitSymbol> {
    let level = match compiler.family {
        Family::Clang => compiler.version,
        // The shapes answered for g++ do not differ between the levels.
        Family::Gnu => 22,
    };
    let emit = Emit::new(
        ast,
        EmissionOpts { c: ast.lang_c, clang_compat: level, ..EmissionOpts::default() },
    );
    let mut unit = Unit {
        ast,
        compiler,
        emit,
        anon: AnonIds::new().with_clang_compat(level),
        gnu_names: None,
        locals: FxHashMap::default(),
        apart_locals: FxHashSet::default(),
        binding: FxHashSet::default(),
        apart_closures: FxHashSet::default(),
        marks: marks::Marks::default(),
        placed: FxHashSet::default(),
        out: Vec::new(),
    };
    let mut shifted = FxHashSet::default();
    if compiler.is_modelled() {
        if compiler.family == Family::Gnu {
            unit.marks = marks::Marks::of(ast);
            shifted = places::shifted(ast);
            unit.placed = places::proven(ast, &shifted);
            unit.binding = destroyed_temporaries(ast);
        }
        if compiler.family == Family::Clang {
            unit.anon = unit.anon.with_settled_ids(closures::settled_ids(ast, &emit));
        }
        let shared = locals::shared_numbers(ast, &emit);
        let mut apart = locals::redeclared_tags(ast);
        unit.apart_closures = closures::beside_requirements(ast);
        apart.extend(&unit.apart_closures);
        if compiler.family == Family::Gnu {
            let v = compiler.version;
            let closures = gnu_closures::numbers(ast, &emit, v, &unit.apart_closures, shifted);
            apart.extend(closures.beside_static);
            unit.gnu_names = Some(Box::new(
                AnonIds::new()
                    .with_clang_compat(level)
                    .with_gnu_qualifiers()
                    .with_gnu_names(v, closures.numbers)
                    .with_doubts(shared.clone(), apart.clone()),
            ));
        }
        apart.extend(closures::counted_apart(ast));
        unit.apart_locals = locals::beside_anonymous_unions(ast);
        unit.locals = locals::settled_indices(ast, &emit);
        unit.locals.retain(|d, _| !shared.contains(d));
        unit.anon = unit.anon.with_doubts(shared, apart);
    }
    for d in ast.decls.ids() {
        unit.declaration(d);
    }
    unit.out
}

/// Whether the name `spell` writes names a member of an anonymous union or
/// struct: clang writes the unnamed type before the member (`1BUt_1m`), kiln
/// leaves it out.
fn names_anonymous_member(ast: &Ast, spell: impl Fn(&Ast, &mut AnonIds) -> String) -> bool {
    let mut anon = AnonIds::new();
    anon.enable_name_trace();
    spell(ast, &mut anon);
    anon.take_name_trace().is_some_and(|t| {
        t.declarations.iter().any(|&(d, _)| match ast.decls.get(d).kind() {
            DeclKind::IndirectField => true,
            DeclKind::Field => ast.decls.get(d).ctx().is_some_and(|c| ast.is_anonymous_record(c)),
            _ => false,
        })
    })
}

/// The listing of one unit.
struct Unit<'a> {
    ast: &'a Ast,
    compiler: Compiler,
    emit: Emit<'a>,
    anon: AnonIds,
    /// Only for names proved with the GNU spelling rules.
    gnu_names: Option<Box<AnonIds>>,
    /// The settled discriminator indices of static locals.
    locals: FxHashMap<DeclId, u32>,
    /// The static locals every family counts otherwise than kiln does.
    apart_locals: FxHashSet<DeclId>,
    /// The variables whose initializer binds a reference to a temporary that
    /// needs destruction; none for clang.
    binding: FxHashSet<DeclId>,
    /// The closure types a family may number otherwise than kiln does.
    apart_closures: FxHashSet<DeclId>,
    /// The attributes a name of g++ may depend on; none for clang.
    marks: marks::Marks,
    /// The closure types in a place g++ is proven to number alike; none for
    /// clang.
    placed: FxHashSet<DeclId>,
    out: Vec<UnitSymbol>,
}

impl Unit<'_> {
    /// Adds a row. `name` is asked only for a compiler that is modelled.
    fn row(
        &mut self,
        subject: Subject,
        role: Role,
        state: Result<(), Reason>,
        name: impl FnOnce(&mut Self) -> Result<SymbolName, Reason>,
    ) {
        let r = match state {
            Err(Reason::Dependent) => Err(Reason::Dependent),
            _ if !self.compiler.is_modelled() => Err(Reason::NotModelled),
            Err(r) => Err(r),
            Ok(()) => name(self),
        };
        self.out.push((subject, role, r));
    }

    /// A row of a role that is not computed.
    fn uncomputed(&mut self, subject: Subject, role: Role, state: Result<(), Reason>) {
        self.row(subject, role, state, |_| Err(Reason::NotComputed));
    }

    /// The name `spell` gives, unless the mangler reports that it is not
    /// the unit's alone to give.
    fn spelled(
        &mut self,
        spelling: Spelling,
        spell: impl Fn(&Ast, &mut AnonIds) -> String,
    ) -> Result<SymbolName, Reason> {
        let anon = match spelling {
            Spelling::Common => &mut self.anon,
            Spelling::Gnu => self.gnu_names.as_deref_mut().ok_or(Reason::NotModelled)?,
        };
        let literals = anon.reflection_literals();
        let name = spell(self.ast, anon);
        let unmangleable = !anon.take_unmangleable().is_empty();
        let unlaid = !anon.take_unlaid_member_pointers().is_empty();
        let (unsettled, diverges) = anon.take_doubts();
        let ordered = anon.take_order_dependent_ids() || unsettled;
        if unmangleable {
            return Err(Reason::Unmangleable);
        }
        // `L_Z` starts the name of an entity in an expression or argument.
        if diverges || (name.contains("L_Z") && names_anonymous_member(self.ast, spell)) {
            return Err(Reason::KnownDivergence);
        }
        if unlaid || ordered || name.is_empty() || anon.reflection_literals() != literals {
            return Err(Reason::NotComputed);
        }
        // LLVM's "no prefix" marker, which a written label may begin with,
        // is not part of the symbol.
        let bytes = name.as_bytes();
        Ok(SymbolName(bytes.strip_prefix(b"\x01").unwrap_or(bytes).into()))
    }

    /// [`Self::spelled`] for `d`'s own symbol, which an asm label replaces.
    fn own_name(
        &mut self,
        d: DeclId,
        spelling: Spelling,
        spell: impl Fn(&Ast, &mut AnonIds) -> String,
    ) -> Result<SymbolName, Reason> {
        // Kiln emits a label that is not UTF-8 with replacement characters.
        match mangle::asm_label_bytes(self.ast, d) {
            Some(l) if std::str::from_utf8(l).is_err() => return Err(Reason::KnownDivergence),
            None if mangle::is_c_specialization(self.ast, d) => {
                return Err(Reason::KnownDivergence);
            }
            _ => {}
        }
        // LLVM decorates the name of a `vectorcall` function with the size of
        // its arguments, whatever the label is.
        if mangle::is_vectorcall_fn(self.ast, d) {
            return Err(Reason::NotComputed);
        }
        self.spelled(spelling, spell)
    }

    /// [`Self::spelled`] for a symbol derived from `d`'s name. The
    /// compilers derive it from the mangled name whatever the label is,
    /// kiln from the label.
    fn derived_name(
        &mut self,
        d: DeclId,
        spelling: Spelling,
        spell: impl Fn(&Ast, &mut AnonIds) -> String,
    ) -> Result<SymbolName, Reason> {
        if mangle::asm_label_bytes(self.ast, d).is_some() {
            return Err(Reason::KnownDivergence);
        }
        self.spelled(spelling, spell)
    }

    /// Whether the family names `d` as kiln does.
    fn agrees(&self, d: DeclId) -> Result<Spelling, Reason> {
        match self.compiler.family {
            Family::Clang => Ok(Spelling::Common),
            Family::Gnu => gnu::agrees(self.gnu(), self.compiler.version, d),
        }
    }

    /// Whether the family derives the names of the guard and the TLS
    /// functions of non-local variable `d` as kiln does. Kiln derives those
    /// of a variable with C language linkage from the plain name, the
    /// compilers with its abi tags.
    fn derives(&self, d: DeclId) -> Result<Spelling, Reason> {
        if mangle::is_extern_c(self.ast, d) && mangle::var_has_tags(self.ast, d) {
            return Err(Reason::KnownDivergence);
        }
        match self.compiler.family {
            Family::Clang => Ok(Spelling::Common),
            Family::Gnu => gnu::derives(self.gnu(), self.compiler.version, d),
        }
    }

    fn is_gnu(&self) -> bool {
        self.compiler.family == Family::Gnu
    }

    /// What the names of g++ are judged with.
    fn gnu(&self) -> gnu::Unit<'_> {
        gnu::Unit {
            ast: self.ast,
            emit: &self.emit,
            apart: &self.apart_closures,
            marks: &self.marks,
            placed: &self.placed,
            anon: self.gnu_names.as_deref(),
        }
    }

    /// Refuses the g++ answer for `d` when an attribute may decide whether it
    /// has the symbol: clang's `internal_linkage` is none to g++.
    fn unattributed(&self, d: DeclId) -> Result<(), Reason> {
        if self.is_gnu() && gnu::is_attributed(self.gnu(), d) {
            return Err(Reason::NotModelled);
        }
        Ok(())
    }

    fn declaration(&mut self, d: DeclId) {
        let ast = self.ast;
        let kind = ast.decls.get(d).kind();
        if kind == DeclKind::LifetimeExtendedTemporary {
            if let Some(t) = ast.decls.lifetime_extended(d) {
                let of = ast.first(t.extending);
                let state = self.variable_state(of);
                let role = Role::ReferenceTemporary { index: t.mangling_index };
                self.uncomputed(Subject::Decl(of), role, state);
            }
            return;
        }
        if ast.first(d) != d {
            return;
        }
        match kind {
            DeclKind::TemplateParamObject => {
                self.uncomputed(Subject::Decl(d), Role::TemplateParameterObject, Ok(()));
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization => self.variable(d),
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => self.class(d),
            DeclKind::CXXDeductionGuide => {}
            k if k.is_function() => self.function(d),
            _ => {}
        }
    }

    // ---- functions -----------------------------------------------------

    fn function_state(&self, d: DeclId) -> Result<(), Reason> {
        match self.emit.function(d) {
            Emission::NoSymbol(NoSymbol::Dependent) => Err(Reason::Dependent),
            Emission::NoSymbol(_) => Err(Reason::NoSymbol),
            Emission::Unknown(_) => Err(Reason::NotComputed),
            _ => Ok(()),
        }
    }

    fn function(&mut self, d: DeclId) {
        let ast = self.ast;
        let subject = Subject::Decl(d);
        let state = self.function_state(d);
        let is_virtual =
            ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|f| f.spec.is_virtual()));
        let variants: &[Structor] = match ast.decls.get(d).kind() {
            DeclKind::CXXDestructor if is_virtual => {
                &[Structor::Deleting, Structor::Complete, Structor::Base]
            }
            DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                &[Structor::Complete, Structor::Base]
            }
            _ => &[],
        };
        if variants.is_empty() {
            self.row(subject, Role::Declaration, state, |u| {
                let spelling = u.agrees(d)?;
                u.own_name(d, spelling, |ast, anon| mangle::mangle_decl(ast, anon, d))
            });
        } else {
            for &v in variants {
                self.row(subject, Role::StructorVariant(v), state, |u| u.structor_variant(d, v));
            }
            self.row(subject, Role::StructorComdat, state, |u| u.structor_comdat(d));
        }
        if is_virtual {
            self.uncomputed(subject, Role::Thunk { slot: None }, state);
        }
    }

    /// The bits of the class structor `d` belongs to.
    fn class_of(&self, d: DeclId) -> Option<DefinitionBits> {
        let ast = self.ast;
        Some(ast.decls.record(ast.definition(ast.decls.get(d).ctx()?)?)?.defn)
    }

    fn structor_variant(&mut self, d: DeclId, v: Structor) -> Result<SymbolName, Reason> {
        // No object of an abstract class is complete: clang has no `C1`,
        // g++ makes one all the same.
        if !self.is_gnu()
            && v == Structor::Complete
            && self.ast.decls.get(d).kind() == DeclKind::CXXConstructor
            && self.class_of(d).is_some_and(|c| c.contains(DefinitionBits::ABSTRACT))
        {
            return Err(Reason::NoSymbol);
        }
        let spelling = self.agrees(d)?;
        self.own_name(d, spelling, |ast, anon| mangle::mangle_structor(ast, anon, d, v))
    }

    /// The comdat of the variants of `d`, as code generation decides it
    /// (`set_def_linkage`): of a `weak` or `weak_odr` definition in a class
    /// without virtual bases. g++ gives one to each comdat definition.
    fn structor_comdat(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        let ast = self.ast;
        self.unattributed(d)?;
        match self.class_of(d) {
            None => return Err(Reason::NotComputed),
            Some(c) if c.contains(DefinitionBits::HAS_VIRTUAL_BASES) => {
                return Err(Reason::NoSymbol);
            }
            Some(_) => {}
        }
        let def = ast
            .redecls_of(d)
            .find(|&r| ast.decls.function(r).is_some_and(|f| f.body.is_some()))
            .unwrap_or(d);
        let has = match self.emit.function(d) {
            Emission::Elsewhere(_) => false,
            _ => match self.emit.definition(def) {
                Emission::Always(Always::WeakOdr | Always::Weak) => true,
                Emission::OnUse(_) => {
                    !mangle::is_internal_symbol(ast, d) && (self.is_gnu() || ast.is_weak_decl(d))
                }
                _ => false,
            },
        };
        if !has {
            return Err(Reason::NoSymbol);
        }
        let spelling = self.agrees(d)?;
        self.derived_name(d, spelling, |ast, anon| mangle::mangle_structor_comdat(ast, anon, d))
    }

    // ---- variables -----------------------------------------------------

    fn variable_state(&self, d: DeclId) -> Result<(), Reason> {
        let ast = self.ast;
        let has = |f: DeclFlags| ast.redecls_of(d).any(|r| ast.decls.get(r).has(f));
        if self.emit.is_templated(d)
            || ast.redecls_of(d).all(|r| ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX))
        {
            return Err(Reason::Dependent);
        }
        if has(DeclFlags::INVALID)
            || ast.alias_definition(d).is_some()
            || ast.weakref_target(d).is_some()
        {
            return Err(Reason::NotComputed);
        }
        if ast.is_immediate_var(d) {
            return Err(Reason::NoSymbol);
        }
        // A variable of a function that is never emitted.
        match mangle::enclosing_function(ast, d) {
            Some(f) => self.function_state(f),
            None => Ok(()),
        }
    }

    fn variable(&mut self, d: DeclId) {
        let ast = self.ast;
        let subject = Subject::Decl(d);
        let Some(v) = ast.decls.var(d) else { return };
        if ast.is_function_local(d) && v.spec.storage() != VarStorage::Extern {
            if ast.is_static_local(d) {
                let state = self.variable_state(d);
                self.row(subject, Role::StaticLocal, state, |u| u.static_local(d));
                self.row(subject, Role::Guard, state, |u| u.static_local_guard(d));
            }
            return;
        }
        let state = self.variable_state(d);
        self.row(subject, Role::Declaration, state, |u| {
            let spelling = u.agrees(d)?;
            u.own_name(d, spelling, |ast, anon| mangle::mangle_decl(ast, anon, d))
        });
        if self.emit.var_is_inline(d)
            || self.emit.var_instantiation_linkage(d).is_some()
            || ast.is_weak_decl(d)
            || ast.is_selectany(d)
        {
            self.row(subject, Role::Guard, state, |u| u.variable_guard(d));
        }
        if v.spec.tls() == TlsKind::Dynamic {
            self.row(subject, Role::TlsWrapper, state, |u| u.tls_wrapper(d));
            self.row(subject, Role::TlsInit, state, |u| u.tls_init(d));
        }
    }

    /// Whether defined variable `d` is initialized or destroyed by code, as
    /// the front end recorded it; `None` when it did not.
    fn needs_init(&self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        let fact = ast.static_init_fact(d).filter(|_| ast.static_init_facts)?;
        match (fact.init, fact.destruction) {
            (StaticInit::NotEvaluated(_), _) | (_, None) => None,
            (StaticInit::Dynamic, _) => Some(true),
            // `no_destroy` drops the registration the fact speaks of.
            (_, Some(StaticDestruction::Registered)) => {
                ast.inherited_attr(d, AttrKind::NO_DESTROY).is_none().then_some(true)
            }
            _ => Some(false),
        }
    }

    /// [`Self::needs_init`] as the answer whether a symbol derived from `d`
    /// exists. The fact is clang's: which initializers fold is each family's
    /// own, so that g++ has none only for the forms of [`initializer`].
    fn exists(&self, d: DeclId, dynamic: Option<bool>) -> Result<(), Reason> {
        match dynamic {
            Some(true) => Ok(()),
            Some(false) if self.is_gnu() && !self.is_static_in_gnu(d) => Err(Reason::NotModelled),
            Some(false) => Err(Reason::NoSymbol),
            None => Err(Reason::NotComputed),
        }
    }

    /// Whether g++ is known to run no code for variable `d`.
    fn is_static_in_gnu(&self, d: DeclId) -> bool {
        let ast = self.ast;
        self.definition(d).is_some_and(|def| initializer::is_static(ast, d, def))
            && ast.decls.get(d).ty().is_some_and(|t| !ast.needs_destruction(t))
    }

    fn local_index(&self, d: DeclId) -> Result<u32, Reason> {
        self.locals.get(&d).copied().ok_or(Reason::NotComputed)
    }

    /// Refuses a static local whose name, or a closure type around it, every
    /// family is known to count otherwise than kiln does.
    fn counted_alike(&self, d: DeclId) -> Result<(), Reason> {
        let around = std::iter::successors(mangle::effective_ctx(self.ast, d), |&c| {
            mangle::effective_ctx(self.ast, c)
        });
        if self.apart_locals.contains(&d)
            || around.map(|c| self.ast.first(c)).any(|c| self.apart_closures.contains(&c))
        {
            return Err(Reason::KnownDivergence);
        }
        Ok(())
    }

    fn static_local(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        self.counted_alike(d)?;
        let spelling = self.agrees(d)?;
        let index = self.local_index(d)?;
        self.own_name(d, spelling, |ast, anon| mangle::mangle_static_local(ast, anon, d, index))
    }

    fn static_local_guard(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        self.counted_alike(d)?;
        self.exists(d, self.needs_init(d))?;
        self.unreferenced(d)?;
        let spelling = self.agrees(d)?;
        let index = self.local_index(d)?;
        self.derived_name(d, spelling, |ast, anon| mangle::mangle_guard(ast, anon, d, index))
    }

    /// Whether the family gives variable `d` internal linkage. g++ before 16
    /// does to an implicit instantiation of a constant variable template that
    /// is not `inline` (CWG 2387).
    fn is_internal_variable(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let member = mangle::effective_ctx(ast, d).is_some_and(|c| {
            !matches!(
                ast.decls.get(c).kind(),
                DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::TranslationUnit
            )
        });
        let constant = ast.decls.get(d).ty().is_some_and(|t| {
            let q = ast.types.effective_quals(t);
            q.is_const() && !q.is_volatile()
        });
        mangle::is_internal_symbol(ast, d)
            || (self.is_gnu()
                && self.compiler.version < 16
                && !member
                && constant
                && !self.emit.var_is_inline(d)
                && self.emit.var_instantiation_linkage(d) == Some(VariableInstantiation::Implicit))
    }

    /// Refuses the guard and the TLS functions of a reference for g++. It
    /// names the guard after the temporary the reference is bound to
    /// (`_ZGV1r_`), the TLS functions after the reference (`_ZTW1r`); no test
    /// proves the latter yet.
    fn unreferenced(&self, d: DeclId) -> Result<(), Reason> {
        let ast = self.ast;
        if self.is_gnu() && ast.decls.get(d).ty().is_none_or(|t| ast.types.is_reference(t)) {
            return Err(Reason::NotModelled);
        }
        Ok(())
    }

    fn definition(&self, d: DeclId) -> Option<DeclId> {
        self.ast.redecls_of(d).find(|&r| self.ast.is_var_definition(r))
    }

    fn variable_guard(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        self.unattributed(d)?;
        if self.is_internal_variable(d) || self.definition(d).is_none() {
            return Err(Reason::NoSymbol);
        }
        if self.emit.elsewhere_reason(d).is_some() {
            return Err(Reason::NotComputed);
        }
        if self.is_gnu()
            && !self.emit.var_is_inline(d)
            && self.emit.var_instantiation_linkage(d).is_none()
        {
            // Of a `weak` or `selectany` variable.
            return Err(Reason::NotModelled);
        }
        self.exists(d, self.needs_init(d))?;
        self.unreferenced(d)?;
        if self.binding.contains(&self.ast.first(d)) {
            // Named after the temporary (`_ZGV1v_`), unlike that of a static
            // local.
            return Err(Reason::NotModelled);
        }
        let spelling = self.derives(d)?;
        self.derived_name(d, spelling, |ast, anon| mangle::mangle_guard(ast, anon, d, 0))
    }

    /// Whether `thread_local` variable `d` is initialized or destroyed by
    /// code where it is defined, seen from this unit: a variable defined
    /// elsewhere is, unless its declaration rules it out.
    fn tls_dynamic(&self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        if ast.is_weak_decl(d) || ast.is_selectany(d) || self.emit.elsewhere_reason(d).is_some() {
            return None;
        }
        if self.definition(d).is_some() {
            return self.needs_init(d);
        }
        if self.emit.var_instantiation_linkage(d).is_some() {
            return None;
        }
        let constant = ast.redecls_of(d).any(|r| {
            ast.decls.var(r).is_some_and(|v| v.spec.is_constinit() || v.spec.is_constexpr())
        });
        let destroyed = ast.inherited_attr(d, AttrKind::NO_DESTROY).is_none()
            && ast.decls.get(d).ty().is_some_and(|t| ast.needs_destruction(t));
        Some(!constant || destroyed)
    }

    fn tls_name(&mut self, d: DeclId, prefix: &str) -> Result<SymbolName, Reason> {
        self.unreferenced(d)?;
        let spelling = self.derives(d)?;
        self.derived_name(d, spelling, |ast, anon| {
            mangle::mangle_thread_local(ast, anon, d, prefix)
        })
    }

    fn tls_wrapper(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        let dynamic = self.tls_dynamic(d);
        // clang exports the wrapper of each definition other units can
        // name, g++ only of one that needs it.
        let exported = !self.is_gnu()
            && self.definition(d).is_some_and(|r| {
                !self.emit.discardable_var(r) && !self.emit.owned_by_imported_unit(r)
            });
        if !exported {
            // A use before the instantiation of the initializer asks for
            // the wrapper, needed or not.
            let instantiated =
                self.emit.var_instantiation_linkage(d) == Some(VariableInstantiation::Implicit);
            self.exists(d, dynamic.filter(|&x| x || !instantiated))?;
        }
        self.tls_name(d, "_ZTW")
    }

    fn tls_init(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        self.unattributed(d)?;
        self.exists(d, self.tls_dynamic(d))?;
        // For a variable other units cannot name g++ makes no alias of the
        // unit's own initialization function.
        if self.is_gnu() && self.is_internal_variable(d) {
            return Err(Reason::NoSymbol);
        }
        self.tls_name(d, "_ZTH")
    }

    // ---- classes -------------------------------------------------------

    fn class(&mut self, d: DeclId) {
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
            self.uncomputed(subject, Role::Vtable, state);
        }
        if bits.contains(DefinitionBits::HAS_VIRTUAL_BASES) {
            self.uncomputed(subject, Role::Vtt, state);
            self.uncomputed(subject, Role::ConstructionVtable { base_path: None }, state);
        }
        let ty = Subject::Type(ast.tag_type(d));
        self.uncomputed(ty, Role::Typeinfo, state);
        self.uncomputed(ty, Role::TypeinfoName, state);
    }
}

/// The variables whose initializer binds a reference, of the variable or of
/// a part of it, to a temporary that needs destruction. Sema need not have
/// declared the destructor of a temporary's class, so a class counts unless
/// its destructor is known to be trivial.
fn destroyed_temporaries(ast: &Ast) -> FxHashSet<DeclId> {
    let is_destroyed = |mut t: QualType| {
        while let Some(e) = ast.types.element(t).filter(|_| ast.types.is_array(t)) {
            t = e;
        }
        ast.types.as_record(t).is_some_and(|r| {
            let def = ast.definition(r).and_then(|d| ast.decls.record(d));
            def.is_none_or(|x| !x.defn.contains(DefinitionBits::TRIVIAL_DTOR))
        })
    };
    ast.decls
        .ids()
        .filter(|&t| ast.decls.get(t).kind() == DeclKind::LifetimeExtendedTemporary)
        .filter(|&t| ast.decls.get(t).ty().is_none_or(is_destroyed))
        .filter_map(|t| ast.decls.lifetime_extended(t))
        .map(|t| ast.first(t.extending))
        .collect()
}
