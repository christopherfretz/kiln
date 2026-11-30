// Deduction from an address-space lvalue in the IR on x86_64 (WP-3800):
// a deduced local loads from `ptr addrspace(1)` and stores to a default
// address-space alloca, while deduced references and pointers keep
// `ptr addrspace(1)`.
//@ expect: ir
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -ftrivial-auto-var-init=uninitialized
#define AS1 __attribute__((address_space(1)))
AS1 int g = 3;
AS1 int arr[3] = {1, 2, 3};

int load_auto() {
  auto x = g;
  return x;
}

int sum_auto() {
  int s = 0;
  for (auto x : arr) s += x;
  return s;
}

int load_ref() {
  auto &r = g;
  const auto &cr = g;
  auto *p = &g;
  return r + cr + *p;
}

template <class T> T id(T x) { return x; }
int call_tmpl() { return id(g); }

template <int N> struct W {
  static auto get() {
    __attribute__((address_space(N))) static int v = 5;
    auto c = v;
    return c;
  }
};
int dep_load() { return W<1>::get(); }
