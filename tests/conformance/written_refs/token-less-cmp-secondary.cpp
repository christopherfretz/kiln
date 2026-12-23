// The rewritten `==` or `<=>` of a defaulted secondary comparison is a
// subobject row's operator (spec/ast.md §18.16.4, WP-5610): the routes of the
// ordinary lookup at the `= default` for a non-member it finds, `adl` routes
// for a hidden friend, none for a member.
//@ std: c++20
//@ written-refs: token-less-cmp-secondary.refs
namespace std {
struct strong_ordering {
  int v;
  static const strong_ordering less, equal, greater;
  friend constexpr bool operator==(strong_ordering, int) { return true; }
  friend constexpr bool operator<(strong_ordering, int) { return true; }
};
}
namespace n {
struct member { bool operator==(const member&) const; friend bool operator!=(const member&, const member&) = default; };
struct before;
bool operator==(const before&, const before&);
std::strong_ordering operator<=>(const before&, const before&);
struct before { bool operator!=(const before&) const = default; bool operator<(const before&) const = default; };
struct hidden { friend bool operator==(const hidden&, const hidden&); bool operator!=(const hidden&) const = default; };
}
namespace a { struct ordinary; }
bool operator==(const a::ordinary&, const a::ordinary&);
namespace a { struct ordinary { bool operator!=(const ordinary&) const = default; }; }
namespace b { struct used; }
namespace u { bool operator==(const b::used&, const b::used&); }
namespace b { using u::operator==; struct used { bool operator!=(const used&) const = default; }; }
namespace c { struct through; }
namespace v { bool operator==(const c::through&, const c::through&); }
namespace c { using namespace v; struct through { bool operator!=(const through&) const = default; }; }
