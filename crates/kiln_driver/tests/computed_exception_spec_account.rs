//! The computed exception specification of an implicit, defaulted or
//! inheriting member (spec/ast.md §18.14.11, WP-5829; [except.spec]/7-8): a
//! key whose substitution only calls the member is charged for what the
//! computation read, as a key that looks at the value is.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

/// `Tr<T>::value` instantiates the definition of `Q<T>::a`, which completes
/// the array's type: `decltype(Q<T>::a)` is `int[]` before and `int[4]` after.
/// No row, key or place of a reader names that read.
const ARRAY: &str = "struct X { int v; };\n\
    template <class T> struct Q { static int a[]; };\n\
    template <class T> int Q<T>::a[sizeof(T)] = {};\n\
    template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };\n\
    template <class T> T &dv() noexcept;\n";
/// `Tr<X>::value` without the read.
const ARRAY_OTHER: &str = "template <> struct Tr<X> { static constexpr bool value = true; };\n";
/// The reader writes the call and not `noexcept`.
const ARRAY_READER: &str = "template <class T, class U = decltype(@)> struct H { using type = decltype(Q<T>::a); };\n\
    template <class T> using S = typename H<T>::type;\n";

/// `Tr<T>` defines a friend function with a deduced return type.
const FRIEND: &str = "struct X { int v; };\n\
    auto pr(X &);\n\
    template <class T> struct Tr {\n\
    static constexpr bool value = true;\n\
    friend auto pr(T &) { return 1; }\n\
    };\n\
    template <class T> T &dv() noexcept;\n";
const FRIEND_OTHER: &str = "template <> struct Tr<X> {\n\
    static constexpr bool value = true;\n\
    friend auto pr(X &) { return 1L; }\n\
    };\n";
const FRIEND_READER: &str = "template <class T> using S = decltype((@, pr(dv<T>())));\n";

/// A member whose exception specification is computed: its name, the member it
/// calls, the class that has it and a call.
const KINDS: [(&str, &str, &str, &str); 15] = [
    ("default-implicit", "B() noexcept(@) {}", "{ B<T> t; }", "M<T>()"),
    ("default-defaulted", "B() noexcept(@) {}", "{ B<T> t; M() = default; }", "M<T>()"),
    ("copy-implicit", "B(const B &) noexcept(@) {}", "{ B<T> t; }", "M<T>(dv<const M<T>>())"),
    (
        "copy-defaulted",
        "B(const B &) noexcept(@) {}",
        "{ B<T> t; M(const M &) = default; }",
        "M<T>(dv<const M<T>>())",
    ),
    (
        "move-implicit",
        "B(B &&) noexcept(@) {}",
        "{ B<T> t; }",
        "M<T>(static_cast<M<T> &&>(dv<M<T>>()))",
    ),
    (
        "move-defaulted",
        "B(B &&) noexcept(@) {}",
        "{ B<T> t; M(M &&) = default; }",
        "M<T>(static_cast<M<T> &&>(dv<M<T>>()))",
    ),
    ("destructor-implicit", "~B() noexcept(@) {}", "{ B<T> t; }", "dv<M<T>>().~M()"),
    (
        "destructor-defaulted",
        "~B() noexcept(@) {}",
        "{ B<T> t; ~M() = default; }",
        "dv<M<T>>().~M()",
    ),
    (
        "copy-assignment-implicit",
        "B &operator=(const B &) noexcept(@) { return *this; }",
        "{ B<T> t; }",
        "dv<M<T>>() = dv<const M<T>>()",
    ),
    (
        "copy-assignment-defaulted",
        "B &operator=(const B &) noexcept(@) { return *this; }",
        "{ B<T> t; M &operator=(const M &) = default; }",
        "dv<M<T>>() = dv<const M<T>>()",
    ),
    (
        "move-assignment-implicit",
        "B &operator=(B &&) noexcept(@) { return *this; }",
        "{ B<T> t; }",
        "dv<M<T>>() = static_cast<M<T> &&>(dv<M<T>>())",
    ),
    (
        "move-assignment-defaulted",
        "B &operator=(B &&) noexcept(@) { return *this; }",
        "{ B<T> t; M &operator=(M &&) = default; }",
        "dv<M<T>>() = static_cast<M<T> &&>(dv<M<T>>())",
    ),
    ("inherited", "B(int) noexcept(@) {}", ": B<T> { using B<T>::B; }", "M<T>(1)"),
    (
        "equality-member",
        "bool operator==(const B &) const noexcept(@) { return true; }",
        "{ B<T> t; bool operator==(const M &) const = default; }",
        "dv<M<T>>() == dv<M<T>>()",
    ),
    (
        "equality-friend",
        "bool operator==(const B &) const noexcept(@) { return true; }",
        "{ B<T> t; friend bool operator==(const M &, const M &) = default; }",
        "dv<M<T>>() == dv<M<T>>()",
    ),
];

/// The classes of `kind`, with `spec` as the called member's specification.
fn classes(kind: &str, spec: &str) -> (String, &'static str) {
    let &(_, member, class, call) = KINDS.iter().find(|k| k.0 == kind).unwrap();
    let member = member.replace('@', spec);
    let classes = format!(
        "template <class T> struct B {{ B(long, long); {member} }};\n\
         template <class T> struct M {class};\n"
    );
    (classes, call)
}

fn compile(dir: &Path, level: &str, args: &[&str]) -> String {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20"])
        .args([format!("-fclang-compat={level}"), "-fkiln-written-ref-keys".to_owned()])
        .args(args)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && stderr.is_empty(), "{args:?} at level {level}:\n{stderr}");
    String::from_utf8(out.stdout).unwrap()
}

/// The verdict of every key `<kind>:<name><X>` of the dump.
fn verdicts(dump: &str, name: &str) -> Vec<String> {
    dump.lines()
        .filter_map(|l| l.strip_prefix("keys")?.trim_start().strip_prefix("key="))
        .filter(|l| l.split_once(':').is_some_and(|k| k.1.starts_with(&format!("{name}@"))))
        .filter_map(|l| Some(l[l.find(" cert=")?..].trim().to_owned()))
        .collect()
}

/// Checks the one key of `S<X>` in `source` at both levels.
fn check(dir: &str, source: &str, cert: &str) {
    let dir = scratch(dir);
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        let dump = compile(&dir, level, &["-fsyntax-only", "-fkiln-dump-written-refs", "a.cpp"]);
        assert_eq!(verdicts(&dump, "S"), [cert], "level {level}\n{source}\n{dump}");
    }
}

/// `classes` and a reader, once where the specification reads something that
/// changes the reader's type and once where it does not. The reader has no
/// record of the read: neither key may be certified.
fn check_pair(name: &str, form: (&str, &str, &str), classes: &str, call: &str, types: [&str; 2]) {
    let (head, other, reader) = form;
    let reader = reader.replace('@', call);
    for (tag, other, holds) in [("reads", "", types[0]), ("other", other, types[1])] {
        let source = format!("{head}{classes}{other}{reader}static_assert({holds});\n");
        check(&format!("computed-exc-{name}-{tag}"), &source, "cert=0");
    }
}

#[test]
fn a_call_is_charged_for_the_computed_specification_of_every_kind_of_member() {
    let types = ["!__is_same(S<X>, int[])", "__is_same(S<X>, int[])"];
    for (kind, ..) in KINDS {
        let (classes, call) = classes(kind, "Tr<T>::value");
        let form = (ARRAY, ARRAY_OTHER, ARRAY_READER);
        check_pair(&format!("array-{kind}"), form, &classes, call, types);
    }
}

#[test]
fn a_call_is_charged_for_a_friend_that_the_computed_specification_defines() {
    let types = ["__is_same(S<X>, int)", "__is_same(S<X>, long)"];
    for (kind, ..) in KINDS {
        let (classes, call) = classes(kind, "Tr<T>::value");
        let form = (FRIEND, FRIEND_OTHER, FRIEND_READER);
        check_pair(&format!("friend-{kind}"), form, &classes, call, types);
    }
}

/// The computation of a default constructor's specification instantiates the
/// default member initializers.
#[test]
fn a_call_is_charged_for_a_default_member_initializer() {
    let classes = "template <class T> struct B { bool b = Tr<T>::value; };\n\
        template <class T> struct M { B<T> t; };\n";
    let types = ["!__is_same(S<X>, int[])", "__is_same(S<X>, int[])"];
    check_pair("array-init", (ARRAY, ARRAY_OTHER, ARRAY_READER), classes, "M<T>()", types);
    let types = ["__is_same(S<X>, int)", "__is_same(S<X>, long)"];
    check_pair("friend-init", (FRIEND, FRIEND_OTHER, FRIEND_READER), classes, "M<T>()", types);
}

/// A callee that may throw does not end the computation: the specification
/// or the initializer of a later subobject is instantiated and charged too.
/// `P` is the subobject that may throw, `B<T>` the one that reads.
#[test]
fn a_call_is_charged_for_what_a_callee_after_one_that_may_throw_reads() {
    // The members of `P`, those of `B<T>`, and a call.
    let default = ["P() noexcept(false);", "B() noexcept(@);", "M<T>()"];
    let init = ["P() noexcept(false);", "bool b = @;", "M<T>()"];
    let copy =
        ["P(const P &) noexcept(false);", "B(const B &) noexcept(@);", "M<T>(dv<const M<T>>())"];
    let mover = [
        "P(P &&) noexcept(false);",
        "B(B &&) noexcept(@);",
        "M<T>(static_cast<M<T> &&>(dv<M<T>>()))",
    ];
    let dtor = ["~P() noexcept(false);", "~B() noexcept(@);", "dv<M<T>>().~M()"];
    let assign = [
        "P &operator=(const P &) noexcept(false);",
        "B &operator=(const B &) noexcept(@);",
        "dv<M<T>>() = dv<const M<T>>()",
    ];
    let inherit = ["P(int) noexcept(false); P();", "B() noexcept(@);", "M<T>(1)"];
    let forms = [
        ("default-member", default, "struct M { P a; B<T> t; };"),
        ("default-member-last", default, "struct M { B<T> t; P a; };"),
        ("default-base", default, "struct M : P, B<T> {};"),
        ("default-base-then-member", default, "struct M : P { B<T> t; };"),
        ("default-virtual-base", default, "struct M : B<T>, virtual P {};"),
        ("default-defaulted", default, "struct M { P a; B<T> t; M() = default; };"),
        ("init-member", init, "struct M { P a; B<T> t; };"),
        ("init-member-last", init, "struct M { B<T> t; P a; };"),
        ("init-base", init, "struct M : P, B<T> {};"),
        ("init-own", default, "struct M { P a; bool b = Tr<T>::value; };"),
        ("throwing-init", default, "struct M { static int f(); int i = f(); B<T> t; };"),
        ("copy-member", copy, "struct M { P a; B<T> t; };"),
        ("copy-member-last", copy, "struct M { B<T> t; P a; };"),
        ("copy-base", copy, "struct M : P, B<T> {};"),
        ("move-member", mover, "struct M { P a; B<T> t; };"),
        ("move-base", mover, "struct M : P, B<T> {};"),
        ("destructor-member", dtor, "struct M { P a; B<T> t; };"),
        ("destructor-member-last", dtor, "struct M { B<T> t; P a; };"),
        ("destructor-base", dtor, "struct M : P, B<T> {};"),
        ("destructor-overrider", dtor, "struct M : V { B<T> t; };"),
        ("copy-assignment-member", assign, "struct M { P a; B<T> t; };"),
        ("copy-assignment-member-last", assign, "struct M { B<T> t; P a; };"),
        ("copy-assignment-base", assign, "struct M : P, B<T> {};"),
        ("inherited-base", inherit, "struct M : P { using P::P; B<T> t; };"),
    ];
    for (name, [first, later, call], class) in forms {
        let classes = format!(
            "struct P {{ {first} }};\nstruct V {{ virtual ~V() noexcept(false); }};\n\
             template <class T> struct B {{ {} }};\ntemplate <class T> {class}\n",
            later.replace('@', "Tr<T>::value")
        );
        let types = ["!__is_same(S<X>, int[])", "__is_same(S<X>, int[])"];
        let form = (ARRAY, ARRAY_OTHER, ARRAY_READER);
        check_pair(&format!("throws-array-{name}"), form, &classes, call, types);
        let types = ["__is_same(S<X>, int)", "__is_same(S<X>, long)"];
        let form = (FRIEND, FRIEND_OTHER, FRIEND_READER);
        check_pair(&format!("throws-friend-{name}"), form, &classes, call, types);
    }
}

/// A written specification that depends on a template parameter keeps its
/// charge: nothing records what it read.
#[test]
fn a_call_is_charged_for_a_written_specification() {
    let copy = "template <class T> struct M { M(const M &) noexcept(Tr<T>::value) {} };\n";
    let function = "template <class T> void sw(T &) noexcept(Tr<T>::value) {}\n";
    let forms = [("copy", copy, "M<T>(dv<const M<T>>())"), ("function", function, "sw(dv<T>())")];
    for (name, classes, call) in forms {
        let array = ["!__is_same(S<X>, int[])", "__is_same(S<X>, int[])"];
        let form = (ARRAY, ARRAY_OTHER, ARRAY_READER);
        check_pair(&format!("written-array-{name}"), form, classes, call, array);
        let friend = ["__is_same(S<X>, int)", "__is_same(S<X>, long)"];
        let form = (FRIEND, FRIEND_OTHER, FRIEND_READER);
        check_pair(&format!("written-friend-{name}"), form, classes, call, friend);
    }
}

/// A specification that reads nothing beyond the member's own declaration,
/// or only complete declarations, costs no certificate.
#[test]
fn a_specification_that_reads_nothing_open_costs_nothing() {
    let forms = [
        ("empty", "template <class T> struct M { };", "M<T>()"),
        ("scalar", "template <class T> struct M { T t; };", "M<T>()"),
        (
            "plain-class",
            "struct B { B() noexcept {} };\ntemplate <class T> struct M { B t; };",
            "M<T>()",
        ),
        (
            "called-noexcept",
            "template <class T> struct B { B() noexcept {} };\n\
             template <class T> struct M { B<T> t; };",
            "M<T>()",
        ),
        (
            "called-without",
            "template <class T> struct B { B() {} };\n\
             template <class T> struct M { B<T> t; };",
            "M<T>()",
        ),
        (
            "defaulted-noexcept",
            "template <class T> struct M { M() noexcept = default; };",
            "M<T>()",
        ),
        (
            "destructor-noexcept",
            "template <class T> struct M { ~M() noexcept = default; };",
            "dv<M<T>>().~M()",
        ),
    ];
    for (name, classes, call) in forms {
        let source = format!(
            "struct X {{ int v; }};\ntemplate <class T> T &dv() noexcept;\n{classes}\n\
             template <class T> concept S = requires {{ {call}; }};\nstatic_assert(S<X>);\n"
        );
        check(&format!("computed-exc-nothing-{name}"), &source, "cert=1");
    }
}

/// The charge does not depend on which reader makes the compiler compute the
/// specification, nor on whether that reader is in a precompiled header.
#[test]
fn a_reader_after_the_computation_is_charged_too() {
    for (kind, ..) in KINDS {
        let (classes, call) = classes(kind, "Tr<T>::value");
        let header = format!(
            "{ARRAY}{classes}template <class T> concept First = requires {{ {call}; }};\n\
             static_assert(First<X>);\n"
        );
        let source = format!(
            "template <class T> concept S = requires {{ {call}; }};\nstatic_assert(S<X>);\n"
        );
        let dir = scratch(&format!("computed-exc-later-{kind}"));
        std::fs::write(dir.join("h.h"), header).unwrap();
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            compile(&dir, level, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
            for from in [["-include", "h.h"], ["-include-pch", "h.pch"]] {
                let args = [&from[..], &["-fsyntax-only", "-fkiln-dump-written-refs", "a.cpp"]];
                let dump = compile(&dir, level, &args.concat());
                for name in ["First", "S"] {
                    let got = verdicts(&dump, name);
                    assert_eq!(got, ["cert=0"], "{kind}: {name}, {from:?}, level {level}\n{dump}");
                }
            }
        }
    }
}
