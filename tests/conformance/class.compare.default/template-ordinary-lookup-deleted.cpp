// [class.compare.default]/1, [temp.dep.candidate]: an operator that only
// unqualified lookup at the instantiation would find (declared after the
// template), or that a nearer one hides, is not used: the defaulted
// comparison is deleted. One that is not constexpr makes the comparison
// not constant (WP-5557).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 30:14 error "object of type 'L<e::E>' cannot be compared because its 'operator==' is implicitly deleted"
//@ diag: 26:41 note "explicitly defaulted function was implicitly deleted here"
//@ diag: 26:33 note "defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'"
//@ diag: 31:17 error "object of type 'M<int>' cannot be compared because its 'operator==' is implicitly deleted"
//@ diag: 27:44 note "explicitly defaulted function was implicitly deleted here"
//@ diag: 27:36 note "defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'"
//@ diag: 38:33 error "object of type 'h::H<e::E>' cannot be compared because its 'operator==' is implicitly deleted"
//@ diag: 36:41 note "explicitly defaulted function was implicitly deleted here"
//@ diag: 36:33 note "defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'"
//@ diag: 35:16 note "candidate function not viable: no known conversion from 'const e::E' to 'Z' for 1st argument"
//@ diag: 39:40 error "object of type 'L<e::E>' cannot be compared because its 'operator==' is implicitly deleted"
//@ diag: 26:41 note "explicitly defaulted function was implicitly deleted here"
//@ diag: 26:33 note "defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'"
//@ diag: 46:16 error "constexpr variable 'k' must be initialized by a constant expression"
//@ diag: 46:30 note "non-constexpr function 'operator==' cannot be used in a constant expression"
//@ diag: 44:41 note "declared here"
namespace e { struct E { int v; }; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
template <class T> struct M { e::E m; bool operator==(const M&) const = default; };
constexpr bool operator==(e::E, e::E) { return true; }
bool f(L<e::E> a, M<int> b) {
  bool r = a == a;
  return r && b == b;
}
namespace h {
struct Z {};
constexpr bool operator==(Z, Z) { return true; }
template <class T> struct H { T m; bool operator==(const H&) const = default; };
}
bool g(h::H<e::E> a) { return a == a; }
bool h1(L<e::E> a) { return noexcept(a == a); }
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n {
inline bool operator==(const E&, const E&) { return false; }
template <class T> struct C { T m; bool operator==(const C&) const = default; };
}
constexpr bool k = n::C<E>{} == n::C<E>{};
