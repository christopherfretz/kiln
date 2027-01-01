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

/// The places that write the key of an entity or a type without making it
/// live there: file, function, the function that writes the key, how often,
/// and who makes the entity live instead. Everywhere else what a row writes
/// it also reaches.
#[cfg(test)]
static KEY_ONLY: &[(&str, &str, &str, usize, &str)] = &[
    (
        "class.rs",
        "class_row",
        "name_entity",
        2,
        "the key function is a virtual member of the class, which `member_function` reaches; the selected destructor is reached on the next line",
    ),
    ("class.rs", "record", "name_type", 1, "a base, reached on the next line"),
    (
        "class.rs",
        "member_field",
        "name_type",
        1,
        "a class or enumeration the field holds by value is reached on the next line; what is done through a pointer or reference in it writes that type itself",
    ),
    (
        "class.rs",
        "member_function",
        "name_entity",
        2,
        "a virtual function is reached there; any other by what calls it. An overridden function by its class, a base of this one",
    ),
    (
        "class.rs",
        "member_signature",
        "name_type",
        1,
        "the function's own row, which writes the same types and reaches them",
    ),
    ("class.rs", "enumeration_facts", "name_type", 1, "an integer type names no entity"),
    ("class.rs", "path", "name_entity", 1, "reached on the next line"),
    (
        "decl.rs",
        "stored_exception",
        "name_type",
        1,
        "nothing: of a function without a definition only that it can throw is read, and with a definition the row is unknown",
    ),
    (
        "live.rs",
        "init_order",
        "row_key",
        2,
        "`is_root` or a use, if the unit emits the variable; `is_root` for the function, which is emitted at its definition",
    ),
    ("local.rs", "entity", "name_entity", 1, "reached on the line before"),
    ("local.rs", "name_entity", "key", 1, "whatever calls it: it is in this list by its callers"),
    (
        "local.rs",
        "field",
        "key",
        2,
        "`reach_field`, on the first line; the class of a capture is the closure, which the row of the function around it holds",
    ),
    ("local.rs", "enumerator", "key", 1, "its enumeration is reached on the lines before"),
    ("local.rs", "key", "decl_key", 1, "whatever calls it: it is in this list by its callers"),
    ("local.rs", "closure", "decl_key", 1, "nothing: it is defined here, in the row that holds it"),
    (
        "local.rs",
        "local_class",
        "decl_key",
        1,
        "nothing: it is defined here, in the row that holds it",
    ),
    (
        "local.rs",
        "local_enumeration",
        "decl_key",
        1,
        "nothing: it is defined here, in the row that holds it",
    ),
    ("local.rs", "local_method", "key", 1, "nothing: it is defined here, in the row that holds it"),
    ("order.rs", "order", "key", 4, "the keys of live function rows already written"),
    ("rows.rs", "add", "row_key", 1, "the key of a row that is there"),
    ("rows.rs", "row_key", "decl_key", 1, "whatever calls it: it is in this list by its callers"),
    ("rows.rs", "stream", "row_key", 2, "the row whose stream is requested"),
    (
        "rows.rs",
        "unit_item",
        "decl_key",
        1,
        "nothing: the item holds all that the unit says of an entity that need not have a row",
    ),
    (
        "sequence.rs",
        "entry",
        "decl_key",
        1,
        "nothing: a place in the unit, which a declaration has whether or not it has a row",
    ),
    (
        "sequence.rs",
        "taken_names",
        "decl_key",
        1,
        "nothing: a place in the unit, as in `entry`, which writes it",
    ),
    (
        "sequence.rs",
        "positions",
        "decl_key",
        2,
        "a live instantiation, or the function around it, whose row is already written",
    ),
    ("sequence.rs", "incomplete", "key", 2, "the keys of live rows already written"),
    ("stream.rs", "ty", "name_type", 1, "`reach_type`, on the line before"),
    (
        "stream.rs",
        "name_type",
        "type_key",
        1,
        "whatever calls it: it is in this list by its callers",
    ),
    (
        "touched.rs",
        "shares_live_key",
        "row_key",
        1,
        "the check looks up a row with a duplicate key after the live set is complete",
    ),
    (
        "value.rs",
        "scalar",
        "key",
        1,
        "a step between the class of the member and the class of the pointer type: both are reached, and the row of the derived one refers to its bases",
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The walker's sources.
    const SOURCES: &[(&str, &str)] = &[
        ("class.rs", include_str!("class.rs")),
        ("decl.rs", include_str!("decl.rs")),
        ("expr.rs", include_str!("expr.rs")),
        ("live.rs", include_str!("live.rs")),
        ("local.rs", include_str!("local.rs")),
        ("masks.rs", include_str!("masks.rs")),
        ("names.rs", include_str!("names.rs")),
        ("order.rs", include_str!("order.rs")),
        ("rows.rs", include_str!("rows.rs")),
        ("sequence.rs", include_str!("sequence.rs")),
        ("stmt.rs", include_str!("stmt.rs")),
        ("stream.rs", include_str!("stream.rs")),
        ("touched.rs", include_str!("touched.rs")),
        ("value.rs", include_str!("value.rs")),
        ("written.rs", include_str!("written.rs")),
    ];

    /// The module's own files, for a list that must not miss one.
    #[test]
    fn the_sources_are_all_of_the_module() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/outcome");
        let files: BTreeSet<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        // What walks nothing: the entry, the comparison, the byte form, what
        // the rows recorded, the places, the queries, this file and the trace
        // of a stream.
        let others = [
            "bytes.rs",
            "compare.rs",
            "cover.rs",
            "events.rs",
            "mod.rs",
            "place.rs",
            "queries.rs",
            "tables.rs",
            "trace.rs",
        ];
        let ours = SOURCES.iter().map(|&(f, _)| f).chain(others).map(str::to_owned).collect();
        assert_eq!(files, ours);
    }

    /// The calls in `text` of the functions that write a key, each with the
    /// function around it.
    fn key_sites(text: &str) -> Vec<(String, &'static str)> {
        const WRITERS: [&str; 6] =
            ["name_entity", "name_type", "key", "decl_key", "type_key", "row_key"];
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut around = String::new();
        let mut found = Vec::new();
        // A file's own tests walk nothing.
        let text = text.split("#[cfg(test)]").next().unwrap_or_default();
        for line in text.lines().map(|l| l.split("//").next().unwrap_or_default()) {
            if let Some((_, head)) = line.split_once("fn ")
                && let Some((name, _)) = head.split_once(['(', '<'])
            {
                name.clone_into(&mut around);
            }
            for w in WRITERS {
                // A call or a mention as a value; not the definition, not an
                // import. A free function has nothing before its name.
                let uses = line.match_indices(w).filter(|&(i, _)| {
                    let (before, after) = (&line[..i], &line[i + w.len()..]);
                    let free = w == "row_key" && !before.ends_with(word);
                    (before.ends_with(['.', ':']) || free && !before.ends_with("fn "))
                        && !line.starts_with("use ")
                        && !after.starts_with(word)
                });
                found.extend(uses.map(|_| (around.clone(), w)));
            }
        }
        found
    }

    #[test]
    fn a_key_without_a_reference_has_its_reason() {
        let mut found = std::collections::BTreeMap::new();
        // `names.rs` makes the keys and writes no stream.
        for &(file, text) in SOURCES.iter().filter(|(f, _)| *f != "names.rs") {
            for (function, writer) in key_sites(text) {
                *found.entry((file.to_owned(), function, writer)).or_insert(0) += 1;
            }
        }
        let listed: std::collections::BTreeMap<_, _> = KEY_ONLY
            .iter()
            .map(|&(file, function, writer, n, reason)| {
                assert!(!reason.is_empty());
                ((file.to_owned(), function.to_owned(), writer), n)
            })
            .collect();
        assert_eq!(listed.len(), KEY_ONLY.len(), "a place is there twice");
        assert_eq!(found, listed);
    }

    #[test]
    fn a_key_site_is_found() {
        let text = "fn a(&mut self) {\n self.name_type(q)?; // self.name_type(q)\n}\n\
                    fn b<T>() { x.map(Self::name_entity); self.key(d); type_key_of(q) }\n\
                    fn name_type(&mut self) {}\n\
                    use super::rows::row_key;\n\
                    fn row_key(d: DeclId) {}\n\
                    fn c() { match row_key(d) {} }\n\
                    fn e() { x.map(rows::row_key); arrow_key(d); row_keys(d) }";
        let sites = key_sites(text);
        let sites: Vec<_> = sites.iter().map(|(f, w)| (f.as_str(), *w)).collect();
        let wanted = [
            ("a", "name_type"),
            ("b", "name_entity"),
            ("b", "key"),
            ("c", "row_key"),
            ("e", "row_key"),
        ];
        assert_eq!(sites, wanted);
    }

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
                assert!(SOURCES.iter().any(|(_, s)| s.contains(&head)), "{table}: no function {f}");
            }
        }
    }
}
