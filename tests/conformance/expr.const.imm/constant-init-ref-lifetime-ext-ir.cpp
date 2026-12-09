// [expr.const]/15, [class.temporary]/6:
// Constant-initialized references bound through `(*&ce)(...)` emit their
// lifetime-extended temporaries (`_ZGR...`) as constant-initialized globals
// with the expected value and linkage (`internal`, `linkonce_odr comdat`,
// `thread_local`) and zero runtime calls to the `consteval` functions.
//@ expect: ir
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
static const int (&h_arr)[] = {(*&ce)(15), (*&ce)(16)};

const int *p_anon() { return &r2; }
const int *p_static() { return &r3; }
const Pair *p_pair() { return &rp; }
const int *p_esc() { return &re; }
const int *p_arr() { return &h_arr[0]; }

const int *h4_addr() {
  static const int &r = (*&ce)(7);
  return &r;
}

inline const int *h_inline_addr() {
  static const int &r = (*&ce)(17);
  return &r;
}

const int *use_inline() { return h_inline_addr(); }

int *f_tls_global() {
  thread_local int &tr = (*&ret_ref)();
  return &tr;
}

int *f_local_global() {
  int &r = (*&ret_ref)();
  return &r;
}
