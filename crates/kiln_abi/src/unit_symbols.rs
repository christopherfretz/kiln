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
mod descriptors;
mod gnu;
mod gnu_attributes;
mod gnu_closures;
mod gnu_initializers;
mod gnu_templates;
mod holders;
mod locals;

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
    /// A `static` or `thread_local` variable of a function, or the constant
    /// a compiler may keep for an automatic `const` array or class object
    /// (`z.0` from g++, `_ZZ1fvE1z` from clang with
    /// `-fmerge-all-constants`).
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

/// Whether `symbol` belongs to a unit as a whole or to the compiler's
/// runtime, not to a declaration or type: [`unit_symbols`] has no row for
/// it (spec/abi.md "Unit symbols" lists the patterns).
#[must_use]
pub fn is_the_units_own(symbol: &[u8]) -> bool {
    const PREFIXES: [&str; 6] = [
        "_GLOBAL__",
        "_Z41__static_initialization_and_destruction_",
        "__dtor_",
        "__tcf",
        "_ZGIW",
        "DW.ref.",
    ];
    let Ok(s) = std::str::from_utf8(symbol) else { return false };
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let numbered = |prefix: &str| s.strip_prefix(prefix).is_some_and(number);
    let counted = |name: &str| {
        s.strip_prefix(name)
            .is_some_and(|r| r.is_empty() || r.strip_prefix('.').is_some_and(number))
    };
    // The initializer of a module unit (`_ZGIW3foo`) and its flag, which g++
    // names as a local of it (`_ZZ9_ZGIW3fooE9__in_chrg`) and clang with a
    // suffix (`_ZGIW3foo__in_chrg`).
    let module_flag = || {
        let r = s.strip_prefix("_ZZ")?.strip_suffix("E9__in_chrg")?;
        let of = r.trim_start_matches(|c: char| c.is_ascii_digit());
        let length = r.strip_suffix(of)?.parse::<usize>().ok()?;
        Some(of.starts_with("_ZGIW") && of.len() == length)
    };
    PREFIXES.iter().any(|p| s.starts_with(p))
        || module_flag() == Some(true)
        || matches!(s, "__tls_init" | "__tls_guard" | "__clang_call_terminate")
        || ["__cxx_global_var_init", "__cxx_global_array_dtor", ".compoundliteral"]
            .into_iter()
            .any(counted)
        || ["GCC_except_table", "CSWTCH.", "._anon_"].into_iter().any(numbered)
        || s.strip_prefix("C.")
            .and_then(|r| r.split_once('.'))
            .is_some_and(|(a, b)| number(a) && number(b))
}

/// The symbols `compiler` emits for the finished unit `ast`, in the order
/// of the declarations they belong to, then those of the types that are not
/// classes (spec/abi.md "Unit symbols").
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
        locals: FxHashMap::default(),
        apart_locals: FxHashSet::default(),
        apart_closures: FxHashSet::default(),
        extending: FxHashSet::default(),
        out: Vec::new(),
    };
    if compiler.is_modelled() {
        if compiler.family == Family::Clang {
            unit.anon = unit.anon.with_settled_ids(closures::settled_ids(ast, &emit));
        }
        let shared = locals::shared_numbers(ast, &emit);
        let mut apart = locals::redeclared_tags(ast);
        unit.apart_closures = closures::beside_requirements(ast);
        if compiler.family == Family::Clang {
            apart.extend(closures::counted_apart(ast));
        } else {
            let v = compiler.version;
            let closures = gnu_closures::numbers(ast, &emit, v, &unit.apart_closures);
            unit.anon = unit.anon.with_gnu_qualifiers().with_gnu_names(v, closures.numbers);
            apart.extend(closures.beside_static);
            unit.extending = gnu_initializers::extending(ast);
        }
        apart.extend(&unit.apart_closures);
        unit.apart_locals = locals::beside_anonymous_unions(ast);
        unit.locals = locals::settled_indices(ast, &emit);
        unit.locals.retain(|d, _| !shared.contains(d));
        unit.anon = unit.anon.with_doubts(shared, apart);
    }
    for d in ast.decls.ids() {
        unit.declaration(d);
    }
    for t in descriptors::asked_for(ast, compiler.family == Family::Gnu) {
        unit.type_descriptor(t, Ok(()));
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
    /// The settled discriminator indices of static locals.
    locals: FxHashMap<DeclId, u32>,
    /// The static locals every family counts otherwise than kiln does.
    apart_locals: FxHashSet<DeclId>,
    /// The closure types a family may number otherwise than kiln does.
    apart_closures: FxHashSet<DeclId>,
    /// The variables that extend the lifetime of a temporary, for g++.
    extending: FxHashSet<DeclId>,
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
        spell: impl Fn(&Ast, &mut AnonIds) -> String,
    ) -> Result<SymbolName, Reason> {
        let literals = self.anon.reflection_literals();
        let name = spell(self.ast, &mut self.anon);
        let unmangleable = !self.anon.take_unmangleable().is_empty();
        let unlaid = !self.anon.take_unlaid_member_pointers().is_empty();
        let (unsettled, diverges) = self.anon.take_doubts();
        let ordered = self.anon.take_order_dependent_ids() || unsettled;
        if unmangleable {
            return Err(Reason::Unmangleable);
        }
        // `L_Z` starts the name of an entity in an expression or argument.
        if diverges || (name.contains("L_Z") && names_anonymous_member(self.ast, spell)) {
            return Err(Reason::KnownDivergence);
        }
        if unlaid || ordered || name.is_empty() || self.anon.reflection_literals() != literals {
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
        self.spelled(spell)
    }

    /// [`Self::spelled`] for a symbol derived from `d`'s name. The
    /// compilers derive it from the mangled name whatever the label is,
    /// kiln from the label.
    fn derived_name(
        &mut self,
        d: DeclId,
        spell: impl Fn(&Ast, &mut AnonIds) -> String,
    ) -> Result<SymbolName, Reason> {
        if mangle::asm_label_bytes(self.ast, d).is_some() {
            return Err(Reason::KnownDivergence);
        }
        self.spelled(spell)
    }

    /// Whether the family names `d` as kiln does.
    fn agrees(&self, d: DeclId) -> Result<(), Reason> {
        match self.compiler.family {
            Family::Clang if self.is_inherited_without_symbol(d) => Err(Reason::KnownDivergence),
            Family::Clang => Ok(()),
            Family::Gnu => gnu::agrees(self.ast, self.compiler.version, &self.anon, d),
        }
    }

    /// Whether `d` is an inherited constructor that clang does not call by a
    /// name of its own.
    ///
    /// One declared with `...`: clang calls the base's constructor in place,
    /// so `_ZN1DCI21BEiz` is no symbol for `struct D : B { using B::B; };`
    /// with `B(int, ...)`. (The constructor of a virtual base is the
    /// exception: a class derived from `D` calls `_ZN1DCI21VEiz`, which this
    /// refuses too.)
    ///
    /// Or one without a parameter, which is a specialization of a template,
    /// a default constructor not being inherited (`D(D&&) = default;` beside
    /// `using B::B;` with `template <class... T> B(T...)`): clang declares a
    /// default constructor (`_ZN1DC2Ev`), kiln uses the inherited one
    /// (`_ZN1DCI21BIJEEEDpT_`).
    fn is_inherited_without_symbol(&self, d: DeclId) -> bool {
        let ast = self.ast;
        ast.decls.inherited_ctor(d).is_some()
            && ast
                .decls
                .get(d)
                .ty()
                .and_then(|t| ast.types.proto(t))
                .is_some_and(|p| p.variadic() || p.num_params() == 0)
    }

    /// Whether the family derives the names of the guard and the TLS
    /// functions of non-local variable `d` as kiln does. Kiln derives those
    /// of a variable with C language linkage from the plain name, the
    /// compilers with its abi tags.
    fn derives(&self, d: DeclId) -> Result<(), Reason> {
        if mangle::is_extern_c(self.ast, d) && mangle::var_has_tags(self.ast, d) {
            return Err(Reason::KnownDivergence);
        }
        match self.compiler.family {
            Family::Clang => Ok(()),
            Family::Gnu => gnu::derives(self.ast, self.compiler.version, &self.anon, d),
        }
    }

    fn is_gnu(&self) -> bool {
        self.compiler.family == Family::Gnu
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
                u.agrees(d)?;
                u.own_name(d, |ast, anon| mangle::mangle_decl(ast, anon, d))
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
        self.agrees(d)?;
        self.own_name(d, |ast, anon| mangle::mangle_structor(ast, anon, d, v))
    }

    /// The comdat of the variants of `d`, as code generation decides it
    /// (`set_def_linkage`): of a `weak` or `weak_odr` definition in a class
    /// without virtual bases. g++ gives one to each comdat definition.
    fn structor_comdat(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        let ast = self.ast;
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
                    !self.is_internal(d)? && (self.is_gnu() || ast.is_weak_decl(d))
                }
                _ => false,
            },
        };
        if !has {
            return Err(Reason::NoSymbol);
        }
        self.agrees(d)?;
        self.derived_name(d, |ast, anon| mangle::mangle_structor_comdat(ast, anon, d))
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
            } else if self.may_be_kept_constant(d) {
                let state = self.variable_state(d);
                self.uncomputed(subject, Role::StaticLocal, state);
            }
            return;
        }
        let state = self.variable_state(d);
        self.row(subject, Role::Declaration, state, |u| {
            u.defined_alike(d)?;
            u.agrees(d)?;
            u.own_name(d, |ast, anon| mangle::mangle_decl(ast, anon, d))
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

    /// Whether a compiler may keep the value of automatic variable `d` in a
    /// constant with a symbol: that of a `const` array or class object with
    /// an initializer.
    fn may_be_kept_constant(&self, d: DeclId) -> bool {
        let (ast, types) = (self.ast, &self.ast.types);
        let n = ast.decls.get(d);
        n.kind() == DeclKind::Var
            && ast.decls.var(d).is_some_and(|v| v.init.is_some())
            && n.ty().is_some_and(|t| {
                (types.is_array(t) || types.as_record(t).is_some())
                    && types.effective_quals(t).is_const()
            })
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

    /// [`Self::needs_init`] as the answer whether a symbol exists. Which
    /// initializers fold is each family's own: that nothing is run is
    /// clang's answer only.
    fn exists(&self, dynamic: Option<bool>) -> Result<(), Reason> {
        match dynamic {
            Some(true) => Ok(()),
            Some(false) if self.is_gnu() => Err(Reason::NotModelled),
            Some(false) => Err(Reason::NoSymbol),
            None => Err(Reason::NotComputed),
        }
    }

    /// Refuses for g++ the symbols that go with the initialization of
    /// defined variable `d`, unless g++ is known to have them under the
    /// names kiln spells.
    fn initialized_alike(&self, d: DeclId) -> Result<(), Reason> {
        if self.is_gnu() && (self.extending.contains(&d) || !gnu_initializers::runs(self.ast, d)) {
            return Err(Reason::NotModelled);
        }
        Ok(())
    }

    /// Refuses for g++ the symbols of a variable that is defined here, but
    /// not by g++.
    fn defined_alike(&self, d: DeclId) -> Result<(), Reason> {
        if self.is_gnu()
            && self.definition(d).is_some()
            && gnu_templates::is_first_declared_extern(self.ast, d)
        {
            return Err(Reason::NotModelled);
        }
        Ok(())
    }

    /// Refuses for g++ the guard and the TLS initialization function of a
    /// specialization of a `const` variable template, which only some
    /// versions define.
    fn guarded_alike(&self, d: DeclId) -> Result<(), Reason> {
        if self.is_gnu() && gnu_templates::is_of_constant_template(self.ast, d) {
            return Err(Reason::NotModelled);
        }
        Ok(())
    }

    /// Whether `d` is internal to the unit. Refuses for g++ what is internal
    /// only for a type it depends on, its own or a template argument: g++
    /// shares a specialization over the closure type of a variable other
    /// units can name.
    fn is_internal(&self, d: DeclId) -> Result<bool, Reason> {
        let ast = self.ast;
        if !mangle::is_internal_symbol(ast, d) {
            return Ok(false);
        }
        let by_declaration = ast.internal_by_storage(d)
            || mangle::in_anon_ns(ast, d)
            || ast
                .spec_info(d)
                .is_some_and(|(_, s)| mangle::template_pattern_is_internal(ast, s.template));
        if self.is_gnu() && !by_declaration {
            return Err(Reason::NotModelled);
        }
        Ok(true)
    }

    fn local_index(&self, d: DeclId) -> Result<u32, Reason> {
        self.agrees(d)?;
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
        let index = self.local_index(d)?;
        self.own_name(d, |ast, anon| mangle::mangle_static_local(ast, anon, d, index))
    }

    fn static_local_guard(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        self.counted_alike(d)?;
        self.exists(self.needs_init(d))?;
        self.initialized_alike(d)?;
        let index = self.local_index(d)?;
        self.derived_name(d, |ast, anon| mangle::mangle_guard(ast, anon, d, index))
    }

    fn definition(&self, d: DeclId) -> Option<DeclId> {
        self.ast.redecls_of(d).find(|&r| self.ast.is_var_definition(r))
    }

    fn variable_guard(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        if self.definition(d).is_none() || self.is_internal(d)? {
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
        self.exists(self.needs_init(d))?;
        self.defined_alike(d)?;
        self.guarded_alike(d)?;
        self.initialized_alike(d)?;
        self.derives(d)?;
        self.derived_name(d, |ast, anon| mangle::mangle_guard(ast, anon, d, 0))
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
        if self.definition(d).is_some() {
            self.defined_alike(d)?;
            self.initialized_alike(d)?;
        }
        self.derives(d)?;
        self.derived_name(d, |ast, anon| mangle::mangle_thread_local(ast, anon, d, prefix))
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
            self.exists(dynamic.filter(|&x| x || !instantiated))?;
        }
        self.tls_name(d, "_ZTW")
    }

    fn tls_init(&mut self, d: DeclId) -> Result<SymbolName, Reason> {
        self.exists(self.tls_dynamic(d))?;
        // Refuses where g++ initializes the variable without a symbol.
        self.is_internal(d)?;
        self.guarded_alike(d)?;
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
        self.type_descriptor(ast.tag_type(d), state);
    }

    fn type_descriptor(&mut self, t: QualType, state: Result<(), Reason>) {
        self.uncomputed(Subject::Type(t), Role::Typeinfo, state);
        self.uncomputed(Subject::Type(t), Role::TypeinfoName, state);
    }
}
