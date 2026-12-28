// [temp.friend]/1.3, [dcl.constexpr]/1: a friend declaration that names a
// function template specialization does not take part in the agreement of
// `constexpr` and `consteval`, also when the class template is
// instantiated: the friend may leave the specifier out, add one, or write
// the other one (clang 19/22 and GCC 13/14/16 accept). WP-3846, WP-5928.
//@ args: -std=c++20
//@ strict-diags
template <typename T> void f(T);
template <typename T> constexpr void c(T);
template <typename T> consteval void i(T);
namespace N {
template <typename T> constexpr void n(T);
}
struct B {
  template <typename T> void f(T);
  template <typename T> constexpr void c(T);
  template <typename T> consteval void i(T);
};
template <class T> class A {
  friend constexpr void f<>(int);
  friend consteval void f<T>(T);
  friend void c<>(int);
  friend consteval void c<T>(T);
  friend void i<>(int);
  friend constexpr void i<T>(T);
  friend void N::n<T>(T);
  friend constexpr void B::f<T>(T);
  friend void B::c<T>(T);
  friend void B::i<T>(T);
};
template <class T> class A<T *> {
  friend constexpr void f<T>(T);
  friend void c<T>(T);
  friend void i<T>(T);
};
A<char> a;
A<char *> p;
