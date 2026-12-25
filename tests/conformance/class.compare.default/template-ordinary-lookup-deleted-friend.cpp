// [class.compare.default]/1, [temp.dep.candidate]: a friend comparison of a
// class template, deleted because its operator is declared after the
// template. kiln's text is the member form's, as for a friend of an
// ordinary class (`M`); clang 19 and 22 print "overload resolution selected
// deleted operator '=='" for both (WP-5557).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): another text for a deleted friend comparison
//@ diag: 21:32 warning "explicitly defaulted equality comparison operator is implicitly deleted"
//@ diag: 21:17 note "defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'"
//@ diag: 21:65 note "replace 'default' with 'delete'"
//@ diag: 23:20 error "object of type 'L<e::E>' cannot be compared because its 'operator==' is implicitly deleted"
//@ diag: 20:48 note "explicitly defaulted function was implicitly deleted here"
//@ diag: 20:33 note "defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'"
//@ diag: 24:14 error "object of type 'M' cannot be compared because its 'operator==' is implicitly deleted"
//@ diag: 21:32 note "explicitly defaulted function was implicitly deleted here"
//@ diag: 21:17 note "defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'"
namespace e { struct E { int v; }; }
template <class T> struct L { T m; friend bool operator==(const L&, const L&) = default; };
struct M { e::E m; friend bool operator==(const M&, const M&) = default; };
constexpr bool operator==(const e::E&, const e::E&) { return true; }
bool z = L<e::E>{} == L<e::E>{};
bool y = M{} == M{};
