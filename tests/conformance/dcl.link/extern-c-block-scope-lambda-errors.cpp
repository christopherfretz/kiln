// [dcl.link]/6-7 (WP-3936): block-scope `extern` declarations inside lambdas
// and generic lambdas in `extern "C"` conflict with `extern "C"` declarations
// of incompatible parameter types in other namespaces, both immediately (when
// non-dependent) and on instantiation (when dependent).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:32 error "conflicting types for 'f1'"
//@ diag: 17:31 note "previous declaration is here"
//@ diag: 23:43 error "conflicting types for 'f2'"
//@ diag: 18:31 note "previous declaration is here"
//@ diag: 24:40 error "conflicting types for 'f3'"
//@ diag: 26:8 note "in instantiation of function template specialization"
//@ diag: 19:31 note "previous declaration is here"
//@ diag: 35:30 error "conflicting types for 'f4'"
//@ diag: 31:44 note "previous declaration is here"

namespace a1 { extern "C" int f1(double); }
namespace a2 { extern "C" int f2(double); }
namespace a3 { extern "C" int f3(double); }
extern "C" {
  void outer() {
    auto lam = [] { extern int f1(int); return f1(1); };
    auto nondep = [](auto x) { extern int f2(int); return f2(1) + (int)x; };
    auto dep = [](auto x) { extern int f3(decltype(x)); return f3(x); };
    (void)lam; (void)nondep;
    dep(1);
  }
}
extern "C" {
  void outer2() {
    auto nondep2 = [](auto x) { extern int f4(double); return f4(1.0) + (int)x; };
    (void)nondep2;
  }
}
namespace b { extern "C" int f4(int); }
