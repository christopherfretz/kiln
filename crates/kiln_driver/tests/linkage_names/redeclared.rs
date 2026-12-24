//! WP-5913. A block-scope declaration in a template redeclares a function
//! of the enclosing namespace ([basic.link]/6). The function keeps the
//! symbol its definition has, whichever declaration comes first and
//! whichever unit holds it.
use super::{Command, Emission, Path, TuLinkage, linkage_names, names, nm, parse, run, scratch};
use kiln_driver::linkage_names::{Always, Elsewhere, OnUse};
use std::collections::BTreeSet;

const BEFORE: &str = "int h(); inline int i(); int none(); int over();\n";
const TEMPLATES: &str = "\
template <class T> int t() { int h(), i(), none(); return h() + i() + none(); }
template <class T> struct A { int m() { int h(); return h(); } };
template <class T> int never() {
  if constexpr (sizeof(T) == 999) { int h(); return h(); }
  return 0;
}
int use() { return t<long>() + A<int>().m() + never<int>(); }
";
/// Not in a module: a unit with these writes no declaration image.
/// `over(T)` is another function than `over()`.
const NO_IMAGE: &str = "template <class T> struct B { friend int h(); }; B<int> b;\n\
                        template <class T> int o() { int over(T); return over(T()); }\n\
                        int use_overload() { return o<long>(); }\n\
                        int lambda() { return [](auto) { int h(); return h(); }(1); }\n";
const DEFINITIONS: &str = "int h() { return 1; } inline int i() { return 2; }\n\
                           int over() { return 3; } int k() { return i() + none(); }\n";
const TARGETS: [&str; 2] = ["x86_64-linux-gnu", "aarch64-linux-gnu"];

fn kiln(dir: &Path, args: &[String]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln")).current_dir(dir).args(args).output();
    let out = out.unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{args:?}: {err}");
    err
}

/// The query's answers for the unit's functions against its object.
fn check(tu: &TuLinkage, obj: &Path, defined_here: bool, overload: bool, what: &str) {
    let symbols = nm(obj);
    let answer = |sym: &str| {
        let mut found = tu
            .entities
            .iter()
            .filter(|e| e.symbols.as_ref().is_ok_and(|_| names(e) == BTreeSet::from([sym])));
        let e = found.next().unwrap_or_else(|| panic!("{what}: no entry for {sym}"));
        assert!(found.next().is_none(), "{what}: two entries for {sym}");
        assert_eq!(e.symbols.as_deref().unwrap()[0].emission, e.emission, "{what}: {sym}");
        (e.emission, e.defined_here)
    };
    let module = Emission::Elsewhere(Elsewhere::ImportedModuleUnit);
    let none = Emission::Elsewhere(Elsewhere::NoDefinition);
    let strong =
        if defined_here { (Emission::Always(Always::Strong), true) } else { (module, false) };
    assert_eq!(answer("_Z1hv"), strong, "{what}");
    assert_eq!(answer("_Z4overv"), strong, "{what}");
    assert_eq!(answer("_Z4nonev"), (none, false), "{what}");
    if overload {
        assert_eq!(answer("_Z4overl"), (none, false), "{what}: the overload is another function");
        assert_eq!(symbols["_Z4overl"], 'U', "{what}");
    }
    assert_eq!(answer("_Z1iv").0, Emission::OnUse(OnUse::Inline), "{what}");
    let letter = if defined_here { 'T' } else { 'U' };
    assert_eq!(symbols["_Z1hv"], letter, "{what}");
    assert_eq!(symbols["_Z4nonev"], 'U', "{what}");
    assert!(matches!(symbols["_Z1iv"], 'W' | 'w'), "{what}");
    if defined_here {
        assert_eq!(symbols["_Z4overv"], 'T', "{what}");
    }
}

#[test]
fn a_function_redeclared_in_a_template_is_defined_here() {
    let dir = scratch::scratch("abi-redeclared");
    let path = dir.join("t.cpp");
    let obj = dir.join("t.o");
    for text in [
        format!("{BEFORE}{TEMPLATES}{NO_IMAGE}{DEFINITIONS}"),
        format!("{BEFORE}{DEFINITIONS}{TEMPLATES}{NO_IMAGE}"),
    ] {
        std::fs::write(&path, &text).unwrap();
        for compat in [19, 22] {
            for target in TARGETS {
                let target = format!("--target={target}");
                run(Command::new(env!("CARGO_BIN_EXE_kiln"))
                    .args(["-w", "-std=c++20", "-c", &target])
                    .arg(format!("-fclang-compat={compat}"))
                    .arg(&path)
                    .arg("-o")
                    .arg(&obj));
                let what = format!("{target} at {compat}:\n{text}");
                let tu = parse(&path, compat, None, &["-w".into(), target], |fe| {
                    linkage_names(fe, None)
                });
                check(&tu, &obj, true, true, &what);
            }
        }
    }
}

/// The declaration, the templates or the definition in an imported module,
/// through its declaration image and through a replay of its text.
#[test]
fn a_function_redeclared_across_a_module_boundary() {
    let dir = scratch::scratch("abi-redeclared-module");
    let client = dir.join("client.cpp");
    for (module, importer, defined_here) in [
        (BEFORE.to_owned(), format!("{TEMPLATES}{DEFINITIONS}"), true),
        (BEFORE.to_owned(), format!("{DEFINITIONS}{TEMPLATES}"), true),
        (format!("{BEFORE}{TEMPLATES}"), DEFINITIONS.to_owned(), true),
        (format!("{BEFORE}{DEFINITIONS}"), TEMPLATES.to_owned(), false),
    ] {
        let interface = format!("export module m;\nexport extern \"C++\" {{\n{module}}}\n");
        std::fs::write(dir.join("m.cppm"), interface).unwrap();
        std::fs::write(&client, format!("import m;\n{importer}")).unwrap();
        for compat in [19, 22] {
            for target in TARGETS {
                for image in [true, false] {
                    let mut args: Vec<String> = ["-w", "-std=c++20", "-v"].map(Into::into).into();
                    args.push(format!("--target={target}"));
                    let on = ["-fkiln-bmi-image", "-fkiln-bmi-kind=2"];
                    let off = ["-fno-kiln-bmi-image"];
                    args.extend(if image { &on[..] } else { &off[..] }.iter().map(|a| (*a).into()));
                    let level = format!("-fclang-compat={compat}");
                    let with = |more: &[&str]| -> Vec<String> {
                        let more = more.iter().map(|a| (*a).to_owned());
                        args.iter().cloned().chain([level.clone()]).chain(more).collect()
                    };
                    kiln(&dir, &with(&["--precompile", "m.cppm", "-o", "m.pcm"]));
                    let import = format!("-fmodule-file=m={}", dir.join("m.pcm").display());
                    let v = kiln(&dir, &with(&[&import, "-c", "client.cpp", "-o", "client.o"]));
                    let what =
                        format!("image {image}, {target} at {compat}:\n{module}--\n{importer}");
                    assert_eq!(
                        v.contains("note: imported 'm' from its declaration image"),
                        image,
                        "{what}\n{v}"
                    );
                    let more: Vec<String> = args.iter().cloned().chain([import]).collect();
                    let tu = parse(&client, compat, None, &more, |fe| linkage_names(fe, None));
                    check(&tu, &dir.join("client.o"), defined_here, false, &what);
                }
            }
        }
    }
}
