export module block_using_found_mod;
namespace d {
template <class A> constexpr int g(A) { return 1; }
template <class A> constexpr int h(A) { return 2; }
enum class E { a, b };
}
namespace k {
template <class A> constexpr int g(A, A) { return 4; }
}

export template <class T> constexpr int plain(T t) {
  using d::g;
  return g(t) + g<T>(t) + (g)(t);
}

export template <class T> constexpr int both(T t) {
  using d::g;
  using k::g;
  return g(t) + g(t, t);
}

export template <class T> constexpr int nested(T t) {
  using d::g;
  {
    using k::g;
    return g(t, t);
  }
}

export template <class T> constexpr int lambda(T t) {
  using d::g;
  return [&] { return g(t); }();
}

export template <class T> constexpr int generic(T t) {
  using d::g;
  return [](auto x) {
    using d::h;
    return [](auto y) { return g(y) + h(y); }(x);
  }(t);
}

export template <class T> constexpr bool constrained(T t) {
  using d::g;
  return requires { g(t); };
}

export template <class T> constexpr int branch(T t) {
  if constexpr (sizeof(T) > 1) {
    using d::g;
    return g(t);
  } else {
    using d::h;
    return h(t);
  }
}

export template <class T> constexpr int enumerators(T t) {
  using enum d::E;
  using d::g;
  return g(a) + g(t);
}

export template <class T> constexpr int directive(T t) {
  using namespace d;
  return h(t);
}

export template <class T> constexpr int local(T t) {
  using d::g;
  struct L {
    static constexpr int f(T x) {
      return [](auto y) { return g(y); }(x);
    }
  };
  return L::f(t);
}

export template <class T> struct C {
  template <class U> constexpr int m(U u) {
    using d::g;
    return g(u);
  }
};
