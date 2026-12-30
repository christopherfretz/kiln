//! spec/ast.md §18.15.2. Check the public table against the recorded
//! selections in [stmt.ranged], [dcl.struct.bind] and [dcl.fct.def.coroutine].
use kiln_ast::written_refs::TokenLessRole as Role;
use kiln_parse::ParseOptions;
use kiln_parse::fixed_names::{NameClass, RoleName, classify, roles};

#[test]
fn every_identifier_has_a_selected_declaration() {
    let dumps = [
        include_str!("../../../tests/conformance/written_refs/token-less-range-for.refs"),
        include_str!("../../../tests/conformance/written_refs/token-less-struct-bind.refs"),
        include_str!("../../../tests/conformance/written_refs/token-less-coroutines.refs"),
    ];
    let mut identifiers = 0;
    for (index, (role, names)) in roles().enumerate() {
        assert_eq!(role as usize, index);
        assert!(!names.is_empty());
        for &name in names {
            let spelling = match name {
                RoleName::Identifier(id) => {
                    identifiers += 1;
                    assert!(
                        dumps.iter().flat_map(|dump| dump.lines()).any(|line| {
                            let Some((left, target)) = line.split_once(" -> ") else {
                                return false;
                            };
                            left.starts_with("token-less  ")
                                && left.split_whitespace().nth(2).and_then(|s| s.split('[').next())
                                    == Some(role.spelling())
                                && target
                                    .split(['<', '@'])
                                    .next()
                                    .and_then(|s| s.rsplit("::").next())
                                    == Some(id)
                        }),
                        "{role:?} -> {id}"
                    );
                    id
                }
                RoleName::Operator(op) => op.spelling(),
                _ => continue,
            };
            assert!(
                classify(spelling, &ParseOptions::default()).contains(&NameClass::TokenLess(role))
            );
        }
    }
    assert_eq!(identifiers, 17);
}

#[test]
fn operators_can_belong_to_several_roles() {
    let opts = ParseOptions::default();
    let equality = classify("==", &opts);
    for role in [Role::RangeNe, Role::DefaultedCmpMember, Role::TypeQuery] {
        assert!(equality.contains(&NameClass::TokenLess(role)));
    }
    assert!(classify("new[]", &opts).contains(&NameClass::TokenLess(Role::OperatorNew)));
    assert!(classify("Begin", &opts).is_empty());
}

#[test]
fn every_role_has_the_expected_kind_of_target() {
    use Role::{
        AwaitReady, AwaitResume, AwaitSuspend, AwaitTransform, BuiltinConversion, ConditionalArm,
        ConversionFunction, ConvertingCtor, DeclInit, DecltypeScope, DefaultedCmpMember,
        Destructor, Get, LambdaCapture, NewInit, OperatorCoAwait, OperatorDelete, OperatorNew,
        PromiseFinalSuspend, PromiseGetReturnObject, PromiseGetReturnObjectOnAllocFailure,
        PromiseInitialSuspend, PromiseReturnValue, PromiseReturnVoid, PromiseUnhandledException,
        PromiseYieldValue, RangeBegin, RangeDeref, RangeEnd, RangeInc, RangeNe, ReturnInit,
        SelectedCtor, ThrowInit, TupleElement, TupleSize, TypeQuery,
    };
    for (role, names) in roles() {
        match role {
            RangeBegin
            | RangeEnd
            | TupleSize
            | TupleElement
            | Get
            | AwaitTransform
            | AwaitReady
            | AwaitSuspend
            | AwaitResume
            | PromiseGetReturnObject
            | PromiseInitialSuspend
            | PromiseFinalSuspend
            | PromiseYieldValue
            | PromiseReturnValue
            | PromiseReturnVoid
            | PromiseUnhandledException
            | PromiseGetReturnObjectOnAllocFailure => {
                assert!(matches!(names, [RoleName::Identifier(_)]));
            }
            RangeNe | RangeInc | RangeDeref | OperatorNew | OperatorDelete | OperatorCoAwait
            | DefaultedCmpMember | TypeQuery => {
                assert!(names.iter().all(|n| matches!(n, RoleName::Operator(_))));
            }
            ConversionFunction => assert_eq!(names, [RoleName::Conversion]),
            ConvertingCtor | ConditionalArm | SelectedCtor => {
                assert_eq!(names, [RoleName::Constructor]);
            }
            Destructor => assert_eq!(names, [RoleName::Destructor]),
            BuiltinConversion | DeclInit | LambdaCapture | DecltypeScope | ReturnInit
            | ThrowInit | NewInit => assert_eq!(names, [RoleName::NoName]),
        }
    }
}

#[test]
fn grammar_tracks_the_unit_in_both_directions() {
    use NameClass::{AlternativeToken, ContextualKeyword, Keyword};
    use kiln_lex::{CStd, Std};
    let mut opts = ParseOptions::default();
    for id in ["concept", "char8_t", "contract_assert", "__is_class", "__int128"] {
        assert!(classify(id, &opts).contains(&Keyword), "{id}");
    }
    for id in ["module", "import", "final", "override", "pre", "post"] {
        assert!(classify(id, &opts).contains(&ContextualKeyword));
    }
    assert!(classify("and", &opts).contains(&AlternativeToken));
    assert!(!classify("__is_referenceable", &opts).contains(&Keyword));
    opts.clang_compat = 19;
    assert!(classify("__is_referenceable", &opts).contains(&Keyword));
    opts.contracts = Some(false);
    assert!(!classify("pre", &opts).contains(&ContextualKeyword));
    assert!(!classify("contract_assert", &opts).contains(&Keyword));
    opts.std = Std::Cxx17;
    for id in ["concept", "char8_t", "typeof"] {
        assert!(!classify(id, &opts).contains(&Keyword));
    }
    opts.char8 = Some(true);
    opts.gnu = true;
    assert!(classify("char8_t", &opts).contains(&Keyword));
    assert!(classify("typeof", &opts).contains(&Keyword));
    opts.c = Some(CStd::C17);
    assert!(classify("and", &opts).is_empty());
    assert!(classify("class", &opts).is_empty());
    assert!(classify("_Bool", &opts).contains(&Keyword));
    opts.c = Some(CStd::C23);
    assert!(classify("typeof_unqual", &opts).contains(&Keyword));
    assert!(classify("concept", &ParseOptions::default()).contains(&Keyword));
}

#[test]
fn classify_includes_all_reasons() {
    use NameClass::{
        Builtin, Keyword, LookedUp, PredefinedIdentifier, PredefinedMacro, SpecialDeclaration,
        TokenLess,
    };
    use kiln_parse::fixed_names::{Lookup, lookups, meanings};
    let opts = ParseOptions::default();
    for (name, class) in [
        ("std", LookedUp(Lookup::Global)),
        ("strong_ordering", LookedUp(Lookup::Std)),
        ("unordered", LookedUp(Lookup::Member)),
        ("promise_type", LookedUp(Lookup::Member)),
        ("__builtin_coro_frame", LookedUp(Lookup::Unqualified)),
        ("+", LookedUp(Lookup::Unqualified)),
        ("-", LookedUp(Lookup::Unqualified)),
        ("+", LookedUp(Lookup::Member)),
        ("-", LookedUp(Lookup::Member)),
        ("=", LookedUp(Lookup::Member)),
        ("()", LookedUp(Lookup::Member)),
        ("&", LookedUp(Lookup::Member)),
        ("&", LookedUp(Lookup::Unqualified)),
        ("!", LookedUp(Lookup::Unqualified)),
        ("!=", LookedUp(Lookup::Namespace)),
        ("__asan_handle_no_return", SpecialDeclaration),
        ("__ubsan_handle_add_overflow", SpecialDeclaration),
        ("__ubsan_handle_type_mismatch_v1_abort", SpecialDeclaration),
        ("main", SpecialDeclaration),
        ("handle_contract_violation", SpecialDeclaration),
        ("contracts", SpecialDeclaration),
        ("contract_violation", SpecialDeclaration),
        ("invoke_default_contract_violation_handler", SpecialDeclaration),
        ("__cxxabiv1", SpecialDeclaration),
        ("__fundamental_type_info", SpecialDeclaration),
        ("basic_istream", SpecialDeclaration),
        ("basic_ostream", SpecialDeclaration),
        ("basic_iostream", SpecialDeclaration),
        ("is_trivially_copyable_v", SpecialDeclaration),
        ("__ARM_FEATURE_SME2p1", PredefinedMacro),
        ("__ARM_ACLE_VERSION", PredefinedMacro),
        ("__INT32_C", PredefinedMacro),
        ("_REENTRANT", PredefinedMacro),
        ("destroying_delete_t", SpecialDeclaration),
        ("co_await", Keyword),
        ("co_await", TokenLess(Role::OperatorCoAwait)),
        ("get", TokenLess(Role::Get)),
        ("get", LookedUp(Lookup::Member)),
        ("tuple_size", TokenLess(Role::TupleSize)),
        ("tuple_size", LookedUp(Lookup::Std)),
        ("__func__", PredefinedIdentifier),
        ("__builtin_va_list", PredefinedIdentifier),
        ("__SVInt8_t", PredefinedIdentifier),
        ("__builtin_memcpy", Builtin),
        ("memcpy", Builtin),
        ("__builtin_sve_svadd_s32_x", Builtin),
        ("__builtin_arm_wfi", Builtin),
        ("__rdtsc", Builtin),
        ("__cplusplus", PredefinedMacro),
        ("__LINE__", PredefinedMacro),
        ("__KILN__", PredefinedMacro),
        ("__AVX2__", PredefinedMacro),
        ("__ARM_FEATURE_SVE_BITS", PredefinedMacro),
        ("_S_exception_cvt_to_utf8", SpecialDeclaration),
    ] {
        assert!(classify(name, &opts).contains(&class), "{name} {class:?}");
    }
    assert!(classify("__ubsan_handleX", &opts).is_empty());
    let prefixes: Vec<_> = lookups().filter(|r| r.is_prefix()).map(|r| r.spelling).collect();
    assert_eq!(prefixes, ["__ubsan_handle_"]);
    for row in lookups() {
        assert!(classify(row.spelling, &opts).contains(&row.class));
        assert!(std::path::Path::new("..").join(row.site).is_file(), "{row:?}");
        assert!(!row.spelling.contains("::"));
    }
    for (name, class) in meanings(&opts) {
        assert!(classify(&name, &opts).contains(&class), "{name}");
    }
    for name in ["", "ordinary_user_name", "__reserved_but_unknown", "MY_COMMAND_LINE_DEFINE"] {
        assert!(classify(name, &opts).is_empty(), "{name}");
    }
}

#[test]
fn resource_macros_are_covered() {
    use kiln_pp::{ClangCompat, OptLevel, PicModel, PredefConfig, build_predefines};

    let opts = ParseOptions::default();
    let check = |text: &str| {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("#define ") {
                let name = rest.split([' ', '(']).next().unwrap();
                assert!(classify(name, &opts).contains(&NameClass::PredefinedMacro), "{name}");
            }
        }
    };
    let mut files = 0;
    for path in std::fs::read_dir("../../resource/predefines").unwrap() {
        let path = path.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "txt") {
            continue;
        }
        files += 1;
        let base = std::fs::read_to_string(&path).unwrap();
        check(&base);
        for compat in [ClangCompat::Clang22, ClangCompat::Clang19] {
            let mut cfg = PredefConfig::new(base.contains("#define __cplusplus "));
            cfg.clang_compat = compat;
            cfg.aarch64 = base.contains("#define __aarch64__ ");
            cfg.opt = OptLevel::Size;
            cfg.pic = PicModel::Pie(2);
            cfg.gnu = true;
            cfg.pthread = true;
            cfg.fast_math = true;
            cfg.unsafe_math = true;
            cfg.no_math_errno = true;
            cfg.std_float_aliases = true;
            cfg.reflection = true;
            cfg.contracts = Some(true);
            cfg.arm.features.extend(
                "sve sve2 sme sme2 sme2p1 sme2p2 fp8 fp8fma fp8dot2 fp8dot4 ssve-aes pauth-lr"
                    .split_ascii_whitespace()
                    .map(str::to_owned),
            );
            cfg.arm.sve_vector_bits = Some(256);
            check(&build_predefines(&base, &cfg, &[]));
        }
    }
    assert!(files >= 24);
}

#[test]
fn exact_operator_set_of_each_role() {
    use std::collections::BTreeSet;
    for (role, names) in roles() {
        let expected: &[&str] = match role {
            Role::RangeNe => &["!=", "=="],
            Role::RangeInc => &["++"],
            Role::RangeDeref => &["*"],
            Role::OperatorNew => &["new", "new[]"],
            Role::OperatorDelete => &["delete", "delete[]"],
            Role::OperatorCoAwait => &["co_await"],
            Role::DefaultedCmpMember => &["==", "!=", "<=>", "<", "<=", ">", ">="],
            Role::TypeQuery => &["*", "==", "<", "<=", ">", ">=", "<=>"],
            _ => &[],
        };
        let actual: BTreeSet<_> = names
            .iter()
            .filter_map(|n| if let RoleName::Operator(op) = n { Some(op.spelling()) } else { None })
            .collect();
        assert_eq!(actual, expected.iter().copied().collect(), "{role:?}");
    }
}

/// Direct literal arguments of a name helper. Use the innermost open
/// parenthesis so a nested AST accessor in an earlier argument is harmless.
fn name_call(prefix: &str) -> bool {
    let mut depth = 0;
    for (i, b) in prefix.bytes().enumerate().rev() {
        match b {
            b')' => depth += 1,
            b'(' if depth == 0 => {
                let callee = prefix[..i]
                    .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap();
                return matches!(
                    callee,
                    "intern"
                        | "get"
                        | "std_lookup"
                        | "std_class_template"
                        | "std_ranges_alias"
                        | "std_trait"
                        | "std_trait_ty"
                        | "std_coro_template"
                        | "coro_builtin_call"
                        | "library_trait_type"
                        | "library_trait_value"
                        | "LibBool"
                        | "LibType"
                        | "LibSize"
                        | "LibIndexed"
                        | "is_named"
                        | "decl_named"
                        | "in_std"
                        | "is_std_named"
                        | "is_std_function"
                        | "is_std_enum"
                        | "is_std_record"
                        | "is_std_char_spec"
                        | "get_function"
                        | "get_global"
                        | "rt_fn"
                );
            }
            b'(' => depth -= 1,
            b';' | b'{' | b'}' => break,
            _ => {}
        }
    }
    false
}

/// Comparisons of the spelling of a declaration or symbol, including
/// alternatives in a matches! pattern. Other comparisons (attributes,
/// target switches, diagnostics) are outside this table.
fn name_comparison(prefix: &str) -> bool {
    let expr = prefix.rsplit([';', '{', '}']).next().unwrap();
    let compared = expr.strip_suffix("Some(").unwrap_or(expr);
    let comparison = compared.ends_with("==")
        || compared.ends_with("!=")
        || (expr.contains("matches!(") && (expr.ends_with(',') || expr.ends_with('|')));
    comparison
        && [
            "decl_name(",
            "sym_str(",
            ".as_str(",
            ".as_ident(",
            ".name()",
            ".name,",
            "matches!(name,",
            "spelled==",
            "name==",
            "name!=",
        ]
        .iter()
        .any(|form| expr.contains(form))
}

/// Each exemption pins both the site and spelling. None looks up a
/// declaration of the supplied name.
fn non_lookup(site: &str, name: &str) -> bool {
    matches!(
        (site, name),
        // Names assigned to a compiler-created thunk and temporaries.
        ("kiln_sema/src/lambda/mod.rs", "__invoke")
        | ("kiln_sema/src/class/compare/synth.rs", "cmp")
        // The second spelling is a verifier-only fault injection.
        | ("kiln_sema/src/expansion.rs", "__u" | "held_verify_kept")
        | ("kiln_sema/src/range_for.rs", "__range")
        // Synthetic declarator token and compiler-provided typedef.
        // The second spelling is an attribute vendor.
        | ("kiln_sema/src/decl.rs", "operator" | "gnu")
        | ("kiln_sema/src/builtins.rs", "__builtin_va_list")
        // Reconstructs the recorded candidate route for a role.
        | ("kiln_sema/src/written_refs_tokenless.rs", "begin" | "end" | "get" | "address")
        // A namespace path component with an abbreviated Itanium spelling.
        | ("kiln_sema/src/outcome/names.rs", "std")
        // Target feature map, not a symbol interner.
        | ("kiln_codegen/src/module.rs", "sve")
        // The fmv switch and dispatch on already identified x86 builtins.
        | ("kiln_codegen/src/target_features.rs",
            "fmv" | "__builtin_ia32_cmpps" | "__builtin_ia32_cmppd" |
            "__builtin_ia32_cmpss" | "__builtin_ia32_cmpsd")
        // Preprocessor directive names used to delimit skipped regions.
        | ("kiln_codegen/src/coverage/skipped.rs", "import" | "include" | "include_next")
        // The ARM builtin has already been selected. These are suffixes.
        | ("kiln_sema/src/arm_builtins.rs",
            "rsr" | "rsr128" | "rsr64" | "rsrp" | "wsr" | "wsr128" | "wsr64" | "wsrp")
        // Answers __has_builtin, without looking up a declaration.
        | ("kiln_sema/src/templ/builtins/table.rs",
            "__builtin_clear_padding" | "__builtin_is_corresponding_member" |
            "__builtin_is_pointer_interconvertible_with_class" | "__builtin_is_string_literal" |
            "__builtin_is_structural" | "__builtin_observable_checkpoint" | "__builtin_start_lifetime")
        // Register constraints and clobbers.
        | ("kiln_abi/src/asm.rs", "sp" | "rsp" | "rbp" | "esp" | "ebp" | "x0" | "w0" | "cc" | "memory" | "unwind")
        // Attribute spellings, vendors and sanitizer arguments.
        | ("kiln_sema/src/attr_index.rs", "format_arg" | "format_matches" | "ownership_returns" | "pointer_with_type_tag" | "swift_async")
        | ("kiln_sema/src/attr_triage.rs", "interrupt")
        | ("kiln_sema/src/class_b_attrs.rs", "address" | "clang" | "hwaddress" | "memtag")
        // Fault injection in verifier tests only.
        | ("kiln_sema/src/odr_uses.rs", "odr_verify_dropped_mark")
    )
}

fn visit_sources(roots: &[&str], mut visit: impl FnMut(&str, &str)) {
    use std::path::PathBuf;
    let mut dirs: Vec<_> = roots.iter().map(PathBuf::from).collect();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(PathBuf::from("..").join(&dir)).unwrap() {
            let path = dir.join(entry.unwrap().file_name());
            let disk = PathBuf::from("..").join(&path);
            if disk.is_dir() {
                dirs.push(path);
                continue;
            }
            let site = path.to_str().unwrap();
            if path.extension().is_none_or(|ext| ext != "rs") || site.ends_with("_tests.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&disk).unwrap();
            // Keep string contents intact. A line break or spaces between
            // a callee, its parentheses and an argument are immaterial.
            let code = source
                .lines()
                .map(str::trim)
                .take_while(|l| !matches!(*l, "mod tests {" | "pub(crate) mod tests {"))
                .filter(|l| !l.starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            visit(site, &code);
        }
    }
}

#[test]
fn literal_name_sites_are_accounted_for() {
    use std::collections::BTreeSet;
    let sites: BTreeSet<_> =
        kiln_parse::fixed_names::lookups().map(|row| (row.site, row.spelling)).collect();
    let mut checked = 0;
    let mut missing = BTreeSet::new();
    visit_sources(
        &["kiln_sema/src", "kiln_oven/src", "kiln_codegen/src", "kiln_abi/src"],
        |site, code| {
            for (pos, _) in code.match_indices('"') {
                let Some((name, _)) = code[pos + 1..].split_once('"') else { continue };
                if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    continue;
                }
                let prefix = code[..pos].rsplit([';', '{', '}']).next().unwrap();
                let compact: String = prefix.split_ascii_whitespace().collect();
                if !name_call(&compact) && !name_comparison(&compact) {
                    continue;
                }
                // Match the spelling of the source declaration.
                let name = if name == "_ZSt9terminatev" { "terminate" } else { name };
                if non_lookup(site, name) {
                    continue;
                }
                checked += 1;
                if !sites.contains(&(site, name)) {
                    missing.insert(format!("{site}: {name}"));
                }
            }
        },
    );
    assert!(missing.is_empty(), "missing fixed lookup sites: {missing:#?}");
    assert!(checked > 80);
}

/// Count calls, including dispatchers that also take a written operator.
/// Review a changed count for new fixed names before updating the inventory.
/// `operator` is the `DeclName` constructor. Include the free `rewritten_of`
/// function as well as method calls.
#[test]
fn operator_lookup_sites() {
    use kiln_parse::fixed_names::{Lookup, lookups};
    use std::collections::BTreeMap;
    const CALLS: &[&str] = &[
        "act_on_binary",
        "act_on_call",
        "act_on_subscript",
        "act_on_subscript_args",
        "act_on_unary",
        "add_member_opers",
        "alloc_fns",
        "arrow_base",
        "binary_operator",
        "cleanup_delete_lookup",
        "coro_find_new",
        "coro_type_aware_ignored",
        "declare_global_op",
        "declares_arrow",
        "find_global_op",
        "global_op_lookup",
        "global_op_redecl_candidates",
        "lookup_operator_name",
        "lookup_operator_name_provenance",
        "member_arrow_base",
        "note_dependent_oper",
        "oper_lookup_names",
        "oper_set",
        "oper_set_inner",
        "operator",
        "operator_coawait",
        "operator_coawait_with_ord",
        "overloaded_arrow",
        "overloaded_arrow_in",
        "overloaded_arrow_set",
        "overloaded_operator",
        "rebuild_operator_arrow",
        "rewritten_of",
        "should_add_reversed_eqeq",
        "try_overloaded_operator",
        "visit_binary",
    ];
    let mut actual = BTreeMap::new();
    visit_sources(&["kiln_sema/src"], |site, code| {
        let mut counts = BTreeMap::new();
        for (i, _) in code.match_indices('(') {
            let before = code[..i].trim_end();
            let name =
                before.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap();
            if CALLS.binary_search(&name).is_ok()
                && !before[..before.len() - name.len()].trim_end().ends_with("fn")
            {
                *counts.entry(name).or_insert(0) += 1;
            }
        }
        if !counts.is_empty() {
            let calls =
                counts.iter().map(|(name, n)| format!("{name}:{n}")).collect::<Vec<_>>().join(" ");
            actual.insert(site.strip_prefix("kiln_sema/src/").unwrap().to_owned(), calls);
        }
    });
    let mut expected = BTreeMap::new();
    for line in include_str!("fixed_names/operator_sites.txt").lines() {
        let mut parts = line.split(" | ");
        let site = parts.next().unwrap();
        let calls = parts.next().unwrap();
        assert!(expected.insert(site.to_owned(), calls.to_owned()).is_none());
        for group in parts {
            let mut words = group.split_ascii_whitespace();
            let scope = match words.next().unwrap() {
                "member" => Lookup::Member,
                "unqualified" => Lookup::Unqualified,
                "global" => Lookup::Global,
                "namespace" => Lookup::Namespace,
                other => panic!("unknown scope {other}"),
            };
            for name in words {
                assert!(
                    lookups().any(|row| row.site.strip_prefix("kiln_sema/src/") == Some(site)
                        && row.spelling == name
                        && row.class == NameClass::LookedUp(scope)),
                    "{site} {scope:?} {name}"
                );
            }
        }
    }
    for (site, calls) in &actual {
        assert_eq!(expected.get(site), Some(calls), "audit operator calls in {site}");
    }
    assert_eq!(actual.len(), expected.len(), "obsolete operator sites");
}
