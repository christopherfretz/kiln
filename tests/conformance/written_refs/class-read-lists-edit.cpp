// How a key leads to the specialization `Q<X>` that decides its answer without
// a row that names it (spec/ast.md §18.14.11, WP-5834), after the edit, which
// is the explicit specialization of `-DEDIT`. class-read-lists.cpp and
// class-read-lists-edit.cpp are the same program. A key lists `Q<X>` itself or a
// class written outside templates, whose own line `reads-class  in=<class>`
// leads on to `Q<X>`.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys -DEDIT
//@ written-refs: class-read-lists-edit.refs
template <int> struct I {};
struct X {};
// The key names the class template and reads its specialization.
namespace direct {
  template <class T> struct Q {};
#ifdef EDIT
  template <> struct Q<X> { int y; Q(int); };
#endif
  template <class T> using Ca = I<__is_constructible(Q<T>) ? 1 : 2>;
  template <class T, class = void> struct Cp { static constexpr int v = 0; };
  template <class T>
  struct Cp<T, I<__is_constructible(Q<T>) * 0>> { static constexpr int v = 1; };
  template <class T> using Ea = I<__is_empty(Q<T>) ? 1 : 2>;
  template <class T, class = void> struct Ep { static constexpr int v = 0; };
  template <class T>
  struct Ep<T, I<__is_empty(Q<T>) * 0>> { static constexpr int v = 1; };
  Ca<X> *c;
  int cp = Cp<X, I<0>>::v;
  Ea<X> *e;
  int ep = Ep<X, I<0>>::v;
}
// `Base` leads to `Q<X>`; the alias is asked first.
namespace base {
  template <class T> struct Q {};
#ifdef EDIT
  template <> struct Q<X> { int y; Q(int); };
#endif
  struct Base : Q<X> {};
  template <class T> using Ca = I<__is_constructible(T) ? 1 : 2>;
  template <class T, class = void> struct Cp { static constexpr int v = 0; };
  template <class T>
  struct Cp<T, I<__is_constructible(T) * 0>> { static constexpr int v = 1; };
  template <class T> using Ea = I<__is_empty(T) ? 1 : 2>;
  template <class T, class = void> struct Ep { static constexpr int v = 0; };
  template <class T>
  struct Ep<T, I<__is_empty(T) * 0>> { static constexpr int v = 1; };
  Ca<Base> *c;
  int cp = Cp<Base, I<0>>::v;
  Ea<Base> *e;
  int ep = Ep<Base, I<0>>::v;
}
// The same, the partial specialization first.
namespace base_partial_first {
  template <class T> struct Q {};
#ifdef EDIT
  template <> struct Q<X> { int y; Q(int); };
#endif
  struct Base : Q<X> {};
  template <class T> using Ca = I<__is_constructible(T) ? 1 : 2>;
  template <class T, class = void> struct Cp { static constexpr int v = 0; };
  template <class T>
  struct Cp<T, I<__is_constructible(T) * 0>> { static constexpr int v = 1; };
  template <class T> using Ea = I<__is_empty(T) ? 1 : 2>;
  template <class T, class = void> struct Ep { static constexpr int v = 0; };
  template <class T>
  struct Ep<T, I<__is_empty(T) * 0>> { static constexpr int v = 1; };
  int cp = Cp<Base, I<0>>::v;
  Ca<Base> *c;
  int ep = Ep<Base, I<0>>::v;
  Ea<Base> *e;
}
// `Mem` leads to `Q<X>`.
namespace member {
  template <class T> struct Q {};
#ifdef EDIT
  template <> struct Q<X> { int y; Q(int); };
#endif
  struct Mem { Q<X> m; };
  template <class T> using Ca = I<__is_constructible(T) ? 1 : 2>;
  template <class T, class = void> struct Cp { static constexpr int v = 0; };
  template <class T>
  struct Cp<T, I<__is_constructible(T) * 0>> { static constexpr int v = 1; };
  Ca<Mem> *c;
  int cp = Cp<Mem, I<0>>::v;
}
// The same, the partial specialization first.
namespace member_partial_first {
  template <class T> struct Q {};
#ifdef EDIT
  template <> struct Q<X> { int y; Q(int); };
#endif
  struct Mem { Q<X> m; };
  template <class T> using Ca = I<__is_constructible(T) ? 1 : 2>;
  template <class T, class = void> struct Cp { static constexpr int v = 0; };
  template <class T>
  struct Cp<T, I<__is_constructible(T) * 0>> { static constexpr int v = 1; };
  int cp = Cp<Mem, I<0>>::v;
  Ca<Mem> *c;
}
// A static_assert, which has no list, reads the class first.
namespace asserted_before {
  template <class T> struct Q {};
#ifdef EDIT
  template <> struct Q<X> { int y; Q(int); };
#endif
  struct Base : Q<X> {};
  static_assert(__is_constructible(Base) || true);
  static_assert(__is_empty(Base) || true);
  template <class T> using Ca = I<__is_constructible(T) ? 1 : 2>;
  template <class T, class = void> struct Cp { static constexpr int v = 0; };
  template <class T>
  struct Cp<T, I<__is_constructible(T) * 0>> { static constexpr int v = 1; };
  template <class T> using Ea = I<__is_empty(T) ? 1 : 2>;
  template <class T, class = void> struct Ep { static constexpr int v = 0; };
  template <class T>
  struct Ep<T, I<__is_empty(T) * 0>> { static constexpr int v = 1; };
  Ca<Base> *c;
  int cp = Cp<Base, I<0>>::v;
  Ea<Base> *e;
  int ep = Ep<Base, I<0>>::v;
}
// An object reads the class first.
namespace object_before {
  template <class T> struct Q {};
#ifdef EDIT
  template <> struct Q<X> { int y; Q(int); };
#endif
  struct Base : Q<X> {};
#ifdef EDIT
  extern Base b;
  int size = sizeof b;
#else
  Base b;
#endif
  template <class T> using Ca = I<__is_constructible(T) ? 1 : 2>;
  template <class T, class = void> struct Cp { static constexpr int v = 0; };
  template <class T>
  struct Cp<T, I<__is_constructible(T) * 0>> { static constexpr int v = 1; };
  template <class T> using Ea = I<__is_empty(T) ? 1 : 2>;
  template <class T, class = void> struct Ep { static constexpr int v = 0; };
  template <class T>
  struct Ep<T, I<__is_empty(T) * 0>> { static constexpr int v = 1; };
  Ca<Base> *c;
  int cp = Cp<Base, I<0>>::v;
  Ea<Base> *e;
  int ep = Ep<Base, I<0>>::v;
}
