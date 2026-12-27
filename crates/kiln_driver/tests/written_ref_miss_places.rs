//! Where a counted miss of a substitution key stands (spec/ast.md §18.14.15,
//! "Where a miss stands", WP-6254): every key with `unaccounted-misses=` has
//! a `miss-at=` line, and no other key has one, from text, a precompiled
//! header and a module file.

#![forbid(unsafe_code)]

mod scratch;
mod std_headers;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

/// `K<int>` completes with an open lookup: its size is that of a deduced
/// return type whose body calls `pick`. So a key that completes it takes a
/// miss.
const COMMON: &str = "\
template <class T> auto au(T t) { return pick(t); }
struct P { };
inline int pick(P) { return 50; }
struct Q : P { };
template <class T> struct K { char c[sizeof(au(T()))]; };
template <> struct K<int> { char c[sizeof(au(Q()))]; };
struct Base { };
template <class T> int operator<<(Base &, const T &);
template <class T, class U> concept Same = __is_same(T, U);
template <class T, class U> inline constexpr bool same_v = __is_same(T, U);
template <class T, class U> concept To = __is_convertible_to(T, U);
template <class T> struct Id { using type = T; };
";

/// The miss count and the places of one key.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Key {
    misses: u32,
    cert: String,
    /// Position and word of each `miss-at=` line.
    at: Vec<(String, String)>,
}

fn kiln(dir: &Path, args: &[&[&str]]) -> (bool, BTreeMap<String, Key>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--driver-mode=g++", "-w", "-fkiln-written-ref-keys"])
        .args(args.concat())
        .current_dir(dir)
        .output()
        .unwrap();
    let mut keys: BTreeMap<String, Key> = BTreeMap::new();
    for line in String::from_utf8(out.stdout).unwrap().lines() {
        let Some(line) = line.strip_prefix("keys  key=") else { continue };
        if let Some((k, n)) = line.split_once(" unaccounted-misses=") {
            keys.entry(k.to_owned()).or_default().misses = n.parse().unwrap();
        } else if let Some((k, r)) = line.split_once(" miss-at=") {
            let (at, word) = r.split_once(" reason=").unwrap();
            let at = at.rsplit_once('/').map_or(at, |x| x.1);
            keys.entry(k.to_owned()).or_default().at.push((at.to_owned(), word.to_owned()));
        } else if let Some((k, r)) = line.split_once(" rows=") {
            keys.entry(k.to_owned()).or_default().cert = r.rsplit_once("cert=").unwrap().1.into();
        }
    }
    (out.status.success(), keys, String::from_utf8_lossy(&out.stderr).into_owned())
}

const DUMP: [&str; 2] = ["-fsyntax-only", "-fkiln-dump-written-refs"];

/// How many keys have a miss. Each of them names a place, and no other key
/// does.
fn missing(keys: &BTreeMap<String, Key>, tag: &str) -> usize {
    for (name, k) in keys {
        assert_eq!(k.misses == 0, k.at.is_empty(), "{tag}: {name}: {k:?}");
        assert!(k.misses == 0 || k.cert == "0", "{tag}: {name}: {k:?}");
    }
    keys.values().filter(|k| k.misses != 0).count()
}

/// A program, the key whose misses are looked at, and the marked text (`@`)
/// where the miss must stand with the word.
struct Placed {
    name: &'static str,
    text: &'static str,
    key: &'static str,
    word: &'static str,
}

const PLACED: [Placed; 14] = [
    // A negated requirement whose call converts its argument.
    Placed {
        name: "negated-requirement",
        text: "template <class T> concept Free = !requires (T t) { @hit(t); };
namespace n { struct E { int v; }; int hit(const K<int> &); }
bool r = Free<n::E>;",
        key: "sat:Free@",
        word: "miss-in-requirement",
    },
    Placed {
        name: "trait",
        text: "template <class T> concept Conv = @__is_convertible_to(T, const K<int> &);
struct E { int v; };
bool r = Conv<E>;",
        key: "sat:Conv@",
        word: "miss-in-trait",
    },
    Placed {
        name: "atom",
        text: "template <class T> concept Big = @sizeof(K<T>) == 4;
bool r = Big<int>;",
        key: "sat:Big@",
        word: "miss-in-value",
    },
    // An alias whose clause has a named operand and a requirement with an
    // overloaded `<<`.
    Placed {
        name: "stream-insertion",
        text: "template <class S> concept Stream = __is_class(S) && (!same_v<S, Base>)
  && requires (S *s, Base *b) { b = s; };
template <class S, class T> requires Stream<S> && requires (S &s, const T &t) { @s << t; }
using Ins = S &&;
struct Str : Base { };
struct E { };
int operator<<(Str &, const K<int> &);
template <class S, class T> concept Has = requires { typename Ins<S, T>; };
bool r = Has<Str, E>;",
        key: "Ins@",
        word: "miss-in-requirement",
    },
    // Partial specializations that ask for a nested type of an alias, in the
    // plain, the negated and the last operand.
    Placed {
        name: "partial-first",
        text: "template <class I> struct Tr { static constexpr int n = sizeof(K<I>); };
template <class I> struct Con;
template <class I> requires requires { requires @(Tr<I>::n != 0); }
struct Con<I> { using type = I; };
template <class I> using Cat = typename Con<I>::type;
Cat<int> r;",
        key: "sat:Con@",
        word: "miss-in-requirement",
    },
    Placed {
        name: "partial-second",
        text: "template <class I> struct Tr { char c[sizeof(K<I>)]; };
template <class I> struct Con;
template <class I> requires (!requires { @typename Tr<I>::ic; }
    && requires { sizeof(Tr<I>); })
struct Con<I> { using type = I; };
template <class I> using Cat = typename Con<I>::type;
Cat<int> r;",
        key: "sat:Con@",
        word: "miss-in-requirement",
    },
    Placed {
        name: "partial-third",
        text: "template <class I> struct Tr { };
template <class I> concept Prim = @sizeof(K<I>) != 0;
template <class I> struct Con;
template <class I> requires (!requires { typename Tr<I>::ic; }
    && !requires { typename Tr<I>::cat; } && Prim<I>)
struct Con<I> { using type = I; };
template <class I> using Cat = typename Con<I>::type;
Cat<int> r;",
        key: "sat:Prim@",
        word: "miss-in-value",
    },
    // The converting constructor of a view: a value, a concept, a second
    // concept behind them, and a negated conversion.
    Placed {
        name: "view-concept",
        text: "template <class R> concept Range = requires (R &r) { @begin(r); };
template <class R> concept Sized = Range<R> && requires (R &r) { size(r); };
template <class C> struct View {
  template <class R, class D = typename Id<R>::type>
    requires (!same_v<D, View>) && Range<R> && Sized<R>
  View(R &&);
  View(...);
};
namespace n { struct E { int v; }; int begin(const K<int> &); int begin(E &); int size(E &); }
View<char> r{n::E()};",
        key: "sat:Range@",
        word: "miss-in-requirement",
    },
    Placed {
        name: "view-sized",
        text: "template <class R> concept Range = requires (R &r) { begin(r); };
template <class R> concept Sized = Range<R> && requires (R &r) { @size(r); };
template <class C> struct View {
  template <class R, class D = typename Id<R>::type>
    requires (!same_v<D, View>) && Range<R> && Sized<R>
  View(R &&);
  View(...);
};
namespace n { struct E { int v; }; int begin(E &); int size(const K<int> &); int size(E &); }
View<char> r{n::E()};",
        key: "sat:Sized@",
        word: "miss-in-requirement",
    },
    // A swap that both a call and a class-or-enum test guard.
    Placed {
        name: "adl-swap",
        text: "template <class T> concept ClassOrEnum = __is_class(T) || __is_enum(T);
template <class T, class U> concept Swap = (ClassOrEnum<T> || ClassOrEnum<U>)
  && requires (T &&t, U &&u) { @exchange(static_cast<T &&>(t), static_cast<U &&>(u)); };
namespace n { struct E { int v; }; void exchange(const K<int> &, const K<int> &); }
bool r = Swap<n::E, n::E>;",
        key: "sat:Swap@",
        word: "miss-in-requirement",
    },
    Placed {
        name: "compare",
        text: "template <class T, class U> concept Ordered = requires (const T &t, const U &u) {
  { @t < u } -> To<bool>;
  { u > t } -> To<bool>;
};
struct E { int v; };
bool operator<(const E &, const K<int> &);
bool operator>(const E &, const E &);
bool r = Ordered<E, E>;",
        key: "sat:Ordered@",
        word: "miss-in-requirement",
    },
    Placed {
        name: "pointer-compare",
        text: "template <class T, class U> concept Builtin = requires (T &&t, U &&u) { t == u; }
  && To<T, const volatile void *>
  && !requires (T &&t, U &&u) { @operator==(static_cast<T &&>(t), static_cast<U &&>(u)); };
struct E { int v; };
bool operator==(const E &, const E &);
bool operator==(const K<int> &, E *);
bool r = Builtin<E *, E *>;",
        key: "sat:Builtin@",
        word: "miss-in-requirement",
    },
    Placed {
        name: "static-member",
        text: "template <class T> struct Sz { static constexpr int n = sizeof(K<T>); };
template <class T> concept Four = @Sz<T>::n == 4;
bool r = Four<int>;",
        key: "sat:Four@",
        word: "miss-in-constraint",
    },
    // No place inside is known: the template's name stands in.
    Placed {
        name: "alias",
        text: "template <class T> using @First = decltype(K<T>().c[0]);
bool r = sizeof(First<int>) == 1;",
        key: "alias:First@",
        word: "miss-in-key",
    },
];

#[test]
fn a_miss_names_its_place() {
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for p in &PLACED {
            let dir = scratch(&format!("miss-{}", p.name));
            let source = format!("{COMMON}{}\n", p.text);
            let tag = format!("{}, {level}", p.name);
            let mark = source.find('@').unwrap();
            let line = source[..mark].matches('\n').count() + 1;
            let column = mark - source[..mark].rfind('\n').unwrap();
            fs::write(dir.join("u.cpp"), source.replacen('@', "", 1)).unwrap();
            let (ok, keys, err) = kiln(&dir, &[&["-std=c++20", level, "u.cpp"], &DUMP]);
            assert!(ok, "{tag}: {err}");
            assert_ne!(missing(&keys, &tag), 0, "{tag}: {keys:#?}");
            let want = (format!("{line}:{column}"), p.word.to_owned());
            let has = |(k, v): (&String, &Key)| k.contains(p.key) && v.at.contains(&want);
            assert!(keys.iter().any(has), "{tag}: {want:?}: {keys:#?}");
        }
    }
}

/// The dump of a unit that takes everything from a precompiled header or a
/// module file has the same misses at the same places as the text.
#[test]
fn carried() {
    // Each program in a namespace of its own; the text of the last one is
    // in the unit, so that carried templates also take new misses.
    let own: Vec<String> = PLACED
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let text = p.text.replacen('@', "", 1);
            format!("namespace u{i} {{\n{COMMON}{text}\n}}\n")
        })
        .collect();
    // A class template declared first in another file.
    let forward = "namespace fwd { template <class T> struct S; }\n";
    let header = format!(
        "#include \"f.h\"\n{}namespace fwd {{\n{COMMON}struct E {{ int v; }};
template <bool> struct Bo {{ }};
template <class T> struct S : Bo<__is_convertible_to(T, const K<int> &)> {{ }};
inline S<E> s;\n}}\n",
        own.concat()
    );
    let unit = "\
namespace late { struct E { int v; }; int hit(const u0::K<int> &); }
namespace late { bool free = u0::Free<E>; bool conv = u1::Conv<E>; }
";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let dir = scratch("miss-carried");
        let file = |name: &str, text: String| fs::write(dir.join(name), text).unwrap();
        let run = |args: &[&[&str]]| {
            let (ok, keys, err) = kiln(&dir, &[&["-std=c++20", level], &args.concat()]);
            assert!(ok, "{level}: {err}");
            keys
        };
        file("f.h", forward.to_owned());
        file("h.h", header.clone());
        file("u.cpp", unit.to_owned());
        let included = run(&[&DUMP, &["-include", "h.h", "u.cpp"]]);
        assert!(missing(&included, level) > PLACED.len(), "{included:#?}");
        let base = included.iter().find(|x| x.0.contains("base-clause:fwd::S@")).unwrap();
        assert_eq!(base.1.at.len(), 1, "{level}: {base:?}");
        assert_eq!(base.1.at[0].1, "miss-in-trait", "{level}: {base:?}");
        let _ = run(&[&["-x", "c++-header", "h.h", "-o", "h.pch"]]);
        let carried = run(&[&DUMP, &["-include-pch", "h.pch", "u.cpp"]]);
        assert_eq!(included, carried, "precompiled header, {level}");

        // The same lines in both forms, so that the positions agree.
        file("m.cppm", format!("\n\n{header}"));
        file("t.cpp", format!("#include \"m.cppm\"\n{unit}"));
        let included = run(&[&DUMP, &["t.cpp"]]);
        file("m.cppm", format!("export module m;\nexport {{\n{header}}}\n"));
        file("t.cpp", format!("import m;\n{unit}"));
        for image in [&["-fkiln-bmi-image"][..], &[]] {
            let _ = run(&[image, &["--precompile", "m.cppm", "-o", "m.pcm"]]);
            let carried = run(&[&DUMP, image, &["-fmodule-file=m=m.pcm", "t.cpp"]]);
            let _ = missing(&carried, "module");
            // What the unit does not reach is not in its dump.
            for (name, k) in &carried {
                assert_eq!(included.get(name), Some(k), "module {image:?}, {level}: {name}");
            }
            assert!(carried.values().any(|k| k.misses != 0), "{image:?}, {level}");
        }
    }
}

/// The places of the misses of the key whose text begins with `key`, from a
/// unit `u.cpp` beside a header `h.h`; each with its file.
fn places(tag: &str, header: &str, unit: &str, key: &str, level: &str) -> Vec<String> {
    let dir = scratch(tag);
    fs::write(dir.join("h.h"), header).unwrap();
    fs::write(dir.join("u.cpp"), unit).unwrap();
    let level = format!("-fclang-compat={level}");
    let (ok, keys, err) = kiln(&dir, &[&["-std=c++20", &level, "u.cpp"], &DUMP]);
    assert!(ok, "{tag}: {err}");
    let _ = missing(&keys, tag);
    let of: Vec<&Key> = keys.iter().filter(|(k, _)| k.starts_with(key)).map(|x| x.1).collect();
    // A key with nothing to say has no line.
    assert!(of.len() <= 1, "{tag}: {key}: {keys:#?}");
    of.iter().flat_map(|k| &k.at).map(|(at, word)| format!("{at} {word}")).collect()
}

/// `unit` without its marks `%`, and the lines expected at them: the word of
/// each mark is the next one of `words`.
fn marked(unit: &str, words: &[&str]) -> (String, Vec<String>) {
    let mut want = Vec::new();
    for (i, line) in unit.lines().enumerate() {
        for (n, (at, _)) in line.match_indices('%').enumerate() {
            want.push(format!("{}:{} {}", i + 1, at + 1 - n, words[want.len()]));
        }
    }
    assert_eq!(want.len(), words.len(), "{unit}");
    (unit.replace('%', ""), want)
}

/// A place that cannot be printed, in another file or written by a macro,
/// does not hide the one around it that can.
#[test]
fn a_hidden_place_gives_way() {
    let macros = "#define CONV(T) __is_convertible_to(T, const K<int> &)
#define SIZE(T) sizeof(K<T>)
";
    let header = "#pragma once
template <class T, class U> inline constexpr bool conv_v = __is_convertible_to(T, U);
template <class T, class U> concept Into = __is_convertible_to(T, U);
template <class T> inline constexpr int size_v = sizeof(K<int>) + sizeof(T);
";
    let programs: [(&str, &str, &[&str]); 8] = [
        // The trait, or the value, is written by a macro.
        ("macro-atom", "template <class T> concept C = %!CONV(T);", &["miss-in-constraint"]),
        (
            "macro-requirement",
            "template <class T> concept C = %requires (T t) { t.v; requires %!CONV(T); };",
            &["miss-in-constraint", "miss-in-requirement"],
        ),
        (
            "macro-value",
            "template <class T> concept C = %(SIZE(int) + sizeof(T)) > 0;",
            &["miss-in-constraint"],
        ),
        (
            "macro-value-requirement",
            "template <class T> concept C = requires (T t) { t.v; requires %(SIZE(int) + sizeof(T) > 0); };",
            &["miss-in-requirement"],
        ),
        // A place inside the requirement does not hide it.
        (
            "macro-value-beside-trait",
            "template <class T> concept C = %requires (T t) { t.v;
  requires %(%__is_convertible_to(T, const K<int> &) || SIZE(int) + sizeof(T) > 0); };",
            &["miss-in-constraint", "miss-in-requirement", "miss-in-trait"],
        ),
        // The trait, or the value, stands in the header.
        (
            "header-value",
            "template <class T> concept C = sizeof(T) == 4 && %size_v<T> != 5;",
            &["miss-in-value"],
        ),
        (
            "header-variable",
            "template <class T> concept C = sizeof(T) == 4 && %!conv_v<T, const K<int> &>;",
            &["miss-in-constraint"],
        ),
        // Unlike header-variable, the conversion trait here has its own
        // satisfaction key (§18.14.11, "Constraints that select without a
        // token"). C has no counted miss, hence no places (§18.14.15).
        (
            "header-concept",
            "template <class T> concept C = requires (T t) { { t } -> Into<const K<int> &>; };",
            &[],
        ),
    ];
    for level in ["22", "19"] {
        for (name, text, words) in programs {
            let tag = format!("miss-hidden-{name}-{level}");
            let unit = format!(
                "{COMMON}{macros}#include \"h.h\"\nstruct E {{ int v; }};\n{text}\nbool r = C<E>;\n"
            );
            let (unit, want) = marked(&unit, words);
            assert_eq!(places(&tag, header, &unit, "sat:C@", level), want, "{tag}");
            if name == "header-concept" {
                let delegated = places(&tag, header, &unit, "sat:Into@", level);
                assert_eq!(delegated, ["h.h:3:44 miss-in-trait"], "{tag}");
            }
        }
    }
}

/// A place in another template of the same file, which the key's own text
/// reads, does not hide the one in that text.
#[test]
fn a_place_in_another_template() {
    let programs: [(&str, &str, &str, &[&str]); 2] = [
        (
            "constraint",
            "template <class T, class U> inline constexpr bool conv_v = %__is_convertible_to(T, U);
template <class T> concept C = sizeof(T) == 4 && %!conv_v<T, const K<int> &>;
bool r = C<E>;",
            "sat:C@",
            &["miss-in-trait", "miss-in-constraint"],
        ),
        (
            "requirement",
            "template <class T, class U> inline constexpr bool conv_v = %__is_convertible_to(T, U);
template <class T> concept C = %requires (T t) { t.v; requires %!conv_v<T, const K<int> &>; };
bool r = C<E>;",
            "sat:C@",
            &["miss-in-trait", "miss-in-constraint", "miss-in-requirement"],
        ),
    ];
    for level in ["22", "19"] {
        for (name, text, key, words) in programs {
            let tag = format!("miss-elsewhere-{name}-{level}");
            let unit = format!("{COMMON}struct E {{ int v; }};\n{text}\n");
            let (unit, want) = marked(&unit, words);
            let got = places(&tag, "", &unit, key, level);
            assert_eq!(got, want, "{tag}");
        }
    }
}

/// A template declared first in another file keeps the places in the file of
/// its definition, and `miss-in-key` stands where the key's text does.
#[test]
fn a_forward_declaration_in_a_header() {
    let header = format!(
        "{COMMON}struct E {{ int v; }};
template <bool> struct Bo {{ }};
template <class> struct Of {{ }};
template <class T> struct S;
template <class T, class U = decltype(K<T>().c[0])> struct D;
template <class T, class U = Bo<__is_convertible_to(T, const K<int> &)>> struct Tr;
"
    );
    for level in ["22", "19"] {
        let at = |name: &str, text: &str, key: &str| {
            let unit = format!("#include \"h.h\"\n{text}\n");
            places(&format!("miss-forward-{name}-{level}"), &header, &unit, key, level)
        };
        let trait_ = "template <class T> struct S : Bo<__is_convertible_to(T, const K<int> &)> { };
S<E> s;";
        assert_eq!(at("trait", trait_, "base-clause:S@2:27<E>"), ["2:34 miss-in-trait"], "{level}");
        let value = "template <class T> struct S : Bo<sizeof(K<T>) == 5> { };\nS<int> s;";
        assert_eq!(
            at("value", value, "base-clause:S@2:27<int>"),
            ["2:34 miss-in-value"],
            "{level}"
        );
        // The fallback names the declaration that the key's text names.
        let key = "template <class T> struct S : Of<decltype(K<T>().c[0])> { };\nS<int> s;";
        assert_eq!(at("key", key, "base-clause:S@2:27<int>"), ["2:27 miss-in-key"], "{level}");
        // The position of a default argument's key is its own.
        let default = "template <class T, class U> struct D { };\nD<int> d;";
        let own = "default:D@h.h:";
        let got = at("default", default, own);
        let line = header.lines().position(|l| l.contains("struct D;")).unwrap() + 1;
        assert_eq!(got.len(), 1, "{level}: {got:?}");
        assert!(got[0].starts_with(&format!("h.h:{line}:")), "{level}: {got:?}");
        assert!(got[0].ends_with(" miss-in-key"), "{level}: {got:?}");
        // Each declaration keeps the places of its own file.
        let both = "template <class T, class U> struct Tr : Bo<__is_convertible_to(T, const K<int> &)> { };\nTr<E> t;";
        assert_eq!(at("both", both, "base-clause:Tr@2:36<"), ["2:44 miss-in-trait"], "{level}");
        let line = header.lines().position(|l| l.contains("struct Tr;")).unwrap() + 1;
        let place = format!("h.h:{line}:33 miss-in-trait");
        assert_eq!(at("both-default", both, "default:Tr@h.h:"), [place], "{level}");
    }
}

/// A miss that a key takes when it opens does not hide those behind it.
#[test]
fn a_miss_at_the_start_hides_none() {
    let programs = [
        ("trait", "requires %!%__is_convertible_to(T, const K<int> &);", "miss-in-trait"),
        ("call", "%hit(t);", ""),
    ];
    for level in ["22", "19"] {
        for (name, text, word) in programs {
            let unit = format!(
                "{COMMON}struct E {{ int v; }};
int hit(const K<int> &);
int hit(E);
template <class T> concept C = %requires (T t) {{
  sizeof(K<int>) > 0;
  {text}
}};
bool r = C<E>;
"
            );
            let words = ["miss-in-constraint", "miss-in-requirement", word];
            let words = if word.is_empty() { &words[..2] } else { &words };
            let (unit, want) = marked(&unit, words);
            let got = places(&format!("miss-start-{name}-{level}"), "", &unit, "sat:C@", level);
            assert_eq!(got, want, "{name}, {level}");
        }
    }
}

/// The places of a key with a miss are a superset: a place met in a rejected
/// deduction, one behind the key's text, and a value inside a constraint are
/// printed beside the parts that contain them. A key without a miss has none.
#[test]
fn places_are_a_superset() {
    const DEFAULT: &str =
        "template <class U, class = decltype(K<int>().c[0])> int d(U, int); int d(...);\n";
    const CLASS: &str =
        "struct Cv { template <class U, class = decltype(K<int>().c[0])> Cv(U, int); Cv(...); };\n";
    const MEMBER: &str = "template <class T> struct D { bool b; \
        constexpr D() : b(__is_convertible_to(T, const K<int> &)) {} };\n";
    let behind = "template <class T> concept C = %requires (T t) { %d(&t); };
namespace n { struct Z { template <class U, bool = %__is_convertible_to(U, const K<int> &)> Z(U *); }; int d(Z); }
bool r = C<n::E>;";
    let before = "namespace n { struct Z { template <class U, bool = %__is_convertible_to(U, const K<int> &)> Z(U *); }; int d(Z); }
template <class T> concept C = %requires (T t) { %d(&t); };
bool r = C<n::E>;";
    let programs: [(&str, String, &[&str]); 10] = [
        (
            "rejected",
            format!("{DEFAULT}template <class T> concept C = %requires (T t) {{ %d(t, t); }};\nbool r = C<E>;"),
            &["miss-in-constraint", "miss-in-requirement"],
        ),
        (
            "rejected-behind-a-miss",
            format!(
                "{DEFAULT}template <class T> concept C = %requires (T t) {{ requires %sizeof(K<int>) > 0; %d(t, t); }};\nbool r = C<E>;"
            ),
            &["miss-in-constraint", "miss-in-value", "miss-in-requirement"],
        ),
        // The trait can select without a token (§18.14.11) even though
        // this constructor loses. The one miss gives both places.
        (
            "trait-rejected-constructor",
            format!(
                "{CLASS}template <class T> concept C = %requires {{ requires %__is_constructible(Cv, T, T); }};\nbool r = C<E>;"
            ),
            &["miss-in-constraint", "miss-in-trait"],
        ),
        // The row for E::v accounts for the whole check.
        (
            "no-miss",
            "template <class T> concept C = requires (T t) { t.v; };\nbool r = C<E>;".to_owned(),
            &[],
        ),
        (
            "trait-behind-a-miss",
            format!(
                "{CLASS}template <class T> concept C = %requires {{ requires %sizeof(K<int>) > 0; requires %__is_constructible(Cv, T, T); }};\nbool r = C<E>;"
            ),
            &["miss-in-constraint", "miss-in-value", "miss-in-trait"],
        ),
        ("behind-the-key", behind.to_owned(), &["miss-in-constraint", "miss-in-requirement", "miss-in-trait"]),
        ("before-the-key", before.to_owned(), &["miss-in-trait", "miss-in-constraint", "miss-in-requirement"]),
        (
            "value-in-a-constraint",
            format!("{MEMBER}template <class T> concept C = %!%D<T>{{}}.b;\nbool r = C<E>;"),
            &["miss-in-constraint", "miss-in-value"],
        ),
        // Substituting the first nested constraint defines D<E>'s constructor
        // while both watches are open. Its one miss has all three places.
        // The second requirement reads g without a miss and adds none.
        (
            "value-beside-another",
            format!(
                "{MEMBER}template <class T> constexpr bool g() {{ return sizeof(T) > 0; }}\n#define G g<T>()
template <class T> concept C = %requires {{ requires %!%D<T>{{}}.b; requires !!G; }};\nbool r = C<E>;"
            ),
            &["miss-in-constraint", "miss-in-requirement", "miss-in-value"],
        ),
        // The requirement is written by a macro, so the constraint is named.
        (
            "hidden-requirement",
            format!(
                "{MEMBER}#define R(T) requires {{ requires !D<T>{{}}.b; }}
template <class T> concept C = %requires {{ requires R(T); }};\nbool r = C<E>;"
            ),
            &["miss-in-constraint"],
        ),
    ];
    for level in ["22", "19"] {
        for (name, text, words) in &programs {
            let tag = format!("miss-superset-{name}-{level}");
            let unit = format!(
                "{COMMON}struct E {{ int v; }};\nnamespace n {{ struct E {{ int v; }}; }}\n{text}\n"
            );
            let (unit, want) = marked(&unit, words);
            let got = places(&tag, "", &unit, "sat:C@", level);
            assert_eq!(got, want, "{tag}");
        }
    }
}

/// The lines of a key with places in two files come in the order of the files
/// that declare its template, from every carrier. The template is declared in
/// the header and defined in the unit; also a member template of a class
/// template, whose own declaration has the places of the unit.
#[test]
fn places_in_two_files() {
    let header = format!(
        "{COMMON}struct E {{ int v; }};
template <bool> struct Bo {{ }};
template <class T, class U> constexpr bool conv_v = __is_convertible_to(T, U);
template <class T> struct F2;
template <class U> struct O {{ template <class T> struct M; }};
"
    );
    let unit = "\
template <class T> struct F2 : Bo<conv_v<T, const K<int> &> || __is_convertible_to(T, const K<int> &)> { };
F2<E> f2;
template <class U> template <class T> struct O<U>::M : Bo<__is_convertible_to(T, const K<int> &)> { };
O<char>::M<E> m;
";
    let line = header.lines().position(|l| l.contains("conv_v =")).unwrap() + 1;
    let want = [
        ("base-clause:F2@", vec![format!("h.h:{line}:53"), "2:64".to_owned()]),
        ("base-clause:O<char>::M@", vec!["4:59".to_owned()]),
    ];
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let dir = scratch("miss-two-files");
        fs::write(dir.join("h.h"), &header).unwrap();
        let run = |tag: &str, first: &str, make: &[&str], take: &[&str]| {
            let tag = format!("{tag}, {level}");
            fs::write(dir.join("u.cpp"), format!("{first}\n{unit}")).unwrap();
            if !make.is_empty() {
                let (ok, _, err) = kiln(&dir, &[&["-std=c++20", level], make]);
                assert!(ok, "{tag}: {err}");
            }
            let (ok, keys, err) = kiln(&dir, &[&["-std=c++20", level, "u.cpp"], take, &DUMP]);
            assert!(ok, "{tag}: {err}");
            let _ = missing(&keys, &tag);
            for (key, want) in &want {
                let of: Vec<_> = keys.iter().filter(|(k, _)| k.starts_with(key)).collect();
                assert_eq!(of.len(), 1, "{tag}: {key}: {keys:#?}");
                let got: Vec<_> = of[0].1.at.iter().map(|x| x.0.clone()).collect();
                assert_eq!(&got, want, "{tag}: {of:?}");
                assert!(of[0].1.at.iter().all(|x| x.1 == "miss-in-trait"), "{tag}: {of:?}");
            }
        };
        run("text", "#include \"h.h\"", &[], &[]);
        run("forced", "", &[], &["-include", "h.h"]);
        run("pch", "", &["-x", "c++-header", "h.h", "-o", "h.pch"], &["-include-pch", "h.pch"]);
        for (kind, image) in [("1", &[][..]), ("2", &[]), ("2", &["-fkiln-bmi-image"])] {
            let kind = format!("-fkiln-bmi-kind={kind}");
            let make = [&["-fmodule-header", "h.h", "-o", "h.pcm", kind.as_str()], image].concat();
            let take = [&["-fmodule-file=h.pcm"], image].concat();
            run(&format!("{kind} {image:?}"), "import \"h.h\";", &make, &take);
        }
    }
}

/// A miss that a base clause gets with a class whose definition has a rejected
/// attempt without a key (`L` is a closure type) stands at the trait that
/// reads the class, whether or not the class was complete before.
#[test]
fn a_queued_miss_stands_at_its_trait() {
    const COMMON: &str = "\
template <class T, class L = decltype([]{})> auto miss_fn(int) -> typename T::missing;
template <class T> long miss_fn(...);
template <int N> struct B { };
struct Tag { };
";
    let classes = [
        ("alias", "using mt = decltype(miss_fn<T>(0));"),
        ("member", "char c[sizeof(miss_fn<T>(0))];"),
        ("function", "static int f(char (*)[sizeof(miss_fn<T>(0))]);"),
    ];
    for level in ["22", "19"] {
        for (name, body) in classes {
            for before in ["", "int n = sizeof(R<Tag>);"] {
                let unit = format!(
                    "{COMMON}template <class T> struct R {{ {body} }};\n{before}\n\
                     template <class T> struct D : B<__is_empty(R<T>)> {{ }};\nint r = sizeof(D<Tag>);\n"
                );
                let tag = format!("miss-queued-{name}-{}-{level}", before.len());
                let got = places(&tag, "", &unit, "base-clause:D@", level);
                assert_eq!(got, ["7:33 miss-in-trait"], "{tag}");
            }
        }
    }
}

/// Every standard header of library `lib`, in one unit: every key with a miss
/// names a place, in C++20 and C++23 and at both levels.
fn every_standard_header(lib: &str, dir: &str) {
    let dir = scratch(dir);
    fs::write(dir.join("u.cpp"), std_headers::every_header()).unwrap();
    if !std_headers::libraries().contains(&lib) {
        return;
    }
    for std in ["-std=gnu++20", "-std=gnu++23"] {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let tag = format!("{lib} {std} {level}");
            let (ok, keys, err) = kiln(&dir, &[&[lib, std, level, "u.cpp"], &DUMP]);
            assert!(ok, "{tag}: {err}");
            assert_ne!(missing(&keys, &tag), 0, "{tag}");
        }
    }
}

#[test]
fn every_header_of_libstdcxx() {
    every_standard_header("-stdlib=libstdc++", "miss-libstdcxx");
}

#[test]
fn every_header_of_libcxx() {
    every_standard_header("-stdlib=libc++", "miss-libcxx");
}

/// No key of the host's headers has a miss without a place, in C++20 and
/// C++23.
#[test]
fn standard_headers() {
    for (std, level) in [("20", "22"), ("20", "19"), ("23", "22"), ("23", "19")] {
        let dir = scratch(&format!("miss-std-{std}-{level}"));
        let (std, level) = (format!("-std=gnu++{std}"), format!("-fclang-compat={level}"));
        let text = "\
#include <iterator>
#include <ostream>
#include <string_view>
#include <vector>
struct E { };
std::ostream &operator<<(std::ostream &, const E &);
void put(std::ostream &o) { std::move(o) << E() << 1; }
std::string_view of(const std::vector<char> &v) { return std::string_view(v.begin(), v.end()); }
bool same(std::vector<bool> &v) { return v.begin() == v.end(); }
";
        fs::write(dir.join("u.cpp"), text).unwrap();
        let (ok, keys, err) = kiln(&dir, &[&[std.as_str(), &level, "u.cpp"], &DUMP]);
        if !ok {
            eprintln!("no usable standard library, skipped: {err}");
            return;
        }
        assert!(missing(&keys, &format!("{std} {level}")) != 0, "{std} {level}");
    }
}
