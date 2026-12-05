// WP-4614, [temp.expl.spec], [except.spec]: specializing a member needs
// its instantiated exception specification. Other overloads stay lazy.
//@ expect: run
//@ std: c++20
//@ oracle: gcc
//@ stdout: 3 4 5 6 7 8 9
extern "C" int printf(const char *, ...);

template<class T> struct H {
  int f() noexcept(sizeof(T) > 1);
  int f(int) noexcept(T::unused);
  int g() noexcept(sizeof(T) > 1) { return 1; }
  static int s() noexcept(sizeof(T) > 1);
  int throwing() noexcept(sizeof(T) == 1);
};
template<> int H<long>::f() noexcept { return 3; }
template<> int H<long>::g() noexcept { return 4; }
template<> int H<long>::s() noexcept { return 5; }
template<> int H<long>::throwing() { return 6; }

struct Yes { static constexpr bool value = true; };
struct No { static constexpr bool value = false; };
template<class T> struct Check {
  static int f() noexcept(T::value);
  int g() noexcept(T::value);
  int h() noexcept(T::value) { return 0; }
  int h() noexcept(false) requires (!T::value) { return 1; }
};
template<> int Check<Yes>::f() noexcept { return 7; }
template<> int Check<No>::g() noexcept(false) { return 8; }
template<> int Check<Yes>::h() noexcept { return 9; }

static_assert(noexcept(H<long>{}.f()) && noexcept(H<long>{}.g()) && noexcept(H<long>::s()));
static_assert(!noexcept(H<long>{}.throwing()) && !noexcept(Check<No>{}.g()));
static_assert(noexcept(Check<Yes>::f()) && noexcept(Check<Yes>{}.h()));

int main() {
  H<long> h;
  printf("%d %d %d %d %d %d %d\n", h.f(), h.g(), h.s(), h.throwing(), Check<Yes>::f(),
         Check<No>{}.g(), Check<Yes>{}.h());
}
