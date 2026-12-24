//! Where a counted miss of a substitution key stands (spec/ast.md §18.14.15,
//! "Where a miss stands", WP-6254): every key with `unaccounted-misses=` has
//! a `miss-at=` line, and no other key has one, from text, a precompiled
//! header and a module file.

#![forbid(unsafe_code)]

mod scratch;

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
    let header = own.concat();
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
        file("h.h", header.clone());
        file("u.cpp", unit.to_owned());
        let included = run(&[&DUMP, &["-include", "h.h", "u.cpp"]]);
        assert!(missing(&included, level) >= PLACED.len(), "{included:#?}");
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
