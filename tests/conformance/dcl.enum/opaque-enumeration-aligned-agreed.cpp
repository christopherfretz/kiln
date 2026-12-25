// [EXT] `aligned` on an enumeration where clang 19 and 22, GCC and kiln
// agree: on an opaque declaration it holds for the definition; without an
// opaque declaration the definition's holds; on an opaque declaration after
// the definition it is ignored, with a warning. The member enumeration of a
// class template defined outside with the attribute does not get it from
// clang or kiln (GCC gives it 8; docs/status/deviations.md).
//@ std: c++20
//@ skip(gcc): the class template member's definition is aligned
//@ expect: run
//@ diag: 21:21 warning "attribute declaration must precede definition"
//@ diag: 20:6 note "previous definition is here"
//@ stdout: 8 8 16 16 | 8 8 16 16 | 1 1 2 2 | 1 1 2 2
extern "C" int printf(const char *, ...);
enum __attribute__((aligned(8))) First : char;
typedef First FirstD;
enum First : char { F };
enum __attribute__((aligned(8))) Alone { A };
typedef Alone AloneD;
enum Late : char; typedef Late LateD;
enum Late : char { L };
enum __attribute__((aligned(8))) Late : char;
template <class T> struct S { enum M : char; };
template <class T> enum __attribute__((aligned(8))) S<T>::M : char { X };
typedef S<int>::M Member; typedef Member MemberD;
#define SHOW(E, end)                                                                               \
  {                                                                                                \
    struct H { char c; E e; };                                                                     \
    struct HD { char c; E##D e; };                                                                 \
    printf("%d %d %d %d" end, (int)alignof(E), (int)alignof(E##D), (int)sizeof(H),                 \
           (int)sizeof(HD));                                                                       \
  }
int main() {
  SHOW(First, " | ")
  SHOW(Alone, " | ")
  SHOW(Late, " | ")
  SHOW(Member, "\n")
}
