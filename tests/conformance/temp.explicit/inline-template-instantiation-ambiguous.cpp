// WP-4587, [temp.explicit]. Function overload sets reach partial ordering.
// Ambiguous name lookup emits one diagnostic group per declaration.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 38:20 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 35:23 note "explicit instantiation candidate function 'FDef::f<int>' template here [with T = int]"
//@ diag: 36:44 note "explicit instantiation candidate function 'FDef::I::f<int>' template here [with T = int]"
//@ diag: 44:28 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 41:44 note "explicit instantiation candidate function 'FDecl::I::f<int>' template here [with T = int]"
//@ diag: 42:23 note "explicit instantiation candidate function 'FDecl::f<int>' template here [with T = int]"
//@ diag: 50:20 error "reference to 'vt' is ambiguous"
//@ diag: 47:23 note "candidate found by name lookup is 'VDef::vt'"
//@ diag: 48:44 note "candidate found by name lookup is 'VDef::I::vt'"
//@ diag: 56:28 error "reference to 'vt' is ambiguous"
//@ diag: 53:44 note "candidate found by name lookup is 'VDecl::I::vt'"
//@ diag: 54:23 note "candidate found by name lookup is 'VDecl::vt'"
//@ diag: 62:20 error "reference to 'vt' is ambiguous"
//@ diag: 59:7 note "candidate found by name lookup is 'VVar::vt'"
//@ diag: 60:44 note "candidate found by name lookup is 'VVar::I::vt'"
//@ diag: 68:26 error "reference to 'vt' is ambiguous"
//@ diag: 65:44 note "candidate found by name lookup is 'VFn::I::vt'"
//@ diag: 66:8 note "candidate found by name lookup is 'VFn::vt'"
//@ diag: 74:20 error "reference to 'f' is ambiguous"
//@ diag: 71:7 note "candidate found by name lookup is 'FVar::f'"
//@ diag: 72:44 note "candidate found by name lookup is 'FVar::I::f'"
//@ diag: 80:35 error "reference to 'f' is ambiguous"
//@ diag: 77:23 note "candidate found by name lookup is 'FVarTemplate::f'"
//@ diag: 78:44 note "candidate found by name lookup is 'FVarTemplate::I::f'"
//@ diag: 86:20 error "reference to 'f' is ambiguous"
//@ diag: 83:10 note "candidate found by name lookup is 'FTag::f'"
//@ diag: 84:44 note "candidate found by name lookup is 'FTag::I::f'"

namespace FDef {
  template<class T> T f(T t) { return t; }
  inline namespace I { template<class T> T f(T t) { return t; } }
}
template int FDef::f<int>(int);

namespace FDecl {
  inline namespace I { template<class T> T f(T t) { return t; } }
  template<class T> T f(T t) { return t; }
}
extern template int FDecl::f<int>(int);

namespace VDef {
  template<class T> T vt = 1;
  inline namespace I { template<class T> T vt = 2; }
}
template int VDef::vt<int>;

namespace VDecl {
  inline namespace I { template<class T> T vt = 1; }
  template<class T> T vt = 2;
}
extern template int VDecl::vt<int>;

namespace VVar {
  int vt;
  inline namespace I { template<class T> T vt = 2; }
}
template int VVar::vt<int>;

namespace VFn {
  inline namespace I { template<class T> T vt = 2; }
  void vt();
}
extern template int VFn::vt<int>;

namespace FVar {
  int f;
  inline namespace I { template<class T> T f(T t) { return t; } }
}
template int FVar::f<int>(int);

namespace FVarTemplate {
  template<class T> T f;
  inline namespace I { template<class T> T f(T t) { return t; } }
}
extern template int FVarTemplate::f<int>(int);

namespace FTag {
  struct f {};
  inline namespace I { template<class T> T f(T t) { return t; } }
}
template int FTag::f<int>(int);
