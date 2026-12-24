// GNU `packed` / `aligned` on a friend declaration after the definition of a class
// in the block of a templated function count for it, as in g++ 13, 14 and 16.1:
// 5 and 64. clang 19 and 22 drop them with a warning: 8 and 8. The block is
// instantiated as a whole, so an earlier instantiation of another function has no
// part in it. spec/sema-templates.md "Attributes of a specialization" (WP-6197).
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 drop both
//@ stdout: function: 5 3 1 64 64
//@ stdout: used in the block: 5 3 1
//@ stdout: member function: 5 3 1 64 64
//@ stdout: member function template: 5 3 1
//@ stdout: generic lambda: 5 3 1 64 64
extern "C" int printf(const char *, ...);
#define PACKED __attribute__((packed))
#define ALIGNED(n) __attribute__((aligned(n)))
template <class P, class A> struct Both { P p; A a; };
template <class T> auto other() {
  struct S { char c; T i; };
  return S();
}
int before = sizeof(other<int>());
template <class T> auto function() {
  struct S { char c; T i; };
  struct A { char c; T i; };
  struct F { friend struct PACKED S; friend struct ALIGNED(64) A; };
  return Both<S, A>();
}
template auto function<int>();
template <class T> auto usedInBlock() {
  struct S { char c; T i; };
  S s{};
  constexpr int size = sizeof(S);
  struct F { friend struct PACKED S; };
  static_assert(sizeof(s) == size && sizeof(S) == size);
  return S();
}
template <class T> struct Class {
  static auto member() {
    struct S { char c; T i; };
    struct A { char c; T i; };
    struct F { friend struct PACKED S; friend struct ALIGNED(64) A; };
    return Both<S, A>();
  }
  template <class U> static auto memberTemplate();
};
template <class T> template <class U> auto Class<T>::memberTemplate() {
  struct S { char c; U i; };
  struct F { friend struct PACKED S; };
  return S();
}
auto lambda = [](auto v) {
  struct S { char c; decltype(v) i; };
  struct A { char c; decltype(v) i; };
  struct F { friend struct PACKED S; friend struct ALIGNED(64) A; };
  return Both<S, A>();
};
template <class S> int offset(S) { return (int)__builtin_offsetof(S, i); }
template <class I, class S> void both(const char *name, I i, S s) {
  printf("%s: %d %d %d %d %d\n", name, (int)sizeof(i.p), (int)sizeof(s.p), offset(i.p),
         (int)sizeof(i.a), (int)sizeof(s.a));
}
template <class I, class S> void one(const char *name, I i, S s) {
  printf("%s: %d %d %d\n", name, (int)sizeof(i), (int)sizeof(s), offset(i));
}
int main() {
  both("function", function<int>(), function<short>());
  one("used in the block", usedInBlock<int>(), usedInBlock<short>());
  both("member function", Class<int>::member(), Class<short>::member());
  one("member function template", Class<char>::memberTemplate<int>(),
      Class<char>::memberTemplate<short>());
  both("generic lambda", lambda(1), lambda((short)1));
}
