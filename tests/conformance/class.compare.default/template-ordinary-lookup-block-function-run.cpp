// [class.compare.default]/1, [basic.scope.block], [temp.inst]: a member
// comparison of a local class in a function template that uses an operator
// function declared in the enclosing block calls the function the
// instantiation declares there, not the template's own declaration, which
// has no definition: the program did not link (WP-5557).
//@ expect: run
//@ std: c++20
namespace e { struct E { int v; }; }
template <class T> constexpr int nondependent() {
  constexpr bool operator==(const e::E&, const e::E&);
  struct L { e::E e; bool operator==(const L&) const = default; };
  return L{{1}} == L{{2}} && !(L{{1}} == L{{1}});
}
template <class T> int dependent() {
  constexpr bool operator==(const T&, const T&);
  struct L { T e; bool operator==(const L&) const = default; };
  return L{{1}} == L{{2}} && !(L{{1}} == L{{1}});
}
template <class T> int in_lambda() {
  constexpr bool operator==(const T&, const T&);
  return [](auto) {
    struct L { T e; bool operator==(const L&) const = default; };
    return L{{1}} == L{{2}} && !(L{{1}} == L{{1}});
  }(0);
}
constexpr bool operator==(const e::E& a, const e::E& b) { return a.v + 1 == b.v; }
static_assert(nondependent<int>());
int main() {
  if (!nondependent<int>() || !nondependent<char>()) return 1;
  if (!dependent<e::E>()) return 2;
  if (!in_lambda<e::E>()) return 3;
}
