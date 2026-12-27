namespace d {
template <class A> constexpr int g(A) { return 1; }
template <class A> constexpr int h(A) { return 2; }
constexpr int o(int) { return 3; }
enum class E { a, b };
}
namespace k {
template <class A> constexpr int g(A, A) { return 4; }
}

template <class T> constexpr int plain(T t) {
  using d::g;
  return g(t) + g<T>(t) + (g)(t);
}

template <class T> constexpr int both(T t) {
  using d::g;
  using k::g;
  return g(t) + g(t, t);
}

template <class T> constexpr int beside(T t) {
  using d::o;
  int o(int, int);
  return o(t);
}

template <class T> constexpr int nested(T t) {
  using d::g;
  {
    using k::g;
    return g(t, t);
  }
}

template <class T> constexpr int lambda(T t) {
  using d::g;
  return [&] { return g(t); }();
}

template <class T> constexpr int generic(T t) {
  using d::g;
  return [](auto x) {
    using d::h;
    return [](auto y) { return g(y) + h(y); }(x);
  }(t);
}

template <class T> constexpr bool constrained(T t) {
  using d::g;
  return requires { g(t); };
}

template <class T> constexpr int branch(T t) {
  if constexpr (sizeof(T) > 1) {
    using d::g;
    return g(t);
  } else {
    using d::h;
    return h(t);
  }
}

template <class T> constexpr int enumerators(T t) {
  using enum d::E;
  using d::g;
  return g(a) + g(t);
}

template <class T> constexpr int directive(T t) {
  using namespace d;
  return h(t);
}

template <class T> constexpr int local(T t) {
  using d::g;
  struct L {
    static constexpr int f(T x) {
      return [](auto y) { return g(y); }(x);
    }
  };
  return L::f(t);
}

template <class T> struct C {
  template <class U> constexpr int m(U u) {
    using d::g;
    return g(u);
  }
};
