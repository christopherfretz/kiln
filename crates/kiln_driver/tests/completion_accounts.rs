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
static_cast_own_ref -- -- static_cast<T &>(r)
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
/// stands for it. An ordinary class is not counted, with ordinary classes as
/// its member and its base. One with a specialization there is: the argument
/// names the class, not what the specialization says (WP-6366). `Declared` and
/// `Used` look a name up in `W<int>` and complete its base `Y<int>` as well:
/// the first row's entity is a member of `Y<int>`, the second finds the
/// using-declaration there of a member of `Z`.
#[test]
fn a_named_class_is_not_counted() {
    const SOURCE: &str = "template<class T> struct X { using type = int; int x; static int s; \
        X &operator=(const X &); };\nstruct P { int x; };\n\
        template<class T> concept Member = requires(T &r) { r.x; };\n\
        template<class T> concept Type = requires { typename T::type; };\n\
        template<class T> concept Static = requires { T::s; };\n\
        template<class T> concept Assign = requires(T &r) { r = r; };\n\
        template<class T> concept Ordinary = requires(T *p) { ++p; typename X<T>; };\n\
        struct Z { int m; };\ntemplate<class T> struct Y : Z { using Z::m; int x; };\n\
        template<class T> struct W : Y<T> {};\n\
        template<class T> concept Declared = requires(W<T> *p, Y<T> *q) { p->x; ++q; };\n\
        template<class T> concept Used = requires(W<T> *p, Y<T> *q) { p->m; ++q; };\n\
        struct Q { X<long> m; };\nstruct R : X<char> {};\n\
        struct Qo { P m; };\nstruct Ro : P {};\n\
        template<int> struct I {};\ntemplate<class T> using Inner = I<__is_constructible(T)>;\n\
        using q = Inner<Q>;\nusing r = Inner<R>;\nusing qo = Inner<Qo>;\nusing ro = Inner<Ro>;\n\
        bool b = Member<X<int>> && Type<X<int>> && Static<X<int>> && Assign<X<int>> && Ordinary<P>;\n\
        bool c = Declared<int> && Used<int>;\n";
    let dir = scratch("completion-accounts-named");
    std::fs::write(dir.join("t.cpp"), SOURCE).unwrap();
    for level in ["22", "19"] {
        let dump = kiln(&dir, level, &["-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"]).0;
        let found = accounts(&dump, &["sat:", "alias:"]);
        assert_eq!(found.len(), 11, "{found:?}");
        for (key, account) in found {
            let named = key != "alias:Inner<Q>" && key != "alias:Inner<R>";
            assert_eq!(is_certified(&account), named, "{key}, level {level}: {account}");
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

/// What completes a class before the keys of the next two tests ask for it:
/// nothing, a plain question, an object, another key. `CLASSES(M)` lists the
/// classes. No key may depend on it.
const BEFORE: &str = "\
    #define PLAIN(N, ...) constexpr bool plain_##N = __is_final(__VA_ARGS__);\n\
    #define OBJECT(N, ...) struct Holds_##N { __VA_ARGS__ object; };\n\
    template<class T> using Other = int[__is_final(T) ? 1 : 2];\n\
    #define KEY(N, ...) extern Other<__VA_ARGS__> key_##N;\n\
    #if ORDER == 1\nCLASSES(PLAIN)\n#elif ORDER == 2\nCLASSES(OBJECT)\n\
    #elif ORDER == 3\nCLASSES(KEY)\n#endif\n";

/// Whether each key whose text starts with one of `of` is certified in
/// `source`: the same at both levels, with and without `-DFLIP`, in every
/// order of [`BEFORE`].
fn certified_in_any_order(name: &str, source: &str, of: &[&str]) -> BTreeMap<String, bool> {
    let dir = scratch(name);
    std::fs::write(dir.join("t.cpp"), source).unwrap();
    let mut all: Option<BTreeMap<String, bool>> = None;
    for level in ["22", "19"] {
        for flip in ["-DFLIP", "-UFLIP"] {
            for order in ["-DORDER=0", "-DORDER=1", "-DORDER=2", "-DORDER=3"] {
                let args = [flip, order, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"];
                let found: BTreeMap<_, _> = accounts(&kiln(&dir, level, &args).0, of)
                    .into_iter()
                    .map(|(key, account)| (key, is_certified(&account)))
                    .collect();
                let first = all.get_or_insert_with(|| found.clone());
                assert_eq!(*first, found, "level {level} {flip} {order}");
            }
        }
    }
    all.unwrap()
}

/// [temp.inst], [expr.static.cast]. Completing X<int> makes its friend
/// visible. A cached check of the cast must carry that dependency to both
/// readers, even when a different check completed the class first.
#[test]
fn a_cast_to_the_same_class_counts_its_completion_in_any_order() {
    const SOURCE: &str = r"
struct Tag1 { friend constexpr int flag(Tag1); };
template<class T> struct X { T *p;
#ifdef FLIP
    friend constexpr int flag(Tag1) { return 1; }
#endif
};
template<int> struct B {};
template<class U> concept One = BODY;
template<class U, class V> concept A = requires { requires One<U>; typename B<flag(V{})>; };
template<class U, class V> concept A2 = requires { requires One<U>; typename B<flag(V{})>; };
#if ORDER == 1
constexpr bool pre = One<X<int>>;
#elif ORDER == 2
constexpr bool pre = A2<X<int>, Tag1>;
#elif ORDER == 3
static_assert(sizeof(X<int>) > 0);
#endif
constexpr bool a = A<X<int>, Tag1>;
#if ORDER != 2
constexpr bool other = A2<X<int>, Tag1>;
#endif
#ifdef FLIP
static_assert(a);
#else
static_assert(!a);
#endif
";
    let forward = "requires(U &&u) { static_cast<U &&>(u); }";
    for (arg, body) in [
        ("X<int>", "requires(U &u) { static_cast<U &>(u); }"),
        ("X<int>", "requires(U &u) { static_cast<U &&>(u); }"),
        ("X<int>", "requires(U (&a)[2]) { static_cast<U (&)[2]>(a); }"),
        ("X<int> &", forward),
        ("X<int> &&", forward),
        ("X<int> (&)[2]", forward),
    ] {
        let found = certified_in_any_order(
            "completion-accounts-own-cast",
            &SOURCE.replace("BODY", body).replace("X<int>", arg),
            &["sat:One", "sat:A"],
        );
        let expected = [
            format!("sat:One<{arg}>"),
            format!("sat:A<{arg}, Tag1>"),
            format!("sat:A2<{arg}, Tag1>"),
        ];
        assert_eq!(found, expected.map(|key| (key, false)).into(), "{body} with {arg}");
    }
}

/// A trait counts its operand, made from a template, and a class template
/// around such a base: an explicit specialization of `Q` turns every answer
/// round, and neither an alias nor a concept that asks is certified with it
/// or without it. Before WP-6366 every alias over a trait was, and so were
/// the concepts over `noexcept`.
#[test]
fn a_trait_counts_a_specialization_and_one_derived_from_it_in_any_order() {
    const ASKS: [(&str, &str); 12] = [
        ("empty", "__is_empty("),
        ("copyable", "__is_trivially_copyable("),
        ("trivial", "__is_trivial("),
        ("layout", "__is_standard_layout("),
        ("pod", "__is_pod("),
        ("literal", "__is_literal_type("),
        ("polymorphic", "!__is_polymorphic("),
        ("constructible", "__is_constructible("),
        ("destructible", "__is_trivially_destructible("),
        ("final", "!__is_final("),
        ("reference", "!__reference_binds_to_temporary(const int &, "),
        ("noexcept", "noexcept("),
    ];
    let mut source = String::from(
        "struct X { int x; };\ntemplate<class T> struct Q {};\ntemplate<class T> struct R {};\n\
         template<class T> struct G {};\n\
         #ifdef FLIP\ntemplate<> struct Q<X> { int y; Q(int); virtual ~Q(); };\n\
         template<> struct R<X> { R(); };\ntemplate<> struct G<X> final { operator int() const; };\nconstexpr bool yes = false;\n\
         #else\nconstexpr bool yes = true;\n#endif\n\
         template<class T> struct E : Q<T> {};\ntemplate<class T> struct F : R<T> {};\n\
         #define CLASSES(M) M(q, Q<X>) M(e, E<X>) M(r, R<X>) M(f, F<X>) M(g, G<X>)\n",
    );
    source += BEFORE;
    for (n, asks) in ASKS {
        // An operand of `noexcept` has to be valid with both definitions, and
        // nothing derives from a final class; one place is enough for `reference`.
        let (classes, end) = match n {
            "noexcept" => (&["R", "F"][..], "()"),
            "final" | "reference" => (&["G"][..], ""),
            _ => (&["Q", "E"][..], ""),
        };
        for class in classes {
            let _ = write!(
                source,
                "template<class T> using A_{n}_{class} = int[{asks}{class}<T>{end}) ? 1 : 2];\n\
                 template<class T> concept C_{n}_{class} = {asks}{class}<T>{end});\n\
                 static_assert((sizeof(A_{n}_{class}<X>) == sizeof(int)) == yes);\n\
                 static_assert(C_{n}_{class}<X> == yes);\n"
            );
        }
    }
    let found =
        certified_in_any_order("completion-accounts-traits", &source, &["alias:A_", "sat:C_"]);
    assert_eq!(found.len(), 2 * (2 * ASKS.len() - 2), "{found:?}");
    assert!(found.values().all(|&certified| !certified), "{found:?}");
}

/// An ordinary class whose base or member is made from a template: its name
/// does not say which specialization that is, so a trait that reads it
/// counts, for an alias and a partial specialization as for a concept
/// (WP-5645). `Plain` has neither.
#[test]
fn a_trait_counts_a_specialization_inside_of_an_ordinary_class_in_any_order() {
    const SOURCE: &str = "struct X { int x; };\ntemplate<class T> struct Q {};\n\
        #ifdef FLIP\ntemplate<> struct Q<X> { int y; Q(int); };\n\
        constexpr bool yes = false;\n#else\nconstexpr bool yes = true;\n#endif\n\
        struct Plain {};\nstruct Base : Q<X> {};\nstruct Mem { Q<X> m; };\n\
        #define CLASSES(M) M(p, Plain) M(b, Base) M(m, Mem)\n";
    let mut source = [SOURCE, BEFORE].concat();
    source += "template<int> struct I { static constexpr bool v = false; };\n\
        template<> struct I<1> { static constexpr bool v = true; };\n\
        template<bool> struct On;\ntemplate<> struct On<true> { using t = void; };\n";
    for (n, asks) in [("Con", "__is_constructible(T)"), ("Emp", "__is_empty(T)")] {
        let _ = write!(
            source,
            "template<class T> using A{n} = I<{asks} ? 1 : 2>;\n\
             template<class T> concept C{n} = {asks};\n\
             template<class T, class = void> struct P{n} {{ static constexpr bool v = false; }};\n\
             template<class T> struct P{n}<T, typename On<{asks}>::t> {{\n\
             static constexpr bool v = true; }};\n\
             static_assert(A{n}<Plain>::v && C{n}<Plain> && P{n}<Plain>::v);\n\
             static_assert(A{n}<Base>::v == yes && C{n}<Base> == yes && P{n}<Base>::v == yes);\n"
        );
    }
    source += "static_assert(ACon<Mem>::v == yes && CCon<Mem> == yes && PCon<Mem>::v == yes);\n";
    let found = certified_in_any_order(
        "completion-accounts-ordinary",
        &source,
        &["alias:ACon", "alias:AEmp", "partial:P", "sat:C"],
    );
    let expected = [
        ("alias:ACon<Base>", false),
        ("alias:ACon<Mem>", false),
        ("alias:ACon<Plain>", true),
        ("alias:AEmp<Base>", false),
        ("alias:AEmp<Plain>", true),
        ("partial:PCon<Base, void>", false),
        ("partial:PCon<Mem, void>", false),
        ("partial:PCon<Plain, void>", true),
        ("partial:PEmp<Base, void>", false),
        ("partial:PEmp<Plain, void>", true),
        ("sat:CCon<Base>", false),
        ("sat:CCon<Mem>", false),
        // It can choose a constructor, which no row says.
        ("sat:CCon<Plain>", false),
        ("sat:CEmp<Base>", false),
    ];
    assert_eq!(found, expected.map(|(key, certified)| (key.to_owned(), certified)).into());
}

/// Pointers, `nullptr`, braces and enumerations. A pointer to a
/// specialization is not read, and neither is a class behind a pointer
/// operand unless another operand is made of a different class: the
/// specialization of `Q` gives `Base` its base. An enumeration whose
/// underlying type a template chooses counts.
#[test]
fn a_trait_reads_behind_a_pointer_only_for_another_class_in_any_order() {
    const SOURCE: &str = "struct X { int x; };\nstruct Far {};\ntemplate<class T> struct Q {};\n\
        template<class T> struct U { using type = int; };\n\
        #ifdef FLIP\ntemplate<> struct Q<X> : Far { int y; };\n\
        template<> struct U<X> { using type = long; };\n\
        constexpr bool yes = false;\n#else\nconstexpr bool yes = true;\n#endif\n\
        struct Base : Q<X> {};\nstruct Ptr { Q<X> *m; };\nstruct Null { Q<X> *m = nullptr; int i{}; };\n\
        enum Clean : int {};\nenum Made : U<X>::type {};\n\
        #define CLASSES(M) M(p, Ptr) M(n, Null) M(b, Base)\n";
    const ASKS: &str = "template<int> struct I { static constexpr bool v = false; };\n\
        template<> struct I<1> { static constexpr bool v = true; };\n\
        template<class T> using Con = I<__is_constructible(T) ? 1 : 2>;\n\
        template<class T, class V> using To = I<__is_convertible(T, V) ? 1 : 2>;\n\
        template<class T, class V> using Asg = I<__is_assignable(T, V) ? 1 : 2>;\n\
        static_assert(Con<Ptr>::v && Con<Null>::v && To<Base *, Base *>::v);\n\
        static_assert(To<Base *, const void *>::v && To<Base *, Far *>::v != yes);\n\
        static_assert(To<Clean, int>::v && Asg<int &, Clean>::v);\n\
        static_assert(To<Made, int>::v && Asg<int &, Made>::v);\n";
    let found = certified_in_any_order(
        "completion-accounts-pointers",
        &[SOURCE, BEFORE, ASKS].concat(),
        &["alias:Con", "alias:To", "alias:Asg"],
    );
    let expected = [
        ("alias:Con<Ptr>", true),
        ("alias:Con<Null>", true),
        ("alias:To<Base *, Base *>", true),
        ("alias:To<Base *, const void *>", true),
        ("alias:To<Base *, Far *>", false),
        ("alias:To<Clean, int>", true),
        ("alias:To<Made, int>", false),
        ("alias:Asg<int &, Clean>", true),
        ("alias:Asg<int &, Made>", false),
    ];
    assert_eq!(found, expected.map(|(key, certified)| (key.to_owned(), certified)).into());
}

/// The class at the end of an operand is found through an array, an array of
/// unknown bound, an rvalue reference and a pointer to member, and the
/// specialization of `Q` turns each of those answers round. A pointer to member
/// is a pointer: converted to its own type it does not read the class. The
/// first operand of `__is_base_of` is not read either.
#[test]
fn a_trait_reads_the_class_at_the_end_of_an_operand_in_any_order() {
    const SOURCE: &str = "struct X { int x; };\nstruct Far {};\nstruct Alone {};\n\
        template<class T> struct Q {};\n\
        #ifdef FLIP\ntemplate<> struct Q<X> : Far { ~Q() {} };\nconstexpr bool yes = false;\n\
        #else\nconstexpr bool yes = true;\n#endif\n\
        struct Der : Q<X> {};\n#define CLASSES(M) M(q, Q<X>) M(d, Der)\n";
    const ASKS: &str = "template<int> struct I { static constexpr bool v = false; };\n\
        template<> struct I<1> { static constexpr bool v = true; };\n\
        template<class T> using Copy = I<__is_trivially_copyable(T) ? 1 : 2>;\n\
        template<class T, class V> using To = I<__is_convertible(T, V) ? 1 : 2>;\n\
        template<class T, class V> using Base = I<__is_base_of(T, V) ? 1 : 2>;\n\
        static_assert(Copy<Der[2]>::v == yes && Copy<Der[]>::v == yes);\n\
        static_assert(To<Der &&, Far &&>::v != yes);\n\
        static_assert(To<int Far::*, int Der::*>::v != yes);\n\
        static_assert(To<int Der::*, int Der::*>::v && !Base<Der, Alone>::v);\n";
    let found = certified_in_any_order(
        "completion-accounts-ends",
        &[SOURCE, BEFORE, ASKS].concat(),
        &["alias:Copy", "alias:To", "alias:Base"],
    );
    let expected = [
        ("alias:Copy<Der[2]>", false),
        ("alias:Copy<Der[]>", false),
        ("alias:To<Der &&, Far &&>", false),
        ("alias:To<int Far::*, int Der::*>", false),
        ("alias:To<int Der::*, int Der::*>", true),
        ("alias:Base<Der, Alone>", true),
    ];
    assert_eq!(found, expected.map(|(key, certified)| (key.to_owned(), certified)).into());
}

/// A member that is a reference to a specialization counts for every trait
/// except the listed ones, whose answer cannot depend on what the class behind
/// the reference is (spec/ast.md §18.14.11). A specialization of `Q` changes
/// the answer of the other traits here, where `turns` is asserted, or they
/// count because they are not on the list. A trait that is new to the compiler
/// is not on the list either.
#[test]
fn a_reference_member_counts_for_every_trait_that_is_not_listed_in_any_order() {
    const SOURCE: &str = "struct X { int x; };\nstruct Far {};\n\
        template<class T> struct Q { using type = int; };\n\
        #ifdef FLIP\ntemplate<> struct Q<X> : Far { Q(int) noexcept; ~Q(); int y;\n\
        virtual void f(); using type = long; };\nconstexpr bool turns = true;\n\
        #else\nconstexpr bool turns = false;\n#endif\n\
        struct Ref { const Q<X> &m; };\nstruct Rv { Q<X> &&m; };\nstruct Deep { Ref r; };\n\
        struct Sub : Ref {};\nstruct Set { Set &operator=(const Q<X> &) noexcept; };\n\
        struct To { operator const Q<X> &() const noexcept; };\n\
        struct Call { void operator()(const Q<X> &) noexcept; };\n\
        struct Int { operator const Q<X>::type &() const; };\n\
        #define CLASSES(M) M(a, Ref) M(b, Rv) M(c, Deep) M(d, Sub) M(e, Set) M(f, To) \\\n\
        M(g, Call) M(h, Int)\n";
    // The answer without and with the specialization, and the trait.
    let listed = [
        ("false", "__is_empty(T)"),
        ("true", "__is_aggregate(T)"),
        ("false", "__is_final(T)"),
        ("false", "__is_polymorphic(T)"),
        ("false", "__is_standard_layout(T)"),
        ("false", "__is_base_of(Far, T)"),
        ("false", "__builtin_is_virtual_base_of(Far, T)"),
        ("false", "__is_pointer_interconvertible_base_of(Far, T)"),
    ];
    let counted = [
        ("Ref", "turns", "__is_constructible(T, int)"),
        ("Rv", "turns", "__is_constructible(T, int)"),
        ("Ref", "turns", "__is_nothrow_constructible(T, int)"),
        ("Ref", "false", "__is_trivially_constructible(T, int)"),
        ("Set", "turns", "__is_assignable(T &, int)"),
        ("Set", "turns", "__is_nothrow_assignable(T &, int)"),
        ("Set", "false", "__is_trivially_assignable(T &, int)"),
        ("To", "turns", "__is_convertible(T, const Far &)"),
        ("To", "turns", "__is_nothrow_convertible(T, const Far &)"),
        ("Call", "turns", "__is_invocable(T, int)"),
        ("Call", "turns", "__is_nothrow_invocable(T, int)"),
        ("Int", "turns", "__reference_binds_to_temporary(const int &, T)"),
        ("Int", "turns", "__reference_constructs_from_temporary(const int &, T)"),
        ("Int", "turns", "__reference_converts_from_temporary(const int &, T)"),
        ("Ref", "true", "__is_trivially_copyable(T)"),
        ("Ref", "true", "__is_trivially_destructible(T)"),
        ("Ref", "false", "__is_abstract(T)"),
        ("Deep", "true", "__is_destructible(T)"),
        ("Sub", "true", "__is_destructible(T)"),
    ];
    let mut asks = "template<bool> struct I {};\n".to_owned();
    let mut expected = BTreeMap::new();
    let classes = ["Ref", "Rv", "Deep", "Sub"];
    let listed = listed.iter().flat_map(|&(v, t)| classes.map(|c| (c, v, t, true)));
    let counted = counted.iter().map(|&(c, v, t)| (c, v, t, false));
    for (n, (class, value, asked, certified)) in listed.chain(counted).enumerate() {
        let _ = writeln!(
            asks,
            "template<class T> using K{n} = I<{asked}>;\n\
             static_assert(__is_same(K{n}<{class}>, I<{value}>));"
        );
        let _ = expected.insert(format!("alias:K{n}<{class}>"), certified);
    }
    let found = certified_in_any_order(
        "completion-accounts-references",
        &[SOURCE, BEFORE, &asks].concat(),
        &["alias:K"],
    );
    assert_eq!(found, expected);
}

/// KNOWN FALSE (WP-5786). At 19 an earlier use of the alias can hide
/// the completion from the reader, whose answer depends on that friend.
#[test]
fn a_cast_in_an_alias_can_leave_the_reader_wrongly_certified() {
    let dir = scratch("completion-accounts-cast-alias");
    let source = r"
struct Tag1 { friend constexpr int flag(Tag1); };
template<class T> struct X { T *p;
#ifdef FLIP
    friend constexpr int flag(Tag1) { return 1; }
#endif
};
template<int> struct B {};
template<class U> using R = decltype(static_cast<U &>(*static_cast<U *>(nullptr)));
template<class U, class V> concept A = requires { typename R<U>; typename B<flag(V{})>; };
using Pre = R<X<int>>;
constexpr bool a = A<X<int>, Tag1>;
#ifdef FLIP
static_assert(a);
#else
static_assert(!a);
#endif
";
    std::fs::write(dir.join("t.cpp"), source).unwrap();
    for level in ["22", "19"] {
        for flip in ["-DFLIP", "-UFLIP"] {
            let args = [flip, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"];
            let found = accounts(&kiln(&dir, level, &args).0, &["sat:A"]);
            let account = &found["sat:A<X<int>, Tag1>"];
            assert_eq!(
                is_certified(account),
                level == "19" && flip == "-DFLIP",
                "{level} {flip}: {account}"
            );
        }
    }
}

/// KNOWN FALSE, to be cured by WP-5834: a trait that stands where the alias
/// only reaches it. The initializer of a variable or a static data member, a
/// default template argument, a base clause and the signature of a called
/// function template complete `Q<X>`, a specialization of `Q` changes each
/// answer (the static assertions), and every key here is certified with it and
/// without it. The test says what holds today, so that the change is seen.
#[test]
fn a_trait_in_a_place_with_a_key_of_its_own_is_wrongly_certified_in_any_order() {
    const SOURCE: &str = "struct X { int x; };\ntemplate<class T> struct Q {};\n\
        #ifdef FLIP\ntemplate<> struct Q<X> { int y; };\nconstexpr int n = 2;\n\
        #else\nconstexpr int n = 1;\n#endif\n#define CLASSES(M) M(q, Q<X>)\n";
    const PLACES: &str = "\
        template<class T> constexpr bool var = __is_empty(Q<T>);\n\
        template<class T> using Var = int[var<T> ? 1 : 2];\n\
        static_assert(sizeof(Var<X>) == n * sizeof(int));\n\
        template<class T, bool b = __is_empty(Q<T>)> struct Def { static constexpr bool v = b; };\n\
        template<class T> using Dfl = int[Def<T>::v ? 1 : 2];\n\
        static_assert(sizeof(Dfl<X>) == n * sizeof(int));\n\
        template<class T> struct Mem { static constexpr bool v = __is_empty(Q<T>); };\n\
        template<class T> using Mbr = int[Mem<T>::v ? 1 : 2];\n\
        static_assert(sizeof(Mbr<X>) == n * sizeof(int));\n\
        template<bool b> struct B { char c[b ? 1 : 2]; };\n\
        template<class T> struct A : B<__is_empty(Q<T>)> {};\n\
        template<class T> using Bas = A<T>;\nstatic_assert(sizeof(Bas<X>) == n);\n\
        template<class T> auto sig(T *) -> int (*)[__is_empty(Q<T>) ? 1 : 2];\n\
        template<class T> using Sig = decltype(sig((T *)nullptr));\n\
        static_assert(sizeof(*Sig<X>()) == n * sizeof(int));\n";
    let found = certified_in_any_order(
        "completion-accounts-places-of-a-trait",
        &[SOURCE, BEFORE, PLACES].concat(),
        &[
            "alias:Var",
            "alias:Dfl",
            "alias:Mbr",
            "alias:Bas",
            "alias:Sig",
            "var-init:",
            "default:",
            "base-clause:",
        ],
    );
    let expected = [
        ("alias:Var<X>", true),
        ("var-init:var<X>", true),
        ("alias:Dfl<X>", true),
        ("default:Def<X>#1", true),
        ("default:Def<type-parameter-0-0>#1", true),
        ("alias:Mbr<X>", true),
        ("var-init:Mem::v<X>", true),
        ("alias:Bas<X>", true),
        ("base-clause:A<X>", true),
        ("alias:Sig<X>", true),
    ];
    assert_eq!(found, expected.map(|(key, certified)| (key.to_owned(), certified)).into());
}

/// KNOWN FALSE, to be cured by WP-5834: a trait in an alias that does not
/// depend on a parameter of it. A specialization of `Q` changes both answers
/// (the static assertions), and both keys are certified with it and without
/// it. The same question over the parameter, and `sizeof`, count.
#[test]
fn a_trait_that_does_not_depend_on_the_alias_is_wrongly_certified_in_any_order() {
    const SOURCE: &str = "template<int> struct I {};\nstruct X { int x; };\n\
        template<class T> struct Q {};\n\
        #ifdef FLIP\ntemplate<> struct Q<X> { int y; };\nconstexpr int n = 2;\n\
        #else\nconstexpr int n = 1;\n#endif\nstruct B : Q<X> {};\n\
        #define CLASSES(M) M(q, Q<X>) M(b, B)\n";
    const ASKS: &str = "\
        template<class U> using Direct = I<__is_empty(Q<X>) ? 1 : 2>;\n\
        template<class U> using Derived = I<__is_empty(B) ? 1 : 2>;\n\
        template<class U> using Size = I<sizeof(Q<X>) == 1 ? 1 : 2>;\n\
        template<class U> using Asked = I<__is_empty(Q<U>) ? 1 : 2>;\n\
        static_assert(__is_same(Direct<int>, I<n>) && __is_same(Derived<int>, I<n>));\n\
        static_assert(__is_same(Size<int>, I<n>) && __is_same(Asked<X>, I<n>));\n";
    let found = certified_in_any_order(
        "completion-accounts-not-dependent",
        &[SOURCE, BEFORE, ASKS].concat(),
        &["alias:Direct", "alias:Derived", "alias:Size", "alias:Asked"],
    );
    let expected = [
        ("alias:Direct<int>", true),
        ("alias:Derived<int>", true),
        ("alias:Size<int>", false),
        ("alias:Asked<X>", false),
    ];
    assert_eq!(found, expected.map(|(key, certified)| (key.to_owned(), certified)).into());
}

/// The key of a variable template's initializer is not recorded when it
/// counts. That is older than WP-6366, as `Sized<H>` shows, whose `sizeof`
/// always counted; `Asked<Ask<H>>` is one that WP-6366 adds. Each key that
/// reads such a variable carries the count itself, so none is certified. A
/// reader that is no key (a function body) has nothing to tell it.
#[test]
fn an_initializer_that_counts_has_no_key_and_its_readers_count() {
    const SOURCE: &str = "template<class T> struct Q {};\n\
        #ifdef FLIP\ntemplate<> struct Q<int> { int i; };\nconstexpr bool same = false;\n\
        #else\nconstexpr bool same = true;\n#endif\n\
        template<bool B> struct K { static constexpr bool value = B; };\n\
        template<bool B, class R> struct If {};\n\
        template<class R> struct If<true, R> { using type = R; };\n\
        struct H { [[no_unique_address]] Q<int> q; };\nstruct O {};\n\
        template<class T> using Trait = K<__is_empty(T)>;\n\
        template<class T> struct Ask : Trait<T> {};\n\
        template<class B, class = typename If<B::value, int>::type> K<true> all(int);\n\
        template<class B> K<false> all(...);\n\
        template<class B> struct And : decltype(all<B>(0)) {};\n\
        template<class T> struct Size : K<sizeof(T) == 1> {};\n\
        template<class B> constexpr bool Asked = And<B>::value;\n\
        template<class T> constexpr bool Sized = Size<T>::value;\n\
        template<class T> using Alias = K<Asked<Ask<T>>>;\n\
        template<class T> using AliasSized = K<Sized<T>>;\n\
        template<class T> struct Base : K<Asked<Ask<T>>> {};\n\
        template<class T, bool B = Asked<Ask<T>>> struct Default : K<B> {};\n\
        template<class T, class = int> struct Partial : K<false> {};\n\
        template<class T> struct Partial<T, typename If<Asked<Ask<T>>, int>::type> : K<true> {};\n\
        template<class T> constexpr bool body() { return Asked<Ask<T>>; }\n\
        template<class T> constexpr bool every = Alias<T>::value && AliasSized<T>::value\n\
        && Base<T>::value && Default<T>::value && Partial<T>::value && body<T>();\n\
        static_assert(every<O> && every<H> == same);\n";
    let dir = scratch("completion-accounts-initializer");
    std::fs::write(dir.join("t.cpp"), SOURCE).unwrap();
    let readers = [
        "alias:Alias<",
        "alias:AliasSized<",
        "base-clause:Base<",
        "default:Default<",
        "partial:Partial<",
    ];
    let of = [&readers[..], &["var-init:Asked<", "var-init:Sized<"]]
        .concat()
        .iter()
        .map(|key| key.trim_end_matches('<'))
        .collect::<Vec<_>>();
    for level in ["22", "19"] {
        let found = |flip: &str| {
            accounts(
                &kiln(&dir, level, &[flip, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"]).0,
                &of,
            )
        };
        let plain = found("-UFLIP");
        for reader in readers {
            let account = |class: &str| {
                let mut of_class = plain.iter().filter(|(key, _)| {
                    key.starts_with(reader) && key[reader.len()..].starts_with(class)
                });
                let (_, account) =
                    of_class.next().unwrap_or_else(|| panic!("{reader}{class}: {plain:?}"));
                assert!(of_class.next().is_none(), "{reader}{class}: {plain:?}");
                account
            };
            assert!(account("H").contains("unaccounted=1 cert=0"), "{level} {reader}: {plain:?}");
            assert!(is_certified(account("O")), "{level} {reader}: {plain:?}");
        }
        for (key, recorded) in [
            ("var-init:Asked<Ask<H>>", false),
            ("var-init:Asked<Ask<O>>", true),
            ("var-init:Sized<H>", false),
            ("var-init:Sized<O>", true),
        ] {
            assert_eq!(plain.contains_key(key), recorded, "{level} {key}: {plain:?}");
        }
        let flipped = found("-DFLIP");
        for (key, account) in flipped.iter().filter(|(key, _)| key.contains('H')) {
            assert!(!is_certified(account), "{level} {key} {account}");
        }
    }
}
