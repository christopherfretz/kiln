// A unit with errors: failed substitutions, an unsatisfied constraint
// and an undeclared name inside a template (WP-5452 digest input).
template <class T> concept HasX = requires(T t) { t.x; };
struct A { int x; };
struct B { int y; };
template <HasX T> int getx(T t) { return t.x; }
template <class T> struct Tr { using type = typename T::missing; };
template <class T, class = typename Tr<T>::type> int sfinae(T) { return 1; }
template <class T> int sfinae(T, ...) { return 2; }
template <class T> int broken(T t) { return t.x + undeclared_name(t); }
int f() {
  B b;
  int r = getx(A{}) + sfinae(A{}, 0);
  r += getx(b);
  r += broken(A{});
  return r;
}
