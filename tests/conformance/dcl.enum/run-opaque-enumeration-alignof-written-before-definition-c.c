// [EXT] C twin of run-opaque-enumeration-alignof-written-before-definition.cpp:
// clang 19 and 22, GCC and kiln agree.
//@ std: c23
//@ expect: run
//@ stdout: 1 1 1 1 1 1 2
extern int printf(const char *, ...);
enum E : char;
int first = _Alignof(enum E);
static int second = _Alignof(enum E[2]);
enum { constant = _Alignof(enum E) };
int function(void) { return _Alignof(enum E); }
static inline int inline_function(void) { return __alignof__(enum E); }
_Alignas(enum E) char variable;
struct Aligned { char a; _Alignas(enum E) char b; };
enum __attribute__((aligned(8))) E : char { X };
int main(void) {
  printf("%d %d %d %d %d %d %d\n", first, second, constant, function(), inline_function(),
         (int)__alignof__(variable), (int)sizeof(struct Aligned));
}
