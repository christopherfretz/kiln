// [basic.types.general]/5: an array type named in a constant while its class
// is incomplete has, once the class is complete, what the class has besides
// its size: a pointer to the array itself, a mutable member (never folded),
// a const member, virtual functions, a union.
//@ std: c++20
//@ expect: run
//@ stdout: 5 5 | 5 6 | 9 1 | 13
extern "C" int printf(const char *, ...);
struct Self;
constexpr Self (*self)[2] = nullptr;
static_assert(self == nullptr);
struct Self { Self (*next)[2]; long a; };
constexpr Self one{nullptr, 5};
constexpr Self two[2] = {one, {nullptr, 5}};

struct Mut;
constexpr Mut (*mp)[2] = nullptr;
constexpr Mut (*mq)[2][2] = nullptr;
static_assert(mp == nullptr && mq == nullptr);
struct Mut { mutable int hits = 0; int k = 1; };
constexpr Mut mut[2] = {};
constexpr Mut grid[2][2] = {};

struct Virt;
constexpr Virt (*vp)[2] = nullptr;
static_assert(vp == nullptr);
struct Base { constexpr virtual int f() const { return 1; } };
struct Virt : Base { constexpr int f() const override { return 9; } };
struct Holds { Virt s[2]; };
constexpr Holds t{};
constexpr Holds u = t;
constexpr int called = static_cast<const Base &>(u.s[1]).f();
constexpr int direct = Base{}.f();

struct Uni;
constexpr Uni (*up)[2] = nullptr;
static_assert(up == nullptr);
struct Uni { union { int i; char c; }; constexpr Uni() : i(4) {} };
constexpr int active() {
  struct Row { Uni u[2]; } a;
  a.u[1].c = 9;
  Row b = a;
  return b.u[1].c + b.u[0].i;
}
constexpr int sum = active();

int main() {
  mut[1].hits = 5, grid[1][1].hits = 6;
  printf("%ld %ld | %d %d | %d %d | %d\n", one.a, two[1].a, mut[1].hits, grid[1][1].hits, called,
         direct, sum);
}
