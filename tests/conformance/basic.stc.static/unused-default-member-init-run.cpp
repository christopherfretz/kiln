// [basic.stc.static]/2, [class.base.init]/9 (WP-5909): a variable nothing uses
// is initialized when that has a side effect, also when only a default
// member initializer has it, and in its place among the others
// ([basic.start.dynamic]/3). kiln dropped these variables without a word.
//@ expect: run
//@ std: c++20
//@ args: -Wno-unused-variable -Wno-unused-member-function
extern "C" int printf(const char *, ...);
int next = 1, bad;
int at(int place) {
  if (place != next++) {
    printf("%d started as number %d\n", place, next - 1);
    bad = 1;
  }
  return place;
}
int onces;
int once() { return ++onces; }
constexpr int maybe(int i) { return i > 0 ? at(i) : i; }
struct Ctor {
  Ctor(int i) { at(i); }
};
struct CtorTemplate {
  template <class T> CtorTemplate(T i) { at(i); }
};

struct A1 { int f = at(1); };
static A1 a1{};
struct A2 { int k; int f = at(2); };
static A2 a2{7};
struct A3 { int k; int f = at(3); };
static A3 a3{.k = 7};
struct A4 { int f = at(4); };
static A4 a4 = A4{};
struct A5 { int f = at(5); };
static const A5 &a5 = A5{};
struct A6 { int f = at(6); };
static int a6 = A6{}.f;
struct A7 { int f = at(next); };
struct N7 { A7 a[2][2]; };
static N7 a7{}; // 7 to 10
struct B11 { int f = at(11); };
struct C11 : B11 {};
struct D11 : C11 { int g; };
static D11 a11{};
union A12 { int f = at(12); char c; };
static A12 a12{};
struct A13 { union { int f = at(13); char c; }; };
static A13 a13{};
struct M14 { int f = at(14); };
struct A14 { M14 m{}; };
static A14 a14{};
struct A15 { Ctor f = 15; };
static A15 a15{};
struct A16 { CtorTemplate f = 16; };
static A16 a16{};
struct A17 { int f = maybe(17); };
static A17 a17{};
struct A18 { int f = [] { return at(18); }(); };
static A18 a18{};
struct A19 { int k = 19; int f = at(this->k); };
static A19 a19{};
struct Once { int f = once(); };
inline Once inline_var{}; // ordered with inline variables only
struct S { static inline Once a{}; };
struct A20 { int f = at(20); };
namespace { A20 a20{}; }
struct A21 { int f = at(21); };
const A21 a21{};
static auto a22 = [i = at(22)] { return i; };
struct A23 { int f = at(23); };
static auto a23 = [a = A23{}] { return a.f; };
template <class T> struct A24 { T f = at(24); };
static A24<int> a24{};
struct [[gnu::packed]] A25 { int k; int f = (at(25), at(26)); };
static A25 a25(1);
struct E27 { int f = at(27); };
struct A27 { [[no_unique_address]] E27 e; char c; };
static A27 a27{};
int last = at(28);

int main() { return bad || next != 29 || onces != 2; }
