#!/usr/bin/env python3
"""steps.py <tree> <image number>: identity line and image step of WP-5606, their refusal tests, texts."""
import sys
T,N=sys.argv[1]+'/',sys.argv[2]
def ed(p,*subs):
    s=open(T+p).read()
    for a,b in subs:
        assert s.count(a)==1,(p,s.count(a),a[:80]); s=s.replace(a,b)
    open(T+p,'w').write(s)
A='const STATIC_INIT_VERDICTS_POLICY: &str = "1";\n'
ed('crates/kiln_driver/src/pch_snapshot.rs',
 (A,A+'''
/// The producer decided whether the initializer of an automatic `const`
/// variable or reference is constant at its declaration (WP-5606).
const LOCAL_INIT_VERDICTS: &str = "automatic variable verdicts";
const LOCAL_INIT_VERDICTS_POLICY: &str = "1";
'''),
 ('        add(STATIC_INIT_VERDICTS, STATIC_INIT_VERDICTS_POLICY.to_owned());\n','        add(STATIC_INIT_VERDICTS, STATIC_INIT_VERDICTS_POLICY.to_owned());\n        add(LOCAL_INIT_VERDICTS, LOCAL_INIT_VERDICTS_POLICY.to_owned());\n'),
 ('''                "static initialization verdicts differ",
            ),
''','''                "static initialization verdicts differ",
            ),
            (
                LOCAL_INIT_VERDICTS,
                LOCAL_INIT_VERDICTS_POLICY,
                "automatic variable verdicts differ",
            ),
'''),
 ('''            Some("static initialization verdicts differ"),
        );
    }
''','''            Some("static initialization verdicts differ"),
        );
    }

    /// WP-5606: so has one of a compiler that left the initializers of
    /// automatic variables to the end of the unit.
    #[test]
    fn local_init_verdicts_policy_refuses_old_snapshot() {
        let std = crate::toolchain::LangStd::parse("c++20").unwrap();
        let mut current = id(BASE);
        assert_eq!(cxx_policy_difference(&current, std), None);
        current.retain(|(name, _)| name != LOCAL_INIT_VERDICTS);
        assert_eq!(
            cxx_policy_difference(&current, std),
            Some("automatic variable verdicts differ"),
        );
    }
'''))
M='    /// WP-4670 PR4 (L2): snapshots from older attempt-evidence policies\n'
ed('crates/kiln_driver/tests/pch_snapshot.rs',(M,'''    /// WP-5606: a snapshot written before automatic variables got their
    /// verdict at the declaration holds none for those of its functions, which
    /// would take the value of the end of the unit: it is refused.
    #[test]
    fn old_local_init_verdicts_replay() {
        let d = scratch("old-local-init-verdicts");
        std::fs::write(
            d.join("h.h"),
            "constexpr int f(int);\\n\\
             inline int g() { const int v = f(0); return v; }\\n\\
             constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }\\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "int main() { return g(); }\\n").unwrap();
        ok(&d, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old = |policy| with_identity_component(&pch, "automatic variable verdicts", policy);
        for (bytes, why) in [
            (&pch, USED),
            (&old(None), "not used: automatic variable verdicts differ"),
            (&old(Some("0")), "not used: automatic variable verdicts differ"),
        ] {
            std::fs::write(d.join("h.pch"), bytes).unwrap();
            for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
                let args = ["-std=c++20", "-v", "-include-pch", "h.pch", "t.cpp", "-o", "a.exe"];
                assert_eq!(note(&ok(&d, &[&args[..], flags].concat())), why);
                let code = Command::new(d.join("a.exe")).status().unwrap().code();
                assert_eq!(code, Some(55), "{why} {flags:?}");
            }
        }
    }

'''+M))
ed('crates/kiln_sema/src/bmi_image.rs',('pub const IMAGE_VERSION: u32 = 234;',f'''/// Version {N} (WP-5606) has the same layout; the automatic `const` variables
/// and references of inline functions hold the verdict taken at their
/// declaration (`VarData.eval`). An older image leaves them undecided, and an
/// importer would give them a value that needs a later definition.
pub const IMAGE_VERSION: u32 = {N};'''))
L='crates/kiln_driver/tests/late_definition_locals.rs'
ed(L,
 ('''        let link = ["-std=c++20", "-fmodule-file=m=m.pcm", "main.cpp", "m.o", "-o", "a.exe"];
        ok(&d, &link);
        let code = Command::new(d.join("a.exe")).status().unwrap().code();
        assert_eq!(code, Some(0), "{image:?}");
''','''        let link = ["-std=c++20", "-v", "-fmodule-file=m=m.pcm", "main.cpp", "m.o", "-o", "a.exe"];
        let (_, err) = ok(&d, &[&link[..], image].concat());
        assert_eq!(err.contains(FROM_IMAGE), !image.is_empty(), "{image:?}:\\n{err}");
        let code = Command::new(d.join("a.exe")).status().unwrap().code();
        // An image does not carry the instantiation `t<int>` made in the module:
        // the importer instantiates it with `f` defined and gets 30, for a
        // `static` variable too. Clang gives 55.
        assert_eq!(code, Some(i32::from(!image.is_empty())), "{image:?}");
'''),
 ('''/// So does a module: its functions''','''/// The `-v` note of an importer that read the declaration image.
const FROM_IMAGE: &str = "imported 'm' from its declaration image";

/// So does a module: its functions'''),
 ('''/// `-O0` in the importer and through the header: they fold a failed
/// initializer again there, so that it is 30 (spec/ast.md §9.2). At `-O2`
/// every compiler's optimizer knows `v`.
''','''/// `-O0` in the importer and through the header: they fold a failed
/// initializer again there, so that it is 30 (spec/ast.md §9.2), and so does
/// kiln for a function of a declaration image. At `-O2` every compiler's
/// optimizer knows `v`. `t<int>`, instantiated in the module, is not in an
/// image: the importer's own instantiation gives 30.
'''),
 ('''                let run = |how: &str, args: &[&str]| {
                    ok(&d, &[&flags[..], &["-o", "a.exe"], args].concat());
''','''                let run = |how: &str, args: &[&str]| {
                    let (_, err) = ok(&d, &[&flags[..], &["-v", "-o", "a.exe"], args].concat());
                    let image = how == "image";
                    assert_eq!(err.contains(FROM_IMAGE), image, "{how}:\\n{err}");
'''),
 ('''                    let bcp = if o == "-O0" { 55 } else { 30 };
                    let want = format!("55 55 55 {bcp} 55 30");
''','''                    let bcp = if o == "-O0" && !image { 55 } else { 30 };
                    let t_int = if image { 30 } else { 55 };
                    let want = format!("55 55 55 {bcp} {t_int} 30");
'''),
 ('''                for image in [&[][..], &["-fkiln-bmi-image"]] {
                    let pcm = ["--precompile", "m.cppm", "-o", "m.pcm"];
                    ok(&d, &[&flags[..], &pcm, image].concat());
                    run("importer", &["-fmodule-file=m=m.pcm", "main.cpp", "m.o"]);
                }
''','''                for (how, image) in [("importer", &[][..]), ("image", &["-fkiln-bmi-image"])] {
                    let pcm = ["--precompile", "m.cppm", "-o", "m.pcm"];
                    ok(&d, &[&flags[..], &pcm, image].concat());
                    let args = ["-fmodule-file=m=m.pcm", "main.cpp", "m.o"];
                    run(how, &[&args[..], image].concat());
                }
'''))
s=open(T+L).read(); a='/// An evaluation that a host call or a limit ends gives no verdict'
assert s.count(a)==1
s=s.replace(a,f'''/// A module file whose declaration image has version 234, the last one before
/// automatic variables got their verdict at the declaration: `g` of such an
/// image would give 30, so an importer refuses it and replays the source the
/// file holds. The number is written out so that the test fails if the version
/// goes back.
#[test]
fn an_image_from_before_the_verdict_is_refused() {{
    use kiln_pp::bmi;
    let d = scratch("old_image");
    let unit = "export module m;\\nconstexpr int f(int);\\n\\
        export inline int g() {{ const int v = f(0); return v; }}\\n\\
        constexpr int f(int) {{ return __builtin_is_constant_evaluated() ? 30 : 55; }}\\n";
    std::fs::write(d.join("m.cppm"), unit).unwrap();
    std::fs::write(d.join("main.cpp"), "import m;\\nint main() {{ return g(); }}\\n").unwrap();
    let image = ["-std=c++20", "-fkiln-bmi-image"];
    ok(&d, &[&image[..], &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
    ok(&d, &["-std=c++20", "-c", "m.cppm", "-o", "m.o"]);
    let pcm = d.join("m.pcm");
    let mut capsule = bmi::read_file(&pcm).unwrap();
    let section = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
    section.bytes[..4].copy_from_slice(&234u32.to_le_bytes());
    let old = bmi::write(&capsule);
    let refused = format!(
        "replayed 'm': its declaration image version is 234, expected {{}}",
        kiln_sema::MODULE_IMAGE_VERSION
    );
    for note in [FROM_IMAGE, refused.as_str()] {{
        let link = ["-v", "-fmodule-file=m=m.pcm", "main.cpp", "m.o", "-o", "a.exe"];
        let (_, err) = ok(&d, &[&image[..], &link].concat());
        assert!(err.contains(note), "{{note}}:\\n{{err}}");
        assert_eq!(Command::new(d.join("a.exe")).status().unwrap().code(), Some(55), "{{note}}");
        std::fs::write(&pcm, &old).unwrap();
    }}
}}

'''+a); open(T+L,'w').write(s)
import re
s=open(T+'spec/pch.md').read()
a="| another or missing static initialization verdict policy in C++ | warning `-Wpch-snapshot-unused` (`static initialization verdicts differ`), replay even with `-fno-validate-pch` |\n"
assert s.count(a)==1
s=s.replace(a,a+"| another or missing automatic variable verdict policy in C++ | warning `-Wpch-snapshot-unused` (`automatic variable verdicts differ`), replay even with `-fno-validate-pch` |\n")
m=re.findall(r"^\| static initialization verdicts \| .*\n",s,re.M); assert len(m)==1
s=s.replace(m[0],m[0]+"| automatic variable verdicts | `1` since WP-5606, present in C++ | whether an automatic `const` integral or enumeration variable, or an automatic reference, of a function in the prefix holds the verdict taken at its declaration (`VarData.eval`, `VarSpec::is_init_final`; spec/ast.md §9.2, §29.8), including when the producer lacks a commit ID |\n")
open(T+'spec/pch.md','w').write(s)
ed('spec/modules.md',('**Versioning and the fingerprint.** Version 234 (WP-5584)',f'''**Versioning and the fingerprint.** Version {N} (WP-5606) has the layout of
version 234; the automatic `const` variables and references of the functions
in an image hold the verdict taken at their declaration (spec/ast.md §29.8).
An older image leaves them undecided, and an importer would give them a value
that needs a definition that comes later in the module. Version 234 (WP-5584)'''))
ed('spec/ast.md',('''images carry the verdict in `VarData.eval` as before; there is no new
field and no format change.
''',f'''images carry the verdict in `VarData.eval` as before; there is no new
field and no layout change. A file written before WP-5606 has no verdict for
an automatic variable, so its snapshot is refused by the `automatic variable
verdicts` component (spec/pch.md) and its image by the version
(`IMAGE_VERSION` {N}, spec/modules.md §11.11); the source is replayed.

An image does not carry an instantiation made in the module. The importer
instantiates the function template itself, with the module's later definitions
visible, so the verdict of a variable in it (automatic or `static`) can be
`Constant` where the module's own instantiation has `NotConstant`. Clang
imports the module's instantiation.
'''),('`a_module_carries_the_verdict`, `an_importer_answers_as_the_text`,\n','`a_module_carries_the_verdict`, `an_importer_answers_as_the_text`,\n`an_image_from_before_the_verdict_is_refused`,\n'))
ed('changelog.d/wp-5606.md',('  narrowing conversion or a lambda without a capture (`spec/ast.md` §9.2).\n',f'''  narrowing conversion or a lambda without a capture (`spec/ast.md` §9.2).
  A precompiled header written before this change is refused and replayed,
  and so is the declaration image of a module file (`IMAGE_VERSION` {N}).
'''))
