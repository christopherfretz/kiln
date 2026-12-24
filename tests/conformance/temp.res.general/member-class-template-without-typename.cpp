// [temp.res.general]/4, [temp.dep.type]/6: a member class or alias template
// of an unknown specialization, named without `typename` in a
// function-style cast, is not a type: the instantiation is ill-formed, and
// before `{` the definition is.
//@ expect: compile-fail
//@ diag: 18:56 error "expected ';' after return statement"
//@ diag: 15:57 error "use of class template 'M<int>::G' requires template arguments"
//@ diag: 16:57 error "use of alias template 'M<int>::A' requires template arguments"
template <class T> struct H { T v; H(T a) : v(a) {} };
template <class O> struct M {
  template <class T> struct G { T v; G(T a) : v(a) {} };
  template <class T> using A = H<T>;
};

template <class Q> auto class_template() { return M<Q>::G(1); }
template <class Q> auto alias_template() { return M<Q>::A(1); }

template <class Q> auto braces() { return (void)M<Q>::G{1}; }
int main() {
  class_template<int>();
  alias_template<int>();
}
