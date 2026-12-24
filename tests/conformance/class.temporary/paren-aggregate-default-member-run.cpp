// [class.temporary]/6: in an aggregate initialized from a parenthesized
// expression-list, what an element of the written list binds persists to
// the end of the full-expression; a reference member the list leaves to
// its default member initializer extends its temporary, as in the braced
// form. clang 19 and 22 do the same.
//@ expect: run
//@ std: c++20
//@ xfail(gcc): GCC 14 and 16.1 do not extend the temporary of a default member initializer in a parenthesized initialization
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) {}
  Y(const Y &) = delete;
  ~Y() { printf("~%d ", v); }
};
Y mk(int i) { return Y(i); }
struct D { int k; const Y &r = mk(1); };
struct Two { int k; const Y &r = mk(1); const Y &q = mk(2); };
struct Mixed { const Y &w; const Y &r = mk(1); };
struct Outer { D d; int k; };
struct Agg { const Y &r; };
struct Member { int k; Agg a{mk(1)}; };
struct RefD { const D &d; };
struct Rvalue { int k; Y &&r = mk(1); };
template <class T> struct Tmpl { T k; const Y &r = mk(1); };
#define T(...)                                                                 \
  {                                                                            \
    Y a(10);                                                                   \
    __VA_ARGS__;                                                               \
    Y b(20);                                                                   \
    printf("- ");                                                              \
  }                                                                            \
  printf("|\n");
int main() {
  T(D x{1})
  T(D x(1))
  T(D x = D(1))
  T(auto x = D(1))
  T(const D x(1))
  T(Two x(1))
  T(Mixed x{mk(3)})
  T(Mixed x(mk(3)))
  T(Outer x(D(1), 2))
  T(Outer x(D{1}, 2))
  T(Outer x{D(1), 2})
  T(Outer x = Outer(D(1), 2))
  T(Outer x(Outer(D(1), 2).d, 2))
  T(RefD x(D(1)))
  T(RefD x{D(1)})
  T(Member x{1})
  T(Member x(1))
  T(Rvalue x(1))
  T(Tmpl<int> x(1))
  T(D x[1](D(1)))
  T(D x[2]{D(1), D{1}})
  T(D x = a.v ? D(1) : D(2))
  T(const D &x = D(1))
}
