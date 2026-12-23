// [class.compare.secondary]/2: without a using-directive the template `==` of
// another namespace is not found, and the defaulted `!=` is deleted
// (WP-5610). The valid form is nonmember-template-using-directive.cpp.
//@ verify
//@ std: c++20
namespace n { template<class T> constexpr bool operator==(const T&, const T&) { return true; } }
struct L { bool operator!=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator!=' is implicitly deleted because there is no viable 'operator==' for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool b = L{} != L{};
// expected-error@-1 {{object of type 'L' cannot be compared because its 'operator!=' is implicitly deleted}}
