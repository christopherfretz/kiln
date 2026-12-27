//@ expect: run
//@ std: c++20
// WP-6004: static-member-template-declaration-run.cpp for a template argument
// written in the body of a template, or in an initializer that is instantiated
// with it: an instantiation does not start the static data member it names. A
// use of the member beside the argument does, in its own place, and so does an
// argument that depends on a parameter. Clang 19 treats a member template's
// specialization like the member, also a `const auto` one, whose type it does
// not know yet; clang 22 starts it. A member with a written type is started by a
// default argument that a call uses.
int count, started[32];
struct E {
  int n;
  E(int i) : n(i) { started[i] = ++count; }
  ~E() {}
};
template <class U, int I> struct M { static inline auto v = U(I); };
template <class U> struct W {
  U u;
  W(U u) : u(u) {}
  ~W() {}
};
template <class U, int I> struct D { static inline W v = W(U(I)); };
template <class U> struct N { template <int I> static inline auto w = U(I); };
int start(int i) { started[i] = ++count; return i; }
template <class U> struct C { template <int I> static inline const auto w = U(start(I)); };
template <auto *> struct X { static constexpr bool ok = true; };
int reg(const void *) { return 1; }

template <class T> int variable() { X<&M<E, 1>::v> x; return 0; }
template <class T> int value() { return X<&M<E, 2>::v>::ok; }
template <class T> int local_class() { struct L { X<&M<E, 3>::v> x; }; return sizeof(L); }
template <class T> int in_lambda() { return [] { return int(X<&M<E, 4>::v>::ok); }(); }
template <class T> struct Class {
  bool member = X<&M<E, 5>::v>::ok, other;
  Class() : other(X<&M<E, 6>::v>::ok) { X<&M<E, 7>::v> x; }
  static inline bool initializer = X<&M<E, 8>::v>::ok && reg(&count);
};
template <class T> int deduced_class() { X<&D<int, 9>::v> x; return X<&D<E, 9>::v>::ok; }
int a = variable<int>() + value<int>() + local_class<int>() + in_lambda<int>() + deduced_class<int>();
Class<int> object;
bool b = Class<int>::initializer;
auto generic = [](auto) { X<&M<E, 10>::v> x; return 0; };
int c = generic(1);

int plain() { X<&M<E, 11>::v> x; return 0; }
template <class T> int dependent() { X<&M<T, 12>::v> x; return 0; }
template <class T> int used() { X<&M<E, 14>::v> x; return reg(&M<E, 13>::v) + reg(&M<E, 14>::v); }
int d = dependent<E>() + used<int>();

template <class T> int member_template() { X<&N<E>::w<15>> x; return 0; }
int f = member_template<int>();
template <class T> int constant() { X<&C<int>::w<16>> x; return 0; }
template <class T> struct Base : X<&C<int>::w<17>> { X<&C<int>::w<18>> *member(); };
int g = constant<int>();
Base<int> h;
template <class U> struct Written { static inline int v = U(start(19)); };
template <class T> int default_argument(bool b = X<&Written<int>::v>::ok) { return b; }
int i = default_argument<int>();

int main() {
  for (int i = 1; i <= 10; ++i)
    if (started[i]) return i;
  for (int i = 11; i <= 14; ++i)
    if (!started[i]) return i;
  if (!started[19]) return 19;
  if (started[13] > started[14]) return 20;
  for (int i = 15; i <= 18; ++i)
    if (!started[i] != (__clang_major__ < 22)) return i;
}
