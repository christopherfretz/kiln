//! What code generation declared, defined and laid out for the entities of
//! a unit (`CodegenOptions::record_touched`, spec/codegen.md §11): the
//! differential of the outcome digest holds it against the digest's live
//! rows (docs/VALIDATION.md "Outcome differential").
//!
//! Every function, variable and alias of the module is created by one of
//! the methods here, which take what it is created for; a test of this
//! module holds the crate's sources to that. A recording changes nothing
//! that is emitted. What the module holds at the end and nothing accounts
//! for is in [`Touched::unaccounted`].

use std::collections::{BTreeMap, BTreeSet};

use kiln_abi::LayoutReads;
use kiln_ast::DeclId;
use kiln_ast::types::{ExcSpec, FuncProto};
use kiln_llvm::{AliasId, FuncId, GlobalId, IrResult, TypeId, Value};
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::module::Cg;

/// An entity, by its first declaration, and the function, variable or class
/// (its vtable) whose code first needed it, if one did.
pub type Needed = (DeclId, Option<DeclId>);

/// The entities of a unit that its module was made from, in declaration
/// order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    /// The functions with a symbol in the module: declared, defined, or
    /// replaced by another entity's. Thunks, clones and outlined parts
    /// count for their function.
    pub functions: Vec<Needed>,
    /// The variables with a symbol in the module, a guard, a thread-local
    /// wrapper or an extended temporary; template parameter objects too.
    pub variables: Vec<Needed>,
    /// The classes whose vtable was requested: the object, or the layout
    /// alone (a virtual call reads its slot's index there).
    pub vtables: Vec<DeclId>,
    /// The classes whose layout was read, those inside another one too.
    pub layouts: Vec<Needed>,
    /// How many symbols were created for no entity of the unit, by kind.
    pub own: BTreeMap<Own, usize>,
    /// The symbols of the module that were created without a record. Never
    /// any, unless a creation goes past this module.
    pub unaccounted: Vec<String>,
    /// The declarations whose exception specification was read while it
    /// was still deferred ([`ExcSpec::Deferred`]).
    pub deferred_specs: Vec<DeclId>,
    /// Members that assigned first-use numbers without a numbering step.
    pub unplaced_numbers: Vec<DeclId>,
    /// Early reservations that assigned at least one new number.
    pub numbered_early: usize,
}

/// The symbols that are no entity of the unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Own {
    /// A function or an object of the C++ runtime or the C library.
    Runtime,
    /// A library function that a builtin's call becomes.
    LibraryBuiltin,
    /// An LLVM intrinsic.
    Intrinsic,
    /// A vtable, a VTT or a construction vtable. The class of the first is
    /// in [`Touched::vtables`].
    Vtable,
    /// A `type_info` object or its name.
    TypeInformation,
    /// A string literal or another constant without a name.
    Constant,
    /// The object of a template parameter of class type.
    TemplateParameterObject,
    /// Code that runs before `main` or at exit, and its guard.
    Startup,
    /// The initializer of a named module.
    ModuleInitializer,
    /// The resolver of a multiversioned function.
    Resolver,
    /// The list `llvm.used` and its like.
    SymbolList,
    /// A sanitizer's handler or its data.
    Sanitizer,
    /// The data of `annotate` attributes.
    Annotation,
    /// Coverage and profile data.
    Coverage,
    /// The unit's description for the linker.
    LinkTimeMetadata,
}

/// What a symbol is created for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Symbol {
    Function(DeclId),
    Variable(DeclId),
    Own(Own),
}

/// A running recording.
#[derive(Debug)]
pub(crate) struct Recorder {
    functions: FxHashMap<DeclId, Option<DeclId>>,
    variables: FxHashMap<DeclId, Option<DeclId>>,
    own: BTreeMap<Own, usize>,
    known: FxHashSet<Value>,
    deferred_specs: std::cell::RefCell<BTreeSet<DeclId>>,
    pub(crate) unplaced_numbers: Vec<DeclId>,
    pub(crate) numbered_early: usize,
    layouts: LayoutReads,
}

impl Recorder {
    /// `layouts` runs since before the first constant was folded.
    pub(crate) fn new(layouts: LayoutReads) -> Self {
        Self {
            functions: FxHashMap::default(),
            variables: FxHashMap::default(),
            own: BTreeMap::new(),
            known: FxHashSet::default(),
            deferred_specs: std::cell::RefCell::default(),
            unplaced_numbers: Vec::new(),
            numbered_early: 0,
            layouts,
        }
    }

    fn note(&mut self, of: Symbol, v: Value) {
        let reader = LayoutReads::reader();
        self.known.insert(v);
        match of {
            Symbol::Function(d) => {
                self.functions.entry(d).or_insert(reader);
            }
            Symbol::Variable(d) => {
                self.variables.entry(d).or_insert(reader);
            }
            Symbol::Own(kind) => *self.own.entry(kind).or_default() += 1,
        }
    }
}

fn sorted<T: Ord>(all: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut all: Vec<T> = all.into_iter().collect();
    all.sort_unstable();
    all
}

impl Cg<'_> {
    fn note(&mut self, of: Symbol, v: Value) {
        if let Some(r) = &mut self.touched {
            r.note(of, v);
        }
    }

    /// Runs `emit`, which makes the code of function `d`, the definition
    /// or the start-up code of variable `d`, or the vtable of class `d`:
    /// what is touched meanwhile is for `d`.
    pub(crate) fn code_of<T>(&mut self, d: DeclId, emit: impl FnOnce(&mut Self) -> T) -> T {
        let set =
            |cg: &Self, reader| cg.touched.as_ref().and_then(|r| r.layouts.set_reader(reader));
        let outer = set(self, Some(self.ast.first(d)));
        let r = emit(self);
        set(self, outer);
        r
    }

    /// What a helper split off the function being emitted belongs to.
    pub(crate) fn current_symbol(&self) -> Symbol {
        match LayoutReads::reader() {
            Some(d) if self.ast.decls.function(d).is_some() => Symbol::Function(d),
            _ => Symbol::Own(Own::Startup),
        }
    }

    /// The exception specification of `p`, as every signature reads it.
    pub(crate) fn exc_spec(&self, p: &FuncProto) -> ExcSpec {
        let spec = self.ast.types.exc_spec(p);
        if let (Some(r), ExcSpec::Deferred(d)) = (&self.touched, spec) {
            r.deferred_specs.borrow_mut().insert(self.ast.first(d));
        }
        spec
    }

    /// Ends the recording, at the end of the module.
    pub(crate) fn take_touched(&mut self) -> Option<Touched> {
        let r = *self.touched.take()?;
        let Recorder {
            mut functions,
            mut variables,
            mut own,
            known,
            deferred_specs,
            layouts,
            unplaced_numbers,
            numbered_early,
        } = r;
        // An entity whose symbol another one had created first is only in
        // these.
        for d in self.fns.keys().copied().chain(self.sfns.keys().map(|&(d, _)| d)) {
            functions.entry(d).or_default();
        }
        for &d in self.gvars.keys().chain(self.static_locals.keys()) {
            variables.entry(d).or_default();
        }
        self.folds.note_decided(|d| variables.contains_key(&d));
        let vtables: BTreeSet<DeclId> =
            self.vtables.keys().copied().chain(self.vts.requested()).collect();
        let mut unaccounted = Vec::new();
        for (f, func) in self.m.functions() {
            if known.contains(&Value::func(f)) {
                continue;
            }
            // Declared by the module's builder. The prefix is LLVM's.
            if func.name().starts_with("llvm.") {
                *own.entry(Own::Intrinsic).or_default() += 1;
            } else {
                unaccounted.push(func.name().to_owned());
            }
        }
        let globals = self.m.global_ids().filter(|&g| !known.contains(&Value::global(g)));
        unaccounted.extend(globals.map(|g| self.m.global(g).name().to_owned()));
        let aliases = self.m.alias_ids().filter(|&a| !known.contains(&Value::alias(a)));
        unaccounted.extend(aliases.map(|a| self.m.alias(a).name().to_owned()));
        Some(Touched {
            unplaced_numbers,
            numbered_early,
            functions: sorted(functions),
            variables: sorted(variables),
            vtables: vtables.into_iter().collect(),
            layouts: layouts.finish(),
            own,
            unaccounted,
            deferred_specs: deferred_specs.into_inner().into_iter().collect(),
        })
    }

    pub(crate) fn add_function(&mut self, of: Symbol, name: &str, ty: TypeId) -> IrResult<FuncId> {
        if let Symbol::Function(d) = of {
            self.check_skipped(self.ast.first(d));
        }
        let f = self.m.add_function(name, ty)?;
        self.note(of, Value::func(f));
        Ok(f)
    }

    pub(crate) fn add_function_unless_held(
        &mut self,
        of: Symbol,
        name: &str,
        ty: TypeId,
    ) -> IrResult<Result<FuncId, Value>> {
        if let Symbol::Function(d) = of {
            self.check_skipped(self.ast.first(d));
        }
        let f = self.m.add_function_unless_held(name, ty)?;
        if let Ok(f) = f {
            self.note(of, Value::func(f));
        }
        Ok(f)
    }

    pub(crate) fn add_forwarding_function(
        &mut self,
        of: Symbol,
        ty: TypeId,
        to: Value,
    ) -> IrResult<FuncId> {
        if let Symbol::Function(d) = of {
            self.check_skipped(self.ast.first(d));
        }
        let f = self.m.add_forwarding_function(ty, to)?;
        self.note(of, Value::func(f));
        Ok(f)
    }

    pub(crate) fn add_global(&mut self, of: Symbol, name: &str, ty: TypeId) -> GlobalId {
        let g = self.m.add_global(name, ty);
        self.note(of, Value::global(g));
        g
    }

    pub(crate) fn add_global_unless_held(
        &mut self,
        of: Symbol,
        name: &str,
        ty: TypeId,
    ) -> Result<GlobalId, Value> {
        let g = self.m.add_global_unless_held(name, ty)?;
        self.note(of, Value::global(g));
        Ok(g)
    }

    pub(crate) fn add_forwarding_global(&mut self, of: Symbol, ty: TypeId, to: Value) -> GlobalId {
        let g = self.m.add_forwarding_global(ty, to);
        self.note(of, Value::global(g));
        g
    }

    pub(crate) fn add_alias(
        &mut self,
        of: Symbol,
        name: &str,
        ty: TypeId,
        aliasee: Value,
    ) -> IrResult<AliasId> {
        let a = self.m.add_alias(name, ty, aliasee)?;
        self.note(of, Value::alias(a));
        Ok(a)
    }

    pub(crate) fn replace_function_with_alias(
        &mut self,
        of: Symbol,
        old: FuncId,
        ty: TypeId,
        aliasee: Value,
    ) -> IrResult<AliasId> {
        let a = self.m.replace_function_with_alias(old, ty, aliasee)?;
        self.note(of, Value::alias(a));
        Ok(a)
    }

    pub(crate) fn replace_function_with_ifunc(
        &mut self,
        of: Symbol,
        old: FuncId,
        ty: TypeId,
        resolver: Value,
    ) -> IrResult<AliasId> {
        let a = self.m.replace_function_with_ifunc(old, ty, resolver)?;
        self.note(of, Value::alias(a));
        Ok(a)
    }

    pub(crate) fn replace_global_with_alias(
        &mut self,
        of: Symbol,
        old: GlobalId,
        ty: TypeId,
        aliasee: Value,
    ) -> IrResult<AliasId> {
        let a = self.m.replace_global_with_alias(old, ty, aliasee)?;
        self.note(of, Value::alias(a));
        Ok(a)
    }

    pub(crate) fn replace_global_with_function(
        &mut self,
        of: Symbol,
        old: GlobalId,
        ty: TypeId,
    ) -> IrResult<FuncId> {
        let f = self.m.replace_global_with_function(old, ty)?;
        self.note(of, Value::func(f));
        Ok(f)
    }

    pub(crate) fn replace_function_with_global(
        &mut self,
        of: Symbol,
        old: FuncId,
        ty: TypeId,
    ) -> IrResult<GlobalId> {
        let g = self.m.replace_function_with_global(old, ty)?;
        self.note(of, Value::global(g));
        Ok(g)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The sources of this crate but this file, without line comments.
    fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                sources(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") && !p.ends_with("touched.rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                let code: Vec<&str> =
                    text.lines().map(|l| l.split("//").next().unwrap_or_default()).collect();
                // A call can be broken over lines.
                let code: String = code.join("\n").split_whitespace().collect();
                out.push((p.display().to_string(), code));
            }
        }
    }

    /// No creation of a symbol, no read of an exception specification and
    /// no request for a vtable goes past the recording.
    #[test]
    fn nothing_goes_past_the_recording() {
        let mut all = Vec::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        assert!(all.len() > 50, "{}", all.len());
        for (file, code) in &all {
            for call in [
                ".m.add_function(",
                ".m.add_function_unless_held(",
                ".m.add_forwarding_function(",
                ".m.get_or_insert_function(",
                ".m.add_global(",
                ".m.add_global_unless_held(",
                ".m.add_forwarding_global(",
                ".m.add_alias(",
                ".m.add_ifunc(",
                ".m.replace_function_with_alias(",
                ".m.replace_function_with_ifunc(",
                ".m.replace_function_with_global(",
                ".m.replace_global_with_alias(",
                ".m.replace_global_with_function(",
                "with_cache(",
                "\"_ZTV\"",
            ] {
                // `vtable_global` alone makes the vtable of a class. The
                // link metadata tells one by its name.
                let named = ["src/vtable.rs", "src/mason_defs.rs"];
                let allowed = call == "\"_ZTV\"" && named.iter().any(|f| file.ends_with(f));
                assert_eq!(code.matches(call).count(), usize::from(allowed), "{file}: {call}");
            }
            let noted = code.matches("self.exc_spec(").count();
            assert_eq!(code.matches(".exc_spec(").count(), noted, "{file}: exc_spec");
            // The metadata for a later link lists the layouts that the
            // others already asked for.
            let stored = !file.ends_with("src/mason_meta.rs") && code.contains("ast.layouts");
            assert!(!stored, "{file}: ast.layouts");
        }
    }
}
