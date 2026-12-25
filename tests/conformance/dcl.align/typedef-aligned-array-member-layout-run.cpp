// A class member whose type is a typedef of an array with an `aligned`
// attribute: the member begins at a multiple of the attribute's alignment and
// takes the size of the array, not a multiple of the alignment ([basic.align],
// [class.mem]; clang and GCC agree on every value).
//@ std: c++20
//@ expect: run
//@ stdout: V 12 16
//@ stdout: Float 16 16 12
//@ stdout: Int 16 16 12
//@ stdout: Char 8 4 5
//@ stdout: OfTypedef 16 8 12
//@ stdout: Const 16 16 12
//@ stdout: BitField 16 16
//@ stdout: Two 32 16 12 16 28
//@ stdout: After 32 16 16
//@ stdout: Holder 32 16 16
//@ stdout: Derived 32 16 16
//@ stdout: Empty 32 16 16
//@ stdout: Union 16 16 16 16
//@ stdout: Packed 14 1 1 13
//@ stdout: PackedMember 14 1 1 13
//@ stdout: MemberAlignas 32 32 12
//@ stdout: Template 16 16 12
//@ stdout: Matrix 32 16 24
//@ stdout: OfEnumeration 8 8 3
//@ stdout: emitted 28 16 12
//@ stdout: values 3 4 7
extern "C" int printf(const char *, ...);
#define SIZE(T) (int)sizeof(T), (int)alignof(T)
#define AT(T, m) (int)__builtin_offsetof(T, m)
typedef float V[3] __attribute__((aligned(16)));
typedef int W[3] __attribute__((aligned(16)));
typedef char C[5] __attribute__((aligned(4)));
typedef float P[3];
typedef P Q __attribute__((aligned(8)));
typedef const float K[3] __attribute__((aligned(16)));
typedef float M[2][3] __attribute__((aligned(16)));
enum E : char { e };
typedef E EA[3] __attribute__((aligned(8)));

struct Float { V a; float w; };
struct Int { W a; int w; };
struct Char { C a; char w; };
struct OfTypedef { Q a; float w; };
struct Const { K a; float w; };
struct BitField { V a; int b : 3; };
struct Two { V a; char c; V b; char d; };
struct After { int n; V a; };
struct Only { V a; };
struct Holder { Only f; float w; };
struct Derived : Only { float w; };
struct Empty { [[no_unique_address]] Only f; float w; };
union Union1 { V a; float w; };
union Union2 { V a; char c[13]; };
struct __attribute__((packed)) Packed { char c; V a; char w; };
struct PackedMember { char c; V a __attribute__((packed)); char w; };
struct MemberAlignas { alignas(32) V a; float w; };
template <class T> struct Template { typedef T Array[3] __attribute__((aligned(16))); Array a; T w; };
struct Matrix { M a; float w; };
struct OfEnumeration { EA a; char w; };

static_assert(sizeof(Float) == 16 && alignof(Float) == 16 && __builtin_offsetof(Float, w) == 12);
static_assert(sizeof(Packed) == 14 && __builtin_offsetof(Packed, w) == 13);

Float global[2] = {{{1, 2, 3}, 4}, {{5, 6, 7}, 8}};
int distance(void *a, void *b) { return (int)((char *)b - (char *)a); }
Float shift(Float f) { f.w = f.a[2]; return f; }

int main() {
  printf("V %d %d\n", SIZE(V));
  printf("Float %d %d %d\n", SIZE(Float), AT(Float, w));
  printf("Int %d %d %d\n", SIZE(Int), AT(Int, w));
  printf("Char %d %d %d\n", SIZE(Char), AT(Char, w));
  printf("OfTypedef %d %d %d\n", SIZE(OfTypedef), AT(OfTypedef, w));
  printf("Const %d %d %d\n", SIZE(Const), AT(Const, w));
  printf("BitField %d %d\n", SIZE(BitField));
  printf("Two %d %d %d %d %d\n", SIZE(Two), AT(Two, c), AT(Two, b), AT(Two, d));
  printf("After %d %d %d\n", SIZE(After), AT(After, a));
  printf("Holder %d %d %d\n", SIZE(Holder), AT(Holder, w));
  printf("Derived %d %d %d\n", SIZE(Derived), AT(Derived, w));
  printf("Empty %d %d %d\n", SIZE(Empty), AT(Empty, w));
  printf("Union %d %d %d %d\n", SIZE(Union1), SIZE(Union2));
  printf("Packed %d %d %d %d\n", SIZE(Packed), AT(Packed, a), AT(Packed, w));
  printf("PackedMember %d %d %d %d\n", SIZE(PackedMember), AT(PackedMember, a), AT(PackedMember, w));
  printf("MemberAlignas %d %d %d\n", SIZE(MemberAlignas), AT(MemberAlignas, w));
  printf("Template %d %d %d\n", SIZE(Template<float>), AT(Template<float>, w));
  printf("Matrix %d %d %d\n", SIZE(Matrix), AT(Matrix, w));
  printf("OfEnumeration %d %d %d\n", SIZE(OfEnumeration), AT(OfEnumeration, w));
  volatile int one = 1;
  Float *p = global;
  printf("emitted %d %d %d\n", distance(p, &p[one].w), distance(p, p + one), distance(p, &p->w));
  printf("values %d %d %d\n", (int)global[0].a[2], (int)global[0].w, (int)shift(global[1]).w);
}
