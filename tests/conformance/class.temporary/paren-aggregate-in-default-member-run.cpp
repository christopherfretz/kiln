// [class.temporary]/6: a default member initializer that is itself a
// parenthesized aggregate initialization, `Agg a = Agg(mk())`. Used by a
// parenthesized list or by `T{...}` its temporary dies with the
// full-expression; used by the variable's own braces clang 20 and later
// extend it, clang 19 does not (the expected output is that of the clang
// of the level). `T{...}` in an arm of a conditional, or in an init-capture,
// counts as braces.
//@ expect: run
//@ std: c++20
//@ xfail(gcc): GCC 14 and 16.1 extend in neither list, clang 22 in the braced one
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) {}
  Y(const Y &) = delete;
  ~Y() { printf("~%d ", v); }
};
Y mk(int i) { return Y(i); }
struct Agg { const Y &r; };
struct Both { int k; Agg a = Agg(mk(5)); Agg b{mk(6)}; };
struct Paren { int k; Agg a = Agg(mk(5)); };
struct ParenRef { int k; const Agg &a = Agg(mk(5)); };
struct BraceRef { int k; const Agg &a = Agg{mk(5)}; };
struct Outer { Paren p; int k; };
struct Holder { const Paren &p; int k; };
#define T(...)                                                                 \
  {                                                                            \
    Y a(10);                                                                   \
    __VA_ARGS__;                                                               \
    Y b(20);                                                                   \
    printf("- ");                                                              \
  }                                                                            \
  printf("|\n");
int main() {
  T(Both x{1})
  T(Both x(1))
  T(Paren x{1})
  T(Paren x(1))
  T(Paren x = Paren{1})
  T(Paren x = Paren(1))
  T(Paren x = {1})
  T(Paren x[1]{{1}})
  T(Paren x[1]{Paren{1}})
  T(const Paren &x{1})
  T(const Paren &x = Paren{1})
  T(ParenRef x{1})
  T(ParenRef x(1))
  T(BraceRef x{1})
  T(BraceRef x(1))
  T(Paren x = a.v ? Paren{1} : Paren{2})
  T(Paren x = (a.v ? (Paren{1}) : Paren{2}))
  T(Paren x = a.v ? (a.v ? Paren{1} : Paren{2}) : Paren{3})
  T(Paren x = Paren(a.v ? Paren{1} : Paren{2}))
  T(Paren x = Paren(Paren{1}))
  T(Paren x[1]{a.v ? Paren{1} : Paren{2}})
  T(Paren x[1](a.v ? Paren{1} : Paren{2}))
  T(static Paren x = a.v ? Paren{1} : Paren{2})
  T(auto [k, m] = a.v ? Paren{1} : Paren{2})
  T(const Paren &x = a.v ? Paren{1} : Paren{2})
  T(Paren x = a.v ? Paren(1) : Paren(2))
  T(auto l = [x = Paren{1}] {})
  T(auto l = [x = a.v ? Paren{1} : Paren{2}] {})
  T(auto l = [x = Outer{Paren{1}, 2}] {})
  T(auto l = [x = Paren(1)] {})
  T(const auto &l = [x = Paren{1}] {})
  T(auto l = [x = Holder{Paren{1}, 2}] {})
  T(auto l = [&x = static_cast<const Paren &>(Paren{1})] {})
  T(Holder x{a.v ? Paren{1} : Paren{2}, 2})
  T(Outer x{a.v ? Paren{1} : Paren{2}, 2})
  T(Outer x = a.v ? Outer{Paren{1}, 2} : Outer{{2}, 2})
  T(Outer x{{1}, 2})
  T(Outer x{Paren{1}, 2})
  T(Outer x{Paren(1), 2})
  T(Outer x(Paren{1}, 2))
  T(Outer x(Paren(1), 2))
}
