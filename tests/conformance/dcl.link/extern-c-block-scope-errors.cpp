// [dcl.link]/4, /6 (WP-3923): block-scope `extern` variables and functions
// inside `extern "C"` chain with `extern "C"` entities in other namespaces, so
// conflicting types are diagnosed in either order.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:33 error "redeclaration of 'cv1' with a different type: 'double' vs 'int'"
//@ diag: 14:60 note "previous declaration is here"
//@ diag: 18:63 error "redeclaration of 'cv2' with a different type: 'double' vs 'int'"
//@ diag: 17:30 note "previous definition is here"
//@ diag: 21:31 error "conflicting types for 'cf1'"
//@ diag: 20:61 note "previous declaration is here"
//@ diag: 24:61 error "conflicting types for 'cf2'"
//@ diag: 23:31 note "previous definition is here"
namespace a { extern "C" { struct S { int m() { extern int cv1; return cv1; } }; } }
namespace b { extern "C" double cv1 = 1.0; }

namespace c { extern "C" int cv2 = 1; }
namespace d { extern "C" { struct S { int m() { extern double cv2; return (int)cv2; } }; } }

namespace e { extern "C" { struct S { int m() { extern void cf1(int); cf1(1); return 0; } }; } }
namespace f { extern "C" void cf1(double) {} }

namespace g { extern "C" void cf2(double) {} }
namespace h { extern "C" { struct S { int m() { extern void cf2(int); cf2(1); return 0; } }; } }
