//@ expect: compile-fail
//@ std: c++26
//@ strict-diags
//@ diag: 11:42 error "recursive evaluation of default argument"
//@ diag: 12:24 note "default argument used here"
//@ diag: 10:47 error "recursive evaluation of default argument"
//@ diag: 13:25 note "default argument used here"

struct S {
  template<class T> static constexpr int f(T, int x = 8) { return x; }
  template<> constexpr int f<char>(char, int x) { return x; }
  using Use = decltype(f('a'));
  using Use2 = decltype(f(1));
};

// [class.mem.general]/7. These aliases precede the complete-class replay.
