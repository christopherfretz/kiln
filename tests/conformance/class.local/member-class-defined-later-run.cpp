// [class.local], [class.nest]/3: a member class of a local class can be declared
// in that class and defined later in the same block, also when the function is a
// template: the local class is not a template, so its member is one class whose
// definition is instantiated with the block (WP-5792). clang 19 and 22 give these
// values, g++ 13, 14 and 16.1 too except `member=1`
// (basic.lookup.qual.general/p3-member-qualifier-local-class-object-run.cpp);
// kiln rejected each template.
//@ expect: run
//@ stdout: call=3 member=2 dependent_member=6 union=8 in_member_function=10 deleted=7 | plain=3
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 2; } };
namespace N { using B = B1; }
struct X : B1, B2 { struct N { using B = B2; }; };

template <class T> int call(T) {
  struct L { struct F; };
  struct L::F { int m() { return 3; } };
  typename L::F f;
  return f.m();
}
// The class of `f` is complete where `f.N::B::m()` is, and has the name `N`.
template <class T> int member(T) {
  struct L { struct F; };
  struct L::F : X {};
  typename L::F f;
  return f.N::B::m();
}
template <class T> int dependent_member(T) {
  struct L { struct F; };
  struct L::F { T a = 6; };
  struct L::F *q;
  struct L::F r;
  q = &r;
  return q->a;
}
template <class T> int union_size(T) {
  struct L { union F; };
  union L::F { T a; char b[8]; };
  return sizeof(typename L::F);
}
template <class T> struct A {
  struct M;
  int g() {
    struct L { struct F; };
    struct L::F { T a = 6; int h() { return sizeof(*this); } };
    typename L::F f;
    return f.a + f.h();
  }
};
int r;
template <class T> int deleted(T) {
  struct L { struct F; F *p; ~L() { delete p; } };
  struct L::F { T a; F(T a) : a(a) {} ~F() { r += a; } };
  { L l{new typename L::F(7)}; }
  return r;
}
int plain() {
  struct L { struct F; };
  struct L::F { int m() { return 3; } };
  L::F f;
  return f.m();
}

int main() {
  printf("call=%d member=%d", call(0), member(0));
  printf(" dependent_member=%d union=%d", dependent_member(0), union_size(0));
  printf(" in_member_function=%d deleted=%d", A<int>{}.g(), deleted(0));
  printf(" | plain=%d\n", plain());
}
