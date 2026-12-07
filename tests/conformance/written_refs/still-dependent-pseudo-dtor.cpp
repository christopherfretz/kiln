// Still-dependent late unqualified pseudo-destructor names inside generic
// lambdas and member templates stay `(dependent)` during outer substitution
// (including keyed Alias and DefaultArg substitutions) without recording a
// spurious `(unresolved) spec=` row or failing the written-ref key check
// (WP-4704).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: still-dependent-pseudo-dtor.refs

struct X {
  using Q = X;
};

// Generic lambda inside an alias template (deferred late ~Q stays dependent
// during outer Alias<X> substitution and resolves when the lambda call
// operator is instantiated).
template<class T> using A = decltype([](auto* p) { p->~Q(); }((T*)0));
template<class T> concept CA = requires { typename A<T>; };
static_assert(CA<X>);

// Generic lambda inside a default template argument.
template<class T, class U = decltype([](auto* p) { p->~Q(); }((T*)0))> struct Wrap {};
template<class T> concept CW = requires { typename Wrap<T>; };
static_assert(CW<X>);

// Member template and generic lambda inside a class template member.
template<class T> struct Box {
  template<class U> static void f(U* p) { p->~Q(); }
  static void g(T* p) {
    [](auto* q) { q->~Q(); }(p);
  }
};

void use(X* p) {
  Box<X>::f(p);
  Box<X>::g(p);
}
