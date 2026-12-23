// [class.compare.default]/1: a class template's defaulted comparison with
// an explicit object parameter finds its member operators by unqualified
// lookup at the `= default` (WP-5557).
//@ expect: compile-ok
//@ std: c++23

// `this const L&`.
namespace l05 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(this const L&, const L&) = default; };
static_assert((L<e::E>{} == L<e::E>{} ? 7 : 50) == 7);
}
