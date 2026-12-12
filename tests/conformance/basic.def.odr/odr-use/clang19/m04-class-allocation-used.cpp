// WP-5133 odr-use matrix, M04 (used twin): [basic.def.odr]/8: a class's non-placement allocation and deallocation functions are odr-used by the definition of a constructor, and the deallocation function by the destructor.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m04-class-allocation-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
typedef decltype(sizeof 0) size_t;
struct A {
  A();
  void *operator new(size_t);
  void operator delete(void *);
};
A::A() {}
struct B {
  ~B();
  void *operator new(size_t); // no constructor is defined
  void operator delete(void *);
};
B::~B() {}
struct D : A {
  D();
};
D::D() {} // uses A's, through the base
struct C {
  virtual ~C();
  void operator delete(void *);
};
C::~C() {}
