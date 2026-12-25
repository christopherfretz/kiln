// [EXT] An `aligned` attribute on an opaque redeclaration between the first
// declaration of an enumeration and its definition counts as one on the
// definition does: for `alignof` in constants, in emitted code and in a mangled
// name, for `alignas`, and for a class with a member of the type. `alignof` was
// 1 while the class was laid out with 4 (WP-6345).
//@ std: c++20
//@ skip(gcc): ignores an attribute after the first declaration
//@ expect: run
//@ stdout: middle 4 4 4 8 4 4
//@ stdout: larger definition 8 8 8 16 8 8
//@ stdout: larger middle 8 8 8 16 8 8
//@ stdout: two in the middle 8 8 8 16 8 8
//@ stdout: scoped 4 4 4 8 4 4
//@ stdout: name 4
extern "C" int printf(const char *, ...);
enum A : char; enum __attribute__((aligned(4))) A : char; enum A : char { a };
enum B : char; enum __attribute__((aligned(4))) B : char; enum __attribute__((aligned(8))) B : char { b };
enum C : char; enum __attribute__((aligned(8))) C : char; enum __attribute__((aligned(4))) C : char { c };
enum D : char; enum __attribute__((aligned(8))) D : char; enum __attribute__((aligned(4))) D : char; enum D : char { d };
enum class F : char; enum class __attribute__((aligned(4))) F : char; enum class F : char { f };

template <class E> struct Holder { char c; E e; };
template <class E> struct Aligned { alignas(E) char c; };
#define SHOW(text, E) \
  static_assert(sizeof(Holder<E>) == 2 * alignof(E)); \
  constexpr int constant##E = alignof(E); \
  int emitted##E() { return alignof(E); } \
  inline unsigned long at_end##E() { return alignof(E); } \
  void show##E() { \
    printf(text " %d %d %d %d %d %d\n", constant##E, emitted##E(), (int)at_end##E(), \
           (int)sizeof(Holder<E>), (int)alignof(Holder<E>), (int)alignof(Aligned<E>)); \
  }
SHOW("middle", A) SHOW("larger definition", B) SHOW("larger middle", C) SHOW("two in the middle", D) SHOW("scoped", F)

template <int N> struct Value {};
int named(Value<alignof(A)> *) { return alignof(A); }
extern "C" int by_symbol(Value<4> *) __asm__("_Z5namedP5ValueILi4EE");
int main() {
  showA(); showB(); showC(); showD(); showF();
  printf("name %d\n", by_symbol(nullptr));
}
