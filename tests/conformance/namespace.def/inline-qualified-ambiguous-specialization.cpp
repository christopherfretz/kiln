// WP-4543: lookup of the primary template for a specialization must be unambiguous.
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang>=22
//@ strict-diags
//@ diag: 17:19 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 14:25 note "candidate found by name lookup is 'N::vt'"
//@ diag: 15:46 note "candidate found by name lookup is 'N::I::vt'"
//@ diag: 18:26 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 14:25 note "candidate found by name lookup is 'N::vt'"
//@ diag: 15:46 note "candidate found by name lookup is 'N::I::vt'"

namespace N {
  template<class T> int vt;
  inline namespace I { template<class T> int vt; }
}
template<> int N::vt<int> = 7;
template<class T> int N::vt<T*> = 7;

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
