// words: -std=c++26 -fsyntax-only -include prefix.h
// A unit after an `-include` prefix whose templates it specializes
// (WP-5452 digest input).
namespace p {
template <class T> struct Traits<Vec<T*>> { using value_type = T; };
}
template <class C, class V = p::value_t<C>> V first(const C& c) { return V(c.data[0]); }
int use() {
  p::Vec<int> v{{1, 2}};
  int x = 3;
  p::Vec<int*> w{{&x, &x}};
  p::value_t<p::Vec<int*>> y = *w.data[1];
  return first(v) + y;
}
