// [EXT] An `alignof` or `alignas` operand written before the definition of an
// opaque enumeration keeps the alignment of the declaration, in a constant and
// in emitted code alike, when the definition carries `aligned`: clang 19 and
// 22, GCC and kiln agree (the value is that of the place where the operand is
// written, [expr.alignof], [dcl.align]/3; spec/sema.md §4.2).
//@ std: c++20
//@ expect: run
//@ stdout: constant 1 1 1
//@ stdout: function 1 1 1 1 1
//@ stdout: global 1 1 1
//@ stdout: template 1 1
//@ stdout: implicit 1 1
//@ stdout: alignas 1 1 2 1
extern "C" int printf(const char *, ...);
enum E : char;
typedef E Named;
constexpr int in_constant = alignof(E);
int function() { return alignof(E); }
inline int inline_function() { return alignof(Named[3]); }
constexpr int constexpr_function() { return alignof(E &); }
int of_expression(E &e) { return __alignof__(e); }
int in_array(int n) { int a[alignof(E)]; return (int)(sizeof(a) / sizeof(a[0])) + n; }
int global = alignof(E);
static int static_global = alignof(E[2]);
int dynamic = function() * (int)alignof(E);
template <class T> int in_template() { return alignof(E); }
template <class T> constexpr int variable_template = alignof(E);
int default_argument(int n = alignof(E)) { return n; }
struct Member { int n = alignof(E); };
alignas(E) char aligned_variable;
struct alignas(E) Aligned { char c; };
struct AlignedMember { char a; alignas(E) char b; };
template <class T> struct AlignedTemplate { char a; alignas(T) char b; };
int aligned_template = alignof(AlignedTemplate<E>);

enum __attribute__((aligned(8))) E : char { X };

int main() {
  constexpr int again = constexpr_function();
  E e = X;
  printf("constant %d %d %d\n", in_constant, again, variable_template<int>);
  printf("function %d %d %d %d %d\n", function(), inline_function(), constexpr_function(),
         of_expression(e), in_array(0));
  printf("global %d %d %d\n", global, static_global, dynamic);
  printf("template %d %d\n", in_template<int>(), in_template<E>());
  printf("implicit %d %d\n", default_argument(), Member().n);
  printf("alignas %d %d %d %d\n", (int)alignof(aligned_variable), (int)alignof(Aligned),
         (int)sizeof(AlignedMember), aligned_template);
}
