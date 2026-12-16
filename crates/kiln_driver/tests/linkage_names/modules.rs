//! ABI module ownership across interface and importer syntax sessions.
use super::{
    Command, Elsewhere, Emission, Path, TuLinkage, V, linkage_names, names, nm, parse, row, run,
    scratch,
};
use kiln_driver::{LinkageKind, linkage_names::Always};

fn module_objects(dir: &Path, compat: u32, clang: bool) -> Option<char> {
    let compiler =
        if clang { format!("clang++-{compat}") } else { env!("CARGO_BIN_EXE_kiln").to_owned() };
    let invoke = |args: &[&str]| {
        let mut cmd = Command::new(&compiler);
        if !clang {
            cmd.arg(format!("-fclang-compat={compat}"));
        }
        run(cmd.current_dir(dir).arg("-std=c++20").args(args));
    };
    invoke(&["--precompile", "m.cppm", "-o", "m.pcm"]);
    invoke(&["-c", "m.cppm", "-o", "m.o"]);
    invoke(&["-c", "client.cpp", "-fprebuilt-module-path=.", "-o", "client.o"]);
    assert_eq!(nm(&dir.join("m.o"))["_ZGIW1m"], 'T');
    nm(&dir.join("client.o")).get("_ZGIW1m").copied()
}

fn check_units(module: &TuLinkage, client: &TuLinkage) {
    let unit = row(module, "m");
    let imported = row(client, "m");
    assert_eq!(unit.kind, LinkageKind::ModuleUnit);
    assert_eq!(imported.kind, LinkageKind::ModuleUnit);
    assert_eq!(unit.module.as_deref(), Some("m"));
    assert_eq!(imported.module, unit.module);
    assert_eq!(unit.key, imported.key);
    assert!(unit.key.is_some());
    assert_eq!(imported.provider_unit, unit.provider_unit);
    assert_eq!(unit.provider_unit.as_deref(), Some("m"));
    for (owner, expected) in [
        (unit, Emission::Always(Always::Strong)),
        (imported, Emission::Elsewhere(Elsewhere::ImportedModuleUnit)),
    ] {
        let names = owner.symbols.as_deref().unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].variant, V::ModuleInitializer);
        assert_eq!(names[0].provider_kind, Some(kiln_driver::ProviderKind::Definition));
        assert_eq!(names[0].provider_unit, owner.provider_unit);
        assert_eq!(names[0].defined_here, owner.defined_here);
        assert_eq!(names[0].name.as_ref(), "_ZGIW1m");
        assert_eq!(names[0].emission, expected);
        assert_eq!(owner.emission, expected);
    }
    for symbol in ["_ZW1m5twiceIiET_S1_", "_ZNW1m1MC1Ev", "_ZNW1m1MC2Ev"] {
        let e = client
            .entities
            .iter()
            .find(|e| e.symbols.as_ref().is_ok_and(|_| names(e).contains(symbol)))
            .unwrap_or_else(|| panic!("missing {symbol} in {client:?}"));
        assert_eq!(e.module.as_deref(), Some("m"), "{e:?}");
        assert_ne!(unit.key, e.key);
    }
    assert_eq!(row(client, "user").module, None);
}

#[test]
fn named_module_owner_is_not_the_importer() {
    let dir = scratch::scratch("abi-owner");
    let interface = dir.join("m.cppm");
    let client_path = dir.join("client.cpp");
    std::fs::write(
        &interface,
        "export module m;\nexport int provide(){return 42;}\nexport int state=1;\nexport template<class T> T twice(T t){return t+t;}\nexport struct M{ virtual int v(){return 2;} };\n",
    ).unwrap();
    std::fs::write(
        &client_path,
        "import m;\nint user(){M x;return provide()+state+twice(3)+x.v();}\n",
    )
    .unwrap();
    for compat in [19, 22] {
        assert_eq!(module_objects(&dir, compat, false), Some('U'));
        let module = parse(&interface, compat, None, &[], |fe| linkage_names(fe, None));
        let arg = format!("-fprebuilt-module-path={}", dir.display());
        let client = parse(&client_path, compat, None, &[arg], |fe| linkage_names(fe, None));
        check_units(&module, &client);
        for (item, spelling) in [("provide", "_ZW1m7providev"), ("state", "_ZW1m5state")] {
            let original = row(&module, item);
            let imported = row(&client, item);
            assert!(original.defined_here);
            assert_eq!(original.module.as_deref(), Some("m"));
            assert_eq!(names(original), std::collections::BTreeSet::from([spelling]));
            assert_eq!(names(imported), names(original));
            assert_eq!(imported.key, original.key);
            assert_eq!(
                imported.emission,
                Emission::Elsewhere(Elsewhere::ImportedModuleUnit),
                "{imported:?}"
            );
            assert!(!imported.defined_here);
            assert_eq!(imported.provider_unit.as_deref(), Some("m"));
        }
        if Command::new(format!("clang++-{compat}")).arg("--version").output().is_ok() {
            assert_eq!(module_objects(&dir, compat, true), Some('U'));
        }
    }
}

#[test]
fn inactive_module_still_has_a_supplied_initializer_declaration() {
    let dir = scratch::scratch("abi-empty-init");
    let client_path = dir.join("client.cpp");
    std::fs::write(dir.join("m.cppm"), "export module m;\nexport int provide(){return 1;}\n")
        .unwrap();
    std::fs::write(&client_path, "import m;\nint user(){return provide();}\n").unwrap();
    for compat in [19, 22] {
        assert_eq!(module_objects(&dir, compat, false), None);
        let arg = format!("-fprebuilt-module-path={}", dir.display());
        let client = parse(&client_path, compat, None, &[arg], |fe| linkage_names(fe, None));
        let imported = row(&client, "m");
        assert_eq!(imported.emission, Emission::Elsewhere(Elsewhere::ImportedModuleUnit));
        assert_eq!(names(imported), std::collections::BTreeSet::from(["_ZGIW1m"]));
        if Command::new(format!("clang++-{compat}")).arg("--version").output().is_ok() {
            assert_eq!(module_objects(&dir, compat, true), None);
        }
    }
}
