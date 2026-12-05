// WP-4569, [temp.names] and [temp.expl.spec].
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 38:32 error "reference to 'S' is ambiguous"
//@ diag: 35:28 note "candidate found by name lookup is 'ClassSecond::S'"
//@ diag: 36:31 note "candidate found by name lookup is 'ClassSecond::I::S'"
//@ diag: 38:41 error "unknown type name 'UnknownType'"
//@ diag: 44:31 error "reference to 'S' is ambiguous"
//@ diag: 41:10 note "candidate found by name lookup is 'ClassFirst::S'"
//@ diag: 42:49 note "candidate found by name lookup is 'ClassFirst::I::S'"
//@ diag: 44:40 error "unknown type name 'UnknownType'"
//@ diag: 50:31 error "reference to 'S' is ambiguous"
//@ diag: 47:28 note "candidate found by name lookup is 'EnumSecond::S'"
//@ diag: 48:29 note "candidate found by name lookup is 'EnumSecond::I::S'"
//@ diag: 50:40 error "unknown type name 'UnknownType'"
//@ diag: 56:30 error "reference to 'S' is ambiguous"
//@ diag: 53:14 note "candidate found by name lookup is 'EnumFirst::S'"
//@ diag: 54:49 note "candidate found by name lookup is 'EnumFirst::I::S'"
//@ diag: 56:39 error "unknown type name 'UnknownType'"
//@ diag: 62:29 error "reference to 'S' is ambiguous"
//@ diag: 59:7 note "candidate found by name lookup is 'VarFirst::S'"
//@ diag: 60:49 note "candidate found by name lookup is 'VarFirst::I::S'"
//@ diag: 62:38 error "unknown type name 'UnknownType'"
//@ diag: 68:34 error "reference to 'S' is ambiguous"
//@ diag: 65:8 note "candidate found by name lookup is 'FunctionFirst::S'"
//@ diag: 66:49 note "candidate found by name lookup is 'FunctionFirst::I::S'"
//@ diag: 68:43 error "unknown type name 'UnknownType'"
//@ diag: 74:35 error "reference to 'S' is ambiguous"
//@ diag: 71:13 note "candidate found by name lookup is 'NamespaceFirst::S'"
//@ diag: 72:49 note "candidate found by name lookup is 'NamespaceFirst::I::S'"
//@ diag: 74:44 error "unknown type name 'UnknownType'"

namespace ClassSecond {
  template<class T> struct S;
  inline namespace I { struct S; }
}
template<> struct ClassSecond::S<int> { UnknownType member; };

namespace ClassFirst {
  struct S;
  inline namespace I { template<class T> struct S; }
}
template<> struct ClassFirst::S<int> { UnknownType member; };

namespace EnumSecond {
  template<class T> struct S;
  inline namespace I { enum S : int; }
}
template<> struct EnumSecond::S<int> { UnknownType member; };

namespace EnumFirst {
  enum class S : int;
  inline namespace I { template<class T> struct S; }
}
template<> struct EnumFirst::S<int> { UnknownType member; };

namespace VarFirst {
  int S;
  inline namespace I { template<class T> struct S; }
}
template<> struct VarFirst::S<int> { UnknownType member; };

namespace FunctionFirst {
  void S();
  inline namespace I { template<class T> struct S; }
}
template<> struct FunctionFirst::S<int> { UnknownType member; };

namespace NamespaceFirst {
  namespace S {}
  inline namespace I { template<class T> struct S; }
}
template<> struct NamespaceFirst::S<int> { UnknownType member; };
