namespace legacy {
struct Leaf {
  Leaf();
  Leaf(const Leaf&);
  Leaf(Leaf&&);
  Leaf& operator=(const Leaf&);
  Leaf& operator=(Leaf&&);
  int v;
};
struct W {
  W() = default;
  W(const W&) = default;
  W(W&&) = default;
  W& operator=(const W&) = default;
  W& operator=(W&&) = default;
  struct { union { Leaf a; int x; }; int y; };
};
struct B { struct { union { Leaf a; int x; }; int y; }; };
struct D : B { int k; };
struct H { B b; int k; };
struct A { B b[2]; };
struct Mixed { H h[2]; };
struct Deep : Mixed { int k; };
}

// Force implicit declarations without requiring a particular trait result.
namespace legacy {
#define PROBE(T) (__is_constructible(T, const T&) + __is_constructible(T, T&&) + \
                  __is_assignable(T&, const T&) + __is_assignable(T&, T&&))
int probe() {
  return PROBE(W) + PROBE(D) + PROBE(H) + PROBE(A) + PROBE(Mixed) + PROBE(Deep);
}
#undef PROBE
}
