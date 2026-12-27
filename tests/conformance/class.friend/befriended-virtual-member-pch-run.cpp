// [class.friend]/1: a class of a precompiled header that befriends virtual
// member functions of another class has its own layout and properties in the
// consumer, and so have the constants the header computed (WP-5993).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/befriended-virtual-member.h
//@ stdout: 4 4 1 0 0 3 2 8 5
static_assert(sizeof(t1) == 1 && sizeof(T1<int>) == 4 && !__is_abstract(T1<int>));
extern "C" int printf(const char *, ...);
struct D : P { int d; };
int main() {
  P p{3};
  A a{1}, b{2};
  a = b;
  D d{{4}, 5};
  printf("%d %d %d %d %d %d %d %d %d\n", (int)sizeof(P), size_p, assign_a, __is_polymorphic(P),
         __is_abstract(P), p.i, a.i, (int)sizeof(D), d.d);
}
