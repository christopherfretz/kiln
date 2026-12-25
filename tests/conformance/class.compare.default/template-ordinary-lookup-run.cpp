// [class.compare.default]/1: the emitted bodies of defaulted comparisons
// in templates call the operators unqualified lookup finds at the
// `= default` (WP-5557). None is constexpr: `n::operator==` says that
// `a.v + 1` equals `b.v`, the global template that everything is equal.
//@ expect: run
//@ std: c++20
struct E { int v; };
template <class T> bool operator==(const T&, const T&) { return true; }
namespace n {
bool operator==(const E& a, const E& b) { return a.v + 1 == b.v; }
template <class T> struct L { T m[2]; bool operator==(const L&) const = default; };
template <class T> struct F { T m; friend bool operator==(const F&, const F&) = default; };
template <class T> struct B : T { bool operator==(const B&) const = default; };
}
template <class T> int dir() {
  using namespace n;
  struct L { T e; bool operator==(const L&) const = default; };
  return L{{1}} == L{{2}} && !(L{{1}} == L{{1}});
}
template <class T> int decl() {
  using n::operator==;
  struct L { T e; bool operator==(const L&) const = default; };
  return L{{1}} == L{{2}} && !(L{{1}} == L{{1}});
}
int main() {
  if (!(n::L<E>{{{1}, {2}}} == n::L<E>{{{2}, {3}}})) return 1;
  if (n::L<E>{{{1}, {2}}} == n::L<E>{{{2}, {2}}}) return 2;
  if (!(n::F<E>{{1}} == n::F<E>{{2}}) || n::F<E>{{1}} == n::F<E>{{1}}) return 3;
  if (!(n::B<E>{{1}} == n::B<E>{{2}}) || n::B<E>{{1}} == n::B<E>{{1}}) return 4;
  if (!dir<E>()) return 5;
  if (!decl<E>()) return 6;
}
