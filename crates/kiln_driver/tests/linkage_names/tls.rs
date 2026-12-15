//! Distinguish conditional entry points from retained TLS storage. nm
//! alone cannot distinguish `weak_odr` and `linkonce_odr` wrappers.
use super::{
    Always, Command, Elsewhere, Emission, OnUse, Path, TuLinkage, V, linkage_names, nm, parse, row,
    run, scratch,
};
use kiln_driver::ProviderKind;
use std::collections::BTreeMap;

const TLS: &str = r"
int g();
struct NT { NT(); ~NT(); int v; };
inline thread_local NT uint_nt;
struct S { static inline thread_local int usit = g(); };
template<class T> thread_local T ttu = T(g());
inline int touch(){ return ttu<long>; }
inline thread_local int it = g();
inline thread_local int ic = 5;
extern thread_local int foreign;
extern thread_local constinit int known;
thread_local int strong = g();
thread_local int fixed = 5;
";

fn object_and_ir(path: &Path, compat: u32, clang: bool) -> (BTreeMap<String, char>, String) {
    let compiler =
        if clang { format!("clang++-{compat}") } else { env!("CARGO_BIN_EXE_kiln").to_owned() };
    let build = |args: &[&str], out: &Path| {
        let mut cmd = Command::new(&compiler);
        if !clang {
            cmd.arg(format!("-fclang-compat={compat}"));
        }
        run(cmd.arg("-std=c++20").args(args).arg(path).arg("-o").arg(out));
    };
    let obj = path.with_extension("o");
    let ir = path.with_extension("ll");
    build(&["-c"], &obj);
    build(&["-S", "-emit-llvm"], &ir);
    (nm(&obj), std::fs::read_to_string(ir).unwrap())
}

fn state(tu: &TuLinkage, name: &str, kind: V) -> Emission {
    let s = tu
        .entities
        .iter()
        .filter_map(|e| e.symbols.as_ref().ok())
        .flat_map(|xs| xs.iter())
        .find(|s| s.name.as_ref() == name)
        .unwrap_or_else(|| panic!("missing {name}: {tu:?}"));
    assert_eq!(s.variant, kind);
    s.emission
}

fn wrapper(ir: &str, name: &str, linkage: &str) {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(&format!("@{name}(")))
        .unwrap_or_else(|| panic!("missing {name}"));
    assert!(line.split_whitespace().any(|token| token == linkage), "{line}");
}

fn check_conditional(tu: &TuLinkage, actual: &BTreeMap<String, char>, ir: &str, used: bool) {
    for (suffix, inst) in
        [("7uint_nt", false), ("N1S4usitE", false), ("3ttuIlE", true), ("2it", false)]
    {
        let init = format!("_ZTH{suffix}");
        let wrap = format!("_ZTW{suffix}");
        let guard = format!("_ZGV{suffix}");
        let alias_kind = if inst { OnUse::ImplicitInstantiation } else { OnUse::Inline };
        assert_eq!(state(tu, &init, V::TlsInit), Emission::OnUse(alias_kind));
        assert_eq!(state(tu, &wrap, V::TlsWrapper), Emission::OnUse(OnUse::WeakOdr));
        assert_eq!(state(tu, &guard, V::Guard), Emission::Always(Always::Retained));
        assert!(actual.contains_key(&guard), "{guard}");
        assert_eq!(actual.contains_key(&init), used, "{init}");
        assert_eq!(actual.contains_key(&wrap), used, "{wrap}");
        if used {
            wrapper(ir, &wrap, "weak_odr");
            assert!(ir.contains(&format!("@{init} = linkonce_odr")));
        }
    }
    assert_eq!(state(tu, "_ZTW7foreign", V::TlsWrapper), Emission::OnUse(OnUse::Inline));
    assert_eq!(state(tu, "_ZTH7foreign", V::TlsInit), Emission::Elsewhere(Elsewhere::NoDefinition));
    if used {
        wrapper(ir, "_ZTW7foreign", "linkonce_odr");
    }
    for name in ["_ZTW6strong", "_ZTW5fixed"] {
        assert_eq!(state(tu, name, V::TlsWrapper), Emission::Always(Always::WeakOdr));
        wrapper(ir, name, "weak_odr");
    }
    for name in ["ic", "known"] {
        assert_eq!(row(tu, name).symbols.as_deref().unwrap().len(), 1);
    }
    for name in ["_ZTW2ic", "_ZTH2ic", "_ZTW5known", "_ZTH5known", "_ZTH5fixed"] {
        assert!(!actual.contains_key(name), "{name}");
    }
}

#[test]
fn retained_tls_storage_does_not_force_wrappers_or_aliases() {
    let dir = scratch::scratch("tls-emission");
    let path = dir.join("tls.cpp");
    for used in [false, true] {
        let body =
            if used { "uint_nt.v + S::usit + touch() + it + ic + foreign + known" } else { "0" };
        std::fs::write(&path, format!("{TLS}\nint use(){{return {body};}}\n")).unwrap();
        for compat in [19, 22] {
            let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
            let (actual, ir) = object_and_ir(&path, compat, false);
            check_conditional(&tu, &actual, &ir, used);
            if Command::new(format!("clang++-{compat}")).arg("--version").output().is_ok() {
                let (external, ir) = object_and_ir(&path, compat, true);
                check_conditional(&tu, &external, &ir, used);
            }
        }
    }
}

const INTERFACE: &str = r"export module m;
int g();
export inline int miv=g();
export inline int extra=g();
export struct C { static inline int sm=g(); static inline const int& sr=g(); };
export inline const int& mir=g();
export inline int fixed=42;
export int plain=g();
export thread_local int tls=g();
export inline thread_local int itls=g();
";

fn imported_storage(tu: &TuLinkage, object: &BTreeMap<String, char>) {
    for (qual, name, temporary) in [
        ("miv", "W1m3miv", false),
        // Kiln retains this unused dynamic initializer in the importer.
        ("extra", "W1m5extra", false),
        ("C::sm", "NW1m1C2smE", false),
        ("mir", "W1m3mir", true),
        ("C::sr", "NW1m1C2srE", true),
        ("itls", "W1m4itls", false),
    ] {
        let e = row(tu, qual);
        assert_eq!(e.module.as_deref(), Some("m"));
        assert_eq!(e.emission, Emission::Always(Always::Retained), "{e:?}");
        assert!(e.defined_here, "{e:?}");
        assert_eq!(e.provider_unit, tu.main_file);
        let mut symbols =
            vec![(format!("_Z{name}"), V::Ordinary), (format!("_ZGV{name}"), V::Guard)];
        if temporary {
            symbols.push((format!("_ZGR{name}_"), V::ReferenceTemporary));
        }
        for (n, v) in symbols {
            assert!(object.contains_key(&n), "{n}");
            assert_eq!(state(tu, &n, v), e.emission);
        }
    }
}

#[test]
fn imported_inline_storage_uses_the_importers_comdat() {
    let dir = scratch::scratch("imported-storage");
    let interface = dir.join("m.cppm");
    let client = dir.join("client.cpp");
    std::fs::write(&interface, INTERFACE).unwrap();
    std::fs::write(
        &client,
        "import m;\nint user(){return miv+C::sm+C::sr+mir+fixed+plain+tls+itls;}\n",
    )
    .unwrap();
    for compat in [19, 22] {
        let build = |args: &[&str]| {
            run(Command::new(env!("CARGO_BIN_EXE_kiln"))
                .current_dir(&dir)
                .arg("-std=c++20")
                .arg(format!("-fclang-compat={compat}"))
                .args(args));
        };
        build(&["--precompile", "m.cppm", "-o", "m.pcm"]);
        build(&["-fprebuilt-module-path=.", "-c", "client.cpp", "-o", "client.o"]);
        build(&["-fprebuilt-module-path=.", "-S", "-emit-llvm", "client.cpp", "-o", "client.ll"]);
        let object = nm(&dir.join("client.o"));
        let ir = std::fs::read_to_string(dir.join("client.ll")).unwrap();
        let arg = format!("-fprebuilt-module-path={}", dir.display());
        let tu = parse(&client, compat, None, &[arg], |fe| linkage_names(fe, None));
        let module = parse(&interface, compat, None, &[], |fe| linkage_names(fe, None));
        imported_storage(&tu, &object);
        for name in ["miv", "extra", "C::sm", "mir", "C::sr", "itls", "fixed"] {
            let local = row(&tu, name);
            let original = row(&module, name);
            assert_eq!(local.key, original.key, "{name}");
            // The same inline names are provided independently in both units.
            let mut expected = original.symbols.as_ref().unwrap().clone();
            let imported = local.symbols.as_ref().unwrap();
            for (s, copy) in expected.iter_mut().zip(imported.iter()) {
                // The BMI was built with the relative spelling m.cppm.
                let site = s.provider.as_mut().unwrap();
                let file = &copy.provider.as_ref().unwrap().file;
                assert_eq!(dir.join(file.as_ref()), Path::new(site.file.as_ref()));
                site.file.clone_from(file);
                assert_eq!(s.provider_kind, Some(ProviderKind::Pattern));
                assert_eq!(s.provider_unit, module.main_file);
                s.provider_unit.clone_from(&tu.main_file);
            }
            assert_eq!(imported, &expected, "{name}");
        }
        assert_eq!(row(&tu, "fixed").emission, Emission::OnUse(OnUse::Inline));
        for name in ["plain", "tls"] {
            let e = row(&tu, name);
            assert_eq!(e.emission, Emission::Elsewhere(Elsewhere::ImportedModuleUnit));
            assert!(!e.defined_here);
            assert_eq!(e.provider_unit.as_deref(), Some("m"));
        }
        for s in row(&tu, "tls").symbols.as_deref().unwrap() {
            if s.variant == V::TlsWrapper {
                assert_eq!(s.provider_kind, Some(ProviderKind::Pattern));
                assert_eq!(s.provider_unit, tu.main_file);
                assert!(s.defined_here);
            } else {
                assert_eq!(s.provider_kind, Some(ProviderKind::Definition));
                assert_eq!(s.provider_unit.as_deref(), Some("m"));
                assert!(!s.defined_here);
            }
        }
        assert_eq!(state(&tu, "_ZTWW1m3tls", V::TlsWrapper), Emission::OnUse(OnUse::Inline));
        assert_eq!(
            state(&tu, "_ZTHW1m3tls", V::TlsInit),
            Emission::Elsewhere(Elsewhere::ImportedModuleUnit)
        );
        assert_eq!(state(&tu, "_ZTWW1m4itls", V::TlsWrapper), Emission::OnUse(OnUse::WeakOdr));
        assert_eq!(state(&tu, "_ZTHW1m4itls", V::TlsInit), Emission::OnUse(OnUse::Inline));
        wrapper(&ir, "_ZTWW1m3tls", "linkonce_odr");
        wrapper(&ir, "_ZTWW1m4itls", "weak_odr");
    }
}

#[test]
fn explicit_instantiation_provider_and_extern_template_client() {
    let dir = scratch::scratch("tls-template");
    let path = dir.join("inst.cpp");
    std::fs::write(
        &path,
        r"
int g();
template<class T> thread_local T a = g();
template<class T> inline thread_local T b = g();
extern template thread_local int a<int>;
template thread_local long b<long>;
int use(){return a<int> + a<short> + b<short> + b<long>;}
",
    )
    .unwrap();
    for compat in [19, 22] {
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        let (_, ir) = object_and_ir(&path, compat, false);
        for (suffix, wrapper_kind, alias_kind) in [
            (
                "1aIiE",
                Emission::OnUse(OnUse::Inline),
                Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration),
            ),
            (
                "1aIsE",
                Emission::OnUse(OnUse::WeakOdr),
                Emission::OnUse(OnUse::ImplicitInstantiation),
            ),
            (
                "1bIsE",
                Emission::OnUse(OnUse::WeakOdr),
                Emission::OnUse(OnUse::ImplicitInstantiation),
            ),
            ("1bIlE", Emission::Always(Always::WeakOdr), Emission::Always(Always::WeakOdr)),
        ] {
            let wrap = format!("_ZTW{suffix}");
            let init = format!("_ZTH{suffix}");
            assert_eq!(state(&tu, &wrap, V::TlsWrapper), wrapper_kind);
            assert_eq!(state(&tu, &init, V::TlsInit), alias_kind);
            let external = matches!(alias_kind, Emission::Elsewhere(_));
            wrapper(&ir, &wrap, if external { "linkonce_odr" } else { "weak_odr" });
            if external {
                assert!(ir.contains(&format!("declare extern_weak void @{init}(")));
            } else {
                let linkage = if matches!(alias_kind, Emission::Always(_)) {
                    "weak_odr"
                } else {
                    "linkonce_odr"
                };
                assert!(ir.contains(&format!("@{init} = {linkage}")));
            }
        }
    }
}

#[test]
fn pending_folds_and_extern_constinit_destruction() {
    let dir = scratch::scratch("tls-edges");
    let path = dir.join("edge.cpp");
    std::fs::write(
        &path,
        r"
int g();
template<class T> thread_local T held = T{3};
template<class T> inline thread_local T extra = T{4};
template<class T> inline thread_local constinit T known = T{5};
struct D { int x; ~D(); };
extern thread_local constinit D need_dtor;
thread_local __attribute__((weak)) int w = 3;
inline thread_local __attribute__((weak)) int w2 = 3;
thread_local int provide = g();
int use(){return held<int> + extra<short> + known<int> + need_dtor.x + w + w2 + provide;}
",
    )
    .unwrap();
    for compat in [19, 22] {
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        let (obj, ir) = object_and_ir(&path, compat, false);
        for suffix in ["4heldIiE", "5extraIsE"] {
            let wrap = format!("_ZTW{suffix}");
            let init = format!("_ZTH{suffix}");
            wrapper(&ir, &wrap, "weak_odr");
            assert_eq!(state(&tu, &wrap, V::TlsWrapper), Emission::OnUse(OnUse::WeakOdr));
            assert!(!obj.contains_key(&init));
            assert!(
                !tu.entities
                    .iter()
                    .filter_map(|e| e.symbols.as_ref().ok())
                    .flatten()
                    .any(|s| s.name.as_ref() == init)
            );
        }
        assert!(!obj.contains_key("_ZTW5knownIiE"));
        wrapper(&ir, "_ZTW9need_dtor", "linkonce_odr");
        assert_eq!(state(&tu, "_ZTW9need_dtor", V::TlsWrapper), Emission::OnUse(OnUse::Inline));
        assert_eq!(
            state(&tu, "_ZTH9need_dtor", V::TlsInit),
            Emission::Elsewhere(Elsewhere::NoDefinition)
        );
        for (var, alias) in [("w", "_ZTH1w"), ("w2", "_ZTH2w2")] {
            assert!(obj.contains_key(alias));
            assert_eq!(row(&tu, var).symbols, Err(kiln_driver::LinkageUnknown::Initialization));
        }
    }
}
