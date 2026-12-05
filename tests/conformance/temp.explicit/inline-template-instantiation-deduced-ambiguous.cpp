// WP-4587, [temp.explicit]. Deduced explicit instantiations check name lookup
// before matching a signature. Function overload sets still reach partial ordering.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 38:22 error "reference to 'f' is ambiguous"
//@ diag: 35:23 note "candidate found by name lookup is 'Struct::f'"
//@ diag: 36:31 note "candidate found by name lookup is 'Struct::I::f'"
//@ diag: 44:27 error "reference to 'f' is ambiguous"
//@ diag: 41:35 note "candidate found by name lookup is 'Enum::I::f'"
//@ diag: 42:23 note "candidate found by name lookup is 'Enum::f'"
//@ diag: 50:25 error "reference to 'f' is ambiguous"
//@ diag: 47:23 note "candidate found by name lookup is 'Ns::f'"
//@ diag: 48:34 note "candidate found by name lookup is 'Ns::I::f'"
//@ diag: 56:27 error "reference to 'f' is ambiguous"
//@ diag: 53:49 note "candidate found by name lookup is 'ClsTemplate::I::f'"
//@ diag: 54:23 note "candidate found by name lookup is 'ClsTemplate::f'"
//@ diag: 62:27 error "reference to 'f' is ambiguous"
//@ diag: 59:23 note "candidate found by name lookup is 'VarTemplate::f'"
//@ diag: 60:44 note "candidate found by name lookup is 'VarTemplate::I::f'"
//@ diag: 68:26 error "reference to 'f' is ambiguous"
//@ diag: 65:28 note "candidate found by name lookup is 'Var::I::f'"
//@ diag: 66:23 note "candidate found by name lookup is 'Var::f'"
//@ diag: 74:31 error "reference to 'f' is ambiguous"
//@ diag: 71:7 note "candidate found by name lookup is 'OuterVar::f'"
//@ diag: 72:44 note "candidate found by name lookup is 'OuterVar::I::f'"
//@ diag: 80:32 error "reference to 'f' is ambiguous"
//@ diag: 77:44 note "candidate found by name lookup is 'OuterVarTemplate::I::f'"
//@ diag: 78:23 note "candidate found by name lookup is 'OuterVarTemplate::f'"
//@ diag: 86:24 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 83:23 note "explicit instantiation candidate function 'SameKind::f<int>' template here [with T = int]"
//@ diag: 84:44 note "explicit instantiation candidate function 'SameKind::I::f<int>' template here [with T = int]"

namespace Struct {
  template<class T> T f(T t) { return t; }
  inline namespace I { struct f {}; }
}
template int Struct::f(int);

namespace Enum {
  inline namespace I { enum class f { zero }; }
  template<class T> T f(T t) { return t; }
}
extern template int Enum::f(int);

namespace Ns {
  template<class T> T f(T t) { return t; }
  inline namespace I { namespace f {} }
}
extern template int Ns::f(int);

namespace ClsTemplate {
  inline namespace I { template<class T> struct f {}; }
  template<class T> T f(T t) { return t; }
}
template int ClsTemplate::f(int);

namespace VarTemplate {
  template<class T> T f(T t) { return t; }
  inline namespace I { template<class T> T f; }
}
template int VarTemplate::f(int);

namespace Var {
  inline namespace I { int f; }
  template<class T> T f(T t) { return t; }
}
extern template int Var::f(int);

namespace OuterVar {
  int f;
  inline namespace I { template<class T> T f(T t) { return t; } }
}
extern template int OuterVar::f(int);

namespace OuterVarTemplate {
  inline namespace I { template<class T> T f(T t) { return t; } }
  template<class T> T f;
}
template int OuterVarTemplate::f(int);

namespace SameKind {
  template<class T> T f(T t) { return t; }
  inline namespace I { template<class T> T f(T t) { return t; } }
}
template int SameKind::f(int);
