// [stmt.if]/2 (WP-5852, WP-5982, WP-6326), as clang 19: the default member
// initializer of a local class in a discarded statement uses a copy
// assignment, a copy constructor and a noexcept default constructor, each
// defaulted in a class template and not constexpr. clang 19 and kiln before
// WP-5852 start what they name: 1 2 3; kiln and GCC 14 start nothing. At level
// 22 nothing starts, as in clang 22.
//@ expect: run
//@ std: c++17
//@ oracle: none
//@ args: -fclang-compat=19
//@ skip(clang): -fclang-compat is kiln's option
//@ xfail(kiln): WP-6326, a defaulted member that is not constexpr starts nothing in a local class's initializer at level 19
extern "C" int printf(const char *, ...);
int order[16], n;
int start(int i) { return order[n++] = i; }
template <int N> int v = start(N);
struct Plain {
  int k;
  Plain() { k = 1; }
};
template <int N> struct Assigned {
  int i = 0;
  Assigned() = default;
  Assigned(const Assigned &) = default;
  Assigned &operator=(const Assigned &) { i = v<N>; return *this; }
};
template <int N> struct Assign {
  Assigned<N> m;
  Assign &operator=(const Assign &) = default;
};
template <int N> struct Copied {
  int i = 0;
  Copied() = default;
  Copied(const Copied &) { i = v<N>; }
};
template <int N> struct Copy {
  Copied<N> m;
  Copy() = default;
  Copy(const Copy &) = default;
};
template <int N> struct Default {
  int a = v<N>;
  Plain p;
  Default() noexcept = default;
};
Copy<2> source;
int discarded() {
  if constexpr (false) {
    struct A { int a = (Assign<1>() = Assign<1>()).m.i; };
    (void)A{}.a;
    struct B { int a = Copy<2>(source).m.i; };
    (void)B{}.a;
    struct C { int a = Default<3>().a; };
    (void)C{}.a;
  }
  return 0;
}
// Fails for kiln's present answer, nothing started, only: any other answer is an XPASS.
int main() {
  bool same = n == 0;
  for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  return same;
}
