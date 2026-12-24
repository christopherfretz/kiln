// [class.temporary]/6: a temporary bound to a reference element of an
// aggregate of class type that is initialized from a parenthesized
// expression-list persists until the completion of the full-expression,
// whatever the aggregate initializes (P0960R3). It was extended to the
// variable's lifetime. Only that temporary: `const Tag &x = Tag(4, mk(1))`
// still extends the Tag (4). The braced form extends (the first line).
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
struct Y {
  int v;
  Y(int v) : v(v) {}
  Y(const Y &) = delete;
  ~Y() { printf("~%d ", v); }
};
Y mk(int i) { return Y(i); }
struct Agg { const Y &r; };
struct Two { const Y &r; const Y &q; };
struct In { Agg a; int k; };
struct Ref { const Agg &a; };
using A2 = Y[2];
struct Arr { const A2 &a; };
struct Tag {
  int id;
  const Y &r;
  ~Tag() { printf("~Tag%d ", id); }
};
struct Base : Agg { int k; };
struct Mem { Agg a; Mem() : a(mk(8)) {} };
#define T(...)                                                                 \
  {                                                                            \
    Y a(10);                                                                   \
    __VA_ARGS__;                                                               \
    printf("- ");                                                              \
  }                                                                            \
  printf("|\n");
int main() {
  T(Agg x{mk(1)})
  T(Agg x(mk(1)))
  T(Agg x = Agg(mk(1)))
  T(const Agg &x = Agg(mk(1)))
  T(auto &&[r] = Agg(mk(1)))
  T(static Agg x(mk(1)))
  T(Two x(mk(1), mk(2)))
  T(In x{Agg(mk(1)), 2})
  T(In x(Agg{mk(1)}, 2))
  T(Ref x{Agg(mk(1))})
  T(Ref x(Agg{mk(1)}))
  T(Agg x[2](Agg{mk(1)}, Agg{mk(2)}))
  T(Arr x(A2{Y(1), Y(2)}))
  T(const Y &x = (mk(1)))
  T(const Tag &x = Tag(4, mk(1)))
  T(const Tag &x = Tag{4, mk(1)})
  T(In x = In{Agg(mk(1)), 2})
  T(In x = In(Agg{mk(1)}, 2))
  T(const In &x = In{Agg(mk(1)), 2})
  T(const In &x = In(Agg{mk(1)}, 2))
  T(Agg x[1](Agg(mk(1))))
  T(delete new Agg(mk(1)))
  T(Base x(Agg{mk(1)}, 2))
  T(Mem x)
}
