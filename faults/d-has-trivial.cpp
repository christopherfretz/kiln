// Fault (d), WP-5870: __has_trivial_* where the implicit member is deleted or calls a user-provided one. Every value is 2; kiln gives 1. (g++ has no __has_trivial_move_*.)
struct X { X() noexcept; X(const X &) noexcept; X &operator=(const X &) noexcept; };
struct A { const X x; };
struct N { N() noexcept; N(N &) noexcept; N &operator=(N &) noexcept; };
struct B { N n; };
struct V { V() noexcept; V(const volatile V &) noexcept; V &operator=(const volatile V &) noexcept; };
struct C { V v; };
extern "C" int printf(const char *, ...);
int main() {
  printf("%d", __has_trivial_assign(A) ? 1 : 2);
#ifdef __clang__
  printf(" %d %d %d", __has_trivial_move_assign(A) ? 1 : 2, __has_trivial_move_assign(B) ? 1 : 2, __has_trivial_move_assign(C) ? 1 : 2);
  printf(" %d %d", __has_trivial_move_constructor(B) ? 1 : 2, __has_trivial_move_constructor(C) ? 1 : 2);
#endif
  printf("\n");
}
