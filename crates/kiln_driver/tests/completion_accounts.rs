//! A key counts a class that it completes and does not name (spec/ast.md
//! §18.14.11 "Classes completed without a name", WP-6366): each operation
//! that needs a complete class, alone and beside a type requirement, in one
//! file, through a precompiled header, a module and a header unit.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

/// Each row: a name, whether the key is certified (`C`) or not (`-`) and
/// `*` where the answer without the definition is another one, for the
/// operation alone and beside `typename uf<T>`, with the definition of
/// `uf<A *>` and without it; then the operation. `!`: the program has an
/// error without the definition.
const OPERATIONS: &str = "\
pre_inc --* --* ++p
pre_dec --* --* --p
post_inc --* --* p++
post_dec --* --* p--
add --* --* p + 1
add_rev --* --* 1 + p
sub_int --* --* p - 1
sub_ptr --* --* p - p
add_assign --* --* p += 1
sub_assign --* --* p -= 1
subscript --* --* p[0]
subscript_rev --* --* 0[p]
sizeof_deref --* --* sizeof(*p)
sizeof_type --* --* sizeof(T)
sizeof_array --* --* sizeof(T[2])
sizeof_ref --* --* sizeof(r)
alignof_type --* --* alignof(T)
alignof_expr --* --* __alignof__(*p)
new --* --* new T
new_init --* --* new T()
new_array --* --* new T[2]
new_place --* --* ::new (v) T
delete --* --* delete p
delete_array --* --* delete[] p
static_cast_base --* --* static_cast<B *>(p)
static_cast_down --* --* static_cast<T *>(b)
static_cast_ref --* --* static_cast<B &>(r)
dynamic_cast_base --* --* dynamic_cast<B *>(p)
c_cast_base -- -- (B &)r
conv_arg_ptr --* --* gb(p)
conv_arg_ref --* --* gr(r)
compound_conv --* --* { p } -> cv<B *>
cond_ptr --* --* true ? p : b
compare_base --* --* p == b
assign_base --* --* b = p
typeid_type --* --* typeid(T)
typeid_expr --* --* typeid(*p)
throw --* --* throw r
value_init --* --* T()
brace_init --* --* T{}
copy --* --* T(r)
assign C-* C-* r = r
equal -- -- r == r
unary_plus -- -- +r
call_value --* --* gv(r)
result_value --* --* fv<T>()
dtor --* --* p->~T()
noexcept_ctor --* --* requires noexcept(T())
deref_only -- CC *p
addr -- -- &r
compare_same -- CC p == p
bool -- CC p ? 1 : 2
cond_value -- CC true ? *p : *p
comma -- -- r , 1
trait_empty --* --* requires !__is_empty(T)
trait_complete --* --* requires (__is_constructible(T))
trait_base --* --* requires __is_base_of(B, T)
trait_conv --* --* requires __is_convertible(T *, B *)
launder --* --* __builtin_launder(p)
offsetof --* --* __builtin_offsetof(T, x)
lambda_catch -! -! [] { try {} catch (T &) {} }
lambda_var -! -! [] { T t; }
memptr CC CC (r.*m)
memptr_arrow -- CC (p->*m)
va --* --* __builtin_va_arg(*l, T)
member C-* C-* p->x
qual C-* C-* typename T::B
sizeof_val --* --* requires sizeof(T) == 4";

/// What the operations use. `std::type_info` and the placement forms are
/// written here so that no library is needed.
const GLOBAL: &str = "\
namespace std { class type_info { public: virtual ~type_info(); }; }
inline void *operator new(__SIZE_TYPE__, void *p) noexcept { return p; }
";

/// The classes, each made once per key (`t<n>`), so that no key finds its
/// class completed by another.
const TYPES: &str = "\
export struct B {};
export void gb(B *);
export void gr(B &);
export void gv(B);
export template<class F> struct uf;
#ifndef FLIP
export template<class A> struct uf<A *> : B { int x; };
#else
export template<class A> struct uf<A *>;
#endif
export template<int> struct t {};
export template<class T> T fv();
export template<class A, class C> concept cv = __is_convertible(A, C);
";

struct Operation {
    name: &'static str,
    /// Alone, then beside the type requirement.
    expected: [&'static str; 2],
    text: &'static str,
}

fn operations() -> Vec<Operation> {
    OPERATIONS
        .lines()
        .map(|l| {
            let mut words = l.splitn(4, char::is_whitespace);
            let mut next = || words.next().unwrap();
            Operation { name: next(), expected: [next(), next()], text: next() }
        })
        .collect()
}

/// The argument of the key of operation `i`, alone or `beside`.
fn argument(i: usize, beside: usize) -> String {
    format!("uf<t<{}> *>", 2 * i + beside)
}

/// The concepts `<prefix>_<name>_<beside>`.
fn concepts(prefix: char) -> String {
    let mut out = String::new();
    for op in operations() {
        for (beside, more) in ["", " typename uf<T>;"].iter().enumerate() {
            let fails = op.expected[beside].contains('!');
            let _ = write!(
                out,
                "{}export template<class T> concept {prefix}_{}_{beside} = requires(T *p, T &r, \
                 B *b, void *v, int T::*m, __builtin_va_list *l) {{ {};{more} }};\n{}",
                if fails { "#ifndef FLIP\n" } else { "" },
                op.name,
                op.text,
                if fails { "#endif\n" } else { "" },
            );
        }
    }
    out
}

/// One check of each concept of `prefix`.
fn checks(prefix: char) -> String {
    let mut out = String::new();
    for (i, op) in operations().iter().enumerate() {
        for beside in 0..2 {
            let fails = op.expected[beside].contains('!');
            let _ = write!(
                out,
                "{}export constexpr bool {prefix}{i}_{beside} = {prefix}_{}_{beside}<{}>;\n{}",
                if fails { "#ifndef FLIP\n" } else { "" },
                op.name,
                argument(i, beside),
                if fails { "#endif\n" } else { "" },
            );
        }
    }
    out
}

/// Completes the class of each key.
fn completions() -> String {
    let mut out = String::new();
    for i in 0..operations().len() {
        for beside in 0..2 {
            let _ = writeln!(out, "static_assert(sizeof({}) == 4);", argument(i, beside));
        }
    }
    out
}

fn kiln(dir: &Path, level: &str, args: &[&str]) -> (String, String) {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-w", "-v"])
        .args([&format!("-fclang-compat={level}"), "-fkiln-written-ref-keys"])
        .args(args)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{args:?}, level {level}:\n{stderr}");
    (String::from_utf8(out.stdout).unwrap(), stderr)
}

/// The accounts of the `sat:`, `alias:` and `partial:` keys of a dump whose
/// name begins with one of `of`, by key without its places.
fn accounts(dump: &str, of: &[&str]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in dump.lines().filter_map(|l| l.strip_prefix("keys  key=")) {
        let Some((key, account)) = line.split_once(" rows=") else { continue };
        let (at, rest) = key.split_at(key.find('<').unwrap_or(key.len()));
        let name = at.split('@').next().unwrap();
        if of.iter().any(|o| name.starts_with(o)) {
            assert!(
                out.insert(format!("{name}{rest}"), format!("rows={account}")).is_none(),
                "two keys {key}"
            );
        }
    }
    out
}

fn is_certified(account: &str) -> bool {
    account.ends_with(" cert=1")
}

fn is_unsatisfied(account: &str) -> bool {
    account.contains(" unsatisfied")
}

/// Each operation counts the class, whatever else the constraint names, in
/// the first concept that asks and in the second. What reads the same with
/// and without the definition can be certified, and so can what a row names.
#[test]
fn every_operation_counts_the_class_it_completes() {
    let dir = scratch("completion-accounts-operations");
    let source = [
        GLOBAL.to_owned(),
        TYPES.to_owned(),
        concepts('K'),
        concepts('L'),
        checks('K'),
        checks('L'),
    ]
    .concat()
    .replace("export ", "");
    std::fs::write(dir.join("t.cpp"), source).unwrap();
    for level in ["22", "19"] {
        let dump = |extra: &[&str]| {
            let args = [extra, &["-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"]].concat();
            accounts(
                &kiln(&dir, level, &args).0,
                &["K_", "L_"].map(|p| ["sat:", p].concat()).each_ref().map(String::as_str),
            )
        };
        let (with, without) = (dump(&[]), dump(&["-DFLIP"]));
        let mut wrong = String::new();
        for (i, op) in operations().iter().enumerate() {
            for (beside, &expected) in op.expected.iter().enumerate() {
                let key =
                    |p: char| format!("sat:{p}_{}_{beside}<{}>", op.name, argument(i, beside));
                let found = |p: char| {
                    let with = &with[&key(p)];
                    let mut out = String::from(if is_certified(with) { "C" } else { "-" });
                    match without.get(&key(p)) {
                        None => out.push('!'),
                        Some(w) => {
                            out.push(if is_certified(w) { 'C' } else { '-' });
                            if is_unsatisfied(with) != is_unsatisfied(w) {
                                out.push('*');
                            }
                        }
                    }
                    out
                };
                for p in ['K', 'L'] {
                    if found(p) != expected {
                        let _ = writeln!(
                            wrong,
                            "{} {beside} {p}: {} for {expected}: {}",
                            op.name,
                            found(p),
                            with[&key(p)]
                        );
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "level {level}:\n{wrong}");
    }
}

/// The text that both sides of a route share, split where the import stands:
/// what the header or interface has, and what the file that reads it has.
struct Case {
    name: &'static str,
    before: String,
    after: String,
}

fn cases() -> Vec<Case> {
    let both = [TYPES.to_owned(), concepts('K'), concepts('L')].concat();
    vec![
        Case {
            name: "the reader completes the class",
            before: both.clone(),
            after: [checks('K'), checks('L')].concat(),
        },
        Case {
            name: "the class is complete before the import",
            before: [both.clone(), completions()].concat(),
            after: [checks('K'), checks('L')].concat(),
        },
        Case {
            name: "one key is made before the import",
            before: [both.clone(), checks('K')].concat(),
            after: checks('L'),
        },
        Case {
            name: "both keys are made before the import",
            before: [both, checks('K'), checks('L')].concat(),
            after: String::new(),
        },
    ]
}

/// An account is the same whether the class and the key come from the text,
/// a precompiled header, a module (as declarations, replayed or as an
/// image) or a header unit, and whether the class was complete before the
/// import or not.
#[test]
fn the_count_is_the_same_on_every_route() {
    const DUMP: [&str; 2] = ["-fsyntax-only", "-fkiln-dump-written-refs"];
    let read = |dir: &Path, args: &[&str], note: Option<&str>| {
        let (dump, notes) = kiln(dir, "22", &[&DUMP, args].concat());
        if let Some(note) = note {
            assert!(notes.contains(note), "{args:?}: no \"{note}\" in\n{notes}");
        }
        accounts(&dump, &["sat:K_", "sat:L_"])
    };
    let mut first: Option<BTreeMap<String, String>> = None;
    for (n, case) in cases().into_iter().enumerate() {
        let dir = scratch(&format!("completion-accounts-routes-{n}"));
        let write =
            |file: &str, text: &[&str]| std::fs::write(dir.join(file), text.concat()).unwrap();
        let plain = case.before.replace("export ", "");
        let after = case.after.replace("export ", "");
        write("h.h", &["#pragma once\n", GLOBAL, &plain]);
        write(
            "m.cppm",
            &["export module m;\nexport extern \"C++\" {\n", GLOBAL, "}\n", &case.before],
        );
        write("t.cpp", &["#include \"h.h\"\n", &after]);
        write("u.cpp", &[&after, "\n"]);
        write("i.cpp", &["import m;\n", &after]);
        write("hu.cpp", &["import \"h.h\";\n", &after]);
        let text = read(&dir, &["t.cpp"], None);
        assert_eq!(text.len(), 4 * operations().len(), "{}", case.name);
        for (key, account) in &text {
            if let Some(other) = key.strip_prefix("sat:K_") {
                assert_eq!(account, &text[&format!("sat:L_{other}")], "{}: {key}", case.name);
            }
        }
        if let Some(first) = &first {
            assert_eq!(first, &text, "text, {}", case.name);
        }

        let _ = kiln(&dir, "22", &["-x", "c++-header", "h.h", "-o", "h.pch"]);
        for kind in ["1", "2"] {
            let (kind, out) = (format!("-fkiln-bmi-kind={kind}"), format!("m{kind}.pcm"));
            let _ = kiln(&dir, "22", &[&kind, "--precompile", "m.cppm", "-o", &out]);
        }
        let unit = ["-fmodule-header=user", "-xc++-header", "h.h", "-o", "hu.pcm"];
        let _ = kiln(&dir, "22", &unit);
        let pch = ["-fkiln-pch-snapshot=load", "-include-pch", "h.pch", "u.cpp"];
        let routes: [(&str, &[&str], Option<&str>); 4] = [
            ("precompiled header", &pch, Some("snapshot matches; restoring it")),
            ("module, kind 1", &["-fmodule-file=m=m1.pcm", "i.cpp"], None),
            ("module, kind 2", &["-fmodule-file=m=m2.pcm", "i.cpp"], None),
            ("header unit", &["-fmodule-file=hu.pcm", "hu.cpp"], None),
        ];
        for (route, args, note) in routes {
            assert_eq!(read(&dir, args, note), text, "{route}, {}", case.name);
        }
        first.get_or_insert(text);
    }
}

/// The operations with each parameter written out, because a constraint that
/// uses a parameter of a requires-expression keeps the module from having a
/// declaration image. The forms that have none for another reason are left
/// out.
fn without_parameters() -> Vec<(&'static str, String)> {
    const WITHOUT_IMAGE: [&str; 4] = ["offsetof", "lambda_catch", "lambda_var", "va"];
    let written = |word: &str| match word {
        "p" => "(*(T **)0)",
        "r" => "(*(T *)0)",
        "b" => "(*(B **)0)",
        "v" => "(*(void **)0)",
        "m" => "(*(int T::**)0)",
        _ => "",
    };
    let mut out = Vec::new();
    for op in operations().iter().filter(|o| !WITHOUT_IMAGE.contains(&o.name)) {
        let mut text = String::new();
        let mut rest = op.text;
        while !rest.is_empty() {
            let word = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            let (word, tail) = rest.split_at(word.unwrap_or(rest.len()));
            // `::` and `.x` name no parameter.
            text.push_str(if written(word).is_empty() { word } else { written(word) });
            let next = tail.chars().next().map_or(0, char::len_utf8);
            text.push_str(&tail[..next]);
            rest = &tail[next..];
        }
        out.push((op.name, text));
    }
    out
}

/// [`the_count_is_the_same_on_every_route`] for the declaration image of a
/// module, and for a class that the importer defines.
#[test]
fn the_count_is_the_same_from_an_image() {
    let dir = scratch("completion-accounts-image");
    let forms = without_parameters();
    let mut interface =
        TYPES.replace("export template<class A> struct uf<A *> : B { int x; };\n", "");
    let mut uses = String::new();
    for (i, (name, text)) in forms.iter().enumerate() {
        for (beside, more) in ["", " typename uf<T>;"].iter().enumerate() {
            let _ = writeln!(
                interface,
                "export template<class T> concept K_{name}_{beside} = requires {{ {text};{more} }};"
            );
            let _ =
                writeln!(uses, "bool k{i}_{beside} = K_{name}_{beside}<{}>;", argument(i, beside));
        }
    }
    let module =
        ["export module m;\nexport extern \"C++\" {\n", GLOBAL, "}\n", &interface].concat();
    std::fs::write(dir.join("m.cppm"), module).unwrap();
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
    for level in ["22", "19"] {
        let image = ["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"];
        let _ = kiln(&dir, level, &image);
        for definition in ["", "template<class A> struct uf<A *> : B { int x; };\n"] {
            let text = [GLOBAL, &interface, definition, &uses].concat().replace("export ", "");
            std::fs::write(dir.join("t.cpp"), text).unwrap();
            std::fs::write(dir.join("i.cpp"), ["import m;\n", definition, &uses].concat()).unwrap();
            let text =
                accounts(&kiln(&dir, level, &[&dump[..], &["t.cpp"]].concat()).0, &["sat:K_"]);
            let args = ["-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "i.cpp"];
            let (found, notes) = kiln(&dir, level, &[&dump[..], &args].concat());
            assert!(notes.contains("from its declaration image"), "{notes}");
            assert_eq!(text.len(), 2 * forms.len());
            assert_eq!(accounts(&found, &["sat:K_"]), text, "level {level}, {definition:?}");
        }
    }
}

/// The key's account in `source` with the definition and without it: a class
/// is counted whatever it was made from, wherever its type comes from and
/// whichever kind of key asks for it.
#[test]
#[allow(clippy::too_many_lines, reason = "one table")]
fn every_class_and_kind_of_key_is_counted() {
    const PARTIAL: &str = "template<class F> struct uf;\n\
        #ifndef FLIP\ntemplate<class A> struct uf<A *> { int x; };\n\
        #else\ntemplate<class A> struct uf<A *>;\n#endif\n";
    const PRIMARY: &str = "#ifndef FLIP\ntemplate<class F> struct uf { int x; };\n\
        #else\ntemplate<class F> struct uf;\n#endif\n";
    const EXPLICIT: &str = "template<class F> struct uf;\n\
        #ifndef FLIP\ntemplate<> struct uf<int *> { int x; };\n\
        #else\ntemplate<> struct uf<int *>;\n#endif\n";
    const MEMBER: &str = "template<class F> struct ou { struct in; };\n\
        #ifndef FLIP\ntemplate<class F> struct ou<F>::in { int x; };\n#endif\n\
        template<class F> struct uf;\n";
    const FRIEND: &str = "struct Tf {};\n\
        template<class T> struct X { int x;\n\
        #ifndef FLIP\nfriend char g2(X *, Tf);\n#endif\n};\n\
        template<class T> X<T> &mkr(T *);\nstruct any { any(...); };\n\
        char (&g2(any, any))[2];\n";
    const NAMED: &str = "requires(T *p) { ++p; typename uf<T>; }";
    let of = |key: &str| format!("bool b = {key};\n");
    let rows: [(&str, &str, String, &str); 13] = [
        (
            "partial",
            PARTIAL,
            format!("template<class T> concept K = {NAMED};\n{}", of("K<uf<int *>>")),
            "sat:K",
        ),
        (
            "primary",
            PRIMARY,
            format!("template<class T> concept K = {NAMED};\n{}", of("K<uf<int *>>")),
            "sat:K",
        ),
        (
            "explicit",
            EXPLICIT,
            format!("template<class T> concept K = {NAMED};\n{}", of("K<uf<int *>>")),
            "sat:K",
        ),
        (
            "member class",
            MEMBER,
            format!("template<class T> concept K = {NAMED};\n{}", of("K<ou<int>::in>")),
            "sat:K",
        ),
        (
            "formed",
            PARTIAL,
            format!(
                "template<class T> concept K = requires(uf<T> *p) {{ ++p; }};\n{}",
                of("K<int *>")
            ),
            "sat:K",
        ),
        (
            "formed in sizeof",
            PARTIAL,
            format!(
                "template<class T> concept K = requires {{ sizeof(uf<T>); }};\n{}",
                of("K<int *>")
            ),
            "sat:K",
        ),
        (
            "type of an operand",
            PARTIAL,
            format!(
                "template<class T> uf<T> &mk();\ntemplate<class T> concept K = requires {{ sizeof(mk<T>()); }};\n{}",
                of("K<int *>")
            ),
            "sat:K",
        ),
        (
            "friend of an operand",
            FRIEND,
            format!(
                "template<class T, class U> concept K = requires(U *q) {{ sizeof(mkr(q)); requires sizeof(g2((X<U> *)0, T())) == 1; }};\n{}",
                of("K<Tf, int>")
            ),
            "sat:K",
        ),
        (
            "complete before",
            PARTIAL,
            format!(
                "#ifndef FLIP\nstatic_assert(sizeof(uf<int *>) == 4);\n#endif\nint n = sizeof(uf<int *> *);\ntemplate<class T> concept K = {NAMED};\n{}",
                of("K<uf<int *>>")
            ),
            "sat:K",
        ),
        (
            "requires-clause",
            PARTIAL,
            format!(
                "template<class T> requires {NAMED} char f(T *);\nchar (&f(...))[2];\n{}",
                of("sizeof(f((uf<int *> *)0)) == 1")
            ),
            "sat:f",
        ),
        (
            "alias",
            PARTIAL,
            format!(
                "template<int> struct I {{}};\ntemplate<class T> using K = I<sizeof(++*(T **)0)>;\ntemplate<class T> char f(K<T> *);\ntemplate<class T> char (&f(...))[2];\n{}",
                of("sizeof(f<uf<int *>>(0)) == 1")
            ),
            "alias:K",
        ),
        (
            "partial specialization",
            PARTIAL,
            format!(
                "template<class...> using vt = void;\ntemplate<class T, class = void> struct K {{ char c[2]; }};\ntemplate<class T> struct K<T, vt<decltype(++*(T **)0)>> {{ char c; }};\n{}",
                of("sizeof(K<uf<int *>>) == 1")
            ),
            "partial:K",
        ),
        (
            "default of a deduction",
            PARTIAL,
            format!(
                "template<class T, class = decltype(++*(T **)0)> char f(T *);\nchar (&f(...))[2];\ntemplate<class T> concept K = requires(T *p) {{ sizeof(char[sizeof(f(p)) == 1 ? 1 : -1]); }};\n{}",
                of("K<uf<int *>>")
            ),
            "sat:K",
        ),
    ];
    let dir = scratch("completion-accounts-kinds");
    let mut wrong = String::new();
    for level in ["22", "19"] {
        for (name, classes, uses, key) in &rows {
            std::fs::write(dir.join("t.cpp"), [*classes, uses].concat()).unwrap();
            for flip in [&[][..], &["-DFLIP"]] {
                let args = [flip, &["-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"]].concat();
                let found = accounts(&kiln(&dir, level, &args).0, &[key]);
                // A failed match or alias need not leave a key.
                if (found.is_empty() && flip.is_empty()) || found.values().any(|a| is_certified(a))
                {
                    let _ = writeln!(wrong, "{name}, level {level} {flip:?}: {found:?}");
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A row that names the class, something in it or a name looked up in it
/// stands for it. An ordinary class is not counted, and neither is a class
/// that only the definition of an ordinary one completes (its base, the type
/// of its member).
#[test]
fn a_named_class_is_not_counted() {
    const SOURCE: &str = "template<class T> struct X { using type = int; int x; static int s; \
        X &operator=(const X &); };\nstruct P { int x; };\n\
        template<class T> concept Member = requires(T &r) { r.x; };\n\
        template<class T> concept Type = requires { typename T::type; };\n\
        template<class T> concept Static = requires { T::s; };\n\
        template<class T> concept Assign = requires(T &r) { r = r; };\n\
        template<class T> concept Ordinary = requires(T *p) { ++p; typename X<T>; };\n\
        struct Q { X<long> m; };\nstruct R : X<char> {};\n\
        template<int> struct I {};\ntemplate<class T> using Inner = I<__is_constructible(T)>;\n\
        using q = Inner<Q>;\nusing r = Inner<R>;\n\
        bool b = Member<X<int>> && Type<X<int>> && Static<X<int>> && Assign<X<int>> && Ordinary<P>;\n";
    let dir = scratch("completion-accounts-named");
    std::fs::write(dir.join("t.cpp"), SOURCE).unwrap();
    for level in ["22", "19"] {
        let dump = kiln(&dir, level, &["-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"]).0;
        let found = accounts(&dump, &["sat:", "alias:"]);
        assert_eq!(found.len(), 7, "{found:?}");
        for (key, account) in found {
            assert!(is_certified(&account), "{key}, level {level}: {account}");
        }
    }
}

/// A constraint of a member that names a typedef of its own class counts that
/// class: the typedef can come from a template, and the key has no row for it
/// (`Tr<T>::type` is a place of `C`). Written directly in the constraint, it
/// has one, and the key keeps its certificate.
#[test]
fn a_typedef_of_the_constraints_own_class_counts() {
    const SOURCE: &str = "template<class T> constexpr bool dc = __is_constructible(T);\n\
        template<class T> struct Tr { using type = T; };\n\
        #ifdef FLIP\nstruct N { N(int); };\n\
        template<> struct Tr<long> { using type = N; };\n#endif\n\
        template<class T> struct C { using own = typename Tr<T>::type;\n\
        C() requires dc<own> = default;\nC(...) requires (!dc<own>) {} };\n\
        template<class T> struct D {\n\
        D() requires dc<typename Tr<T>::type> = default;\n\
        D(...) requires (!dc<typename Tr<T>::type>) {} };\n\
        int n = sizeof(C<long>) + sizeof(D<long>);\n";
    let dir = scratch("completion-accounts-own");
    std::fs::write(dir.join("t.cpp"), SOURCE).unwrap();
    for level in ["22", "19"] {
        let mut answers = Vec::new();
        for flip in [&[][..], &["-DFLIP"]] {
            let args = [flip, &["-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"]].concat();
            let dump = kiln(&dir, level, &args).0;
            for (class, certified) in [("sat:C", false), ("sat:D", true)] {
                let found = accounts(&dump, &[class]);
                assert_eq!(found.len(), 2, "level {level} {flip:?}: {found:?}");
                for (key, account) in &found {
                    assert_eq!(
                        is_certified(account),
                        certified,
                        "{level} {flip:?} {key}: {account}"
                    );
                }
                answers.push(found.values().map(|a| is_unsatisfied(a)).collect::<Vec<_>>());
            }
        }
        // `Tr<long>` turns every answer round.
        assert_ne!(answers[0], answers[2], "level {level}");
        assert_ne!(answers[1], answers[3], "level {level}");
    }
}
