//! The type system (spec/types.md): hash-consed 8-byte type nodes with a
//! canonical link, template names, nested-name-specifiers, template
//! argument lists, expression profiles, layout hooks and the printer.
//!
//! Module map:
//! - `kinds`: qualifiers, flags, kinds, builtins and small enums;
//! - `func`: function prototypes and exception specifications;
//! - `node`, `intern`: storage and hash-consing;
//! - `context`: [`TypeContext`] storage and queries; `canon`: the
//!   constructors and canonical-type rules;
//! - `names`, `nns`, `args`, `profile`: the side tables of §7.2 and §8;
//! - `layout`: [`TargetTypes`], [`RecordLayout`], [`LayoutCache`];
//! - `print`: the clang-compatible [`TypePrinter`](print_type).

#![allow(clippy::many_single_char_names, reason = "payload slots a/b/c, ids t/q/d/n")]

// `args`, `intern`, `node` and `profile` are public, hidden, for the
// paths of the tables an AST holds (tooling clients, WP-2120).
#[doc(hidden)]
pub mod args;
mod canon;
mod context;
mod func;
#[doc(hidden)]
pub mod intern;
mod kinds;
mod layout;
mod layout_reads;
mod names;
mod nns;
#[doc(hidden)]
pub mod node;
mod print;
#[doc(hidden)]
pub mod profile;
mod profile_expr;
#[cfg(test)]
mod query_tests;
mod snap;
mod written_exprs;
pub use intern::take_rebuild_time;
pub use profile_expr::{DepthShift, EquivScratch, ProfileRemap};

pub use args::{ArgKind, ArgView, TemplateArg};
pub use context::{
    AliasConvertedArgs, ExprOperand, FIRST_USER_TYPE, TypeContext, TypeOfOperand, TypeOptions,
    TypeView,
};
pub use func::{ExcSpec, FuncInfo, FuncProto, NoexceptValue, ParamAbi, TypeList, sme};
pub use kinds::{
    AddrSpace, AutoKeyword, BuiltinType, CallConv, Quals, RefQual, TagKeyword, TypeAttrKind,
    TypeFlags, TypeKind, UnaryTransformKind, VectorKind,
};
pub use layout::{FloatFormat, LayoutCache, RecordLayout, TargetTypes};
pub use layout_reads::LayoutReads;
pub use names::{DeclSet, TemplateName};
pub use nns::{Nns, NnsKind};
pub use node::{ConstArray, TypeNode};
pub use print::{
    PrintOptions, RawNames, TypeNames, aka, dump_strings, print_type, vector_diag_arg,
    write_arg_list, write_arg_list_c, write_arg_list_canonical, write_arg_list_debug,
    write_arg_list_debug_written, write_arg_list_of, write_arg_list_prefix,
    write_arg_list_prefix_scoped, write_arg_list_scoped, write_arg_list_scoped_of,
    write_declarator, write_nns, write_nns_resolved, write_template_arg, write_template_name,
    write_type,
};
pub(crate) use print::{same_but_parm_names, write_parm_position};
pub use profile_expr::deps_type_flags;
