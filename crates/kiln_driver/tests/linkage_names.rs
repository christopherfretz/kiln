//! WP-5335. Compare evidence with the actual object files and an edited overlay.
#![forbid(unsafe_code)]
mod scratch;
use kiln_ast::names::DeclName;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::linkage_names::{Always, Elsewhere, Emission, LanguageLinkage, OnUse};
use kiln_driver::{
    DeclIdentityMove, LinkageEntity, LinkageVariant as V, NamespaceRename, TuLinkage,
    linkage_names, linkage_names_after_move,
};
use kiln_source::Overlay;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::Command,
    sync::Arc,
};

const PARITY: &str = include_str!("linkage_names/parity.cpp");
const RENAME: NamespaceRename<'_> = NamespaceRename { from: &["legacy"], to: &["acme"] };

fn parse<R: Send>(
    path: &Path,
    compat: u32,
    overlay: Option<Overlay>,
    more: &[String],
    check: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
) -> R {
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".into(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.static_init_facts = true;
    opts.overlay = overlay.map(Arc::new);
    let report = run_front_end("kiln++", &[args.as_slice(), more].concat(), opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

fn row<'a>(tu: &'a TuLinkage, qualified: &str) -> &'a LinkageEntity {
    tu.entities
        .iter()
        .find(|e| e.qualified_name.as_ref() == qualified)
        .unwrap_or_else(|| panic!("missing {qualified}"))
}
fn names(e: &LinkageEntity) -> BTreeSet<&str> {
    e.symbols.as_deref().unwrap().iter().map(|s| s.name.as_ref()).collect()
}

#[test]
fn retained_function_changed_type_same_identity() {
    let dir = scratch::scratch("abi-requal");
    let path = dir.join("client.cpp");
    let before = "namespace legacy { struct FPClassTest {}; bool fneg(FPClassTest); }\nbool use(legacy::FPClassTest x){return legacy::fneg(x);}\n";
    let after = "namespace acme { struct FPClassTest {}; } namespace legacy { bool fneg(acme::FPClassTest); }\nbool use(acme::FPClassTest x){return legacy::fneg(x);}\n";
    std::fs::write(&path, before).unwrap();
    for compat in [19, 22] {
        let pre = parse(&path, compat, None, &[], |fe| {
            let ast = fe.ast;
            let lookup = |ctx, name: &str| {
                ast.lookup_local(ctx, DeclName::ident(ast.symbols().get(name).unwrap()))
                    .single()
                    .unwrap()
            };
            let moved = lookup(lookup(ast.tu, "legacy"), "FPClassTest");
            let mv = DeclIdentityMove::new(ast, fe.sm, RENAME, &[moved], &[]).unwrap();
            let pre = linkage_names_after_move(fe, &mv);
            assert_eq!(pre, linkage_names_after_move(fe, &mv));
            pre
        });
        let mut overlay = Overlay::new();
        overlay.replace(&path, Arc::from(after.as_bytes())).unwrap();
        let post = parse(&path, compat, Some(overlay), &[], |fe| linkage_names(fe, None));
        let a = row(&pre, "legacy::fneg");
        let b = row(&post, "legacy::fneg");
        assert!(a.key.is_some());
        assert_eq!(a.key, b.key);
        assert_eq!(a.emission, Emission::Elsewhere(Elsewhere::NoDefinition));
        assert_eq!(names(a), BTreeSet::from(["_ZN6legacy4fnegENS_11FPClassTestE"]));
        assert_eq!(names(b), BTreeSet::from(["_ZN6legacy4fnegEN4acme11FPClassTestE"]));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    }
}

fn run(cmd: &mut Command) -> String {
    let output = cmd.output().unwrap();
    assert!(output.status.success(), "{cmd:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

fn nm(obj: &Path) -> BTreeMap<String, char> {
    let tool = ["llvm-nm-19", "llvm-nm-22", "llvm-nm", "nm"]
        .into_iter()
        .find(|n| Command::new(n).arg("--version").output().is_ok())
        .unwrap();
    run(Command::new(tool).args(["--format=posix", "-g"]).arg(obj))
        .lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            Some((f.next()?.to_string(), f.next()?.chars().next()?))
        })
        .collect()
}

#[test]
fn symbol_sets_match_objects() {
    let dir = scratch::scratch("abi-symbols");
    let path = dir.join("parity.cpp");
    std::fs::write(&path, PARITY).unwrap();
    let obj = dir.join("parity.o");
    let clang = Command::new("clang++-19").arg("--version").output().ok().map(|_| {
        run(Command::new("clang++-19").args(["-std=c++20", "-c"]).arg(&path).arg("-o").arg(&obj));
        nm(&obj)
    });
    for compat in [19, 22] {
        run(Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["-std=c++20", "-c"])
            .arg(format!("-fclang-compat={compat}"))
            .arg(&path)
            .arg("-o")
            .arg(&obj));
        let actual = nm(&obj);
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        assert!(tu.entities.iter().all(|e| !e.qualified_name.contains("nope")));
        assert_eq!(row(&tu, "exported").language, LanguageLinkage::C);
        check_tls(&tu, &actual, clang.as_ref());
        assert_eq!(row(&tu, "Base").holds_key_function, Some(true));
        assert_eq!(row(&tu, "D").holds_key_function, Some(true));
        assert_eq!(row(&tu, "header").emission, Emission::Elsewhere(Elsewhere::GnuInline));
        assert!(row(&tu, "header").definition.is_some());
        assert!(!row(&tu, "header").defined_here);
        assert_eq!(actual["_Z6headeri"], 'U');
        if let Some(native) = &clang {
            assert_eq!(native["_Z6headeri"], 'U');
        }
        assert!(row(&tu, "header").provider.is_none());
        assert_eq!(row(&tu, "client").provider_unit, tu.main_file);
        assert_eq!(row(&tu, "variable").emission, Emission::Always(Always::Retained));
        assert_eq!(
            names(row(&tu, "Plain")),
            BTreeSet::from([
                "_ZTI5Plain",
                "_ZTS5Plain",
                "_ZTIPK5Plain",
                "_ZTSPK5Plain",
                "_ZTIPPK5Plain",
                "_ZTSPPK5Plain"
            ])
        );
        let mut reported = BTreeSet::new();
        let mut variants = std::collections::HashSet::new();
        for e in &tu.entities {
            for s in e.symbols.as_deref().unwrap_or_else(|why| panic!("{e:?}: {why:?}")) {
                let name = s.name.as_ref();
                let observed = actual.get(name).copied();
                match s.emission {
                    // The compiler declares unused implicit special members.
                    // They have entry points only if the program uses them.
                    Emission::OnUse(OnUse::NotUserProvided) if observed.is_none() => continue,
                    Emission::Always(_) | Emission::OnUse(_) => {
                        assert!(!matches!(observed, None | Some('U' | 'w' | 'v')), "{s:?}");
                        reported.insert(name);
                    }
                    Emission::Elsewhere(_) => {
                        if e.location.is_some()
                            && let Some(external) = &clang
                        {
                            assert!(external.contains_key(name), "clang missing {s:?}");
                        }
                        assert!(matches!(observed, None | Some('U' | 'w' | 'v')), "{s:?}");
                    }
                    other => panic!("unexpected symbol state {other:?}"),
                }
                variants.insert(s.variant);
            }
        }
        let defined = actual
            .iter()
            .filter_map(|(name, kind)| {
                (!matches!(kind, 'U' | 'w' | 'v') && !name.starts_with("DW.ref."))
                    .then_some(name.as_str())
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(reported, defined);
        for v in [
            V::C1,
            V::C2,
            V::D0,
            V::D1,
            V::D2,
            V::VTable,
            V::Vtt,
            V::ConstructionVTable,
            V::TypeInfo,
            V::TypeInfoName,
            V::Guard,
            V::StaticLocal,
            V::TlsWrapper,
            V::TlsInit,
            V::Thunk,
        ] {
            assert!(variants.contains(&v), "{v:?}");
        }
        check_instantiations(&tu);
    }
}

#[path = "linkage_names/local_members.rs"]
mod local_members;
#[path = "linkage_names/member_variables.rs"]
mod member_variables;
#[path = "linkage_names/providers.rs"]
mod providers;

#[path = "linkage_names/tls.rs"]
mod tls;

#[path = "linkage_names/unused_variables.rs"]
mod unused_variables;

#[path = "linkage_names/modules.rs"]
mod modules;
#[path = "linkage_names/redeclared.rs"]
mod redeclared;

#[test]
fn incomplete_evidence_cannot_leak_a_partial_symbol_set() {
    let dir = scratch::scratch("abi-unknown");
    let path = dir.join("test.cpp");
    std::fs::write(
        &path,
        "int factory(); inline int v=factory(); int body(){return v;} void removed()=delete;",
    )
    .unwrap();
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".into(), path.to_str().unwrap().to_owned()];
    let report =
        run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| linkage_names(fe, None))
            .unwrap();
    assert_eq!(report.errors, 0);
    let tu = report.value.unwrap();
    assert!(row(&tu, "v").symbols.is_err());
    let deleted = row(&tu, "removed");
    assert!(matches!(deleted.emission, Emission::NoSymbol(_)));
    assert!(names(deleted).is_empty());
}

#[test]
fn gnu_inline_c_body_is_not_a_definition_provider() {
    let dir = scratch::scratch("abi-c");
    let path = dir.join("test.c");
    std::fs::write(&path, "extern inline int f(int x){return x;} int g(void){return f(7);}")
        .unwrap();
    for compat in [19, 22] {
        let args = [
            "-std=gnu89".to_owned(),
            "-fsyntax-only".into(),
            format!("-fclang-compat={compat}"),
            path.to_str().unwrap().to_owned(),
        ];
        let report =
            run_front_end("kiln", &args, FrontEndOptions::default(), |fe| linkage_names(fe, None))
                .unwrap();
        assert_eq!(report.errors, 0);
        let tu = report.value.unwrap();
        let f = row(&tu, "f");
        assert!(
            matches!(
                f.emission,
                Emission::Elsewhere(Elsewhere::CInlineDefinition | Elsewhere::GnuInline)
            ),
            "{f:?}"
        );
        assert!(f.definition.is_some() && !f.defined_here);
        assert_eq!(names(f), BTreeSet::from(["f"]));
        let [symbol] = f.symbols.as_deref().unwrap() else { panic!("{f:?}") };
        assert!(!symbol.defined_here && symbol.provider.is_none());
        let obj = path.with_extension("o");
        let compile = |cmd: &mut Command| {
            run(cmd.args(["-std=gnu89", "-O0", "-c"]).arg(&path).arg("-o").arg(&obj));
            assert_eq!(nm(&obj)["f"], 'U');
        };
        compile(Command::new(env!("CARGO_BIN_EXE_kiln")).arg(format!("-fclang-compat={compat}")));
        let clang = format!("clang-{compat}");
        if Command::new(&clang).arg("--version").output().is_ok() {
            compile(&mut Command::new(clang));
        }
    }
}

#[test]
fn descriptor_demand_uses_the_selected_type_and_refuses_cross_entity_shapes() {
    let dir = scratch::scratch("abi-typeid");
    let path = dir.join("types.cpp");
    let plain = "namespace std {class type_info;} struct T {int n;};\n";
    for compat in [19, 22] {
        std::fs::write(
            &path,
            format!("{plain}const std::type_info& which(){{return typeid(T*);}}\n"),
        )
        .unwrap();
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        let t = row(&tu, "T");
        assert_eq!(names(t), BTreeSet::from(["_ZTI1T", "_ZTS1T", "_ZTIP1T", "_ZTSP1T"]));
        let obj = dir.join("types.o");
        run(Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["-std=c++20", "-c"])
            .arg(format!("-fclang-compat={compat}"))
            .arg(&path)
            .arg("-o")
            .arg(&obj));
        let symbols = nm(&obj);
        assert!(names(t).iter().all(|s| symbols.contains_key(*s)));
        std::fs::write(
            &path,
            format!("{plain}const std::type_info& which(){{return typeid(int T::*);}}\n"),
        )
        .unwrap();
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        assert_eq!(row(&tu, "T").symbols, Err(kiln_driver::LinkageUnknown::Descriptor));
    }
}

fn nested_object(path: &Path, obj: &Path, compat: u32, clang: bool) -> BTreeMap<String, char> {
    let mut cmd = if clang {
        Command::new(format!("clang++-{compat}"))
    } else {
        let mut kiln = Command::new(env!("CARGO_BIN_EXE_kiln"));
        kiln.arg(format!("-fclang-compat={compat}"));
        kiln
    };
    run(cmd.args(["-std=c++20", "-c"]).arg(path).arg("-o").arg(obj));
    nm(obj)
}

#[test]
fn nested_symbols_follow_their_external_owner() {
    let dir = scratch::scratch("abi-nested");
    let path = dir.join("nested.cpp");
    std::fs::write(&path, include_str!("linkage_names/nested.cpp")).unwrap();
    let obj = dir.join("nested.o");
    for compat in [19, 22] {
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        let actual = nested_object(&path, &obj, compat, false);
        let clang = Command::new(format!("clang++-{compat}"))
            .arg("--version")
            .output()
            .ok()
            .map(|_| nested_object(&path, &obj, compat, true));
        let mut reported = BTreeMap::new();
        for e in &tu.entities {
            for s in e.symbols.as_deref().unwrap_or_else(|err| panic!("{e:?}: {err:?}")) {
                assert!(reported.insert(s.name.as_ref(), (e, s)).is_none(), "{s:?}");
                if !actual.contains_key(s.name.as_ref())
                    && !matches!(s.emission, Emission::Elsewhere(_))
                {
                    // Implicit structors, conversions and lambda invokers
                    // are conditional entry points, unused by this fixture.
                    assert!(matches!(s.emission, Emission::OnUse(_)), "{s:?}");
                }
            }
        }
        for (name, kind) in &actual {
            if !matches!(kind, 'U' | 'w' | 'v') && !name.starts_with("DW.ref.") {
                assert!(reported.contains_key(name.as_str()), "{name}");
            }
        }
        for (owner, names) in [
            (
                "_Z4rootv",
                &[
                    "_ZZ4rootvENKUlvE_clEv",
                    "_ZZZ4rootvENKUlvE_clEvE1s",
                    "_ZGVZZ4rootvENKUlvE_clEvE1s",
                ][..],
            ),
            (
                "_Z5localv",
                &[
                    "_ZZ5localvEN1L4readEv",
                    "_ZZ5localvEN1LC2Ev",
                    "_ZZ5localvEN1LD0Ev",
                    "_ZZ5localvEN1LD2Ev",
                    "_ZTVZ5localvE1L",
                    "_ZTIZ5localvE1L",
                    "_ZTSZ5localvE1L",
                ],
            ),
            ("lam", &["_ZNK3lamMUlvE_clEv", "_ZZNK3lamMUlvE_clEvE1s"]),
            (
                "_Z4instIiEiT_",
                &[
                    "_ZZ4instIiEiT_ENKUlvE_clEv",
                    "_ZZZ4instIiEiT_ENKUlvE_clEvE1s",
                    "_ZGVZZ4instIiEiT_ENKUlvE_clEvE1s",
                ],
            ),
            ("_Z6nestedv", &["_ZZ6nestedvEN1L1N1hEv"]),
            (
                "_Z5outerv",
                &[
                    "_ZZ5outervEN1V1mEv",
                    "_ZZZ5outervEN1V1mEvENKUlvE_clEv",
                    "_ZZZZ5outervEN1V1mEvENKUlvE_clEvE1a",
                    "_ZGVZZZ5outervEN1V1mEvENKUlvE_clEvE1a",
                ],
            ),
        ] {
            for &name in names {
                let (e, s) = reported[name];
                assert_eq!(e.decl, reported[owner].0.decl, "{name}");
                assert!(matches!(s.emission, Emission::OnUse(_)), "{s:?}");
                assert!(matches!(actual[name], 'V' | 'W'));
                if let Some(c) = &clang {
                    assert_eq!(actual[name], c[name], "{name}");
                }
            }
        }
        assert_eq!(names(row(&tu, "hidden")), BTreeSet::from(["_Z6hiddenv"]));
        assert!(!reported.keys().any(|name| name.contains("private_root")));
    }
}

fn check_tls(
    tu: &TuLinkage,
    actual: &BTreeMap<String, char>,
    clang: Option<&BTreeMap<String, char>>,
) {
    for (var, wrapper, expected) in [
        ("tls", "_ZTW3tls", Emission::Always(Always::WeakOdr)),
        ("fixed_tls", "_ZTW9fixed_tls", Emission::Always(Always::WeakOdr)),
        ("foreign_tls", "_ZTW11foreign_tls", Emission::OnUse(OnUse::Inline)),
    ] {
        let symbols = row(tu, var).symbols.as_deref().unwrap();
        let symbol = symbols.iter().find(|s| s.variant == V::TlsWrapper).unwrap();
        assert_eq!(symbol.name.as_ref(), wrapper);
        assert_eq!(symbol.emission, expected);
        assert_eq!(actual[wrapper], 'W');
        if let Some(external) = clang {
            assert_eq!(external[wrapper], 'W');
        }
    }
    let init = row(tu, "tls")
        .symbols
        .as_deref()
        .unwrap()
        .iter()
        .find(|s| s.variant == V::TlsInit)
        .unwrap();
    assert_eq!(init.emission, Emission::Always(Always::Strong));
    assert_eq!(actual["_ZTH3tls"], 'T');
    assert!(!names(row(tu, "fixed_tls")).contains("_ZTH9fixed_tls"));
}

#[test]
fn shared_objects_belong_to_each_using_group() {
    let dir = scratch::scratch("abi-objects");
    let path = dir.join("objects.cpp");
    std::fs::write(&path, include_str!("linkage_names/objects.cpp")).unwrap();
    let obj = dir.join("objects.o");
    for compat in [19, 22] {
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        let actual = nested_object(&path, &obj, compat, false);
        let clang = Command::new(format!("clang++-{compat}"))
            .arg("--version")
            .output()
            .ok()
            .map(|_| nested_object(&path, &obj, compat, true));
        let mut objects = BTreeMap::<&str, BTreeSet<&str>>::new();
        for e in &tu.entities {
            for s in e.symbols.as_deref().unwrap_or_else(|why| panic!("{e:?}: {why:?}")) {
                let name = s.name.as_ref();
                match s.variant {
                    V::TemplateParameterObject => assert!(name.starts_with("_ZTA")),
                    V::ReferenceTemporary => assert!(name.starts_with("_ZGR")),
                    _ => continue,
                }
                assert!(
                    objects.entry(name).or_default().insert(e.qualified_name.as_ref()),
                    "{e:?}"
                );
                assert_eq!(actual[name], 'V');
                if let Some(c) = &clang {
                    assert_eq!(actual[name], c[name]);
                }
            }
        }
        assert_eq!(
            objects.keys().copied().collect::<BTreeSet<_>>(),
            actual
                .keys()
                .filter(|n| n.starts_with("_ZTA") || n.starts_with("_ZGR"))
                .map(String::as_str)
                .collect()
        );
        assert_eq!(objects["_ZGR1r_"], BTreeSet::from(["r"]));
        assert_eq!(objects["_ZGR2rtIiE_"].len(), 1);
        assert_eq!(objects["_ZTAXtl1PLi1EEE"].len(), 3, "{objects:?}");
        assert_eq!(objects["_ZTAXtl1PLi2EEE"].len(), 2, "{objects:?}");
        assert!(!names(row(&tu, "private_temp")).iter().any(|s| s.starts_with("_ZGR")));
    }
}

fn check_instantiations(tu: &TuLinkage) {
    for (name, state) in [
        ("_Z6squareIiET_S0_", Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration)),
        ("_Z6squareIlET_S0_", Emission::Always(Always::WeakOdr)),
        ("_Z6squareIdET_S0_", Emission::OnUse(OnUse::ImplicitInstantiation)),
    ] {
        assert!(
            tu.entities.iter().any(|e| e.emission == state && names(e).contains(name)),
            "{name}"
        );
    }
}

/// WP-5357, [temp.inst], [temp.constr.decl] and Itanium ABI §5.1.
/// The unsatisfied member still has a candidate name. Only the called
/// constrained members and function specializations occur in the object.
#[test]
fn expression_dependent_signatures_match_objects() {
    let dir = scratch::scratch("dependent-signatures");
    let path = dir.join("fixture.cpp");
    let obj = dir.join("fixture.o");
    std::fs::write(&path, include_str!("linkage_attribution/signatures.cpp")).unwrap();
    for compat in [19, 22] {
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        run(Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["-std=c++20", "-O0", "-c"])
            .arg(format!("-fclang-compat={compat}"))
            .arg(&path)
            .arg("-o")
            .arg(&obj));
        let actual = nm(&obj);
        let clang = format!("clang++-{compat}");
        let reference = Command::new(&clang).arg("--version").output().ok().map(|_| {
            run(Command::new(&clang)
                .args(["-std=c++20", "-O0", "-c"])
                .arg(&path)
                .arg("-o")
                .arg(&obj));
            nm(&obj)
        });
        let mut checked = 0;
        for e in &tu.entities {
            let name = e.qualified_name.as_ref();
            if !matches!(name, "construct" | "eq") && !name.ends_with(">::f") {
                continue;
            }
            assert!(e.key.is_some(), "{name}");
            let syms = e.symbols.as_ref().unwrap();
            assert_eq!(syms.len(), 1);
            let symbol = syms[0].name.as_ref();
            let expected = if name == "W<int>::f" { None } else { Some(&'W') };
            assert_eq!(actual.get(symbol), expected, "{name}: {symbol}");
            if let Some(external) = &reference {
                assert_eq!(external.get(symbol), expected, "{name}: {symbol}");
            }
            checked += 1;
        }
        assert_eq!(checked, 5);
    }
}
