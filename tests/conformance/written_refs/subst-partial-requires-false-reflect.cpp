// Substitution keys (spec/ast.md §18.14.2, WP-4254): reflection operand
// failures inside a `requires`-expression are fail-closed (poison the key
// scope so no incomplete key is committed).
//@ written-refs: subst-partial-requires-false-reflect.refs
//@ args: -freflection -fkiln-written-ref-keys
//@ std: c++26
//@ skip(clang): clang does not implement P2996 reflection

struct R {
  struct A {
    template <class X> struct M {};
  };
};
struct RU {};

template <class T, bool B> struct PReflectFail {
  static constexpr int v = 0;
};
template <class T>
struct PReflectFail<T, requires { ^^T::A::nope; }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PReflectArgFail {
  static constexpr int v = 0;
};
template <class T, class U>
struct PReflectArgFail<T, U, requires { ^^T::A::template M<typename U::Nope>; }> {
  static constexpr int v = 1;
};

static_assert(PReflectFail<R, false>::v == 1);
static_assert(PReflectArgFail<R, RU, false>::v == 1);
