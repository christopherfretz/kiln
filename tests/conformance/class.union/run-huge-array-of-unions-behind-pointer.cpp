// [class.union], [basic.compound]: a pointer to an array of a class with a
// union member, of a bound no object could have, costs the evaluator nothing:
// no object of the array type exists (WP-5906).
//@ std: c++20
//@ expect: run
//@ stdout: 3 0
extern "C" int printf(const char *, ...);
struct Node {
  union { int a = 0; char c; };
  Node (*all)[1L << 40] = nullptr;
  mutable int h = 0;
};
constexpr Node n[2] = {};
struct Late;
constexpr Late (*early)[1L << 40] = nullptr;
static_assert(!early);
struct Late { union { int a = 0; char c; }; mutable int h = 0; };
struct Complete { union { int a = 0; char c; }; };
constexpr Complete (*late)[1L << 40][2] = nullptr;
static_assert(!late && sizeof(*late) == (8L << 40));
constexpr const Late object{};
static_assert(object.a == 0 && !early);
int main() {
  n[1].h = 3;
  printf("%d %d\n", n[1].h, n[1].a + object.a);
}
