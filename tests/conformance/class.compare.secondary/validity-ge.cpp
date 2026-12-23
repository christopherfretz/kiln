// [class.compare.secondary]/2: when a defaulted `>=` stays deleted or
// ill-formed, and the valid forms next to it (WP-5610): no usable `<=>`, one
// that is ambiguous, inaccessible, deleted or declared too late, an operator
// of the same name that is the better match, a result that is not usable.
//@ verify
//@ std: c++20
//@ args: -Wno-tautological-constant-compare -ferror-limit=0
#include "../cmp.categories/Inputs/compare.h"
template <class T> concept usable = requires(const T& a, const T& b) { a >= b; };
namespace none_in {
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace none_friend {
struct L { int v; friend bool operator>=(const L&, const L&) = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
static_assert(!usable<L>);
}
namespace none_out {
struct L { int v; bool operator>=(const L&) const; };
bool L::operator>=(const L&) const = default;
// expected-error@-1 {{defaulting this relational comparison operator would delete it after its first declaration}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
bool use(const L& a, const L& b) { return a >= b; }
}
namespace none_nonmem {
struct L { int v; friend bool operator>=(const L&, const L&); };
bool operator>=(const L&, const L&) = default;
// expected-error@-1 {{defaulting this relational comparison operator would delete it after its first declaration}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
bool use(const L& a, const L& b) { return a >= b; }
}
namespace samename_nonmember {
struct L; std::strong_ordering operator<=>(const L&, const L&); bool operator>=(const L&, const L&);
// expected-note@-1 2 {{defaulted 'operator>=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison}}
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{replace 'default' with 'delete'}}
// expected-note@-3 {{explicitly defaulted function was implicitly deleted here}}
bool g(const L& a, const L& b) { return a.operator>=(b); }
// expected-error@-1 {{attempt to use a deleted function}}
}
namespace samename_only {
struct L; bool operator>=(const L&, const L&);
// expected-note@-1 2 {{defaulted 'operator>=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison}}
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{replace 'default' with 'delete'}}
// expected-note@-3 {{explicitly defaulted function was implicitly deleted here}}
bool g(const L& a, const L& b) { return a.operator>=(b); }
// expected-error@-1 {{attempt to use a deleted function}}
}
namespace samename_after_primary {
struct L; bool operator>=(const L&, const L&); std::strong_ordering operator<=>(const L&, const L&);
// expected-note@-1 2 {{defaulted 'operator>=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison}}
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{replace 'default' with 'delete'}}
// expected-note@-3 {{explicitly defaulted function was implicitly deleted here}}
bool g(const L& a, const L& b) { return a.operator>=(b); }
// expected-error@-1 {{attempt to use a deleted function}}
}
namespace ambig_member_nonmember {
struct L; std::strong_ordering operator<=>(const L&, const L&);
// expected-note@-1 2 {{candidate function}}
struct L { int v; std::strong_ordering operator<=>(const L&) const; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 2 {{candidate function}}
// expected-note@-4 {{replace 'default' with 'delete'}}
// expected-note@-5 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace ambig_member_friend {
struct L { int v; std::strong_ordering operator<=>(const L&) const; friend std::strong_ordering operator<=>(const L&, const L&); friend bool operator>=(const L&, const L&) = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 2 {{candidate function}}
// expected-note@-4 {{replace 'default' with 'delete'}}
static_assert(!usable<L>);
}
namespace ambig_two_ns {
namespace n { struct L; }
namespace m { struct B { int v; }; std::strong_ordering operator<=>(const n::L&, const n::L&); }
// expected-note@-1 2 {{candidate function}}
namespace n { std::strong_ordering operator<=>(const L&, const L&);
// expected-note@-1 2 {{candidate function}}
struct L : m::B { bool operator>=(const L&) const = default; }; }
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
using n::L;
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace private_base {
struct B { int v; private: std::strong_ordering operator<=>(const B&) const; };
// expected-note@-1 2 {{declared private here}}
struct L : B { bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because it would invoke a private 'operator<=>' member of}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace protected_base {
struct B { int v; protected: std::strong_ordering operator<=>(const B&) const; };
struct L : B { bool operator>=(const L&) const = default; };
bool use(const L& a, const L& b) { return a >= b; }
}
namespace private_base_nonmember_too {
struct L; struct B { int v; private: std::strong_ordering operator<=>(const B&) const; };
std::strong_ordering operator<=>(const B&, const L&);
// expected-note@-1 {{ambiguity is between a regular call to this operator and a call with the argument order reversed}}
struct L : B { bool operator>=(const L&) const = default; };
// expected-warning@-1 {{ISO C++20 considers use of overloaded operator '>='}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-note@-1 {{in defaulted relational comparison operator for 'L' first required here}}
}
namespace deleted_nonmember {
struct L; std::strong_ordering operator<=>(const L&, const L&) = delete;
// expected-note@-1 2 {{'operator<=>' has been explicitly marked deleted here}}
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because it would invoke a deleted comparison function}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace deleted_hidden {
struct L { int v; friend std::strong_ordering operator<=>(const L&, const L&) = delete; friend bool operator>=(const L&, const L&) = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because it would invoke a deleted comparison function}}
// expected-note@-3 {{'operator<=>' has been explicitly marked deleted here}}
// expected-note@-4 {{replace 'default' with 'delete'}}
static_assert(!usable<L>);
}
namespace deleted_member {
struct L { int v; std::strong_ordering operator<=>(const L&) const = delete; friend bool operator>=(const L&, const L&) = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because it would invoke a deleted comparison function}}
// expected-note@-3 {{'operator<=>' has been explicitly marked deleted here}}
// expected-note@-4 {{replace 'default' with 'delete'}}
static_assert(!usable<L>);
}
namespace int_nonmember {
struct L; int operator<=>(const L&, const L&);
struct L { int v; bool operator>=(const L&) const = default; };
bool use(const L& a, const L& b) { return a >= b; }
}
namespace int_member {
struct L { int v; int operator<=>(const L&) const; friend bool operator>=(const L&, const L&) = default; };
bool use(const L& a, const L& b) { return a >= b; }
}
namespace booltype_nonmember {
struct L; struct X { operator bool() const; }; X operator<=>(const L&, const L&);
struct L { int v; bool operator>=(const L&) const = default; };
bool use(const L& a, const L& b) { return a >= b; }
}
namespace wrong_return {
struct L; std::strong_ordering operator<=>(const L&, const L&);
struct L { int v; int operator>=(const L&) const = default; };
// expected-error@-1 {{return type for defaulted relational comparison operator must be 'bool', not 'int'}}
}
namespace conversion_only {
struct L { int v; operator int() const; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because a builtin comparison function using this conversion would be the best match for the comparison}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace conversion_and_nonmember {
struct L; std::strong_ordering operator<=>(const L&, const L&);
struct L { int v; operator int() const; bool operator>=(const L&) const = default; };
bool use(const L& a, const L& b) { return a >= b; }
}
namespace constexpr_from_nonconstexpr {
struct L; std::strong_ordering operator<=>(const L&, const L&);
// expected-note@-1 {{non-constexpr comparison function declared here}}
struct L { int v; constexpr bool operator>=(const L&) const = default; };
// expected-error@-1 {{defaulted definition of relational comparison operator cannot be declared constexpr because it invokes a non-constexpr comparison function}}
bool use(const L& a, const L& b) { return a >= b; }
}
namespace nonconst_params_only {
struct L; std::strong_ordering operator<=>(L&, L&);
// expected-note@-1 2 {{candidate function not viable: 1st argument ('const L') would lose const qualifier}}
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace declared_after {
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
std::strong_ordering operator<=>(const L&, const L&);
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace heterogeneous_ambig {
struct L; struct A { A(const L&); }; std::strong_ordering operator<=>(const L&, A);
// expected-note@-1 {{ambiguity is between a regular call to this operator and a call with the argument order reversed}}
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{ISO C++20 considers use of overloaded operator '>='}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-note@-1 {{in defaulted relational comparison operator for 'L' first required here}}
}
namespace constraint_fails {
struct L; template <class T> requires (sizeof(T) > 1000) std::strong_ordering operator<=>(const T&, const T&);
// expected-note@-1 2 {{candidate template ignored: constraints not satisfied [with T = L]}}
// expected-note@-2 2 {{because 'sizeof(constraint_fails::L) > 1000' (4 > 1000) evaluated to false}}
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace worse_samename_base {
struct B { int v; }; struct L; bool operator>=(const B&, const B&); std::strong_ordering operator<=>(const L&, const L&);
struct L : B { bool operator>=(const L&) const = default; };
bool use(const L& a, const L& b) { return a >= b; }
}
namespace better_samename {
struct B { int v; }; struct L; bool operator>=(const L&, const L&); std::strong_ordering operator<=>(const B&, const B&);
// expected-note@-1 2 {{defaulted 'operator>=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison}}
struct L : B { bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{replace 'default' with 'delete'}}
// expected-note@-3 {{explicitly defaulted function was implicitly deleted here}}
bool g(const L& a, const L& b) { return a.operator>=(b); }
// expected-error@-1 {{attempt to use a deleted function}}
}
namespace hidden_by_inner_ns {
namespace n { struct L; }
std::strong_ordering operator<=>(const n::L&, const n::L&);
namespace n { struct Q {}; std::strong_ordering operator<=>(Q, Q);
// expected-note@-1 2 {{candidate function not viable: no known conversion from 'const L' to 'Q' for 1st argument}}
struct L { int v; bool operator>=(const L&) const = default; }; }
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
using n::L;
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace unused {
struct L; std::strong_ordering operator<=>(const L&, const L&);
struct L { int v; bool operator>=(const L&) const = default; };
}
namespace unused_friend_member {
struct L { int v; std::strong_ordering operator<=>(const L&) const; friend bool operator>=(const L&, const L&) = default; };
}
namespace unused_none {
struct L { int v; bool operator>=(const L&) const = default; };
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
}
namespace byvalue_nonconst_member {
struct L { int v; std::strong_ordering operator<=>(L&); friend bool operator>=(L, L) = default; };
bool use(const L& a, const L& b) { return a >= b; }
}
namespace noexcept_ {
struct L; std::strong_ordering operator<=>(const L&, const L&) noexcept; struct K; std::strong_ordering operator<=>(const K&, const K&);
struct L { int v; bool operator>=(const L&) const = default; };
struct K { int v; bool operator>=(const K&) const = default; };
extern L l; extern K k;
static_assert(noexcept(l >= l)); static_assert(!noexcept(k >= k));
}
namespace constexpr_ {
struct L; constexpr std::strong_ordering operator<=>(const L&, const L&); struct K; std::strong_ordering operator<=>(const K&, const K&);
struct L { int v; bool operator>=(const L&) const = default; };
constexpr std::strong_ordering operator<=>(const L&, const L&) { return std::strong_ordering::equal; }
struct K { int v; bool operator>=(const K&) const = default; };
// expected-note@-1 {{declared here}}
constexpr L l{1}; constexpr K q{1};
static_assert((l >= l) == true);
constexpr bool z = q >= q;
// expected-error@-1 {{constexpr variable 'z' must be initialized by a constant expression}}
// expected-note@-2 {{non-constexpr function 'operator>=' cannot be used in a constant expression}}
}
namespace ct_none {
template <class T> struct S { T v; bool operator>=(const S&) const = default; }; using L = S<int>;
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
// expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'S<int>'}}
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' (aka 'const S<int>') cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace ct_ambig {
template <class T> struct S; template <class T> std::strong_ordering operator<=>(const S<T>&, const S<T>&);
template <class T> struct S { T v; std::strong_ordering operator<=>(const S&) const; friend bool operator>=(const S&, const S&) = default; }; using L = S<int>;
bool use(const L& a, const L& b) { return a >= b; }
}
namespace ct_deleted {
template <class T> struct S { T v; std::strong_ordering operator<=>(const S&) const = delete; friend bool operator>=(const S&, const S&) = default; }; using L = S<int>;
static_assert(!usable<L>);
}
namespace ct_samename {
template <class T> struct S; bool operator>=(const S<int>&, const S<int>&); std::strong_ordering operator<=>(const S<int>&, const S<int>&);
// expected-note@-1 {{defaulted 'operator>=' is implicitly deleted because this non-rewritten comparison function would be the best match for the comparison}}
template <class T> struct S { T v; bool operator>=(const S&) const = default; }; using L = S<int>;
// expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
bool g(const L& a, const L& b) { return a.operator>=(b); }
// expected-error@-1 {{attempt to use a deleted function}}
}
namespace local_none {
int f() { struct L { int v; bool operator>=(const L&) const = default; }; L a{1}; return a >= a; }
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because there is no viable three-way comparison function for 'L'}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-error@-4 {{object of type 'L' cannot be compared because its 'operator>=' is implicitly deleted}}
// expected-note@-5 {{explicitly defaulted function was implicitly deleted here}}
}
namespace local_ambig {
struct B { int v; }; struct C2 { int w; }; std::strong_ordering operator<=>(const B&, const B&); std::strong_ordering operator<=>(const C2&, const C2&);
// expected-note@-1 4 {{candidate function}}
int f() { struct L : B, C2 { bool operator>=(const L&) const = default; }; L a{{1},{2}}; return a >= a; }
// expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
// expected-note@-2 2 {{defaulted 'operator>=' is implicitly deleted because implied comparison is ambiguous}}
// expected-note@-3 {{replace 'default' with 'delete'}}
// expected-error@-4 {{object of type 'L' cannot be compared because its 'operator>=' is implicitly deleted}}
// expected-note@-5 {{explicitly defaulted function was implicitly deleted here}}
}
