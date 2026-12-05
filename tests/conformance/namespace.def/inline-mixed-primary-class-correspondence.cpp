// WP-4569, [class.pre]/3 and [basic.scope.scope]/4, /7.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): silently discards ambiguous primary class template definitions
//@ diag: 33:38 error "reference to 'S' is ambiguous"
//@ diag: 29:28 note "candidate found by name lookup is 'EnumSecond::S'"
//@ diag: 31:29 note "candidate found by name lookup is 'EnumSecond::I::S'"
//@ diag: 39:37 error "reference to 'S' is ambiguous"
//@ diag: 36:14 note "candidate found by name lookup is 'EnumFirst::S'"
//@ diag: 37:49 note "candidate found by name lookup is 'EnumFirst::I::S'"
//@ diag: 45:41 error "reference to 'S' is ambiguous"
//@ diag: 42:28 note "candidate found by name lookup is 'TypedefSecond::S'"
//@ diag: 43:36 note "candidate found by name lookup is 'TypedefSecond::I::S'"
//@ diag: 51:38 error "reference to 'S' is ambiguous"
//@ diag: 48:9 note "candidate found by name lookup is 'AliasFirst::S'"
//@ diag: 49:49 note "candidate found by name lookup is 'AliasFirst::I::S'"
//@ diag: 57:47 error "reference to 'S' is ambiguous"
//@ diag: 54:28 note "candidate found by name lookup is 'AliasTemplateSecond::S'"
//@ diag: 55:48 note "candidate found by name lookup is 'AliasTemplateSecond::I::S'"
//@ diag: 63:46 error "reference to 'S' is ambiguous"
//@ diag: 60:27 note "candidate found by name lookup is 'AliasTemplateFirst::S'"
//@ diag: 61:49 note "candidate found by name lookup is 'AliasTemplateFirst::I::S'"
//@ diag: 69:43 error "reference to 'S' is ambiguous"
//@ diag: 66:28 note "candidate found by name lookup is 'NamespaceSecond::S'"
//@ diag: 67:34 note "candidate found by name lookup is 'NamespaceSecond::I::S'"

namespace EnumSecond {
  template<class T> struct S;
  template<class T> using Original = S<T>;
  inline namespace I { enum S : int; }
}
template<class T> struct EnumSecond::S { UnknownType member; };

namespace EnumFirst {
  enum class S : int;
  inline namespace I { template<class T> struct S; }
}
template<class T> struct EnumFirst::S { UnknownType member; };

namespace TypedefSecond {
  template<class T> struct S;
  inline namespace I { typedef int S; }
}
template<class T> struct TypedefSecond::S { UnknownType member; };

namespace AliasFirst {
  using S = int;
  inline namespace I { template<class T> struct S; }
}
template<class T> struct AliasFirst::S { UnknownType member; };

namespace AliasTemplateSecond {
  template<class T> struct S;
  inline namespace I { template<class T> using S = T; }
}
template<class T> struct AliasTemplateSecond::S { UnknownType member; };

namespace AliasTemplateFirst {
  template<class T> using S = T;
  inline namespace I { template<class T> struct S; }
}
template<class T> struct AliasTemplateFirst::S { UnknownType member; };

namespace NamespaceSecond {
  template<class T> struct S;
  inline namespace I { namespace S {} }
}
template<class T> struct NamespaceSecond::S { UnknownType member; };

template<class T> concept Complete = requires { sizeof(T); };
static_assert(!Complete<EnumSecond::Original<int>>);
static_assert(!Complete<AliasTemplateFirst::I::S<int>>);
