// [EXT] An `alignof` written before the definition of an opaque enumeration and
// evaluated at its use after it (a default argument, a default member
// initializer, an inline function, a default template argument, a
// value-dependent expression) has the alignment of the definition (8) when
// nothing asked for the alignment earlier: clang 19 and 22 and kiln agree, GCC
// keeps that of the declaration (1). One enumeration per form, because a first
// question fixes the value (run-opaque-enumeration-alignment-asked-before-definition.cpp).
//@ std: c++20
//@ expect: run
//@ stdout: default argument 8 8
//@ stdout: member initializer 8 8
//@ stdout: inline 8 8 8
//@ stdout: template argument 32 8 8 8
//@ stdout: template 8 8 8 8 8 8
//@ stdout: dependent 32 8 8 8 8 8 8
//@ stdout: call 1
extern "C" int printf(const char *, ...);
using Long = unsigned long;

enum A1 : char; enum A2 : char;
Long argument(Long n = alignof(A1)) { return n; }
constexpr Long constant_argument(Long n = alignof(A2)) { return n; }

enum B1 : char; enum B2 : char;
struct Member { Long n = alignof(B1); };
struct Aggregate { int a; Long n = alignof(B2); };

enum C1 : char; enum C2 : char; enum C3 : char;
inline Long inline_function() { return alignof(C1); }
struct Class { Long function() { return alignof(C2); } };
auto lambda = [] { return alignof(C3); };

enum D1 : char; enum D2 : char; enum D3 : char; enum D4 : char;
template <class T, int N = alignof(D1)> struct Buffer { char bytes[N * sizeof(T)]; };
template <class T, Long N = alignof(D2)> struct LongArgument { static constexpr int value = N; };
template <class T, auto N = alignof(D3)> struct AutoArgument { static constexpr int value = N; };
template <int N = alignof(D4)> int function_argument() { return N; }

enum E1 : char; enum E2 : char; enum E3 : char; enum E4 : char; enum E5 : char; enum E6 : char;
template <class T> Long in_result() { return alignof(E1); }
template <class T> auto in_auto() { return alignof(E2); }
template <class T> Long in_argument(Long n = alignof(E3)) { return n; }
template <class T> struct MemberOfTemplate { Long n = alignof(E4); };
extern E5 object;
template <class T> Long of_object() { return __alignof__(object); }
auto generic = [](auto) { return alignof(E6); };

enum F1 : char; enum F2 : char; enum F3 : char; enum F4 : char; enum F5 : char; enum F6 : char; enum F7 : char;
template <class T> struct Rows { char bytes[alignof(F1) * sizeof(T)]; };
template <int N> struct Value { static constexpr int value = N; };
template <class T> int in_template_argument() { return Value<alignof(F2) * sizeof(T)>::value; }
template <class T> int in_condition() { if constexpr (alignof(F3) * sizeof(T) == 1) return 1; else return 8; }
template <class T> concept Small = alignof(F4) * sizeof(T) == 1;
template <class T> void in_noexcept() noexcept(alignof(F5) * sizeof(T) == 1) {}
template <class T> struct alignas(alignof(F6) * sizeof(T)) Aligned { char c; };
template <class T> struct Enumerator { enum { value = alignof(F7) }; };

enum G1 : char; enum G2 : char;
template <int N = alignof(G1)> struct S;
template <class T> int parameter(char (*)[alignof(G2) + sizeof(T)]) { return 1; }

#define DEFINE(E) enum __attribute__((aligned(8))) E : char { value##E }
DEFINE(A1); DEFINE(A2); DEFINE(B1); DEFINE(B2); DEFINE(C1); DEFINE(C2); DEFINE(C3);
DEFINE(D1); DEFINE(D2); DEFINE(D3); DEFINE(D4);
DEFINE(E1); DEFINE(E2); DEFINE(E3); DEFINE(E4); DEFINE(E5); DEFINE(E6);
DEFINE(F1); DEFINE(F2); DEFINE(F3); DEFINE(F4); DEFINE(F5); DEFINE(F6); DEFINE(F7);
DEFINE(G1); DEFINE(G2);

// The mangled name holds the template argument: `..P1SILi8EE`.
void named(S<> *) {}
extern "C" void by_symbol(S<> *) __asm__("_Z5namedP1SILi8EE");
static_assert(__is_same(S<>, S<8>));

int main() {
  constexpr Long constant = constant_argument();
  printf("default argument %d %d\n", (int)argument(), (int)constant);
  printf("member initializer %d %d\n", (int)Member().n, (int)Aggregate{1}.n);
  printf("inline %d %d %d\n", (int)inline_function(), (int)Class().function(), (int)lambda());
  printf("template argument %d %d %d %d\n", (int)sizeof(Buffer<int>), LongArgument<int>::value,
         AutoArgument<int>::value, function_argument<>());
  printf("template %d %d %d %d %d %d\n", (int)in_result<int>(), (int)in_auto<int>(),
         (int)in_argument<int>(), (int)MemberOfTemplate<int>().n, (int)of_object<int>(), (int)generic(0));
  printf("dependent %d %d %d %d %d %d %d\n", (int)sizeof(Rows<int>), in_template_argument<char>(),
         in_condition<char>(), Small<char> ? 1 : 8, noexcept(in_noexcept<char>()) ? 1 : 8,
         (int)alignof(Aligned<char>), (int)Enumerator<int>::value);
  by_symbol(nullptr);
  printf("call %d\n", parameter<char>((char(*)[9]) nullptr));
}
