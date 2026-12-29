//! What the outcome digest does with every side table of the `Ast`: one
//! policy per cold map and per field, so that a new one has to be given
//! one.

/// How the walker treats a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Policy {
    /// The named function writes it.
    Hashed(&'static str),
    /// The named function makes the row, or the unit, unknown where it
    /// meets an entry.
    Unknown(&'static str),
    /// Nodes lead to its entries, and those are written there.
    ReadAtUse,
    /// Computed from what the rows hold.
    Derived,
    /// Only a pattern or a dependent node has an entry, and no row holds
    /// one.
    Pattern,
    /// Read for symbol names alone, which no row claims.
    SymbolName,
    /// A place in the source.
    Location,
    /// How something was written.
    Spelling,
    /// How a lookup found what the tree names.
    LookupProvenance,
    /// Read by the front end alone: diagnostics and queries.
    FrontEnd,
    /// A setting that the caller answers for.
    Setting,
}

use Policy as P;

/// The policy of every map of `kiln_ast::roles::COLD_MAPS`: its owner and
/// its name.
pub(super) static OUTCOME_COLD: &[(&str, &str, Policy)] = &[
    ("OperLookups", "by_expr", P::LookupProvenance),
    ("OperLookups", "by_stmt", P::LookupProvenance),
    ("AnnotArena", "of_decl", P::Unknown("attrs_of")),
    ("AnnotArena", "of_base", P::Unknown("record")),
    ("AttrArena", "decl_attrs", P::Hashed("attrs_of")),
    ("TemplateTables", "defaults", P::Pattern),
    ("TemplateTables", "inherited_defaults", P::LookupProvenance),
    ("TemplateTables", "trailing_requires", P::SymbolName),
    ("TemplateTables", "pattern_mem_inits", P::Pattern),
    ("TemplateTables", "expr_targs", P::SymbolName),
    ("TemplateTables", "expr_nns", P::SymbolName),
    ("TemplateTables", "expr_begin", P::Location),
    ("TemplateTables", "size_of_pack_origin", P::SymbolName),
    ("TemplateTables", "size_of_pack_partial", P::SymbolName),
    ("TemplateTables", "pack_index_origin", P::SymbolName),
    ("TemplateTables", "pack_index_written", P::Spelling),
    ("TemplateTables", "member_op_loc", P::Location),
    ("TemplateTables", "pseudo_dtor_name", P::Spelling),
    ("TemplateTables", "pseudo_dtor_first", P::Spelling),
    ("TemplateTables", "template_kw", P::Location),
    ("TemplateTables", "unresolved_found", P::LookupProvenance),
    ("TemplateTables", "dependent_using_owner", P::Pattern),
    ("TemplateTables", "dependent_member_found", P::Pattern),
    ("TemplateTables", "ttp_owner", P::SymbolName),
    ("TemplateTables", "member_like_friend", P::SymbolName),
    ("TemplateTables", "anon_window_tags", P::SymbolName),
    ("ColdExprData", "end_loc", P::Location),
    ("ColdExprData", "member_extra", P::Hashed("member_expr")),
    ("ColdExprData", "member_overload", P::LookupProvenance),
    ("ColdExprData", "designators", P::Spelling),
    ("ColdExprData", "syntactic_list", P::Spelling),
    ("ColdExprData", "array_trait", P::Hashed("expr")),
    ("ColdExprData", "trait_rhs_loc", P::Location),
    ("ColdExprData", "source_loc", P::Hashed("source_loc")),
    ("ColdExprData", "string_maker", P::Unknown("string")),
    ("ColdExprData", "default_imm", P::Hashed("constant_expr")),
    ("ColdExprData", "use_imm", P::Hashed("constant_expr")),
    ("ColdExprData", "union_field", P::Hashed("init_list")),
    ("ColdExprData", "cast_written", P::Spelling),
    ("ColdExprData", "compound_literal_written", P::Spelling),
    ("ColdExprData", "dtor_written_type", P::Spelling),
    ("ColdExprData", "conv_written_type", P::Spelling),
    ("ColdExprData", "offsetof_pattern", P::Pattern),
    ("ColdExprData", "offsetof_layout", P::Hashed("offsetof")),
    ("ColdExprData", "offsetof_designator", P::Spelling),
    ("ColdExprData", "splice_args", P::Unknown("expr")),
    ("ColdExprData", "default_arg_rewritten", P::Hashed("default_use")),
    ("ColdExprData", "fp_round", P::Unknown("expr")),
    ("ColdExprData", "fp_env", P::Unknown("expr")),
    ("ColdExprData", "string_token_locs", P::Location),
    ("Ast", "contract_sites", P::Unknown("stmt")),
    ("ColdDeclData", "lexical_ctx", P::Location),
    ("ColdDeclData", "begin_loc", P::Location),
    ("ColdDeclData", "delete_message", P::FrontEnd),
    ("ColdDeclData", "explicit_expr", P::Pattern),
    ("ColdDeclData", "ctor_inits", P::Hashed("special_member")),
    ("ColdDeclData", "overrides", P::Hashed("member_function")),
    ("ColdDeclData", "friends", P::FrontEnd),
    ("ColdDeclData", "key_function", P::Hashed("class_row")),
    ("ColdDeclData", "dtor_delete", P::Hashed("special_member")),
    ("ColdDeclData", "dtor_delete_this", P::Hashed("special_member")),
    ("ColdDeclData", "record_pack", P::Hashed("record")),
    ("ColdDeclData", "contracts", P::Unknown("declared_function")),
    ("ColdDeclData", "eval_loops", P::Unknown("library_identity")),
    ("ColdDeclData", "asm_label", P::Hashed("labels_and_attributes")),
    ("ColdDeclData", "alignment", P::Hashed("attrs_of")),
    ("ColdDeclData", "deprecation", P::FrontEnd),
    ("ColdDeclData", "injection_point", P::Location),
    ("ColdDeclData", "declarator_end", P::Location),
    ("ColdDeclData", "builtin_id", P::Hashed("library_identity")),
    ("ColdDeclData", "gnu_lib_twin", P::Hashed("library_identity")),
    ("ColdDeclData", "lib_builtin", P::Hashed("library_identity")),
    ("ColdDeclData", "typedef_for_anon", P::Hashed("decl_key")),
    ("ColdDeclData", "decomp_bindings", P::Hashed("variable")),
    ("ColdDeclData", "binding_decomp", P::Derived),
    ("ColdDeclData", "binding_expr", P::Hashed("variable")),
    ("ColdDeclData", "binding_var", P::Hashed("variable")),
    ("ColdDeclData", "ctor_shadow_nominated", P::LookupProvenance),
    ("ColdDeclData", "inheriting_ctor", P::LookupProvenance),
    ("ColdDeclData", "inherited_ctor", P::Hashed("special_member")),
    ("ColdDeclData", "hidden_shadow", P::LookupProvenance),
    ("ColdDeclData", "using_shadows", P::LookupProvenance),
    ("ColdDeclData", "shadow_using", P::LookupProvenance),
    ("ColdDeclData", "shadow_named", P::LookupProvenance),
    ("ColdDeclData", "conversion_spec_target", P::Spelling),
    ("ColdDeclData", "compound_literal", P::Hashed("compound_literal")),
    ("ColdDeclData", "init_fp", P::Unknown("variable_row")),
    ("ColdDeclData", "closure_owner", P::Hashed("key")),
    ("ColdDeclData", "pattern_friend_key", P::Pattern),
    ("ColdDeclData", "pattern_friend_keyed", P::Pattern),
    ("ColdDeclData", "written_ns", P::FrontEnd),
    ("ColdDeclData", "friend_form", P::FrontEnd),
    ("ColdDeclData", "friend_spec_locs", P::FrontEnd),
    ("ColdDeclData", "friend_bindings", P::FrontEnd),
    ("ColdDeclData", "friend_spec_using_candidates", P::FrontEnd),
    ("ColdDeclData", "subst_failed", P::FrontEnd),
    ("ColdDeclData", "written_decl_type", P::Spelling),
    ("ColdDeclData", "decl_qualifier", P::SymbolName),
];

/// The policy of every field of the `Ast`.
pub(super) static OUTCOME_TABLES: &[(&str, Policy)] = &[
    ("types", P::Hashed("name_type")),
    ("decls", P::ReadAtUse),
    ("exprs", P::ReadAtUse),
    ("stmts", P::ReadAtUse),
    ("attrs", P::ReadAtUse),
    ("annots", P::Unknown("attrs_of")),
    ("lists", P::ReadAtUse),
    ("strings", P::Hashed("string")),
    ("names", P::ReadAtUse),
    ("lookup", P::LookupProvenance),
    ("redecls", P::ReadAtUse),
    ("templates", P::ReadAtUse),
    ("consts", P::Hashed("value")),
    ("lexical_lists", P::Location),
    ("reflections", P::Unknown("expr")),
    ("layouts", P::Derived),
    ("virtuals", P::Derived),
    ("vtables", P::Derived),
    ("cmp_categories", P::Derived),
    ("tu", P::ReadAtUse),
    ("modules", P::Unknown("unit_unknown")),
    ("contract_semantic", P::Hashed("config")),
    ("lang_c", P::Unknown("unit_unknown")),
    ("availability_target", P::Setting),
    ("freestanding", P::Hashed("config")),
    ("contract_sites", P::Unknown("stmt")),
    ("written_refs", P::FrontEnd),
    ("decl_extents", P::Location),
    ("placement_lex_options", P::FrontEnd),
    ("non_gluing_rparens", P::Location),
    ("placement_index", P::FrontEnd),
    ("textual_observer", P::FrontEnd),
    ("clause_extents", P::Location),
    ("fn_names", P::Location),
    ("split_greaters", P::Location),
    ("builtin_literals", P::Hashed("literal")),
    ("static_init_facts", P::Setting),
    ("static_init_records", P::Derived),
    ("odr_uses", P::FrontEnd),
    ("eval_rejected", P::Derived),
    ("dependent_libraries", P::Hashed("unit_items")),
    ("instance_id", P::FrontEnd),
    ("eval_rejected_gen", P::FrontEnd),
    ("restored_decls", P::FrontEnd),
    ("definitions", P::FrontEnd),
    ("symbols", P::Hashed("symbol")),
    ("inst", P::FrontEnd),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The walker's sources.
    const SOURCES: &[&str] = &[
        include_str!("class.rs"),
        include_str!("decl.rs"),
        include_str!("expr.rs"),
        include_str!("local.rs"),
        include_str!("masks.rs"),
        include_str!("names.rs"),
        include_str!("rows.rs"),
        include_str!("stmt.rs"),
        include_str!("stream.rs"),
        include_str!("value.rs"),
    ];

    #[test]
    fn every_cold_map_has_one_policy() {
        let maps: BTreeSet<_> =
            kiln_ast::roles::COLD_MAPS.iter().map(|m| (m.owner, m.map)).collect();
        let ours: BTreeSet<_> = OUTCOME_COLD.iter().map(|&(owner, map, _)| (owner, map)).collect();
        assert_eq!(ours, maps);
        assert_eq!(ours.len(), OUTCOME_COLD.len(), "a map is there twice");
    }

    #[test]
    fn every_field_of_the_ast_has_one_policy() {
        let fields: BTreeSet<_> = kiln_ast::AST_FIELDS.iter().copied().collect();
        let ours: BTreeSet<_> = OUTCOME_TABLES.iter().map(|&(field, _)| field).collect();
        assert_eq!(ours, fields);
        assert_eq!(ours.len(), OUTCOME_TABLES.len(), "a field is there twice");
    }

    #[test]
    fn a_policy_names_a_function_of_the_walker() {
        let policies =
            OUTCOME_COLD.iter().map(|&(_, map, p)| (map, p)).chain(OUTCOME_TABLES.iter().copied());
        for (table, p) in policies {
            if let Policy::Hashed(f) | Policy::Unknown(f) = p {
                let head = format!("fn {f}(");
                assert!(SOURCES.iter().any(|s| s.contains(&head)), "{table}: no function {f}");
            }
        }
    }
}
