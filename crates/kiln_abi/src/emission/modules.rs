//! Module initializer definitions and declarations shared with codegen.
use kiln_ast::modules::UnitKind;

use super::Emit;

impl Emit<'_> {
    /// The named-module units the main unit imports, in clang's order:
    /// an interface or partition unit lists its `export import`s first
    /// (clang `Primary->Exports`, then `Imports`); any other unit its
    /// imports in source order (`ImportedModules`).
    pub fn module_import_units(&self) -> Vec<u16> {
        let mt = &self.ast.modules;
        let Some(main) = mt.units.first() else { return Vec::new() };
        let mut keys: Vec<&str> = Vec::new();
        if main.kind.is_interface() || main.kind == UnitKind::PartitionImplementation {
            keys.extend(main.imports.iter().filter(|i| i.1).map(|i| i.0.as_str()));
        }
        keys.extend(main.imports.iter().map(|i| i.0.as_str()));
        let mut out: Vec<u16> = Vec::new();
        for k in keys {
            let Some(u) = mt.unit_by_key(k) else { continue };
            if u != 0
                && mt.units.get(usize::from(u)).is_some_and(|x| x.kind.is_named())
                && !out.contains(&u)
            {
                out.push(u);
            }
        }
        out
    }

    /// The name of the main unit's own `_ZGIW` initializer, when it is a
    /// module interface or partition unit (clang `isInterfaceOrPartition`).
    pub fn own_module_init_name(&self) -> Option<String> {
        let mt = &self.ast.modules;
        if !mt.active {
            return None;
        }
        let main = mt.units.first()?;
        if !(main.kind.is_interface() || main.kind == UnitKind::PartitionImplementation) {
            return None;
        }
        let m = main.module.as_deref()?;
        Some(crate::mangle::mangle_module_initializer(self.ast, m, main.partition.as_deref()))
    }
}
