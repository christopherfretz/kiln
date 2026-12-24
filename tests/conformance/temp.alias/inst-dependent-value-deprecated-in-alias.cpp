// [temp.alias], [dcl.attr.deprecated]/2: inside the type-id of an alias
// template a deprecated alias gives no warning where the template is
// declared, also when the argument is instantiation-dependent and has a
// value, and in a lambda there; as clang 19 and 22 (WP-5845).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
template <class...> using V = void;
template <bool, class T> struct Ok { using type = T; };
template <bool B, class T> using At [[deprecated("alias")]] = typename Ok<B, T>::type;
template <class T> using Direct = At<sizeof(V<decltype(T::x)> *) != 0, long>;
template <class T> using Pointer = At<sizeof(V<decltype(T::x)> *) != 0, long> *;
template <class T> using Lambda = decltype([](At<sizeof(V<decltype(T::x)> *) != 0, long> p) {
  At<sizeof(V<decltype(T::x)> *) != 0, long> v = p;
  return v;
});
