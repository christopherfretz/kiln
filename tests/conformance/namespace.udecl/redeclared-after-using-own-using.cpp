// [temp.nondep]/1, [temp.res.general]/2: a call with neither a dependent name
// nor a dependent argument does not use a default argument added after the template, also when the class
// template has a using-declaration of its own, which its instantiation
// makes again. `Alone` calls m(long), as in clang 22, 19 and GCC 13, 14,
// 16.1. In `Beside` the call is ambiguous without the default argument, as
// in clang 22 and 19; GCC looks the name up again and accepts it. (Such a
// program is ill-formed, no diagnostic required.) (WP-5941)
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:29 error "call to member function 'm' is ambiguous"
//@ diag: 33:23 note "in instantiation of member function 'Beside<int>::call' requested here"
//@ diag: 18:8 note "candidate function"
//@ diag: 26:7 note "candidate function"
// clang-format off
struct B {
  constexpr B() {}
  int m(int, int);
  char m(long);
};
template <class T> struct Alone : B {
  using B::m;
  constexpr int size() { return sizeof(this->m(0)); }
};
template <class T> struct Beside : B {
  using B::m;
  int m(char *);
  int call() { return this->m(0); }
};
int B::m(int, int b = 5) { return b; }
char B::m(long) { return 2; }

static_assert(Alone<int>().size() == 1);
int i = Beside<int>().call();
