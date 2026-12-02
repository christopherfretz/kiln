// Per-specialization entries (spec/ast.md §18.9.4, WP-3919): a dependent
// name in a generic lambda's template head, in every templated context
// a lambda can sit in: a function template, a member of a class
// template, a local class's member, a nested lambda and a variable
// template's initializer, and outside any template. Each call that
// substitutes the default records a row naming what it resolved to:
// `n::S` declares its own `X` and `Z`, `m::T` inherits `Base`'s (its
// naming class `m::T`). A default naming the enclosing template's
// parameter (`fp`) resolves when the enclosing template is instantiated.
// Lambdas never called record nothing, and nothing is a miss.
//@ written-refs: inst-lambda-head.refs
//@ std: c++20
template <class...> using void_t = void;
struct Base { struct X {}; template <class> struct Z { int m; }; };
namespace n { struct S : Base { struct X {}; template <class> struct Z { int m; }; }; }
namespace m { struct T : Base {}; }
template <class P> int f() {
  auto g = []<class T, class = void_t<typename T::X>>(T) { return 1; };
  return g(n::S{}) + g(m::T{});
}
template <class P> struct C {
  int h() {
    auto g = []<class T, class = void_t<typename T::X>>(T) { return 1; };
    return g(n::S{});
  }
};
template <class P> int loc() {
  struct L {
    int h() {
      auto g = []<class T, class = void_t<typename T::X>>(T) { return 1; };
      return g(m::T{});
    }
  };
  return L{}.h();
}
template <class P> int nest() {
  auto o = [](auto) {
    auto g = []<class T, class = void_t<typename T::X>>(T) { return 1; };
    return g(n::S{});
  };
  return o(0);
}
template <class P> int vt = [] {
  auto g = []<class T, class = void_t<typename T::X>>(T) { return 1; };
  return g(n::S{});
}();
int plain() {
  auto g = []<class T, class = void_t<typename T::X>>(T) { return 1; };
  return g(n::S{});
}
template <class P> int tt() {
  auto g = []<class T, template <class> class TT = T::template Z>(T) { return TT<int>{}.m; };
  return g(n::S{}) + g(m::T{});
}
template <class P> int fp() {
  auto g = []<class T, class U = typename P::X>(T) { return 1; };
  return g(0);
}
template <class P> int never() {
  auto g = []<class T, class = void_t<typename T::X>>(T) { return 1; };
  return 0;
}
int r = f<int>() + C<int>{}.h() + loc<int>() + nest<int>() + vt<int> + plain() + tt<int>() +
        fp<n::S>() + never<int>();
