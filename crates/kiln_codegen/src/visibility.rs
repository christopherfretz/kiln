//! Symbol visibility and `dso_local` (spec/codegen.md "Symbol
//! visibility"): clang's `CodeGenModule::setGlobalVisibility` and
//! `shouldAssumeDSOLocal`. `getLVForDecl` is the finished-unit query
//! `kiln_ast::visibility` (spec/ast.md §29.3), shared with tooling clients.

use kiln_abi::emission::EmissionOpts;
use kiln_ast::visibility::{VisibilityOptions, VisibilityQuery};
use kiln_ast::{Ast, DeclId, QualType};
use kiln_llvm::{Linkage, Module, Visibility};

use crate::module::Cg;
use crate::{CodegenOptions, RelocModel};

/// The LLVM visibility of a `kiln_ast` one.
const fn llvm_vis(v: kiln_ast::visibility::Visibility) -> Visibility {
    match v {
        kiln_ast::visibility::Visibility::Default => Visibility::Default,
        kiln_ast::visibility::Visibility::Hidden => Visibility::Hidden,
        kiln_ast::visibility::Visibility::Protected => Visibility::Protected,
    }
}

/// The `kiln_ast` visibility of an LLVM one.
const fn ast_vis(v: Visibility) -> kiln_ast::visibility::Visibility {
    match v {
        Visibility::Default => kiln_ast::visibility::Visibility::Default,
        Visibility::Hidden => kiln_ast::visibility::Visibility::Hidden,
        Visibility::Protected => kiln_ast::visibility::Visibility::Protected,
    }
}

/// The AST visibility query's inputs from the code generation options.
///
/// Use this with `kiln_ast::visibility::VisibilityQuery` to query the
/// same value and type visibility policy as codegen. The query describes
/// definition visibility. LLVM linkage and declaration visibility rules
/// still apply when emitting a symbol.
pub fn visibility_options(opts: &CodegenOptions) -> VisibilityOptions {
    VisibilityOptions {
        value: ast_vis(opts.visibility),
        ty: ast_vis(opts.type_visibility),
        inlines_hidden: opts.inlines_hidden,
        clang_compat: opts.clang_compat,
    }
}

/// The emission rules' inputs from the code generation options: under
/// them [`kiln_abi::emission::Emit`] answers as this crate's own query
/// does.
pub const fn emission_opts(opts: &CodegenOptions) -> EmissionOpts {
    EmissionOpts {
        c: opts.c.is_some(),
        gnu89_inline: opts.gnu89_inline,
        clang_compat: opts.clang_compat,
    }
}

impl CodegenOptions {
    /// Uses the same visibility policy as an AST visibility query.
    pub fn set_visibility_options(&mut self, opts: VisibilityOptions) {
        self.visibility = llvm_vis(opts.value);
        self.type_visibility = llvm_vis(opts.ty);
        self.inlines_hidden = opts.inlines_hidden;
        self.clang_compat = opts.clang_compat;
    }
}

/// The visibility query of a module over `ast` under `opts`.
pub(crate) fn query<'a>(ast: &'a Ast, opts: &CodegenOptions) -> VisibilityQuery<'a> {
    VisibilityQuery::new(ast, visibility_options(opts))
}

/// The inputs of clang's `shouldAssumeDSOLocal` for one global value.
#[allow(clippy::struct_excessive_bools)]
struct GvFacts<'n> {
    name: &'n str,
    linkage: Linkage,
    visibility: Visibility,
    /// A declaration for the linker (`available_externally` counts).
    decl: bool,
    function: bool,
    tls: bool,
    comdat: bool,
}

/// The `dso_local` decision of clang 19's `shouldAssumeDSOLocal` (ELF):
/// `None` keeps what emission chose (a definition under `-fpie`).
fn assume_dso_local(
    g: &GvFacts<'_>,
    reloc: RelocModel,
    semantic_interposition: Option<bool>,
    direct_access: bool,
    no_plt: bool,
) -> Option<bool> {
    if g.linkage.is_local()
        || (g.visibility != Visibility::Default && g.linkage != Linkage::ExternWeak)
    {
        // Implied by the linkage or visibility; the printer omits it.
        return None;
    }
    // An intrinsic, or the `extern_weak` `_ZTH` declaration (clang
    // creates it without `setGVProperties`; kiln has no other
    // `extern_weak` symbol).
    if g.name.starts_with("llvm.") || g.linkage == Linkage::ExternWeak {
        return Some(false);
    }
    // WP-1745: the x86 CPU model runtime (clang `EmitX86CpuInit`,
    // `EmitX86CpuIs`, `EmitX86CpuSupports` call `setDSOLocal(true)`).
    if matches!(g.name, "__cpu_indicator_init" | "__cpu_model" | "__cpu_features2") {
        return Some(true);
    }
    match reloc {
        // Not an executable: only a function definition that can use a
        // local alias, under `-fno-semantic-interposition`
        // (`GlobalValue::canBenefitFromLocalAlias`).
        RelocModel::Pic(_) => Some(
            semantic_interposition == Some(false)
                && g.function
                && !g.decl
                && g.linkage == Linkage::External
                && !g.comdat,
        ),
        // A definition cannot be preempted from an executable. Under
        // `-fpie` clang decides when it creates the global, which may be
        // before it has an initializer (`_ZGR` of a dynamically
        // initialized temporary): emission made that choice already.
        RelocModel::Static if !g.decl => Some(true),
        RelocModel::Pie(_) if !g.decl => None,
        // A function's PLT entry can be its address, unless `-fno-plt`.
        _ => Some(
            direct_access
                && ((!g.function && !g.tls)
                    || (g.function && reloc == RelocModel::Static && !no_plt)),
        ),
    }
}

impl Cg<'_> {
    /// The visibility of the global value of function or variable `d`
    /// (clang `setGlobalVisibility`): a definition takes `d`'s computed
    /// visibility, a declaration (`available_externally` included) only an
    /// explicit one.
    pub(crate) fn decl_visibility(&self, d: DeclId, definition: bool) -> Visibility {
        let lv = self.vis.value_lv(d);
        if definition || lv.explicit { llvm_vis(lv.vis) } else { Visibility::Default }
    }

    /// The visibility of class `rd`'s vtable, VTT and `type_info` symbols
    /// (clang `setGVProperties(GV, RD)`: the class's type visibility).
    pub(crate) fn class_visibility(&self, rd: DeclId, definition: bool) -> Visibility {
        let lv = self.vis.class_lv(rd);
        if definition || lv.explicit { llvm_vis(lv.vis) } else { Visibility::Default }
    }

    /// clang `Type::getVisibility`: the visibility of the `type_info`
    /// object and name of type `q` (`BuildTypeInfo`).
    pub(crate) fn type_visibility(&self, q: QualType) -> Visibility {
        llvm_vis(self.vis.type_lv(q).vis)
    }

    /// Whether non-TLS variable declarations are directly accessed
    /// (`-f[no-]direct-access-external-data`; on by default only for
    /// `-fno-pic`).
    pub(crate) fn direct_access_external_data(&self) -> bool {
        self.opts.direct_access_external_data.unwrap_or(self.opts.reloc == RelocModel::Static)
    }

    /// The last emission step: every global value of local linkage has
    /// default visibility (LLVM's verifier rule, clang
    /// `setGlobalVisibility`), and its `dso_local` follows the relocation
    /// model ([`assume_dso_local`]).
    pub(crate) fn finish_dso_local(&mut self) {
        let (reloc, si) = (self.opts.reloc, self.opts.semantic_interposition);
        let da = self.direct_access_external_data();
        finish_module(&mut self.m, reloc, si, da, self.opts.no_plt);
    }
}

fn finish_module(m: &mut Module, reloc: RelocModel, si: Option<bool>, da: bool, no_plt: bool) {
    let avail = |l: Linkage| l == Linkage::AvailableExternally;
    let fids: Vec<_> = m.functions().map(|(id, _)| id).collect();
    for id in fids {
        let f = m.func(id);
        let facts = GvFacts {
            name: f.name(),
            linkage: f.linkage,
            visibility: f.visibility,
            decl: f.is_declaration() || avail(f.linkage),
            function: true,
            tls: false,
            comdat: f.comdat.is_some(),
        };
        let d = assume_dso_local(&facts, reloc, si, da, no_plt);
        let f = m.func_mut(id);
        if f.linkage.is_local() {
            f.visibility = Visibility::Default;
        }
        if let Some(d) = d {
            f.dso_local = d;
        }
    }
    let gids: Vec<_> = m.global_ids().collect();
    for id in gids {
        let g = m.global(id);
        let facts = GvFacts {
            name: g.name(),
            linkage: g.linkage,
            visibility: g.visibility,
            decl: g.initializer().is_none() || avail(g.linkage),
            function: false,
            tls: g.thread_local.is_some(),
            comdat: g.comdat.is_some(),
        };
        let d = assume_dso_local(&facts, reloc, si, da, no_plt);
        let g = m.global_mut(id);
        if g.linkage.is_local() {
            g.visibility = Visibility::Default;
        }
        if let Some(d) = d {
            g.dso_local = d;
        }
    }
    let aids: Vec<_> = m.alias_ids().collect();
    for id in aids {
        let a = m.alias(id);
        let facts = GvFacts {
            name: a.name(),
            linkage: a.linkage,
            visibility: a.visibility,
            decl: false,
            function: false,
            tls: a.thread_local.is_some(),
            comdat: false,
        };
        let d = assume_dso_local(&facts, reloc, si, da, no_plt);
        let a = m.alias_mut(id);
        if a.linkage.is_local() {
            a.visibility = Visibility::Default;
        }
        if let Some(d) = d {
            a.dso_local = d;
        }
    }
}
