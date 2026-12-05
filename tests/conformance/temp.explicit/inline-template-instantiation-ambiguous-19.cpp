// WP-4587, [temp.explicit]. Function overload sets reach partial ordering.
// Ambiguous name lookup emits one diagnostic group per declaration.
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang<22
//@ strict-diags
//@ diag: 39:20 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 36:23 note "explicit instantiation candidate function 'FDef::f<int>' template here [with T = int]"
//@ diag: 37:44 note "explicit instantiation candidate function 'FDef::I::f<int>' template here [with T = int]"
//@ diag: 45:28 error "partial ordering for explicit instantiation of 'f' is ambiguous"
//@ diag: 42:44 note "explicit instantiation candidate function 'FDecl::I::f<int>' template here [with T = int]"
//@ diag: 43:23 note "explicit instantiation candidate function 'FDecl::f<int>' template here [with T = int]"
//@ diag: 51:20 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 48:23 note "candidate found by name lookup is 'VDef::vt'"
//@ diag: 49:44 note "candidate found by name lookup is 'VDef::I::vt'"
//@ diag: 57:28 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 54:44 note "candidate found by name lookup is 'VDecl::I::vt'"
//@ diag: 55:23 note "candidate found by name lookup is 'VDecl::vt'"
//@ diag: 63:20 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 60:7 note "candidate found by name lookup is 'VVar::vt'"
//@ diag: 61:44 note "candidate found by name lookup is 'VVar::I::vt'"
//@ diag: 69:26 error "reference to 'vt' is ambiguous" dup(clang)
//@ diag: 66:44 note "candidate found by name lookup is 'VFn::I::vt'"
//@ diag: 67:8 note "candidate found by name lookup is 'VFn::vt'"
//@ diag: 75:20 error "reference to 'f' is ambiguous"
//@ diag: 72:7 note "candidate found by name lookup is 'FVar::f'"
//@ diag: 73:44 note "candidate found by name lookup is 'FVar::I::f'"
//@ diag: 81:35 error "reference to 'f' is ambiguous" dup(clang)
//@ diag: 78:23 note "candidate found by name lookup is 'FVarTemplate::f'"
//@ diag: 79:44 note "candidate found by name lookup is 'FVarTemplate::I::f'"
//@ diag: 87:20 error "reference to 'f' is ambiguous"
//@ diag: 84:10 note "candidate found by name lookup is 'FTag::f'"
//@ diag: 85:44 note "candidate found by name lookup is 'FTag::I::f'"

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
