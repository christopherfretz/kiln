//! WP-5557: defaulted comparisons of class templates in the importer of a
//! declaration image ([class.compare.default]/1, [temp.dep.candidate];
//! spec/modules.md §11.11 "Defaulted comparisons", spec/ast.md §18.16.5).
//!
//! An importer completes the specializations a module interface made while
//! it reads the image's records, and one can need the value of a defaulted
//! comparison there: an array bound, a template argument, the initializer
//! of a member of placeholder type. The operators the `= default` found
//! must be back by then. The comparison is also checked again then, and
//! must not leave a second token-less row beside the module's own.
//!
//! Each program is compiled against the declaration image and against a
//! replay of the source, at `-fclang-compat=19` and `22`, and the import is
//! checked to be the one meant. The operators `n::operator==` say that `1`
//! equals `2` only, and the global template that everything is equal, so a
//! comparison that misses the unqualified lookup has another value.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Stdio};

use scratch::scratch;

/// Module `m`, open: a program adds its declarations and the last `}`.
const M: &str = "export module m;\n\
    export {\n\
    namespace e { struct E { int v; }; }\n\
    struct G { int v; static constexpr bool any = true; };\n\
    template <class T> constexpr bool operator==(const T&, const T&) requires T::any { return true; }\n\
    namespace n {\n\
    constexpr bool operator==(const e::E& a, const e::E& b) { return a.v + 1 == b.v; }\n\
    constexpr bool operator==(const G& a, const G& b) { return a.v + 1 == b.v; }\n\
    template <class T> struct I { T m; bool operator==(const I&) const = default; };\n\
    template <class T> struct F { T m; friend bool operator==(const F&, const F&) = default; };\n\
    template <bool X> struct Tag { static constexpr bool v = X; };\n\
    }\n";

/// `ok<X>`: `X`'s comparison uses `n::operator==`.
const OK: &str = "template <class X> constexpr bool ok = \
    X{{1}} == X{{2}} && !(X{{1}} == X{{1}});\n";

struct Out {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(["-std=c++20", "--target=aarch64-unknown-linux-gnu"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out { code: o.status.code(), stdout: String::from_utf8_lossy(&o.stdout).into_owned(), stderr }
}

/// One program: a module or two, perhaps a header compiled as a PCH, and
/// the importer.
struct Program<'a> {
    name: &'a str,
    /// Module name, source, and why it has no declaration image (`None`: it
    /// must have one).
    units: &'a [(&'a str, String, Option<&'a str>)],
    header: Option<&'a str>,
    main: String,
    /// With written references: the specializations only the importer makes,
    /// as the dump writes them. Their rows say `routes=incomplete` from an
    /// image, with the replay's candidates (` cand=`, WP-5763); every other
    /// token-less row is the replay's.
    rows: Option<&'a [&'a str]>,
}

/// Compiles `p` from the image and by replay at both levels; returns what
/// is wrong.
fn problems(p: &Program<'_>) -> Vec<String> {
    let dir = scratch(p.name);
    for (m, text, _) in p.units {
        std::fs::write(dir.join(format!("{m}.cppm")), text).unwrap();
    }
    std::fs::write(dir.join("u.cpp"), &p.main).unwrap();
    if let Some(h) = p.header {
        std::fs::write(dir.join("h.h"), h).unwrap();
    }
    let mut bad = Vec::new();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let refs: &[&str] = if p.rows.is_some() { &["-fkiln-written-refs"] } else { &[] };
        let base = [&["-v", compat][..], refs].concat();
        let mut files: Vec<String> = Vec::new();
        for (m, _, reason) in p.units {
            let (src, pcm) = (format!("{m}.cppm"), format!("{m}.pcm"));
            let mut args = base.clone();
            args.extend(files.iter().map(String::as_str));
            args.extend(["-fkiln-bmi-image", "--precompile", &src, "-o", &pcm]);
            let o = kiln(&dir, &args);
            let want = reason.map_or("with a declaration image of ".to_owned(), |r| {
                format!("(no declaration image: {r})")
            });
            if o.code != Some(0) || !o.stderr.contains(&want) {
                bad.push(format!("{} {compat} {m}: want '{want}':\n{}", p.name, o.stderr));
            }
            files.push(format!("-fmodule-file={m}={pcm}"));
        }
        let mut dumps: Vec<Vec<String>> = Vec::new();
        for mode in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
            let mut args = base.clone();
            args.push(mode);
            args.extend(files.iter().map(String::as_str));
            let mut said = String::new();
            if p.header.is_some() {
                let pch =
                    kiln(&dir, &[&args[..], &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
                if pch.code != Some(0) {
                    bad.push(format!("{} {compat} {mode} h.h:\n{}", p.name, pch.stderr));
                }
                said.push_str(&pch.stderr);
                args.extend(["-include-pch", "h.pch"]);
            }
            if p.rows.is_some() {
                args.push("-fkiln-dump-written-refs");
            }
            args.extend(["-fsyntax-only", "u.cpp"]);
            let o = kiln(&dir, &args);
            said.push_str(&o.stderr);
            if o.code != Some(0) {
                bad.push(format!("{} {compat} {mode}:\n{}", p.name, o.stderr));
            }
            for (m, _, reason) in p.units {
                let image = said.contains(&format!("imported '{m}' from its declaration image"));
                if image != (mode == "-fkiln-bmi-image" && reason.is_none()) {
                    bad.push(format!("{} {compat} {mode} {m}: image {image}:\n{said}", p.name));
                }
            }
            let rows = o.stdout.lines().filter(|l| l.starts_with("token-less  "));
            dumps.push(rows.map(str::to_owned).collect());
        }
        let Some(importers) = p.rows else { continue };
        let [image, replay] = &dumps[..] else { unreachable!() };
        // One row for each subobject of a comparison, with its routes.
        let mut seen: Vec<&str> = replay.iter().map(|l| l.split(" how=").next().unwrap()).collect();
        seen.sort_unstable();
        let rows = seen.len();
        seen.dedup();
        if rows == 0 || seen.len() != rows || replay.iter().any(|l| l.contains("incomplete")) {
            bad.push(format!("{} {compat}: replay:\n{}", p.name, replay.join("\n")));
        }
        for s in importers {
            if !replay.iter().any(|l| l.contains(&format!(" spec={s}@"))) {
                bad.push(format!("{} {compat}: no row of {s}:\n{}", p.name, replay.join("\n")));
            }
        }
        let mut want: Vec<String> = replay
            .iter()
            .map(|l| match l.split_once(" routes=ord(") {
                Some((row, rest))
                    if importers.iter().any(|s| l.contains(&format!(" spec={s}@"))) =>
                {
                    let cand = rest.find(" cand=").map_or("", |i| &rest[i..]);
                    format!("{row} routes=incomplete{cand}")
                }
                _ => l.clone(),
            })
            .collect();
        let mut got = image.clone();
        want.sort_unstable();
        got.sort_unstable();
        if got != want {
            let (g, w) = (got.join("\n"), want.join("\n"));
            bad.push(format!("{} {compat}: image rows:\n{g}\nwant:\n{w}", p.name));
        }
    }
    bad
}

fn check(programs: &[Program<'_>]) {
    let bad: Vec<String> = programs.iter().flat_map(problems).collect();
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n----\n"));
}

/// A module of [`M`] and `text`, imported from its image.
fn m(text: &str) -> [(&'static str, String, Option<&'static str>); 1] {
    [("m", format!("{M}{text}}}\n"), None)]
}

/// The array bound of a member of `Y<e::E>` is the value of a defaulted
/// comparison, and `y` completes `Y<e::E>` while the records are read. No
/// operator is associated with `e::E`: only the unqualified lookup of the
/// `= default` finds one.
#[test]
fn defaulted_comparison_is_evaluated_while_the_image_is_read() {
    check(&[Program {
        name: "image-cmp-early",
        units: &[(
            "m",
            "export module m;\n\
             export {\n\
             namespace e { struct E { int v; }; }\n\
             constexpr bool operator==(const e::E& a, const e::E& b) { return a.v == b.v; }\n\
             template <class T> struct I { T m; bool operator==(const I&) const = default; };\n\
             template <class T> struct Y { int a[I<T>{{1}} == I<T>{{1}} ? 2 : 3]; };\n\
             inline Y<e::E> y;\n\
             }\n"
            .to_owned(),
            None,
        )],
        header: None,
        main: "import m;\nstatic_assert(sizeof(y) == 8);\n".to_owned(),
        rows: None,
    }]);
}

/// The same for the other places a record's specialization can need the
/// value: a template argument, an exception specification, an initializer
/// of placeholder type, a comparison of `constexpr` members, a comparison
/// of a base that is itself defaulted.
#[test]
fn image_records_that_need_a_defaulted_comparison() {
    let forms = [
        (
            "template-argument",
            "template <class T> struct U {\n\
             n::Tag<(n::I<T>{{1}} == n::I<T>{{2}})> t;\n\
             n::Tag<(n::I<T>{{1}} == n::I<T>{{1}})> f;\n\
             };\n\
             inline U<G> u;\n\
             inline U<e::E> w;\n",
            "static_assert(decltype(u.t)::v && !decltype(u.f)::v);\n\
             static_assert(decltype(w.t)::v && !decltype(w.f)::v);\n",
        ),
        (
            "exception-specification",
            "template <class T> struct Y {\n\
             int a[noexcept(n::I<T>{{1}} == n::I<T>{{2}}) ? 2 : 3];\n\
             void f() noexcept(n::I<T>{{1}} == n::I<T>{{2}}) {}\n\
             };\n\
             inline Y<G> z;\n\
             inline Y<e::E> w;\n\
             inline void k() { w.f(); }\n",
            "static_assert(sizeof(z.a) == 12 && sizeof(w.a) == 12);\n\
             static_assert(noexcept(z.f()) && noexcept(w.f()));\n",
        ),
        (
            "auto-member",
            "template <class T> struct S {\n\
             static constexpr auto x = n::I<T>{{1}} == n::I<T>{{2}};\n\
             static constexpr auto y = n::I<T>{{1}} == n::I<T>{{1}};\n\
             };\n\
             inline S<G> s;\n\
             inline S<e::E> t;\n",
            "static_assert(S<G>::x && !S<G>::y && S<e::E>::x && !S<e::E>::y);\n",
        ),
        (
            "auto-member-used",
            "template <class T> struct V {\n\
             static constexpr auto x = n::I<T>{{1}} == n::I<T>{{2}};\n\
             static constexpr auto y = n::I<T>{{1}} == n::I<T>{{1}};\n\
             int a[x ? 2 : 3];\n\
             int b[y ? 2 : 3];\n\
             };\n\
             template <class T> struct W { V<T> v; n::Tag<V<T>::y> t; };\n\
             inline W<G> w;\n\
             inline W<e::E> z;\n",
            "static_assert(sizeof(w.v) == 20 && sizeof(z.v) == 20);\n\
             static_assert(!decltype(w.t)::v && !decltype(z.t)::v);\n",
        ),
        (
            "decltype-auto-member",
            "template <class T> struct V {\n\
             static constexpr decltype(auto) y = (n::F<T>{{1}} == n::F<T>{{1}});\n\
             using R = n::Tag<y>;\n\
             R r;\n\
             };\n\
             inline V<G> w;\n\
             inline V<e::E> z;\n",
            "static_assert(!V<G>::R::v && !decltype(z.r)::v);\n",
        ),
        (
            "constexpr-members",
            "template <class T> struct Y {\n\
             static constexpr n::I<T> a{{1}}, b{{2}};\n\
             int z[(a == b) ? 2 : 3];\n\
             };\n\
             inline Y<G> yy;\n\
             inline Y<e::E> ye;\n",
            "static_assert(sizeof(yy) == 8 && sizeof(ye) == 8);\n",
        ),
        (
            "bases",
            "namespace n {\n\
             template <class T> struct L1 : I<T> { bool operator==(const L1&) const = default; };\n\
             template <class T> struct L2 : L1<T> { bool operator==(const L2&) const = default; };\n\
             }\n\
             template <class T> struct H { int a[(n::L2<T>{} == n::L2<T>{}) ? 2 : 3]; };\n\
             inline H<G> h;\n\
             inline H<e::E> i;\n",
            "static_assert(sizeof(h) == 12 && sizeof(i) == 12);\n",
        ),
    ];
    let bad: Vec<String> = forms
        .iter()
        .flat_map(|(name, unit, main)| {
            problems(&Program {
                name: &format!("image-cmp-{name}"),
                units: &m(unit),
                header: None,
                main: format!("import m;\n{main}"),
                rows: None,
            })
        })
        .collect();
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n----\n"));
}

/// The importer checks the comparison of a specialization the module made
/// again, before or after it reads the module's rows, without the routes
/// the image has only on those: the module's row is the only one, complete.
#[test]
fn modules_own_comparison_has_one_row_in_the_importer() {
    check(&[
        // Used in a function body only: `m` is built in, `e` is not.
        Program {
            name: "image-cmp-rows-used",
            units: &[(
                "m",
                "export module m;\n\
                 export struct E { int v; };\n\
                 export bool operator==(const E&, const E&);\n\
                 export template <class T> struct Mine {\n\
                 T m; E e; bool operator==(const Mine&) const = default;\n\
                 };\n\
                 export inline bool mine(const Mine<int>& a) { return a == a; }\n"
                    .to_owned(),
                None,
            )],
            header: None,
            main: "import m;\nbool u(const Mine<int>& a) { return a == a; }\n".to_owned(),
            rows: Some(&[]),
        },
        // Made without a use: the image does not carry the comparison.
        Program {
            name: "image-cmp-rows-unused",
            units: &m("inline int f(const n::I<e::E>& a) { return a.m.v; }\n"),
            header: None,
            main: format!("import m;\n{OK}static_assert(ok<n::I<e::E>>);\n"),
            rows: Some(&[]),
        },
        // Named before the template is defined, so completed after the
        // module's rows are read.
        Program {
            name: "image-cmp-rows-late",
            units: &m("namespace n { template <class T> struct L; }\n\
                       using P = n::L<G>*;\n\
                       namespace n {\n\
                       template <class T> struct L { T m; bool operator==(const L&) const = default; };\n\
                       }\n\
                       inline n::L<G> g{{1}};\n"),
            header: None,
            main: format!(
                "import m;\n{OK}static_assert(ok<n::L<G>>);\nbool u() {{ return g == g; }}\n"
            ),
            rows: Some(&[]),
        },
        Program {
            name: "image-cmp-rows-noexcept",
            units: &m("inline constexpr bool x = noexcept(n::I<e::E>{{1}} == n::I<e::E>{{2}});\n\
                       void q() noexcept(noexcept(n::I<G>{{1}} == n::I<G>{{2}}));\n"),
            header: None,
            main: "import m;\n\
                   static_assert(x == noexcept(n::I<e::E>{{1}} == n::I<e::E>{{2}}));\n\
                   static_assert(!noexcept(q()));\n"
                .to_owned(),
            rows: Some(&[]),
        },
        Program {
            name: "image-cmp-rows-constexpr",
            units: &m("inline constexpr bool x = n::I<e::E>{{1}} == n::I<e::E>{{2}};\n\
                       inline constexpr bool y = n::I<G>{{1}} == n::I<G>{{1}};\n"),
            header: None,
            main: format!(
                "import m;\n{OK}static_assert(x && !y && ok<n::I<e::E>> && ok<n::I<G>>);\n"
            ),
            rows: Some(&[]),
        },
    ]);
}

/// With key accounting, a failed deduction hangs on the module's row: `C`'s
/// constructor template, tried for the operand of a member comparison. The
/// importer's check records the attempt again on the row it drops, which the
/// module's row must stand for, or the unit ends with "kiln internal check
/// failed" and a key marked `PLACE_INCOMPLETE`.
#[test]
fn failed_deduction_of_a_repeated_comparison_stays_placed() {
    let d = scratch("image-cmp-keys");
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\n\
         export {\n\
         struct W { int v; };\n\
         struct C { template <class T, class = typename T::nope> constexpr C(T) {} };\n\
         constexpr bool operator==(const C&, const C&) { return true; }\n\
         constexpr bool operator==(const W& a, const W& b) { return a.v == b.v; }\n\
         template <class T> struct I { T m; int k; bool operator==(const I&) const = default; };\n\
         inline I<W> a{{1}, 2};\n\
         }\n",
    )
    .unwrap();
    std::fs::write(d.join("u.cpp"), "import m;\nbool w() { return a == a; }\n").unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-v", compat, "-fkiln-written-refs", "-fkiln-written-ref-keys"];
        let pcm = kiln(
            &d,
            &[&base[..], &["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]].concat(),
        );
        assert_eq!(pcm.code, Some(0), "{compat}: {}", pcm.stderr);
        assert!(pcm.stderr.contains("with a declaration image of "), "{compat}: {}", pcm.stderr);
        let rows = |mode| {
            let args = [
                mode,
                "-fmodule-file=m=m.pcm",
                "-fkiln-dump-written-refs",
                "-fsyntax-only",
                "u.cpp",
            ];
            let o = kiln(&d, &[&base[..], &args].concat());
            assert_eq!(o.code, Some(0), "{compat} {mode}: {}", o.stderr);
            let image = o.stderr.contains("imported 'm' from its declaration image");
            assert_eq!(image, mode == "-fkiln-bmi-image", "{compat} {mode}: {}", o.stderr);
            let mut rows: Vec<String> = o
                .stdout
                .lines()
                .filter(|l| {
                    l.starts_with("token-less  ")
                        || l.contains(" place=tokenless:defaulted-cmp-member#0@")
                })
                .map(str::to_owned)
                .collect();
            rows.sort_unstable();
            rows
        };
        let image = rows("-fkiln-bmi-image");
        assert_eq!(image, rows("-fno-kiln-bmi-image"), "{compat}");
        let [place, class, builtin] = &image[..] else { panic!("{compat}: {image:#?}") };
        assert!(place.contains("key=deduce:C::C("), "{place}");
        assert!(
            class.contains(" -> operator==@m.cppm:6:16 ") && class.contains(" routes=ord("),
            "{class}"
        );
        assert!(builtin.contains(" -> (builtin) "), "{builtin}");
    }
}

/// The same through a PCH and a second module. Rows of a specialization
/// the image's module did not make are the importer's, whose routes stay
/// unknown.
#[test]
fn modules_own_comparison_has_one_row_through_a_pch_or_a_second_module() {
    let uses = "inline n::I<e::E> a{{1}};\n\
                inline constexpr bool x = n::I<G>{{1}} == n::I<G>{{2}};\n";
    check(&[
        Program {
            name: "image-cmp-rows-pch",
            units: &m(uses),
            header: Some(
                "import m;\n\
                 inline n::I<e::E> pa{{1}};\n\
                 inline constexpr bool px = n::F<G>{{1}} == n::F<G>{{2}};\n\
                 template <class T> struct PY { int a[(n::I<T>{{1}} == n::I<T>{{1}}) ? 2 : 3]; };\n\
                 inline PY<G> pz;\n",
            ),
            main: format!(
                "import m;\n{OK}\
                 static_assert(x && px && sizeof(pz) == 12 && ok<n::I<e::E>> && ok<n::F<G>>);\n"
            ),
            rows: Some(&["n::F<G>"]),
        },
        // The second module has no image: the importer replays it.
        Program {
            name: "image-cmp-rows-two",
            units: &[
                ("m", format!("{M}{uses}}}\n"), None),
                (
                    "m2",
                    "export module m2;\n\
                     export import m;\n\
                     export {\n\
                     inline n::F<e::E> c{{1}};\n\
                     inline n::F<G> d{{1}};\n\
                     inline bool two() { return a == a; }\n\
                     }\n"
                    .to_owned(),
                    Some("a qualifier naming a namespace outside the image"),
                ),
            ],
            header: None,
            main: "import m2;\nbool u() { return x || a == a || c == c || d == d; }\n".to_owned(),
            rows: Some(&["n::F<e::E>", "n::F<G>"]),
        },
    ]);
}

/// Specializations the image does not carry, so that the importer makes
/// them: in expressions, by the module's templates, by explicit
/// instantiation and in a PCH.
#[test]
fn importers_own_comparison_of_an_image_template() {
    check(&[
        Program {
            name: "image-cmp-importer",
            units: &m(""),
            header: None,
            main: format!(
                "import m;\n{OK}\
                 static_assert(ok<n::I<e::E>> && ok<n::I<G>> && ok<n::F<e::E>> && ok<n::F<G>>);\n\
                 int a[(n::F<e::E>{{{{1}}}} == n::F<e::E>{{{{1}}}}) ? 2 : 3];\n\
                 static_assert(sizeof(a) == 12);\n\
                 static_assert(n::Tag<(n::I<G>{{{{1}}}} == n::I<G>{{{{2}}}})>::v);\n"
            ),
            rows: Some(&["n::I<e::E>", "n::I<G>", "n::F<e::E>", "n::F<G>"]),
        },
        Program {
            name: "image-cmp-importer-templates",
            units: &m("template <class T> constexpr bool viaf(T a, T b) {\n\
                       return n::I<T>{a} == n::I<T>{b};\n\
                       }\n\
                       template <class T> struct Y {\n\
                       int z[(n::F<T>{{1}} == n::F<T>{{1}}) ? 2 : 3];\n\
                       };\n"),
            header: None,
            main: "import m;\n\
                   static_assert(viaf(G{1}, G{2}) && !viaf(G{1}, G{1}));\n\
                   static_assert(viaf(e::E{1}, e::E{2}) && !viaf(e::E{1}, e::E{1}));\n\
                   static_assert(sizeof(Y<G>) == 12 && sizeof(Y<e::E>) == 12);\n"
                .to_owned(),
            rows: None,
        },
        // The module made it, but only in a function template's
        // specialization: the image does not carry it.
        Program {
            name: "image-cmp-importer-again",
            units: &[(
                "m",
                "export module m;\n\
                 struct E { int v; };\n\
                 bool operator==(const E&, const E&);\n\
                 export template <class T> struct M {\n\
                 T m; E e; bool operator==(const M&) const = default;\n\
                 };\n\
                 export template <class T> bool h(T t) { M<T> a{t, {1}}; return a == a; }\n\
                 export inline bool f() { return h(1); }\n"
                    .to_owned(),
                None,
            )],
            header: None,
            main: "import m;\nbool u() { return h(1); }\n".to_owned(),
            rows: Some(&["M<int>"]),
        },
        Program {
            name: "image-cmp-importer-explicit",
            units: &m(""),
            header: None,
            main: format!(
                "import m;\n{OK}\
                 template struct n::I<e::E>;\n\
                 extern template struct n::I<G>;\n\
                 template struct n::I<G>;\n\
                 static_assert(ok<n::I<e::E>> && ok<n::I<G>>);\n"
            ),
            rows: Some(&["n::I<e::E>", "n::I<G>"]),
        },
        Program {
            name: "image-cmp-importer-pch",
            units: &m(""),
            header: Some(
                "import m;\n\
                 inline n::I<e::E> pa{{1}};\n\
                 inline constexpr bool px = n::F<G>{{1}} == n::F<G>{{2}};\n",
            ),
            main: format!("import m;\n{OK}static_assert(px && ok<n::I<e::E>> && ok<n::F<G>>);\n"),
            rows: Some(&["n::I<e::E>", "n::F<G>"]),
        },
    ]);
}

/// What an image does not cover, with the reason it names: the module is
/// replayed and everything is the replay's. The day an image covers one of
/// these, its comparisons belong in the tests above.
#[test]
fn comparisons_of_modules_without_an_image_are_the_replays() {
    let instantiation = Some("an explicit instantiation in an unsupported scope");
    let own = |text: &str| [("m", format!("{M}{text}}}\n"), instantiation)];
    check(&[
        Program {
            name: "image-cmp-none-definition",
            units: &own("template struct n::I<e::E>;\n\
                         template struct n::F<G>;\n\
                         template struct n::I<G>;\n"),
            header: None,
            main: format!(
                "import m;\n{OK}static_assert(ok<n::I<e::E>> && ok<n::I<G>> && ok<n::F<G>>);\n"
            ),
            rows: Some(&[]),
        },
        Program {
            name: "image-cmp-none-declaration",
            units: &own("extern template struct n::I<e::E>;\n\
                         template struct n::I<e::E>;\n\
                         extern template struct n::I<G>;\n\
                         template struct n::I<G>;\n"),
            header: None,
            main: format!("import m;\n{OK}static_assert(ok<n::I<e::E>> && ok<n::I<G>>);\n"),
            rows: Some(&[]),
        },
        // The first module has an image, the second reopens its namespace.
        Program {
            name: "image-cmp-none-second",
            units: &[
                ("m", format!("{M}}}\n"), None),
                (
                    "m2",
                    "export module m2;\n\
                     export import m;\n\
                     export {\n\
                     namespace n {\n\
                     template <class T> struct Z { T m; bool operator==(const Z&) const = default; };\n\
                     }\n\
                     inline n::Z<G> z{{1}};\n\
                     inline n::Z<e::E> y{{1}};\n\
                     }\n"
                    .to_owned(),
                    Some("a declaration in an unsupported context"),
                ),
            ],
            header: None,
            main: format!("import m2;\n{OK}static_assert(ok<n::Z<G>> && ok<n::Z<e::E>>);\n"),
            rows: Some(&[]),
        },
    ]);
}

/// `strong_ordering` as the defaulted `operator<=>` needs it, and class
/// templates whose requires-clause names the parameters of the `<=>`.
const NAMED: &str = "namespace std { struct strong_ordering {\n\
    int v; static const strong_ordering less, equal, greater;\n\
    friend constexpr bool operator<(strong_ordering o, int) { return o.v < 0; }\n\
    friend constexpr bool operator==(strong_ordering o, int) { return o.v == 0; }\n\
    friend constexpr bool operator!=(strong_ordering o, int) { return o.v != 0; }\n\
    };\n\
    inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0}, \
    strong_ordering::greater{1}; }\n\
    struct Y { static constexpr bool v = true; int m; };\n\
    struct N { static constexpr bool v = false; };\n\
    template <class T> struct M { int n; T t() const;\n\
    std::strong_ordering operator<=>(const M& w) const requires (T::v) && requires { w.t().m; } = default; };\n\
    template <class T> struct F { int n; T t() const;\n\
    friend std::strong_ordering operator<=>(const F& a, const F& b) requires requires { a.t().m; b.t().m; } \
    = default; };\n\
    template <class T> struct O { template <class U> struct I { int n; T t() const; U u() const;\n\
    std::strong_ordering operator<=>(const I& w) const requires requires { w.t().m; w.u().m; } = default; }; };\n";

/// [class.compare.default]/4 (WP-5795): the requires-clause of an implicit
/// `operator==` names the parameters of its `<=>` also when a PCH or a
/// module declared the two, for a specialization made there and for one
/// made in the importer. A module that has such a class has no image.
#[test]
fn implicit_equality_whose_clause_names_a_parameter_is_carried() {
    let done = "inline constexpr M<Y> m1{1}; inline constexpr F<Y> f1{1};\n\
                inline constexpr O<Y>::I<Y> i1{1};\n";
    let uses = "template <class W> constexpr bool eq = \
                requires(const W& a, const W& b) { a == b; a != b; };\n\
                struct Z { static constexpr bool v = true; int m; };\n\
                static_assert(m1 == M<Y>{1} && m1 != M<Y>{2} && f1 == F<Y>{1} && f1 != F<Y>{2});\n\
                static_assert(i1 == O<Y>::I<Y>{1} && i1 != O<Y>::I<Y>{2});\n\
                static_assert(eq<M<Z>> && eq<F<Z>> && eq<O<Z>::I<Y>>);\n\
                static_assert(!eq<M<N>> && !eq<F<N>> && !eq<O<Y>::I<N>> && !eq<O<N>::I<Y>>);\n";
    let (header, module) =
        (format!("{NAMED}{done}"), format!("export module m;\nexport {{\n{NAMED}{done}}}\n"));
    check(&[
        Program {
            name: "implicit-eq-named-pch",
            units: &[],
            header: Some(&header),
            main: uses.to_owned(),
            rows: None,
        },
        Program {
            name: "implicit-eq-named-module",
            units: &[(
                "m",
                module,
                Some("a defaulted three-way comparison that declared an equality operator"),
            )],
            header: None,
            main: format!("import m;\n{uses}"),
            rows: None,
        },
    ]);
}

/// The satisfaction of such a clause for the `==` has the rows the one for
/// the `<=>` has, and is never certified where that one is not.
#[test]
fn implicit_equality_whose_clause_names_a_parameter_has_the_clauses_rows() {
    let dir = scratch("implicit-eq-named-keys");
    let main = format!(
        "{NAMED}bool a = M<Y>{{1}} == M<Y>{{1}}, b = M<Y>{{1}} < M<Y>{{1}};\n\
         bool c = F<Y>{{1}} == F<Y>{{1}}, d = F<Y>{{1}} < F<Y>{{1}};\n"
    );
    std::fs::write(dir.join("u.cpp"), main).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let args = ["-fkiln-written-ref-keys", "-fkiln-dump-written-refs", "-fsyntax-only"];
        let o = kiln(&dir, &[&[compat][..], &args, &["u.cpp"]].concat());
        assert_eq!(o.code, Some(0), "{compat}:\n{}", o.stderr);
        for (class, count) in [("M", 2), ("F", 2)] {
            // The places and entities of the rows, without the key.
            let rows = |op: &str| -> Vec<String> {
                let key = format!(" key=sat:{class}<Y>::operator{op}");
                let of_key = o.stdout.lines().filter(|l| !l.starts_with("keys "));
                let rows = of_key
                    .filter_map(|l| l.split_once(&key))
                    .filter(|(_, after)| !after.ends_with(" unsatisfied"));
                rows.map(|(before, _)| before.to_owned()).collect()
            };
            let (eq, cmp) = (rows("=="), rows("<=>"));
            assert_eq!(eq, cmp, "{compat} {class}:\n{}", o.stdout);
            assert!(eq.len() >= count, "{compat} {class}: {eq:?}\n{}", o.stdout);
            let cert = |op: &str| {
                let key = format!("keys  key=sat:{class}<Y>::operator{op}");
                let mut lines = o.stdout.lines().filter(|l| l.starts_with(&key));
                lines.find(|l| l.contains(" cert=")).unwrap().ends_with(" cert=1")
            };
            assert!(!cert("==") || cert("<=>"), "{compat} {class}:\n{}", o.stdout);
        }
    }
}
