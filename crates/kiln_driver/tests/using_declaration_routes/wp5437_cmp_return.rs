//! WP-5437: a deleted defaulted comparison whose return type is written
//! as a name (a typedef of `bool`, `std::strong_ordering`). Its subobject
//! comparisons' lookups are read from its `decl-init` row at the
//! declarator-id, whatever the return type is spelled as
//! ([class.compare.default], spec/ast.md §18.15.2, §18.16.7).

use super::wp5436::Moved;
use super::wp5437::{run_compat, run_with};

const EQ: &[Moved<'_>] = &[(&["mason"], "operator==")];
const LESS: &[Moved<'_>] = &[(&["mason"], "operator<")];

/// The answer and the token-less rows, the same with keys and without.
fn run(name: &str, src: &str, moved: &[Moved<'_>]) -> (String, Vec<String>) {
    let (answer, rows) = run_with(name, &[("use.cpp", src)], moved, true);
    let (off, off_rows) = run_with(name, &[("use.cpp", src)], moved, false);
    assert_eq!(answer, off, "keys on and off differ");
    let decl_inits = |r: &[String]| -> Vec<String> {
        r.iter().filter(|x| x.starts_with("decl-init@")).cloned().collect()
    };
    assert_eq!(decl_inits(&rows), decl_inits(&off_rows), "keys on and off differ");
    (answer, rows)
}

fn decl_inits(rows: &[String]) -> Vec<&str> {
    rows.iter().filter(|x| x.starts_with("decl-init@")).map(String::as_str).collect()
}

/// The reviewer's repro: `V` has no usable `==` (the template's
/// substitution fails), so `W`'s `==` is deleted; its return type is the
/// typedef `B`.
const TYPEDEF: &str = "namespace mason { struct Z {}; bool operator==(Z, Z); }
template <class T, class = typename T::nope> bool operator==(const T &, const T &);
struct V {};
using B = bool;
struct W { V v; B operator==(const W &) const = default; };
";

#[test]
fn gaps_a_deleted_comparison_with_a_typedef_return_type() {
    let src = format!("{TYPEDEF}using namespace mason;\n");
    let (answer, rows) = run("wp5437-ret-typedef", &src, EQ);
    assert_eq!(answer, "Unknown\n  TokenLess(decl-init @use.cpp:5:19) ImplicitLookup\n");
    assert_eq!(decl_inits(&rows), ["decl-init@use.cpp:5:19"]);
}

/// `std::strong_ordering operator<=>` over a member without `<=>`: the
/// synthesized three-way comparison looks up `<=>`, `==` and `<`
/// ([class.spaceship]/1). The `operator==` the defaulted `<=>` declares
/// ([class.compare.default]/5) is deleted too, at the same declarator-id;
/// it looks up `==` only, which does not move. Once with a local
/// `std::strong_ordering`, once with `<compare>`.
#[test]
fn gaps_a_deleted_spaceship_with_a_named_return_type() {
    let src = "namespace std { struct strong_ordering { int v; static const strong_ordering less, equal, greater; }; }
namespace mason { struct Z {}; bool operator<(Z, Z); }
struct V {};
struct W { V v; std::strong_ordering operator<=>(const W &) const = default; };
using namespace mason;
";
    let (answer, rows) = run("wp5437-ret-ordering", src, LESS);
    assert_eq!(answer, "Unknown\n  TokenLess(decl-init @use.cpp:4:38) ImplicitLookup\n");
    assert_eq!(decl_inits(&rows), ["decl-init@use.cpp:4:38", "decl-init@use.cpp:4:38"]);
    let src = "#include <compare>
namespace mason { struct Z {}; bool operator<(Z, Z); }
struct V {};
struct W { V v; std::strong_ordering operator<=>(const W &) const = default; };
using namespace mason;
";
    for keys in [true, false] {
        let (answer, rows) =
            run_compat("wp5437-ret-compare", &[("use.cpp", src)], LESS, keys, &[19, 22]);
        assert_eq!(answer, "Unknown\n  TokenLess(decl-init @use.cpp:4:38) ImplicitLookup\n");
        assert_eq!(decl_inits(&rows), ["decl-init@use.cpp:4:38", "decl-init@use.cpp:4:38"]);
    }
}

/// The directive does not reach the moved `mason::operator==`.
#[test]
fn clears_a_deleted_comparison_with_a_named_return_type_whose_directive_misses() {
    let src = format!("{TYPEDEF}namespace other {{ int k(); }}\nusing namespace other;\n");
    let (answer, rows) = run("wp5437-ret-other", &src, EQ);
    assert_eq!(answer, "Exact\n");
    assert_eq!(decl_inits(&rows), ["decl-init@use.cpp:5:19"]);
}

/// A usable comparison with a named return type selects
/// `mason::operator==` through the directive, which its subobject row
/// witnesses; it has no `decl-init` row.
#[test]
fn witnesses_a_usable_comparison_with_a_named_return_type() {
    let src = "struct V {};
namespace mason { bool operator==(V, V); }
using namespace mason;
using B = bool;
struct W { V v; B operator==(const W &) const = default; };
";
    let (answer, rows) = run("wp5437-ret-usable", src, EQ);
    assert!(
        answer.starts_with("Exact\n  TokenLess(defaulted-cmp-member")
            && answer.contains("found=mason::operator=="),
        "{answer}"
    );
    assert!(decl_inits(&rows).is_empty(), "{rows:#?}");
}

/// A comparison with a named return type deleted for a reference member
/// looks nothing up, and records no row.
#[test]
fn records_no_row_for_a_named_return_comparison_deleted_without_lookups() {
    let src = "namespace mason { struct Z {}; bool operator==(Z, Z); }
using B = bool;
using namespace mason;
struct R { int &r; B operator==(const R &) const = default; };
";
    let (answer, rows) = run("wp5437-ret-ref", src, EQ);
    assert_eq!(answer, "Exact\n");
    assert!(decl_inits(&rows).is_empty(), "{rows:#?}");
}

/// A class template's comparison with a typedef return type, deleted for
/// the specialization a concept's requirement forms.
#[test]
fn gaps_a_deleted_comparison_of_a_specialization_with_a_typedef_return_type() {
    let src = "namespace mason { struct Z {}; bool operator==(Z, Z); }
struct V {};
using B = bool;
using namespace mason;
template <class T> struct Bx { T v; B operator==(const Bx &) const = default; };
template <class T> concept Eq = requires (T a) { a == a; };
static_assert(!Eq<Bx<V>>);
";
    let (answer, rows) = run("wp5437-ret-spec", src, EQ);
    assert_eq!(answer, "Unknown\n  TokenLess(decl-init @use.cpp:5:39) ImplicitLookup\n");
    assert_eq!(decl_inits(&rows), ["decl-init@use.cpp:5:39"]);
}
