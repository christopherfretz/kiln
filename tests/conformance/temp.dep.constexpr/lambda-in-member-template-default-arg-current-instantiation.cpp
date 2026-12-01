// [temp.param]/15, [temp.dep.type]/9, [temp.dep.constexpr]/2: a member
// template's default template argument used in its class template's
// definition (`I<int>` in O<T>) is substituted with the outer parameter T
// still open: the definition is a pattern, so a lambda in the default
// names T and its call is value-dependent until O is instantiated. GCC
// 16.1 accepts. kiln (as clang 19 and 22) gives that closure a
// never-dependent type and fails to evaluate the body ("non-type template
// argument is not a constant expression"). WP-3860 makes the closure
// dependent only for dependent innermost arguments (an alias template,
// a default with dependent prior arguments), not for open outer levels.
//@ oracle: gcc
//@ skip(clang): clang 19/22 evaluate the lambda with T open and reject the program
//@ xfail(kiln): WP-3860 follow-up, a default template argument substituted with open outer levels makes a never-dependent closure
//@ std: c++20
template <class T> struct O {
  template <class U, bool = [] {
    if constexpr (requires { typename T::type; })
      return true;
    return false;
  }()>
  struct I {
    static constexpr bool v = false;
  };
  template <class U> struct I<U, true> {
    static constexpr bool v = true;
  };
  using X = I<int>;
};
struct A {
  using type = int;
};
static_assert(O<A>::X::v);
static_assert(!O<int>::X::v);

int main() {}
