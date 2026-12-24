// [temp.arg.nontype], [temp.deduct.general]/8: a type-constraint's argument
// that depends on a template parameter, or whose parameter's type does, is
// checked when it is known: a specialization's failure takes the template
// out of the overload set and is no error. clang 19 and 22 and GCC 16 agree
// (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 | 1 2 | 1 2 | 1 2 | 1 2 | 3 | 4 5
template <class T, char N> concept C = sizeof(T) >= N;
template <class T, class U, U N> concept Typed = sizeof(T) >= sizeof(N);

template <int N, C<N * 300> T> int value(T) { return 1; }
template <int N> int value(...) { return 2; }
template <class U, Typed<U, 1> T> int type(T) { return 1; }
template <class U> int type(...) { return 2; }
template <class U, class T> requires Typed<T, U, 1> int clause(T) { return 1; }
template <class U> int clause(...) { return 2; }
template <class U> struct Member {
  template <Typed<U, 1> T> int type(T) { return 1; }
  template <class T> requires Typed<T, U, 1> int clause(T) { return 1; }
  int type(...) { return 2; }
  int clause(...) { return 2; }
};
// The class can be instantiated, its member template not used.
struct NoValue {};
Member<NoValue> unused;

// The arguments beside a pack expansion.
template <class T, char... Ns> concept Rest = sizeof...(Ns) == 4;
template <char... Ns> struct Holder {
  template <Rest<1, Ns..., 2> T> int rest(T) { return 3; }
};

// A braced list that depends on a template parameter ([temp.arg.nontype]/2).
template <int N> struct Braced {
  template <C<{N}> T> int one(T) { return 4; }
  int abbreviated(Rest<{N}, 2, N, 4> auto) { return 5; }
};

// A constant of an unknown specialization, whose name is also that of a class
// template in scope (`Value`), is no error where it is written. kiln takes it
// for a type at a use, clang and GCC do not.
template <class T> struct Value {};
template <class Z> struct Outer;
template <> struct Outer<int *> { static constexpr int Value = 3; };
template <class Z> struct Outer : Value<Z> {
  template <C<Outer<Z *>::Value> T> static int unused(T);
  template <class Y, C<Outer<Y>::Value> T> static int unused2(Y, T);
};
Outer<int> outer;

extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d | %d %d | %d %d | %d %d | %d %d | %d | %d %d\n", value<0>(0), value<1>(0), type<int>(0),
         type<int *>(0), clause<int>(0), clause<int *>(0), Member<int>().type(0),
         Member<int *>().type(0), Member<int>().clause(0), Member<int *>().clause(0),
         Holder<3, 4>().rest(0), Braced<1>().one(0), Braced<1>().abbreviated(0));
}
