// [EXT] An `aligned` attribute on an opaque redeclaration counts from the `{` of
// the definition of the enumeration on, also in the definition's own list of
// enumerators, whatever was asked before. Before it, and without a definition,
// the type has the first declaration's alignment (1), as in clang 19 and GCC.
// Intended deviation from clang 22, which takes the alignment from the
// declaration a name refers to, so that one type has two: here 4 for `E`, and 1
// for a typedef made before the redeclaration (`Old`) and in a template.
// In the list clang 19 gives 1 for `asked`, and keeps 1 after the definition,
// when the alignment was asked for before (J); clang 22 gives 4.
//@ std: c++20
//@ skip(clang): clang 22 prints 4 4, 4, 8, 4 before the definition and rejects the array; clang 19 prints 1 for J
//@ expect: run
//@ stdout: alignof 1 1
//@ stdout: variable 1
//@ stdout: class 2
//@ stdout: older name 1 2
//@ stdout: alignas 1
//@ stdout: array 3
//@ stdout: template 1
//@ stdout: list, not asked before 4
//@ stdout: list, asked before 4 8 4
//@ stdout: after the definition 4 4
//@ stdout: list after constexpr object 1, sizeof class 1, alignof class 1
//@ stdout: list after offsetof class 4, class alone 4, variable 4
//@ stdout: list after conversion 1, pointer 1, function 1
extern "C" int printf(const char *, ...);
enum A : char; enum __attribute__((aligned(4))) A : char;
enum B : char; enum __attribute__((aligned(4))) B : char;
enum C : char; typedef C Old; enum __attribute__((aligned(4))) C : char;
enum D : char; enum __attribute__((aligned(4))) D : char;
enum F : char; enum __attribute__((aligned(4))) F : char;
enum G : char; enum __attribute__((aligned(4))) G : char;

constexpr int constant = alignof(A);
int emitted() { return alignof(A); }
B variable;
struct Holder { char c; C e; };
struct OldHolder { char c; Old e; };
struct Aligned { alignas(D) char c; };
template <class T> struct Template { static constexpr int value = alignof(T); };

enum I : char; enum __attribute__((aligned(4))) I : char;
enum I : char { inList = alignof(I) };
template <class T> struct Member { char c; T t; };
template <class T> struct AlignedAs { alignas(T) char c; };
enum J : char; enum __attribute__((aligned(4))) J : char;
constexpr int before = sizeof(J);
enum J : char { asked = alignof(J), member = sizeof(Member<J>), as = alignof(AlignedAs<J>) };

enum K : char; enum __attribute__((aligned(4))) K : char;
constexpr K object = (K)1;
enum K : char { inK = alignof(K) };
enum L : char; enum __attribute__((aligned(4))) L : char;
struct SizeL { char c; L e; }; constexpr int sizeL = sizeof(SizeL);
enum L : char { inL = alignof(L) };
enum M : char; enum __attribute__((aligned(4))) M : char;
struct AlignM { char c; M e; }; constexpr int alignM = alignof(AlignM);
enum M : char { inM = alignof(M) };
enum N : char; enum __attribute__((aligned(4))) N : char;
struct OffsetN { char c; N e; }; constexpr int offsetN = __builtin_offsetof(OffsetN, e);
enum N : char { inN = alignof(N) };
enum O : char; enum __attribute__((aligned(4))) O : char;
struct Declared { char c; O e; };
enum O : char { inO = alignof(O) };
enum P : char; enum __attribute__((aligned(4))) P : char;
P not_constant = (P)1;
enum P : char { inP = alignof(P) };
enum Q : char; enum __attribute__((aligned(4))) Q : char;
constexpr int converted = (int)(Q)1;
enum Q : char { inQ = alignof(Q) };
enum R : char; enum __attribute__((aligned(4))) R : char;
constexpr const R *pointer = nullptr;
enum R : char { inR = alignof(R) };
enum S : char; enum __attribute__((aligned(4))) S : char;
constexpr int function(S s) { return (int)s; }
enum S : char { inS = alignof(S) };

int main() {
  printf("alignof %d %d\n", constant, emitted());
  printf("variable %d\n", (int)__alignof__(variable));
  printf("class %d\n", (int)sizeof(Holder));
  printf("older name %d %d\n", (int)alignof(Old), (int)sizeof(OldHolder));
  printf("alignas %d\n", (int)alignof(Aligned));
  printf("array %d\n", (int)sizeof(F[3]));
  printf("template %d\n", Template<G>::value);
  printf("list, not asked before %d\n", (int)inList);
  printf("list, asked before %d %d %d\n", (int)asked, (int)member, (int)as);
  printf("after the definition %d %d\n", (int)alignof(I), (int)alignof(J));
  printf("list after constexpr object %d, sizeof class %d, alignof class %d\n", (int)inK, (int)inL, (int)inM);
  printf("list after offsetof class %d, class alone %d, variable %d\n", (int)inN, (int)inO, (int)inP);
  printf("list after conversion %d, pointer %d, function %d\n", (int)inQ, (int)inR, (int)inS);
}
