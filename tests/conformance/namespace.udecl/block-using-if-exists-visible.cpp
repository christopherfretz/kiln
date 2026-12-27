// [class.friend]/11, [namespace.udecl]: a class or function the block itself
// declares conflicts with the target of a `using_if_exists` that names
// nothing, also when a local class befriends it, before its declaration or
// after it (WP-6501).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:14 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 22:5 note "target of using declaration"
//@ diag: 21:12 note "conflicting declaration"
//@ diag: 30:14 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 30:5 note "target of using declaration"
//@ diag: 28:12 note "conflicting declaration"
//@ diag: 38:14 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 38:5 note "target of using declaration"
//@ diag: 36:9 note "conflicting declaration"
namespace d {}
#define IF_EXISTS __attribute__((using_if_exists))
int befriended_first() {
  {
    struct F { friend struct a; };
    struct a {};
    using d::a IF_EXISTS;
  }
  return 1;
}
int declared_first() {
  {
    struct a;
    struct F { friend struct a; };
    using d::a IF_EXISTS;
  }
  return 1;
}
int function() {
  {
    int a(int);
    struct F { friend int a(int); };
    using d::a IF_EXISTS;
  }
  return 1;
}
