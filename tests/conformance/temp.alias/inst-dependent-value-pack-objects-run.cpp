// [temp.variadic]: a function template-id need not be called, and a
// variable template-id can be the object of an assignment (WP-6382).
//@ expect: run
//@ std: c++20
//@ stdout: 2 8 8 8 8
//@ stdout: 13 14 8 3
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool Q, class X, class Y> using Ct = typename C<Q, X, Y>::type;
struct A { int x; };
struct B { int x; double y; };
#define TR __is_same(V<decltype(T::x)>, void)
template <class T> int fc() { return sizeof(T); }
template <int (*F)()> struct AT { static int v() { return F(); } };
template <bool> int vb = 5;
template <class... T> void run() {
  ((void)fc<Ct<TR, A, B>>, ...);
  printf("%d %d %d %d %d\n", (0 + ... + (int)(fc<Ct<TR, A, B>> == fc<A>)),
         (0 + ... + (*fc<Ct<TR, A, B>>)()), (0 + ... + AT<fc<Ct<TR, A, B>>>::v()),
         (0 + ... + (true ? fc<Ct<TR, A, B>> : nullptr)()),
         (0 + ... + [](auto p) { return p(); }(&fc<Ct<TR, A, B>>)));
  int values[] = {++vb<TR>...};
  int read = (0 + ... + *&vb<TR>);
  int sizes = (0 + ... + (int)sizeof(decltype(vb<TR>)));
  ((vb<TR> = 3), ...);
  printf("%d %d %d %d\n", values[0] + values[1], read, sizes, vb<true>);
}
int main() { run<A, B>(); }
