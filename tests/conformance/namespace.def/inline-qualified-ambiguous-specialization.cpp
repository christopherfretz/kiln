// WP-4543: lookup of the primary template for a specialization must be unambiguous.
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang>=22
//@ strict-diags
//@ diag: 20:19 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 17:25 note "candidate found by name lookup is 'N::vt'"
//@ diag: 18:46 note "candidate found by name lookup is 'N::I::vt'"
//@ diag: 21:26 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 17:25 note "candidate found by name lookup is 'N::vt'"
//@ diag: 18:46 note "candidate found by name lookup is 'N::I::vt'"
//@ diag: 27:22 error "reference to 'S' is ambiguous"
//@ diag: 24:28 note "candidate found by name lookup is 'C::S'"
//@ diag: 25:49 note "candidate found by name lookup is 'C::I::S'"

namespace N {
  template<class T> int vt;
  inline namespace I { template<class T> int vt; }
}
template<> int N::vt<int> = 7;
template<class T> int N::vt<T*> = 7;

namespace C {
  template<class T> struct S;
  inline namespace I { template<class T> struct S; }
}
template<> struct C::S<int> { int value; };

// Specializations through a single inline primary still find their target.
namespace Unique { inline namespace I {
  template<class T> constexpr int v = 0;
  template<class T> struct S;
} }
template<> constexpr int Unique::v<int> = 1;
template<class T> constexpr int Unique::v<T*> = 2;
template<> struct Unique::S<int> { static constexpr int value = 3; };
static_assert(Unique::I::v<int> == 1 && Unique::I::v<int*> == 2);
static_assert(Unique::I::S<int>::value == 3);
