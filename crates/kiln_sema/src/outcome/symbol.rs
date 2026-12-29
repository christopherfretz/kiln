//! Strings that name a symbol: the entity of the unit that has it.

use kiln_abi::mangle::Structor;
use kiln_abi::unit_symbols::{Compiler, Role, Subject, unit_symbols};
use kiln_ast::ids::StringLitId;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::FxHashMap;

use super::UnknownReason;
use super::stream::{Walker, Written};

/// The entities by symbol; `None` for a symbol of more than one.
pub(super) type Symbols = FxHashMap<Box<[u8]>, Option<Symbol>>;

/// The entity a symbol names, and which of its symbols it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Symbol {
    decl: DeclId,
    variant: Option<Structor>,
}

/// The functions and variables of the unit by symbol.
fn symbols(ast: &Ast) -> Symbols {
    let mut out = Symbols::default();
    for (subject, role, name) in unit_symbols(ast, Compiler::clang(22)) {
        let (Subject::Decl(decl), Ok(name)) = (subject, name) else { continue };
        let variant = match role {
            Role::Declaration => None,
            Role::StructorVariant(v) => Some(v),
            // Symbols that are not the function or variable itself.
            Role::StructorComdat
            | Role::StaticLocal
            | Role::Guard
            | Role::TlsWrapper
            | Role::TlsInit
            | Role::Vtable
            | Role::Vtt
            | Role::ConstructionVtable { base_path: _ }
            | Role::Typeinfo
            | Role::TypeinfoName
            | Role::Thunk { slot: _ }
            | Role::ReferenceTemporary { index: _ }
            | Role::TemplateParameterObject => continue,
        };
        let s = Symbol { decl, variant };
        out.entry(name.as_bytes().into())
            .and_modify(|old| *old = old.filter(|&o| o == s))
            .or_insert(Some(s));
    }
    out
}

impl Walker<'_, '_> {
    /// The entity whose symbol an attribute names. The string is not
    /// written: under the edit's map the same entity has another symbol.
    pub(super) fn symbol_name(&mut self, name: StringLitId) -> Written {
        let ast = self.ast;
        let (_, bytes) = ast.strings.get(name);
        let table = self.names.symbols.get_or_insert_with(|| symbols(ast));
        let Some(&Some(Symbol { decl, variant })) = table.get(bytes) else {
            return Err(UnknownReason::SymbolNameString);
        };
        self.out.byte(match variant {
            None => 0,
            Some(Structor::Complete) => 1,
            Some(Structor::Base) => 2,
            Some(Structor::Deleting) => 3,
        });
        self.decl_ref(decl)
    }
}
