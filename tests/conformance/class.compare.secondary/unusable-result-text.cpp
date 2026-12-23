// [class.compare.secondary]/2: the text at the use of a defaulted secondary
// comparison whose rewritten candidate has no usable result, and at the
// definition of one that is ambiguous with its own reversed form or defaulted
// after its first declaration (WP-5610).
//@ verify
//@ std: c++20
//@ args: -ferror-limit=0
//@ skip(clang): clang builds the comparison's body at the use and diagnoses the body
#include "../cmp.categories/Inputs/compare.h"
struct X {}; struct Yes { operator bool() const; }; struct Explicit { explicit operator bool() const; };
struct Deleted {}; bool operator<(Deleted, int) = delete;
struct NotBool {}; Explicit operator<(NotBool, int);
namespace ne_class {
struct L; X operator==(const L&, const L&);
// expected-note@-1 {{because 'x != y' would be invalid: return type 'X' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'}}
struct L { int v; bool operator!=(const L&) const = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a != b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted}}
}
namespace ne_convertible {
struct L; Yes operator==(const L&, const L&);
// expected-note@-1 {{because 'x != y' would be invalid: return type 'Yes' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'}}
struct L { int v; friend bool operator!=(const L&, const L&) = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a != b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted}}
}
namespace ne_void {
struct L; void operator==(const L&, const L&);
// expected-note@-1 {{because 'x != y' would be invalid: return type 'void' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'}}
struct L { int v; bool operator!=(const L&) const = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a.operator!=(b); }
// expected-error@-1 {{attempt to use a deleted function}}
}
namespace lt_class {
struct L; X operator<=>(const L&, const L&);
// expected-note@-1 {{because '(x <=> y) < 0' would be invalid: invalid operands to binary expression ('X' and 'int')}}
struct L { int v; bool operator<(const L&) const = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a < b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator<' is implicitly deleted}}
}
namespace ge_void {
struct L { int v; void operator<=>(const L&) const; friend bool operator>=(const L&, const L&) = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
// expected-note@-2 {{because '(x <=> y) >= 0' would be invalid: invalid operands to binary expression ('void' and 'int')}}
// expected-note@-3 {{candidate function has been implicitly deleted}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
bool call(const L& a, const L& b) { return operator>=(a, b); }
// expected-error@-1 {{call to deleted function 'operator>='}}
}
namespace lt_deleted {
struct L; Deleted operator<=>(const L&, const L&);
// expected-note@-1 {{because '(x <=> y) < 0' would be invalid: overload resolution selected deleted operator '<'}}
struct L { int v; bool operator<(const L&) const = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a < b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator<' is implicitly deleted}}
}
namespace lt_not_bool {
struct L; NotBool operator<=>(const L&, const L&);
// expected-note@-1 {{because '(x <=> y) < 0' would be invalid: no viable conversion from returned value of type 'Explicit' to function return type 'bool'}}
struct L { int v; bool operator<(const L&) const = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a < b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator<' is implicitly deleted}}
}
namespace lt_address {
struct L; X operator<=>(const L&, const L&);
// expected-note@-1 {{because '(x <=> y) < 0' would be invalid: invalid operands to binary expression ('X' and 'int')}}
struct L { int v; bool operator<(const L&) const = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
auto p = &L::operator<;
// expected-error@-1 {{attempt to use a deleted function}}
}
namespace lt_virtual {
struct L; X operator<=>(const L&, const L&);
// expected-note@-1 {{because '(x <=> y) < 0' would be invalid: invalid operands to binary expression ('X' and 'int')}}
struct L { virtual bool operator<(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{replace 'default' with 'delete'}}
}
namespace lt_template {
template <class T> struct L { T v; X operator<=>(const L&) const; bool operator<(const L&) const = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
// expected-note@-2 {{because '(x <=> y) < 0' would be invalid: invalid operands to binary expression ('X' and 'int')}}
bool use(const L<int>& a) { return a < a; }
// expected-error@-1 {{object of type 'const L<int>' cannot be compared because its 'operator<' is implicitly deleted}}
}
namespace ne_own_reversed {
struct L; struct A { A(const L&); }; bool operator==(const L&, A);
// expected-note@-1 2 {{candidate function (with reversed parameter order)}}
// expected-note@-2 2 {{candidate function}}
struct L { int v; bool operator!=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a != b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted}}
}
namespace ne_own_reversed_private_base {
struct L; struct B { int v; private: bool operator==(const B&) const; };
bool operator==(const B&, const L&);
// expected-note@-1 {{candidate function (with reversed parameter order)}}
// expected-note@-2 {{candidate function}}
struct L : B { bool operator!=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 {{replace 'default' with 'delete'}}
}
namespace lt_own_reversed {
struct L; struct A { A(const L&); }; std::strong_ordering operator<=>(const L&, A);
// expected-note@-1 {{candidate function (with reversed parameter order)}}
// expected-note@-2 {{candidate function}}
struct L { int v; friend bool operator<(const L&, const L&) = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator<' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 {{replace 'default' with 'delete'}}
}
namespace ge_own_reversed_private_base {
struct L; struct B { int v; private: std::strong_ordering operator<=>(const B&) const; };
std::strong_ordering operator<=>(const B&, const L&);
// expected-note@-1 {{candidate function (with reversed parameter order)}}
// expected-note@-2 {{candidate function}}
struct L : B { bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 {{replace 'default' with 'delete'}}
}
namespace out_of_class {
struct L; X operator<=>(const L&, const L&); X operator==(const L&, const L&);
// expected-note@-1 {{because '(x <=> y) < 0' would be invalid: invalid operands to binary expression ('X' and 'int')}}
// expected-note@-2 {{because 'x != y' would be invalid: return type 'X' of selected 'operator==' function for rewritten '!=' comparison is not 'bool'}}
struct L { bool operator<(const L&) const; friend bool operator!=(const L&, const L&); };
bool L::operator<(const L&) const = default;
// expected-error@-1 {{defaulting this relational comparison operator would delete it after its first declaration}}
bool operator!=(const L&, const L&) = default;
// expected-error@-1 {{defaulting this equality comparison operator would delete it after its first declaration}}
struct M; struct A { A(const M&); }; std::strong_ordering operator<=>(const M&, A);
// expected-note@-1 {{candidate function (with reversed parameter order)}}
// expected-note@-2 {{candidate function}}
struct M { bool operator<(const M&) const; };
bool M::operator<(const M&) const = default;
// expected-error@-1 {{defaulting this relational comparison operator would delete it after its first declaration}}
// expected-note@-2 {{defaulted 'operator<' is implicitly deleted because implied comparison is ambiguous}}
template <class T> struct T1 { X operator<=>(const T1&) const; bool operator<(const T1&) const; };
// expected-note@-1 {{because '(x <=> y) < 0' would be invalid: invalid operands to binary expression ('X' and 'int')}}
template <class T> bool T1<T>::operator<(const T1&) const = default;
// expected-error@-1 {{defaulting this relational comparison operator would delete it after its first declaration}}
bool use(const T1<int>& a) { return a < a; }
// expected-note@-1 {{in instantiation of member function 'out_of_class::T1<int>::operator<' requested here}}
}
struct NG; struct NA { NA(const NG&); }; bool operator==(const NG&, NA);
// expected-note@-1 2 {{candidate function (with reversed parameter order)}}
// expected-note@-2 2 {{candidate function}}
struct NG { bool operator!=(const NG&) const = default; };
// expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool use(const NG& a, const NG& b) { return a != b; }
// expected-error@-1 {{object of type 'const NG' cannot be compared because its 'operator!=' is implicitly deleted}}
struct TX { X operator<=>(const TX&) const; bool operator<(const TX&) const = default; };
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
// expected-note@-2 {{because '(x <=> y) < 0' would be invalid: invalid operands to binary expression ('X' and 'int')}}
bool use(const TX& a, const TX& b) { return a < b; }
// expected-error@-1 {{object of type 'const TX' cannot be compared because its 'operator<' is implicitly deleted}}
