// WP-4594
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 26:32 error "reference to 'S' is ambiguous"
//@ diag: 20:28 note "candidate found by name lookup is 'AliasSecond::S'"
//@ diag: 23:5 note "candidate found by name lookup is 'AliasSecond::I::S'"
//@ diag: 27:39 error "reference to 'S' is ambiguous"
//@ diag: 20:28 note "candidate found by name lookup is 'AliasSecond::S'"
//@ diag: 23:5 note "candidate found by name lookup is 'AliasSecond::I::S'"
//@ diag: 27:47 error "unknown type name 'UnknownType'"
//@ diag: 34:32 error "reference to 'U' is ambiguous"
//@ diag: 31:28 note "candidate found by name lookup is 'UsingSecond::U'"
//@ diag: 32:36 note "candidate found by name lookup is 'UsingSecond::I::U'"
//@ diag: 41:31 error "reference to 'U' is ambiguous"
//@ diag: 38:16 note "candidate found by name lookup is 'UsingFirst::U'"
//@ diag: 39:42 note "candidate found by name lookup is 'UsingFirst::I::U'"

namespace AliasSecond {
  template<class T> struct S;
  inline namespace I {
    template<class A>
    using S = A;
  }
}
template<> struct AliasSecond::S<int> {};
template<class T> struct AliasSecond::S<T*> { UnknownType member; };

namespace Else { template<class T> using U = T; }
namespace UsingSecond {
  template<class T> struct U;
  inline namespace I { using Else::U; }
}
template<> struct UsingSecond::U<int> {};

namespace Other { template<class T> struct U; }
namespace UsingFirst {
  using Other::U;
  inline namespace I { template<class T> using U = T; }
}
template<> struct UsingFirst::U<int> {};
