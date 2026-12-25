// WP-5909: a call to a `const` or `pure` function, or to a builtin that is
// one, is no side effect of the operand of `__builtin_constant_p`; its
// arguments may have one.
extern "C" int printf(const char *, ...);
#define F static inline __attribute__((always_inline)) int
#define SWAP(x) ({ unsigned v_ = (x); __builtin_bswap32(v_); })
#define LIKELY(x) ({ int r_ = (x); __builtin_expect(r_, 1); })
int calls;
int call(int i) { ++calls; return i; }
__attribute__((const)) inline int twice(int i) { return 2 * i; }
__attribute__((pure)) inline int thrice(int i) { return 3 * i; }
int redeclared(int);
__attribute__((const)) int redeclared(int);
inline int redeclared(int i) { return i + 1; }
inline int ordinary(int i) { return i + 1; }
template <class T> __attribute__((const)) int templated(T i) { return i + 1; }
int in_other_block(int), in_later_block(int);
struct Other {
  void before() { __attribute__((const)) int in_other_block(int); }
  void after() { __attribute__((const)) int in_later_block(int); }
};
inline int in_other_block(int i) { return i + 1; }
int in_own_block(int);
namespace std {
template <class T> constexpr const T &as_const(T &x) noexcept { return x; }
}
struct S {
  int k;
  __attribute__((const)) int member(int i) const { return i + 1; }
  __attribute__((pure)) int operator+(int i) const { return k + i; }
};

// In a statement expression.
F swap(int a) { return __builtin_constant_p(SWAP(a)); }
F popcount(int a) { return __builtin_constant_p(({ __builtin_popcount(a); })); }
F likely(int a) { return __builtin_constant_p(LIKELY(a)); }
F absolute(int a) { return __builtin_constant_p(({ __builtin_abs(a); })); }
F condition(int a) {
  return __builtin_constant_p(({ if (__builtin_expect(a > 0, 1)) a; a; }));
}
F const_call(int a) { return __builtin_constant_p(({ int r = twice(a); r; })); }
F pure_call(int a) { return __builtin_constant_p(({ thrice(a); })); }
F redeclared_call(int a) { return __builtin_constant_p(({ redeclared(a); })); }
F template_call(int a) { return __builtin_constant_p(({ templated(a); })); }
F member_call(int a) { return __builtin_constant_p(({ S{a}.member(a); })); }
F operator_call(int a) { return __builtin_constant_p(({ S{a} + a; })); }
F member_pointer_call(int a) { return __builtin_constant_p(({ (S{a}.*&S::member)(a); })); }
F std_call(int a) { return __builtin_constant_p(({ std::as_const(a); })); }
template <int (*G)(int)> F pointer_argument(int a) {
  return __builtin_constant_p(({ int r = G(a); r; }));
}
template <int (&G)(int)> F reference_argument(int a) {
  return __builtin_constant_p(({ int r = G(a); r; }));
}
F plus(int a) { return __builtin_constant_p(({ (+twice)(a); })); }
F extension(int a) { return __builtin_constant_p(({ (__extension__ twice)(a); })); }
F generic(int a) {
  return __builtin_constant_p(({ _Generic(a, int: twice, long: ordinary)(a); }));
}
F swapped(int a) { return __builtin_constant_p(SWAP(a)) ? __builtin_bswap32(a) : -1; }

// Not in one.
F bare_swap(int a) { return __builtin_constant_p(__builtin_bswap32(a)); }
F bare_const(int a) { return __builtin_constant_p(twice(a)); }
F bare_pure(int a) { return __builtin_constant_p(thrice(a)); }
F bare_deref(int a) { return __builtin_constant_p((*twice)(a)); }
F own_block(int a) {
  __attribute__((const)) int in_own_block(int);
  return __builtin_constant_p(in_own_block(a));
}
inline int in_own_block(int i) { return i + 1; }

// The attribute is on a declaration in a block of another function only.
F other_block(int a) { return __builtin_constant_p(in_other_block(a)); }
F other_block_body(int a) { return __builtin_constant_p(({ in_other_block(a); })); }
F later_block(int a) { return __builtin_constant_p(in_later_block(a)); }
inline int in_later_block(int i) { return i + 1; }

// Effects, not evaluated.
F argument(int a) { return __builtin_constant_p(({ __builtin_bswap32(call(a)); })); }
F const_argument(int a) { return __builtin_constant_p(({ twice(call(a)); })); }
F bare_argument(int a) { return __builtin_constant_p(twice(call(a))); }
F increment(int a) { return __builtin_constant_p(({ __builtin_bswap32(a++); })) + (a != 3); }
F other(int a) { return __builtin_constant_p(({ ordinary(a); })); }
F copy(int a) { return __builtin_constant_p(({ int q; __builtin_memcpy(&q, &a, 4); q; })); }
F trap(int a) { return __builtin_constant_p(({ if (a > 5) __builtin_trap(); a; })); }

int main() {
  printf("%d %d %d %d %d ", swap(3), popcount(3), likely(3), absolute(3), swapped(3));
  printf("%d%d%d%d%d%d%d%d%d ", condition(3), const_call(3), pure_call(3), redeclared_call(3),
         template_call(3), member_call(3), operator_call(3), member_pointer_call(3), std_call(3));
  printf("%d%d%d%d%d ", pointer_argument<twice>(3), reference_argument<twice>(3), plus(3),
         extension(3), generic(3));
  printf("%d%d%d%d%d ", bare_swap(3), bare_const(3), bare_pure(3), bare_deref(3), own_block(3));
  printf("%d%d%d ", other_block(3), other_block_body(3), later_block(3));
  printf("%d%d%d%d%d%d%d %d\n", argument(3), const_argument(3), bare_argument(3), increment(3),
         other(3), copy(3), trap(3), calls);
}
