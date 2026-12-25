// WP-5771, [expr.prim.req.nested], [temp.over.link]/5: a nested requirement in
// the declared type or the head of a member function template: the arguments
// of the class are substituted in the name, the parameters of the member stay.
struct X {};
template <bool> struct B {};
template <class T> constexpr bool no() { return false; }
template <class T> struct M {
  template <class U> B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }> f(U) { return {}; }
  template <class U> B<requires { requires no<T>() || sizeof(U) == 4; }> g(U) { return {}; }
  template <class U, B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }> *p = nullptr> int head(U) { return 1; }
};
template <class T> B<requires { requires no<T>() || sizeof(T) == 4; }> plain(T) { return {}; }
void use() {
  M<X>().f(1), M<int>().f(1);
  M<X>().g(1), M<int>().g(1);
  M<X>().head(1), M<int>().head(1);
  plain(1);
}
