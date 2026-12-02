//@ mode: diag
//@ std: c++26
//@ diag: 10:42 error "recursive evaluation of default argument"
//@ diag: 11:24 note "default argument used here"
//@ diag: 9:47 error "recursive evaluation of default argument"
//@ diag: 12:25 note "default argument used here"

struct S {
  template<class T> static constexpr int f(T, int x = 8) { return x; }
  template<> constexpr int f<char>(char, int x) { return x; }
  using Use = decltype(f('a'));
  using Use2 = decltype(f(1));
};
