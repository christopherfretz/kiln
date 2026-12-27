// [EXT] An opaque enumeration whose definition carries `aligned` has the
// definition's alignment from there on: for `alignof`, `alignas`, the layout
// of a class and the type's arrays, under every name of the type, whatever a
// constant expression named or asked before, and at every compatibility
// level. An alignment that was used before is warned about (columns: the
// alignment of the enumeration, of an earlier typedef, the sizes of a class
// with a member of either, `alignas`).
// clang 22 agrees where the enumeration is named after its definition; it and
// clang 19 keep what they asked first otherwise, and GCC ignores the
// attribute (docs/status/deviations.md).
//@ std: c++20
//@ skip(clang): keeps the alignment first asked for (clang 22: of an earlier typedef)
//@ expect: run
//@ strict-diags
//@ diag: 45:34 warning "definition of 'Asked' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 29:6 note "previous declaration is here"
//@ stdout: 8 8 16 16 8
//@ stdout: 8 8 16 16 8
//@ stdout: 8 8 16 16 8
//@ stdout: 8 8 16 16 8
//@ stdout: 8 8 16 16 8
//@ stdout: 16 16 32 32 16
//@ stdout: 1 1 1 1 4
extern "C" int printf(const char *, ...);
enum Unused : char; typedef Unused UnusedD;
enum Named : char; typedef Named NamedD;
constexpr Named *named = nullptr;
static_assert(named == nullptr);
enum Asked : char; typedef Asked AskedD;
constexpr Asked (*rows)[3] = nullptr;
static_assert(rows == nullptr && alignof(Asked) == 1 && alignof(AskedD[2]) == 1);
Asked *step(AskedD *p) { return p + 1; }
enum After : char; typedef After AfterD;
enum class Scoped; typedef Scoped ScopedD;
struct S { enum M : char; }; typedef S::M MemberD;
enum __attribute__((aligned(8))) Both : char; typedef Both BothD;

enum __attribute__((aligned(8))) Unused : char { U };
enum __attribute__((aligned(8))) Named : char { N };
enum After : char { F } __attribute__((aligned(8)));
enum class __attribute__((aligned(8))) Scoped { C };
enum __attribute__((aligned(8))) S::M : char { X };
enum __attribute__((aligned(16))) Both : char { B };

enum __attribute__((aligned(8))) Asked : char { A };

template <class E> struct Holds { char c; E e; };
struct HUnused { char c; Unused e; }; struct HUnusedD { char c; UnusedD e; };
struct HAsked { char c; Asked e; }; struct HAskedD { char c; AskedD e; };
struct HScoped { char c; Scoped e; }; struct HScopedD { char c; ScopedD e; };
struct HMember { char c; S::M e; }; struct HMemberD { char c; MemberD e; };
struct HBoth { char c; Both e; }; struct HBothD { char c; BothD e; };
template <class E, class D, class H, class HD> void show() {
  struct alignas(E) A { char c; };
  printf("%d %d %d %d %d\n", (int)alignof(E), (int)alignof(D), (int)sizeof(H), (int)sizeof(HD),
         (int)alignof(A));
}
int main() {
  show<Unused, UnusedD, HUnused, HUnusedD>();
  show<Named, NamedD, Holds<Named>, Holds<NamedD>>();
  show<Asked, AskedD, HAsked, HAskedD>();
  show<After, AfterD, Holds<After>, Holds<AfterD>>();
  show<S::M, MemberD, HMember, HMemberD>();
  show<Both, BothD, HBoth, HBothD>();
  printf("%d %d %d %d %d\n", (int)sizeof(Unused), (int)sizeof(Asked), (int)sizeof(After),
         (int)sizeof(S::M), (int)sizeof(Scoped));
  return alignof(Scoped) != 8 || alignof(ScopedD) != 8 || sizeof(HScoped) != 16 ||
         sizeof(HScopedD) != 16;
}
