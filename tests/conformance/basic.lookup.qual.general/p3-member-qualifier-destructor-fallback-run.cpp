// [basic.lookup.qual.general]/3: a member-qualified name that ends a
// nested-name-specifier and is not found in the object's class undergoes
// unqualified lookup, in `x.N::B::~B()` as in `x.N::B::m()` (WP-5792). g++ 13, 14
// and 16.1 and kiln; clang 19 and 22 say "use of undeclared identifier 'N'" for
// the destructor and accept the other form.
//@ expect: run
//@ skip(clang): clang does not look a destructor's qualifier up where the expression is
//@ stdout: destructor=1 member=1 local=1
extern "C" int printf(const char *, ...);
int r;
struct B1 {
  ~B1() { r = 1; }
  int m() { return 1; }
};
namespace N { using B = B1; }
struct None : B1 {};

template <class T> union Box { Box() : t() {} ~Box() {} T t; };

template <class T> int destructor(T *t) { t->N::B::~B(); return r; }
template <class T> int member(T *t) { return t->N::B::m(); }
template <class T> int local() {
  struct L : T {};
  static Box<L> l;
  l.t.N::B::~B();
  return r;
}

int main() {
  static Box<None> none;
  printf("destructor=%d", destructor(&none.t));
  printf(" member=%d", member(&none.t));
  printf(" local=%d\n", local<None>());
}
