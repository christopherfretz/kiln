// WP-5909: which declaration's `const` counts for a call in the operand of
// `__builtin_constant_p`: the named one's, and that of the one it redeclares:
// the nearest before it that lookup finds there, the first if it finds none.
//@ expect: run
//@ std: c++20
//@ args: -O2 -Wno-everything
//@ stdout: 11 11 11 11 11 11 00 00 00 00 00
extern "C" int printf(const char *, ...);
#define CONST __attribute__((const))
#define INLINE static inline __attribute__((always_inline))
#define BOTH(f) (__builtin_constant_p(f(a)) * 10 + __builtin_constant_p(({ f(a); })))

// Only a block of another function, or a friend declaration, was before.
void g1() { CONST int first_in_block(int); }
inline int first_in_block(int i) { return i + 1; }
INLINE int t1(int a) { return BOTH(first_in_block); }
struct S2 { CONST friend int first_as_friend(int); };
inline int first_as_friend(int i) { return i + 1; }
INLINE int t2(int a) { return BOTH(first_as_friend); }

// The one around it has the attribute.
int enclosing_block(int);
INLINE int t3(int a) {
  CONST int enclosing_block(int);
  {
    int enclosing_block(int);
    return BOTH(enclosing_block);
  }
}
inline int enclosing_block(int i) { return i + 1; }
CONST int at_namespace_scope(int);
void g4() { int at_namespace_scope(int); }
inline int at_namespace_scope(int i) { return i + 1; }
INLINE int t4(int a) { return BOTH(at_namespace_scope); }
int in_generic_lambda(int);
INLINE int t5(int a) {
  return [](auto a) {
    CONST int in_generic_lambda(decltype(a));
    return BOTH(in_generic_lambda);
  }(a);
}
inline int in_generic_lambda(int i) { return i + 1; }
int in_specialization(int);
template <class T> int t10(T) { return 5; }
template <> inline __attribute__((always_inline)) int t10<int>(int a) {
  CONST int in_specialization(int);
  return BOTH(in_specialization);
}
inline int in_specialization(int i) { return i + 1; }

// Not found: a block that has ended, a friend, a template's own.
int ended_block(int);
INLINE int t6(int a) {
  { CONST int ended_block(int); }
  {
    int ended_block(int);
    return BOTH(ended_block);
  }
}
inline int ended_block(int i) { return i + 1; }
int later_friend(int);
struct S7 { CONST friend int later_friend(int); };
inline int later_friend(int i) { return i + 1; }
INLINE int t7(int a) { return BOTH(later_friend); }
int in_template(int);
template <class T> INLINE int t8(T a) {
  CONST int in_template(int);
  return BOTH(in_template);
}
inline int in_template(int i) { return i + 1; }
int in_template_lambda(int);
template <class T> INLINE int t11(T a) {
  return [](auto a) {
    CONST int in_template_lambda(decltype(a));
    return BOTH(in_template_lambda);
  }(a);
}
inline int in_template_lambda(int i) { return i + 1; }
void g9() { int second_block(int); }
void h9() { CONST int second_block(int); }
inline int second_block(int i) { return i + 1; }
INLINE int t9(int a) { return BOTH(second_block); }

int main() {
  printf("%02d %02d %02d %02d %02d %02d ", t1(3), t2(3), t3(3), t4(3), t5(3), t10(3));
  printf("%02d %02d %02d %02d %02d\n", t6(3), t7(3), t8(3), t9(3), t11(3));
}
