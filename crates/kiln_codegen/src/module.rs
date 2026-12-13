//! Module-level emission (spec/codegen.md §2): the declaration maps,
//! `EmitGlobal`/`EmitDeferred` ordering, linkage, attributes, globals,
//! string literals and the module trailer.

use kiln_abi::call::{ArgKind, CallInfo, classify_call};
use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_abi::irtype::{IrType, IrTypes, record_kind_prefix};
use kiln_abi::mangle;
use kiln_abi::{Arch, Target};
use kiln_ast::decl::{
    ConstexprKind, DeclFlags, DeclKind, DefinitionBits, TemplLinkKind, VarStorage,
};
use kiln_ast::decl::{FriendKind, FriendTarget};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{BuiltinType, CallConv, ParamAbi, PrintOptions, TypeView, print_type};
use kiln_ast::{Ast, DeclId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_llvm::{
    Attr, AttrKind, AttrSetId, ComdatKind, FuncId, GlobalId, Linkage, Module, TypeId as LTy,
    UnnamedAddr, UwTableKind, Value, Visibility,
};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, Span};

use crate::fir::{Op, V};
use crate::fold::Folds;
use crate::func::Fx;
use crate::{CodeModel, CodegenError, CodegenOptions, RelocModel, StackProtector, UnwindTables};

/// Result of an emission step.
pub(crate) type R<T> = Result<T, CodegenError>;

/// An error at `loc`.
pub(crate) fn err<T>(loc: Option<Loc>, msg: impl Into<String>) -> R<T> {
    Err(CodegenError { loc, msg: msg.into() })
}

/// The error for a constant holding a consteval-only value (a non-null
/// reflection, a pointer to an immediate function or into an immediate
/// object) reaching emission: sema keeps every one of them out of
/// run-time code ([expr.const.const]/3, [expr.const.imm]/3; P4101R1), so
/// this is an internal error, never a silent miscompile or a reference to
/// a missing symbol (spec/codegen.md "Run-time reflections").
pub(crate) fn consteval_only_error(loc: Option<Loc>) -> CodegenError {
    CodegenError {
        loc,
        msg: "internal error: a consteval-only value (a reflection or a pointer to an \
              immediate function or object) reached code generation"
            .into(),
    }
}

/// The lowered signature of a function type (clang `CGFunctionInfo` plus
/// the IR function type).
#[derive(Clone, Debug)]
pub(crate) struct Sig {
    /// ABI classification.
    pub info: CallInfo,
    /// The IR function type.
    pub fn_ty: LTy,
    /// The source return type.
    pub ret: QualType,
    /// The source parameter types.
    pub params: Vec<QualType>,
    /// The prototype is `noexcept`.
    pub nothrow: bool,
    /// The class of `*this` for an implicit object parameter, passed
    /// after the `sret` pointer and before `info.args` (clang's
    /// `arrangeCXXMethodType` prepends it; it is classified with the
    /// parameters but kept out of `info.args`/`params`).
    pub this: Option<DeclId>,
    /// A VTT parameter follows `this` (clang `ItaniumCXXABI::
    /// buildStructorSignature` for base-object structors of classes with
    /// virtual bases).
    pub vtt: bool,
    /// The function type's calling convention (WP-808).
    pub cc: CallConv,
    /// x86 `no_caller_saved_registers` on the function type (WP-808).
    pub no_csr: bool,
    /// The `AArch64` SME bits of the function type (WP-1426;
    /// [`kiln_ast::types::sme`]).
    pub sme: u16,
    /// The Swift parameter ABI of each of `params`, up to the last one
    /// that is not ordinary (clang `ExtParameterInfo::getABI`; WP-1745).
    pub abis: Vec<ParamAbi>,
}

impl Sig {
    /// The LLVM calling convention of the function type (clang
    /// `ClangCallConvToLLVMCallConv`; WP-808).
    pub fn llvm_cc(&self) -> kiln_llvm::CallConv {
        use kiln_llvm::CallConv as L;
        match self.cc {
            CallConv::Default
            | CallConv::C
            | CallConv::SysV
            | CallConv::Aapcs
            | CallConv::AapcsVfp => L::C,
            CallConv::Win64 => L::WIN64,
            CallConv::RegCall => L::X86_REGCALL,
            CallConv::VectorCall => L::X86_VECTORCALL,
            CallConv::IntelOclBicc => L::INTEL_OCL_BI,
            CallConv::PreserveMost => L::PRESERVE_MOST,
            CallConv::PreserveAll => L::PRESERVE_ALL,
            CallConv::PreserveNone => L::PRESERVE_NONE,
            CallConv::AArch64VectorCall => L::AARCH64_VECTOR_PCS,
            CallConv::AArch64SveCall => L::AARCH64_SVE_VECTOR_PCS,
            CallConv::Swift => L::SWIFT,
            CallConv::SwiftAsync => L::SWIFT_TAIL,
        }
    }

    /// The return is `sret`.
    pub fn sret(&self) -> bool {
        matches!(self.info.ret.kind, ArgKind::Indirect { .. })
    }

    /// The return or some argument is passed by address (`sret`,
    /// `byval`, or a pointer to a temporary): clang
    /// `ConstructAttributeList`'s `AddPotentialArgAccess` cases.
    pub fn passes_indirect(&self) -> bool {
        self.sret() || self.info.args.iter().any(|a| matches!(a.kind, ArgKind::Indirect { .. }))
    }
}

/// Whether dynamic global variable initializers in this unit are emitted
/// eagerly or deferred into `to_emit` until `emit_deferred` (WP-4144, WP-4239).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModuleVarInitMode {
    Eager,
    Deferred,
}

/// A definition to emit (clang `DeferredDeclsToEmit` entry).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Def {
    /// A function or variable definition.
    Decl(DeclId),
    /// One variant of a constructor or destructor definition.
    Structor(DeclId, mangle::Structor),
    /// A dynamic global variable initializer deferred into `to_emit` in a
    /// named module unit (`__cxx_global_var_init`, WP-4144 / WP-4239).
    VarInit(DeclId, GlobalId, bool),
}

/// Module emission state.
pub(crate) struct Cg<'a> {
    pub ast: &'a Ast,
    pub folds: &'a Folds,
    pub tys: IrTypes<'a>,
    pub target: &'a Target,
    pub opts: &'a CodegenOptions,
    pub m: Module,
    /// First declaration → function.
    pub fns: FxHashMap<DeclId, FuncId>,
    /// The C redeclaration whose own type a function was created with
    /// ([`Cg::decl_sig_at`]); its definition keeps those parameter
    /// attributes (clang sets them once, in `GetOrCreateLLVMFunction`).
    pub(crate) c_sig_decl: FxHashMap<FuncId, DeclId>,
    /// Function → its definition carries `nounwind`.
    pub nounwind: FxHashMap<FuncId, bool>,
    /// Functions declared for an `optnone` declaration: neither they nor
    /// their call sites get the `-Os`/`-Oz` size attributes.
    pub optnone_fns: FxHashSet<FuncId>,
    /// Functions with `"dontcall-error"` / `"dontcall-warn"` (GNU `error`
    /// / `warning`; WP-4308): their direct calls carry `!srcloc`.
    pub dontcall_fns: FxHashSet<FuncId>,
    /// Functions declared for a declaration with a `no_builtin` attribute
    /// (its first declaration): their call sites carry its
    /// `"no-builtin*"` attributes ([`Self::call_size_attrs`]; WP-808).
    pub nba_fns: FxHashMap<FuncId, DeclId>,
    /// First declaration → global variable.
    pub gvars: FxHashMap<DeclId, GlobalId>,
    /// Per module unit: true if it is a header unit reached from unit 0
    /// through header-unit imports alone (precomputed once per TU from
    /// [`kiln_ast::modules::ModuleTable::main_header_units`]; WP-4165).
    pub main_header_units: Vec<bool>,
    /// Whether any visibility other than default can arise (a
    /// `-fvisibility*` flag or a visibility attribute in the TU): when
    /// not, every symbol is default and the model is skipped.
    pub vis_active: bool,
    /// The visibility query, memoised per (declaration, computation kind)
    /// (`kiln_ast::visibility`).
    pub vis: kiln_ast::visibility::VisibilityQuery<'a>,
    /// Memoised [`Cg::record_is_weak_for_rtti`] results by first declaration,
    /// or `None` when no class declaration in the TU carries
    /// `__attribute__((weak))` (or `weakref`) so base walks are skipped.
    pub weak_rtti: Option<std::cell::RefCell<FxHashMap<DeclId, bool>>>,
    /// The begins [`Cg::begin_loc`] found by long walks (WP-2201).
    pub begin_memo: std::cell::RefCell<FxHashMap<kiln_ast::ExprId, Loc>>,
    /// Discardable definitions not yet needed: first declaration → definition.
    pub deferred: FxHashMap<DeclId, DeclId>,
    /// Each class definition's index in completion order
    /// (`DeclArena::completed_records`; instantiations included).
    pub completion_index: FxHashMap<DeclId, u32>,
    /// While the top-level walk runs, the class-completion epoch at the
    /// end of the top-level declaration being emitted: a class completed
    /// later is incomplete to a reference emitted now (clang emits each
    /// top-level declaration as it is parsed); `u32::MAX` after the walk.
    pub walk_epoch: u32,
    /// Definitions to emit (clang `DeferredDeclsToEmit`).
    pub to_emit: Vec<Def>,
    /// C: the acting definitions of the objects defined only by tentative
    /// definitions, in the order of their first tentative definition,
    /// emitted after the top-level walk (clang `CompleteTentativeDefinition`
    /// at the end of the translation unit).
    pub c_tentatives: Vec<DeclId>,
    /// First declarations of the end-of-TU instantiations not yet handed
    /// to `EmitGlobal` (§2a): while held, a reference only declares them,
    /// as clang's references to a pending instantiation without a body.
    pub held: FxHashSet<DeclId>,
    /// The variable definitions Sema instantiated at a reference while
    /// parsing, by (namespace-scope declaration, after it): handed to
    /// `EmitGlobal` right before (or after) that declaration, held until
    /// then (§2a, clang `PassToConsumerRAII`).
    pub ref_vars: FxHashMap<(DeclId, bool), Vec<DeclId>>,
    /// String literal globals by (array type, bytes).
    pub strings: FxHashMap<(LTy, Vec<u8>), GlobalId>,
    /// The `UBSan` type descriptor of each type (clang
    /// `EmitCheckTypeDescriptor`'s cache, WP-675).
    pub ub_types: FxHashMap<(QualType, u8), GlobalId>,
    /// The `UBSan` type descriptors by canonical type, kind and spelling:
    /// clang uniques type sugar, so two written types that print the same
    /// share one descriptor.
    pub ub_type_names: FxHashMap<(QualType, u8, Box<str>), GlobalId>,
    /// The functions a non-returning call reached under
    /// `-fsanitize=unreachable` (clang `EmitCall` removes `noreturn`
    /// from the called `llvm::Function`, WP-871).
    pub ub_returning: FxHashSet<FuncId>,
    /// The `distinct !{}` type identifier of each type without linkage
    /// in vtable `!type` metadata, by `_ZTS` name (WP-873; clang
    /// `MetadataIdMap` / `VirtualMetadataIdMap`).
    pub type_md_ids: FxHashMap<String, kiln_llvm::MetadataId>,
    /// The source manager, for `UBSan` source locations (WP-675).
    pub sm: Option<&'a kiln_source::SourceManager>,
    /// The kind 2 row counts of `-fmason-metadata` (WP-1627 statistics;
    /// set once, by [`Cg::mason_def_rows`]).
    pub mason_stats: Option<crate::MasonDefStats>,
    /// Named struct types by record.
    pub named: FxHashMap<DeclId, LTy>,
    /// Base-subobject (`.base`) struct types by record.
    pub named_base: FxHashMap<DeclId, LTy>,
    /// The `.constant` globals of frozen constant objects (clang
    /// `GetAddrOfUnnamedGlobalConstantDecl`), by value.
    pub const_objects: FxHashMap<kiln_ast::ConstValueId, GlobalId>,
    /// The constant `contract_violation` objects, per assertion and
    /// detection mode (spec/contracts.md §6.3).
    pub contract_objects: FxHashMap<(kiln_ast::StmtId, u16), Value>,
    /// Whether a checked contract assertion was emitted.
    pub contract_checked: bool,
    /// The outermost default argument being emitted that holds a
    /// source-location builtin (clang `SourceLocExprScopeGuard`).
    pub srcloc: Option<kiln_ast::ExprId>,
    /// Static locals already emitted.
    pub static_locals: FxHashMap<DeclId, GlobalId>,
    /// The static locals whose constant initializer holds a label address
    /// (`&&l`), with the function whose block that address names: a body
    /// emitted twice (a constructor's complete and base variants) emits
    /// the initializer again ([`Cg::static_local_init`]).
    pub label_statics: FxHashMap<DeclId, FuncId>,
    /// The number of label addresses made ([`Cg::addr_of_label`]).
    pub label_addrs: u32,
    /// The `__const.<function>.<variable>` global last made for each
    /// local variable (clang `InitializerConstants`;
    /// [`Cg::unnamed_global_from`]).
    pub unnamed_consts: FxHashMap<DeclId, GlobalId>,
    /// [`Cg::no_runtime_object`] of each variable asked about.
    pub no_object: FxHashMap<DeclId, bool>,
    /// [`Cg::var_align`] of each variable asked about.
    pub var_aligns: FxHashMap<DeclId, u64>,
    /// Static locals emitted per (function, name), for discriminators.
    pub static_local_names: FxHashMap<(Option<DeclId>, String), u32>,
    /// `void *`, used to classify implicit object parameters.
    pub void_ptr: QualType,
    /// Constructor/destructor variants: (first declaration, variant) →
    /// the symbol (a function or an alias) and the function it names.
    pub sfns: FxHashMap<(DeclId, mangle::Structor), (Value, FuncId)>,
    /// Discardable structor variants not yet needed.
    pub sdeferred: FxHashMap<(DeclId, mangle::Structor), DeclId>,
    /// The [`crate::fir::V::P`] placeholders: their symbols once known.
    pub phs: Vec<Option<Value>>,
    /// Placeholder by (first declaration, variant).
    pub ph_of: FxHashMap<(DeclId, mangle::Structor), u32>,
    /// Structor variants whose definitions are queued or emitted.
    pub squeued: FxHashSet<(DeclId, mangle::Structor)>,
    /// Classes' structors whose complete variant was referenced.
    pub c1_decl: FxHashSet<DeclId>,
    /// Structors whose complete variant is defined (alias or RAUW).
    pub c1_done: FxHashSet<DeclId>,
    /// Deleting destructors already emitted (WP-080).
    pub d0_done: FxHashSet<DeclId>,
    /// The first declaration given each symbol name (clang `Manglings`'
    /// representative declaration, for `err_duplicate_mangled_name`).
    pub reps: FxHashMap<String, DeclId>,
    /// The symbols declared `extern_weak` for a use of a GNU `weakref`
    /// declaration that nothing has referenced strongly yet (clang
    /// `WeakRefReferences`): a later ordinary reference makes the symbol
    /// external ([`Cg::strong_ref`]).
    pub weakref_syms: FxHashSet<String>,
    /// `alias` / `ifunc` definitions ([`crate::alias`]).
    pub(crate) alias: crate::alias::AliasState,
    /// x86-64 function multiversioning ([`crate::multiversion`]).
    pub(crate) mv: crate::multiversion::MvState,
    /// Whether a duplicate mangled name was diagnosed (clang hands no
    /// later declaration to code generation after an error).
    pub dup_reported: bool,
    /// Thunk functions by mangled name (WP-080).
    pub thunk_fns: FxHashMap<String, FuncId>,
    /// Structors whose base variant body was generated.
    pub sdone: FxHashSet<DeclId>,
    /// `_ZTV` globals by class (WP-080).
    pub vtables: FxHashMap<DeclId, GlobalId>,
    /// Vtable groups, construction groups, VTTs and subobject tables
    /// by class (one shared session).
    pub vts: kiln_abi::vtable::VTableSession<'a>,
    /// Vtables referenced but not yet defined (clang `DeferredVTables`).
    pub deferred_vtables: Vec<DeclId>,
    /// External vtables to emit `available_externally` once every
    /// deferred definition is emitted, if they then can be (clang
    /// `OpportunisticVTables`, `-O1` and up).
    pub opportunistic_vtables: Vec<DeclId>,
    /// Dynamic classes explicitly instantiated by a definition, in
    /// order: their vtables are required ([temp.explicit]/10; Sema's
    /// `MarkVTableUsed(DefinitionRequired)`).
    /// Each with the declaration its explicit instantiation follows
    /// ([`Self::explicit_position`]), which orders it among the vtables
    /// of key functions (`emit_key_function_vtables`).
    pub explicit_vtables: Vec<(DeclId, DeclId)>,
    /// The position ([`Self::explicit_position`]) of the explicit
    /// instantiation definitions being emitted.
    pub explicit_anchor: Option<DeclId>,
    /// Explicit instantiation definitions (classes, functions,
    /// variables) listed in a top-level block that
    /// [`Self::emit_parse_time_defs`] emitted ahead of the block.
    parse_time_handed: FxHashSet<DeclId>,
    /// The local classes of this module unit's purview by the top-level
    /// declaration whose definition encloses them
    /// ([`Self::emit_local_class_module_defs`]), built on first use.
    pub(crate) local_classes: Option<FxHashMap<DeclId, Vec<DeclId>>>,
    /// The local classes of this unit by the top-level declaration whose
    /// definition encloses them, for members that must be emitted or
    /// mangled early ([`Self::emit_local_inline_defs_for`]).
    local_inline_classes: Option<FxHashMap<DeclId, Vec<DeclId>>>,
    /// The members an explicit instantiation definition names directly
    /// (`template int C<long>::m;`, `template void E<int>::f();`,
    /// `template struct H<int>::Inner;`), keyed in
    /// `TemplateTables::explicit_member_insts` (first declarations).
    /// Skipped by `emit_class_members` on the enclosing class so each
    /// member is emitted once at its own explicit instantiation site
    /// rather than twice (WP-3954).
    keyed_explicit_members: FxHashSet<DeclId>,
    /// The [`Self::explicit_vtables`] whose explicit instantiation
    /// definition is an imported unit's, emitted after the deferred
    /// definitions.
    pub imported_explicit_vtables: Vec<DeclId>,
    /// The keys of `TemplateTables::explicit_member_insts` already
    /// handed to [`Self::emit_explicit_member_insts`].
    explicit_insts_done: FxHashSet<DeclId>,
    /// Vtables already defined.
    pub vt_emitted: FxHashSet<DeclId>,
    /// `_ZTI` definitions by mangled name.
    pub rtti_globals: FxHashMap<String, GlobalId>,
    /// Bodies using placeholders, lowered once the module is complete.
    pub pending: Vec<(FuncId, DeclId, crate::fir::Fir)>,
    /// The finished body of each variadic virtual method defined so far
    /// (and whether it uses placeholders), cloned into its
    /// return-adjusting thunks (clang `GenerateVarArgsThunk`).
    pub vararg_bodies: FxHashMap<FuncId, (crate::fir::Fir, bool)>,
    /// Warnings codegen reports itself (clang's `CGM.getDiags()`, e.g.
    /// `-Watomic-alignment`), in emission order.
    pub diags: Vec<Diag>,
    /// Per-function state.
    pub f: Fx,
    /// The `$_N` ids of unnamed classes, in first-mangle order.
    pub anon: mangle::AnonIds,
    /// Dynamic initialization of static-storage variables.
    pub gi: crate::global_init::GlobalInits,
    /// Whether dynamic global variable initializers in this named module unit
    /// are deferred into `to_emit` until `emit_deferred`, matching clang's
    /// `DeferredDeclsToEmit` ordering and `$_N` lambda ordinals (WP-4144,
    /// WP-4239). Switched to `Eager` once `emit_deferred` begins.
    module_var_inits: ModuleVarInitMode,
    /// TBAA node caches (`!tbaa`, `!tbaa.struct`).
    pub tbaa: crate::tbaa::TbaaCache,
    /// `annotate` attribute state (WP-1113).
    pub(crate) ann: crate::annotate::Annotations,
    /// Debug information (`-g`; spec/codegen.md "Debug information").
    pub di: Option<Box<crate::debuginfo::Di<'a>>>,
    /// Source-based coverage mapping state (WP-1003).
    pub(crate) cov: crate::coverage::records::CovModule,
}

impl<'a> Cg<'a> {
    /// The IR arguments of a flattened `Direct` argument (clang
    /// `getCanBeFlattened` with a struct coerce type): a literal struct's
    /// elements, or a class's own named struct's (x86-64 `regcall`); and
    /// whether it is packed.
    pub(crate) fn flat_fields(&mut self, k: &ArgKind) -> Option<(Vec<IrType>, bool)> {
        match k {
            ArgKind::Direct { coerce: IrType::Struct(fs, p), flatten: true, .. } => {
                Some((fs.clone(), *p))
            }
            ArgKind::Direct { coerce: IrType::Record(d), flatten: true, .. } => {
                let r = self.tys.record(*d);
                Some((r.members.clone(), r.packed))
            }
            _ => None,
        }
    }

    /// Whether variable `d` has no run-time object (spec/codegen.md
    /// "Consteval-only variables"): an immediate object
    /// ([expr.const.const]/2, P4101R1: its value has a consteval-only
    /// constituent, decided by value, not type) exists only for constant
    /// evaluation, as sema made every use of it a constant or an error. Any
    /// other variable has one, whatever its type: a `std::meta::info` it
    /// holds is the null reflection at run time (spec/codegen.md "Run-time
    /// reflections").
    pub(crate) fn no_runtime_object(&mut self, d: DeclId) -> bool {
        if let Some(&x) = self.no_object.get(&d) {
            return x;
        }
        let x = self.ast.is_immediate_var(d);
        self.no_object.insert(d, x);
        x
    }

    pub fn new(
        ast: &'a Ast,
        folds: &'a Folds,
        target: &'a Target,
        opts: &'a CodegenOptions,
        void_ptr: QualType,
    ) -> Self {
        // clang 20+'s AArch64 data layout at compat 22 (spec/codegen.md §6a).
        let spec = match target.triple.arch {
            Arch::AArch64 if opts.clang_compat >= 22 => kiln_llvm::AARCH64_LINUX_GNU_22,
            Arch::AArch64 => kiln_llvm::AARCH64_LINUX_GNU,
            Arch::X86_64 => kiln_llvm::X86_64_LINUX_GNU,
        };
        Cg {
            ast,
            folds,
            tys: IrTypes::new(ast, target)
                .with_clang_compat(opts.clang_compat)
                .with_avx_level(avx_level(target, opts)),
            target,
            opts,
            m: {
                let mut m = Module::with_target(&opts.source_filename, spec);
                // clang 21+'s `captures(none)` (spec/codegen.md §6a).
                if opts.clang_compat >= 22 {
                    m.ir_version = opts.llvm_major;
                }
                m
            },
            fns: FxHashMap::default(),
            c_sig_decl: FxHashMap::default(),
            nounwind: FxHashMap::default(),
            optnone_fns: FxHashSet::default(),
            dontcall_fns: FxHashSet::default(),
            nba_fns: FxHashMap::default(),
            gvars: FxHashMap::default(),
            main_header_units: if ast.modules.active {
                ast.modules.main_header_units()
            } else {
                Vec::new()
            },
            deferred: FxHashMap::default(),
            completion_index: FxHashMap::default(),
            walk_epoch: u32::MAX,
            c_tentatives: Vec::new(),
            held: ast
                .templates
                .end_of_tu_defs()
                .iter()
                .chain(ast.templates.ref_var_insts().iter().map(|(_, _, v)| v))
                .map(|&d| ast.first(d))
                .collect(),
            ref_vars: {
                let mut m: FxHashMap<(DeclId, bool), Vec<DeclId>> = FxHashMap::default();
                for &(anchor, after, v) in ast.templates.ref_var_insts() {
                    m.entry((anchor, after)).or_default().push(ast.first(v));
                }
                m
            },
            to_emit: Vec::new(),
            strings: FxHashMap::default(),
            ub_types: FxHashMap::default(),
            ub_type_names: FxHashMap::default(),
            ub_returning: FxHashSet::default(),
            type_md_ids: FxHashMap::default(),
            sm: None,
            mason_stats: None,
            named: FxHashMap::default(),
            named_base: FxHashMap::default(),
            const_objects: FxHashMap::default(),
            contract_objects: FxHashMap::default(),
            contract_checked: false,
            srcloc: None,
            static_locals: FxHashMap::default(),
            label_statics: FxHashMap::default(),
            label_addrs: 0,
            unnamed_consts: FxHashMap::default(),
            no_object: FxHashMap::default(),
            var_aligns: FxHashMap::default(),
            static_local_names: FxHashMap::default(),
            void_ptr,
            sfns: FxHashMap::default(),
            sdeferred: FxHashMap::default(),
            phs: Vec::new(),
            ph_of: FxHashMap::default(),
            squeued: FxHashSet::default(),
            c1_decl: FxHashSet::default(),
            c1_done: FxHashSet::default(),
            d0_done: FxHashSet::default(),
            reps: FxHashMap::default(),
            weakref_syms: FxHashSet::default(),
            alias: crate::alias::AliasState::default(),
            mv: crate::multiversion::MvState::default(),
            dup_reported: false,
            thunk_fns: FxHashMap::default(),
            sdone: FxHashSet::default(),
            vtables: FxHashMap::default(),
            vts: kiln_abi::vtable::VTableSession::new(ast, target),
            deferred_vtables: Vec::new(),
            opportunistic_vtables: Vec::new(),
            explicit_vtables: Vec::new(),
            explicit_anchor: None,
            parse_time_handed: FxHashSet::default(),
            local_classes: None,
            local_inline_classes: None,
            keyed_explicit_members: ast
                .templates
                .explicit_member_insts_all()
                .map(|m| ast.first(m))
                .collect(),
            imported_explicit_vtables: Vec::new(),
            explicit_insts_done: FxHashSet::default(),
            vt_emitted: FxHashSet::default(),
            rtti_globals: FxHashMap::default(),
            pending: Vec::new(),
            vararg_bodies: FxHashMap::default(),
            diags: Vec::new(),
            f: Fx::empty(),
            gi: crate::global_init::GlobalInits::default(),
            module_var_inits: if ast.modules.active
                && ast.modules.units.first().is_some_and(|u| {
                    if opts.clang_compat >= 22 {
                        u.kind.is_named()
                    } else {
                        u.kind == kiln_ast::modules::UnitKind::Implementation
                    }
                }) {
                ModuleVarInitMode::Deferred
            } else {
                ModuleVarInitMode::Eager
            },
            cov: crate::coverage::records::CovModule::default(),
            anon: mangle::AnonIds::with_reflection_mangling(opts.reflection_mangling)
                .with_clang_compat(opts.clang_compat),
            tbaa: crate::tbaa::TbaaCache::default(),
            ann: crate::annotate::Annotations::default(),
            vis_active: kiln_ast::visibility::is_active(
                ast,
                &crate::visibility::visibility_options(opts),
            ),
            vis: crate::visibility::query(ast, opts),
            weak_rtti: {
                use kiln_ast::attr::AttrKind;
                let has_weak_class = (ast.attrs.has_kind(AttrKind::WEAK)
                    || ast.attrs.has_kind(AttrKind::WEAKREF))
                    && ast.attrs.decl_attrs.iter().any(|(d, &list)| {
                        matches!(
                            ast.decls.get(d).kind(),
                            DeclKind::CXXRecord
                                | DeclKind::ClassTemplateSpecialization
                                | DeclKind::ClassTemplatePartialSpecialization
                        ) && ast.lists.iter::<kiln_ast::AttrId>(list).any(|a| {
                            matches!(ast.attrs.get(a).kind, AttrKind::WEAK | AttrKind::WEAKREF)
                        })
                    });
                has_weak_class.then(std::cell::RefCell::default)
            },
            begin_memo: std::cell::RefCell::default(),
            di: None,
        }
    }

    pub fn is_x86(&self) -> bool {
        self.target.triple.arch == Arch::X86_64
    }

    /// The functions' frame-pointer kind (spec/codegen.md "Frame
    /// pointer").
    /// The kind is clang 22's `"non-leaf-no-reserve"` (module flag 4) for
    /// `non-leaf` at compat 22 with an LLVM 22 backend (LLVM 19 rejects the
    /// value; spec/codegen.md §6a, "Frame pointer").
    pub fn frame_pointer(&self) -> crate::FramePointer {
        let fp = crate::FramePointer::resolve(
            self.is_x86(),
            self.opts.optimize(),
            self.opts.omit_frame_pointer,
            self.opts.omit_leaf_frame_pointer,
        );
        if fp == crate::FramePointer::NonLeaf
            && self.opts.clang_compat >= 22
            && self.opts.llvm_major >= 22
        {
            crate::FramePointer::NonLeafNoReserve
        } else {
            fp
        }
    }

    // ---- driving -------------------------------------------------------

    /// Emits the whole translation unit; also returns the warnings
    /// reported on the way (even when emission fails).
    /// Also returns the kind 2 row counts of `-fmason-metadata` (`None`
    /// when no kind 2 rows were computed).
    pub fn run_with_stats(mut self) -> (R<Module>, Vec<Diag>, Option<crate::MasonDefStats>) {
        let r = self.run_tu();
        if self.opts.verify_odr_uses && r.is_ok() {
            self.verify_odr_uses();
        }
        // An expression in a symbol with no encoding: a requires-clause
        // (WP-818), a template argument, `decltype` operand or array
        // bound (WP-593). Only the kinds clang cannot mangle either reach
        // here (spec/abi.md §8.15), each with clang's error.
        let mut seen = FxHashSet::default();
        for e in self.anon.take_unmangleable() {
            if seen.insert(e) {
                let at = Span::empty(self.ast.begin_loc(e));
                let kind = self.ast.exprs.get(e).kind();
                let trait_kw = (kind == kiln_ast::expr::ExprKind::UnaryExprOrTypeTraitExpr)
                    .then(|| match self.ast.exprs.trait_kind(e) {
                        kiln_ast::expr::TraitKind::DataSizeOf => Some("__datasizeof"),
                        kiln_ast::expr::TraitKind::VecStep => Some("vec_step"),
                        _ => None,
                    })
                    .flatten();
                let d = if kind == kiln_ast::expr::ExprKind::BinaryConditionalOperator {
                    Diag::new(DiagId::cg_cannot_mangle_omitted_middle, at)
                } else if let Some(kw) = trait_kw {
                    Diag::new(DiagId::cg_cannot_mangle_trait, at).arg(kw)
                } else {
                    // kiln-gap: GAP-041
                    Diag::new(DiagId::cg_cannot_mangle_expression, at).arg(format!("{kind:?}"))
                };
                self.diags.push(d);
            }
        }
        // A member pointer argument whose base path had no layout
        // (WP-3903): its symbol would carry a wrong `this` adjustment.
        let mut seen = FxHashSet::default();
        for d in self.anon.take_unlaid_member_pointers() {
            if seen.insert(d) {
                let at = Span::empty(self.ast.decls.get(d).loc());
                let name = self.qualified_name(d);
                self.diags.push(Diag::new(DiagId::cg_member_pointer_no_layout, at).arg(name));
            }
        }
        let stats = self.mason_stats.take();
        (r.map(|()| self.m), self.diags, stats)
    }

    fn run_tu(&mut self) -> R<()> {
        let tu = self.ast.tu;
        let completed = self.ast.decls.completed_records();
        self.completion_index.reserve(completed.len());
        for (i, &d) in (0u32..).zip(completed) {
            self.completion_index.entry(d).or_insert(i);
        }
        self.emit_members(tu)?;
        self.walk_epoch = u32::MAX;
        for d in std::mem::take(&mut self.c_tentatives) {
            self.emit_global_var_def(d)?;
        }
        // A variable instantiated at a reference whose declaration the
        // walk did not reach (§2a).
        for (_, _, v) in self.ast.templates.ref_var_insts() {
            self.emit_instantiated_var(self.ast.first(*v))?;
        }
        self.emit_late_explicit_insts()?;
        self.emit_key_function_vtables()?;
        self.emit_end_of_tu_instantiations()?;
        self.emit_remaining_local_inline_defs()?;
        self.module_var_inits = ModuleVarInitMode::Eager;
        self.emit_deferred()?;
        if !self.imported_explicit_vtables.is_empty() {
            self.emit_imported_explicit_vtables()?;
            self.emit_deferred()?;
        }
        self.emit_vtables_opportunistically()?;
        // WP-1745: clang `emitMultiVersionFunctions`.
        self.emit_mv_resolvers()?;
        self.resolve_placeholders()?;
        // WP-1557: the `.mason.meta` unit, before the used lists.
        self.emit_mason_meta();
        self.emit_global_init_trailer()?;
        self.emit_contract_defaults()?;
        self.check_aliases();
        self.ub_strip_noreturn_decls();
        self.trailer();
        Ok(())
    }

    /// Class definition `def` is incomplete to code emitted now: the
    /// top-level walk is emitting a declaration that ended before the
    /// class was completed (clang `isFuncTypeConvertible` /
    /// `isCompleteDefinition` at `HandleTopLevelDecl`).
    pub(crate) fn class_incomplete_now(&self, def: DeclId) -> bool {
        self.walk_epoch != u32::MAX
            && self.completion_index.get(&def).is_some_and(|&i| i >= self.walk_epoch)
    }

    /// A virtual member function (clang `SetFunctionAttributes` makes it
    /// `unnamed_addr`, also when its declaration is a placeholder).
    fn is_virtual_method(&self, first: DeclId) -> bool {
        let ast = self.ast;
        ast.decls.get(first).kind() == DeclKind::CXXMethod
            && ast
                .redecls_of(first)
                .any(|r| ast.decls.function(r).is_some_and(|x| x.spec.is_virtual()))
    }

    /// A parameter or the return type of function `first` is a class
    /// that is incomplete at this point of emission: never defined, or
    /// defined later in the translation unit (clang
    /// `isFuncTypeConvertible`).
    pub(crate) fn has_incomplete_class_in_sig(&self, first: DeclId) -> bool {
        let ast = self.ast;
        let Some(fty) = ast.decls.get(first).ty() else { return false };
        let Some(p) = ast.types.proto(fty) else { return false };
        let incomplete = |q: QualType| {
            ast.types.as_record(q).is_some_and(|rd| match ast.definition(rd) {
                None => true,
                Some(def) => self.class_incomplete_now(def),
            })
        };
        incomplete(p.ret()) || ast.types.params(p).iter().any(|&q| incomplete(q))
    }

    fn emit_members(&mut self, ctx: DeclId) -> R<()> {
        let ast = self.ast;
        let members: Vec<DeclId> = ast.decls.members(ctx).collect();
        // A namespace, linkage specification or export block as the key
        // means "after it" (see `TemplateTables::explicit_member_insts`).
        if ctx == ast.tu {
            self.emit_explicit_member_insts(ctx)?;
        }
        let epochs = if ctx == ast.tu { self.member_epochs(&members) } else { Vec::new() };
        if let Some(&e) = epochs.first() {
            self.walk_epoch = e;
        }
        self.emit_ref_vars(ctx, true)?;
        let ends = if ctx == ast.tu { self.member_ends(&members) } else { Vec::new() };
        // Completion epochs only increase. A PCH prefix ends before
        // draining pending instantiations, and continuation adds its
        // epochs after the prefix's. The TU drain shares the final epoch.
        let mut fn_insts = ast.decls.fn_def_insts().iter().peekable();
        let tu_end = u32::try_from(ast.decls.top_level_ends().len()).unwrap_or(u32::MAX);
        for (i, &d) in members.iter().enumerate() {
            if let Some(&e) = epochs.get(i) {
                self.walk_epoch = e;
            }
            if let Some(&k) = ends.get(i) {
                self.cov_defer_insts(k);
                while let Some(&&(f, at)) = fn_insts.peek() {
                    if at > k || at >= tu_end {
                        break;
                    }
                    fn_insts.next();
                    self.reserve_eager_function_name(f);
                }
            }
            self.emit_ref_vars(d, false)?;
            if ctx == ast.tu
                && let Some(di) = self.di.as_deref_mut()
            {
                di.top_cut =
                    Some(members.get(i + 1).map_or(Loc::INVALID, |&n| ast.decls.get(n).loc()));
            }
            if !ast.templates.is_late_explicit_inst(ast.first(d)) {
                let at = self.prev_position(ctx, &members[..i]);
                let saved = self.explicit_anchor.replace(at);
                self.emit_member(d)?;
                self.explicit_anchor = saved;
            }
            if !epochs.is_empty() {
                // The explicit instantiation definitions after `d` are
                // top-level declarations of their own, which the member
                // list does not hold: what was complete when the next
                // member ended is (at most a declaration later than clang).
                self.walk_epoch = epochs.get(i + 1).copied().unwrap_or(u32::MAX);
            }
            self.emit_explicit_member_insts(d)?;
            self.emit_ref_vars(d, true)?;
        }
        if ctx == ast.tu
            && let Some(di) = self.di.as_deref_mut()
        {
            di.top_cut = None;
        }
        Ok(())
    }

    /// What Sema handed to the consumer while it parsed top-level
    /// namespace, linkage specification or export block `ctx`, in that
    /// order and before the block's own declarations: clang hands the
    /// block to `HandleTopLevelDecl` once it is closed, but an explicit
    /// instantiation definition's members (`InstantiateClassMembers`,
    /// `InstantiateFunctionDefinition`) and a variable instantiated at a
    /// reference (`InstantiateVariableDefinition`) as soon as they are
    /// instantiated. So a block's explicit instantiations, wherever in it
    /// they are written, are emitted before its first declaration
    /// (WP-1430). Each key is handed over once, so the walk of the block
    /// that follows finds them done.
    fn emit_parse_time_defs(&mut self, ctx: DeclId, depth: usize) -> R<()> {
        let ast = self.ast;
        if depth > 256 {
            return Ok(());
        }
        self.emit_ref_vars(ctx, true)?;
        let members: Vec<DeclId> = ast.decls.members(ctx).collect();
        for (i, &d) in members.iter().enumerate() {
            self.emit_ref_vars(d, false)?;
            let n = ast.decls.get(d);
            if matches!(n.kind(), DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export)
                && !n.has(DeclFlags::INVALID)
            {
                self.emit_parse_time_defs(d, depth + 1)?;
            } else if self.parse_time_handed.contains(&d) {
                // A block nested in a linkage specification is walked
                // with it, and again on its own.
            } else if self.listed_explicit_class(d) {
                // `template struct X<int>;`, listed where it is written.
                let at = self.prev_position(ctx, &members[..i]);
                let saved = self.explicit_anchor.replace(at);
                self.parse_time_handed.insert(d);
                self.emit_class_members(d, None)?;
                self.explicit_anchor = saved;
            } else if self.listed_explicit_fn(d) {
                // `template int f<long>(long);`.
                self.emit_member(d)?;
                self.parse_time_handed.insert(d);
            }
            self.emit_explicit_member_insts(d)?;
            self.emit_ref_vars(d, true)?;
        }
        Ok(())
    }

    /// Whether member `d` of a block is the explicit instantiation
    /// definition of a class, listed where it is written (one that
    /// follows an explicit instantiation declaration is keyed instead,
    /// `TemplateTables::add_moved_class_inst`).
    fn listed_explicit_class(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let n = ast.decls.get(d);
        matches!(n.kind(), DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
            && !n.has(DeclFlags::INVALID)
            && !n.has(DeclFlags::DEPENDENT_CTX)
            && !ast.templates.is_moved_class_inst(ast.first(d))
            && ast
                .spec_info(ast.first(d))
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitInstantiationDefinition)
    }

    /// Whether `d` is the instantiated out-of-line definition of a static
    /// data member instantiated by an explicit instantiation definition.
    /// (`template int C<long>::m;` keys it where it is written, the
    /// class's explicit instantiation emits it with its other members.)
    /// Or a variable template specialization that an explicit
    /// instantiation definition keys: it is listed where it was first
    /// named, in its template's block.
    fn explicit_inst_member_def(&self, d: DeclId) -> bool {
        let ast = self.ast;
        if self.keyed_explicit_members.contains(&ast.first(d)) {
            return true;
        }
        let Some(sem) = ast.decls.get(d).ctx() else { return false };
        if !matches!(
            ast.decls.get(sem).kind(),
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
        ) || ast.decls.lexical_ctx(d) == Some(sem)
            || ast.instantiated_from(ast.first(d)).is_none()
            // `template <> int C<int>::m = 5;` (and an out-of-class member
            // definition of a class-scope explicit specialization) is an
            // ordinary definition.
            || self.is_member_explicit_spec(d)
        {
            return false;
        }
        self.class_explicit_inst_kind(ast.first(sem))
            == Some(SpecKind::ExplicitInstantiationDefinition)
    }

    /// Whether member `d` of a block is the explicit instantiation
    /// definition of a function (template specialization), listed where
    /// it is written (a variable template's is keyed,
    /// [`Self::explicit_inst_member_def`]).
    fn listed_explicit_fn(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let n = ast.decls.get(d);
        matches!(
            n.kind(),
            DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConversion
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
        ) && !n.has(DeclFlags::INVALID)
            && !n.has(DeclFlags::DEPENDENT_CTX)
            && !ast.templates.is_late_explicit_inst(ast.first(d))
            && ast.decls.function(d).is_some_and(|f| f.body.is_some())
            && ast
                .spec_info(ast.first(d))
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitInstantiationDefinition)
    }

    /// The variables Sema instantiated at a reference in (or after)
    /// namespace-scope declaration `anchor`, handed to `EmitGlobal`
    /// before it, or after it when `after` (§2a).
    fn emit_ref_vars(&mut self, anchor: DeclId, after: bool) -> R<()> {
        if self.ref_vars.is_empty() {
            return Ok(());
        }
        let Some(vars) = self.ref_vars.remove(&(anchor, after)) else { return Ok(()) };
        for v in vars {
            self.emit_instantiated_var(v)?;
        }
        Ok(())
    }

    /// The class-completion epoch at the end of the top-level declaration
    /// each member of the translation unit belongs to (the first recorded
    /// end at or after it, `DeclArena::top_level_ends`; `u32::MAX` past
    /// the last).
    fn member_epochs(&self, members: &[DeclId]) -> Vec<u32> {
        let mut at: FxHashMap<DeclId, u32> = FxHashMap::default();
        for &(last, e) in self.ast.decls.top_level_ends() {
            if let Some(l) = last {
                at.entry(l).or_insert(e);
            }
        }
        let mut out = vec![u32::MAX; members.len()];
        let mut cur = u32::MAX;
        for (i, d) in members.iter().enumerate().rev() {
            if let Some(&e) = at.get(d) {
                cur = e;
            }
            out[i] = cur;
        }
        out
    }

    /// The index of the top-level declaration each member of the
    /// translation unit belongs to (its first recorded end at or after
    /// it, `DeclArena::top_level_ends`; the count of ends past the last).
    fn member_ends(&self, members: &[DeclId]) -> Vec<u32> {
        let ends = self.ast.decls.top_level_ends();
        let mut at: FxHashMap<DeclId, u32> = FxHashMap::default();
        for (k, &(last, _)) in ends.iter().enumerate() {
            if let Some(l) = last {
                at.entry(l).or_insert(u32::try_from(k).unwrap_or(u32::MAX));
            }
        }
        let mut out = vec![u32::try_from(ends.len()).unwrap_or(u32::MAX); members.len()];
        let mut cur = out.first().copied().unwrap_or(0);
        for (i, d) in members.iter().enumerate().rev() {
            if let Some(&k) = at.get(d) {
                cur = k;
            }
            out[i] = cur;
        }
        out
    }

    /// The member functions and classes explicitly instantiated by a
    /// definition right after `after` ([temp.explicit]/10), or at the
    /// start of the translation unit. Each key is handed over once
    /// (WP-1425: an empty namespace keyed itself, read both at its
    /// start and after it).
    fn emit_explicit_member_insts(&mut self, after: DeclId) -> R<()> {
        let ast = self.ast;
        let insts = ast.templates.explicit_member_insts_after(after);
        if insts.is_empty() || !self.explicit_insts_done.insert(after) {
            return Ok(());
        }
        let saved = self.explicit_anchor.replace(self.explicit_position(after));
        for &m in insts {
            if ast.templates.is_late_explicit_inst(ast.first(m)) {
                continue;
            }
            // A static data member (`template int C<long>::m;`): its
            // instantiated definition — either the in-class `inline` /
            // `constexpr` definition (`first`) or an instantiated out-of-line
            // definition (`r != first`), as for a class's
            // ([`Self::emit_class_members`]).
            if ast.decls.get(m).kind() == DeclKind::Var {
                let first = ast.first(m);
                if ast.spec_info(first).is_some() {
                    // A variable template specialization (`template int
                    // v<long>;`).
                    self.emit_global_var(ast.definition(m).unwrap_or(m))?;
                } else if let Some(def) = ast.redecls_of(m).find(|&r| ast.is_var_definition(r)) {
                    self.emit_global_var(def)?;
                }
                continue;
            }
            let Some(def) = ast.definition(m) else { continue };
            match ast.decls.get(def).kind() {
                DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                    self.emit_global_structor(def)?;
                }
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                    self.emit_class_members(def, Some(ast.first(m)))?;
                }
                _ => self.emit_global_fn(def)?,
            }
        }
        self.explicit_anchor = saved;
        Ok(())
    }

    /// [`Self::explicit_position`] of a declaration written after
    /// `prev`, the members of `ctx` before it. An implicit declaration
    /// (a global `operator delete` declared for a virtual destructor) is
    /// appended where Sema declared it, not where it is written, so it is
    /// passed over.
    fn prev_position(&self, ctx: DeclId, prev: &[DeclId]) -> DeclId {
        let ast = self.ast;
        prev.iter()
            .rev()
            .find(|&&p| !ast.decls.get(p).has(DeclFlags::IMPLICIT))
            .map_or(ctx, |&p| self.explicit_position(p))
    }

    /// Where in the translation unit an explicit instantiation keyed
    /// `after` is: right after declaration `after`, or after the last
    /// declaration of block `after` (a namespace, linkage specification
    /// or export block), or at the start of the translation unit. Sema
    /// numbers declarations in the order it creates them, so this orders
    /// it against a key function's definition (clang's `VTableUses`
    /// order).
    pub(crate) fn explicit_position(&self, after: DeclId) -> DeclId {
        let ast = self.ast;
        let mut d = after;
        for _ in 0..1024 {
            if d == ast.tu
                || !matches!(
                    ast.decls.get(d).kind(),
                    DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export
                )
            {
                break;
            }
            match ast.decls.member_list(d).and_then(|l| l.last) {
                Some(last) => d = last,
                None => break,
            }
        }
        d
    }

    /// The functions and variables explicitly instantiated before their
    /// template was defined, instantiated at the end of the TU: clang
    /// `PerformPendingInstantiations` hands them to `HandleTopLevelDecl`
    /// after the last top-level declaration, before `Release`.
    fn emit_late_explicit_insts(&mut self) -> R<()> {
        let ast = self.ast;
        for &m in ast.templates.late_explicit_insts() {
            if ast.decls.get(m).kind() == DeclKind::Var {
                // A variable template specialization is its own definition.
                self.emit_global_var(m)?;
                continue;
            }
            let Some(def) = ast.definition(m) else { continue };
            match ast.decls.get(def).kind() {
                DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                    self.emit_global_structor(def)?;
                }
                _ => self.emit_global_fn(def)?,
            }
        }
        Ok(())
    }

    fn emit_member(&mut self, d: DeclId) -> R<()> {
        let ast = self.ast;
        {
            let n = ast.decls.get(d);
            // Handed over while its block was parsed
            // ([`Self::emit_parse_time_defs`]); a class's other parts
            // still follow below.
            if self.parse_time_handed.contains(&d)
                && !matches!(n.kind(), DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
            {
                return Ok(());
            }
            // A templated declaration ([temp.pre]/8: an out-of-line
            // member of a class template) is emitted only as instantiated.
            if n.has(DeclFlags::INVALID) || n.has(DeclFlags::DEPENDENT_CTX) || self.is_templated(d)
            {
                return Ok(());
            }
            // An `alias` / `ifunc` declaration is a definition (clang
            // `EmitGlobal` -> `EmitAliasDefinition`).
            if self.emit_alias_definition(d)? {
                return Ok(());
            }
            match n.kind() {
                DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export => {
                    if n.ctx() == Some(ast.tu) || ast.decls.lexical_ctx(d) == Some(ast.tu) {
                        self.emit_parse_time_defs(d, 0)?;
                    }
                    self.emit_members(d)?;
                }
                DeclKind::Function | DeclKind::CXXMethod | DeclKind::CXXConversion => {
                    self.emit_global_fn(d)?;
                    // clang `EmitTopLevelDecl`: "always provide some
                    // coverage mapping even for the functions that
                    // aren't emitted".
                    if !ast.decls.function(d).is_some_and(|f| f.spec.is_immediate()) {
                        self.cov_defer_unused(d);
                    }
                }
                DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                    self.emit_global_structor(d)?;
                }
                // The instantiated out-of-line definition of a static data
                // member of an explicitly instantiated class is listed in
                // the block of the member's pattern; clang hands it over
                // with the explicit instantiation's other members
                // ([`Self::emit_class_members`], WP-1430).
                DeclKind::Var if self.explicit_inst_member_def(d) => {}
                DeclKind::Var => self.emit_global_var(d)?,
                // clang `EmitTopLevelDecl(CXXRecord)`: static data members
                // and nested classes; inline member functions are emitted
                // when first used.
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                    if n.kind() == DeclKind::CXXRecord {
                        self.cov_defer_class(d, 0);
                    }
                    if !ast.templates.is_moved_class_inst(ast.first(d))
                        && !self.parse_time_handed.contains(&d)
                    {
                        self.emit_class_members(d, None)?;
                    }
                    if ast.modules.active {
                        self.emit_module_class_defs(d, 0)?;
                    }
                    self.emit_inline_member_defs(d, 0)?;
                }
                DeclKind::FunctionTemplate | DeclKind::ClassTemplate | DeclKind::VarTemplate => {}
                DeclKind::FileScopeAsm => self.emit_file_scope_asm(d),
                // clang `EmitTopLevelDecl` -> `CGDebugInfo` (WP-1365).
                DeclKind::UsingDirective | DeclKind::Using | DeclKind::NamespaceAlias => {
                    if self.di.is_some() {
                        self.di_using_top(d);
                    }
                }
                _ => {}
            }
            if ast.modules.active {
                self.emit_local_class_module_defs(d)?;
            }
            self.emit_local_inline_defs_for(d)?;
        }
        Ok(())
    }

    /// The in-class function definitions of the local classes ([class.local])
    /// that top-level declaration `d`'s definition encloses (in its body, a
    /// member's, a lambda's, a local class's member's, at any depth), as
    /// [`Self::emit_module_class_defs`] emits a namespace-scope class's: a
    /// local class in the purview is attached to the module, so its members
    /// are not inline ([class.mfct]/1) and, in an inline function, not
    /// internal either. They are emitted (strong) whether or not the
    /// enclosing function is, as clang's `HandleInlineFunctionDefinition`
    /// does; an importer's copy of the inline function only names them
    /// (spec/modules.md §7). One pass over the declarations finds the local
    /// classes the first time.
    fn emit_local_class_module_defs(&mut self, d: DeclId) -> R<()> {
        let Some(recs) = self.module_local_classes().get(&d).filter(|v| !v.is_empty()).cloned()
        else {
            return Ok(());
        };
        for r in recs {
            self.emit_module_class_defs(r, 0)?;
        }
        Ok(())
    }

    /// The local classes of this module unit's purview by enclosing
    /// top-level declaration ([`local_classes_by_owner`]), built once.
    pub(crate) fn module_local_classes(&mut self) -> &FxHashMap<DeclId, Vec<DeclId>> {
        let ast = self.ast;
        self.local_classes.get_or_insert_with(|| local_classes_by_owner(ast))
    }

    /// Processes early inline definitions of local classes ([class.local])
    /// enclosed by top-level declaration `d`, consuming its entry.
    fn emit_local_inline_defs_for(&mut self, d: DeclId) -> R<()> {
        if self.ast.lang_c {
            return Ok(());
        }
        let ast = self.ast;
        let recs = self
            .local_inline_classes
            .get_or_insert_with(|| local_inline_classes_by_owner(ast))
            .remove(&d);
        if let Some(recs) = recs {
            for r in recs {
                self.emit_local_inline_defs(r, 0)?;
            }
        }
        Ok(())
    }

    /// Processes early inline definitions of local classes whose owner was
    /// not visited by the top-level walk (such as an implicit instantiation).
    fn emit_remaining_local_inline_defs(&mut self) -> R<()> {
        if self.ast.lang_c {
            return Ok(());
        }
        let ast = self.ast;
        let map =
            self.local_inline_classes.get_or_insert_with(|| local_inline_classes_by_owner(ast));
        if map.is_empty() {
            return Ok(());
        }
        let mut recs: Vec<DeclId> = map.drain().flat_map(|(_, v)| v).collect();
        recs.sort_unstable();
        for r in recs {
            self.emit_local_inline_defs(r, 0)?;
        }
        Ok(())
    }

    /// Emits members of local class `d` with forced-emission attributes
    /// (WP-3687), and reserves names for members of anonymous classes.
    /// Visits nested classes and skips definitions already emitted.
    fn emit_local_inline_defs(&mut self, d: DeclId, depth: usize) -> R<()> {
        let ast = self.ast;
        let n = ast.decls.get(d);
        if depth > 256
            || n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || ast.definition(d) != Some(d)
        {
            return Ok(());
        }
        let members: Vec<DeclId> = ast.decls.members(d).collect();
        for m in members {
            let mn = ast.decls.get(m);
            if mn.has(DeclFlags::INVALID) || mn.has(DeclFlags::DEPENDENT_CTX) {
                continue;
            }
            match mn.kind() {
                DeclKind::CXXMethod | DeclKind::CXXConversion => {
                    let has_body = ast.decls.function(m).is_some_and(|f| {
                        f.body.is_some()
                            && !matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _)))
                    });
                    if has_body
                        && (self.is_ctor_dtor_fn(m)
                            || self.has_fn_attr(m, kiln_ast::attr::AttrKind::USED))
                    {
                        let first = ast.first(m);
                        if self.fns.get(&first).is_none_or(|&f| self.m.func(f).is_declaration()) {
                            self.emit_global_fn(m)?;
                        }
                    } else if anonymous_class(ast, d) && has_body {
                        self.reserve_internal_inline_name(m);
                    }
                }
                DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                    let has_body = ast.decls.function(m).is_some_and(|f| {
                        f.body.is_some()
                            && !matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _)))
                    });
                    if has_body && self.has_fn_attr(m, kiln_ast::attr::AttrKind::USED) {
                        self.emit_global_structor(m)?;
                    }
                }
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                    self.emit_local_inline_defs(m, depth + 1)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// clang `EmitGlobal` for a function.
    fn emit_global_fn(&mut self, d: DeclId) -> R<()> {
        let ast = self.ast;
        let Some(fd) = ast.decls.function(d) else { return Ok(()) };
        // WP-1745: x86-64 multiversioning ([`Cg::emit_mv_global`]).
        if self.is_x86_multiversion(d) {
            return self.emit_mv_global(d);
        }
        if fd.body.is_none() || matches!(fd.templ.get(), Some((TemplLinkKind::Pattern, _))) {
            return Ok(());
        }
        if ast.weakref_target(d).is_some() {
            return Ok(());
        }
        // A C GNU89 `extern inline` body a later definition replaced
        // (clang `canRedefineFunction`, WP-1286).
        if ast.lang_c && ast.definition(d).is_some_and(|x| x != d) {
            return Ok(());
        }
        if fd.spec.is_immediate() {
            return Ok(());
        }
        let first = ast.first(d);
        if self.is_explicit_inst_declaration(first) || self.held.contains(&first) {
            return Ok(());
        }
        // clang `DeclMustBeEmitted`: a `used`, `constructor` or
        // `destructor` function is emitted (`Emit::retained`, the
        // emission query's `Always(Retained)`).
        if !self.discardable_fn(d) || self.em().retained(d) {
            // A definition owned by an imported named-module unit (its
            // purview or its global module fragment) belongs to that
            // unit's object file (spec/modules.md §7). An inline one that
            // is only `used` (an x86 `interrupt` handler is implicitly)
            // is not emitted here eagerly, but when this unit names it,
            // as any imported inline function (clang 22: a deserialized
            // declaration is not `DeclMustBeEmitted`; WP-1825).
            if self.owned_by_imported_unit(d) {
                if !self.discardable_fn(d) || self.is_ctor_dtor_fn(d) {
                    return Ok(());
                }
                return self.defer_global_fn(d, first);
            }
            // clang `MayBeEmittedEagerly`: a `target_version` function
            // that is not multiversioned (always, without `fmv`) is
            // emitted at the end of the TU, "until all versions have been
            // semantically checked".
            // An implicit instantiation neither, as a later explicit
            // instantiation could change its linkage: one that is `used`
            // waits in `DeferredDeclsToEmit`.
            if self.target_version_so_far(d)
                || self.discardable_fn(d) && self.is_implicit_instantiation(d)
            {
                self.to_emit.push(Def::Decl(d));
                return Ok(());
            }
            return self.emit_fn_def(d);
        }
        self.defer_global_fn(d, first)
    }

    /// [`Self::emit_global_fn`]'s deferred definition `d` (first
    /// declaration `first`): emitted now when a reference already
    /// declared it, else when one does.
    fn defer_global_fn(&mut self, d: DeclId, first: DeclId) -> R<()> {
        let ast = self.ast;
        if let Some(&f) = self.fns.get(&first) {
            if self.m.func(f).is_declaration() {
                self.to_emit.push(Def::Decl(d));
            }
        } else {
            // clang `EmitGlobal` names a deferred definition (its label
            // is the only name another definition can share).
            if mangle::asm_label(ast, first).is_some() {
                let name = mangle::mangle_decl(ast, &mut self.anon, first);
                self.note_rep(&name, first);
            } else if self.fn_internal(first) {
                // So it names an internal one: the `$_N` of an unnamed
                // class in its name (a closure in a template argument)
                // is allocated here, in clang's first-mangled order
                // ([`mangle::AnonIds`]). An external name has no `$_N`.
                let _ = mangle::mangle_decl(ast, &mut self.anon, first);
            }
            self.deferred.insert(first, d);
            if self.deferred_visible_to_alias(d) {
                self.alias_target_needed(first)?;
            }
        }
        Ok(())
    }

    /// The static data members and nested classes of class `d`.
    fn emit_class_members(&mut self, d: DeclId, explicit_member_root: Option<DeclId>) -> R<()> {
        let ast = self.ast;
        if ast.decls.get(d).has(DeclFlags::INVALID) {
            return Ok(());
        }
        // [temp.explicit]/10: an explicit instantiation definition of a
        // class (or of a member class) defines every member that is not
        // a template, used or not (clang `InstantiateClassMembers` hands
        // each definition to `HandleTopLevelDecl`).
        let first = ast.first(d);
        let explicit =
            self.class_explicit_inst_kind(first) == Some(SpecKind::ExplicitInstantiationDefinition);
        // clang `EmitTopLevelDecl(ClassTemplateSpecialization)`: only the
        // specialization named by the explicit instantiation, not its
        // member classes.
        if ast
            .spec_info(first)
            .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitInstantiationDefinition)
        {
            self.di_complete_template_definition(d);
        }
        let emit_vtable = if explicit_member_root == Some(first) {
            // A direct explicit instantiation can require a vtable whose
            // linkage was set by an earlier implicit instantiation.
            self.vtable_linkage(d) != crate::vtable::VtLinkage::External
        } else {
            explicit && self.vtable_explicit_inst_kind(first).is_some()
        };
        if self.is_dynamic(d) && emit_vtable {
            let at = self.explicit_anchor.unwrap_or(first);
            self.explicit_vtables.push((at, first));
        }
        let members: Vec<DeclId> = ast.decls.members(d).collect();
        for m in members {
            let n = ast.decls.get(m);
            // A templated member is emitted only as instantiated: the
            // partial specialization of a member class template that
            // instantiating the enclosing class declares
            // ([temp.spec.partial.member]; Boost.Math's
            // `hyperexponential_distribution::is_iterator`, WP-812) is
            // still dependent.
            if n.has(DeclFlags::INVALID) || n.has(DeclFlags::DEPENDENT_CTX) {
                continue;
            }
            // An explicitly specialized member is an ordinary definition,
            // emitted where it appears (clang `InstantiateClassMembers`
            // skips `TSK_ExplicitSpecialization`).
            // Friends appear in the lexical member list, but class
            // instantiation does not emit the functions they declare.
            // An explicit instantiation of an already complete member
            // class keeps its vtable kind, but its members can still
            // have acquired explicit instantiation definitions.
            let explicit_member = explicit
                || explicit_member_root.is_some() && self.is_explicit_inst_definition(ast.first(m));
            if explicit_member
                && (self.is_member_explicit_spec(m)
                    || n.misc().friend() != FriendKind::None
                    || self.keyed_explicit_members.contains(&ast.first(m)))
            {
                continue;
            }
            match n.kind() {
                DeclKind::Function | DeclKind::CXXMethod | DeclKind::CXXConversion
                    if explicit_member =>
                {
                    if let Some(def) = ast.definition(m) {
                        self.emit_global_fn(def)?;
                    }
                }
                DeclKind::CXXConstructor | DeclKind::CXXDestructor if explicit_member => {
                    if let Some(def) = ast.definition(m) {
                        self.emit_global_structor(def)?;
                    }
                }
                // clang `DeclMustBeEmitted`: an in-class GNU `constructor`
                // / `destructor` member function of a class that is not
                // a template specialization (WP-807).
                DeclKind::CXXMethod
                    if ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && self.is_ctor_dtor_fn(m) =>
                {
                    if let Some(def) = ast.definition(m).filter(|&x| x == m) {
                        self.emit_global_fn(def)?;
                    }
                }
                // Any out-of-class redeclaration of a static data member
                // is its definition ([class.static.data]/2).
                DeclKind::Var if explicit_member && !ast.is_var_definition(m) => {
                    if let Some(def) =
                        ast.redecls_of(m).find(|&r| r != ast.first(m) && ast.is_var_definition(r))
                    {
                        self.emit_global_var(def)?;
                    }
                }
                // An in-class static data member declaration is a
                // definition only when inline ([class.static.data]/3,4).
                DeclKind::Var if ast.is_var_definition(m) => self.emit_global_var(m)?,
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                    self.emit_class_members(m, explicit_member_root)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The in-class function definitions of namespace-scope class `d`
    /// (and of its nested classes, in member order) that are not inline
    /// because the class is attached to a named module ([class.mfct]/1,
    /// [class.friend]/7; spec/modules.md §7): emitted (strong) whether
    /// used or not, right after the class, as clang's
    /// `HandleInlineFunctionDefinition` / `EmitDeferredDecls` do.
    fn emit_module_class_defs(&mut self, d: DeclId, depth: usize) -> R<()> {
        let ast = self.ast;
        let n = ast.decls.get(d);
        if depth > 256
            || n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || ast.definition(d) != Some(d)
        {
            return Ok(());
        }
        // An explicit specialization's members are ordinary definitions
        // ([temp.expl.spec]/5), an instantiation's are not.
        match ast.templ_link(d).get() {
            None => {}
            Some((TemplLinkKind::Specialization, _))
                if ast
                    .spec_info(d)
                    .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization)
                    && ast.class_scope_specialization_pattern(d).is_none() => {}
            Some(_) => return Ok(()),
        }
        let members: Vec<DeclId> = ast.decls.members(d).collect();
        for m in members {
            match ast.decls.get(m).kind() {
                DeclKind::CXXMethod | DeclKind::CXXConversion if self.module_non_inline_def(m) => {
                    self.emit_global_fn(m)?;
                }
                DeclKind::CXXConstructor | DeclKind::CXXDestructor
                    if self.module_non_inline_def(m) =>
                {
                    self.emit_global_structor(m)?;
                }
                DeclKind::Friend => {
                    if let FriendTarget::Decl(f) = ast.decls.friend_target(m)
                        && ast.decls.get(f).kind() == DeclKind::Function
                        && self.module_non_inline_def(f)
                    {
                        self.emit_global_fn(f)?;
                    }
                }
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                    self.emit_module_class_defs(m, depth + 1)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The in-class function definitions of namespace-scope class `d`
    /// (and of its nested classes, in member order), as handed over by
    /// clang's `HandleInlineFunctionDefinition`. GNU `used` definitions
    /// are emitted after the class's static data members. Other internal
    /// definitions acquire their mangled names here for first-mangle
    /// numbering of anonymous types. A class template
    /// specialization's members are not definitions of the class: Sema
    /// instantiates the `used` ones and they are emitted with the other
    /// instantiations (`Sema::reference_used_members`); an explicit
    /// specialization's are ordinary definitions ([temp.expl.spec]/5).
    fn emit_inline_member_defs(&mut self, d: DeclId, depth: usize) -> R<()> {
        let ast = self.ast;
        let n = ast.decls.get(d);
        if depth > 256
            || n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || ast.definition(d) != Some(d)
        {
            return Ok(());
        }
        match ast.templ_link(d).get() {
            None => {}
            Some((TemplLinkKind::Specialization, _))
                if ast
                    .spec_info(d)
                    .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization)
                    && ast.class_scope_specialization_pattern(d).is_none() => {}
            Some(_) => return Ok(()),
        }
        let eligible = |s: &Self, f: DeclId| {
            ast.decls.function(f).is_some_and(|x| {
                x.body.is_some()
                    && (x.templ.get().is_none()
                        || (ast
                            .spec_info(f)
                            .is_some_and(|(_, si)| si.kind == SpecKind::ExplicitSpecialization)
                            && ast.class_scope_specialization_pattern(f).is_none()))
            }) && !ast.decls.get(f).has(DeclFlags::INVALID)
                && !s.module_non_inline_def(f)
        };
        let members: Vec<DeclId> = ast.decls.members(d).collect();
        for m in members {
            match ast.decls.get(m).kind() {
                DeclKind::CXXMethod | DeclKind::CXXConversion if eligible(self, m) => {
                    if self.has_fn_attr(m, kiln_ast::attr::AttrKind::USED) {
                        self.emit_global_fn(m)?;
                    } else if ast.closure_lambda(d).is_none() {
                        self.reserve_internal_inline_name(m);
                    }
                }
                DeclKind::CXXConstructor | DeclKind::CXXDestructor
                    if eligible(self, m) && self.has_fn_attr(m, kiln_ast::attr::AttrKind::USED) =>
                {
                    self.emit_global_structor(m)?;
                }
                DeclKind::Friend => {
                    if let FriendTarget::Decl(f) = ast.decls.friend_target(m)
                        && ast.decls.get(f).kind() == DeclKind::Function
                        && eligible(self, f)
                        && self.has_fn_attr(f, kiln_ast::attr::AttrKind::USED)
                    {
                        self.emit_global_fn(f)?;
                    }
                }
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                    self.emit_inline_member_defs(m, depth + 1)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Records the name of an internal inline definition as clang's
    /// `EmitGlobal` does when it defers that definition to first use.
    fn reserve_internal_inline_name(&mut self, m: DeclId) {
        let ast = self.ast;
        if !ast.decls.get(m).has(DeclFlags::IMPLICIT)
            && !ast.decls.function(m).is_some_and(|f| f.spec.is_immediate())
            && self.fn_internal(m)
        {
            let first = ast.first(m);
            let _ = if matches!(
                ast.decls.get(m).kind(),
                DeclKind::CXXConstructor | DeclKind::CXXDestructor
            ) {
                mangle::mangle_structor(ast, &mut self.anon, first, mangle::Structor::Base)
            } else {
                mangle::mangle_decl(ast, &mut self.anon, first)
            };
        }
    }

    /// Clang names a function definition when Sema hands it to
    /// `EmitGlobal`, even when its body will be emitted at first use.
    /// Preserve that point for eager constexpr instantiations and their
    /// internal anonymous types ([temp.inst]/5, WP-3984).
    fn reserve_eager_function_name(&mut self, f: DeclId) {
        let ast = self.ast;
        let n = ast.decls.get(f);
        if matches!(
            n.kind(),
            DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConversion
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
        ) && !n.has(DeclFlags::INVALID)
            && !n.has(DeclFlags::DEPENDENT_CTX)
            && ast
                .decls
                .function(f)
                .is_some_and(|x| x.spec.constexpr_kind() == ConstexprKind::Constexpr)
            && !self.held.contains(&ast.first(f))
        {
            self.reserve_internal_inline_name(f);
        }
    }

    /// Whether `m` is an in-class function definition that is not inline
    /// because its class is attached to a named module ([class.mfct]/1).
    fn module_non_inline_def(&self, m: DeclId) -> bool {
        let ast = self.ast;
        let non_instantiated = |f: &kiln_ast::decl::FunctionData| {
            f.templ.get().is_none()
                || (ast
                    .spec_info(m)
                    .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization)
                    && ast.class_scope_specialization_pattern(m).is_none())
        };
        ast.modules.active
            && ast.decls.function(m).is_some_and(|f| f.body.is_some() && non_instantiated(f))
            && !ast.decls.get(m).has(DeclFlags::IMPLICIT)
            && ast.module_attachment(m).is_some()
            && !self.discardable_fn(m)
    }

    /// clang `EmitGlobal` for a variable.
    fn emit_global_var(&mut self, d: DeclId) -> R<()> {
        let ast = self.ast;
        if ast.decls.get(d).misc().expl_inst_directive() {
            return Ok(());
        }
        let Some(v) = ast.decls.var(d) else { return Ok(()) };
        // A directive-only explicit instantiation redeclaration (`[extern]
        // template T v<args>;` / `[extern] template T C<args>::m;`) is never a
        // definition; explicit instantiation emission hands over the actual
        // definition instead.
        if ast.decls.get(d).misc().expl_inst_directive() {
            return Ok(());
        }
        // clang `EmitGlobal`: a weak reference produces no output by
        // itself; a use names its target ([`Cg::get_gvar`]).
        if ast.weakref_target(d).is_some() {
            return Ok(());
        }
        // A variable with no run-time object has no storage at namespace
        // scope either, whatever its linkage (`extern constexpr info r`,
        // an exported one of a module interface; spec/codegen.md
        // "Consteval-only variables").
        if self.no_runtime_object(d) {
            return Ok(());
        }
        // [dcl.link]/8: `extern "C" int x;` declares, like `extern`; one
        // with its own `selectany` defines (clang, WP-1745).
        let ext = (v.spec.storage() == VarStorage::Extern || ast.decls.is_single_line_linkage(d))
            && !ast.has_own_selectany(d);
        // [temp.expl.spec]/14: `template<> int C<char>::n;` declares: uses
        // name the external symbol (a later one with an initializer, or
        // another unit, defines it).
        if ext && v.init.is_none() || ast.is_member_spec_declaration(d) {
            return Ok(());
        }
        if matches!(v.templ.get(), Some((TemplLinkKind::Pattern, _))) {
            return Ok(());
        }
        // C tentative definitions (C23 6.9.2p2): the definition with an
        // initializer, else the last tentative one, defines the object;
        // Sema completed that one's type (clang `EmitTentativeDefinition`
        // of `getActingDefinition`, WP-1286). Without an initializer the
        // object is defined at the end of the translation unit, in the
        // order of the first tentative definitions (clang Sema's
        // `TentativeDefinitions`); a reference before then has already
        // placed it in the module (WP-1449).
        if ast.lang_c && v.init.is_none() {
            let init =
                ast.redecls_of(d).any(|r| ast.decls.var(r).is_some_and(|x| x.init.is_some()));
            if init {
                return Ok(());
            }
            let mut tentative = ast.redecls_of(d).filter(|&r| {
                ast.decls.var(r).is_some_and(|x| x.spec.storage() != VarStorage::Extern)
            });
            let last = tentative.next();
            let first = tentative.last().or(last);
            if first == Some(d)
                && let Some(last) = last
            {
                self.c_tentatives.push(last);
            }
            return Ok(());
        }
        self.emit_global_var_def(d)
    }

    /// clang `EmitGlobal` for a variable definition: emitted now, or
    /// deferred to its first use when discardable.
    fn emit_global_var_def(&mut self, d: DeclId) -> R<()> {
        let ast = self.ast;
        let first = ast.first(d);
        // [temp.explicit]/14: an explicit instantiation declaration
        // provides no definition (references name the external symbol).
        // A held end-of-TU instantiation is handed over later (§2a).
        if self.is_explicit_inst_declaration(first) || self.held.contains(&first) {
            return Ok(());
        }
        // Already emitted as a definition (e.g. instantiated at an earlier
        // reference and also named by a later explicit instantiation).
        if self.gvars.get(&first).is_some_and(|&g| {
            let gv = self.m.global(g);
            gv.initializer().is_some() && gv.linkage != Linkage::AvailableExternally
        }) {
            return Ok(());
        }
        if !self.discardable_var(d) || self.var_must_emit(d) {
            if self.owned_by_imported_unit(d) {
                if !self.discardable_var(d) {
                    return Ok(());
                }
                // An internal-linkage variable of an imported named-module
                // unit (`static`, anonymous namespace, GMF `const`, `static
                // inline`, `static thread_local`, etc.) is owned and
                // initialized by that unit's object file (via its `_ZGIW` or
                // `__tls_init`), unless the main unit also parsed it through
                // a shared header (`is_merged_into_main`). Defer it to first
                // use, like `emit_global_fn` does for imported discardable
                // functions, so an importer does not re-run its dynamic
                // initializer or destructor while an exported inline function
                // or template that odr-uses it still finds its definition
                // (WP-4143). Non-internal discardable variables (inline
                // variables, inline static data members, implicit
                // instantiations) keep their eager comdat-keyed guarded
                // initializer so partially-ordered initialization precedes
                // the importer's own (WP-1653).
                if !mangle::is_internal_symbol(ast, d) || ast.modules.is_merged_into_main(d) {
                    return self.emit_var_def(d);
                }
            } else if self.imported_transitive_header_internal_var(d) {
                // Fall through to defer: this header unit was imported only
                // by an imported named-module unit, whose `_ZGIW` runs its
                // internal-linkage initializers.
            } else {
                return self.emit_var_def(d);
            }
        }
        self.note_deferred_init(first, d);
        if self.gvars.contains_key(&first) {
            self.to_emit.push(Def::Decl(d));
        } else {
            self.deferred.insert(first, d);
            if self.deferred_visible_to_alias(d) {
                self.alias_target_needed(first)?;
            }
        }
        Ok(())
    }

    /// Whether `d` is an internal-linkage variable of a header unit that
    /// this compilation reached only through an imported named-module unit
    /// (not directly imported by unit 0 or by another header unit unit 0
    /// imports, and not merged into unit 0's own text).
    pub(crate) fn imported_transitive_header_internal_var(&self, d: DeclId) -> bool {
        let mt = &self.ast.modules;
        if !mt.active || !mangle::is_internal_symbol(self.ast, d) || mt.is_merged_into_main(d) {
            return false;
        }
        let unit = mt.owner(d).unit;
        unit != 0
            && mt
                .units
                .get(usize::from(unit))
                .is_some_and(|u| u.kind == kiln_ast::modules::UnitKind::Header)
            && !self.main_header_units.get(usize::from(unit)).copied().unwrap_or(false)
    }

    /// The definitions Sema instantiated at the end of the translation
    /// unit, handed to `EmitGlobal` in instantiation order (clang's
    /// `PerformPendingInstantiations` calling `HandleTopLevelDecl` for
    /// each, after the TU's declarations and the key-function vtables
    /// of `DefineUsedVTables`, before `EmitDeferred`; §2a).
    fn emit_end_of_tu_instantiations(&mut self) -> R<()> {
        let ast = self.ast;
        for &d in ast.templates.end_of_tu_defs() {
            let first = ast.first(d);
            if !self.held.remove(&first) {
                continue;
            }
            match ast.decls.get(first).kind() {
                DeclKind::Var => {
                    self.held.insert(first);
                    self.emit_instantiated_var(first)?;
                }
                DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                    if let Some(def) = ast.definition(first) {
                        self.emit_global_structor(def)?;
                    }
                }
                // An imported inline `used` function whose body the
                // drain read (`Sema::note_imported_body_used`, WP-1832).
                _ if ast.modules.is_imported_named_unit_decl(first)
                    && self.has_fn_attr(first, kiln_ast::attr::AttrKind::USED) =>
                {
                    if let Some(def) = ast.definition(first) {
                        self.emit_fn_def(def)?;
                    }
                }
                _ => {
                    if let Some(def) = ast.definition(first) {
                        self.emit_global_fn(def)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Hands the definition Sema instantiated for held variable `first`
    /// to `EmitGlobal` (once; §2a).
    fn emit_instantiated_var(&mut self, first: DeclId) -> R<()> {
        let ast = self.ast;
        if !self.held.remove(&first) {
            return Ok(());
        }
        // An imported inline `used` function the importer named
        // (`Sema::note_imported_used_fn`, WP-1825).
        if ast.decls.function(first).is_some() {
            return match ast.definition(first) {
                Some(def) => self.emit_fn_def(def),
                None => Ok(()),
            };
        }
        // The out-of-line definition Sema instantiated, with or without an
        // initializer (`template<class T> T A<T>::s;`).
        let def = self.instantiated_var_def(first).or_else(|| {
            ast.redecls_of(first).filter(|&r| r != first).find(|&r| {
                let n = ast.decls.get(r);
                !n.has(DeclFlags::INVALID)
                    && !n.has(DeclFlags::DEPENDENT_CTX)
                    && ast.decls.var(r).is_some_and(|v| {
                        !matches!(v.templ.get(), Some((TemplLinkKind::Pattern, _)))
                    })
            })
        });
        if let Some(def) = def {
            self.emit_global_var(def)?;
        } else if ast.spec_info(first).is_some() {
            // A variable template specialization is its own definition
            // (also one used before its template's definition; one without
            // an initializer is default-initialized).
            self.emit_global_var(first)?;
        }
        Ok(())
    }

    /// clang `EmitDeferred`.
    pub(crate) fn emit_deferred(&mut self) -> R<()> {
        if !self.deferred_vtables.is_empty() {
            self.emit_deferred_vtables()?;
        }
        let cur = std::mem::take(&mut self.to_emit);
        for def in cur {
            let d = match def {
                Def::Decl(d) => d,
                Def::Structor(d, v) => {
                    self.emit_structor_def(d, v)?;
                    if !self.to_emit.is_empty() || !self.deferred_vtables.is_empty() {
                        self.emit_deferred()?;
                    }
                    continue;
                }
                Def::VarInit(d, g, perform) => {
                    self.emit_var_init_fn(d, g, perform)?;
                    if !self.to_emit.is_empty() || !self.deferred_vtables.is_empty() {
                        self.emit_deferred()?;
                    }
                    continue;
                }
            };
            let first = self.ast.first(d);
            if self.ast.decls.get(d).kind() == DeclKind::Var {
                let still_decl = self
                    .gvars
                    .get(&first)
                    .is_none_or(|&g| self.m.global(g).initializer().is_none());
                if still_decl {
                    self.emit_var_def(d)?;
                }
            } else {
                let still_decl =
                    self.fns.get(&first).is_none_or(|&f| self.m.func(f).is_declaration());
                if still_decl {
                    self.emit_fn_def(d)?;
                }
            }
            if !self.to_emit.is_empty() || !self.deferred_vtables.is_empty() {
                self.emit_deferred()?;
            }
        }
        Ok(())
    }

    // ---- linkage -------------------------------------------------------

    /// The emission rules (spec/abi.md "Emission query") this unit's
    /// linkage decisions are matches over, with its language options.
    pub(crate) fn em(&self) -> Emit<'a> {
        Emit::new(
            self.ast,
            EmissionOpts {
                c: self.opts.c.is_some(),
                gnu89_inline: self.opts.gnu89_inline,
                clang_compat: self.opts.clang_compat,
            },
        )
    }

    /// [`Emit::is_templated`] (spec/abi.md "Emission query").
    pub(crate) fn is_templated(&self, d: DeclId) -> bool {
        self.em().is_templated(d)
    }

    /// [`Emit::is_implicit_instantiation`] (spec/abi.md "Emission query").
    pub(crate) fn is_implicit_instantiation(&self, d: DeclId) -> bool {
        self.em().is_implicit_instantiation(d)
    }

    /// The definition of a function whose definition is emitted on first
    /// use but is not reached by the top-level walk (a member function
    /// defined in its class, an implicit instantiation).
    pub(crate) fn inline_def(&self, first: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        if self.is_explicit_inst_declaration(first) || self.held.contains(&first) {
            return None;
        }
        ast.redecls_of(first).find(|&r| {
            let Some(f) = ast.decls.function(r) else { return false };
            if f.body.is_none() || matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _))) {
                return false;
            }
            if f.spec.is_immediate() {
                return false;
            }
            let in_class = ast.decls.lexical_ctx(r).is_some_and(|c| {
                matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
                )
            });
            // An instantiation kept `available_externally` under an
            // explicit instantiation declaration (a function template
            // specialization with a deduced return type at -O1) is
            // emitted on use, as an implicit one.
            if self.is_implicit_instantiation(r) || self.is_available_externally_fn(first) {
                return true;
            }
            // An in-class definition attached to a named module is not
            // inline ([class.mfct]/1): an importer only declares it,
            // unless it has internal linkage (a member of a local class of
            // a function that is not inline, reached through a deduced
            // return type): its defining unit emits it only where used,
            // so an importer emits its own, as clang (WP-1820).
            in_class
                && (self.fn_is_inline(r) || self.fn_internal(r) || !self.owned_by_imported_unit(r))
        })
    }

    /// The definition of static data member `first` of an implicitly
    /// instantiated class template specialization, or of an implicit
    /// specialization of a member variable template, which no walk of the
    /// translation unit reaches ([temp.inst]/5,7: instantiated when used).
    fn instantiated_var_def(&self, first: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let instantiated = match ast.templ_link(first).get() {
            Some((TemplLinkKind::MemberOfSpecialization, _)) => {
                !self.is_member_explicit_spec(first)
            }
            Some((TemplLinkKind::Specialization, _)) => {
                let ctx = ast.decls.get(first).ctx();
                let in_class = ctx.is_some_and(|c| {
                    matches!(
                        ast.decls.get(c).kind(),
                        DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
                    )
                });
                // An explicit specialization declared in a class template
                // is redeclared with each instantiated class, which the
                // walk does not reach either.
                in_class
                    && ast.spec_info(first).is_some_and(|(_, s)| {
                        s.kind == SpecKind::ImplicitInstantiation
                            || ast.class_scope_specialization_pattern(first).is_some()
                    })
            }
            _ => false,
        };
        if !instantiated || self.is_explicit_inst_declaration(first) || self.held.contains(&first) {
            return None;
        }
        ast.redecls_of(first).find(|&r| {
            let n = ast.decls.get(r);
            let defines = ast.is_var_definition(r)
                || ast.spec_info(r).is_some_and(|(_, i)| {
                    i.kind == SpecKind::ImplicitInstantiation && !ast.is_in_class_static(i.from)
                });
            !n.has(DeclFlags::INVALID)
                && !n.has(DeclFlags::DEPENDENT_CTX)
                && (self.discardable_var(r) || !self.owned_by_imported_unit(r))
                && defines
                && ast
                    .decls
                    .var(r)
                    .is_some_and(|v| !matches!(v.templ.get(), Some((TemplLinkKind::Pattern, _))))
        })
    }

    /// [`Emit::fn_is_inline`] (spec/abi.md "Emission query").
    pub fn fn_is_inline(&self, d: DeclId) -> bool {
        self.em().fn_is_inline(d)
    }

    /// [`Emit::fn_internal`] (spec/abi.md "Emission query").
    pub fn fn_internal(&self, d: DeclId) -> bool {
        self.em().fn_internal(d)
    }

    /// [`Emit::discardable_fn`] (spec/abi.md "Emission query").
    pub(crate) fn discardable_fn(&self, d: DeclId) -> bool {
        self.em().discardable_fn(d)
    }

    pub(crate) fn var_is_inline(&self, d: DeclId) -> bool {
        let ast = self.ast;
        ast.redecls_of(d).any(|r| ast.decls.var(r).is_some_and(|v| v.spec.is_inline()))
    }

    /// clang `getInlineVariableDefinitionKind` → `Strong`: an inline
    /// static data member whose first declaration is not declared
    /// `inline` (it is inline because it is `constexpr`, C++17) and that
    /// has a redeclaration at namespace scope, `constexpr` and not
    /// declared `inline` ([depr.static.constexpr]: the redundant
    /// `constexpr int A::n;`). Its definition is `weak_odr` and emitted
    /// even when unused, so a unit built as C++14, which refers to the
    /// member without defining it, links (WP-1517).
    pub(crate) fn var_strong_inline(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let first = ast.first(d);
        let spec = |r: DeclId| ast.decls.var(r).map(|x| x.spec).unwrap_or_default();
        let written = |r: DeclId| spec(r).is_inline() && !spec(r).is_inline_implied();
        let record =
            |c: DeclId| ast.decls.get(c).kind().payload() == kiln_ast::decl::PayloadClass::Record;
        if !self.var_is_inline(d)
            || written(first)
            || !ast.decls.get(first).ctx().is_some_and(record)
        {
            return false;
        }
        let constexpr_first = spec(first).is_constexpr();
        ast.redecls_of(d).any(|r| {
            let file = ast.decls.lexical_ctx(r).is_some_and(|l| {
                matches!(
                    ast.decls.get(l).kind(),
                    DeclKind::Namespace
                        | DeclKind::TranslationUnit
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            });
            file && !written(r) && (spec(r).is_constexpr() || constexpr_first)
        })
    }

    pub(crate) fn discardable_var(&self, d: DeclId) -> bool {
        // clang `DeclMustBeEmitted`: a `Strong` inline variable is
        // emitted where it is defined, internal or not. An instantiated
        // out-of-class redeclaration (`template<class T> constexpr int B<T>::n;`)
        // stays discardable until odr-used, whereas a user-written top-level
        // redundant redeclaration (`constexpr int O<char>::I<int>::c;`) is emitted.
        let first = self.ast.first(d);
        let written_redecl = self.ast.redecls_of(first).any(|r| {
            r != first && !self.ast.is_in_class_static(r) && self.ast.instantiated_from(r).is_none()
        });
        if self.var_strong_inline(d)
            && (self.var_instantiation_linkage(first).is_none() || written_redecl)
        {
            return false;
        }
        // An explicit instantiation definition is emitted, inline or internal
        // (clang `DeclMustBeEmitted`: `TSK_ExplicitInstantiationDefinition`).
        let inst = self.var_instantiation_linkage(first);
        if inst == Some(Linkage::WeakOdr) {
            return false;
        }
        if mangle::is_internal_symbol(self.ast, d) {
            return true;
        }
        self.var_is_inline(d) || inst == Some(Linkage::LinkOnceOdr)
    }

    /// Whether member `m` of a class template specialization is an
    /// explicit specialization (`template<> void X<int>::f() {}`) or a
    /// user-written out-of-class definition of a member of an instantiated
    /// class-scope explicit specialization ([temp.expl.spec]/5).
    pub(crate) fn is_member_explicit_spec(&self, m: DeclId) -> bool {
        let ast = self.ast;
        let first = ast.first(m);
        ast.member_spec_info(first).is_some_and(|(_, x)| x.kind == SpecKind::ExplicitSpecialization)
            || ast.has_written_out_of_class_member_def(first)
    }

    /// Whether variable or function `first` is under an explicit
    /// instantiation declaration (`extern template`), itself or through
    /// its enclosing class specialization ([temp.explicit]/14: no
    /// definition is provided), or is a GNU inline function
    /// ([`Self::is_gnu_inline_fn`]), and gets no definition here. An
    /// inline function clang would give `GVA_AvailableExternally` and keep
    /// (`shouldEmitFunction`) is the exception
    /// ([`Self::is_available_externally_fn`]).
    pub(crate) fn is_explicit_inst_declaration(&self, first: DeclId) -> bool {
        (self.defined_elsewhere(first) && !self.keeps_available_externally(first))
            || self.explicit_def_imported(first) == Some(true)
    }

    /// [`Emit::explicit_def_imported`] (spec/abi.md "Emission query").
    pub(crate) fn explicit_def_imported(&self, first: DeclId) -> Option<bool> {
        self.em().explicit_def_imported(first)
    }

    /// [`Emit::owned_by_imported_unit`] (spec/abi.md "Emission query").
    pub(crate) fn owned_by_imported_unit(&self, d: DeclId) -> bool {
        self.em().owned_by_imported_unit(d)
    }

    /// clang `GVA_AvailableExternally` kept by `shouldEmitFunction`: an
    /// inline function under an explicit instantiation declaration, or a
    /// GNU inline function, emitted `available_externally` so the
    /// optimizer can inline it (spec/codegen.md "Explicit instantiation
    /// declarations", "GNU inline functions").
    pub(crate) fn is_available_externally_fn(&self, first: DeclId) -> bool {
        self.defined_elsewhere(first)
            && self.keeps_available_externally(first)
            && self.explicit_def_imported(first) != Some(true)
    }

    /// [`Emit::elsewhere_reason`] is `Some` (clang `GVA_AvailableExternally`).
    fn defined_elsewhere(&self, first: DeclId) -> bool {
        self.em().elsewhere_reason(first).is_some()
    }

    /// clang `shouldEmitFunction` for a function under an explicit
    /// instantiation declaration or a GNU inline function: at -O0 only an
    /// inline `always_inline`
    /// one (the O0 pipeline's always-inliner inlines and deletes it, so
    /// the program never references its symbol: libstdc++'s
    /// `std::allocator<char>::allocate` is not exported); at -O1 and above
    /// any one whose definition is still instantiated ([temp.explicit]/12:
    /// an inline function or one with a deduced return type) and that
    /// has no `noinline`. Neither when the function is trivially
    /// recursive ([`Self::is_trivially_recursive`], clang's last check).
    fn keeps_available_externally(&self, first: DeclId) -> bool {
        (self.is_always_inline_fn(first) || self.keeps_inline_definition(first))
            && !self.is_trivially_recursive(first)
    }

    /// [`Self::keeps_available_externally`] for a function without
    /// `always_inline`: optimizing, and the definition is instantiated.
    fn keeps_inline_definition(&self, first: DeclId) -> bool {
        let ast = self.ast;
        let spec_any = |d: DeclId, p: &dyn Fn(kiln_ast::decl::FnSpec) -> bool| {
            ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|f| p(f.spec)))
        };
        // Sema marks an instantiation inline as its pattern is (clang
        // `InstantiateFunctionDefinition` copies `isInlined`).
        let inline = spec_any(first, &|s| {
            s.is_inline() || s.implicit_inline() || s.constexpr_kind() != ConstexprKind::None
        });
        self.opts.optimize()
            && (inline || spec_any(first, &kiln_ast::decl::FnSpec::return_deduced))
            && !self.has_fn_attr(first, kiln_ast::attr::AttrKind::NOINLINE)
    }

    /// An inline function with the `always_inline` attribute (on any
    /// redeclaration; an instantiation carries its pattern's attributes).
    fn is_always_inline_fn(&self, first: DeclId) -> bool {
        self.ast.decls.function(first).is_some()
            && self.fn_is_inline(first)
            && self.has_always_inline_attr(first)
    }

    /// Whether a redeclaration of function `d` carries `always_inline`
    /// and none carries `noinline` or `optnone` (clang
    /// `SetLLVMFunctionAttributesForDefinition`: `noinline` wins, and
    /// `optnone` overrides `always_inline`; the definition gets
    /// `alwaysinline` instead of `noinline optnone`).
    pub(crate) fn has_always_inline_attr(&self, d: DeclId) -> bool {
        use kiln_ast::attr::AttrKind as K;
        self.has_fn_attr(d, K::ALWAYS_INLINE)
            && !self.has_fn_attr(d, K::NOINLINE)
            && !self.has_fn_attr(d, K::OPTNONE)
    }

    /// The `inline` part of a definition's attributes (clang
    /// `SetLLVMFunctionAttributesForDefinition`). `optnone` on a
    /// redeclaration, or -O0 without `minsize` / `always_inline`, gives
    /// `noinline optnone` (an `optnone` attribute overrides `always_inline`
    /// and `minsize`); otherwise `naked` gives `noinline`, `always_inline`
    /// gives `alwaysinline` (`noinline` alone when `noinline` is also
    /// present), -O0 or `-fno-inline` gives `noinline` (at -O0, a `minsize`
    /// function), and above -O0 a `noinline` function keeps `noinline` and
    /// an `inline`-specified one
    /// (on a redeclaration or one of its template pattern's) gets
    /// `inlinehint`. [`Self::def_opt_attrs`] adds `naked`, `minsize` and
    /// `optsize`.
    pub(crate) fn def_inline_attrs(&self, d: DeclId) -> DefInline {
        use kiln_ast::attr::AttrKind as K;
        let noinline = self.has_fn_attr(d, K::NOINLINE);
        let optnone = self.has_fn_attr(d, K::OPTNONE);
        let always = self.has_fn_attr(d, K::ALWAYS_INLINE);
        let should_optnone = !self.opts.optimize() && !always && !self.has_fn_attr(d, K::MINSIZE);
        if optnone || should_optnone {
            DefInline::OptNone
        } else if self.has_fn_attr(d, K::NAKED) {
            DefInline::NoInline
        } else if always {
            if noinline { DefInline::NoInline } else { DefInline::Always }
        } else if !self.opts.optimize() || noinline || self.opts.no_inline {
            DefInline::NoInline
        } else if self.inline_specified(d) {
            DefInline::Hint
        } else {
            DefInline::Plain
        }
    }

    /// The `naked`, `optsize` and `minsize` attributes of definition `d`
    /// whose inlining attributes are `inline` (clang
    /// `SetLLVMFunctionAttributesForDefinition`): `naked` from the
    /// attribute; without an `optnone` attribute, `cold` adds `optsize`
    /// unless the definition is `optnone` by -O0, and `minsize` adds
    /// `minsize`.
    pub(crate) fn def_opt_attrs(&self, d: DeclId, inline: DefInline, out: &mut Vec<Attr>) {
        use kiln_ast::attr::AttrKind as K;
        if self.has_fn_attr(d, K::NAKED) {
            out.push(Attr::Flag(AttrKind::Naked));
        }
        if self.has_fn_attr(d, K::OPTNONE) {
            return;
        }
        if self.has_fn_attr(d, K::COLD) && inline != DefInline::OptNone {
            out.push(Attr::Flag(AttrKind::OptimizeForSize));
        }
        if self.has_fn_attr(d, K::MINSIZE) {
            out.push(Attr::Flag(AttrKind::MinSize));
        }
    }

    /// clang `isInlineSpecified` on a redeclaration of function `d` or of
    /// its template instantiation pattern (an implicit `inline` — a
    /// class-member definition, `constexpr` — does not count).
    fn inline_specified(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let spec = |f: DeclId| {
            ast.redecls_of(f).any(|r| ast.decls.function(r).is_some_and(|x| x.spec.is_inline()))
        };
        let first = ast.first(d);
        let explicit_spec = (ast.spec_info(first).map(|(_, s)| s.kind)
            == Some(SpecKind::ExplicitSpecialization)
            && ast.class_scope_specialization_pattern(first).is_none())
            || self.is_member_explicit_spec(first);
        spec(d) || (!explicit_spec && ast.instantiated_from(first).is_some_and(spec))
    }

    /// Whether `d` or a declaration before it has `target_version`
    /// (clang's attribute is inherited by later redeclarations only).
    fn target_version_so_far(&self, d: DeclId) -> bool {
        let ast = self.ast;
        std::iter::successors(Some(d), |&x| ast.prev(x)).any(|r| {
            ast.lists
                .iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r))
                .any(|a| ast.attrs.get(a).kind == kiln_ast::attr::AttrKind::TARGET_VERSION)
        })
    }

    /// [`Emit::has_fn_attr`] (spec/abi.md "Emission query").
    pub(crate) fn has_fn_attr(&self, d: DeclId, k: kiln_ast::attr::AttrKind) -> bool {
        self.em().has_fn_attr(d, k)
    }

    /// [`Emit::is_explicit_inst_definition`] (spec/abi.md "Emission query").
    pub(crate) fn is_explicit_inst_definition(&self, first: DeclId) -> bool {
        self.em().is_explicit_inst_definition(first)
    }

    /// The explicit instantiation kind that governs variable or function
    /// `first`: its own, else that of the innermost explicitly
    /// instantiated or specialized enclosing class (clang propagates the
    /// class's kind to its members in `InstantiateClassMembers`).
    /// `None` when implicit or an explicit specialization.
    pub(crate) fn explicit_inst_kind(&self, first: DeclId) -> Option<SpecKind> {
        self.ast.governing_explicit_inst_kind_compat(first, self.opts.clang_compat)
    }

    // ---- types ---------------------------------------------------------

    /// The IR type of `t`.
    pub fn ir(&mut self, t: &IrType) -> LTy {
        match t {
            IrType::Void => LTy::VOID,
            IrType::Int(1) => LTy::I1,
            IrType::Int(8) => LTy::I8,
            IrType::Int(16) => LTy::I16,
            IrType::Int(32) => LTy::I32,
            IrType::Int(64) => LTy::I64,
            IrType::Int(128) => LTy::I128,
            IrType::Int(n) => self.m.types.int(*n),
            IrType::Ptr => LTy::PTR,
            IrType::PtrAs(n) => self.m.types.ptr(*n),
            IrType::Half => LTy::HALF,
            IrType::BFloat => LTy::BFLOAT,
            IrType::Float => LTy::FLOAT,
            IrType::Double => LTy::DOUBLE,
            IrType::X86Fp80 => LTy::X86_FP80,
            IrType::Fp128 => LTy::FP128,
            IrType::Array(e, n) => {
                let e = self.ir(e);
                self.m.types.array(e, *n)
            }
            IrType::Vector(e, n) => {
                let e = self.ir(e);
                self.m.types.vector(e, u32::try_from(*n).unwrap_or(u32::MAX))
            }
            IrType::ScalableVector(e, n) => {
                let e = self.ir(e);
                self.m.types.scalable_vector(e, u32::try_from(*n).unwrap_or(u32::MAX))
            }
            IrType::TargetExt(name) => self.m.types.target_ext(name),
            IrType::Record(d) => self.record_ty(*d),
            IrType::RecordBase(d) => {
                let first = self.ast.first(*d);
                self.record_ty(first);
                self.named_base.get(&first).copied().unwrap_or_else(|| self.record_ty(first))
            }
            IrType::Struct(fs, packed) => {
                let fs: Vec<LTy> = fs.iter().map(|x| self.ir(x)).collect();
                self.m.types.struct_literal(&fs, *packed)
            }
        }
    }

    /// The named struct type of record `d`.
    pub fn record_ty(&mut self, d: DeclId) -> LTy {
        let first = self.ast.first(d);
        if let Some(&t) = self.named.get(&first) {
            return t;
        }
        let name = self.record_ty_name(first);
        let t = self.m.types.named_struct(&name);
        self.named.insert(first, t);
        let rec = self.tys.record(first).clone();
        let fields: Vec<LTy> = rec.members.iter().map(|x| self.ir(x)).collect();
        // clang `ComputeRecordLayout`: the base-subobject type is created
        // before the complete type's body is filled in.
        if let Some(bm) = &rec.base_members {
            // `addRecordTypeName(D, BaseTy, ".base")` spells the record's
            // own name, uniquified on its own (an empty non-POD class
            // consumes a counter value for an unused `.base`).
            let bt = self.m.types.named_struct(&format!("{name}.base"));
            self.named_base.insert(first, bt);
            let bf: Vec<LTy> = bm.iter().map(|x| self.ir(x)).collect();
            let _ = self.m.types.set_body(bt, &bf, rec.packed);
        }
        let _ = self.m.types.set_body(t, &fields, rec.packed);
        t
    }

    /// clang `addRecordTypeName`: the IR name of class `first` (an
    /// unnamed class without a typedef name for linkage is plain `anon`;
    /// LLVM uniquifies a repeated name with one module-wide counter).
    fn record_ty_name(&self, first: DeclId) -> String {
        let leaf = if mangle::decl_name(self.ast, first).is_empty() {
            "anon".to_owned()
        } else {
            self.qualified_name(first)
        };
        format!("{}.{leaf}", record_kind_prefix(self.ast, first))
    }

    pub(crate) fn qualified_name(&self, d: DeclId) -> String {
        let ast = self.ast;
        let is_fn = |k: DeclKind| {
            matches!(
                k,
                DeclKind::Function
                    | DeclKind::CXXMethod
                    | DeclKind::CXXConstructor
                    | DeclKind::CXXDestructor
                    | DeclKind::CXXConversion
            )
        };
        let leaf = || {
            let s = mangle::decl_name(ast, d);
            if s.is_empty() { "anon".to_owned() } else { s }
        };
        let parent_of = |x: DeclId| {
            let n = ast.decls.get(x);
            match n.kind() {
                // A namespace reopened through an inline namespace set prints
                // under its lexical parent, as clang's `printQualifiedName`
                // does (`struct.A::R::U`, spec/sema.md §4.6).
                DeclKind::Namespace => ast.decls.lexical_ctx(x).or(n.ctx()),
                // A non-template tag with a definition prints under its
                // definition's semantic context (`struct.L::C`, not
                // `struct.L::v1::C`; WP-4292). `ast.definition(x)` returns
                // `Some(x)` when `x` has no redeclaration group (and `None`
                // when a redeclaration group has no definition).
                DeclKind::CXXRecord | DeclKind::Enum
                    if ast.described_template(x).is_none() && ast.spec_info(x).is_none() =>
                {
                    let def = ast.definition(x).unwrap_or(x);
                    ast.decls.get(def).ctx()
                }
                _ => n.ctx(),
            }
        };
        // clang `printQualifiedName` on a function-local declaration
        // prints only its name.
        let mut ctx = parent_of(d);
        while let Some(c) = ctx {
            match ast.decls.get(c).kind() {
                DeclKind::LinkageSpec | DeclKind::Export => ctx = ast.decls.get(c).ctx(),
                k if is_fn(k) => return leaf(),
                _ => break,
            }
        }
        let mut parts = vec![leaf()];
        let mut cur = parent_of(d);
        while let Some(x) = cur {
            let n = ast.decls.get(x);
            match n.kind() {
                DeclKind::TranslationUnit => break,
                DeclKind::LinkageSpec | DeclKind::Export => {}
                DeclKind::Namespace => {
                    let s = mangle::decl_name(ast, x);
                    parts.push(if s.is_empty() { "(anonymous namespace)".to_owned() } else { s });
                }
                k if is_fn(k) => {
                    let mut s = mangle::decl_name(ast, x);
                    s.push('(');
                    if let Some(p) = n.ty().and_then(|t| ast.types.proto(t).copied()) {
                        let ps = ast.types.params(&p);
                        for (i, &q) in ps.iter().enumerate() {
                            if i > 0 {
                                s.push_str(", ");
                            }
                            s.push_str(&print_type(&ast.types, ast, q, PrintOptions::SUGARED));
                        }
                        if p.variadic() {
                            s.push_str(if ps.is_empty() { "..." } else { ", ..." });
                        }
                    }
                    s.push(')');
                    parts.push(s);
                }
                _ => {
                    let mut s = mangle::decl_name(ast, x);
                    // An enclosing class template specialization prints
                    // with its arguments (`A<B>::In`).
                    if !s.is_empty()
                        && let Some(l) = ast.spec_print_args(x)
                    {
                        kiln_ast::types::write_arg_list(&ast.types, ast, l, &mut s);
                    }
                    parts.push(if s.is_empty() {
                        format!("(anonymous {})", record_kind_prefix(ast, x))
                    } else {
                        s
                    });
                }
            }
            cur = parent_of(x);
        }
        parts.reverse();
        parts.join("::")
    }

    /// The IR type of a value of type `q` (`ConvertType`).
    pub fn lty(&mut self, q: QualType) -> LTy {
        let t = self.tys.convert(q);
        self.ir(&t)
    }

    /// The in-memory IR type of `q` (`ConvertTypeForMem`).
    pub fn mty(&mut self, q: QualType) -> LTy {
        let t = self.tys.convert_mem(q);
        self.ir(&t)
    }

    /// The IR type a value of type `q` is loaded and stored as
    /// (`convertTypeForLoadStore`): `iN` of a `_BitInt`'s ABI size where
    /// its in-memory type is a byte array, else [`Self::mty`].
    pub fn lsty(&mut self, q: QualType) -> LTy {
        let t = self.tys.convert_load_store(q);
        self.ir(&t)
    }

    /// `sizeof` and `alignof` of `q`.
    pub fn size_align(&mut self, q: QualType) -> (u64, u64) {
        let l = self.tys.layouter().type_layout(q);
        (l.size, l.align)
    }

    /// clang `EmitDeclInvariant`, the tail of `EmitCXXGlobalVarDeclInit`:
    /// after the dynamic initialization of variable `d` of type `ty` at
    /// global `g`, an object of constant storage (clang
    /// `isConstantStorage(Ctx, true, !NeedsDtor)`: `const`, or an array
    /// of `const`, with no `mutable` member and needing no destruction)
    /// never changes again, so `-O1` and above mark it with
    /// `llvm.invariant.start` ([dcl.type.cv]/4; spec/codegen.md
    /// "Invariant globals").
    pub(crate) fn emit_decl_invariant(&mut self, d: DeclId, ty: QualType, g: GlobalId) {
        let ast = self.ast;
        if !self.opts.optimize()
            || ast.types.is_reference(ty)
            || !ast.types.effective_quals(ty).is_const()
            || has_mutable(ast, ty)
            || self.var_destructed_class(d, ty).is_some()
        {
            return;
        }
        let f = kiln_llvm::intrinsics::invariant_start(&mut self.m);
        let fn_ty = self.m.func(f).ty();
        let width = self.size_align(ty).0;
        let size = V::C(self.m.const_int(LTy::I64, i128::from(width)));
        let callee = V::C(Value::func(f));
        let opts = Box::default();
        let args = vec![size, V::C(gval(g))];
        self.f.fir.push(Op::Call { fn_ty, callee, args, opts }, LTy::PTR);
    }

    /// The referee of a reference type.
    pub fn referee(&self, q: QualType) -> Option<QualType> {
        match self.ast.types.canonical_view(q) {
            TypeView::LValueRef(p) | TypeView::RValueRef(p) => Some(p),
            _ => None,
        }
    }

    /// clang `getMinimumObjectSize` and `getNaturalTypeAlignment(T,
    /// forPointeeType)` of an object reached through a pointer or
    /// reference: `(dereferenceable bytes, alignment)`, the size `None` for
    /// an incomplete type (whose alignment is 1, except an array of unknown
    /// bound, aligned as its element: `getTypeAlignInChars`). Classes use
    /// their non-virtual size and alignment.
    pub fn pointee_layout(&mut self, p: QualType) -> (Option<u64>, u64) {
        let ast = self.ast;
        match ast.types.canonical_view(p) {
            // getMinimumClassObjectSize / getClassPointerAlignment: a
            // final class is known to be a complete object.
            TypeView::Record(d) => self.this_layout(d),
            TypeView::IncompleteArray(e) => (None, self.size_align(e).1),
            TypeView::Function(_) => (None, 1),
            _ if ast.types.is_void(p) => (None, 1),
            _ => {
                let (s, a) = self.size_align(p);
                (Some(s), a)
            }
        }
    }

    /// The `dereferenceable` size and alignment of `this` pointing to an
    /// object of class `rd` (clang `getMinimumClassObjectSize` and
    /// `getClassPointerAlignment`).
    pub fn this_layout(&mut self, rd: DeclId) -> (Option<u64>, u64) {
        match self.ast.definition(rd) {
            // A class completed after the top-level declaration being
            // emitted is incomplete.
            Some(def) if !self.class_incomplete_now(def) => {
                let fin = self.class_is_final(def);
                let eff = fin || self.dtor_is_final(def);
                let l = self.tys.layouter().record(def);
                let size = if eff { l.size } else { l.nv_size.max(1) };
                let align = if eff { l.align } else { l.nv_align };
                (Some(size), u64::from(align))
            }
            _ => (None, 1),
        }
    }

    /// The class has the `final` class-virt-specifier (clang
    /// `hasAttr<FinalAttr>`).
    pub fn class_is_final(&self, def: DeclId) -> bool {
        self.ast.decls.record(def).is_some_and(|r| r.defn.contains(DefinitionBits::FINAL))
    }

    /// The destructor is declared `final` (the rest of clang
    /// `isEffectivelyFinal`).
    pub(crate) fn dtor_is_final(&self, def: DeclId) -> bool {
        self.ast
            .destructor(def)
            .and_then(|d| self.ast.decls.function(d))
            .is_some_and(|f| f.spec.is_final())
    }

    /// clang `ConstructAttributeList` for a reference parameter or return:
    /// `nonnull align A dereferenceable(N)` (no `nonnull` under
    /// `-fno-delete-null-pointer-checks`, nor for a referee in a nonzero
    /// LLVM address space, where null may be valid).
    fn ref_attrs(&mut self, q: QualType, out: &mut Vec<Attr>) {
        let Some(p) = self.referee(q) else { return };
        if !self.opts.null_pointer_is_valid && self.ast.types.addr_space(p).llvm() == 0 {
            out.push(Attr::Flag(AttrKind::NonNull));
        }
        if self.ast.types.is_function(p) {
            return;
        }
        let (size, align) = self.pointee_layout(p);
        if let Some(n) = size.filter(|&n| n > 0) {
            out.push(Attr::Dereferenceable(n));
        }
        out.push(Attr::Align(align));
    }

    pub fn is_bool(&self, q: QualType) -> bool {
        matches!(self.ast.types.canonical_view(q), TypeView::Builtin(BuiltinType::Bool))
    }

    /// clang `hasBooleanRepresentation`: `bool`, or an enumeration whose
    /// underlying type is `bool` (an `i1` value in an `i8` object).
    pub fn has_bool_rep(&self, q: QualType) -> bool {
        kiln_abi::irtype::has_boolean_representation(self.ast, q)
    }

    /// [`Cg::has_bool_rep`], seeing through `_Atomic` (the memory form of
    /// an `_Atomic(bool)` is `i8` too).
    pub fn is_bool_value(&self, q: QualType) -> bool {
        match self.ast.types.canonical_view(q) {
            TypeView::Atomic(v) => self.has_bool_rep(v),
            _ => self.has_bool_rep(q),
        }
    }

    pub fn is_signed(&self, q: QualType) -> bool {
        kiln_abi::irtype::is_signed_or_enum(self.ast, q, self.target)
    }

    // ---- signatures ----------------------------------------------------

    /// The lowered signature of function type `fty`.
    pub fn sig(&mut self, fty: QualType, extern_c: bool) -> Sig {
        self.sig_this(fty, extern_c, None)
    }

    /// The lowered signature of function type `fty` with an implicit
    /// object parameter of type `this*` when `this` is set.
    pub fn sig_this(&mut self, fty: QualType, extern_c: bool, this: Option<DeclId>) -> Sig {
        let variadic = self.ast.types.proto(fty).expect("function prototype").variadic();
        self.sig_this_va(fty, extern_c, this, variadic)
    }

    /// [`Cg::sig_this`], variadic as `variadic` says (a C definition
    /// without a prototype is not).
    pub(crate) fn sig_this_va(
        &mut self,
        fty: QualType,
        extern_c: bool,
        this: Option<DeclId>,
        variadic: bool,
    ) -> Sig {
        let ast = self.ast;
        let p = *ast.types.proto(fty).expect("function prototype");
        let params: Vec<QualType> = ast.types.params(&p).to_vec();
        let ret = p.ret();
        let nothrow = ast.types.exc_spec(&p).is_nothrow();
        let (cc, no_csr) = (p.info().cc(), p.info().no_caller_saved_regs());
        let sme = p.info().sme();
        let abis = ast.types.param_abi_list(p.info());
        let info =
            self.classify(ret, &params, params.len(), !extern_c, this.is_some(), cc, variadic);
        let fn_ty = self.fn_type(&info, this.is_some(), variadic);
        Sig { info, fn_ty, ret, params, nothrow, this, vtt: false, cc, no_csr, sme, abis }
    }

    /// WP-803: `sig` (of function type `fty`, variadic extras included)
    /// with a hidden `size_t` parameter after each `pass_object_size`
    /// parameter `ps` (clang `appendParameterTypes` /
    /// `getExtParameterInfos`).
    pub(crate) fn with_object_sizes(
        &mut self,
        sig: Sig,
        fty: QualType,
        ps: &[(usize, u32, bool)],
        extern_c: bool,
    ) -> Sig {
        if ps.is_empty() {
            return sig;
        }
        let ast = self.ast;
        let p = *ast.types.proto(fty).expect("function prototype");
        let size_q = QualType::unqual(ast.types.target().size_t);
        let mut all = Vec::with_capacity(sig.params.len() + ps.len());
        let mut abis = Vec::new();
        for (i, &q) in sig.params.iter().enumerate() {
            all.push(q);
            if !sig.abis.is_empty() {
                abis.push(sig.abis.get(i).copied().unwrap_or_default());
            }
            if ps.iter().any(|o| o.0 == i) {
                all.push(size_q);
                if !sig.abis.is_empty() {
                    abis.push(ParamAbi::Ordinary);
                }
            }
        }
        let n = ast.types.params(&p).len() + ps.len();
        let t = sig.this.is_some();
        let (cc, va) = (sig.cc, p.variadic());
        let info = self.classify(sig.ret, &all, n, !extern_c, t, cc, va);
        let decl_info = self.classify(sig.ret, &all[..n], n, !extern_c, t, cc, va);
        let fn_ty = self.fn_type(&decl_info, t, p.variadic());
        Sig { info, fn_ty, params: all, abis, ..sig }
    }

    /// The signature of a runtime library call `ret(params...)` that
    /// cannot throw and has no target declaration (clang
    /// `arrangeFreeFunctionCall` of a `noexcept` prototype; the `_Complex`
    /// multiplication and division routines).
    pub(crate) fn libcall_sig(&mut self, ret: QualType, params: &[QualType]) -> Sig {
        let info = self.classify(ret, params, params.len(), true, false, CallConv::Default, false);
        let fn_ty = self.fn_type(&info, false, false);
        Sig {
            info,
            fn_ty,
            ret,
            params: params.to_vec(),
            nothrow: true,
            this: None,
            vtt: false,
            cc: CallConv::Default,
            no_csr: false,
            sme: 0,
            abis: Vec::new(),
        }
    }

    /// clang `arrangeLLVMFunctionInfo`: classifies `this` (when present)
    /// with the parameters, then splits it off.
    #[allow(clippy::too_many_arguments, reason = "clang's CGFunctionInfo inputs")]
    fn classify(
        &mut self,
        ret: QualType,
        params: &[QualType],
        n_required: usize,
        strict_return: bool,
        this: bool,
        cc: CallConv,
        variadic: bool,
    ) -> CallInfo {
        // clang `HasStrictReturn`: C++ only.
        let strict_return = strict_return && !self.ast.lang_c;
        if !this {
            return classify_call(
                &mut self.tys,
                ret,
                params,
                n_required,
                strict_return,
                cc,
                variadic,
            );
        }
        let mut all = Vec::with_capacity(params.len() + 1);
        all.push(self.void_ptr);
        all.extend_from_slice(params);
        let mut info =
            classify_call(&mut self.tys, ret, &all, n_required + 1, strict_return, cc, variadic);
        info.args.remove(0);
        info
    }

    /// The signature of a call with the given argument types (variadic
    /// extras appended).
    pub fn call_sig(&mut self, fty: QualType, extern_c: bool, args: &[QualType]) -> Sig {
        self.call_sig_this(fty, extern_c, args, None)
    }

    /// [`Cg::call_sig`] with an implicit object argument.
    pub fn call_sig_this(
        &mut self,
        fty: QualType,
        extern_c: bool,
        args: &[QualType],
        this: Option<DeclId>,
    ) -> Sig {
        let ast = self.ast;
        let p = *ast.types.proto(fty).expect("function prototype");
        // clang `arrangeFreeFunctionCall`: a call through a C function
        // type without a prototype requires every (promoted) argument, so
        // the call's IR type is not variadic.
        let no_proto = p.info().no_proto();
        let params: Vec<QualType> =
            if no_proto { args.to_vec() } else { ast.types.params(&p).to_vec() };
        let ret = p.ret();
        let mut all = params.clone();
        all.extend_from_slice(&args[params.len().min(args.len())..]);
        let t = this.is_some();
        let (cc, no_csr) = (p.info().cc(), p.info().no_caller_saved_regs());
        let va = p.variadic() && !no_proto;
        let info = self.classify(ret, &all, params.len(), !extern_c, t, cc, va);
        let decl_info = self.classify(ret, &params, params.len(), !extern_c, t, cc, va);
        let fn_ty = self.fn_type(&decl_info, t, va);
        let nothrow = ast.types.exc_spec(&p).is_nothrow();
        let sme = p.info().sme();
        let abis = ast.types.param_abi_list(p.info());
        Sig { info, fn_ty, ret, params: all, nothrow, this, vtt: false, cc, no_csr, sme, abis }
    }

    /// `sig` without its parameters (only `this`, and the VTT if any,
    /// remain): clang `inheritingCtorHasParams` false.
    pub(crate) fn without_params(&mut self, mut sig: Sig) -> Sig {
        let vtt = sig.vtt;
        sig.params.clear();
        sig.info.args.clear();
        sig.fn_ty = self.fn_type(&sig.info, sig.this.is_some(), false);
        sig.vtt = false;
        if vtt { self.with_vtt(sig) } else { sig }
    }

    /// `sig` with a VTT parameter after `this`.
    pub(crate) fn with_vtt(&mut self, mut sig: Sig) -> Sig {
        if sig.vtt {
            return sig;
        }
        let Some((ret, ps, variadic)) = self.m.types.function_info(sig.fn_ty) else {
            return sig;
        };
        let mut ps = ps.to_vec();
        let at = usize::from(sig.sret()) + 1;
        ps.insert(at, LTy::PTR);
        sig.fn_ty = self.m.types.function(ret, &ps, variadic);
        sig.vtt = true;
        sig
    }

    fn fn_type(&mut self, info: &CallInfo, this: bool, variadic: bool) -> LTy {
        let mut ps = Vec::new();
        let rt = match &info.ret.kind {
            ArgKind::Direct { coerce, .. } | ArgKind::Extend { coerce, .. } => self.ir(coerce),
            ArgKind::Indirect { .. } => {
                ps.push(LTy::PTR);
                LTy::VOID
            }
            ArgKind::Ignore => LTy::VOID,
            ArgKind::CoerceAndExpand { parts, .. } => {
                let t = Self::expand_ret_type(parts);
                self.ir(&t)
            }
        };
        if this {
            ps.push(LTy::PTR);
        }
        for a in &info.args {
            match &a.kind {
                k @ ArgKind::Direct { flatten: true, .. } if self.flat_fields(k).is_some() => {
                    for f in self.flat_fields(k).map(|f| f.0).unwrap_or_default() {
                        let t = self.ir(&f);
                        ps.push(t);
                    }
                }
                ArgKind::Direct { coerce, .. } | ArgKind::Extend { coerce, .. } => {
                    let t = self.ir(coerce);
                    ps.push(t);
                }
                ArgKind::Indirect { .. } => ps.push(LTy::PTR),
                ArgKind::Ignore => {}
                ArgKind::CoerceAndExpand { parts, .. } => {
                    for p in parts {
                        let t = self.ir(p);
                        ps.push(t);
                    }
                }
            }
        }
        self.m.types.function(rt, &ps, variadic)
    }

    /// clang `getUnpaddedCoerceAndExpandType`: a value is returned as its
    /// one part or a literal struct of its parts, packed for a pure
    /// scalable type, not for a Swift value (`getCoerceAndExpandTypes`).
    pub(crate) fn expand_ret_type(parts: &[IrType]) -> IrType {
        if let [p] = parts {
            return p.clone();
        }
        let sve = parts.iter().any(|p| matches!(p, IrType::ScalableVector(..)));
        IrType::Struct(parts.to_vec(), sve)
    }

    /// The return and parameter attributes of `sig` (`ConstructAttributeList`).
    pub fn sig_attrs(
        &mut self,
        sig: &Sig,
        n_args: usize,
        def: bool,
    ) -> (AttrSetId, Vec<AttrSetId>) {
        let mut ret = Vec::new();
        let mut params = Vec::new();
        match &sig.info.ret.kind {
            ArgKind::Indirect { align, .. } => {
                let t = self.mty(sig.ret);
                let mut a = vec![Attr::Flag(AttrKind::DeadOnUnwind)];
                if def {
                    a.push(Attr::Flag(AttrKind::NoAlias));
                }
                a.push(Attr::Flag(AttrKind::Writable));
                a.push(Attr::SRet(t));
                a.push(Attr::Align(*align));
                params.push(self.m.attr_set(&a));
            }
            ArgKind::Extend { signed, .. } => {
                if sig.info.ret.noundef {
                    ret.push(Attr::Flag(AttrKind::NoUndef));
                }
                ret.push(Attr::Flag(if *signed { AttrKind::SExt } else { AttrKind::ZExt }));
            }
            ArgKind::Direct { coerce, .. } => {
                if sig.info.ret.noundef {
                    ret.push(Attr::Flag(AttrKind::NoUndef));
                }
                self.ref_attrs(sig.ret, &mut ret);
                ret.extend(self.no_fp_class(sig.ret, coerce, false));
            }
            // A Swift vector (`DetermineNoUndef` is kind-independent).
            ArgKind::CoerceAndExpand { .. } => {
                if sig.info.ret.noundef {
                    ret.push(Attr::Flag(AttrKind::NoUndef));
                }
            }
            ArgKind::Ignore => {}
        }
        if let Some(t) = sig.this {
            // ConstructAttributeList: `nonnull dereferenceable(N) align A`
            // on `this` (the minimum object size and class pointer
            // alignment), plus `noundef`; `dereferenceable_or_null(N)`
            // without `nonnull` under `-fno-delete-null-pointer-checks`.
            let (size, align) = self.this_layout(t);
            let mut s = vec![Attr::Flag(AttrKind::NoUndef)];
            if self.opts.null_pointer_is_valid {
                s.extend(size.map(Attr::DereferenceableOrNull));
            } else {
                s.push(Attr::Flag(AttrKind::NonNull));
                s.extend(size.map(Attr::Dereferenceable));
            }
            s.push(Attr::Align(align));
            params.push(self.m.attr_set(&s));
        }
        if sig.vtt {
            params.push(self.m.attr_set(&[Attr::Flag(AttrKind::NoUndef)]));
        }
        let mut used_sret = sig.sret();
        for (i, a) in sig.info.args.iter().take(n_args).enumerate() {
            let mut s = Vec::new();
            if a.noundef {
                s.push(Attr::Flag(AttrKind::NoUndef));
            }
            self.ref_attrs(sig.params[i], &mut s);
            if let Some(&abi) = sig.abis.get(i) {
                self.param_abi_attrs(sig, i, abi, &mut used_sret, &mut s);
            }
            if let ArgKind::Direct { coerce, flatten, .. } = &a.kind {
                s.extend(self.no_fp_class(sig.params[i], coerce, *flatten));
            }
            match &a.kind {
                ArgKind::Extend { signed, .. } => {
                    s.push(Attr::Flag(if *signed { AttrKind::SExt } else { AttrKind::ZExt }));
                }
                ArgKind::Indirect { byval: true, align } => {
                    let t = self.mty(sig.params[i]);
                    s.push(Attr::ByVal(t));
                    s.push(Attr::Align(*align));
                }
                // clang 21+: the callee owns an indirect argument the caller
                // does not destroy: a trivially destructible one, or one
                // destroyed in the callee (`[[clang::trivial_abi]]`,
                // `isParamDestroyedInCallee`), a variadic one included
                // (spec/codegen.md §6a; LLVM 21+ syntax; WP-774).
                ArgKind::Indirect { byval: false, .. }
                    if self.opts.clang_compat >= 22
                        && self.opts.llvm_major >= 21
                        && (self.destructed_class(sig.params[i]).is_none()
                            || kiln_abi::call::is_destroyed_in_callee(self.ast, sig.params[i])) =>
                {
                    s.push(Attr::Flag(AttrKind::DeadOnReturn));
                }
                ArgKind::Direct { align: Some(n), .. } => s.push(Attr::AlignStack(*n)),
                k @ ArgKind::Direct { flatten: true, .. } if self.flat_fields(k).is_some() => {
                    let n = self.flat_fields(k).map_or(1, |f| f.0.len());
                    for _ in 1..n {
                        params.push(self.m.attr_set(&s));
                    }
                }
                ArgKind::CoerceAndExpand { parts, .. } => {
                    for _ in 1..parts.len() {
                        params.push(self.m.attr_set(&s));
                    }
                }
                ArgKind::Ignore => continue,
                _ => {}
            }
            params.push(self.m.attr_set(&s));
        }
        let ret = self.m.attr_set(&ret);
        (ret, params)
    }

    /// The attributes of parameter `i` of `sig` with Swift parameter ABI
    /// `abi` (clang `ConstructAttributeList`'s `ParameterABI` switch):
    /// `swiftself`, `swiftasync`, `swifterror`, or for an indirect result
    /// `noalias`, `sret` when the function returns `void` and has no
    /// other (`used_sret`), and the pointee's `dereferenceable` and
    /// `align` when it is complete.
    fn param_abi_attrs(
        &mut self,
        sig: &Sig,
        i: usize,
        abi: ParamAbi,
        used_sret: &mut bool,
        s: &mut Vec<Attr>,
    ) {
        match abi {
            ParamAbi::Ordinary => {}
            ParamAbi::SwiftContext => s.push(Attr::Flag(AttrKind::SwiftSelf)),
            ParamAbi::SwiftAsyncContext => s.push(Attr::Flag(AttrKind::SwiftAsync)),
            ParamAbi::SwiftErrorResult => s.push(Attr::Flag(AttrKind::SwiftError)),
            ParamAbi::SwiftIndirectResult => {
                let q = sig.params[i];
                if !*used_sret && self.ast.types.is_void(sig.ret) {
                    let t = self.mty(q);
                    s.push(Attr::SRet(t));
                    *used_sret = true;
                }
                s.push(Attr::Flag(AttrKind::NoAlias));
                let pointee = match self.ast.types.canonical_view(q) {
                    TypeView::Pointer(p) | TypeView::LValueRef(p) | TypeView::RValueRef(p) => {
                        Some(p)
                    }
                    _ => None,
                };
                if let Some((size, align)) = pointee.and_then(|p| self.complete_layout(p)) {
                    // Replacing a reference's own (clang's `AttrBuilder`).
                    s.retain(|a| !matches!(a, Attr::Dereferenceable(_) | Attr::Align(_)));
                    s.push(Attr::Dereferenceable(size));
                    s.push(Attr::Align(align));
                }
            }
        }
    }

    /// The size and alignment of `p` when it is a complete object type
    /// of constant size (clang `!isIncompleteType() &&
    /// isConstantSizeType()` then `getTypeInfoInChars`).
    fn complete_layout(&mut self, p: QualType) -> Option<(u64, u64)> {
        let ast = self.ast;
        match ast.types.canonical_view(p) {
            TypeView::Record(d) => {
                let def = ast.definition(d)?;
                if self.class_incomplete_now(def) {
                    return None;
                }
            }
            TypeView::IncompleteArray(_)
            | TypeView::VariableArray { .. }
            | TypeView::Function(_) => return None,
            _ if ast.types.is_void(p) => return None,
            _ => {}
        }
        Some(self.size_align(p))
    }

    /// `nofpclass(nan inf)` on an FP value passed as `coerce` (a
    /// flattened struct when `flat`) under `-ffinite-math-only` and its
    /// parts (clang `canApplyNoFPClass`, `getNoFPClassTestMask`; WP-806).
    fn no_fp_class(&self, q: QualType, coerce: &IrType, flat: bool) -> Option<Attr> {
        use kiln_llvm::fp_class;
        fn fp_ty(mut c: &IrType) -> bool {
            while let IrType::Array(e, _) = c {
                c = e;
            }
            if let IrType::Vector(e, _) | IrType::ScalableVector(e, _) = c {
                c = e;
            }
            matches!(
                c,
                IrType::Half
                    | IrType::BFloat
                    | IrType::Float
                    | IrType::Double
                    | IrType::X86Fp80
                    | IrType::Fp128
            )
        }
        let fp = self.opts.fp;
        let mask =
            if fp.nnan { fp_class::NAN } else { 0 } | if fp.ninf { fp_class::INF } else { 0 };
        let t = &self.ast.types;
        if mask == 0 || !(t.is_floating(q) || t.element(q).is_some_and(|e| t.is_floating(e))) {
            return None;
        }
        let ok = match coerce {
            IrType::Struct(fs, _) => flat && fs.iter().all(fp_ty),
            c => fp_ty(c),
        };
        ok.then_some(Attr::NoFpClass(mask))
    }

    /// The size attributes of `-Os` (`optsize`) and `-Oz` (`optsize
    /// minsize`) on a function or call site that is not `optnone` (clang
    /// `getTrivialDefaultFunctionAttributes`).
    pub(crate) fn size_attrs(&self, out: &mut Vec<Attr>) {
        if self.opts.opt_size > 0 {
            out.push(Attr::Flag(AttrKind::OptimizeForSize));
        }
        if self.opts.opt_size == 2 {
            out.push(Attr::Flag(AttrKind::MinSize));
        }
    }

    /// The call-site function attributes `-Os`/`-Oz` add to a call of
    /// `fid` (`None`: an indirect call) through clang `EmitCall`: the
    /// [`Self::size_attrs`] unless the callee is `optnone`.
    ///
    /// With them the `nobuiltin` / `"no-builtin*"` attributes of clang
    /// `ConstructAttributeList` on a call site (`AttrOnCallSite`, WP-808):
    /// `nobuiltin` under `-fno-builtin` (`!SimplifyLibCalls`) or for a
    /// callee named by `-fno-builtin-<name>`, then the
    /// [`Self::no_builtin_attrs`] of the callee's `no_builtin` attribute.
    pub(crate) fn call_size_attrs(&self, fid: Option<FuncId>, out: &mut Vec<Attr>) {
        if !fid.is_some_and(|f| self.optnone_fns.contains(&f)) {
            self.size_attrs(out);
        }
        let named = || {
            fid.is_some_and(|f| {
                let name = self.m.func(f).name();
                self.opts.no_builtin_fns.iter().any(|n| n == name)
            })
        };
        if self.opts.no_builtin || named() {
            out.push(Attr::Flag(AttrKind::NoBuiltin));
        }
        // A thunk's call has no target declaration ([`Fx::thunk`]).
        let nba = fid.filter(|_| !self.f.thunk).and_then(|f| self.nba_fns.get(&f).copied());
        self.no_builtin_attrs(out, nba);
        self.branch_protection_attrs(out, None);
        self.default_fn_attrs(out);
    }

    /// The `-default-function-attr`s of clang
    /// `getTrivialDefaultFunctionAttributes`, on a function and a call site
    /// alike: `"hwasan-abi"="interceptor"` under the hardware-address
    /// sanitizer (clang `SanitizerArgs::addArgs`, WP-675).
    pub(crate) fn default_fn_attrs(&self, out: &mut Vec<Attr>) {
        if self.opts.sanitize.has(kiln_ast::sanitize::SanitizerSet::HWADDRESS) {
            out.push(Attr::string("hwasan-abi", "interceptor"));
        }
    }

    /// The branch protection function attributes (clang
    /// `initBranchProtectionFnAttributes`, on a declaration, a definition
    /// and a call site alike) of function `d` (`None`: a helper or a call
    /// site): `-mbranch-protection=`'s, which on `AArch64` a
    /// `target("branch-protection=...")` of `d` replaces (clang
    /// `AArch64TargetCodeGenInfo::setTargetAttributes`; WP-846).
    pub(crate) fn branch_protection_attrs(&self, out: &mut Vec<Attr>, d: Option<DeclId>) {
        if self.is_x86() {
            return;
        }
        let mut bp = self.opts.hardening.branch_protection;
        if let Some(spec) = d.and_then(|d| self.target_attr_str(d))
            && let Some(p) = kiln_abi::BranchProtection::of_target_attr(&spec)
                .filter(|p| !p.is_empty())
                .and_then(|p| kiln_abi::BranchProtection::parse(p, false).ok())
        {
            bp = p;
        }
        for (k, v) in bp.fn_attrs() {
            out.push(Attr::string(k, v));
        }
    }

    /// The `no_builtin` attribute of function `d`, its names joined by
    /// `,` (`*`: all of them): the definition's, else that of any
    /// declaration (clang reads the declaration it emits; kiln the
    /// definition's for every use, spec/codegen.md "no-builtin").
    pub(crate) fn no_builtin_names(&self, d: DeclId) -> Option<&'a str> {
        let ast = self.ast;
        let of = |r: DeclId| {
            ast.lists
                .iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r))
                .map(|a| ast.attrs.get(a))
                .find(|n| n.kind == kiln_ast::attr::AttrKind::NO_BUILTIN)
                .map(|n| ast.symbols().as_str(kiln_source::symbol::Symbol::from_index(n.a)))
        };
        ast.definition(d).and_then(of).or_else(|| ast.redecls_of(d).find_map(of))
    }

    /// The function being emitted has a `no_builtin` attribute naming the
    /// library function `callee`, or all of them (clang `EmitDirectCallee`:
    /// the current function's `"no-builtin-<name>"` / `"no-builtins"`; a
    /// library builtin is then called, not lowered; WP-808).
    pub(crate) fn no_builtin_here(&self, callee: DeclId) -> bool {
        let Some(names) = self.f.decl.and_then(|d| self.no_builtin_names(d)) else {
            return false;
        };
        let ast = self.ast;
        let name = ast.decls.get(callee).name().as_ident().map(|s| ast.symbols().as_str(s));
        names.split(',').any(|n| n == "*" || Some(n) == name)
    }

    /// clang `SetFunctionAttributes` for a function with an `ErrorAttr`
    /// (GNU `error` / `warning`, inherited from any redeclaration or the
    /// instantiated pattern; WP-4308): `"dontcall-error"` /
    /// `"dontcall-warn"` with the message, on its declaration and its
    /// definition alike. Returns whether `d` has one.
    pub(crate) fn dontcall_attr(&self, d: DeclId, out: &mut Vec<Attr>) -> bool {
        use kiln_ast::attr::{AttrKind as K, AttrNode};
        let Some(n) = self.ast.inherited_attr(d, K::ERROR) else { return false };
        let Some(lit) = <kiln_ast::ids::StringLitId as kiln_ast::ids::RawId>::from_raw(n.a) else {
            return false;
        };
        let msg = String::from_utf8_lossy(self.ast.strings.bytes(lit));
        let key = if n.flags & AttrNode::ERROR_IS_WARNING != 0 {
            "dontcall-warn"
        } else {
            "dontcall-error"
        };
        out.push(Attr::string(key, &msg));
        true
    }

    /// The function attributes of clang `addNoBuiltinAttributes`, on a
    /// declaration, a definition and a call site alike, for function `d`
    /// (`None`: a helper without a declaration, or an indirect call):
    /// `-fno-builtin` gives `"no-builtins"` alone; else each
    /// `-fno-builtin-<name>` gives `"no-builtin-<name>"`, and the
    /// `no_builtin` attribute of `d` `"no-builtins"` for its wildcard, else
    /// `"no-builtin-<name>"` for each name (WP-808).
    pub(crate) fn no_builtin_attrs(&self, out: &mut Vec<Attr>, d: Option<DeclId>) {
        if self.opts.no_builtin {
            out.push(Attr::string("no-builtins", ""));
            return;
        }
        for n in &self.opts.no_builtin_fns {
            out.push(Attr::string(&format!("no-builtin-{n}"), ""));
        }
        let Some(names) = d.and_then(|d| self.no_builtin_names(d)) else { return };
        if names.split(',').any(|n| n == "*") {
            out.push(Attr::string("no-builtins", ""));
            return;
        }
        for n in names.split(',').filter(|n| !n.is_empty()) {
            out.push(Attr::string(&format!("no-builtin-{n}"), ""));
        }
    }

    /// The target-dependent function attributes (clang
    /// `getDefaultFunctionAttributes` on a function, not a call site),
    /// with the [`Self::size_attrs`]; an `optnone` function drops those
    /// again.
    pub fn target_attrs(&self, out: &mut Vec<Attr>) {
        self.target_attrs_of(out, None);
    }

    /// [`Self::target_attrs`] of function `d` (`None`: a helper without a
    /// declaration): its `target("...")` attribute adds to the
    /// `target-features` ([`Self::feature_map`]), and its
    /// `disable_tail_calls` attribute gives `"disable-tail-calls"="true"`
    /// on a declaration and a definition alike (clang
    /// `ConstructAttributeList`, not on a call site; WP-682).
    pub(crate) fn target_attrs_of(&self, out: &mut Vec<Attr>, d: Option<DeclId>) {
        self.size_attrs(out);
        self.class_b_default_attrs(out, d);
        self.no_builtin_attrs(out, d);
        self.branch_protection_attrs(out, d);
        self.default_fn_attrs(out);
        if let Some(d) = d
            && (self.has_fn_attr(d, kiln_ast::attr::AttrKind::DISABLE_TAIL_CALLS)
                || self.ast.attrs.has_kind(kiln_ast::attr::AttrKind::X86_INTERRUPT)
                    && self.has_fn_attr(d, kiln_ast::attr::AttrKind::X86_INTERRUPT))
        {
            out.push(Attr::string("disable-tail-calls", "true"));
        }
        // clang 20+ `GetCPUAndFeaturesAttributes`: `"fmv-features"` on a
        // function with a `target_version` (a default version: the others
        // are hidden; WP-810), valueless as it names no feature.
        if let Some(d) = d
            && self.opts.clang_compat >= 22
            && self.has_fn_attr(d, kiln_ast::attr::AttrKind::TARGET_VERSION)
        {
            out.push(Attr::string("fmv-features", ""));
        }
        if let Some(fp) = self.frame_pointer().attr() {
            out.push(Attr::string("frame-pointer", fp));
        }
        if self.opts.null_pointer_is_valid {
            out.push(Attr::Flag(AttrKind::NullPointerIsValid));
        }
        self.fp_fn_attrs(out);
        out.push(Attr::string("stack-protector-buffer-size", "8"));
        let tune = self.opts.tune_cpu.as_deref();
        // `-march=native`: no `target-cpu`, the backend's `-mcpu=native`.
        let cpu = self.opts.target_cpu.as_deref();
        let native = cpu == Some("native");
        if self.is_x86() {
            // clang `getTrivialDefaultFunctionAttributes`: `-march=<cpu>`
            // names the CPU and drops the default `tune-cpu`. WP-630: so
            // does a `target("arch=<cpu>")`, and `tune=<cpu>` names the
            // tune CPU (clang `getFunctionFeatureMap`'s callers).
            let mut a = d.and_then(|d| self.target_attr_features(d)).unwrap_or_default();
            let mv =
                self.mv.cur.as_ref().filter(|c| d.is_some_and(|d| self.ast.first(d) == c.first));
            if mv.is_some_and(|c| c.keep_cpu) {
                a.cpu = None;
            }
            let mut tune = tune.or(if cpu.is_none() { Some("generic") } else { None });
            if a.cpu.is_some() {
                tune = None;
            }
            tune = a.tune.as_deref().or(tune);
            // WP-1745: a `cpu_specific` version tunes for its CPU.
            if let Some(t) = mv.and_then(|c| c.tune.as_deref()) {
                tune = Some(t);
            }
            match a.cpu.as_deref().or(cpu) {
                Some("native") => {}
                c => out.push(Attr::string("target-cpu", c.unwrap_or("x86-64"))),
            }
            out.push(Attr::string("target-features", &self.features_attr(d)));
            if let Some(t) = tune {
                out.push(Attr::string("tune-cpu", t));
            }
        } else {
            // WP-1151: the `AArch64` `-mcpu=` CPU (canonical name). WP-1187:
            // a known `target("cpu=<cpu>")` CPU (as written) replaces it and
            // drops the `-mtune=` CPU; a known `tune=<cpu>` is the tune CPU
            // (clang `GetCPUAndFeaturesAttributes`).
            let a = d.and_then(|d| self.target_attr_features(d)).unwrap_or_default();
            let tune = if a.cpu.is_some() { None } else { tune };
            match a.cpu.as_deref() {
                Some(c) => out.push(Attr::string("target-cpu", c)),
                None if !native => out.push(Attr::string("target-cpu", cpu.unwrap_or("generic"))),
                None => {}
            }
            out.push(Attr::string("target-features", &self.features_attr(d)));
            if let Some(t) = a.tune.as_deref().or(tune) {
                out.push(Attr::string("tune-cpu", t));
            }
        }
    }

    /// The unwind-table and stack-protector attributes of a function
    /// definition (clang `SetLLVMFunctionAttributesForDefinition`):
    /// `uwtable` / `uwtable(sync)` per [`CodegenOptions::unwind_tables`],
    /// and `ssp` / `sspstrong` / `sspreq` per
    /// [`CodegenOptions::stack_protector`] (spec/codegen.md "Hardening
    /// and overflow options").
    pub(crate) fn def_attrs(&self, out: &mut Vec<Attr>) {
        match self.opts.unwind_tables {
            Some(UnwindTables::Async) => out.push(Attr::UwTable(UwTableKind::Async)),
            Some(UnwindTables::Sync) => out.push(Attr::UwTable(UwTableKind::Sync)),
            None => {}
        }
        let ssp = match self.opts.stack_protector {
            StackProtector::Off => return,
            StackProtector::On => AttrKind::StackProtect,
            StackProtector::Strong => AttrKind::StackProtectStrong,
            StackProtector::All => AttrKind::StackProtectReq,
        };
        out.push(Attr::Flag(ssp));
    }

    /// The `target-features` string of function `d`
    /// ([`Self::feature_map`]); clang lists the enabled features sorted,
    /// then the disabled ones sorted.
    pub(crate) fn features_attr(&self, d: Option<DeclId>) -> String {
        let f = self.feature_map(d);
        let on = f.iter().filter(|e| *e.1).map(|e| format!("+{}", e.0));
        let off = f.iter().filter(|e| !*e.1).map(|e| format!("-{}", e.0));
        on.chain(off).collect::<Vec<_>>().join(",")
    }

    /// `vscale_range(N/128,N/128)` under `-msve-vector-bits=N`, else
    /// `vscale_range(1,16)` with the `sve` target feature, on a function
    /// definition (clang `getVScaleRange` in `StartFunction`; not on the
    /// thunks and helpers clang builds without a `CodeGenFunction`).
    /// clang 22 also checks function `d`'s own features: a
    /// `target("...+sve")` function has the range (WP-1187).
    pub fn vscale_attr(&self, out: &mut Vec<Attr>, d: Option<DeclId>) {
        if self.is_x86() {
            return;
        }
        let own_sve = || {
            self.opts.clang_compat >= 22
                && d.is_some_and(|d| self.target_attr_str(d).is_some())
                && self.feature_map(d).get("sve") == Some(&true)
        };
        if let Some(n) = self.opts.sve_vector_bits {
            out.push(Attr::VScaleRange(n / 128, n / 128));
        } else if self.opts.sve || own_sve() {
            out.push(Attr::VScaleRange(1, 16));
        }
    }

    // ---- functions -----------------------------------------------------

    /// The (possibly declaration-only) function for `d` (clang
    /// `GetOrCreateLLVMFunction`).
    pub fn get_fn(&mut self, d: DeclId) -> R<FuncId> {
        let ast = self.ast;
        let first = ast.first(d);
        if let Some(&f) = self.fns.get(&first) {
            return Ok(f);
        }
        // WP-1745: a multiversioned function is called and addressed
        // through its resolver (clang `GetOrCreateLLVMFunction`).
        if self.is_x86_multiversion(first) {
            let f = self.mv_ref(first)?;
            self.fns.insert(first, f);
            return Ok(f);
        }
        // WP-810: an alias of a builtin (`__clang_arm_builtin_alias`) has no
        // function to call or address; a call lowers inline.
        if let Some((b, _)) = ast.builtin_alias(first) {
            let b = ast.symbols().as_str(b);
            return err(
                Some(ast.decls.get(d).loc()),
                format!("'{b}' is a builtin with no function body; it can only be called directly"),
            );
        }
        if let Some(target) = self.weakref_symbol(first) {
            let f = if let Some(f) = self.m.get_function(&target) {
                f
            } else {
                let sig = self.decl_sig(first)?;
                let f = self.declare_fn(&target, first, &sig)?;
                self.m.func_mut(f).linkage = Linkage::ExternWeak;
                self.weakref_syms.insert(target);
                f
            };
            self.fns.insert(first, f);
            return Ok(f);
        }
        let name = mangle::mangle_decl(ast, &mut self.anon, first);
        self.note_rep(&name, first);
        let sig = self.decl_sig_at(first, d)?;
        // An existing function of that name and type is this one: a
        // runtime function codegen declared first (`__cxa_allocate_exception`
        // from a `throw`), or a separately declared redeclaration of the
        // same `extern "C"` function (clang `GetOrCreateLLVMFunction`
        // returns the entry unchanged).
        if self.m.get_function(&name).is_some() {
            self.strong_ref(&name, first);
        }
        let f = match self.m.get_function(&name) {
            Some(f) if self.m.func(f).ty() == sig.fn_ty => {
                let nothrow = sig.nothrow || ast.has_nothrow_attr(first);
                self.nounwind.entry(f).or_insert(nothrow);
                f
            }
            // clang `GetOrCreateLLVMFunction` returns an entry of another
            // type unchanged unless for a definition: two declarations
            // whose asm labels name one symbol are one function, called
            // with each declaration's own type; a definition retypes it
            // ([`Cg::fn_for_definition`]).
            Some(f) if self.m.resolve(Value::func(f)) == Value::func(f) => f,
            // clang `GetOrCreateLLVMFunction` of a type that cannot be
            // converted yet (a class parameter or return type incomplete
            // here): a `void ()` placeholder without attributes, kept
            // for later declarations and retyped by a definition; calls
            // use their own type.
            None if self.has_incomplete_class_in_sig(first) => {
                let ty = self.m.types.function(LTy::VOID, &[], false);
                let f = match self.m.add_function(&name, ty) {
                    Ok(f) => f,
                    Err(e) => {
                        return err(
                            Some(ast.decls.get(first).loc()),
                            format!("cannot declare {name}: {e:?}"),
                        );
                    }
                };
                if self.is_virtual_method(first) {
                    self.m.func_mut(f).unnamed_addr = UnnamedAddr::Global;
                }
                let nothrow = sig.nothrow || ast.has_nothrow_attr(first);
                self.nounwind.insert(f, nothrow);
                f
            }
            _ => {
                let f = self.declare_fn(&name, first, &sig)?;
                // clang `GetOrCreateLLVMFunction(GD)`: a declaration takes
                // the visibility of the declaration the use names, the
                // most recent one visible there, not the first's
                // (spec/codegen.md "Symbol visibility", WP-2726).
                if d != first && self.vis_active {
                    let vis = self.decl_visibility(d, false);
                    self.m.func_mut(f).visibility = vis;
                }
                f
            }
        };
        if ast.lang_c && d != first && self.m.func(f).is_declaration() {
            self.c_sig_decl.entry(f).or_insert(d);
        }
        self.ann_note_fn(&name, first);
        self.fns.insert(first, f);
        // Its calls carry `!srcloc` (WP-4308), known before any is emitted.
        if ast.inherited_attr(first, kiln_ast::attr::AttrKind::ERROR).is_some() {
            self.dontcall_fns.insert(f);
        }
        if let Some(def) = self.deferred.remove(&first) {
            if self.read_with_imported_body(def) {
                // clang reads this part of the imported body only now
                // and hands the `used` function it names at once: it is
                // defined before the body being emitted is finished
                // (`TryMarkNoThrow` sees it), at its first use's place.
                let saved = std::mem::replace(&mut self.f, Fx::empty());
                let r = self.emit_fn_def(def);
                self.f = saved;
                r?;
            } else {
                self.to_emit.push(Def::Decl(def));
            }
        } else if let Some(def) = self.inline_def(first) {
            self.to_emit.push(Def::Decl(def));
        }
        Ok(f)
    }

    /// Whether deferred definition `def`, first referenced now, is an
    /// imported inline `used` function the body being emitted names, the
    /// body being an imported named unit's (spec/modules.md §7
    /// "Imported `used` functions", WP-1832): clang loads that body (a
    /// function codegen reaches first, a local variable's initializer, a
    /// lambda's body) only as it emits it, so the declarations it names
    /// are handed to codegen then, and `used` makes such a one emitted
    /// right away. One the importer's Sema handed over is not deferred.
    fn read_with_imported_body(&self, def: DeclId) -> bool {
        let modules = &self.ast.modules;
        self.f.decl.is_some_and(|cur| modules.is_imported_named_unit_decl(cur))
            && modules.is_imported_named_unit_decl(def)
            && self.has_fn_attr(def, kiln_ast::attr::AttrKind::USED)
            && self.discardable_fn(def)
            && !self.is_ctor_dtor_fn(def)
    }

    /// The symbol a use of the GNU `weakref` declaration `first` refers
    /// to ([`kiln_ast::Ast::weakref_target`]).
    fn weakref_symbol(&self, first: DeclId) -> Option<String> {
        let lit = self.ast.weakref_target(first)?;
        Some(String::from_utf8_lossy(self.ast.strings.bytes(lit)).into_owned())
    }

    /// An ordinary reference (or definition) of symbol `name` by `first`:
    /// a symbol only `weakref` declarations referred to so far becomes an
    /// external reference unless `first` is itself `weak` (clang
    /// `GetOrCreateLLVMFunction` / `GetOrCreateLLVMGlobal` erasing it from
    /// `WeakRefReferences`).
    fn strong_ref(&mut self, name: &str, first: DeclId) {
        if !self.weakref_syms.remove(name) || self.ast.is_weak_decl(first) {
            return;
        }
        if let Some(f) = self.m.get_function(name) {
            self.m.func_mut(f).linkage = Linkage::External;
        } else if let Some(g) = self.m.get_global(name) {
            self.m.global_mut(g).linkage = Linkage::External;
        }
    }

    /// Declares the function `name` for declaration `first` with
    /// signature `sig` (the declaration attributes of
    /// `GetOrCreateLLVMFunction`).
    /// clang `setNonAliasAttributes` / `SetFunctionAttributes` /
    /// `EmitStaticVarDecl`: a GNU `section("name")` places the function
    /// or variable `d` in section `name`, declaration or definition.
    fn decl_section(&self, d: DeclId) -> Option<Box<str>> {
        let lit = self.ast.section_of(d)?;
        Some(String::from_utf8_lossy(self.ast.strings.bytes(lit)).into())
    }

    /// clang `GetOrCreateLLVMGlobal`: the `code_model` of the global
    /// created for variable declaration `d`, from the x86-64 GNU `model`
    /// attribute `d` has or inherits from an earlier declaration (its
    /// first one on the latest such declaration), or from the pattern
    /// it was instantiated from (WP-1745). A later declaration's
    /// attribute does not reach a global an earlier use created.
    pub(crate) fn code_model_of(&self, d: DeclId) -> Option<kiln_llvm::CodeModel> {
        let ast = self.ast;
        if !ast.attrs.has_kind(kiln_ast::attr::AttrKind::CODE_MODEL) {
            return None;
        }
        let own = std::iter::successors(Some(d), |&x| ast.prev(x)).take(4096).find_map(|r| {
            ast.lists
                .iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r))
                .map(|a| *ast.attrs.get(a))
                .find(|n| n.kind == kiln_ast::attr::AttrKind::CODE_MODEL)
        });
        let node = own.or_else(|| {
            let p = ast.instantiated_from(ast.first(d)).filter(|&p| p != d)?;
            ast.inherited_attr(p, kiln_ast::attr::AttrKind::CODE_MODEL)
        })?;
        match node.a {
            1 => Some(kiln_llvm::CodeModel::Small),
            2 => Some(kiln_llvm::CodeModel::Large),
            _ => None,
        }
    }

    pub(crate) fn declare_fn(&mut self, name: &str, first: DeclId, sig: &Sig) -> R<FuncId> {
        let ast = self.ast;
        // spec/codegen.md "One global per symbol" (WP-1663): a symbol
        // another entity's variable, alias or function already holds (a
        // C-linkage name equal to a mangled one) is that global (clang
        // `GetOrCreateLLVMFunction` returns the entry): this declaration
        // is a nameless function forwarding to it, which a definition
        // replaces ([`Cg::fn_for_definition`]).
        let f = match self.m.add_function_unless_held(name, sig.fn_ty) {
            Ok(Ok(f)) => f,
            Ok(Err(v)) => {
                return match self.m.add_forwarding_function(sig.fn_ty, v) {
                    Ok(f) => Ok(f),
                    Err(e) => err(
                        Some(ast.decls.get(first).loc()),
                        format!("cannot declare {name}: {e:?}"),
                    ),
                };
            }
            Err(e) => {
                return err(
                    Some(ast.decls.get(first).loc()),
                    format!("cannot declare {name}: {e:?}"),
                );
            }
        };
        self.set_decl_attrs(f, first, sig);
        Ok(f)
    }

    /// The function `f` ([`Cg::get_fn`] of `d`) to define `d` into: a
    /// declaration of another type under the same name (an asm label
    /// shared with a declaration of another type) is replaced by one of
    /// the definition's type at the end of the module (clang
    /// `GetOrCreateLLVMFunction` with `IsForDefinition`).
    pub(crate) fn fn_for_definition(&mut self, d: DeclId, f: FuncId) -> R<FuncId> {
        let first = self.ast.first(d);
        if self.m.resolve(Value::func(f)) != Value::func(f) {
            let sig = self.decl_sig(first)?;
            let g = self.take_symbol_for_definition(d, f, &sig)?;
            self.fns.insert(first, g);
            return Ok(g);
        }
        self.check_duplicate_def(d, f);
        let sig = self.decl_sig(first)?;
        if self.m.func(f).ty() == sig.fn_ty || !self.m.func(f).is_declaration() {
            return Ok(f);
        }
        if let Err(e) = self.m.retype_function_to_end(f, sig.fn_ty) {
            return err(Some(self.ast.decls.get(d).loc()), format!("cannot define {e:?}"));
        }
        self.set_decl_attrs(f, first, &sig);
        Ok(f)
    }

    /// The function to define `d` into when its declaration `f` forwards
    /// to the global another entity holds under its symbol
    /// ([`Cg::declare_fn`]; clang `GetOrCreateLLVMFunction` with
    /// `IsForDefinition`): a function declaration is retyped in place, a
    /// variable declaration is replaced by a function that takes its
    /// name and uses; a defined entry is `err_duplicate_mangled_name`
    /// and `f` itself is returned, whose body is not built
    /// ([`Cg::gen_code`] skips a forwarding function). The caller maps
    /// the declaration to the result.
    pub(crate) fn take_symbol_for_definition(
        &mut self,
        d: DeclId,
        f: FuncId,
        sig: &Sig,
    ) -> R<FuncId> {
        let ast = self.ast;
        let first = ast.first(d);
        let target = self.m.resolve(Value::func(f));
        if !self.m.is_declaration_value(target) {
            self.report_duplicate_symbol(d, target);
            return Ok(f);
        }
        let loc = Some(ast.decls.get(d).loc());
        let g = match target.get() {
            kiln_llvm::ValueRef::Func(g) if self.m.func(g).ty() == sig.fn_ty => return Ok(g),
            kiln_llvm::ValueRef::Func(g) => {
                if let Err(e) = self.m.retype_function_to_end(g, sig.fn_ty) {
                    return err(loc, format!("cannot define {e:?}"));
                }
                g
            }
            kiln_llvm::ValueRef::Global(gv) => {
                match self.m.replace_global_with_function(gv, sig.fn_ty) {
                    Ok(g) => g,
                    Err(e) => return err(loc, format!("cannot define {e:?}")),
                }
            }
            _ => return err(loc, "cannot define a function over this symbol"),
        };
        self.set_decl_attrs(g, first, sig);
        Ok(g)
    }

    /// The global to define variable `d` (initializer type `ity`) into
    /// when another entity's global `h` holds its symbol (WP-1663; clang
    /// `GetOrCreateLLVMGlobal` with `IsForDefinition`): a variable
    /// declaration is reused (retyped at the end of the module if its
    /// type differs), a function declaration is replaced by a variable
    /// that takes its name and uses. A defined `h` is
    /// `err_duplicate_mangled_name` and `None` (clang diagnoses only a
    /// variable defined first, and replaces a defined function silently,
    /// dropping its body; GCC's assembler rejects both: kiln diagnoses
    /// both).
    fn var_def_over_symbol(&mut self, d: DeclId, h: Value, ity: LTy) -> R<Option<GlobalId>> {
        let loc = Some(self.ast.decls.get(d).loc());
        match h.get() {
            kiln_llvm::ValueRef::Func(fh) if self.m.func(fh).is_declaration() => {
                match self.m.replace_function_with_global(fh, ity) {
                    Ok(g) => Ok(Some(g)),
                    Err(e) => err(loc, format!("cannot define {e:?}")),
                }
            }
            kiln_llvm::ValueRef::Global(g) if self.m.global(g).initializer().is_none() => {
                if self.m.global(g).value_type() != ity {
                    self.m.retype_global_to_end(g, ity);
                }
                Ok(Some(g))
            }
            _ => {
                self.report_duplicate_symbol(d, h);
                Ok(None)
            }
        }
    }

    /// `err_duplicate_mangled_name` for the definition `d` under the
    /// symbol of the defined global `held` (once per translation unit;
    /// the note names the symbol's representative declaration).
    pub(crate) fn report_duplicate_symbol(&mut self, d: DeclId, held: Value) {
        if self.dup_reported {
            return;
        }
        let ast = self.ast;
        let name = match held.get() {
            kiln_llvm::ValueRef::Func(g) => self.m.func(g).name().to_owned(),
            kiln_llvm::ValueRef::Global(g) => self.m.global(g).name().to_owned(),
            kiln_llvm::ValueRef::Alias(a) => self.m.alias(a).name().to_owned(),
            _ => return,
        };
        let mut diag =
            Diag::new(DiagId::cg_duplicate_mangled_name, Span::empty(ast.decls.get(d).loc()))
                .arg(&name);
        // Variables record no representative (and a function's own
        // reference may have recorded it first): the variable whose
        // global is `held` (searched on this error path only).
        let own = ast.first(d);
        let rep = self.reps.get(&name).copied().filter(|&r| r != own).or_else(|| {
            let mut vs: Vec<DeclId> = self
                .gvars
                .iter()
                .filter(|&(_, &g)| self.m.resolve(Value::global(g)) == held)
                .map(|(&v, _)| v)
                .collect();
            vs.sort_unstable();
            vs.first().copied()
        });
        if let Some(rep) = rep
            && rep != own
        {
            let prev = ast.definition(rep).unwrap_or(rep);
            diag =
                diag.note(DiagId::note_previous_definition, Span::empty(ast.decls.get(prev).loc()));
        }
        self.diags.push(diag);
        self.dup_reported = true;
    }

    /// Records `first` as the representative declaration of symbol
    /// `name` unless one is recorded.
    pub(crate) fn note_rep(&mut self, name: &str, first: DeclId) {
        if !self.reps.contains_key(name) {
            self.reps.insert(name.to_owned(), first);
        }
    }

    /// clang `GetOrCreateLLVMFunction` with `IsForDefinition`: the
    /// definition `d` into the defined function `f` whose representative
    /// declaration is another entity is `err_duplicate_mangled_name`
    /// (once: clang emits no later declaration after the error). The
    /// second body is dropped (`gen_code_or_thunk` builds a function's
    /// body once); the translation unit has failed anyway.
    pub(crate) fn check_duplicate_def(&mut self, d: DeclId, f: FuncId) {
        if self.dup_reported || self.m.func(f).is_declaration() {
            return;
        }
        let ast = self.ast;
        let name = self.m.func(f).name();
        let Some(&rep) = self.reps.get(name) else { return };
        if rep == ast.first(d) {
            return;
        }
        let prev = ast.definition(rep).unwrap_or(rep);
        let diag =
            Diag::new(DiagId::cg_duplicate_mangled_name, Span::empty(ast.decls.get(d).loc()))
                .arg(name)
                .note(DiagId::note_previous_definition, Span::empty(ast.decls.get(prev).loc()));
        self.diags.push(diag);
        self.dup_reported = true;
    }

    /// The declaration attributes of `f` for `first` with signature `sig`.
    pub(crate) fn set_decl_attrs(&mut self, f: FuncId, first: DeclId, sig: &Sig) {
        let ast = self.ast;
        let (ret, mut params) = self.sig_attrs(sig, sig.params.len(), false);
        let mut fa = Vec::new();
        // clang `ConstructAttributeList`: a non-throwing type or a
        // `NoThrowAttr` (a recognized C library function).
        let mut cp = Vec::new();
        let const_pure = crate::builtins::const_pure_attrs(ast, first, sig, &mut cp);
        let nothrow = sig.nothrow || const_pure || ast.has_nothrow_attr(first);
        if nothrow {
            fa.push(Attr::Flag(AttrKind::NoUnwind));
        }
        fa.extend(cp);
        if ast.is_noreturn_fn(first) {
            fa.push(Attr::Flag(AttrKind::NoReturn));
        }
        // clang `ConstructAttributeList`: `AnyX86NoCallerSavedRegisters`.
        if sig.no_csr {
            fa.push(Attr::Str("no_caller_saved_registers".into(), "".into()));
        }
        crate::sme::sme_attrs(ast, Some(first), false, sig.sme, &mut fa);
        // clang `ConstructAttributeList` under `-fno-plt`: a function not
        // yet defined is `nonlazybind` (kiln: none in the translation unit;
        // spec/codegen.md "Hardening and overflow options").
        if self.opts.no_plt && ast.definition(first).is_none() {
            fa.push(Attr::Flag(AttrKind::NonLazyBind));
        }
        self.target_attrs_of(&mut fa, Some(first));
        if self.dontcall_attr(first, &mut fa) {
            self.dontcall_fns.insert(f);
        }
        let optnone = self.has_fn_attr(first, kiln_ast::attr::AttrKind::OPTNONE);
        if optnone {
            strip_size_attrs(&mut fa);
        }
        let fa = self.m.attr_set(&fa);
        let (fa, ret) = self.alloc_fn_attrs(first, fa, ret);
        let (fa, ret) = self.class_b_fn_sets(f, first, sig, fa, ret, &mut params);
        // clang `SetFunctionAttributes`: virtual member functions are
        // `unnamed_addr`.
        let virt = self.is_virtual_method(first);
        // clang `setGVProperties` on a declaration: only a known
        // visibility (spec/codegen.md "Symbol visibility").
        let vis = self.decl_visibility(first, false);
        // clang `SetFunctionAttributes`: a declaration of a `weak`
        // function is an `extern_weak` reference.
        let weak = ast.is_weak(first) && ast.weakref_target(first).is_none();
        let section = self.decl_section(first);
        let cc = sig.llvm_cc();
        {
            let func = self.m.func_mut(f);
            func.cc = cc;
            func.visibility = vis;
            func.section = section;
            func.attrs.func = fa;
            func.attrs.ret = ret;
            func.attrs.params = params;
            if virt {
                func.unnamed_addr = UnnamedAddr::Global;
            }
            if weak && func.is_declaration() {
                func.linkage = Linkage::ExternWeak;
            }
        }
        self.nounwind.insert(f, nothrow);
        if optnone {
            self.optnone_fns.insert(f);
        }
        if self.no_builtin_names(first).is_some() {
            self.nba_fns.insert(f, first);
        }
    }

    /// Sets linkage and definition attributes of `f` defined by `d`.
    pub fn set_def_linkage(&mut self, f: FuncId, d: DeclId) {
        // clang `getFunctionLinkage`: a match over `Emit::definition`.
        let linkage = self.fn_def_linkage(d);
        let internal = linkage == Linkage::Internal;
        let mut name = self.m.func(f).name().to_owned();
        // clang `getCodegenToUse` → `COMDAT`: a weak (`weak_odr` or
        // `weak`) structor of a class without virtual bases puts its
        // base-object and deleting variants in the `C5`/`D5` comdat (the
        // complete-object variant is an alias).
        let structor_comdat = matches!(linkage, Linkage::WeakOdr | Linkage::Weak)
            && matches!(
                self.ast.decls.get(d).kind(),
                DeclKind::CXXConstructor | DeclKind::CXXDestructor
            )
            && !self.structor_has_vbases(d);
        if structor_comdat {
            name = mangle::mangle_structor_comdat(self.ast, &mut self.anon, self.ast.first(d));
        }
        // An inline definition keeps its comdat when `weak`, unless clang
        // gives it `GVA_AvailableExternally` (`shouldBeInCOMDAT`: a `weak`
        // one under an explicit instantiation declaration, or a GNU inline
        // one, is `weak` with no comdat).
        let comdat = if !internal
            && (self.fn_is_inline(d) && !self.em().is_available_externally_gva(self.ast.first(d))
                || structor_comdat
                || self.is_explicit_inst_definition(d)
                || matches!(linkage, Linkage::WeakOdr | Linkage::LinkOnceOdr))
        {
            Some(self.m.comdat(&name, ComdatKind::Any))
        } else {
            None
        };
        let available_externally = linkage == Linkage::AvailableExternally;
        let vis = if internal {
            Visibility::Default
        } else {
            self.decl_visibility(d, !available_externally)
        };
        let func = self.m.func_mut(f);
        func.visibility = vis;
        func.linkage = linkage;
        // No comdat and not `dso_local` for an `available_externally` one
        // (clang `setDSOLocal` skips it), nor for an internal one.
        func.dso_local = !internal && !available_externally;
        if matches!(linkage, Linkage::Weak | Linkage::WeakOdr | Linkage::LinkOnceOdr) {
            func.comdat = comdat;
        }
    }

    /// The function attributes of a definition.
    pub fn def_fn_attrs(&mut self, f: DefFnAttrs) -> AttrSetId {
        let DefFnAttrs {
            decl,
            is_main,
            nounwind,
            mustprogress,
            vector_width,
            noreturn,
            inline,
            extra,
            start,
        } = f;
        let mut a = Vec::new();
        if inline == DefInline::Always {
            a.push(Attr::Flag(AttrKind::AlwaysInline));
        }
        if inline == DefInline::Hint {
            a.push(Attr::Flag(AttrKind::InlineHint));
        }
        // C has no forward-progress guarantee for functions and no
        // `norecurse` `main` (clang: C++11 / C++ only).
        let cxx = !self.ast.lang_c;
        if mustprogress && cxx {
            a.push(Attr::Flag(AttrKind::MustProgress));
        }
        if inline == DefInline::NoInline || inline == DefInline::OptNone {
            a.push(Attr::Flag(AttrKind::NoInline));
        }
        if is_main && cxx {
            a.push(Attr::Flag(AttrKind::NoRecurse));
        }
        if noreturn {
            a.push(Attr::Flag(AttrKind::NoReturn));
        }
        if nounwind {
            a.push(Attr::Flag(AttrKind::NoUnwind));
        }
        if inline == DefInline::OptNone {
            a.push(Attr::Flag(AttrKind::OptimizeNone));
        }
        a.extend(extra);
        if let Some(d) = decl {
            self.dontcall_attr(d, &mut a);
        }
        self.def_attrs(&mut a);
        self.vscale_attr(&mut a, decl);
        self.target_attrs_of(&mut a, decl);
        if inline == DefInline::OptNone {
            // `SetLLVMFunctionAttributesForDefinition` removes them.
            strip_size_attrs(&mut a);
        }
        if self.is_x86() {
            a.push(Attr::string("min-legal-vector-width", &vector_width.to_string()));
        }
        self.fp_def_attrs(&mut a);
        self.class_b_def_attrs(&mut a, start);
        self.m.attr_set(&a)
    }

    // ---- globals -------------------------------------------------------

    /// The global for variable `d`, declaring it if needed.
    pub fn get_gvar(&mut self, d: DeclId) -> R<GlobalId> {
        let ast = self.ast;
        let first = ast.first(d);
        if let Some(&g) = self.gvars.get(&first) {
            return Ok(g);
        }
        if let Some(&g) = self.static_locals.get(&first) {
            return Ok(g);
        }
        if let Some(def) = self.deferred.remove(&first) {
            // Emit it now if it is a discardable definition (its position
            // is the point of first use, as clang's GetOrCreateLLVMGlobal
            // followed by the deferred definition reusing it).
            self.to_emit.push(Def::Decl(def));
        } else if let Some(def) = self.instantiated_var_def(first) {
            self.to_emit.push(Def::Decl(def));
        }
        // A namespace-scope array compound literal's object is defined at
        // its first use, its initializer emitted before the global, clang
        // `tryEmitGlobalCompoundLiteral` (WP-466).
        if ast.decls.compound_literal_of(first).is_some() {
            let init = ast.decls.var(first).and_then(|v| v.init);
            if init.is_some_and(|e| self.folds.get(e).is_some()) {
                self.emit_var_def(first)?;
                if let Some(&g) = self.gvars.get(&first) {
                    return Ok(g);
                }
            }
            self.to_emit.push(Def::Decl(first));
        }
        let Some(ty) = ast.decls.get(first).ty() else { return err(None, "variable without type") };
        let lt = self.mty(ty);
        // clang `GetWeakRefReference`: a use of a `weakref` variable is a
        // use of its target, declared `extern_weak` unless present.
        if let Some(target) = self.weakref_symbol(first) {
            if let Some(g) = self.m.get_global(&target) {
                self.gvars.insert(first, g);
                return Ok(g);
            }
            // `GetOrCreateLLVMGlobal` without a declaration: no alignment
            // and not `constant`.
            let g = self.m.add_global(&target, lt);
            self.m.global_mut(g).linkage = Linkage::ExternWeak;
            self.gvars.insert(first, g);
            self.weakref_syms.insert(target);
            return Ok(g);
        }
        let name = self.var_symbol(first);
        if self.weakref_syms.contains(&name)
            && let Some(g) = self.m.get_global(&name)
        {
            self.strong_ref(&name, first);
            self.gvars.insert(first, g);
            return Ok(g);
        }
        // clang `GetOrCreateLLVMGlobal` returns an existing global of the
        // name unchanged, whatever its type: variables whose asm labels
        // name one symbol share it, as does a variable whose own name is
        // another's asm label (`#pragma redefine_extname`, WP-1399).
        if let Some(g) = self.m.get_global(&name)
            && !name.is_empty()
            && (mangle::asm_label(ast, first).is_some()
                || self.gvars.iter().any(|(&d, &h)| h == g && mangle::asm_label(ast, d).is_some()))
        {
            self.gvars.insert(first, g);
            return Ok(g);
        }
        // A symbol a function or alias of another entity holds (a
        // C-linkage name equal to a mangled one) is that global (clang
        // `GetOrCreateLLVMGlobal` returns the entry; spec/codegen.md "One
        // global per symbol", WP-1663): a nameless variable forwards to
        // it until a definition takes the symbol ([`Cg::emit_var_def`]).
        // A symbol an alias declared by name (an aliasee defined after
        // the alias) is this variable's global.
        let g = match self.m.get_global(&name) {
            Some(g) if self.alias.targets.contains(&name) => g,
            _ => match self.m.add_global_unless_held(&name, lt) {
                Ok(g) => g,
                Err(v) => {
                    let g = self.m.add_forwarding_global(lt, v);
                    self.gvars.insert(first, g);
                    return Ok(g);
                }
            },
        };
        // clang `GetOrCreateLLVMGlobal`: `getDeclAlign(D)`.
        let align = self.entity_var_align(first);
        let constant = constant_storage(ast, ty);
        // The declaration the use names (WP-2726; [`Cg::get_fn`]).
        let vis = self.decl_visibility(d, false);
        // clang `GetOrCreateLLVMGlobal`: a declaration of a `weak`
        // variable (or a weak imported one) is an `extern_weak` reference.
        let weak = ast.is_weak(first);
        let section = self.decl_section(first);
        let code_model = self.code_model_of(d);
        let gv = self.m.global_mut(g);
        gv.linkage = if weak { Linkage::ExternWeak } else { Linkage::External };
        gv.visibility = vis;
        gv.section = section;
        gv.code_model = code_model;
        gv.align = Some(align);
        gv.is_constant = constant;
        // A variable in an address space is a global of the space (clang
        // `GetOrCreateLLVMGlobal`'s `getGlobalVarAddressSpace`).
        let space = ast.types.addr_space(ty).llvm();
        if space != 0 {
            self.m.set_global_addrspace(g, space);
        }
        self.gvars.insert(first, g);
        self.mark_tls(first, g, false);
        self.available_externally(first, g, ty)?;
        Ok(g)
    }

    /// clang `GetOrCreateLLVMGlobal`: a `const` static data member with
    /// an in-class initializer and no definition in this translation
    /// unit exposes its value as an `available_externally` constant.
    /// Also (clang 22, WP-1523) an inline static data member that an
    /// imported named-module unit defines `weak_odr` in its purview
    /// because of its redundant redeclaration (`constexpr int A::n;`).
    /// And (WP-1653) a namespace-scope variable an imported named-module
    /// unit defines in its purview, not inline and not an implicit or
    /// explicit instantiation (so the module's object holds its one
    /// strong definition): clang `GetOrCreateLLVMGlobal`'s
    /// `!D->hasDefinition() && D->hasInit()` holds for it, so a `const`
    /// one (`export constexpr int c = 5;`, `export const int c = 5;`, an
    /// explicit specialization of a variable template, a class object
    /// with constant destruction) is `available_externally` with its
    /// value. Not followed where clang's result is not link-equivalent:
    /// a `thread_local` one (clang 22 emits a strong definition in the
    /// importer) and a value naming an internal-linkage entity (clang
    /// points it at the importer's own copy); both stay `external`.
    fn available_externally(&mut self, first: DeclId, g: GlobalId, ty: QualType) -> R<()> {
        let ast = self.ast;
        if self.m.global(g).linkage == Linkage::ExternWeak {
            return Ok(());
        }
        let owner = ast.modules.owner(first);
        let from_module = owner.purview
            && ast.modules.is_imported_named_unit(owner.unit)
            && !mangle::is_internal_symbol(ast, first);
        // [temp.explicit]/14 (WP-4180): a variable under an explicit
        // instantiation declaration (`extern template`) has no definition
        // emitted here; clang `GetOrCreateLLVMGlobal` still exposes a constant
        // initializer on its defining (or sole in-class) declaration as
        // `available_externally constant`.
        if self.is_explicit_inst_declaration(first) {
            let init_decl =
                ast.redecls_of(first).find(|&r| ast.is_var_definition(r)).unwrap_or(first);
            let init = ast.decls.var(init_decl).and_then(|v| v.init);
            return self.available_externally_init(first, g, ty, init, from_module);
        }
        let in_record = ast.decls.get(first).ctx().is_some_and(|c| {
            ast.decls.get(c).kind().payload() == kiln_ast::decl::PayloadClass::Record
        });
        if !in_record {
            let strong = from_module
                && !self.var_is_inline(first)
                && self.var_instantiation_linkage(first).is_none()
                && ast
                    .decls
                    .var(first)
                    .is_some_and(|v| v.spec.tls() == kiln_ast::decl::TlsKind::None);
            if strong {
                let init =
                    ast.redecls_of(first).find_map(|r| ast.decls.var(r).and_then(|v| v.init));
                return self.available_externally_init(first, g, ty, init, true);
            }
            return Ok(());
        }
        let imported = from_module && self.var_strong_inline(first);
        if !imported && (ast.redecls_of(first).count() > 1 || self.var_is_inline(first)) {
            return Ok(());
        }
        // A specialization of a member variable template that has an
        // out-of-class definition (`template<class T> constexpr int
        // V::n;` before C++17) is defined by it (WP-1517).
        if let Some((_, info)) = ast.spec_info(first)
            && ast.redecls_of(info.from).any(|r| {
                ast.decls.lexical_ctx(r).is_some_and(|l| {
                    ast.decls.get(l).kind().payload() != kiln_ast::decl::PayloadClass::Record
                })
            })
        {
            return Ok(());
        }
        let init = ast.decls.var(first).and_then(|v| v.init);
        self.available_externally_init(first, g, ty, init, false)
    }

    /// The value part of [`Self::available_externally`]: a `const`
    /// variable without `mutable` members or non-trivial destruction (or a
    /// reference) whose initializer `init` folded gets it as an
    /// `available_externally constant`. When `check_local` is set (an imported
    /// named-module variable), the value must name no internal-linkage entity.
    fn available_externally_init(
        &mut self,
        first: DeclId,
        g: GlobalId,
        ty: QualType,
        init: Option<kiln_ast::ExprId>,
        check_local: bool,
    ) -> R<()> {
        let ast = self.ast;
        let is_ref = ast.types.is_reference(ty);
        if !is_ref && (!ast.types.effective_quals(ty).is_const() || has_mutable(ast, ty)) {
            return Ok(());
        }
        if !is_ref && self.var_destructed_class(first, ty).is_some() {
            return Ok(());
        }
        // A member of a class with internal linkage too (clang: its
        // odr-use without a definition is ill-formed, no diagnostic
        // required, and fails to link either way; WP-1517).
        let Some(init) = init else { return Ok(()) };
        let c = if ast.is_trivial_default_construction(init) {
            self.null_const(ty)?
        } else {
            let Some(c) = self.folds.get(init) else { return Ok(()) };
            self.const_value(c, ty, Some(init), true)?
        };
        if check_local && self.names_local_global(c) {
            return Ok(());
        }
        let ity = self.m.const_type(c);
        if ity != self.m.global(g).value_type() {
            if self.m.global(g).initializer().is_some() {
                return Ok(());
            }
            self.m.retype_global_to_end(g, ity);
        }
        if let Err(e) = self.m.set_initializer(g, Some(c)) {
            return err(Some(ast.decls.get(first).loc()), format!("bad initializer: {e:?}"));
        }
        let gv = self.m.global_mut(g);
        gv.is_constant = true;
        gv.linkage = Linkage::AvailableExternally;
        Ok(())
    }

    /// Whether constant `c` refers to a private or internal global (one
    /// a unit's copy of would differ from the defining unit's).
    fn names_local_global(&self, c: Value) -> bool {
        use kiln_llvm::ConstData as K;
        let mut stack = vec![c];
        let mut seen = 0usize;
        while let Some(v) = stack.pop() {
            seen += 1;
            if seen > 4096 {
                return true;
            }
            let v = self.m.resolve(v);
            let local = match v.get() {
                kiln_llvm::ValueRef::Global(g) => self.m.global(g).linkage.is_local(),
                kiln_llvm::ValueRef::Func(f) => self.m.func(f).linkage.is_local(),
                kiln_llvm::ValueRef::Alias(a) => self.m.alias(a).linkage.is_local(),
                _ => false,
            };
            if local {
                return true;
            }
            match self.m.const_of(v) {
                Some(
                    K::Array { elems, .. } | K::Struct { elems, .. } | K::Vector { elems, .. },
                ) => {
                    stack.extend(elems.iter().copied());
                }
                Some(K::Gep { ops, .. }) => stack.extend(ops.iter().copied()),
                Some(
                    K::Splat { elem: x, .. }
                    | K::Cast { val: x, .. }
                    | K::DsoLocalEquivalent(x)
                    | K::NoCfi(x),
                ) => stack.push(*x),
                Some(K::Binary { lhs, rhs, .. }) => stack.extend([*lhs, *rhs]),
                Some(K::BlockAddress { .. }) => return true,
                _ => {}
            }
        }
        false
    }

    /// The alignment of global variable of type `ty`.
    pub fn global_align(&mut self, ty: QualType) -> u64 {
        let (size, align) = self.size_align(ty);
        if self.is_x86() && self.ast.types.is_array(ty) && size >= 16 {
            align.max(16)
        } else {
            align
        }
    }

    /// The alignment of variable `first`'s object as a whole: its
    /// definition's (which carries every earlier declaration's
    /// alignment attributes), else its latest declaration's. A later
    /// redeclaration's `aligned` does not reach the definition
    /// ([`kiln_abi::layout::decl_align`] reads a declaration and those
    /// before it; WP-2830).
    pub fn entity_var_align(&mut self, first: DeclId) -> u64 {
        let d = self.ast.definition(first).unwrap_or_else(|| self.ast.latest(first));
        self.var_align(d)
    }

    /// The alignment of the storage of variable `d` (clang
    /// `getDeclAlign(D)`): its `alignas`/`aligned` attribute, else
    /// [`Self::global_align`] of its type ([dcl.align]/5).
    ///
    /// Cached per variable: `decl_align` lays the type out afresh on every
    /// call (a new `Layouter`), and a global is named once per use, so a
    /// function naming a global of a class with N fields M times cost
    /// O(M * N) (found in downstream code: a generated function with about
    /// five thousand stores to members of one global, 2.5 s of IR
    /// emission). Code generation runs after Sema, so the answer cannot
    /// change.
    pub fn var_align(&mut self, d: DeclId) -> u64 {
        if let Some(&a) = self.var_aligns.get(&d) {
            return a;
        }
        // clang 19 `tryEmitGlobalCompoundLiteral` aligns a file-scope
        // compound literal to its type alignment (no x86-64 large-array
        // bump); clang 22 uses the variable rule.
        let literal_type_align =
            self.opts.clang_compat < 22 && self.ast.decls.compound_literal_of(d).is_some();
        let a = kiln_abi::layout::decl_align(self.ast, d, self.target, literal_type_align);
        self.var_aligns.insert(d, a);
        a
    }

    /// The symbol of namespace-scope or static data member variable
    /// `first`: its mangled name, or `.compoundliteral` for the object of
    /// a namespace-scope array compound literal (uniqued by the module).
    fn var_symbol(&mut self, first: DeclId) -> String {
        if self.ast.decls.compound_literal_of(first).is_some() {
            return ".compoundliteral".to_owned();
        }
        mangle::mangle_decl(self.ast, &mut self.anon, first)
    }

    /// clang `EmitGlobalVarDefinition`.
    fn emit_var_def(&mut self, d: DeclId) -> R<()> {
        let ast = self.ast;
        let first = ast.first(d);
        let v = ast.decls.var(d).expect("var");
        let ty = ast.decls.get(d).ty().expect("var type");
        let loc = Some(ast.decls.get(d).loc());
        // A trivial default constructor does nothing; the static object
        // is zero-initialized ([basic.start.static]/2).
        // clang `getAnyInitializer`: an out-of-line definition of a static
        // data member takes the in-class initializer.
        let any_init = v
            .init
            .or_else(|| ast.redecls_of(first).find_map(|r| ast.decls.var(r).and_then(|x| x.init)));
        let mut needs_init = false;
        let init = match any_init.filter(|&i| !ast.is_trivial_default_construction(i)) {
            // clang `EmitGlobalVarDefinition`: `loader_uninitialized` is
            // `undef` (WP-813).
            None if self.has_fn_attr(d, kiln_ast::attr::AttrKind::LOADER_UNINITIALIZED) => {
                let z = self.null_const(ty)?;
                let t = self.m.const_type(z);
                self.m.const_undef(t)
            }
            None => self.null_const(ty)?,
            Some(e) => {
                if let Some(c) = self.folds.get(e) {
                    self.const_value(c, ty, Some(e), true)?
                } else {
                    // Dynamic initialization ([basic.start.dynamic]): zero
                    // until the initialization function runs.
                    needs_init = true;
                    self.dynamic_storage_const(ty, Some(e))?
                }
            }
        };
        let is_ref = ast.types.is_reference(ty);
        let needs_dtor = !is_ref && self.var_destructed_class(first, ty).is_some();
        let ity = self.m.const_type(init);
        // The symbol is held by a function or alias of another entity
        // (WP-1663): a declaration of it is replaced by this variable
        // ([`Cg::var_def_over_symbol`]; spec/codegen.md "One global per
        // symbol").
        let held = match self.gvars.get(&first) {
            Some(&g) if self.m.resolve(Value::global(g)) != Value::global(g) => {
                Some(self.m.resolve(Value::global(g)))
            }
            _ => None,
        };
        if let Some(h) = held {
            let Some(g) = self.var_def_over_symbol(d, h, ity)? else { return Ok(()) };
            self.gvars.insert(first, g);
            self.mark_tls(first, g, false);
        }
        let g = if let Some(&g) = self.gvars.get(&first) {
            // A declaration created by an earlier use has the memory type;
            // a union initialized through a non-largest member (or a
            // struct holding one) has its initializer's type instead.
            if self.m.global(g).value_type() != ity {
                if self.m.global(g).initializer().is_some() {
                    return err(loc, "global redeclared with a different IR type");
                }
                self.m.retype_global_to_end(g, ity);
            }
            g
        } else {
            let name = self.var_symbol(first);
            // A declaration of another variable with the same asm label
            // is this definition's global (clang `GetOrCreateLLVMGlobal`
            // with `IsForDefinition` replaces it by one of the
            // initializer's type at the end of the module).
            let shared = mangle::asm_label(ast, first)
                .or_else(|| self.weakref_syms.contains(&name).then(String::new))
                .and_then(|_| self.m.get_global(&name))
                .filter(|&g| self.m.global(g).initializer().is_none());
            self.weakref_syms.remove(&name);
            let g = match shared {
                Some(g) => {
                    self.m.retype_global_to_end(g, ity);
                    g
                }
                None => match self.m.add_global_unless_held(&name, ity) {
                    Ok(g) => g,
                    // The symbol is held (WP-1663): as above.
                    Err(h) => match self.var_def_over_symbol(d, h, ity)? {
                        Some(g) => g,
                        None => return Ok(()),
                    },
                },
            };
            self.gvars.insert(first, g);
            self.mark_tls(first, g, false);
            self.m.global_mut(g).code_model = self.code_model_of(d);
            g
        };
        // The definition of a variable in an address space (as
        // `get_gvar`'s declaration).
        let space = ast.types.addr_space(ty).llvm();
        if space != 0 {
            self.m.set_global_addrspace(g, space);
        }
        let internal = mangle::is_internal_symbol(ast, d);
        let instantiated = self.var_instantiation_linkage(first);
        let inline = self.var_is_inline(d) || instantiated.is_some();
        let quals = ast.types.effective_quals(ty);
        let constant =
            ((quals.is_const() && !has_mutable(ast, ty)) || is_ref) && !needs_init && !needs_dtor;
        let align = self.var_align(d);
        let name = self.m.global(g).name().to_owned();
        // clang `getLLVMLinkageForDeclarator`: `selectany` makes a
        // definition that is not already discardable `weak_odr`, and
        // `shouldBeInCOMDAT` puts it in a comdat either way.
        let selectany = !internal && ast.is_selectany(d);
        let comdat = if (inline || selectany) && !internal {
            Some(self.m.comdat(&name, ComdatKind::Any))
        } else {
            None
        };
        if let Err(e) = self.m.set_initializer(g, Some(init)) {
            return err(loc, format!("bad initializer: {e:?}"));
        }
        // Set before the initialization function, whose guard copies it.
        let vis = if internal { Visibility::Default } else { self.decl_visibility(d, true) };
        let weak_attr = !internal && ast.is_weak_decl(d);
        let section = self.decl_section(d);
        // C `-fcommon` or a GNU `common` attribute on some declaration:
        // only tentative definitions, no section or TLS (clang
        // `isVarDeclStrongDefinition`).
        let common = (self.opts.common || ast.has_common_attr(d))
            && self.opts.c.is_some()
            && section.is_none()
            && ast.decls.var(d).is_some_and(|v| v.spec.storage() == VarStorage::None)
            && ast.redecls_of(d).all(|r| ast.decls.var(r).is_some_and(|v| v.init.is_none()))
            && !self.var_is_tls(d);
        let sanitizer = self.global_sanitizer(d, g, needs_init);
        let strong_inline = inline && instantiated.is_none() && self.var_strong_inline(d);
        let gv = self.m.global_mut(g);
        gv.is_constant = constant && !common;
        gv.align = Some(align);
        gv.visibility = vis;
        gv.section = section;
        gv.sanitizer = sanitizer;
        if internal {
            gv.linkage = Linkage::Internal;
            gv.dso_local = false;
        } else if weak_attr {
            // clang `getLLVMLinkageForDeclarator` (since clang 15,
            // D126324): plain `weak` for a constant too, since the
            // definition may be replaced at link time.
            gv.linkage = Linkage::Weak;
            gv.dso_local = true;
            gv.comdat = comdat;
        } else if inline {
            // clang `GVA_StrongODR` for the redundantly redeclared
            // `constexpr` member ([`Self::var_strong_inline`]).
            let plain = if strong_inline { Linkage::WeakOdr } else { Linkage::LinkOnceOdr };
            gv.linkage = instantiated.unwrap_or(plain);
            gv.dso_local = true;
            gv.comdat = comdat;
        } else if selectany {
            gv.linkage = Linkage::WeakOdr;
            gv.dso_local = true;
            gv.comdat = comdat;
        } else if common {
            gv.linkage = Linkage::Common;
            gv.dso_local = true;
        } else {
            gv.linkage = Linkage::External;
            gv.dso_local = true;
        }
        self.pragma_var_sections(d, g);
        self.add_global_annotations(d, gval(g))?;
        self.note_used_attrs(d, gval(g));
        if needs_init || needs_dtor {
            if self.module_var_inits == ModuleVarInitMode::Deferred {
                self.to_emit.push(Def::VarInit(d, g, needs_init));
                self.reserve_module_var_init_slot(first, d);
            } else {
                self.emit_var_init_fn(d, g, needs_init)?;
            }
        }
        self.di_global_var(d, g);
        Ok(())
    }

    /// The linkage of the definition of variable `first` when it is a
    /// template instantiation (clang `getLVForDecl` /
    /// `GetLLVMLinkageVarDefinition`): `weak_odr` for an explicit
    /// instantiation definition ([temp.explicit]), `linkonce_odr` for an
    /// implicit instantiation; `None` for an explicit specialization or a
    /// non-templated variable.
    pub(crate) fn var_instantiation_linkage(&self, first: DeclId) -> Option<Linkage> {
        let ast = self.ast;
        let explicit = |k: SpecKind| k == SpecKind::ExplicitInstantiationDefinition;
        match ast.templ_link(first).get() {
            Some((TemplLinkKind::MemberOfSpecialization, i)) => {
                let m = ast.templates.member_spec(i)?;
                if m.kind == SpecKind::ExplicitSpecialization
                    || ast.has_written_out_of_class_member_def(first)
                {
                    return None;
                }
                if explicit(m.kind)
                    || self.explicit_inst_kind(first)
                        == Some(SpecKind::ExplicitInstantiationDefinition)
                {
                    Some(Linkage::WeakOdr)
                } else {
                    Some(Linkage::LinkOnceOdr)
                }
            }
            Some((TemplLinkKind::Specialization, _)) => match ast.spec_info(first)?.1.kind {
                SpecKind::ExplicitSpecialization
                    if ast.class_scope_specialization_pattern(first).is_some() =>
                {
                    Some(Linkage::LinkOnceOdr)
                }
                SpecKind::ExplicitSpecialization => None,
                k if explicit(k) => Some(Linkage::WeakOdr),
                _ => Some(Linkage::LinkOnceOdr),
            },
            _ => None,
        }
    }

    /// A function-local `static` variable (clang `EmitStaticVarDecl`).
    pub fn static_local(&mut self, d: DeclId) -> R<GlobalId> {
        let ast = self.ast;
        let first = ast.first(d);
        if let Some(&g) = self.static_locals.get(&first) {
            return Ok(g);
        }
        let v = ast.decls.var(d).expect("var");
        let ty = ast.decls.get(d).ty().expect("var type");
        let loc = Some(ast.decls.get(d).loc());
        // clang `CreateStaticVarDecl`: the global exists (with the memory
        // type) before its initializer is emitted, so constants the
        // initializer creates follow it and a self-reference resolves.
        // The discriminator counts earlier static locals of the same name in
        // the same function (emission order is declaration order).
        let key = (mangle::enclosing_function(ast, first), mangle::decl_name(ast, first));
        let index = {
            let n = self.static_local_names.entry(key).or_insert(0);
            *n += 1;
            *n - 1
        };
        let name = mangle::mangle_static_local(ast, &mut self.anon, first, index);
        let mt = self.mty(ty);
        let g = self.m.add_global(&name, mt);
        let space = ast.types.addr_space(ty).llvm();
        if space != 0 {
            self.m.set_global_addrspace(g, space);
        }
        self.gi.local_index.insert(first, index);
        let align = self.var_align(d);
        let init_expr = v.init.filter(|&e| !ast.is_trivial_default_construction(e));
        let dynamic = self.static_needs_init(d, init_expr);
        let constant = (ast.types.effective_quals(ty).is_const() && !has_mutable(ast, ty)
            || ast.types.is_reference(ty))
            && !dynamic;
        let encl = mangle::enclosing_function(ast, first);
        let inline_fn = encl.is_some_and(|f| {
            (self.fn_is_inline(f) || self.is_explicit_inst_definition(f)) && !self.fn_internal(f)
        });
        let comdat = if inline_fn { Some(self.m.comdat(&name, ComdatKind::Any)) } else { None };
        let vis = if inline_fn { self.decl_visibility(first, true) } else { Visibility::Default };
        let section = self.decl_section(d);
        let sanitizer = self.global_sanitizer(d, g, false);
        let gv = self.m.global_mut(g);
        gv.is_constant = constant;
        gv.align = Some(align);
        gv.visibility = vis;
        gv.section = section;
        gv.sanitizer = sanitizer;
        if inline_fn {
            gv.linkage = Linkage::LinkOnceOdr;
            gv.dso_local = true;
            gv.comdat = comdat;
        } else {
            gv.linkage = Linkage::Internal;
        }
        self.mark_tls(first, g, true);
        self.static_locals.insert(first, g);
        self.pragma_var_sections(d, g);
        // clang `AddInitializerToStaticVarDecl`.
        // A dynamic initializer runs, guarded, at the declaration
        // statement ([stmt.dcl]/3; `static_local_init`).
        let labels = self.label_addrs;
        let init = match init_expr.and_then(|e| self.folds.get(e).map(|c| (e, c))) {
            None => self.dynamic_storage_const(ty, init_expr)?,
            Some((e, c)) => self.const_value(c, ty, Some(e), true)?,
        };
        if self.label_addrs != labels
            && let Some(f) = self.f.func
        {
            self.label_statics.insert(first, f);
        }
        let ity = self.m.const_type(init);
        if ity != mt {
            self.m.set_global_value_type(g, ity);
        }
        if let Err(e) = self.m.set_initializer(g, Some(init)) {
            return err(loc, format!("bad initializer: {e:?}"));
        }
        Ok(g)
    }

    /// The global of template parameter object `d` ([temp.param]/8):
    /// a `linkonce_odr` constant in its own comdat holding its value, or
    /// an `internal` one when its value names an entity without external
    /// linkage (clang `GetAddrOfTemplateParamObject`).
    pub fn param_object_global(&mut self, d: DeclId) -> R<GlobalId> {
        if let Some(&g) = self.gvars.get(&d) {
            return Ok(g);
        }
        let ast = self.ast;
        let loc = Some(ast.decls.get(d).loc());
        let Some(v) = ast.templates.param_object_value(d) else {
            return err(loc, "template parameter object without a value");
        };
        let ty = ast.decls.get(d).ty().unwrap_or(QualType::INT);
        let init = self.const_value(v, ty, None, true)?;
        let name = mangle::mangle_param_object(ast, &mut self.anon, d);
        if let Some(g) = self.m.get_global(&name) {
            self.gvars.insert(d, g);
            return Ok(g);
        }
        let ity = self.m.const_type(init);
        let g = self.m.add_global(&name, ity);
        self.gvars.insert(d, g);
        if let Err(e) = self.m.set_initializer(g, Some(init)) {
            return err(loc, format!("bad initializer: {e:?}"));
        }
        // An object whose type or value names an entity without external
        // linkage is `internal`; clang 19 keeps its comdat, clang 22 drops
        // it. Neither sets an alignment.
        let internal = mangle::is_internal_symbol(ast, d);
        let comdat = (!internal || self.opts.clang_compat < 22)
            .then(|| self.m.comdat(&name, ComdatKind::Any));
        // clang: a template parameter object has the visibility of its
        // type (and value; not modelled: spec/codegen.md "Symbol
        // visibility"), not the global mode.
        let vis = if internal || !self.vis_active {
            Visibility::Default
        } else {
            self.type_visibility(ty)
        };
        let gv = self.m.global_mut(g);
        gv.is_constant = true;
        gv.visibility = vis;
        gv.linkage = if internal { Linkage::Internal } else { Linkage::LinkOnceOdr };
        gv.dso_local = !internal;
        gv.comdat = comdat;
        Ok(g)
    }

    /// A private `unnamed_addr` constant named `base`, uniqued `.N` by the
    /// module's one counter as LLVM's `ValueSymbolTable::makeUniqueName`
    /// (`.str.1`, `.constant.2`, `.str.3`).
    pub fn private_const(&mut self, base: &str, init: Value, align: u64) -> GlobalId {
        let ty = self.m.const_type(init);
        let g = self.m.add_global(base, ty);
        let _ = self.m.set_initializer(g, Some(init));
        let gv = self.m.global_mut(g);
        gv.linkage = Linkage::Private;
        gv.unnamed_addr = UnnamedAddr::Global;
        gv.is_constant = true;
        gv.align = Some(align);
        g
    }

    /// clang `createUnnamedGlobalFrom` for the local variable `d`: the
    /// private `__const.<function>.<variable>` constant holding `k`, where
    /// `<function>` is the mangled name of the function declaring `d`
    /// (clang `getParentFunctionOrMethod`; a constructor or destructor is
    /// spelled by its plain name). One global per variable is cached and
    /// reused while its initializer is `k` (raising its alignment to
    /// `align`), so the memcpy that initializes `d` and a lambda naming
    /// `d` without odr-using it ([basic.def.odr]/5) share one global.
    pub(crate) fn unnamed_global_from(&mut self, d: DeclId, k: Value, align: u64) -> GlobalId {
        let ast = self.ast;
        let first = ast.first(d);
        if let Some(&g) = self.unnamed_consts.get(&first)
            && self.m.global(g).initializer() == Some(k)
        {
            let gv = self.m.global_mut(g);
            if gv.align.is_some_and(|a| a < align) {
                gv.align = Some(align);
            }
            return g;
        }
        let parent = mangle::enclosing_function(ast, d);
        let fname = match parent.map(|p| (p, ast.decls.get(p).kind())) {
            // clang `getNameAsString`: the class name, without template
            // arguments.
            Some((p, k @ (DeclKind::CXXConstructor | DeclKind::CXXDestructor))) => {
                let class = ast.decls.get(p).ctx().map(|c| mangle::decl_name(ast, c));
                let tilde = if k == DeclKind::CXXDestructor { "~" } else { "" };
                format!("{tilde}{}", class.unwrap_or_default())
            }
            // The function being emitted: its symbol.
            Some((p, _)) if self.f.decl.is_some_and(|c| ast.first(c) == ast.first(p)) => {
                self.f.func.map(|f| self.m.func(f).name().to_owned()).unwrap_or_default()
            }
            Some((p, _)) => mangle::mangle_decl(ast, &mut self.anon, ast.first(p)),
            None => self.f.func.map(|f| self.m.func(f).name().to_owned()).unwrap_or_default(),
        };
        let name = format!("__const.{fname}.{}", mangle::decl_name(ast, d));
        let g = self.private_const(&name, k, align);
        self.unnamed_consts.insert(first, g);
        g
    }

    /// The global holding a string literal of array type `arr` (clang
    /// `GetAddrOfConstantStringFromLiteral`).
    pub fn string_global(&mut self, bytes: &[u8], elem_size: u64, n_elems: u64) -> GlobalId {
        self.string_global_named(bytes, elem_size, n_elems, ".str")
    }

    /// [`Self::string_global`] naming a new global `name` (clang's
    /// `GetAddrOfConstantStringFromLiteral(S, Name)`; an equal constant
    /// already emitted is reused whatever its name).
    pub fn string_global_named(
        &mut self,
        bytes: &[u8],
        elem_size: u64,
        n_elems: u64,
        name: &str,
    ) -> GlobalId {
        let et = match elem_size {
            1 => LTy::I8,
            2 => LTy::I16,
            _ => LTy::I32,
        };
        let at = self.m.types.array(et, n_elems);
        if let Some(&g) = self.strings.get(&(at, bytes.to_vec())) {
            return g;
        }
        let init = if elem_size == 1 {
            self.m.const_bytes(bytes)
        } else {
            let mut es = Vec::new();
            for c in bytes.chunks(elem_size as usize) {
                let mut v: u64 = 0;
                for (i, b) in c.iter().enumerate() {
                    v |= u64::from(*b) << (8 * i);
                }
                es.push(self.m.const_int(et, i128::from(v)));
            }
            self.m.const_array(et, &es).expect("string array")
        };
        let g = self.private_const(name, init, elem_size);
        self.strings.insert((at, bytes.to_vec()), g);
        g
    }

    // ---- module trailer ------------------------------------------------

    fn trailer(&mut self) {
        // spec/codegen.md §7a "One global per symbol": a renamed `name.N`
        // beside a `name` where both have non-local linkage is two LLVM
        // globals for one symbol (WP-1620). Checked in debug builds (the
        // corpus); the cost is one entry per rename.
        debug_assert!(
            self.m.external_name_collisions().is_empty(),
            "two non-local globals for one symbol: {:?}",
            self.m.external_name_collisions()
        );
        self.finish_dso_local();
        self.coverage_list_attrs();
        let fp = self.frame_pointer().module_flag();
        let direct_access = self.direct_access_external_data();
        self.finish_debug_info();
        let has_di = self.di.is_some();
        let h = self.opts.hardening.clone();
        let x86 = self.is_x86();
        self.instr_profile_trailer();
        let m = &mut self.m;
        // clang 19 emits an empty `!llvm.linker.options` when the language
        // has modules (C++20 and later); clang 20+ emits none.
        if self.opts.clang_compat < 22 && self.opts.cxx_modules {
            m.add_named_metadata("llvm.linker.options", &[]);
        }
        // `#pragma comment(lib, "...")` (ELF; WP-4111): `!llvm.dependent-libraries`
        // (after `!llvm.linker.options`, before `!llvm.module.flags`).
        if !self.ast.dependent_libraries.is_empty() {
            let mut nodes = Vec::with_capacity(self.ast.dependent_libraries.len());
            for &lit in &self.ast.dependent_libraries {
                let s = m.md_string(self.ast.strings.bytes(lit));
                nodes.push(m.md_tuple(&[Some(s)]));
            }
            m.add_named_metadata("llvm.dependent-libraries", &nodes);
        }
        // clang `CodeGenModule::Release`: the DWARF version (whenever one
        // was given), then the debug metadata version (spec/codegen.md
        // "Debug information").
        if let Some(v) = self.opts.debug.dwarf_version {
            m.add_module_flag_i32(7, "Dwarf Version", i32::try_from(v).unwrap_or(5));
        }
        if matches!(self.opts.reloc, RelocModel::Pic(_))
            && self.opts.semantic_interposition == Some(true)
        {
            m.add_module_flag_i32(1, "SemanticInterposition", 1);
        }
        if has_di {
            m.add_module_flag_i32(2, "Debug Info Version", 3);
        }
        m.add_module_flag_i32(1, "wchar_size", 4);
        // clang `CodeGenModule::Release` (WP-813): `-fcf-protection`
        // (x86's `checkCFProtection*Supported`) and
        // `-mfunction-return=thunk-extern`.
        if h.cf_protection_return && x86 {
            m.add_module_flag_i32(8, "cf-protection-return", 1);
        }
        if h.cf_protection_branch && x86 {
            m.add_module_flag_i32(8, "cf-protection-branch", 1);
        }
        if h.fn_return_thunk_extern && x86 {
            m.add_module_flag_i32(4, "function_return_thunk_extern", 1);
        }
        // WP-846: the branch protection flags (`Min`; clang 22 gives them
        // the value 2).
        let bp_value = if self.opts.clang_compat >= 22 { 2 } else { 1 };
        for f in h.branch_protection.module_flags().into_iter().filter(|_| !x86) {
            m.add_module_flag_i32(8, f, bp_value);
        }
        // WP-1411: `-fstack-clash-protection` (`Override`) and a
        // non-default `-mstack-probe-size=` (`Min`), as clang's `Release`.
        if h.stack_clash_protection {
            let v = m.md_string(b"inline-asm");
            m.add_module_flag(4, "probe-stack", v);
        }
        if let Some(n) = h.stack_probe_size {
            // clang's `uint32_t` overload: the bits, read as `i32`.
            m.add_module_flag_i32(8, "stack-probe-size", i32::from_ne_bytes(n.to_ne_bytes()));
        }
        match self.opts.reloc {
            RelocModel::Static => {}
            RelocModel::Pic(l) => m.add_module_flag_i32(8, "PIC Level", i32::from(l)),
            RelocModel::Pie(l) => {
                m.add_module_flag_i32(8, "PIC Level", i32::from(l));
                m.add_module_flag_i32(7, "PIE Level", i32::from(l));
            }
        }
        // clang `CodeGenModule::Release`: the x86-64 large data threshold
        // is `-mlarge-data-threshold=`, else the driver's 65536 for
        // `medium` and 0 for `large`.
        if let Some(cm) = self.opts.code_model {
            m.add_module_flag_i32(1, "Code Model", cm.flag_value());
            if self.target.triple.arch == Arch::X86_64
                && matches!(cm, CodeModel::Medium | CodeModel::Large)
            {
                let t = self
                    .opts
                    .large_data_threshold
                    .map_or(if cm == CodeModel::Medium { 65536 } else { 0 }, i64::from);
                m.add_module_flag_i64(1, "Large Data Threshold", t);
            }
        }
        if self.opts.no_plt {
            m.add_module_flag_i32(7, "RtLibUseGOT", 1);
        }
        if direct_access != (self.opts.reloc == RelocModel::Static) {
            m.add_module_flag_i32(7, "direct-access-external-data", i32::from(direct_access));
        }
        match self.opts.unwind_tables {
            Some(UnwindTables::Async) => m.add_module_flag_i32(7, "uwtable", 2),
            Some(UnwindTables::Sync) => m.add_module_flag_i32(7, "uwtable", 1),
            None => {}
        }
        if let Some(v) = fp {
            m.add_module_flag_i32(7, "frame-pointer", v);
        }
        // clang `EmitAssemblyHelper::RunOptimizationPipeline`'s LTO flags,
        // after the frontend's (WP-873).
        match self.opts.lto.filter(|_| self.opts.lto_module_flags) {
            Some(crate::Lto::Full) => {
                m.add_module_flag_i32(1, "ThinLTO", 0);
                m.add_module_flag_i32(1, "EnableSplitLTOUnit", 1);
            }
            Some(crate::Lto::Thin { split }) => {
                m.add_module_flag_i32(1, "EnableSplitLTOUnit", i32::from(split));
            }
            None => {}
        }
        // clang `CodeGenModule::EmitCoverageFile` (WP-941): one entry per
        // compile unit.
        if let (Some((notes, data)), Some(di)) = (&self.opts.coverage.gcov, self.di.as_deref()) {
            let cu = di.cu;
            let n = m.md_string(notes.as_bytes());
            let d = m.md_string(data.as_bytes());
            let e = m.md_tuple(&[Some(n), Some(d), Some(cu)]);
            m.add_named_metadata("llvm.gcov", &[e]);
        }
        m.add_ident(&self.opts.ident);
        self.tbaa_errno();
    }
}

/// Whether a record type has a `mutable` member (never in M2, which has no
/// `mutable`), which keeps a const global out of read-only memory.
/// Whether `ty` (or its array element type) is a class with a `mutable`
/// member, directly or in a subobject: a `const` object of such a type
/// is not emitted `constant` (clang `isTypeConstant`, `hasMutableFields`).
/// The x86-64 AVX ABI level of the translation unit (clang
/// `X86TargetInfo::getABI`, spec/landed/abi/WP-1418.md): from the module's
/// feature map ([`CodegenOptions::target_features`], `-march=` and
/// `-m<feature>` resolved by the driver), never a function's `target`
/// attribute. `None` on `AArch64` and for the default `x86-64` map.
fn avx_level(target: &Target, opts: &CodegenOptions) -> kiln_abi::call::AvxLevel {
    if target.triple.arch != Arch::X86_64 {
        return kiln_abi::call::AvxLevel::None;
    }
    kiln_abi::call::AvxLevel::from_features(|name| {
        opts.target_features
            .iter()
            .rev()
            .find(|e| e.get(1..) == Some(name))
            .is_some_and(|e| e.starts_with('+'))
    })
}

pub(crate) fn has_mutable(ast: &Ast, ty: QualType) -> bool {
    let mut t = ast.types.canonical(ty);
    while let Some(e) = ast.types.element(t) {
        t = ast.types.canonical(e);
    }
    ast.types.as_record(t).is_some_and(|r| {
        let def = ast.definition(r).unwrap_or(r);
        ast.decls.record(def).is_some_and(|x| x.defn.contains(DefinitionBits::HAS_MUTABLE_FIELDS))
    })
}

/// clang `QualType::isConstantStorage(Ctx, false, false)`, the constness
/// `GetOrCreateLLVMGlobal` gives a declaration: a reference (its slot is
/// never rebound), or a `const` object whose base element type is not a
/// class (one might be constructed or destroyed at run time).
fn constant_storage(ast: &Ast, ty: QualType) -> bool {
    if ast.types.is_reference(ty) {
        return true;
    }
    let mut t = ast.types.canonical(ty);
    while let Some(e) = ast.types.element(t) {
        t = ast.types.canonical(e);
    }
    ast.types.effective_quals(ty).is_const() && ast.types.as_record(t).is_none()
}

/// `Value` of a global.
pub(crate) fn gval(g: GlobalId) -> Value {
    Value::global(g)
}

/// The inlining attributes of a definition ([`Cg::def_inline_attrs`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DefInline {
    /// `noinline optnone`: the default at -O0, or an `optnone` attribute.
    OptNone,
    /// `noinline` alone: `always_inline` together with `noinline`,
    /// `naked`, `minsize` at -O0, or `noinline` above -O0.
    NoInline,
    /// `alwaysinline`.
    Always,
    /// `inlinehint`: an `inline`-specified function above -O0.
    Hint,
    /// Nothing: any other function above -O0.
    Plain,
}

/// The inputs of [`Cg::def_fn_attrs`]: the flags that decide a
/// definition's function attributes.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent attribute flags")]
pub(crate) struct DefFnAttrs {
    /// The function (its `target("...")` attribute).
    pub(crate) decl: Option<DeclId>,
    pub(crate) is_main: bool,
    pub(crate) nounwind: bool,
    pub(crate) mustprogress: bool,
    pub(crate) vector_width: u64,
    pub(crate) noreturn: bool,
    /// `noinline optnone`, `noinline`, `alwaysinline`, `inlinehint` or
    /// nothing ([`Cg::def_inline_attrs`]).
    pub(crate) inline: DefInline,
    /// `const` / `pure` attributes (`crate::builtins::const_pure_attrs`).
    pub(crate) extra: Vec<Attr>,
    /// What `StartFunction` knows of the function (WP-813).
    pub(crate) start: crate::class_b::StartDecl,
}

/// Removes `optsize` and `minsize` (an `optnone` function).
fn strip_size_attrs(a: &mut Vec<Attr>) {
    a.retain(|x| !matches!(x, Attr::Flag(AttrKind::OptimizeForSize | AttrKind::MinSize)));
}

/// The local class definitions ([class.local]) of this unit's purview
/// (not a closure type, not an imported unit's, not in a templated
/// context), by the top-level declaration that encloses them: the walk
/// follows lexical contexts, so an out-of-line member function definition
/// is its own top-level declaration. A member class of a local class is
/// not listed (its class's [`Cg::emit_module_class_defs`] reaches it).
fn local_classes_by_owner(ast: &Ast) -> FxHashMap<DeclId, Vec<DeclId>> {
    use kiln_ast::decl::PayloadClass;
    let mut out: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
    // Only a named module unit has a purview of its own.
    if !ast.modules.units.first().is_some_and(|u| u.kind.is_named()) {
        return out;
    }
    for x in ast.decls.ids() {
        let n = ast.decls.get(x);
        if n.kind() != DeclKind::CXXRecord
            || n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || !n.ctx().is_some_and(|c| ast.decls.get(c).kind().payload() == PayloadClass::Function)
            || ast.definition(x) != Some(x)
            || ast.closure_lambda(x).is_some()
            || ast.modules.is_imported_named_unit_decl(x)
            || ast.module_attachment(x).is_none()
        {
            continue;
        }
        let mut owner = x;
        let mut c = ast.decls.lexical_ctx(x);
        let mut ok = false;
        for _ in 0..256 {
            let Some(y) = c else { break };
            if matches!(
                ast.decls.get(y).kind(),
                DeclKind::TranslationUnit
                    | DeclKind::Namespace
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            ) {
                ok = true;
                break;
            }
            owner = y;
            c = ast.decls.lexical_ctx(y);
        }
        if ok {
            out.entry(owner).or_default().push(x);
        }
    }
    out
}

/// Whether a record has no identifier or typedef name for linkage.
fn anonymous_class(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).name().is_empty()
        && ast.decls.typedef_for_anon(d).is_none()
        && ast.closure_lambda(d).is_none()
}

/// Whether `d` or any enclosing semantic context is a template pattern or
/// partial specialization (same rule as [`Cg::is_templated`]).
fn is_templated_ast(ast: &Ast, d: DeclId) -> bool {
    let mut c = Some(d);
    for _ in 0..256 {
        let Some(x) = c else { break };
        let n = ast.decls.get(x);
        if n.has(DeclFlags::DEPENDENT_CTX) || kiln_ast::templates::is_template_kind(n.kind()) {
            return true;
        }
        if matches!(
            ast.templ_link(x).get(),
            Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
        ) {
            return true;
        }
        if n.kind() == DeclKind::TranslationUnit {
            return false;
        }
        c = n.ctx();
    }
    false
}

/// Whether declaration `d` (or any of its redeclarations) carries a
/// forced-emission attribute: GNU `used`, or (when `ctor_dtor`) a
/// non-dependent GNU `constructor` / `destructor`.
fn has_decl_forced_attr(ast: &Ast, d: DeclId, ctor_dtor: bool) -> bool {
    use kiln_ast::attr::{AttrKind, AttrNode};
    ast.redecls_of(d).any(|r| {
        ast.lists.iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r)).any(|id| {
            let a = ast.attrs.get(id);
            a.kind == AttrKind::USED
                || (ctor_dtor
                    && matches!(a.kind, AttrKind::CONSTRUCTOR | AttrKind::DESTRUCTOR)
                    && a.flags & AttrNode::PRIORITY_DEPENDENT == 0)
        })
    })
}

/// Whether local class `d` or a nested class has an inline definition
/// that codegen must emit or name before its first reference.
fn local_class_has_early_inline_member(ast: &Ast, d: DeclId, depth: usize) -> bool {
    let n = ast.decls.get(d);
    if depth > 256
        || n.has(DeclFlags::INVALID)
        || n.has(DeclFlags::DEPENDENT_CTX)
        || ast.definition(d) != Some(d)
    {
        return false;
    }
    for m in ast.decls.members(d) {
        let mn = ast.decls.get(m);
        if mn.has(DeclFlags::INVALID) || mn.has(DeclFlags::DEPENDENT_CTX) {
            continue;
        }
        match mn.kind() {
            DeclKind::CXXMethod | DeclKind::CXXConversion => {
                let has_body = ast.decls.function(m).is_some_and(|f| {
                    f.body.is_some() && !matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _)))
                });
                if has_body && (anonymous_class(ast, d) || has_decl_forced_attr(ast, m, true)) {
                    return true;
                }
            }
            DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                let has_body = ast.decls.function(m).is_some_and(|f| {
                    f.body.is_some() && !matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _)))
                });
                if has_body && has_decl_forced_attr(ast, m, false) {
                    return true;
                }
            }
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                if local_class_has_early_inline_member(ast, m, depth + 1) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// The non-dependent, non-templated local class definitions ([class.local],
/// excluding closure types and imported named-module declarations) in this
/// TU that need early emission or mangling, grouped by the
/// enclosing top-level declaration along their lexical-context chain.
/// Nested member classes of a local class are reached recursively by
/// [`Cg::emit_local_inline_defs`].
fn local_inline_classes_by_owner(ast: &Ast) -> FxHashMap<DeclId, Vec<DeclId>> {
    use kiln_ast::decl::PayloadClass;
    let mut out: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
    for x in ast.decls.ids() {
        let n = ast.decls.get(x);
        if n.kind() != DeclKind::CXXRecord
            || n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || !n.ctx().is_some_and(|c| ast.decls.get(c).kind().payload() == PayloadClass::Function)
            || ast.definition(x) != Some(x)
            || ast.closure_lambda(x).is_some()
            // An imported named-module unit's own object already emits its
            // local classes' forced definitions and `global_ctors` entries;
            // emitting them again in an importer would duplicate them. A
            // template instantiated in the importer creates a local class
            // owned by this unit (`!is_imported_named_unit_decl`), so it
            // stays eligible.
            || ast.modules.is_imported_named_unit_decl(x)
            || is_templated_ast(ast, x)
            || !local_class_has_early_inline_member(ast, x, 0)
        {
            continue;
        }
        if ast.instantiated_from(x).is_some() {
            // An instantiated local class is created at its enclosing
            // template's point of instantiation, not where an outer
            // non-template declaration (such as a generic lambda's variable)
            // was parsed; drain it at end-of-TU in `DeclId` (instantiation)
            // order.
            out.entry(x).or_default().push(x);
            continue;
        }
        let mut owner = x;
        let mut c = ast.decls.lexical_ctx(x);
        let mut ok = false;
        for _ in 0..256 {
            let Some(y) = c else { break };
            let yn = ast.decls.get(y);
            if yn.has(DeclFlags::INVALID)
                || yn.has(DeclFlags::DEPENDENT_CTX)
                || kiln_ast::templates::is_template_kind(yn.kind())
                || matches!(
                    ast.templ_link(y).get(),
                    Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
                )
            {
                ok = false;
                break;
            }
            if matches!(
                yn.kind(),
                DeclKind::TranslationUnit
                    | DeclKind::Namespace
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            ) {
                ok = true;
                break;
            }
            owner = y;
            c = ast.decls.lexical_ctx(y);
        }
        if ok {
            out.entry(owner).or_default().push(x);
        }
    }
    out
}
