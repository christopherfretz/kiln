//@ expect: compile-fail
//@ strict-diags
//@ diag: 9:28 error "duplicate member 'v'"
//@ diag: 8:28 note "previous declaration is here"
// [class.mem.general]/5, [temp.expl.spec]/2 (WP-3987).
struct S {
  template<class T> static constexpr int v = 0;
  template<> constexpr int v<int> = 1;
  template<> constexpr int v<int> = 2;
};
