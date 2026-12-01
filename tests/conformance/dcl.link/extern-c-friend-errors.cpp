// [dcl.link]/4, /6 (WP-3922): friend declarations inside `extern "C"` chain
// with `extern "C"` declarations in other namespaces, so incompatible
// signatures and duplicate definitions are diagnosed in either order.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:31 error "conflicting types for 'cf1'"
//@ diag: 14:51 note "previous declaration is here"
//@ diag: 18:51 error "conflicting types for 'cf2'"
//@ diag: 17:31 note "previous definition is here"
//@ diag: 21:31 error "redefinition of 'cf3'"
//@ diag: 20:51 note "previous definition is here"
//@ diag: 24:51 error "redefinition of 'cf4'"
//@ diag: 23:31 note "previous definition is here"
namespace a { extern "C" { struct S { friend void cf1(int); }; } }
namespace b { extern "C" void cf1(double) {} }

namespace c { extern "C" void cf2(double) {} }
namespace d { extern "C" { struct S { friend void cf2(int); }; } }

namespace e { extern "C" { struct S { friend void cf3(int) {} }; } }
namespace f { extern "C" void cf3(int) {} }

namespace g { extern "C" void cf4(int) {} }
namespace h { extern "C" { struct S { friend void cf4(int) {} }; } }
