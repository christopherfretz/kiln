// [temp.friend]/1.3, [dcl.constexpr]/1: in a class template, a friend that
// names an explicit specialization declared before it and differs from it in
// `constexpr` or `consteval` is accepted, dependent or not, and changes
// nothing: the function has what its explicit specialization declares
// (GCC 14/16; docs/status/deviations.md). In an ordinary class it is
// rejected (friend-explicit-spec-constexpr-redecl.cpp). WP-5928.
//@ skip(clang): clang 19/22 compare the friend with the explicit specialization
//@ args: -std=c++20
//@ strict-diags
//@ expect: run
//@ stdout: 6 6 6
extern "C" int printf(const char *, ...);
template <class T> constexpr int f(T x) { return x; }
template <> constexpr int f<int>(int x) { return x + 1; }
template <class T> constexpr int g(T x) { return x; }
template <> int g<int>(int x) { return x + 1; }
struct B {
  int v;
  template <class T> constexpr B(T x) : v(x) {}
  template <class T> constexpr operator T *() const { return nullptr; }
  template <class T> constexpr int m(T x) const { return x; }
  template <class T> constexpr int n(T x) { return x; }
};
template <> constexpr B::B(int x) : v(x + 1) {}
template <> constexpr B::operator int *() const { return nullptr; }
template <> constexpr int B::m<int>(int x) const { return x + 1; }
template <> constexpr int B::n<int>(int x) { return x + 1; }
template <class T> struct Dependent {
  friend int f<T>(T);
  friend constexpr int g<T>(T);
  friend int B::m<T>(T) const;
  friend int B::n(T);
  friend B::B(T);
  friend B::operator T *() const;
};
template <class T> struct NonDependent {
  friend int f<int>(int);
  friend consteval int g<int>(int);
  friend int B::m<int>(int) const;
  friend int B::n(int);
  friend B::B(int);
  friend B::operator int *() const;
  struct Member {
    friend int f<int>(int);
    friend int B::m<int>(int) const;
    friend B::B(int);
  };
};
Dependent<int> d;
NonDependent<char> nd;
NonDependent<char>::Member nm;
template <class T> int local() {
  struct L {
    friend int f<T>(T);
    friend int f<int>(int);
  } l;
  return sizeof(l);
}
int i = local<int>();
static_assert(f(5) == 6 && B(5).v == 6 && B(5).m(5) == 6 && B(5).n(5) == 6);
static_assert(static_cast<int *>(B(5)) == nullptr);
int main() { printf("%d %d %d\n", f(5), g(5), B(5).m(5)); }
