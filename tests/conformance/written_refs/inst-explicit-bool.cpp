// Per-specialization entries (spec/ast.md §18.9.2, §18.13.7, WP-3794):
// every dependent name and operator in an `explicit(bool)` specifier
// substituted with a template's own arguments gets a `spec=` row owned by
// the specialization whose condition was substituted: constructor templates,
// conversion function templates, user deduction guides, implicit deduction
// guides (from constructors and constructor templates), synthesized alias
// guides, member templates of class templates (both levels), explicit
// specializations, and deduced-but-unselected candidates. Conditions
// depending only on the enclosing class template keep their class
// specialization row, and SFINAE failures record no row.
//@ written-refs: inst-explicit-bool.refs
//@ std: c++20
namespace lib {
struct A {};
struct B {};
constexpr bool operator==(A, A) { return false; }
constexpr bool operator==(B, B) { return true; }
}

// 1. Constructor template in a class template
template <class T> struct K {
  template <class U> explicit(U{} == U{}) K(U);
};
K<int> k(lib::A{});

// 2. User-written deduction guide
template <class U> struct G { G(U); };
template <class U> explicit(U{} == U{}) G(U) -> G<U>;
G g(lib::A{});

// 3. Synthesized alias guide from user-written deduction guide
template <class T> using GA = G<T>;
GA ga = lib::A{};

// 4. Implicit guide from a constructor with explicit(bool)
template <class T> struct H {
  explicit(T{} == T{}) H(T);
};
H h = lib::A{};

// 5. Implicit guide from a constructor template with explicit(bool)
template <class T> struct HT {
  template <class U> explicit(U{} == U{}) HT(T, U);
};
HT ht = {1, lib::A{}};

// 6. Conversion function template
struct Conv {
  template <class U> explicit(U{} == U{}) operator U() const;
};
lib::A a = Conv{};

// 7. Member template of a class template (both T and U substituted)
template <class T> struct MT {
  template <class U> explicit(T{} == T{} || U{} == U{}) MT(U);
};
MT<lib::A> mt(lib::B{});

// 8. Explicit specializations of ctor, member ctor, and conversion templates
struct SpecCtor {
  template <class U> constexpr explicit(U{} == U{}) SpecCtor(U) {}
};
template <> constexpr SpecCtor::SpecCtor(lib::A) {}

template <class T> struct SpecMem {
  template <class U> constexpr explicit(U{} == U{}) SpecMem(U) {}
};
template <> template <> constexpr SpecMem<int>::SpecMem(lib::A) {}

struct SpecConv {
  template <class U> constexpr explicit(U{} == U{}) operator U() const { return {}; }
};
template <> constexpr SpecConv::operator lib::A() const { return {}; }

// 9. Condition depending only on enclosing class template T (unchanged)
template <class T> struct OnlyT {
  explicit(T{} == T{}) OnlyT(int);
};
OnlyT<lib::A> ot = 1;

// 10. Deduced-but-unselected candidate keeps its row (§18.9.3)
struct Multi {
  Multi(lib::B);
  template <class U> explicit(U{} == U{}) Multi(U, int = 0);
};
Multi m = lib::B{};

// 11. SFINAE failure in explicit(bool) records no row (§18.9.3)
namespace sf {
struct NoConstexpr {};
bool operator==(NoConstexpr, NoConstexpr);
}
template <class U> struct SFG { SFG(U); };
template <class U> explicit(U{} == U{}) SFG(U) -> SFG<U>;
SFG sfg(sf::NoConstexpr{});
