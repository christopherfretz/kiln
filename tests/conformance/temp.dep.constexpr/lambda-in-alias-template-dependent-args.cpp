// [temp.alias]/2, [temp.dep.type]/9, [temp.dep.constexpr]/2,
// [expr.prim.lambda.closure]/2: an alias template specialization whose
// arguments are dependent (`AT<T>` in a template definition) is still a
// template pattern: a lambda-expression substituted into it gets a
// dependent closure type, so `[] { ... }()` in a template argument of
// the aliased type is value-dependent and is evaluated only when the
// enclosing template is instantiated (clang 19 and 22
// `TemplateInstantiator::ComputeLambdaDependency`, LDK_AlwaysDependent in
// a type alias template instantiation with a dependent argument). GCC's
// g++.dg/cpp2a/lambda-targ10.C (PR c++/117887); kiln rejected the first
// two static_asserts in f's definition (WP-3860).
//@ std: c++20
//@ strict-diags
template <bool V, class T> struct A {
  static constexpr bool value = V;
};

template <class T> using AT = A<[] { return sizeof(T) != sizeof(T *); }(), T>;

template <class T> struct B {
  using type = T;
};

template <class T> void f() {
  static_assert(B<AT<T>>::type::value);
  static_assert(!B<AT<T *>>::type::value);
}
template void f<char>();

// Valid controls: the alias used with non-dependent arguments, the lambda
// returning true and false.
static_assert(AT<char>::value);
static_assert(!AT<int *>::value);

// The lambda's body names the parameter in an `if constexpr` condition.
template <class T>
using HasType = A<[] {
  if constexpr (requires { typename T::type; })
    return true;
  else
    return false;
}(), T>;
template <class T> constexpr bool has_type() { return HasType<T>::value; }
struct WithType {
  using type = int;
};
static_assert(has_type<WithType>());
static_assert(!has_type<int>());

// From a class template's member: instantiated per specialization.
template <class T> struct C {
  using X = AT<T>;
  static constexpr bool v = X::value;
};
static_assert(C<char>::v);
static_assert(!C<int *>::v);

int main() {}
