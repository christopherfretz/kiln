// Deduction and an explicit alias template-id share the same underlying
// lookup for each type, whichever use instantiates the alias first. The
// alias template's own rows are made by the same key in either order
// (`made=`, spec/ast.md §18.14.12): a use served from the alias or
// satisfaction cache links the rows it replays to the hit's key.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-ctad-both-orders.refs
struct Base { struct X { int m; }; };
namespace n {
struct S : Base { struct X { int m; }; };
struct Other : Base { struct X { char m; }; };
}
template <class...> using void_t = void;

template <class U, class T> struct G4 { G4(T) {} };
template <class T> using GA4 = G4<void_t<typename T::X>, T>;
GA4<n::S> rhs_explicit_first{n::S{}};
GA4 rhs_deduced_second{n::S{}};
GA4 rhs_deduced_first{n::Other{}};
GA4<n::Other> rhs_explicit_second{n::Other{}};

template <class T> struct G3 { G3(T) {} };
template <class T> requires requires { typename T::X; }
using GA3 = G3<T>;
GA3<n::S> requires_explicit_first{n::S{}};
GA3 requires_deduced_second{n::S{}};
GA3 requires_deduced_first{n::Other{}};
GA3<n::Other> requires_explicit_second{n::Other{}};

static_assert(__is_same(decltype(rhs_explicit_first), G4<void, n::S>));
static_assert(__is_same(decltype(rhs_deduced_second), decltype(rhs_explicit_first)));
static_assert(__is_same(decltype(rhs_deduced_first), G4<void, n::Other>));
static_assert(__is_same(decltype(rhs_explicit_second), decltype(rhs_deduced_first)));
static_assert(__is_same(decltype(requires_explicit_first), G3<n::S>));
static_assert(__is_same(decltype(requires_deduced_second), decltype(requires_explicit_first)));
static_assert(__is_same(decltype(requires_deduced_first), G3<n::Other>));
static_assert(__is_same(decltype(requires_explicit_second), decltype(requires_deduced_first)));
