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
        ("main", SpecialDeclaration),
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
fn literal_name_sites_are_accounted_for() {
    let opts = ParseOptions::default();
    let mut dirs = ["../kiln_sema/src", "../kiln_oven/src", "../kiln_codegen/src"]
        .map(std::path::PathBuf::from)
        .to_vec();
    let mut checked = 0;
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs")
                || path.to_string_lossy().ends_with("_tests.rs")
            {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            for line in source.lines().map(str::trim) {
                if line == "mod tests {" || line == "pub(crate) mod tests {" {
                    break;
                }
                if line.starts_with("//") {
                    continue;
                }
                for prefix in [
                    ".intern(\"",
                    ".std_lookup(\"",
                    ".std_class_template(\"",
                    ".std_ranges_alias(\"",
                    "S::LibBool(\"",
                    "S::LibType(\"",
                    "S::LibSize(\"",
                    "S::LibIndexed(\"",
                ] {
                    for rest in line.split(prefix).skip(1) {
                        let name = rest.split('"').next().unwrap();
                        if name.is_empty()
                            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        {
                            continue;
                        }
                        // Compiler-created locals and a closure thunk. None
                        // searches for a declaration of the same name.
                        if matches!(name, "cmp" | "__u" | "__range" | "__invoke") {
                            continue;
                        }
                        assert!(!classify(name, &opts).is_empty(), "{}: {line}", path.display());
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 40);
}
