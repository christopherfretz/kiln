//! The typed AST: types, declarations, expressions, statements, templates; stable dump format.
//!
//! See `docs/ARCHITECTURE.md` for the crate's place in the pipeline. The
//! contract this crate implements is specified in:
//!
//! - `spec/ast.md`: arenas and ids, declarations, expressions, statements,
//!   templates, constant values (`ConstStore`), reflection hooks;
//! - `spec/types.md`: `QualType`, `TypeContext` interning, canonical types,
//!   type kinds, layout cache hooks, type printing;
//! - `spec/ast-dump.md`: the `-fdump-ast` text format (the parser+sema
//!   test contract).
#![forbid(unsafe_code)]

pub mod alloc_fn;
pub mod annot;
pub mod assoc;
pub mod ast;
pub mod attr;
pub mod availability;
pub mod builder;
pub mod builtin_literals;
pub mod class;
pub mod clause_extents;
pub mod consteval_only;
pub mod consts;
pub mod decl;
pub mod decl_extents;
pub mod decl_order;
pub mod diag_names;
pub mod dump;
pub mod exact_map;
mod exact_map_equiv;
pub mod expr;
pub mod expr_extent;
pub mod fn_names;
pub mod fp;
pub mod friend_form;
pub mod friend_view;
pub mod ids;
pub mod journal;
pub mod lambda;
mod layout_sugar;
pub mod linkage;
pub mod lists;
pub mod lookup;
pub mod mem;
pub mod modules;
pub mod multiversion;
pub mod names;
mod neon_builtins;
pub mod ns_lookup;
#[doc(hidden)]
pub mod ns_placement;
pub mod odr_uses;
pub mod oper_lookup;
pub mod reach;
pub mod redecl;
pub mod reflect;
pub mod roles;
pub mod sanitize;
pub mod side_effects;
pub mod slot;
pub mod static_init;
pub mod stmt;
pub mod stmt_extent;
pub mod strings;
pub mod sve;
mod sve_builtins;
mod sve_checks;
pub mod templates;
#[cfg(debug_assertions)]
pub mod trait_read_audit;
pub mod types;
mod var_def;
pub mod visibility;
pub mod written_ref_coverage;
pub mod written_refs;
mod x86_builtins;

pub use ast::{Ast, UsingNamed};
pub use builder::{AstBuilder, DeclHead};
pub use friend_form::{FriendBinding, FriendBindingRule, FriendBindingStatus};
pub use friend_view::{AsIf, BeforeFriend, FriendAnswer, FriendRefusal, FriendView};
pub use ids::{
    AnnId, ArgListId, AttrId, BlobId, ConstValueId, DeclId, DmsId, ExprId, LambdaId, ListId, NnsId,
    ProfileId, QualType, RawId, RedeclGroupId, ReflectionId, StmtId, StringLitId, TemplateNameId,
    TemplateParamListId, TypeId,
};
pub use lists::IdLists;
pub use mem::{HeapSize, MemReport, MemRow, VecDims};
pub use ns_lookup::{
    NewNs, NsCounterfactual, NsFound, NsHeld, NsHow, NsLookup, NsMerge, NsPath, NsRef,
    NsTokenAction, NsTokenRewrites, NsUsing, NsUsingSet, NsViewError, lookup_in_namespace,
    ns_closure, ns_rename_merges, rename_rewrites, resolve_ns_path,
};
pub use templates::SpecWrittenArgs;

/// Throwaway mutants.
pub mod mutant {
    pub fn kiln_mut(m: &str) -> bool {
        static M: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        M.get_or_init(|| std::env::var("KILN_MUT").unwrap_or_default()) == m
    }
}
