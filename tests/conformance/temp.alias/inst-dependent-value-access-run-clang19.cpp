// [temp.type]/1: an alias whose substitution checks access forms its type
// again at each use. Its value argument written as an expression and as a
// value name one type there too, so the two declarations of `k` are one
// template and the call in `probe` finds one function, as clang has it
// (kiln at clang compat 22 does not yet, WP-5863). GCC 14 compares the
// expressions of the two `k` (WP-5845).
//@ expect: run
//@ requires: clang<22
//@ std: c++17
//@ stdout: 5 8 2 3
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};
template <bool, class T> struct E {};
template <class T> struct E<true, T> { using type = T; };
class Ow {
  template <class T> struct Z { private: using type = T; friend class Ow; };
public:
  template <bool B, class T> using P = typename E<B, typename Z<T>::type>::type;
};

template <class T> Ow::P<sizeof(V<decltype(T::x)> *) != 0, long> k(T *);
template <class T> Ow::P<true, long> k(T *) { return 5; }

template <class T> Ow::P<sizeof(V<decltype(T::x)> *) != 0, long> m(T *);
template <class T> Ow::P<true, long> m(T *);
template <class T> decltype(m((T *)0)) probe(int);
template <class T> char probe(...);

// A substitution failure stays one.
template <class T> Ow::P<sizeof(V<decltype(T::x)> *) != 0, char (&)[2]> r(int);
template <class T> char (&r(...))[3];

int main() {
  A a;
  printf("%d %d %d %d\n", (int)k(&a), (int)sizeof(probe<A>(0)), (int)sizeof(r<A>(0)),
         (int)sizeof(r<N>(0)));
}
