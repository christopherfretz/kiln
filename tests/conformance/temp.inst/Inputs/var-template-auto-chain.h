// Readers of variable template specializations. Each initializer runs a function,
// so a reader that starts before what it reads gets 0. `X` is `export` in a module.
#ifndef VAR_TEMPLATE_AUTO_CHAIN_H
#define VAR_TEMPLATE_AUTO_CHAIN_H
inline int e(int i) { return i; }
#define PAIR(n, A, B)                        \
  X template <class T> A v##n = e(n);        \
  X template <class T> B w##n = v##n<T>;     \
  X inline int q##n() { return w##n<int>; }

X template <class T> inline auto plain = e(7);

PAIR(1, inline auto, inline auto)
PAIR(2, inline int, inline auto)
PAIR(3, inline auto, inline int)
PAIR(4, inline int, inline int)
PAIR(5, inline auto, inline const auto &)
PAIR(6, inline const auto &, inline auto)
PAIR(7, inline decltype(auto), inline decltype(auto))
PAIR(8, inline auto, inline decltype(auto))
PAIR(9, inline decltype(auto), inline int)
PAIR(10, inline int, inline const auto &)
PAIR(11, inline const auto, inline auto)
PAIR(12, inline auto &&, inline auto)
PAIR(13, [[gnu::used]] inline auto, [[gnu::used]] inline auto)
PAIR(14, inline volatile auto, inline volatile auto)

// Chains.
X template <class T> inline auto a1 = e(1);
X template <class T> inline auto a2 = a1<T> + 1;
X template <class T> inline auto a3 = a2<T> + 1;
X inline int chain() { return a3<int>; }
X template <class T> inline auto b1 = e(1);
X template <class T> inline int b2 = b1<T> + 1;
X template <class T> inline auto b3 = b2<T> + 1;
X template <class T> inline int b4 = b3<T> + 1;
X inline int mixed() { return b4<int>; }
X template <int I> inline auto sum = sum<I - 1> + e(I);
template <> inline auto sum<0> = e(0);
X inline int recursion() { return sum<4>; }

// Two are read, by one initializer or by one function.
X template <class T> inline auto c1 = e(2);
X template <class T> inline auto c2 = e(3) + c1<T>;
X template <class T> inline auto c3 = c2<T> * 10 + c1<T>;
X inline int twice() { return c3<int>; }

// Static data members.
X template <class U> struct S {
  static inline auto of_template = plain<U> + 1;
  static inline auto own = e(9);
  static inline auto two = own + 1;
  static inline int own_written = e(6);
};
X template <class T> inline auto of_member = S<T>::own + 1;
X template <class T> inline auto of_written_member = S<T>::own_written + 1;
X inline int m1() { return S<int>::of_template; }
X inline int m2() { return of_member<int>; }
X inline int m3() { return of_written_member<int>; }
X inline int m4() { return S<char>::two; }

// Named first where no definition is used, the reader before what it reads.
X template <class T> inline auto n1 = e(4);
X template <class T> inline auto n2 = n1<T> + 1;
X using Named = decltype(n2<int>);
X inline int named() { return sizeof(n2<int>) == 4 ? n2<int> : 0; }

// Read through a lambda, a default argument, a class with a
// constructor, and from another namespace.
X template <class T> inline auto f1 = e(3);
X template <class T> inline auto f2 = [] { return f1<T> + 1; }();
X inline int lambda() { return f2<int>; }
X inline int default_argument(int i = f2<char>) { return i; }
struct D {
  int i;
  D(int i) : i(e(i)) {}
  ~D() {}
};
X template <class T> inline auto d1 = D(5);
X template <class T> inline auto d2 = D(d1<T>.i + 1);
X inline int object() { return d2<int>.i; }
namespace N {
X template <class T> inline auto g = f1<T> + 2;
X inline int space() { return g<long>; }
}

// The type comes from the initializer without a placeholder: a class template's
// arguments, an array's bound.
X template <class T> struct Box {
  T i;
  Box(T i) : i(e(i)) {}
};
X template <class T> inline Box x1 = Box(6);
X template <class T> inline Box x2 = Box(x1<T>.i + 1);
X inline int arguments() { return x2<int>.i; }
X template <class U> struct A {
  static inline int bound[] = {e(1), e(5)};
  static inline Box box = Box(8);
  struct I {
    static inline auto in = e(2);
  };
};
X template <class T> inline int y1[] = {e(1), e(3)};
X template <class T> inline auto y2 = y1<T>[1] + A<T>::bound[1] + A<T>::I::in + A<T>::box.i;
X inline int bounds() { return y2<int>; }
X template <class T> inline auto *y3 = &y2<T>;
X template <class T> inline auto y4 = *y3<T> + 1;
X inline int pointer() { return y4<int>; }

// An explicit specialization starts where it is written.
template <> inline auto plain<long> = e(20);
X template <class T> inline auto of_explicit = plain<T> + 1;
X inline int specialized() { return of_explicit<long>; }
#endif
