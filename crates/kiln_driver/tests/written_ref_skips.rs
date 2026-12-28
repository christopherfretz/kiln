//! What a substitution key skipped (spec/ast.md §18.14.15, WP-5745): the
//! count, the words, and above all where the word `rest-of-declaration` is
//! NOT given. The word is a claim that every supported compiler leaves the
//! place alone too, so each pair of a failure kind and a form it is given for
//! has a program here whose skipped text is a hard error when evaluated.

#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

const REST: &str = "rest-of-declaration";
/// The words that do not count: spec/ast.md §18.14.15, "Behind a failure".
const BEHIND: [&str; 3] = [REST, "pack-element-after-failed", "needs-failed-operand"];

/// `Trap<T>` is a hard error when it is instantiated.
const COMMON: &str = "\
template <class T> struct Trap { static_assert(sizeof(T) == 0, \"TRAP\"); using type = int; \
static constexpr int v = 0; static constexpr bool b = true; };
template <bool, class T = void> struct ei {};
template <class T> struct ei<true, T> { using type = T; };
template <bool B, class T = void> using eit = typename ei<B, T>::type;
template <class T> struct Box {};
template <class...> struct List {};
template <class T> int del(T) = delete;
template <signed char> struct ic { using type = int; };
class Closed { using type = int; };
struct Open {};
struct Abstract { virtual void g() = 0; };
struct Incomplete;
template <class T> struct Hard { static_assert(sizeof(T) == 0, \"TRAP\"); };
enum Plain {};
enum class Scoped {};
template <class T> struct Tag {};
template <class T, class U> struct As { using type = U; };
template <class T> using Id = T;
struct Any { template <class T> operator T(); };
";

/// The functions every form falls back to.
const COMMON_OF_KIND: &str = "int f(...);\ntemplate <class...> int f(...);\n";

/// The state of one key as the dump prints it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Key {
    cert: String,
    unaccounted: String,
    /// The places left out that are nothing but a template parameter, from
    /// the key's first line.
    parameter_only: u32,
    /// The places behind the failure that do not count, from the same line.
    behind: u32,
    skipped: Option<String>,
    unrecorded: Option<String>,
    text_only: bool,
    through: bool,
    /// The words of all places, counted or behind the failure.
    reasons: BTreeMap<String, u32>,
    at: Vec<(String, String)>,
    /// What the certificate leaves out, by reason.
    exempt: BTreeMap<String, u32>,
}

fn dump(tag: &str, source: &str, std: &str, level: u32) -> String {
    let (ok, out, err) = run(tag, source, std, level);
    assert!(ok, "{tag}, C++{std}, level {level}: {err}\n{source}");
    out
}

/// Whether the compilation succeeded, the dump and the diagnostics.
fn run(tag: &str, source: &str, std: &str, level: u32) -> (bool, String, String) {
    let dir = scratch(tag);
    let path = dir.join("unit.cpp");
    fs::write(&path, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-w", "-fsyntax-only"])
        .args(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg(format!("-std=c++{std}"))
        .arg(format!("-fclang-compat={level}"))
        .arg(&path)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), String::from_utf8(out.stdout).unwrap(), err)
}

/// The keys of `dump` by their text, without the location prefix of a
/// position.
fn keys(dump: &str) -> BTreeMap<String, Key> {
    let mut out: BTreeMap<String, Key> = BTreeMap::new();
    for line in dump.lines() {
        let Some(line) = line.strip_prefix("keys  key=") else { continue };
        let word = |name: &str| {
            line.rsplit_once(&format!(" {name}="))
                .map(|(_, v)| v.split(' ').next().unwrap().to_owned())
        };
        let text = |name: &str| line.split_once(&format!(" {name}=")).map(|(k, _)| k.to_owned());
        if let Some(k) = text("exempt") {
            let v = word("exempt").unwrap();
            let (r, n) = v.rsplit_once(':').unwrap();
            out.entry(k).or_default().exempt.insert(r.to_owned(), n.parse().unwrap());
        } else if let Some(k) = text("skipped-reason") {
            let v = word("skipped-reason").unwrap();
            let (r, n) = v.rsplit_once(':').unwrap();
            out.entry(k).or_default().reasons.insert(r.to_owned(), n.parse().unwrap());
        } else if let Some(k) = text("skipped-at") {
            let at = word("skipped-at").unwrap();
            let at = at.rsplit_once('/').map_or(at.as_str(), |x| x.1);
            let key = out.entry(k).or_default();
            let reason = word("reason").unwrap();
            if BEHIND.contains(&reason.as_str()) {
                *key.reasons.entry(reason.clone()).or_default() += 1;
            }
            key.at.push((at.to_owned(), reason));
        } else if let Some(k) = text("skipped") {
            let key = out.entry(k).or_default();
            key.skipped = word("skipped");
            key.unrecorded = word("unrecorded");
            key.text_only = word("text-only").as_deref() == Some("1");
            key.through = word("through").as_deref() == Some("1");
        } else if let (Some(k), Some(cert)) = (text("rows"), word("cert")) {
            let key = out.entry(k).or_default();
            key.cert = cert;
            key.unaccounted = word("unaccounted").unwrap();
            key.parameter_only = word("parameter-only").map_or(0, |n| n.parse().unwrap());
            key.behind = word("behind-failure").map_or(0, |n| n.parse().unwrap());
        }
    }
    out
}

impl Key {
    /// Whether the key is certified exactly when every place it left out is
    /// behind its failure, and says how many are.
    fn cert_fits(&self) -> bool {
        let behind: u32 = BEHIND.iter().filter_map(|w| self.reasons.get(*w)).sum();
        let all = self.reasons.values().sum::<u32>();
        self.behind == behind && (self.cert == "1") == (all == behind)
    }
}

/// The one key of `source` whose text holds `mark` and that skipped
/// something of its own.
fn skipping_key(tag: &str, source: &str, std: &str, level: u32, mark: &str) -> Key {
    let dump = dump(tag, source, std, level);
    let mut found: Vec<(String, Key)> = keys(&dump)
        .into_iter()
        .filter(|(k, v)| k.contains(mark) && !v.reasons.is_empty())
        .collect();
    assert_eq!(found.len(), 1, "{tag}, C++{std}, level {level}: {found:#?}\n{source}");
    let (_, key) = found.pop().unwrap();
    assert!(key.cert_fits(), "{tag}: {key:?}");
    key
}

/// Whether every skipped place of `key` has the word.
fn has_word(key: &Key) -> bool {
    key.reasons.keys().eq([REST])
}

/// The failure kinds the word is given for, each a type of the failed part:
/// a missing nested type, the one of a disabled `enable_if`, and one in a
/// type that is no class.
const KINDS: [(&str, &str, &str); 19] = [
    ("enable_if", "typename ei<sizeof(T) == 1>::type", "int"),
    ("enable_if_alias", "eit<sizeof(T) == 1>", "int"),
    ("no_member", "typename T::type", "Open"),
    ("no_member_of_template", "typename Box<T>::type", "int"),
    ("fundamental", "typename T::type", "int"),
    ("fundamental_cv", "typename T::type", "const volatile int"),
    ("void", "typename T::type", "void"),
    ("nullptr_t", "typename T::type", "decltype(nullptr)"),
    ("pointer", "typename T::type", "Open *"),
    ("pointer_cv", "typename T::type", "Open *const"),
    ("reference", "typename T::type", "Open &"),
    ("rvalue_reference", "typename T::type", "Open &&"),
    ("array", "typename T::type", "Open[2]"),
    ("function", "typename T::type", "Open()"),
    ("member_pointer", "typename T::type", "int Open::*"),
    ("member_function_pointer", "typename T::type", "int (Open::*)()"),
    ("enumeration", "typename T::type", "Plain"),
    ("scoped_enumeration", "typename T::type", "Scoped"),
    ("scoped_enumeration_cv", "typename T::type", "const Scoped"),
];

/// Every form the word is given for: `FAIL` fails for `ARG`, the trap stands
/// behind it.
const FORMS: [(&str, &str, &str); 19] = [
    (
        "param_param",
        "17",
        "template <class T> int f(Tag<T>, FAIL * = 0, typename Trap<T>::type = 0);\nint x = f(Tag<ARG>());",
    ),
    (
        "param_two_params",
        "17",
        "template <class T> int f(Tag<T>, FAIL * = 0, int = 0, typename Trap<T>::type = 0, char (*)[Trap<T>::v] = 0);\nint x = f(Tag<ARG>());",
    ),
    (
        "param_sizeof",
        "17",
        "template <class T> int f(Tag<T>, FAIL * = 0, char (*)[sizeof(Trap<T>)] = 0);\nint x = f(Tag<ARG>());",
    ),
    (
        "param_pack",
        "17",
        "template <class T, class... P> int f(List<T, P...>, FAIL * = 0, typename Trap<P>::type...);\nint x = f(List<ARG, int>(), 0, 1);",
    ),
    (
        "param_trailing_return",
        "17",
        "template <class T> auto f(Tag<T>, FAIL * = 0) -> typename Trap<T>::type;\nint x = f(Tag<ARG>());",
    ),
    (
        "return_param",
        "17",
        "template <class T> FAIL f(Tag<T>, typename Trap<T>::type * = 0);\nint x = f(Tag<ARG>());",
    ),
    (
        "default_default",
        "17",
        "template <class T, class = FAIL, class = typename Trap<T>::type> int f(Tag<T>);\nint x = f(Tag<ARG>());",
    ),
    (
        "default_param",
        "17",
        "template <class T, class = FAIL> int f(Tag<T>, typename Trap<T>::type = 0);\nint x = f(Tag<ARG>());",
    ),
    (
        "default_return",
        "17",
        "template <class T, class = FAIL> typename Trap<T>::type f(Tag<T>);\nint x = f(Tag<ARG>());",
    ),
    (
        "default_trailing_return",
        "17",
        "template <class T, class = FAIL> auto f(Tag<T>) -> typename Trap<T>::type;\nint x = f(Tag<ARG>());",
    ),
    (
        "default_nttp_type",
        "17",
        "template <class T, class = FAIL, typename Trap<T>::type = 0> int f(Tag<T>);\nint x = f(Tag<ARG>());",
    ),
    (
        "nttp_type_default",
        "17",
        "template <class T, FAIL * = nullptr, class = typename Trap<T>::type> int f(Tag<T>);\nint x = f(Tag<ARG>());",
    ),
    (
        "constructor",
        "17",
        "struct R { R(...); template <class T> R(Tag<T>, FAIL * = nullptr, typename Trap<T>::type * = nullptr) {} };\nR r{Tag<ARG>()};",
    ),
    (
        "ctad",
        "17",
        "template <class A> struct R { R(A, ...); template <class T> R(A, Tag<T>, FAIL * = nullptr, typename Trap<T>::type * = nullptr) {} };\nR r(1, Tag<ARG>());",
    ),
    (
        "guide",
        "17",
        "template <class A> struct R { R(...); }; template <class T> R(Tag<T>, FAIL * = nullptr, typename Trap<T>::type * = nullptr) -> R<T>; R(...) -> R<int>;\nR r{Tag<ARG>()};",
    ),
    (
        "class_member",
        "17",
        "template <class S> struct M { template <class T> static int f(Tag<T>, FAIL * = 0, typename Trap<T>::type = 0); static int f(...); };\nint x = M<char>::f(Tag<ARG>());",
    ),
    (
        "generic_lambda",
        "20",
        "int x = [](auto g) { return requires { g(Tag<ARG>()); } ? 1 : 2; }([]<class T>(Tag<T>, FAIL * = 0, typename Trap<T>::type = 0) { return 1; });",
    ),
    (
        "conversion",
        "17",
        "struct S { operator Tag<ARG> *(); template <class T, class = FAIL, class = typename Trap<T>::type> operator Tag<T> *(); };\nTag<ARG> *p = S();",
    ),
    (
        "box_behind",
        "17",
        "template <class T> int f(Tag<T>, FAIL * = 0, Trap<T> * = 0);\nint x = f(Tag<ARG>());",
    ),
];

/// Each pair of a form and a kind, one form to a unit, a namespace for each
/// kind.
#[test]
fn rest_of_declaration_forms() {
    let mut wrong = Vec::new();
    for (form, std, text) in FORMS {
        let mut source = COMMON.to_owned();
        for (i, (_, fail, arg)) in KINDS.iter().enumerate() {
            let text = text.replace("FAIL", fail).replace("ARG", arg);
            writeln!(source, "namespace n{i} {{\n{COMMON_OF_KIND}{text}\n}}").unwrap();
        }
        for level in [19, 22] {
            let tag = format!("skips-{form}-{level}");
            let dump = dump(&tag, &source, std, level);
            let found: Vec<(String, Key)> =
                keys(&dump).into_iter().filter(|(_, v)| !v.reasons.is_empty()).collect();
            for (k, v) in &found {
                if v.cert != "1" || !v.cert_fits() || !has_word(v) {
                    wrong.push(format!("{tag}: {k}: {v:?}"));
                }
            }
            for (i, (kind, ..)) in KINDS.iter().enumerate() {
                let of_kind = format!("n{i}::");
                if form != "generic_lambda" && !found.iter().any(|(k, _)| k.contains(&of_kind)) {
                    wrong.push(format!("{tag}: no key for {kind}"));
                }
            }
            if found.len() < KINDS.len() {
                wrong.push(format!("{tag}: {} keys", found.len()));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The kinds and forms without the word: some compiler goes on there, or
/// nobody showed that none does.
#[test]
fn no_word_without_evidence() {
    let programs = [
        // Another kind of failure in front of a form that has the word.
        (
            "deleted",
            "17",
            "template <class T> int f(T t, decltype(del(t)) = 0, typename Box<T>::type * = 0);\nint x = f(1);",
        ),
        // The place that failed is where kiln stops; a compiler that narrows
        // goes on, and kiln too: the first of two failures decides.
        (
            "narrowing_argument",
            "17",
            "struct Big { static constexpr int n = 1000; };\ntemplate <class T> int f(T, typename ic<T::n>::type = 0, typename Box<T>::type * = 0, typename Box<T>::type = 0);\nint x = f(Big());",
        ),
        (
            "narrowing_braces",
            "17",
            "struct Big { static constexpr int n = 1000; };\ntemplate <class T> int f(T, decltype((signed char){T::n}) = 0, typename Box<T>::type * = 0, typename Box<T>::type = 0);\nint x = f(Big());",
        ),
        (
            "deleted_in_default",
            "17",
            "template <class T, class = decltype(del(T())), class = typename Box<T>::type> int f(T);\nint x = f(1);",
        ),
        // A name that is no type name, in a type that is no class.
        (
            "value_of_int",
            "17",
            "template <class T> int f(T, char (*)[T::value] = 0, typename Box<T>::type * = 0);\nint x = f(1);",
        ),
        (
            "template_of_int",
            "17",
            "template <class T> int f(T, typename T::template X<int> * = 0, typename Box<T>::type * = 0);\nint x = f(1);",
        ),
        (
            "decltype_of_int",
            "17",
            "template <class T> int f(T, decltype(T::x) * = 0, typename Box<T>::type * = 0);\nint x = f(1);",
        ),
        (
            "no_member",
            "17",
            "template <class T> int f(T, decltype(T().nope) = 0, typename Box<T>::type * = 0);\nint x = f(Open());",
        ),
        // The failed parameter is the only one: what is left stands in it.
        (
            "same_parameter",
            "17",
            "template <class T> int f(T, ei<T::nope && Box<T>::v, typename Box<T>::type> * = 0);\nint x = f(Open());",
        ),
        // Not shown yet.
        (
            "explicit_arguments",
            "17",
            "template <class T> int f(T, typename T::type * = 0, typename Box<T>::type = 0);\nint x = f<Open>(Open());",
        ),
        (
            "pack_behind_default",
            "17",
            "template <class T, class... P, class = typename T::type> int f(List<T, P...>, typename Box<P>::type...);\nint x = f(List<Open, int>(), 0);",
        ),
        (
            "constraint_behind_default",
            "20",
            "template <class T, class = typename T::type> int f(T) requires (Box<T>::v);\nint x = f(Open());",
        ),
    ];
    for (name, std, text) in programs {
        for level in [19, 22] {
            let tag = format!("skips-none-{name}-{level}");
            let key = skipping_key(
                &tag,
                &format!("{COMMON}{COMMON_OF_KIND}{text}\n"),
                std,
                level,
                "deduce:",
            );
            assert!(key.reasons.contains_key("unknown"), "{tag}: {key:?}");
            // A place is told apart in the pack's program and, for the operator
            // around the failure, in the one with a single parameter.
            let words = usize::from(["pack_behind_default", "same_parameter"].contains(&name));
            assert_eq!(key.reasons.len(), 1 + words, "{tag}: {key:?}");
        }
    }
    // Clang 19 checks the constraints behind the signature, the others in
    // front of it.
    let source = format!(
        "{COMMON}{COMMON_OF_KIND}template <class T> int f(T, typename T::type * = 0) requires (Box<T>::v);\n\
         int x = f(Open());\n"
    );
    let key = skipping_key("skips-none-constraint", &source, "20", 19, "deduce:");
    assert!(!key.reasons.contains_key(REST), "{key:?}");
    // Kiln goes on behind a name that is not accessible: nothing is left out.
    let source = format!(
        "{COMMON}{COMMON_OF_KIND}template <class T> int f(T, typename T::type = 0, typename Box<T>::type * = 0);\n\
         int x = f(Closed());\n"
    );
    for level in [19, 22] {
        let keys = keys(&dump("skips-none-private", &source, "17", level));
        let key = only(&keys, "deduce:f(", "skips-none-private");
        assert_eq!((key.cert.as_str(), key.at.len(), key.behind), ("1", 0, 0), "{key:?}");
    }
}

/// A constructor template of a class template specialization, with a failed
/// condition in front of one that needs the class's arguments too.
const FUNCTION_REF: &str = "\
template <bool, class T = void> struct ei {};
template <class T> struct ei<true, T> { using type = T; };
template <bool B, class T = void> using eit = typename ei<B, T>::type;
template <class A, class B> struct same { static constexpr bool value = false; };
template <class A> struct same<A, A> { static constexpr bool value = true; };
template <class T> struct bare { using type = T; };
template <class T> struct bare<T &> { using type = T; };
template <class T> struct is_void { static constexpr bool value = false; };
template <class A, class B> struct both { static constexpr bool value = true; };
template <class T> T &&dv();
template <class> struct fref;
template <class R, class... P> struct fref<R(P...)> {
  template <class C>
  fref(C &&,
       eit<!same<typename bare<C>::type, fref>::value> * = nullptr,
       CONDITION);
};
void take(fref<bool(char)>);
void go(fref<bool(char)> f) { take(f); }
";

/// Names that depend on the class's parameters alone were looked up when the
/// class was instantiated: they have a row for exactly that specialization
/// and are not skipped. A name that needs both the class's and the function's
/// arguments was looked up nowhere and stays counted.
#[test]
fn names_of_the_enclosing_specialization() {
    let shapes: [(&str, &str, &[&str]); 3] = [
        // `is_void<R>::value` is left out; `||`, the call, `P` in it and
        // `both<..., R>::value` are counted.
        (
            "ref",
            "eit<is_void<R>::value ||\n both<decltype(dv<C>()(dv<P>()...)),\n R>::value> * = nullptr",
            &["16:30", "17:16", "17:23", "18:6"],
        ),
        // `bare<R>::type` is left out, the `value` around it is counted.
        ("both", "eit<both<C,\n typename bare<R>::type\n >::value> * = nullptr", &["18:5"]),
        // Only the class's arguments: nothing was left out.
        ("class", "eit<is_void<R>::value || true> * = nullptr", &[]),
    ];
    for (name, condition, places) in shapes {
        let source = FUNCTION_REF.replace("CONDITION", condition);
        for level in [19, 22] {
            let tag = format!("skips-fref-{name}-{level}");
            let dump = dump(&tag, &source, "17", level);
            let of = |k: &Key| k.at.iter().map(|(at, _)| at.clone()).collect::<Vec<_>>();
            let found: Vec<Key> = keys(&dump)
                .into_iter()
                .filter(|(k, _)| k.contains("::fref("))
                .map(|(_, v)| v)
                .collect();
            let skipping: Vec<&Key> = found.iter().filter(|k| !k.reasons.is_empty()).collect();
            if places.is_empty() {
                assert!(skipping.is_empty(), "{tag}: {found:#?}");
                continue;
            }
            assert_eq!(skipping.len(), 1, "{tag}: {found:#?}");
            assert_eq!(of(skipping[0]), places, "{tag}");
            assert_eq!(skipping[0].behind as usize, places.len(), "{tag}");
            let fits = skipping[0].cert_fits() && has_word(skipping[0]);
            assert!(fits, "{tag}: {:?}", skipping[0]);
        }
    }
}

/// `n` programs' texts in one unit, `gN` and `xN` numbered.
fn numbered(texts: &[String]) -> String {
    let mut source = format!("{COMMON}{COMMON_OF_KIND}");
    for (i, text) in texts.iter().enumerate() {
        writeln!(source, "{}", text.replace("$N", &i.to_string())).unwrap();
    }
    source
}

/// The key of a failed deduction of `gN` in `keys`.
fn failed_deduction<'a>(keys: &'a BTreeMap<String, Key>, n: usize, tag: &str) -> &'a Key {
    let name = format!("deduce:g{n}(");
    let mut found = keys.iter().filter(|(k, v)| k.starts_with(&name) && !v.cert.is_empty());
    let key = found.next().unwrap_or_else(|| panic!("{tag}: no key for g{n}"));
    assert!(found.next().is_none(), "{tag}: two keys for g{n}");
    key.1
}

/// A part behind a failure that is nothing but one of the deduction's own
/// type parameters is listed on the key line and does not count: the key
/// stays certified. A compiler could need the class complete for a
/// parameter or a return type passed by value, so each form stands here with
/// an abstract, an incomplete and an erroring class.
#[test]
fn parameter_only_parts() {
    let plain = ["V", "const V", "volatile V", "V &", "const V &", "V &&", "V *", "V *const *"];
    let mut texts = Vec::new();
    for v in plain {
        for a in ["Abstract", "Incomplete", "Hard<int>", "Open", "void", "int(int)", "int[2]"] {
            // With the plain and the behind parts left out.
            for (text, other, args, plain, behind) in [
                (
                    "template <class T, class V> int g$N(T, Tag<V>, typename T::type * = 0, PLAIN = Any());",
                    "...",
                    "Tag<ARG>()",
                    1,
                    0,
                ),
                (
                    "template <class T, class V, class = typename T::type> PLAIN g$N(T, V *);",
                    "...",
                    "pointer_to<ARG>()",
                    3,
                    0,
                ),
                (
                    "template <class T, class V> auto g$N(T, Tag<V>, typename T::type * = 0) -> PLAIN;",
                    "...",
                    "Tag<ARG>()",
                    1,
                    0,
                ),
                // `{}` deduces nothing, so it fits the one element that
                // `List<ARG>` gives the pack, whatever `ARG` is.
                (
                    "template <class T, class... V> typename T::type g$N(T, List<V...>, PLAIN...);",
                    "int, List<ARG>, int",
                    "List<ARG>(), {}",
                    2,
                    1,
                ),
            ] {
                let text =
                    format!("{text}\nint g$N({other});\nint x$N = sizeof(::g$N(1, {args}));");
                let text = text.replace("PLAIN", v).replace("ARG", a);
                texts.push((text, plain, behind));
            }
        }
    }
    let source = numbered(&texts.iter().map(|t| t.0.clone()).collect::<Vec<_>>());
    let source = format!("template <class V> V *pointer_to();\n{source}");
    for std in ["17", "20", "23"] {
        for level in [19, 22] {
            let tag = format!("skips-plain-{std}-{level}");
            let keys = keys(&dump(&tag, &source, std, level));
            for (n, (text, plain, behind)) in texts.iter().enumerate() {
                let key = failed_deduction(&keys, n, &tag);
                let state =
                    (key.cert.as_str(), key.unaccounted.as_str(), key.parameter_only, key.behind);
                assert_eq!(state, ("1", "0", *plain, *behind), "{tag}: {key:?}\n{text}");
                assert!(key.skipped.is_none(), "{tag}: {text}");
                let listed = key.at.iter().filter(|(_, word)| word == "parameter-only").count();
                assert_eq!(listed, *plain as usize, "{tag}: {text}");
                assert_eq!(key.at.len(), listed + *behind as usize, "{tag}: {text}");
            }
        }
    }
}

/// `List<ARG>` fixes the pack's length at one, the call has no argument or two
/// for it, so deduction fails before anything is substituted: there is no key,
/// and a type that must not be instantiated in the return type is not reached.
#[test]
fn pack_length_conflict_has_no_key() {
    let plain = ["V", "const V", "volatile V", "V &", "const V &", "V &&", "V *", "V *const *"];
    let mut texts = Vec::new();
    for v in plain {
        for a in ["Abstract", "Incomplete", "Hard<int>", "Open", "void", "int(int)", "int[2]"] {
            for ret in ["typename T::type", "typename Trap<T>::type"] {
                for (other, args) in [("...", ""), ("int, List<ARG>, int, int", ", {}, {}")] {
                    let text = format!(
                        "template <class T, class... V> {ret} g$N(T, List<V...>, {v}...);\n\
                         int g$N({other});\nint x$N = sizeof(::g$N(1, List<ARG>(){args}));"
                    );
                    texts.push(text.replace("ARG", a));
                }
            }
        }
    }
    let source = numbered(&texts);
    for std in ["17", "20", "23"] {
        for level in [19, 22] {
            let tag = format!("skips-pack-length-{std}-{level}");
            // The dump fails on any error, the one in `Trap` included.
            let keys = keys(&dump(&tag, &source, std, level));
            for (n, text) in texts.iter().enumerate() {
                let name = format!("deduce:g{n}(");
                let key = keys.iter().find(|(k, _)| k.starts_with(&name));
                assert!(key.is_none(), "{tag}: {key:?}\n{text}");
            }
        }
    }
}

/// Every other part that names a parameter counts, however little it needs:
/// the definition of a plain parameter is closed.
#[test]
fn behind_parts() {
    let texts = [
        // An array, a function type, a pointer to member.
        "template <class T> int g$N(T, typename T::type * = 0, T (*)[2] = 0);",
        "template <class T> int g$N(T, typename T::type * = 0, T (*)() = 0);",
        "template <class T> int g$N(T, typename T::type * = 0, T() = 0);",
        "template <class T> int g$N(T, typename T::type * = 0, T Open::* = 0);",
        "template <class T> int g$N(T, typename T::type * = 0, int T::* = 0);",
        "template <class T> int g$N(T, typename T::type * = 0, T *__restrict = 0);",
        // An expression.
        "template <class T> int g$N(T, typename T::type * = 0, char (*)[sizeof(T)] = 0);",
        "template <class T> int g$N(T t, typename T::type * = 0, decltype(t) = 0);",
        "template <class T> int g$N(T, typename T::type * = 0, decltype(T()) = 0);",
        // An alias, an alias template, any template-id.
        "template <class T> int g$N(T, typename T::type * = 0, Id<T> = 0);",
        "template <class T> int g$N(T, typename T::type * = 0, Id<T> * = 0);",
        "template <class T> int g$N(T, typename T::type * = 0, Box<T> * = 0);",
        // The type of a non-type template parameter, a default argument.
        "template <class T, class = typename T::type, T * = nullptr> int g$N(T);",
        "template <class T, class = typename T::type, T = T()> int g$N(T);",
        "template <class T, class = typename T::type, template <T> class X = Value> int g$N(T);",
        "template <class T, class = typename T::type, template <Id<T> *> class X = Pointed> int g$N(T);",
        "template <class T, class = typename T::type, class = T> int g$N(T);",
        "template <class T, class = typename T::type, class = T *> int g$N(T);",
        // The return type.
        "template <class T, class = typename T::type> Id<T> g$N(T);",
        "template <class T> auto g$N(T, typename T::type * = 0) -> decltype(T());",
    ]
    .map(|t| format!("{t}\nint g$N(...);\nint x$N = sizeof(::g$N(1));"));
    let source = numbered(&texts);
    let source =
        format!("template <auto> struct Value;\ntemplate <auto> struct Pointed;\n{source}");
    for std in ["17", "23"] {
        for level in [19, 22] {
            let tag = format!("skips-behind-{std}-{level}");
            let keys = keys(&dump(&tag, &source, std, level));
            for (n, text) in texts.iter().enumerate() {
                let key = failed_deduction(&keys, n, &tag);
                // The function parameter `T` behind a failed default.
                let plain = u32::from(text.contains("class = typename"));
                assert_eq!(key.parameter_only, plain, "{tag}: {text}");
                let listed = key.reasons.values().sum::<u32>() >= 1;
                assert!(listed && key.cert_fits(), "{tag}: {key:?}\n{text}");
            }
        }
    }
}

/// A part that names only a parameter of a template around it was replaced
/// when the class was instantiated, like a name that depends on that
/// parameter alone: it is neither listed nor counted.
#[test]
fn parameter_of_the_enclosing_template() {
    let source = format!(
        "{COMMON}{COMMON_OF_KIND}\
         template <class S> struct M {{\n  \
         template <class T> static int g(T, typename T::type * = 0, S = S(), const S & = S(), typename S::type * = 0);\n  \
         static int g(...);\n}};\n\
         struct Typed {{ using type = int; }};\n\
         int x = M<Typed>::g(1);\n"
    );
    for level in [19, 22] {
        let tag = format!("skips-enclosing-{level}");
        let keys = keys(&dump(&tag, &source, "17", level));
        let of: Vec<&Key> =
            keys.iter().filter(|(k, _)| k.contains("M<Typed>::g(")).map(|(_, v)| v).collect();
        assert_eq!(of.len(), 1, "{tag}: {of:?}");
        assert_eq!((of[0].cert.as_str(), of[0].parameter_only), ("1", 0), "{tag}: {of:?}");
        assert!(of[0].at.is_empty() && of[0].skipped.is_none(), "{tag}: {of:?}");
    }
}

/// The same with classes a compiler could not complete, in the forms of
/// [`parameter_only_parts`]; and a part that also needs the member
/// template's own parameter is judged like any other.
#[test]
fn parameter_of_the_enclosing_template_with_bad_classes() {
    // With the plain and the behind parts.
    let forms = [
        ("template <class T> static int g(T, typename T::type * = 0, S = Any());", 0, 0),
        ("template <class T> static int g(T, typename T::type * = 0, const S = Any());", 0, 0),
        ("template <class T> static int g(T, typename T::type * = 0, S * = 0);", 0, 0),
        ("template <class T> static int g(T, typename T::type * = 0, const S & = Any());", 0, 0),
        ("template <class T> static auto g(T, typename T::type * = 0) -> S;", 0, 0),
        ("template <class T, class = typename T::type> static S g(T);", 1, 0),
        ("template <class T> static int g(T, typename T::type * = 0, As<S, T> * = 0);", 0, 1),
        ("template <class T> static int g(T, typename T::type * = 0, T (*)(S *) = 0);", 0, 1),
        (
            "template <class T> static int g(T, typename T::type * = 0, typename As<S, T>::type * = 0);",
            0,
            1,
        ),
        ("template <class T> static int g(T, typename T::type * = 0, T * = 0);", 1, 0),
    ];
    for (n, class) in ["Abstract", "Incomplete", "Hard<int>"].into_iter().enumerate() {
        let mut source = format!("{COMMON}{COMMON_OF_KIND}");
        for (i, (form, ..)) in forms.iter().enumerate() {
            writeln!(
                source,
                "template <class S> struct M{i} {{\n  {form}\n  static int g(...);\n}};\n\
                 int x{i} = sizeof(M{i}<{class}>::g(1));"
            )
            .unwrap();
        }
        for std in ["17", "23"] {
            for level in [19, 22] {
                let tag = format!("skips-enclosing-bad-{n}-{std}-{level}");
                let keys = keys(&dump(&tag, &source, std, level));
                for (i, (form, plain, behind)) in forms.iter().enumerate() {
                    let name = format!("deduce:M{i}<");
                    let of: Vec<&Key> = keys
                        .iter()
                        .filter(|(k, v)| k.starts_with(&name) && !v.cert.is_empty())
                        .map(|(_, v)| v)
                        .collect();
                    assert_eq!(of.len(), 1, "{tag}: {form}: {of:?}");
                    let state =
                        (of[0].cert.as_str(), of[0].parameter_only, of[0].behind, of[0].at.len());
                    assert_eq!(
                        state,
                        ("1", *plain, *behind, (*plain + *behind) as usize),
                        "{tag}: {form}: {:?}",
                        of[0]
                    );
                }
            }
        }
    }
}

/// Text that was substituted before the failure is not skipped, wherever it
/// is written.
#[test]
fn substituted_before_the_failure() {
    // The arguments of a partial specialization come before its constraints.
    let partial = format!(
        "{COMMON}template <class T, class U = void> struct S {{ static constexpr int n = 0; }};\n\
         template <class T> struct No {{ static constexpr bool v = false; using type = void; }};\n\
         template <class T> requires (No<T>::v) struct S<Box<T>, typename No<T>::type> {{ static constexpr int n = 1; }};\n\
         int x = S<Box<int>>::n;\n"
    );
    // Given arguments are in the whole signature before anything is deduced.
    let explicit = format!(
        "{COMMON}template <class T> Box<T> *g(typename As<T, int>::type &, Box<T> * = 0, T * = 0);\n\
         template <class T> int g(typename As<T, int>::type &&);\n\
         int x = g<int>(1);\n"
    );
    for (name, source, mark) in
        [("partial", partial, "partial:S"), ("explicit", explicit, "#deduce/e1")]
    {
        for level in [19, 22] {
            let tag = format!("skips-before-{name}-{level}");
            let keys = keys(&dump(&tag, &source, "20", level));
            let of: Vec<_> = keys.iter().filter(|(k, _)| k.contains(mark)).collect();
            assert!(!of.is_empty(), "{tag}: {keys:?}");
            for (k, v) in of {
                let state = (v.cert.as_str(), v.unaccounted.as_str(), v.at.len());
                assert_eq!(state, ("1", "0", 0), "{tag}: {k}: {v:?}");
            }
        }
    }
}

/// The arguments of a key name an entity at any depth (§18.14.11): each one
/// here is declared in a file of its own, and the files of the key hold it.
#[test]
fn arguments_name_an_entity_at_any_depth() {
    // The argument of the class template `Of`, by its form.
    let items = [
        ("plain", "struct E {};", "Of<n::E>"),
        ("pointer", "struct E {};", "Of<n::E **>"),
        ("lvalue-ref", "struct E {};", "Of<n::E &>"),
        ("rvalue-ref", "struct E {};", "Of<n::E &&>"),
        ("array", "struct E {};", "Of<n::E[2][3]>"),
        ("open-array", "struct E {};", "Of<n::E[]>"),
        ("cv", "struct E {};", "Of<const volatile n::E>"),
        ("return-type", "struct E {};", "Of<n::E()>"),
        ("function-param", "struct E {};", "Of<void (*)(int, n::E *)>"),
        ("member-of", "struct E {};", "Of<int n::E::*>"),
        ("member-type", "struct E {};", "Of<n::E Mine::*>"),
        ("enum", "enum E {};", "Of<n::E>"),
        ("alias", "struct E {}; using A = E;", "Of<n::A>"),
        ("template-argument", "struct E {};", "Of<Box<Box<n::E *>>>"),
        ("template", "template <class> struct E {};", "Of<n::E<int>>"),
        ("template-template", "template <class> struct E {};", "Named<n::E>"),
        ("pack", "struct E {};", "Of<List<int, n::E>>"),
        ("nested", "struct O { struct E {}; };", "Of<n::O::E>"),
        ("function", "void e();", "Val<&n::e>"),
        ("function-ref", "void e();", "Bound<n::e>"),
        ("variable", "extern int e;", "Val<&n::e>"),
        ("variable-ref", "extern int e;", "Bound<n::e>"),
        ("member-pointer", "struct E { int m; };", "Val<&n::E::m>"),
        ("member-function", "struct E { void m(); };", "Val<&n::E::m>"),
        ("enumerator", "enum E { m };", "Val<n::m>"),
    ];
    for level in [19, 22] {
        for (name, text, arg) in items {
            let tag = format!("skips-depth-{name}-{level}");
            let dir = scratch(&tag);
            fs::write(dir.join("item.h"), format!("namespace n {{ {text} }}\n")).unwrap();
            let source = format!(
                "#include \"item.h\"\n{COMMON}struct Mine {{}};\n\
                 template <class T> struct Of {{}};\ntemplate <auto V> struct Val {{}};\n\
                 template <auto &V> struct Bound {{}};\n\
                 template <template <class> class X> struct Named {{}};\n\
                 template <class T> int g(T, decltype(del(T())) * = 0, As<T, T> * = 0);\n\
                 int g(...);\nint x = sizeof(::g({arg}()));\n"
            );
            let unit = dir.join("unit.cpp");
            fs::write(&unit, source).unwrap();
            let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
                .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-w"])
                .args(["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-key-entities"])
                .args(["-std=c++17", &format!("-fclang-compat={level}")])
                .arg(&unit)
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{tag}: {err}");
            let dump = String::from_utf8(out.stdout).unwrap();
            let lines: Vec<&str> = dump
                .lines()
                .filter(|l| l.starts_with("keys  key=deduce:g(") && l.contains(" entities files="))
                .collect();
            assert_eq!(lines.len(), 1, "{tag}: {lines:?}");
            assert!(lines[0].contains("item.h\""), "{tag}: {}", lines[0]);
        }
    }
}

/// `P<T>` reads whether `T` is complete, which nothing records, so `Ic<T>`
/// is an alias whose key has an open account.
const OPEN: &str = "\
template <bool B> struct bc { static constexpr bool value = B; using type = bc; };
template <class T> struct P : bc<__is_complete_type(T)> {};
template <class T> using Ic = typename P<T>::type;
";

/// The one key of `keys` whose text starts with `name`.
fn only<'a>(keys: &'a BTreeMap<String, Key>, name: &str, tag: &str) -> &'a Key {
    let of: Vec<&Key> = keys
        .iter()
        .filter(|(k, v)| k.starts_with(name) && !v.cert.is_empty())
        .map(|x| x.1)
        .collect();
    assert_eq!(of.len(), 1, "{tag}: {name}: {keys:?}");
    of[0]
}

/// `skipped=0` beside `cert=0` does not show that nothing was skipped in what
/// the key instantiated: each `J` instantiates the deduction of `g`, which
/// skips `Trap<T>`, and the key of `N` says so only where it has an edge to
/// that deduction.
#[test]
fn nothing_skipped_is_said_of_the_key_alone() {
    let classes = [
        ("{ static Sk<T> *f(); using a = int; }", false),
        ("{ Sk<T> *m; using a = int; }", false),
        ("{ char m[sizeof(Sk<T>)]; using a = int; }", false),
        ("{ char m[sizeof(g(T()))]; using a = int; }", true),
    ];
    for level in [19, 22] {
        for (n, (class, edge)) in classes.into_iter().enumerate() {
            let source = format!(
                "{COMMON}template <class T, \
                 class = List<typename T::none, typename Trap<T>::type>> int g(T);\nchar g(...);\n\
                 template <class T> using Sk = char[sizeof(g(T()))];\n\
                 template <class T> struct J {class};\n\
                 template <class I> concept N = requires {{ typename I::a; }};\n\
                 bool x = N<J<Open>>;\n"
            );
            let tag = format!("skips-alone-{n}-{level}");
            let keys = keys(&dump(&tag, &source, "20", level));
            let inner = only(&keys, "deduce:g(", &tag);
            assert_eq!(inner.skipped.as_deref(), Some("1"), "{tag}: {inner:?}");
            let of = only(&keys, "sat:N@", &tag);
            // No line: nothing skipped, and no relied-on key that did.
            assert_eq!(of.skipped.as_deref(), edge.then_some("0"), "{tag}: {of:?}");
            let state = (of.cert.as_str(), of.text_only, of.through);
            assert_eq!(state, ("0", false, edge), "{tag}: {of:?}");
        }
    }
}

/// What the completion of a class substitutes for the condition of a
/// `static_assert` can only make the program ill-formed (§18.14.11): the keys
/// that read the class keep their certificates, and an edit that makes the
/// assertion fail is diagnosed. A certificate of the compilation that fails
/// means nothing. The members behind the failed assertion are not there, so
/// a reader of one has no certificate; a reader of one before it keeps its
/// own. The key that completed the class is absent.
#[test]
fn substituted_for_a_static_assert() {
    let member = "static constexpr int n = 1;";
    let assert = "static_assert(P<T>::value, \"ASSERTED\");";
    for level in [19, 22] {
        for (fw, ok) in [("struct Fw {};", true), ("struct Fw;", false)] {
            for before in [false, true] {
                let body = if before { [member, assert] } else { [assert, member] }.join(" ");
                let source = format!(
                    "{OPEN}{fw}\ntemplate <class T> struct SA {{ {body} }};\n\
                     template <class T> concept First = SA<T>::n == 1;\n\
                     template <class T> concept Later = requires {{ SA<T>::n; }};\n\
                     template <class T> using Over = char[SA<T>::n];\n\
                     bool b = First<Fw>, c = Later<Fw>;\n{}\n",
                    if ok || before { "Over<Fw> d;" } else { "" }
                );
                let tag = format!("skips-assert-{ok}-{before}-{level}");
                let (status, out, err) = run(&tag, &source, "20", level);
                assert_eq!((status, err.contains("ASSERTED")), (ok, !ok), "{tag}: {err}");
                let keys = keys(&out);
                let certs = |name: &str| -> Vec<&str> {
                    let of = keys.iter().filter(|(k, _)| k.starts_with(name));
                    of.map(|(_, v)| v.cert.as_str()).collect()
                };
                assert_eq!(certs("base-clause:P@"), ["0"], "{tag}: {keys:?}");
                let first: &[&str] = if ok { &["1"] } else { &[] };
                assert_eq!(certs("sat:First@"), first, "{tag}: {keys:?}");
                // The class with the failed assertion was completed for it.
                let later = if ok { "1" } else { "0" };
                assert_eq!(certs("sat:Later@"), [later], "{tag}: {keys:?}");
                let over: &[&str] = if ok || before { &["1"] } else { &[] };
                assert_eq!(certs("alias:Over@"), over, "{tag}: {keys:?}");
                // The key that completed the class says what it leaves out.
                for (k, v) in &keys {
                    let n = u32::from(ok && k.starts_with("sat:First@"));
                    let exempt = v.exempt.get("static-assert").copied().unwrap_or(0);
                    assert_eq!((exempt, v.exempt.len()), (n, n as usize), "{tag}: {k}");
                }
            }
        }
    }
}

/// What the completion of a class substitutes for a member alias is on the
/// account of whoever looks the member up (§18.14.11), directly or through
/// another key; a key that does not look it up keeps its certificate.
#[test]
fn substituted_for_an_unread_member() {
    let members = [
        ("using x = Ic<T>;", "typename I::x"),
        ("template <class U> using x = As<U, Ic<T>>;", "typename I::template x<int>"),
    ];
    for level in [19, 22] {
        for (n, (member, read)) in members.into_iter().enumerate() {
            let source = format!(
                "{COMMON}{OPEN}template <class T> struct It {{ using a = int; {member} }};\n\
                 template <class I> concept Other = requires {{ typename I::a; }};\n\
                 template <class I> concept Reads = requires {{ {read}; }};\n\
                 template <class I> concept Through = Reads<I>;\n\
                 bool x[] = {{ Other<It<int>>, Through<It<int>> }};\n"
            );
            let tag = format!("skips-unread-{n}-{level}");
            let keys = keys(&dump(&tag, &source, "20", level));
            for (name, cert) in [("sat:Other@", "1"), ("sat:Reads@", "0"), ("sat:Through@", "0")] {
                let key = only(&keys, name, &tag);
                assert_eq!(key.cert, cert, "{tag}: {name}: {keys:?}");
                let exempt = key.exempt.get("unread-member").copied().unwrap_or(0);
                let n = u32::from(name == "sat:Other@");
                assert_eq!((exempt, key.exempt.len()), (n, n as usize), "{tag}: {name}: {keys:?}");
            }
        }
    }
}

/// Given arguments are substituted into the whole signature at once; when
/// that is what failed, the text behind the place is skipped like any other.
#[test]
fn skipped_with_given_arguments() {
    let forms = [
        "int g(T, typename T::none *, Trap<T> *)",
        "int g(T, typename T::none *, Trap<T>)",
        "int g(T, typename T::none *, typename Trap<T>::type *)",
        "typename T::none g(T, int *, Trap<T> *)",
        "auto g(T, typename T::none *, int *) -> Trap<T>",
    ];
    for level in [19, 22] {
        for (n, form) in forms.into_iter().enumerate() {
            let source = format!(
                "{COMMON}template <class T> {form};\ntemplate <class T> char g(...);\n\
                 int x = sizeof(g<Open>(Open(), 0, 0));\n"
            );
            let tag = format!("skips-given-{n}-{level}");
            let keys = keys(&dump(&tag, &source, "17", level));
            let of = only(&keys, "deduce:g(type-parameter-0-0", &tag);
            let state = (of.cert.as_str(), of.skipped.as_deref(), of.reasons.get("unknown"));
            assert_eq!(state, ("0", Some("1"), Some(&1)), "{tag}: {form}: {of:?}");
        }
    }
}

/// `bool x = C<args>` with a concept `C` of that text.
fn concept_program(params: &str, text: &str, args: &str) -> String {
    format!("template <{params}> concept C = {text};\nbool x = C<{args}>;")
}

/// A program: its name, its text and the count wanted for each reason.
type Worded<'a> = (&'a str, String, Vec<(&'a str, u32)>);

/// Checks the words of the one key of each program that skipped something.
fn words_are(programs: &[Worded<'_>]) {
    let mut wrong = String::new();
    for (tag, program, want) in programs {
        let source = format!("{COMMON}{COMMON_OF_KIND}{program}\n");
        for level in [19, 22] {
            let mark = if program.contains("int f(T") || program.contains("int f(List") {
                "f"
            } else {
                "sat:"
            };
            let key =
                skipping_key(&format!("skips-word-{tag}-{level}"), &source, "20", level, mark);
            let got: Vec<(&str, u32)> = key.reasons.iter().map(|(r, &n)| (r.as_str(), n)).collect();
            if got != *want {
                let _ = writeln!(wrong, "{tag}, level {level}: {got:?}, expected {want:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// The other words that claim something of every compiler, each beside places
/// of its shape that do not get it. The skipped text is a hard error when
/// evaluated wherever it can be; g++ 13, 14 and 16.1 and clang 19 and 22
/// accept every program.
#[test]
fn words_of_operands() {
    const CONJUNCT: &str = "conjunct-after-unsatisfied";
    const DISJUNCT: &str = "disjunct-after-satisfied";
    const UNKNOWN: &str = "unknown";
    let concept = concept_program;
    let programs = [
        (
            "conjunct",
            concept("class T", "sizeof(T) == 1 && Trap<T>::b", "int"),
            vec![(CONJUNCT, 1)],
        ),
        (
            "conjunct_requires",
            "template <class T> requires (sizeof(T) == 1) && Trap<T>::b int f(T);\nint x = f(1);"
                .to_owned(),
            vec![(CONJUNCT, 1)],
        ),
        (
            "disjunct",
            concept("class T", "sizeof(T) == 4 || Trap<T>::b", "int"),
            vec![(DISJUNCT, 1)],
        ),
        // A fold in the operand; the argument of a concept-id, for which the
        // evidence behind a true `||` is missing; the arguments of an
        // enclosing template, substituted before the check.
        (
            "conjunct_fold",
            concept("class... T", "(sizeof...(T) == 0) && (Trap<T>::b && ...)", "int"),
            vec![(UNKNOWN, 2)],
        ),
        (
            "disjunct_fold",
            concept("class... T", "(sizeof...(T) == 1) || (Trap<T>::b && ...)", "int"),
            vec![(UNKNOWN, 2)],
        ),
        (
            "conjunct_argument",
            format!(
                "template <class T> concept N = sizeof(T) == 4;\n{}",
                concept("class T", "sizeof(T) == 1 && N<typename Trap<T>::type>", "int")
            ),
            vec![(CONJUNCT, 1)],
        ),
        (
            "disjunct_argument",
            format!(
                "template <class T> concept N = sizeof(T) == 4;\n{}",
                concept("class T", "sizeof(T) == 4 || N<typename Trap<T>::type>", "int")
            ),
            vec![(UNKNOWN, 1)],
        ),
        (
            "conjunct_member",
            "template <class U> struct W { template <class T> requires (sizeof(T) == 1 && \
             Trap<T>::b) int m(T); int m(...); };\nint x = W<int>().m(1);"
                .to_owned(),
            vec![(UNKNOWN, 1)],
        ),
    ];
    words_are(&programs);
}

/// The argument of a concept-id whose conjunction is false is no part of the
/// skipped operand (spec/ast.md §18.14.15): it is substituted before the
/// concept is checked, and the key of the clause has its row. The probe reads
/// 50 when the argument is, with clang 19 and 22, and 7 with g++ 13, 14 and
/// 16.1.
#[test]
fn argument_of_a_false_conjunction() {
    let source = "\
struct X {};
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Inj {
  friend constexpr auto probe(Tag<T>) { return 1; }
  using type = T;
};
template <class T> concept Has = requires { probe(Tag<T>{}); };
template <class T> concept A = requires { typename T::a; };
template <class T> concept Any = true;
template <class T, class U> concept C2 = A<T> && Any<U>;
template <class T> requires C2<T, typename Inj<T>::type> int f(T);
int f(...);
using R = decltype(f(X{}));
static_assert(Has<X>);
";
    for level in [19, 22] {
        let dump = dump(&format!("skips-argument-{level}"), source, "20", level);
        let keys = keys(&dump);
        let of = only(&keys, "sat:C2@", "argument");
        assert_eq!(of.reasons.get("conjunct-after-unsatisfied"), Some(&1), "{level}: {of:?}");
        assert_eq!((of.cert.as_str(), of.at.len()), ("0", 1), "{level}: {of:?}");
        assert_eq!(of.at[0].0, "10:50", "{level}: {of:?}");
        let made = |l: &str| l.starts_with("keys  key=sat:f@") && l.contains("Inj<X>::type");
        assert!(dump.lines().any(made), "{level}: {dump}");
        assert!(dump.lines().any(|l| l.starts_with("keys  key=sat:f@") && l.contains(" rows=1 ")));
    }
}

/// Operands behind a false `&&` with a type-constraint, an alias template or
/// a function object, as [`words_of_operands`].
#[test]
fn words_behind_a_false_conjunct() {
    const CONJUNCT: &str = "conjunct-after-unsatisfied";
    const UNKNOWN: &str = "unknown";
    let concept = concept_program;
    let programs = [
        (
            "conjunct_type_constraint",
            format!(
                "template <class T> concept N = Trap<T>::b;\n{}",
                concept("class T", "sizeof(T) == 1 && requires (T t) { { *t } -> N; }", "int")
            ),
            vec![(CONJUNCT, 1)],
        ),
        // `{ 1 } -> N` depends on no parameter of `C`.
        (
            "conjunct_type_constraint_of_int",
            format!(
                "template <class T> concept N = sizeof(T) == 4;\n{}",
                concept("class T", "sizeof(T) == 1 && requires (T t) { t; { 1 } -> N; }", "int")
            ),
            vec![(UNKNOWN, 1)],
        ),
        (
            "conjunct_alias",
            format!(
                "template <class T, class U> using L = typename As<T, U>::type;\n{}",
                concept(
                    "class T",
                    "sizeof(T) == 1 && requires { typename L<T, typename Trap<T>::type>; }",
                    "int"
                )
            ),
            vec![(CONJUNCT, 1)],
        ),
        // An alias that can drop the parameter, or an argument without one.
        (
            "conjunct_alias_other_argument",
            format!(
                "template <class T, class U> using L = typename As<T, U>::type;\n{}",
                concept("class T", "sizeof(T) == 1 && requires { typename L<T, int>; }", "int")
            ),
            vec![(UNKNOWN, 1)],
        ),
        (
            "conjunct_alias_dropping",
            format!(
                "template <class T> using L = int;\n{}",
                concept("class T", "sizeof(T) == 1 && sizeof(L<T>) == sizeof(T)", "int")
            ),
            vec![(UNKNOWN, 1)],
        ),
        (
            "conjunct_function_object",
            format!(
                "struct Fn {{ template <class T> int operator()(T) const; }};\nconstexpr Fn fn{{}};\n{}",
                concept("class T", "sizeof(T) == 1 && requires (T t) { fn(Trap<T>(), t); }", "int")
            ),
            vec![(CONJUNCT, 1)],
        ),
        // A concept behind the conjunct whose own body has another one.
        (
            "conjunct_in_a_concept",
            format!(
                "struct Fn {{ template <class T> int operator()(T) const; }};\nconstexpr Fn fn{{}};\n\
                 template <class T, class U> concept W2 = sizeof(T) == 2 && requires (U t) {{ fn(t); }};\n{}",
                concept("class T", "sizeof(T) == 1 && W2<T, T *>", "int")
            ),
            vec![(CONJUNCT, 1)],
        ),
        // The same operand behind a true `||`.
        (
            "disjunct_function_object",
            format!(
                "struct Fn {{ template <class T> int operator()(T) const; }};\nconstexpr Fn fn{{}};\n{}",
                concept("class T", "sizeof(T) == 4 || requires (T t) { fn(t); }", "int")
            ),
            vec![(UNKNOWN, 1)],
        ),
    ];
    words_are(&programs);
}

/// An alias template behind a false `&&` with an argument that names no
/// parameter: g++ 13 and 14, clang 19 and 22 and kiln replace the alias at
/// the definition and instantiate `Inj` for that argument (`Has` sees it), so
/// the operand has no word. An operator in an argument, or a default argument,
/// does not hide it.
#[test]
fn an_alias_with_an_argument_of_its_own() {
    const COMMON: &str = "\
struct X {}; struct Y {};
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Inj { friend constexpr auto probe(Tag<T>) { return 1; } using type = T; };
template <class T> concept Has = requires { probe(Tag<T>{}); };
template <class T> concept A = requires { typename T::a; };
template <class T, class...> struct FirstOf { using type = T; };
template <class... T> using First = typename FirstOf<T...>::type;
template <bool N, class U> using LB = typename Inj<U>::type;
template <int N, class U> using LI = typename Inj<U>::type;
template <class T, class U = Y> using LD = typename Inj<U>::type;
template <class T, class U = T> using LT = typename Inj<U>::type;
template <class T, class U = Inj<Y>> using LV = typename Inj<typename U::type>::type;
template <class T, class... U> using LP = typename Inj<T>::type;
template <bool N, class... U> using LQ = typename Inj<First<U...>>::type;
template <class V, class U> using LL = typename Inj<U>::type;
";
    const WORD: &str = "conjunct-after-unsatisfied";
    let programs = [
        ("less", "LB<(sizeof(T) < 2), int>", "unknown"),
        ("less_equal", "LB<(sizeof(T) <= 2), int>", "unknown"),
        ("shift", "LI<(sizeof(T) << 2), int>", "unknown"),
        ("greater", "LB<(sizeof(T) > 2), int>", "unknown"),
        ("call", "LI<int(sizeof(T)), int>", "unknown"),
        ("default", "LD<T>", "unknown"),
        ("default_class", "LV<T>", "unknown"),
        ("default_parameter", "LT<T>", WORD),
        ("default_parameter_no", "LT<int>", "unknown"),
        ("less_parameter", "LB<(sizeof(T) < 2), T>", WORD),
        ("greater_parameter", "LB<(sizeof(T) > 2), T>", WORD),
        ("shift_right_parameter", "LI<(sizeof(T) >> 2), T>", WORD),
        ("arrow_parameter", "LL<decltype(((T *)nullptr)->m), T>", "unknown"),
        ("default_written", "LD<T, T *>", WORD),
        ("empty_pack", "LP<T>", "unknown"),
        ("pack", "LP<T, T, T *>", WORD),
    ];
    for level in [19, 22] {
        for (name, alias, word) in programs {
            let tag = format!("skips-alias-{name}-{level}");
            // Without a word, but nothing is made: the word is given only
            // when the text shows it.
            let not_made = word == WORD || matches!(name, "empty_pack" | "arrow_parameter");
            let made = if not_made { "!" } else { "" };
            let source = format!(
                "{COMMON}template <class T> concept C = A<T> && requires {{ typename {alias}; }};\n\
                 static_assert(!C<X>);\nstatic_assert({made}(Has<int> || Has<Y>));\nstatic_assert(!Has<X>);\n"
            );
            let keys = keys(&dump(&tag, &source, "20", level));
            let of = only(&keys, "sat:C@", &tag);
            assert_eq!(of.reasons, BTreeMap::from([(word.to_owned(), 1)]), "{tag}: {of:?}");
            assert_eq!(of.cert, "0", "{tag}: {of:?}");
        }
    }
    // An operator `<` without parentheses, and a `>` behind the list: the
    // text alone does not show where the list ends.
    for level in [19, 22] {
        let tag = format!("skips-alias-angle-{level}");
        let source = format!(
            "{COMMON}template <class T> concept C = A<T> && requires {{ LQ<sizeof(T) < 2, int>(0) > 0; }};\n\
             static_assert(!C<X>);\nstatic_assert(Has<int>);\n"
        );
        let keys = keys(&dump(&tag, &source, "20", level));
        let of = only(&keys, "sat:C@", &tag);
        assert_eq!(of.reasons, BTreeMap::from([("unknown".to_owned(), 1)]), "{tag}: {of:?}");
    }
}

/// An argument behind a false `&&` that names a parameter and is not
/// dependent, or stands where only the tokens tell, gives the operand no word:
/// `Has` checks whether kiln makes the class at the definition unless the
/// argument is `""`. One that is dependent for certain has the word.
#[test]
#[allow(clippy::too_many_lines, reason = "one table of programs over one prelude")]
fn an_argument_that_is_not_dependent() {
    const COMMON: &str = "\
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Inj {
  friend constexpr auto probe(Tag<T>) { return 1; }
  using type = T;
  static constexpr bool ok = true;
};
template <class T> concept Has = requires { probe(Tag<T>{}); };
template <class T> concept A = sizeof(T) == 99;
template <class T> concept Any = true;
template <class T> inline constexpr bool var = Inj<T>::ok;
template <long N, class... U> using Pack = typename Inj<void(U...)>::type;
template <long N> using Size = typename Inj<char (*)[N]>::type;
template <auto V> using Auto = typename Inj<char (*)[sizeof(V)]>::type;
template <class U> using Id = typename Inj<U>::type;
template <long N, class U> using Second = typename Inj<U>::type;
template <class T> typename Inj<T>::type *fun();
template <class T> typename Inj<T>::type one(int) { throw 1; }
template <class T> typename Inj<T>::type *over(int);
template <class T> typename Inj<T>::type *over();
template <class V, class U = V> using Def = typename Inj<U>::type;
template <class T> struct Vec {};
template <class T> struct Hol { T v; constexpr Hol(T t) : v(t) {} };
template <Hol H> using OfClass = typename Inj<char (*)[sizeof(H)]>::type;
#define AND_SHORT ,short
#define M_AND_SHORT m, short
#define M_AND_TYPE m), decltype(short()
struct M { int m; };
";
    const WORD: &str = "conjunct-after-unsatisfied";
    // The operand and the argument to probe for an instantiation of `Inj`.
    let programs = [
        ("sizeof_value", "requires { typename Size<sizeof(N)>; }", "char (*)[4]"),
        ("empty_pack", "requires { typename Pack<sizeof(T)>; }", "void()"),
        ("empty_pack_greater", "requires { typename Pack<(sizeof(T) > 2)>; }", "void()"),
        ("greater_equal", "requires { typename Pack<sizeof(T) >= 2, int>; }", "void(int)"),
        ("arrow", "requires (T *p) { typename Pack<sizeof p->m, long>; }", "void(long)"),
        (
            "arrow_in_operand",
            "requires (T *p) { typename Pack<sizeof(p->m), long>; }",
            "void(long)",
        ),
        ("shift_equal", "requires (T p) { typename Pack<sizeof(p >>= 1), long>; }", "void(long)"),
        ("auto_parameter", "requires { typename Auto<N>; }", ""),
        ("sizeof_sizeof", "requires { typename Size<sizeof(sizeof(T)) + 1>; }", ""),
        ("sizeof_cast", "requires (T t) { typename Size<sizeof(static_cast<int>(t)) + 1>; }", ""),
        ("sizeof_not", "requires { typename Size<sizeof(N == 1)>; }", "char (*)[1]"),
        ("noexcept_value", "requires { typename Size<noexcept(N) + 1>; }", ""),
        ("decltype_value", "requires { typename Id<decltype(N) *>; }", ""),
        ("macro_argument", "requires { typename Second<sizeof(T) AND_SHORT>; }", "short"),
        ("less", "(Any<Size<sizeof(N) < 5>(T)> == sizeof(T) > 0)", "char (*)[1]"),
        ("sizeof_comma", "requires (T t) { typename Size<sizeof(t, 1)>; }", ""),
        ("lambda", "requires { typename Size<([](T *) {}, 4)>; }", ""),
        // A macro behind `::`, `.` or `->` can write a comma.
        ("macro_member_type", "requires { typename Def<typename T::M_AND_SHORT>; }", "short"),
        ("macro_member", "requires (T t) { typename Def<decltype(t.M_AND_TYPE)>; }", "short"),
        ("macro_arrow", "requires (T *p) { typename Def<decltype(p->M_AND_TYPE)>; }", "short"),
        ("sizeof_without_parentheses", "requires { typename Size<sizeof N>; }", "char (*)[4]"),
        ("alignof_value", "requires { typename Size<alignof(N)>; }", "char (*)[4]"),
        (
            "sizeof_int_parameter",
            "requires (int i, T t) { t; typename Size<sizeof(i)>; }",
            "char (*)[4]",
        ),
        ("behind_a_list", "requires { typename Def<Vec<T>, short>; }", "short"),
        ("placeholder_parameter", "requires { typename OfClass<N>; }", ""),
        // No alias: a class, a variable and a concept.
        ("class", "requires { typename Inj<char (*)[sizeof(N)]>::type; }", "char (*)[4]"),
        ("class_in_concept", "Any<Inj<char (*)[sizeof(N)]>>", ""),
        ("variable", "var<char (*)[sizeof(N)]>", "char (*)[4]"),
        ("variable_noexcept", "var<char (*)[noexcept(N) + 1]>", ""),
        ("function", "requires { fun<char (*)[sizeof(N)]>(); }", "char (*)[4]"),
        ("function_name", "requires { one<int[sizeof(N)]>; }", ""),
        ("function_name_less", "requires { one<int[sizeof(N) < 9]>; }", ""),
        ("function_overloaded", "requires { over<char (*)[sizeof(N)]>(); }", "char (*)[4]"),
        ("static_member", "Inj<char (*)[sizeof(N)]>::ok", "char (*)[4]"),
    ];
    let dependent = [
        ("value", "requires { typename Size<N>; }"),
        ("value_sum", "requires { typename Size<N + 1>; }"),
        ("sizeof_type", "requires { typename Size<sizeof(T)>; }"),
        ("sizeof_pointer", "requires { typename Size<sizeof(const T *)>; }"),
        ("sizeof_member", "requires (T *p) { typename Size<sizeof(p->m)>; }"),
        ("alignof_type", "requires { typename Size<alignof(T)>; }"),
        ("decltype_call", "requires (T t) { typename Id<decltype(t.f(1)[2])>; }"),
        ("decltype_step", "requires (T t) { typename Id<decltype(*t++) &&>; }"),
        ("greater_equal", "requires { typename Pack<sizeof(T) >= 2, T>; }"),
        ("class_of_value", "requires { typename Id<char (*)[N]>; }"),
        ("trait", "requires { typename Size<__is_class(T) + 1>; }"),
        ("one_of_two", "requires { typename Second<sizeof(N) + N, T>; }"),
        ("variable", "var<char (*)[N]>"),
        ("template_parameter", "requires { typename Id<TT<int>>; }"),
        ("class_and_value", "requires { typename Second<N, Inj<T>>; }"),
        ("function_name", "requires { one<int[N]>; }"),
        ("function_overloaded", "requires { over<char (*)[N]>(); }"),
        ("function_call", "requires { over<T>(N); }"),
    ];
    for level in [19, 22] {
        let made = programs.iter().map(|&(name, operand, made)| (name, operand, Some(made)));
        for (name, operand, made) in made.chain(dependent.iter().map(|&(n, o)| (n, o, None))) {
            let word = if made.is_some() { "unknown" } else { WORD };
            let tag = format!("skips-dependent-{word}-{name}-{level}");
            let made = made.filter(|m| !m.is_empty());
            let check = match (name, made) {
                // The false left atom skips the right one in clang 19/22 and g++ 13/14/16.
                ("variable", Some(ty)) => format!("static_assert(!Has<{ty}>);\n"),
                (_, Some(ty)) => format!("static_assert(Has<{ty}>);\n"),
                (_, None) => String::new(),
            };
            let source = format!(
                "{COMMON}template <class T, int N, template <class> class TT> concept C = A<T> && {operand};\n\
                 static_assert(!C<M, 3, Tag>);\n{check}"
            );
            let keys = keys(&dump(&tag, &source, "20", level));
            let of = only(&keys, "sat:C@", &tag);
            assert!(of.reasons.keys().eq([word]), "{tag}: {of:?}");
        }
    }
}

/// Where the word is given: also in the constraint of a member template of an
/// ordinary class; not in that of a friend, of a member of a class template
/// or of a generic lambda.
#[test]
fn places_of_a_false_conjunct() {
    const COMMON: &str = "\
struct X { friend int late(X); };
template <class T> concept A = requires { typename T::a; };
template <class T> concept Any = true;
template <class T> struct Inj { using type = T; };
";
    const CLAUSE: &str = "template <class T> requires A<T> && Any<typename Inj<T>::type>";
    const WORD: &str = "conjunct-after-unsatisfied";
    let programs = [
        ("namespace", format!("{CLAUSE} int f(T); int f(...); int r = sizeof(f(1));"), "f", WORD),
        (
            "member",
            format!(
                "struct S {{ {CLAUSE} static int f(T); static int f(...); }}; int r = sizeof(S::f(1));"
            ),
            "S::f",
            WORD,
        ),
        (
            "nested_member",
            format!(
                "struct S {{ struct N {{ {CLAUSE} static int f(T); static int f(...); }}; }}; int r = sizeof(S::N::f(1));"
            ),
            "S::N::f",
            WORD,
        ),
        (
            "member_class",
            format!(
                "struct S {{ template <class T> struct N {{}}; {CLAUSE} struct N<T *> {{}}; }}; S::N<int *> n;"
            ),
            "S::N",
            WORD,
        ),
        (
            "conversion",
            format!("struct S {{ {CLAUSE} operator T(); operator int(); }}; int r = S();"),
            "S::operator",
            WORD,
        ),
        (
            "template_member",
            format!(
                "template <class V> struct S {{ {CLAUSE} static int f(T); static int f(...); }}; int r = sizeof(S<int>::f(1));"
            ),
            "S<int>::f",
            "unknown",
        ),
        (
            "friend",
            format!(
                "struct S {{ {CLAUSE} friend int f(S, T) {{ return 0; }} }}; int f(...); int r = sizeof(f(S(), 1));"
            ),
            "S::f",
            "unknown",
        ),
    ];
    // The key of a lambda's clause has no list of its places at all.
    let lambda =
        "auto l = []<class T>(T) requires A<T> && Any<typename Inj<T>::type> { return 0; };
template <class L> concept Calls = requires (L l) { l(1); };
bool r = Calls<decltype(l)>;
";
    for level in [19, 22] {
        let dump =
            dump(&format!("skips-place-lambda-{level}"), &format!("{COMMON}{lambda}"), "20", level);
        assert!(dump.contains("key=sat:l::(lambda #1)::operator()@"), "{dump}");
        assert!(!dump.contains(WORD), "{dump}");
    }
    for level in [19, 22] {
        for (name, text, key, word) in &programs {
            let tag = format!("skips-place-{name}-{level}");
            let keys = keys(&dump(&tag, &format!("{COMMON}{text}\n"), "20", level));
            let of: Vec<_> = keys
                .iter()
                .filter(|(k, v)| k.starts_with(&format!("sat:{key}")) && !v.reasons.is_empty())
                .collect();
            assert_eq!(of.len(), 1, "{tag}: {keys:?}");
            assert_eq!(of[0].1.reasons, BTreeMap::from([((*word).to_owned(), 1)]), "{tag}: {of:?}");
        }
    }
}

/// Names behind a false `&&` that depend on no template parameter: a
/// parameter of a requires-expression of a builtin type or a pointer to one,
/// and an enumerator, instantiate nothing, nor does the object of a call. Any
/// other such name takes the word away.
#[test]
fn names_behind_a_false_conjunct() {
    const WORD: &str = "conjunct-after-unsatisfied";
    const NAMES: &str = "\
namespace fx { enum class M { a }; enum U { u }; enum class O : int; template <class... U> int ov(U...); }
namespace fy { enum V { v }; }
struct Cl { enum E { e }; };
template <class T> struct Tm { enum E { e }; };
using enum fx::M;
using fx::u;
using namespace fy;
using enum Tm<int>::E;
struct Fn { template <class... T> int operator()(T...) const; };
constexpr Fn fn{};
template <class X> struct FnT { template <class... T> int operator()(T...) const; };
constexpr FnT<int> fnt{};
int gv;
int *gp;
template <class T> concept Every = true;
";
    let programs = [
        ("form", "requires (T t, char *p) { fx::ov(p, p, t, fx::M::a, 6); }", WORD),
        (
            "parameter",
            "requires (T t, int i, const char *p) { fx::ov(t, i, p, sizeof(Trap<T>)); }",
            WORD,
        ),
        ("enumerator", "requires (T t) { fx::ov(t, fx::U::u, sizeof(Trap<T>)); }", WORD),
        ("using", "requires (T t) { fx::ov(t, a, u, v, sizeof(Trap<T>)); }", WORD),
        ("enumeration", "requires (T t) { fx::M(sizeof(Trap<T>)); }", WORD),
        ("class_parameter", "requires (T t, Cl c) { fx::ov(t, c); }", "unknown"),
        ("class_pointer", "requires (T t, Cl *c) { fx::ov(t, c); }", "unknown"),
        ("pointer_pointer", "requires (T t, char **p) { fx::ov(t, p); }", "unknown"),
        ("specialization_parameter", "requires (T t, Tm<int> *c) { fx::ov(t, c); }", "unknown"),
        ("template_enumerator", "requires (T t) { fx::ov(t, Tm<int>::e); }", "unknown"),
        ("template_enumerator_using", "requires (T t) { fx::ov(t, e); }", "unknown"),
        ("class_in_front", "requires (T t) { fx::ov(t, Cl::e); }", "unknown"),
        ("opaque", "requires (T t) { fx::ov(t, fx::O(1)); }", "unknown"),
        ("variable", "requires (T t) { fn(gv, t); }", WORD),
        ("variable_of_a_specialization", "requires (T t) { fnt(t); }", "unknown"),
        ("pointer_variable", "requires (T t) { fn(gp, t); }", "unknown"),
        ("reference_parameter", "requires (T t, int &i) { fn(t, i); }", "unknown"),
        ("concept_of_a_type", "requires (T t) { t; requires Every<int>; }", "unknown"),
    ];
    let programs = programs.map(|(tag, operand, word)| {
        let text = format!("sizeof(T) == 1 && {operand}");
        let program = format!("{NAMES}{}", concept_program("class T", &text, "int"));
        (tag, program, vec![(word, 1)])
    });
    words_are(&programs);
}

/// A variable of a class behind a false `&&`: a conversion of it instantiates
/// the conversion function at the definition in kiln (`Has` sees it), clang 19
/// and 22 and g++ 13, 14 and 16.1, so the operand has the word only when the
/// variable is the object of a call.
#[test]
fn a_class_variable_behind_a_false_conjunct() {
    const COMMON: &str = "\
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Inj {
  friend constexpr auto probe(Tag<T>) { return 1; }
  using type = T;
};
template <class T> concept Has = requires { probe(Tag<T>{}); };
template <class T> concept A = sizeof(T) == 99;
struct Cv {
  template <class U, class = typename Inj<U *>::type> constexpr operator U() const { return U(1); }
  template <class U> int operator()(U) const;
};
namespace ns { inline constexpr Cv cv{}; }
using ns::cv;
";
    const WORD: &str = "conjunct-after-unsatisfied";
    // The operand, and the type `cv` is converted to.
    let programs = [
        ("condition", "requires { cv ? N : 1; }", "bool"),
        ("cast", "requires (T p) { static_cast<int>(cv), p; }", "int"),
        ("not", "requires (T p) { !cv, p; }", "bool"),
        ("and", "requires { cv && sizeof(T); }", "bool"),
        ("list", "requires (T p) { int{cv}, p; }", "int"),
        ("argument", "requires (T p) { cv(p, cv); }", ""),
        ("call", "requires (T p) { cv(p); }", WORD),
        ("qualified_call", "requires (T p) { ns::cv (p) + sizeof(T); }", WORD),
    ];
    for level in [19, 22] {
        for (name, operand, to) in programs {
            let word = if to == WORD { WORD } else { "unknown" };
            let made = !to.is_empty() && to != WORD;
            let check = if made { format!("static_assert(Has<{to} *>);\n") } else { String::new() };
            let source = format!(
                "{COMMON}template <class T, int N> concept C = A<T> && {operand};\n\
                 static_assert(!C<char, 3>);\n{check}"
            );
            let tag = format!("skips-class-variable-{name}-{level}");
            let keys = keys(&dump(&tag, &source, "20", level));
            let of = only(&keys, "sat:C@", &tag);
            assert!(of.reasons.keys().eq([word]), "{tag}: {of:?}");
        }
    }
}

/// WP-5771 skips the right operand of a false conjunction in a nested
/// requirement. Its dependent names stay unaccounted for. In particular
/// the inner type requirement no longer resolves `Inj<X>::type`.
#[test]
fn false_conjunct_in_a_nested_requirement() {
    let operands: [(&str, &[&str]); 3] = [
        ("Any<T>", &["5:52", "5:60"]),
        ("(sizeof(Inj<T>) > 0)", &["5:52", "5:60"]),
        ("requires { typename Inj<T>::type; }", &["5:88"]),
    ];
    for level in [19, 22] {
        for (n, (operand, places)) in operands.into_iter().enumerate() {
            let source = format!(
                "struct X {{}};\ntemplate <class T> struct Inj {{ using type = T; }};\n\
                 template <class T> concept A = requires {{ typename T::a; }};\n\
                 template <class T> concept Any = sizeof(Inj<T>) > 0;\n\
                 template <class T> concept C = requires {{ requires A<T> && {operand}; }};\n\
                 bool r = C<X>;\n"
            );
            let tag = format!("skips-nested-{n}-{level}");
            let keys = keys(&dump(&tag, &source, "20", level));
            let of = only(&keys, "sat:C@", &tag);
            let at: Vec<_> = of.at.iter().map(|(place, _)| place.as_str()).collect();
            assert_eq!(at, places, "{tag}: {of:?}");
            assert_eq!(of.cert, "0", "{tag}: {of:?}");
            assert_eq!(
                of.reasons,
                BTreeMap::from([("unknown".to_owned(), places.len() as u32)]),
                "{tag}: {of:?}"
            );
        }
    }
}

/// The word of the pack elements behind one that failed, as
/// [`words_of_operands`]; clang evaluates the element behind the failed one
/// in the last program.
#[test]
fn words_of_elements() {
    const PACK: &str = "pack-element-after-failed";
    const UNKNOWN: &str = "unknown";
    const TT: &str = "template <class T> struct TT { using type = typename Trap<T>::type; };\n\
                      template <> struct TT<Open> {};\n";
    let concept = concept_program;
    let call = |param: &str| {
        format!(
            "{TT}template <class... T> int f(List<T...>, {param});\nint x = f(List<Open, int>(), 0, 0);"
        )
    };
    let programs = [
        ("elements_of_parameters", call("typename TT<T>::type..."), vec![(PACK, 1)]),
        (
            "elements_of_arguments",
            call("List<typename TT<T>::type...> * = 0, int = 0"),
            vec![(PACK, 1)],
        ),
        // Outside a deduction; an expansion of two packs; a call's
        // arguments.
        (
            "elements_in_a_concept",
            format!(
                "{TT}{}",
                concept(
                    "class... T",
                    "requires { typename List<typename TT<T>::type...>; }",
                    "Open, int"
                )
            ),
            vec![(UNKNOWN, 1)],
        ),
        (
            "elements_of_a_fold",
            format!(
                "template <class T> struct TB {{ static constexpr bool v = Trap<T>::b; }};\n\
                 template <> struct TB<Open> {{}};\n{}",
                concept("class... T", "(TB<T>::v && ...)", "Open, int")
            ),
            vec![(UNKNOWN, 2)],
        ),
    ];
    words_are(&programs);
}

/// A header with everything a key's record can hold, and a unit that uses
/// its keys and makes some of its own.
const HEADER: &str = "\
struct A { using x = int; static constexpr bool v = false; };
template <class T, class = typename ei<T::v>::type, class U = typename T::x> int f(T);
template <class T, class = typename ei<T::v>::type> auto g(T) -> typename T::x;
template <class T> int h(T, typename T::none, T *);
template <class T> int hit(T);
template <class T> auto c(T) -> decltype(typename T::none() + hit(T()));
int g(...); int h(...); int c(...);
template <class T> struct R { static constexpr int n = sizeof(f(T{})) + sizeof(g(T{})) + sizeof(h(T{}, 0, 0)) + sizeof(c(T{})); };
struct Fw {};
template <class T> struct SA { static_assert(P<T>::value, \"\"); static constexpr int n = 1; };
template <class T> concept First = SA<T>::n == 1;
template <class T> struct It { using a = int; using x = Ic<T>; };
template <class I> concept Other = requires { typename I::a; };
inline int k = R<A>::n + First<Fw> + Other<It<int>>;
";
const UNIT: &str = "\
struct B : A {};
struct Gw {};
int z = R<A>::n + R<B>::n + First<Fw> + First<Gw> + Other<It<int>> + Other<It<char>>;
";

/// The key lines of one run in `dir`, which must succeed.
fn kiln_in(dir: &Path, level: u32, args: &[&str]) -> BTreeMap<String, Key> {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-w", "-std=c++20"])
        .arg(format!("-fclang-compat={level}"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    keys(&String::from_utf8(out.stdout).unwrap())
}

const KEYS: &str = "-fkiln-written-ref-keys";
const DUMP: [&str; 3] = ["-fsyntax-only", KEYS, "-fkiln-dump-written-refs"];

/// A precompiled header and a module file keep what the keys skipped, could
/// not record and left out: the unit's dump is the one of the same text
/// included (§18.10.1, §18.14.15).
#[test]
fn carried_through_a_header_and_a_module() {
    let text = format!("{COMMON}{COMMON_OF_KIND}{OPEN}{HEADER}");
    for level in [19, 22] {
        let dir = scratch(&format!("skips-carried-{level}"));
        let kiln = |args: &[&[&str]]| kiln_in(&dir, level, &args.concat());
        fs::write(dir.join("h.h"), &text).unwrap();
        fs::write(dir.join("u.cpp"), UNIT).unwrap();
        let included = kiln(&[&DUMP, &["-include", "h.h", "u.cpp"]]);
        let _ = kiln(&[&[KEYS, "-x", "c++-header", "h.h", "-o", "h.pch"]]);
        let carried = kiln(&[&DUMP, &["-include-pch", "h.pch", "u.cpp"]]);
        for holds in [
            |k: &Key| k.skipped.is_some() && !k.at.is_empty() && !k.reasons.is_empty(),
            |k: &Key| k.parameter_only != 0,
            |k: &Key| k.behind != 0 && k.cert == "1",
            |k: &Key| k.exempt.contains_key("static-assert"),
            |k: &Key| k.exempt.contains_key("unread-member"),
        ] {
            assert!(included.values().filter(|k| holds(k)).count() >= 2, "{included:?}");
        }
        assert_eq!(included, carried, "precompiled header, level {level}");

        // The same lines in both forms, so that the positions agree.
        fs::write(dir.join("m.cppm"), format!("\n\n{text}")).unwrap();
        fs::write(dir.join("t.cpp"), format!("#include \"m.cppm\"\n{UNIT}")).unwrap();
        let included = kiln(&[&DUMP, &["t.cpp"]]);
        fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{text}}}\n")).unwrap();
        fs::write(dir.join("t.cpp"), format!("import m;\n{UNIT}")).unwrap();
        let _ = kiln(&[&[KEYS, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]]);
        let carried = kiln(&[&DUMP, &["-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "t.cpp"]]);
        assert_eq!(included, carried, "module, level {level}");
    }
}

/// A key a precompiled header made without keys has no account: how much it
/// skipped is unknown, and the key that relies on it has no certificate and
/// does not claim that skipped text is all that is missing.
#[test]
fn made_by_a_header_without_keys() {
    let header = "\
template <class T, bool B> struct ei { using type = T; };
template <class T> struct ei<T, false> {};
template <class T> struct N { static constexpr bool v = false; };
template <class T> using Id2 = typename ei<T, N<T>::v>::type;
template <class T> concept Has = requires { typename Id2<T>; };
struct A {};
inline bool h = Has<A>;
";
    for level in [19, 22] {
        let dir = scratch(&format!("skips-no-keys-{level}"));
        fs::write(dir.join("h.h"), header).unwrap();
        fs::write(dir.join("u.cpp"), "template <class T> concept Up = !Has<T>;\nbool u = Up<A>;\n")
            .unwrap();
        let state = |keys: &BTreeMap<String, Key>, name: &str| {
            let k = only(keys, name, "no keys");
            let word = |w: &Option<String>| w.clone().unwrap_or_default();
            (k.cert.clone(), word(&k.skipped), word(&k.unrecorded), k.text_only, k.through)
        };
        let is = |cert: &str, skipped: &str, unrecorded: &str, text_only, through| {
            (cert.to_owned(), skipped.to_owned(), unrecorded.to_owned(), text_only, through)
        };
        let with = [&DUMP[..], &["-include", "h.h", "u.cpp"]].concat();
        let with = kiln_in(&dir, level, &with);
        assert_eq!(state(&with, "sat:Has@"), is("0", "1", "0", true, false));
        assert_eq!(state(&with, "sat:Up@"), is("0", "0", "0", true, true));
        let _ = kiln_in(&dir, level, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
        let without = [&DUMP[..], &["-include-pch", "h.pch", "u.cpp"]].concat();
        let without = kiln_in(&dir, level, &without);
        assert_eq!(state(&without, "sat:Has@"), is("0", "?", "?", false, false));
        assert_eq!(state(&without, "sat:Up@"), is("0", "0", "0", false, true));
    }
}

/// The same with the host's `<memory>` and `<functional>`: hundreds of keys
/// that skip, and the header's own instantiations among them.
#[test]
fn carried_for_standard_headers() {
    const HEADERS: &str = "#include <memory>\n#include <functional>\n";
    const USE: &str = "\
std::shared_ptr<int> p = std::make_shared<int>(1);
struct D { int i; };
std::unique_ptr<D> q = std::make_unique<D>();
int one(int);
std::function<int(int)> f = one;
";
    let own = "inline auto mk() { return std::make_shared<int>(1); }\n\
               inline std::function<int(int)> ff(int (*p)(int)) { return p; }\n";
    let dir = scratch("skips-std");
    let file = |name: &str, text: String| fs::write(dir.join(name), text).unwrap();
    let run = |args: &[&[&str]]| {
        let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["--driver-mode=g++", "-w", "-std=c++20", KEYS])
            .args(args.concat())
            .current_dir(&*dir)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), keys(&String::from_utf8(out.stdout).unwrap()), err)
    };
    file("h.h", format!("{HEADERS}{own}"));
    file("u.cpp", USE.to_owned());
    let (ok, included, err) = run(&[&DUMP, &["-include", "h.h", "u.cpp"]]);
    if !ok {
        eprintln!("no usable standard library, skipped: {err}");
        return;
    }
    let skipping = included.values().filter(|k| !k.at.is_empty()).count();
    assert!(skipping >= 20, "{skipping} keys");
    let (ok, _, err) = run(&[&["-x", "c++-header", "h.h", "-o", "h.pch"]]);
    assert!(ok, "{err}");
    let (ok, carried, err) = run(&[&DUMP, &["-include-pch", "h.pch", "u.cpp"]]);
    assert!(ok, "{err}");
    assert!(included == carried, "precompiled header");
    // The module's own instantiations, on the same lines as in the text.
    file("m.h", format!("\n{HEADERS}\n{own}"));
    file("t.cpp", format!("#include \"m.h\"\n\n\n{USE}"));
    let (ok, included, err) = run(&[&DUMP, &["t.cpp"]]);
    assert!(ok, "{err}");
    let own = own.replace("inline", "export inline");
    file("m.cppm", format!("module;\n{HEADERS}export module m;\n{own}"));
    file("t.cpp", format!("import m;\n{HEADERS}{USE}"));
    let image = "-fkiln-bmi-image";
    let (ok, _, err) = run(&[&[image, "--precompile", "m.cppm", "-o", "m.pcm"]]);
    assert!(ok, "{err}");
    let (ok, carried, err) = run(&[&DUMP, &[image, "-fmodule-file=m=m.pcm", "t.cpp"]]);
    assert!(ok, "{err}");
    assert!(included == carried, "module");
}

/// The constraints of two candidates differ only in an operand that is not
/// checked, because the one to its left decides. That operand is still part
/// of the normal form that orders the candidates ([temp.constr.order]), so
/// an edit of a concept named only there picks the other candidate, and no
/// row and no other key says so: it counts. clang 19 and 22 and g++ 13, 14
/// and 16.1 read 1 before the edit and 8 after it in every form.
const ORDERED_BY_A_SKIPPED_OPERAND: [(&str, &str); 8] = [
    (
        "function",
        "template <class T> requires (P<T> || c::X<T>) char f(T);
template <class T> requires (P<T> || c::Y<T>) long f(T);
template <class T> using R = decltype(f(T()));",
    ),
    (
        "concept",
        "template <class T> requires L<T> char f(T);
template <class T> requires M<T> long f(T);
template <class T> using R = decltype(f(T()));",
    ),
    (
        "abbreviated",
        "char f(L auto);
long f(M auto);
template <class T> using R = decltype(f(T()));",
    ),
    (
        "conjunction",
        "template <class T> requires ((N<T> && c::X<T>) || G<T>) char f(T);
template <class T> requires ((N<T> && c::Y<T>) || G<T>) long f(T);
template <class T> using R = decltype(f(T()));",
    ),
    (
        "partial",
        "template <class T> struct Pr;
template <class T> requires (P<T> || c::X<T>) struct Pr<T> { using t = char; };
template <class T> requires (P<T> || c::Y<T>) struct Pr<T> { using t = long; };
template <class T> using R = typename Pr<T>::t;",
    ),
    (
        "size",
        "template <class T> struct R;
template <class T> requires (P<T> || c::X<T>) struct R<T> { char a[1]; };
template <class T> requires (P<T> || c::Y<T>) struct R<T> { char a[8]; };",
    ),
    (
        "member",
        "template <class T> struct S {
  char f() requires (P<T> || c::X<T>);
  long f() requires (P<T> || c::Y<T>);
};
template <class T> using R = decltype(S<T>().f());",
    ),
    (
        "member-template",
        "template <class T> struct S {
  template <class U> requires (P<U> || c::X<U>) char f(U);
  template <class U> requires (P<U> || c::Y<U>) long f(U);
};
template <class T> using R = decltype(S<T>().f(T()));",
    ),
];

#[test]
fn a_skipped_operand_orders_the_candidates() {
    let edit = [
        "template <class T> concept Y = Z<T>;\ntemplate <class T> concept X = Y<T> && W<T>;",
        "template <class T> concept X = Z<T>;\ntemplate <class T> concept Y = X<T> && W<T>;",
    ];
    for (name, form) in ORDERED_BY_A_SKIPPED_OPERAND {
        for level in [19, 22] {
            for (concepts, size) in edit.iter().zip([1, 8]) {
                let header = format!(
                    "namespace c {{
template <class T> concept Z = sizeof(T) < 100;
template <class T> concept W = sizeof(T) < 200;
{concepts}
}}
template <class T> concept P = sizeof(T) > 0;
template <class T> concept N = sizeof(T) < 1;
template <class T> concept G = sizeof(T) == 4;
template <class T> concept L = P<T> || c::X<T>;
template <class T> concept M = P<T> || c::Y<T>;
{form}
template <class T> struct Q {{ static constexpr int v = sizeof(R<T>); }};
"
                );
                let dir = scratch(&format!("skips-ordered-{name}-{level}-{size}"));
                fs::write(dir.join("h.h"), header).unwrap();
                fs::write(dir.join("u.cpp"), format!("static_assert(Q<int>::v == {size});\n"))
                    .unwrap();
                let kiln = |args: &[&[&str]]| kiln_in(&dir, level, &args.concat());
                let included = kiln(&[&DUMP, &["-include", "h.h", "u.cpp"]]);
                // What depends on the choice, and the constraints compared.
                let refused = |k: &str| match name {
                    "concept" | "abbreviated" => {
                        ["alias:R@", "sat:L@", "sat:M@"].iter().any(|n| k.starts_with(n))
                    }
                    _ => true,
                };
                let of: Vec<_> = included.iter().filter(|(k, _)| refused(k)).collect();
                assert!(of.len() >= 3, "{name}, level {level}: {included:#?}");
                for (k, v) in of {
                    assert_eq!(v.cert, "0", "{name}, level {level}, {k}: {v:?}");
                }
                let _ = kiln(&[&[KEYS, "-x", "c++-header", "h.h", "-o", "h.pch"]]);
                let carried = kiln(&[&DUMP, &["-include-pch", "h.pch", "u.cpp"]]);
                assert_eq!(included, carried, "{name}, level {level}");
            }
        }
    }
}
