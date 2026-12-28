// A dependent call sees the default arguments of the declarations before
// the template's definition, found directly or through a using-declaration.
// clang 22 and 19 do the same; GCC 13, 14 and 16.1 use one added before the
// instantiation as well (docs/status/deviations.md, WP-5948, WP-5941).
//@ expect: run
namespace p {
int f(int, int);
int f(long);
} // namespace p
namespace q {
using p::f;
}
template <class T> int direct(T t) { return p::f(t); }
template <class T> int through_using(T t) { return q::f(t); }
using p::f;
template <class T> int unqualified(T t) { return f(t); }
namespace p {
int f(int, int = 5);
}
int main() {
  if (direct(0) != 2)
    return 1;
  if (through_using(0) != 2)
    return 2;
  return unqualified(0) == 2 ? 0 : 3;
}
namespace p {
int f(int, int b) { return b; }
int f(long) { return 2; }
} // namespace p
