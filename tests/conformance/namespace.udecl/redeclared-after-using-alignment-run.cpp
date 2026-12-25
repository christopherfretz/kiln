// [namespace.udecl]/9, [dcl.align]/6: an alignment that a redeclaration adds
// after a using-declaration is not seen by `__alignof__` through the
// using-declaration (`q::`, `D`), as in clang 22 and 19 and as before
// WP-5941; codegen aligns the variable. GCC 13, 14 and 16.1 give 32 outside
// of a template and in its plain expressions, but 4 for a member of a prvalue,
// and in a constraint, in the condition of an `if constexpr` and as a template
// argument in a template, there for the variable named directly (`p::`) too. An array bound added
// with the alignment is seen (docs/status/deviations.md).
//@ expect: run
//@ std: c++20
//@ stdout: outside 4 4 4 4 4 32 aligned 1
//@ stdout: template 4 4 4 4 4 4
//@ stdout: direct 32 32 32 32
//@ stdout: later using-declarations 4 4 4 4 4 4 4
// clang-format off
extern "C" int printf(const char *, ...);
namespace p { extern int al; extern int x[]; }
namespace q { using p::al; using p::x; }
namespace r { using q::al; }
namespace p { alignas(32) extern int al; alignas(32) extern int x[3]; }
namespace s { using q::al; }
struct B { static int m; };
struct D : B { using B::m; };
alignas(32) int B::m;
template <int I> struct K { static int g() { return I; } };
#define FORMS(N, V) \
template <class T> concept c##N = __alignof__(V) == 32; \
template <class T> int ifc##N(T) { if constexpr (__alignof__(V) == 32) return 32; else return 4; } \
template <class T> int arg##N(T) { return K<__alignof__(V)>::g(); } \
template <class T> int plain##N(T) { return __alignof__(V); }
FORMS(1, q::al)
FORMS(2, p::al)
FORMS(3, s::al)
template <class T> int block(T) { using q::al; return __alignof__(al); }
template <class T> int member(T) { return __alignof__(D().m); }
template <class T> int member2(T) { D d; return __alignof__(d.m); }
int main() {
  D d;
  using q::al;
  printf("outside %d %d %d %d %d %d aligned %d\n", (int)__alignof__(q::al), (int)__alignof__((r::al)), (int)__alignof__(d.m), (int)__alignof__(D().m), (int)__alignof__(q::x), (int)__alignof__(B::m), (__UINTPTR_TYPE__)&q::al % 32 == 0);
  printf("template %d %d %d %d %d %d\n", c1<int> ? 32 : 4, ifc1(0), arg1(0), plain1(0), member(0), member2(0));
  printf("direct %d %d %d %d\n", c2<int> ? 32 : 4, ifc2(0), arg2(0), plain2(0));
  printf("later using-declarations %d %d %d %d %d %d %d\n", c3<int> ? 32 : 4, ifc3(0), arg3(0), plain3(0), block(0), (int)__alignof__(s::al), (int)__alignof__(al));
}
namespace p { alignas(32) int al; alignas(32) int x[3]; }
