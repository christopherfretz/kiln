// [EXT] An `alignof` or `alignas` operand written before the definition of an
// opaque enumeration keeps the alignment of the declaration, in a constant and
// in emitted code alike, when the definition carries `aligned`: clang 19 and
// 22, GCC and kiln agree (the value is that of the place where the operand is
// written, [expr.alignof], [dcl.align]/3; spec/sema.md §4.2).
//@ std: c++20
//@ expect: run
//@ stdout: constant 1 1 1
//@ stdout: function 1 1 1 1 1
//@ stdout: operand 1 1 1
//@ stdout: global 1 1 1
//@ stdout: template 1 1
//@ stdout: rebuilt 1 1 1 1 1
//@ stdout: object 1 1 1 1
//@ stdout: implicit 1 1
//@ stdout: alignas 1 1 2 1
//@ stdout: alignas(T) 2 2 1
extern "C" int printf(const char *, ...);
enum E : char;
typedef E Named;
constexpr int in_constant = alignof(E);
int function() { return alignof(E); }
inline int inline_function() { return alignof(Named[3]); }
constexpr int constexpr_function() { return alignof(E &); }
int of_expression(E &e) { return __alignof__(e); }
int in_array(int n) { int a[alignof(E)]; return (int)(sizeof(a) / sizeof(a[0])) + n; }
int of_unknown_bound() { return alignof(E[]); }
int of_variable_bound(int n) { return alignof(E[n]); }
int of_rvalue_reference() { return alignof(E &&); }
int global = alignof(E);
static int static_global = alignof(E[2]);
int dynamic = function() * (int)alignof(E);
template <class T> int in_template() { return alignof(E); }
template <class T> constexpr int variable_template = alignof(E);
extern E object;
extern E objects[2];
E &reference();
struct Holder { E e; E array[2]; };
template <class T> int of_parameter(T, E e) { return __alignof__(e); }
template <class T> int of_reference(T, E &e) { return __alignof__(e); }
template <class T> int of_local() { extern E object; return __alignof__(object); }
template <class T> int of_member(Holder h) { return __alignof__(h.e); }
template <class T> int of_array(Holder h) { return __alignof__(h.array); }
int of_object = __alignof__(object), of_element = __alignof__(objects[1]);
int of_result = __alignof__(reference());
int of_objects() { return __alignof__(objects); }
int default_argument(int n = alignof(E)) { return n; }
struct Member { int n = alignof(E); };
alignas(E) char aligned_variable;
struct alignas(E) Aligned { char c; };
struct AlignedMember { char a; alignas(E) char b; };
template <class T> struct AlignedTemplate { char a; alignas(T) char b; };
int aligned_template = alignof(AlignedTemplate<E>);
template <class T> struct AlignedLater { char a; alignas(T) char b; };
extern AlignedLater<E> later;
int first_use(AlignedLater<E> &l) { return l.a; }
template <class... T> struct AlignedPack { char a; alignas(T...) char b; };
int first_use(AlignedPack<E, char> &l) { return l.a; }
template <class T> alignas(T) char aligned_object = 0;
char *first_object = &aligned_object<E>;

enum __attribute__((aligned(8))) E : char { X };

int main() {
  constexpr int again = constexpr_function();
  E e = X;
  printf("constant %d %d %d\n", in_constant, again, variable_template<int>);
  printf("function %d %d %d %d %d\n", function(), inline_function(), constexpr_function(),
         of_expression(e), in_array(0));
  printf("operand %d %d %d\n", of_unknown_bound(), of_variable_bound(3), of_rvalue_reference());
  printf("global %d %d %d\n", global, static_global, dynamic);
  printf("template %d %d\n", in_template<int>(), in_template<E>());
  Holder h{};
  printf("rebuilt %d %d %d %d %d\n", of_parameter(1, X), of_reference(1, h.e), of_local<int>(),
         of_member<int>(h), of_array<int>(h));
  printf("object %d %d %d %d\n", of_object, of_element, of_result, of_objects());
  printf("implicit %d %d\n", default_argument(), Member().n);
  printf("alignas %d %d %d %d\n", (int)alignof(aligned_variable), (int)alignof(Aligned),
         (int)sizeof(AlignedMember), aligned_template);
  printf("alignas(T) %d %d %d\n", (int)sizeof(AlignedLater<E>),
         (int)sizeof(AlignedPack<E, char>), (int)__alignof__(aligned_object<E>));
}
