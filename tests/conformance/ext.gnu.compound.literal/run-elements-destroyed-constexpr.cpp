// The elements of an array compound literal and the converted element of a class
// literal are destroyed once, in constant evaluation as in the emitted code:
// each construction appends its digit, each destruction the digit plus 4
// ([class.temporary]/4, WP-6319).
//@ expect: run
//@ std: c++20
//@ stdout: 1265 15 12165 37337 15
extern "C" int printf(const char *, ...);
struct C {
  int *log;
  int digit;
  constexpr C(int *p, int d) : log(p), digit(d) { *log = *log * 10 + digit; }
  constexpr C(const C &o) : log(o.log), digit(9) { *log = *log * 10 + digit; }
  constexpr ~C() { *log = *log * 10 + digit + 4; }
};
struct Conv {
  int *log;
  constexpr operator C() const { return C(log, 3); }
};
struct Owner {
  int *p;
  constexpr Owner(int x) : p(new int(x)) {}
  constexpr Owner(const Owner &o) : p(new int(*o.p)) {}
  constexpr ~Owner() { delete p; }
};
constexpr int array() {
  int n = 0;
  (C[2]){C(&n, 1), {&n, 2}};
  return n;
}
constexpr int wrapped() {
  int n = 0;
  (C[1]){(C){C(&n, 1)}};
  return n;
}
constexpr int reference() {
  int n = 0;
  {
    const C(&r)[2] = (C[2]){{&n, 1}, {&n, 2}};
    n = n * 10 + r[0].digit;
  }
  return n;
}
constexpr int converted() {
  int n = 0;
  (C){Conv{&n}};
  {
    const C &r = (C){Conv{&n}};
    n = n * 10 + r.digit;
  }
  return n;
}
constexpr int owners() {
  int n = 0;
  for (int i = 0; i < 3; ++i) n += *((Owner[2]){i, (Owner){Owner(5)}})[1].p;
  return n;
}
static_assert(array() == 1265);
static_assert(wrapped() == 15);
static_assert(reference() == 12165);
static_assert(converted() == 37337);
static_assert(owners() == 15);
int main() { printf("%d %d %d %d %d\n", array(), wrapped(), reference(), converted(), owners()); }
