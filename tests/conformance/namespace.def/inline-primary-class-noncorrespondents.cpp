// WP-4569, [class.pre]/3 and [basic.scope.scope]/4, /7.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ skip(clang): leaves valid qualified primary definitions incomplete

namespace VarSecond {
  template<class T> struct S;
  template<class T> using Original = S<T>;
  inline namespace I { int S; }
}
template<class T> struct VarSecond::S { int member; };
static_assert(sizeof(VarSecond::Original<int>) == sizeof(int));

namespace VarFirst {
  int S;
  inline namespace I { template<class T> struct S; }
}
template<class T> struct VarFirst::S { int member; };
static_assert(sizeof(VarFirst::I::S<int>) == sizeof(int));

namespace FunctionSecond {
  template<class T> struct S;
  inline namespace I { void S(); }
}
template<class T> struct FunctionSecond::S { int member; };

namespace FunctionTemplateFirst {
  template<class T> void S();
  inline namespace I { template<class T> struct S; }
}
template<class T> struct FunctionTemplateFirst::S { int member; };

namespace EnumeratorSecond {
  template<class T> struct S;
  inline namespace I { enum E { S }; }
}
template<class T> struct EnumeratorSecond::S { int member; };

namespace VariableTemplateSecond {
  template<class T> struct S;
  inline namespace I { template<class T> int S; }
}
template<class T> struct VariableTemplateSecond::S { int member; };

namespace Source { using S = int; }
namespace UsingAlias {
  template<class T> struct S;
  template<class T> using Original = S<T>;
  inline namespace I { using Source::S; }
}
template<class T> struct UsingAlias::S { int member; };
static_assert(sizeof(UsingAlias::Original<int>) == sizeof(int));
