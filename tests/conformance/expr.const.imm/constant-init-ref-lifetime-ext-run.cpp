// [expr.const]/15, [expr.const]/17-20, [class.temporary]/6:
// Constant-initialized references (and aggregates with reference members)
// bound through `(*&ce)(...)` — where `ce` is a `consteval` or escalated
// `constexpr` function — are manifestly constant-evaluated contexts and
// bind to constant-initialized lifetime-extended temporaries (or static
// lvalues) with stable addresses and zero runtime calls to `ce`.
//@ expect: run
//@ std: c++23

consteval int ce(int x) { return x; }

struct Pair {
  int a;
  int b;
};
consteval Pair mk(int x) { return {x, x + 1}; }

template <class T>
constexpr int esc(T x) {
  return ce(x);
}

int global_val = 55;
consteval int &ret_ref() { return global_val; }

const int &r1 = (*&ce)(1);
namespace {
const int &r2 = (*&ce)(2);
}
static const int &r3 = (*&ce)(3);
const int &&rr1 = (*&ce)(4);
static const Pair &rp = (*&mk)(5);
static const int &re = (*&esc<int>)(11);
constinit const int &ci = (*&ce)(12);
constexpr const int &cx = (*&ce)(13);
thread_local const int &tr_global = (*&ret_ref)();

struct RefHolder {
  const int &r;
};
static RefHolder rh = {(*&ce)(14)};
static const int (&h_arr)[] = {(*&ce)(15), (*&ce)(16)};
static const int &rb = (*&mk)(20).b;
static const auto &[sa, sb] = (*&mk)(30);
static const int &r_cond = true ? (*&ce)(31) : (*&ce)(32);
static const int &r_comma = ((*&ce)(33), (*&ce)(34));

const int *h4_addr() {
  static const int &r = (*&ce)(7);
  return &r;
}

const int *h5_addr() {
  static const int &&rr = (*&ce)(8);
  return &rr;
}

inline const int *h_inline_addr() {
  static const int &r = (*&ce)(17);
  return &r;
}

int *f_tls_global() {
  thread_local int &tr = (*&ret_ref)();
  return &tr;
}

int *f_local_global() {
  int &r = (*&ret_ref)();
  return &r;
}

int main() {
  if (r1 != 1 || r2 != 2 || r3 != 3 || rr1 != 4) return 1;
  if (rp.a != 5 || rp.b != 6) return 2;
  if (re != 11 || ci != 12 || cx != 13) return 3;
  if (rh.r != 14) return 4;
  if (h_arr[0] != 15 || h_arr[1] != 16) return 5;
  if (rb != 21) return 6;
  if (sa != 30 || sb != 31) return 7;
  if (r_cond != 31 || r_comma != 34) return 8;

  const int *p4a = h4_addr();
  const int *p4b = h4_addr();
  if (p4a != p4b || *p4a != 7) return 9;

  const int *p5a = h5_addr();
  const int *p5b = h5_addr();
  if (p5a != p5b || *p5a != 8) return 10;

  const int *pia = h_inline_addr();
  const int *pib = h_inline_addr();
  if (pia != pib || *pia != 17) return 11;

  if (&tr_global != &global_val || tr_global != 55) return 12;
  if (f_tls_global() != &global_val) return 13;
  if (f_local_global() != &global_val) return 14;
  return 0;
}
