//! WP-5909. An unused discardable variable is retained exactly when its
//! initialization may do something, also where only a default member
//! initializer does it: the object, clang's object and the query agree.
use super::*;

const COMMON: &str = "int e(); extern int x; extern volatile int vx;\n\
     struct R { int v; R(int); }; struct RT { int v; template <class T> RT(T); };\n\
     struct RD { int v; RD(int); ~RD(); }; struct P0 { virtual ~P0(); }; struct P1 : P0 {};\n\
     extern P0 &p0; constexpr int c2(int i) { return i + 1; }\n";

/// Declarations, the type and initializer of the variable, and whether
/// clang 19 and 22 emit it unused.
const ROWS: &[(&str, &str, &str, bool)] = &[
    ("struct G { int f = e(); };", "G", "{}", true),
    ("struct G { int k; int f = e(); };", "G", "{3}", true),
    ("struct G { int k; int f = e(); };", "G", "{.k = 3}", true),
    ("struct G { int k; int f = e(); };", "G", "(3)", true),
    ("struct G { int f = e(); };", "G", " = G{}", true),
    ("struct G { int f = e(); };", "const G &", " = G{}", true),
    ("struct G { int f = e(); };", "int", " = G{}.f", true),
    ("struct N { int f = e(); }; struct G { N n[2][2]; };", "G", "{}", true),
    ("struct B { int f = e(); }; struct C : B {}; struct G : C { int g; };", "G", "{}", true),
    ("union G { int f = e(); char c; };", "G", "{}", true),
    ("struct G { union { int f = e(); char c; }; };", "G", "{}", true),
    ("struct N { int f = e(); }; struct G { N n{}; };", "G", "{}", true),
    ("struct G { R f = 1; };", "G", "{}", true),
    ("struct G { RT f = 1; };", "G", "{}", true),
    ("struct G { RD f = 1; };", "G", "{}", true),
    ("template <class T> struct T1 { T f = e(); };", "T1<int>", "{}", true),
    ("struct G { int f = [] { return e(); }(); };", "G", "{}", true),
    ("struct G { int *f = new int; };", "G", "{}", true),
    ("struct G { int f = vx; };", "G", "{}", true),
    ("", "auto", " = [i = e()] { return i; }", true),
    ("", "P1 &", " = dynamic_cast<P1 &>(p0)", true),
    // Nothing to run, or nothing that has an effect.
    ("struct G { int f = 3; };", "G", "{}", false),
    ("struct G { int f = c2(1); };", "G", "{}", false),
    ("struct G { int f = x; };", "G", "{}", false),
    ("", "auto", " = [i = x] { return i; }", false),
    ("", "int", " = _Generic(1, int: x, default: e())", false),
    ("", "int", " = __builtin_choose_expr(1, x, e())", false),
];

#[test]
fn an_unused_variable_is_retained_for_its_default_member_initializers() {
    let dir = scratch::scratch("abi-unused-variables");
    let path = dir.join("a.cpp");
    let obj = dir.join("a.o");
    for &(decls, ty, init, kept) in ROWS {
        for (shape, qualified, name) in [
            (format!("inline {ty} a{init};"), "a", "a"),
            (format!("struct S {{ static inline {ty} a{init}; }};"), "S::a", "_ZN1S1aE"),
        ] {
            if init.starts_with('(') && qualified != "a" {
                continue; // no parenthesized initializer in a class
            }
            let source = format!("{COMMON}{decls}\n{shape}\n");
            std::fs::write(&path, &source).unwrap();
            for compat in [19, 22] {
                run(Command::new(env!("CARGO_BIN_EXE_kiln"))
                    .args(["-std=c++20", "-w", "-c"])
                    .arg(format!("-fclang-compat={compat}"))
                    .arg(&path)
                    .arg("-o")
                    .arg(&obj));
                assert_eq!(nm(&obj).contains_key(name), kept, "kiln at {compat}:\n{source}");
                let clang = format!("clang++-{compat}");
                if Command::new(&clang).arg("--version").output().is_ok() {
                    run(Command::new(&clang)
                        .args(["-std=c++20", "-w", "-c"])
                        .arg(&path)
                        .arg("-o")
                        .arg(&obj));
                    assert_eq!(nm(&obj).contains_key(name), kept, "{clang}:\n{source}");
                }
                let tu =
                    parse(&path, compat, None, &["-w".to_owned()], |fe| linkage_names(fe, None));
                let retained = row(&tu, qualified).emission == Emission::Always(Always::Retained);
                assert_eq!(retained, kept, "query at {compat}:\n{source}");
            }
        }
    }
}

/// A member of a class template instance is defined where a use
/// instantiates its definition, whatever its initializer does.
#[test]
fn an_unused_member_of_a_class_template_instance_is_not_retained() {
    let dir = scratch::scratch("abi-unused-template-members");
    let path = dir.join("a.cpp");
    let obj = dir.join("a.o");
    for init in [
        "[q = G{}] { return 0; }",
        "[q = e()] { return 0; }",
        "[] { return e(); }()",
        "[q = RD(1)] { return 0; }",
        "G{}",
    ] {
        for used in [false, true] {
            // Known gap (WP-6003): a member with a lambda in its initializer
            // that only an unused inline function names is not started.
            if used && init != "G{}" {
                continue;
            }
            let source = format!(
                "{COMMON}struct G {{ int f = e(); }};\n\
                 template <class T> struct S {{ static inline auto a = {init}; }};\n\
                 S<int> s;\n{}",
                if used { "inline auto *use() { return &S<int>::a; }\n" } else { "" }
            );
            std::fs::write(&path, &source).unwrap();
            for compat in [19, 22] {
                let clang = format!("clang++-{compat}");
                let level = format!("-fclang-compat={compat}");
                for (compiler, args) in
                    [(env!("CARGO_BIN_EXE_kiln"), vec![level.as_str()]), (clang.as_str(), vec![])]
                {
                    if Command::new(compiler).arg("--version").output().is_err() {
                        continue;
                    }
                    run(Command::new(compiler)
                        .args(["-std=c++20", "-w", "-c"])
                        .args(args)
                        .arg(&path)
                        .arg("-o")
                        .arg(&obj));
                    assert_eq!(nm(&obj).contains_key("_ZN1SIiE1aE"), used, "{compiler}:\n{source}");
                }
                let tu =
                    parse(&path, compat, None, &["-w".to_owned()], |fe| linkage_names(fe, None));
                let retained = row(&tu, "S<int>::a").emission == Emission::Always(Always::Retained);
                assert_eq!(retained, used, "query at {compat}:\n{source}");
            }
        }
    }
}

/// An instance of a variable template is in its namespace's member list: it is
/// started also where no use hands it over. A thread-local instance has a
/// wrapper only where a use instantiated it or needs another unit's.
#[test]
fn an_unused_instance_of_a_variable_template_is_retained() {
    let dir = scratch::scratch("abi-unused-variable-templates");
    let path = dir.join("a.cpp");
    let obj = dir.join("a.o");
    let source = format!(
        "{COMMON}struct G {{ int f = e(); }};\n\
         template <class T> inline auto call = e();\n\
         template <class T> inline auto capture = [q = G{{}}] {{ return 0; }};\n\
         template <class T> inline RD destroyed(1);\n\
         template <class T> thread_local int named = 1;\n\
         template <class T> thread_local int measured = 1;\n\
         template <class T> extern thread_local int away;\n\
         inline void use() {{\n\
         (void)&call<int>; (void)&capture<int>; (void)&destroyed<int>; (void)&named<int>;\n\
         (void)&away<int>;\n\
         }}\n\
         int size = sizeof(measured<int>);\n"
    );
    std::fs::write(&path, &source).unwrap();
    for compat in [19, 22] {
        let clang = format!("clang++-{compat}");
        let level = format!("-fclang-compat={compat}");
        let tu = parse(&path, compat, None, &["-w".to_owned()], |fe| linkage_names(fe, None));
        for (compiler, args) in
            [(env!("CARGO_BIN_EXE_kiln"), vec![level.as_str()]), (clang.as_str(), vec![])]
        {
            if Command::new(compiler).arg("--version").output().is_err() {
                continue;
            }
            run(Command::new(compiler)
                .args(["-std=c++20", "-w", "-c"])
                .args(args)
                .arg(&path)
                .arg("-o")
                .arg(&obj));
            let object = nm(&obj);
            for (name, kept) in
                [("call", true), ("capture", true), ("destroyed", true), ("named", false)]
            {
                let symbol = format!("_Z{}{name}IiE", name.len());
                assert_eq!(object.contains_key(&symbol), kept, "{compiler}: {symbol}");
                let retained = row(&tu, name).emission == Emission::Always(Always::Retained);
                assert_eq!(retained, kept, "query at {compat}: {symbol}");
            }
        }
        assert!(names(row(&tu, "named")).contains("_ZTW5namedIiE"));
        assert!(names(row(&tu, "away")).contains("_ZTW4awayIiE"));
        assert!(!names(row(&tu, "measured")).contains("_ZTW8measuredIiE"));
    }
}

/// The importer's object against the query for the members of class template
/// instances the module interface has, used in it or not.
#[test]
fn an_importer_retains_the_members_the_interface_instantiated() {
    let dir = scratch::scratch("abi-imported-template-members");
    let interface = dir.join("m.cppm");
    let client = dir.join("client.cpp");
    let obj = dir.join("client.o");
    let lambda = "static inline auto a = [q = G{}] { return 0; };
                  static inline auto b = [] { return e(); }();";
    let plain = "static inline auto a = e(); static inline auto b = e() + 1;";
    for (members, image) in
        [(lambda, false), (plain, false), (plain, true), ("", false), ("", true)]
    {
        let (uses, all) = if members.is_empty() {
            ("", &["h"][..])
        } else {
            ("(void)&U<int>::a; (void)&U<int>::b; ", &["a", "b", "h"][..])
        };
        std::fs::write(
            &interface,
            format!(
                "export module m;\nexport int e();\nexport struct G {{ int f = e(); }};\n\
                 export template <class T> struct S {{ {members} static inline int h = e(); }};\n\
                 export template <class T> struct U {{ {members} static inline int h = e(); }};\n\
                 export S<int> s;\n\
                 export inline int *use() {{ {uses}return &U<int>::h; }}\n"
            ),
        )
        .unwrap();
        for (body, named) in [("", false), ("int *p = &S<int>::h;", true)] {
            std::fs::write(&client, format!("import m;\n{body}\n")).unwrap();
            for compat in [19, 22] {
                let mut flags = vec!["-std=c++20".to_owned(), format!("-fclang-compat={compat}")];
                flags.extend(image.then(|| "-fkiln-bmi-image".to_owned()));
                let kiln = |args: &[&str]| {
                    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kiln"));
                    let output = cmd.current_dir(&dir).args(&flags).args(args).output().unwrap();
                    let notes = String::from_utf8(output.stderr).unwrap();
                    assert!(output.status.success(), "{notes}");
                    notes
                };
                kiln(&["--precompile", "m.cppm", "-o", "m.pcm"]);
                let notes =
                    kiln(&["-v", "-c", "client.cpp", "-fmodule-file=m=m.pcm", "-o", "client.o"]);
                assert_eq!(notes.contains("from its declaration image"), image, "{notes}");
                let object = nm(&obj);
                let mut more = vec![format!("-fmodule-file=m={}", dir.join("m.pcm").display())];
                more.extend(image.then(|| "-fkiln-bmi-image".to_owned()));
                let tu = parse(&client, compat, None, &more, |fe| linkage_names(fe, None));
                for (class, member) in
                    ["S", "U"].into_iter().flat_map(|c| all.iter().map(move |&m| (c, m)))
                {
                    let retained = row(&tu, &format!("{class}<int>::{member}")).emission
                        == Emission::Always(Always::Retained);
                    let defined = object
                        .get(&format!("_ZNW1m1{class}IiE1{member}E"))
                        .is_some_and(|&k| k != 'U');
                    // What the interface uses is defined, whether the type is
                    // written or comes from the initializer (WP-6511).
                    let expected = class == "U" || named && member == "h";
                    assert_eq!(
                        (defined, retained),
                        (expected, expected),
                        "object, query for {class}<int>::{member} at {compat}, image {image}, `{body}`"
                    );
                }
            }
        }
    }
}

/// Declarations and uses, the symbol, and whether kiln and whether clang
/// define it. The walk of the unit finds the instances listed in a class or a
/// namespace, also those no use hands over (WP-5909).
const INSTANCES: &[(&str, &str, bool, bool)] = &[
    (
        "struct S { template <class T> static inline auto v = e(); };\n\
      inline void u() { (void)&S::v<int>; }",
        "_ZN1S1vIiEE",
        true,
        true,
    ),
    (
        "struct S { template <class T> static inline const auto v = e(); };\n\
      inline void u() { (void)&S::v<int>; }",
        "_ZN1S1vIiEE",
        true,
        true,
    ),
    (
        "struct S { template <class T> static inline thread_local int v = e(); };\n\
      inline void u() { (void)&S::v<int>; }",
        "_ZN1S1vIiEE",
        true,
        true,
    ),
    (
        "struct S { template <class T> static inline RD v{1}; };\n\
      inline void u() { (void)&S::v<int>; }",
        "_ZN1S1vIiEE",
        true,
        true,
    ),
    (
        "struct S { template <class T> static inline int v = 1;\n\
      template <class T> static inline int v<T *> = e(); };\n\
      inline void u() { (void)&S::v<int *>; }",
        "_ZN1S1vIPiEE",
        true,
        true,
    ),
    (
        "struct S { template <class T> static inline auto v = e(); };\n\
      int u() { return S::v<int>; }",
        "_ZN1S1vIiEE",
        true,
        true,
    ),
    (
        "struct S { template <class T> static inline auto v = e(); };\n\
      int u = S::v<int>;",
        "_ZN1S1vIiEE",
        true,
        true,
    ),
    (
        "struct S { struct N { template <class T> static inline auto v = e(); }; };\n\
      inline void u() { (void)&S::N::v<int>; }",
        "_ZN1S1N1vIiEE",
        true,
        true,
    ),
    (
        "struct S { template <class T> static inline auto v = 3; };\n\
      inline void u() { (void)&S::v<int>; }",
        "_ZN1S1vIiEE",
        false,
        false,
    ),
    // Only measured, or named where nothing needs the definition.
    (
        "struct S { template <class T> static inline auto v = e(); };\n\
      int size = sizeof(S::v<int>);",
        "_ZN1S1vIiEE",
        false,
        false,
    ),
    (
        "template <class T> inline auto v = e();\n\
      using Y = decltype(v<int>);",
        "_Z1vIiE",
        false,
        false,
    ),
    (
        "template <class T> [[gnu::used]] inline auto v = e();\n\
      using Y = decltype(v<int>);",
        "_Z1vIiE",
        false,
        false,
    ),
    (
        "template <class T> [[gnu::used, gnu::retain]] inline auto v = e();\n\
      using Y = decltype(v<int>);",
        "_Z1vIiE",
        false,
        false,
    ),
    (
        "template <class T> inline auto v = e();\n\
      template <class T> int f() { if constexpr (sizeof(T) == 1) return v<int>; else return 0; }\n\
      int u = f<int>();",
        "_Z1vIiE",
        false,
        false,
    ),
    (
        "template <class T> inline auto v = e();\n\
      using Y = decltype(v<int>);\n\
      inline int u() { return v<int>; }",
        "_Z1vIiE",
        true,
        true,
    ),
    // A constant is instantiated for its value, which no odr-use needs.
    (
        "template <class T> [[gnu::used]] inline const auto v = 3;\n\
      int u = v<int>;",
        "_Z1vIiE",
        true,
        true,
    ),
    (
        "template <class T> [[gnu::used]] inline const auto v = 3;\n\
      int u[sizeof(int[v<int>])];",
        "_Z1vIiE",
        true,
        true,
    ),
    (
        "template <class T> inline auto &v = *new int(e());\n\
      template <class T> void f() { (void)&v<int>; }",
        "_Z1vIiE",
        true,
        true,
    ),
    // clang 19 deduces the type of a member template of a class template
    // instance only at an odr-use, but knows `constexpr`.
    (
        "template <class U> struct S { template <class T> [[gnu::used]] static constexpr auto v = 3; };\n\
      template <class T> int f() { return S<int>::v<int>; }",
        "_ZN1SIiE1vIiEE",
        true,
        true,
    ),
    (
        "struct S { template <class T> [[gnu::used]] static inline int v = 3; };\n\
      int size = sizeof(S::v<int>);",
        "_ZN1S1vIiEE",
        false,
        false,
    ),
    (
        "struct S { template <class T> static inline int v = e(); };\n\
      int size = sizeof(S::v<int>);",
        "_ZN1S1vIiEE",
        false,
        false,
    ),
    // `used` keeps no instance that is in no list.
    (
        "template <class U> struct S {\n\
      template <class T> [[gnu::used]] static inline int v = 3; };\n\
      int size = sizeof(S<int>::v<int>);",
        "_ZN1SIiE1vIiEE",
        false,
        false,
    ),
    // Only measured, but both need the initializer for the bound.
    (
        "template <class T> struct S { static int v[]; };\n\
      template <class T> int S<T>::v[] = {e(), e()};\n\
      int size = sizeof(S<int>::v);",
        "_ZN1SIiE1vE",
        true,
        true,
    ),
    (
        "template <class T> struct S { static int v[]; };\n\
      template <class T> int S<T>::v[] = {1, 2};\n\
      int size = sizeof(S<int>::v);",
        "_ZN1SIiE1vE",
        false,
        false,
    ),
    // The definition a use instantiated at once ([temp.inst]/7): in no list.
    (
        "template <class T> struct S { static inline const int v = e(); };\n\
      inline int u() { return S<int>::v; }",
        "_ZN1SIiE1vE",
        true,
        true,
    ),
    (
        "template <class T> struct S { static inline const int v = e(); };\n\
      S<int> s;",
        "_ZN1SIiE1vE",
        false,
        false,
    ),
    // Sema has the initializer of `auto`, but no use hands the member over.
    (
        "template <class T> struct S { static inline auto v = [] { return e(); }(); };\n\
      S<int> s;",
        "_ZN1SIiE1vE",
        false,
        false,
    ),
    // Sema has the definition, but no use hands it over: only named (WP-5674).
    (
        "template <class T> [[gnu::used]] int v;\n\
      int size = sizeof(v<int>);",
        "_Z1vIiE",
        false,
        false,
    ),
    (
        "template <class T> struct S { static const int v; };\n\
      template <class T> const int S<T>::v = e();\n\
      inline int u() { return S<int>::v; }",
        "_ZN1SIiE1vE",
        true,
        true,
    ),
];

/// The object against the query for each symbol of an instance, guards
/// included, on the host and on aarch64.
#[test]
fn an_instance_is_retained_where_the_object_has_it() {
    let dir = scratch::scratch("abi-instances");
    let path = dir.join("a.cpp");
    let obj = dir.join("a.o");
    for &(text, symbol, by_kiln, by_clang) in INSTANCES {
        let source = format!("{COMMON}{text}\n");
        std::fs::write(&path, &source).unwrap();
        for compat in [19, 22] {
            for target in ["x86_64-linux-gnu", "aarch64-linux-gnu"] {
                let target = format!("--target={target}");
                let clang = format!("clang++-{compat}");
                let level = format!("-fclang-compat={compat}");
                let object = |compiler: &str, args: &[&str]| {
                    run(Command::new(compiler)
                        .args(["-std=c++20", "-w", "-c", &target])
                        .args(args)
                        .arg(&path)
                        .arg("-o")
                        .arg(&obj));
                    nm(&obj)
                };
                if Command::new(&clang).arg("--version").output().is_ok() {
                    let defined = object(&clang, &[]);
                    assert_eq!(
                        defined.contains_key(symbol),
                        by_clang,
                        "{clang} {target}:\n{source}"
                    );
                }
                let defined = object(env!("CARGO_BIN_EXE_kiln"), &[&level]);
                assert_eq!(defined.contains_key(symbol), by_kiln, "kiln {target}:\n{source}");
                let more = ["-w".to_owned(), target.clone()];
                let tu = parse(&path, compat, None, &more, |fe| linkage_names(fe, None));
                let entity = tu
                    .entities
                    .iter()
                    .find(|e| {
                        e.symbols.as_ref().is_ok_and(|s| s.iter().any(|s| &*s.name == symbol))
                    })
                    .unwrap_or_else(|| panic!("no {symbol} at {compat} {target}:\n{source}"));
                let guard = symbol.replacen("_Z", "_ZGV", 1);
                for s in entity.symbols.as_deref().unwrap() {
                    if *s.name == *symbol || *s.name == *guard {
                        assert_eq!(
                            s.emission == Emission::Always(Always::Retained),
                            defined.contains_key(&*s.name),
                            "query for {} at {compat} {target}:\n{source}",
                            s.name
                        );
                    }
                }
                // A guard the object lacks can be listed for a use to come,
                // but not as retained (above).
                assert!(
                    names(entity).contains(&*guard) || !defined.contains_key(&guard),
                    "guard at {compat} {target}:\n{source}"
                );
            }
        }
    }
}
