// WP-4587, [temp.explicit]. Function overload sets reach partial ordering.
// Ambiguous name lookup emits one diagnostic group per declaration.
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang>=22
//@ skip(clang): Clang repeats some diagnostic groups three times.
//@ strict-diags
//@ diag: 40:20 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 37:23 note "explicit instantiation candidate function 'FDef::f<int>' template here [with T = int]"
//@ diag: 38:44 note "explicit instantiation candidate function 'FDef::I::f<int>' template here [with T = int]"
//@ diag: 46:28 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 43:44 note "explicit instantiation candidate function 'FDecl::I::f<int>' template here [with T = int]"
//@ diag: 44:23 note "explicit instantiation candidate function 'FDecl::f<int>' template here [with T = int]"
//@ diag: 52:20 error "reference to 'vt' is ambiguous"
//@ diag: 49:23 note "candidate found by name lookup is 'VDef::vt'"
//@ diag: 50:44 note "candidate found by name lookup is 'VDef::I::vt'"
//@ diag: 58:28 error "reference to 'vt' is ambiguous"
//@ diag: 55:44 note "candidate found by name lookup is 'VDecl::I::vt'"
//@ diag: 56:23 note "candidate found by name lookup is 'VDecl::vt'"
//@ diag: 64:20 error "reference to 'vt' is ambiguous"
//@ diag: 61:7 note "candidate found by name lookup is 'VVar::vt'"
//@ diag: 62:44 note "candidate found by name lookup is 'VVar::I::vt'"
//@ diag: 70:26 error "reference to 'vt' is ambiguous"
//@ diag: 67:44 note "candidate found by name lookup is 'VFn::I::vt'"
//@ diag: 68:8 note "candidate found by name lookup is 'VFn::vt'"
//@ diag: 76:20 error "reference to 'f' is ambiguous"
//@ diag: 73:7 note "candidate found by name lookup is 'FVar::f'"
//@ diag: 74:44 note "candidate found by name lookup is 'FVar::I::f'"
//@ diag: 82:35 error "reference to 'f' is ambiguous"
//@ diag: 79:23 note "candidate found by name lookup is 'FVarTemplate::f'"
//@ diag: 80:44 note "candidate found by name lookup is 'FVarTemplate::I::f'"
//@ diag: 88:20 error "reference to 'f' is ambiguous"
//@ diag: 85:10 note "candidate found by name lookup is 'FTag::f'"
//@ diag: 86:44 note "candidate found by name lookup is 'FTag::I::f'"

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
