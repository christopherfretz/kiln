// [dcl.align]/1: valid alignment-specifier positions compile without warnings
// and produce the requested alignment: variables (namespace, static, extern,
// thread_local, block, variable templates, structured bindings, if/range-for
// condition/loop variables), data members (non-static and static), class /
// struct / union declarations and definitions, type operands, pack expansions,
// and dependent alignment in templates.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: ok
#include <cstdint>
#include <cstdio>

alignas(16) int g_var = 1;
alignas(32) static int g_static = 2;
alignas(16) extern int g_extern;
alignas(16) int g_extern = 3;
alignas(16) thread_local int g_tls = 4;

template <class T> alignas(32) T g_vtempl = 5;

struct alignas(16) FwdS;
struct alignas(16) FwdS {
  char c;
};

class alignas(32) AlignedClass {
public:
  int x = 0;
};

union alignas(16) AlignedUnion {
  char c;
  int i;
};

struct Members {
  char c;
  alignas(16) int m;
  alignas(32) static int sm;
};
alignas(32) int Members::sm = 6;

struct TypeOp {
  alignas(double) char c;
};

template <class... Ts> struct PackAligned {
  alignas(Ts...) char c;
};

template <int N> struct DepAligned {
  alignas(N) int x;
};

template <int N> int dep_local() {
  alignas(N) int v = N;
  return (reinterpret_cast<std::uintptr_t>(&v) % N == 0) ? v : 0;
}

struct Pair {
  int a;
  int b;
};

namespace __attribute__((aligned(8))) GnuAlignedNs {
  int v = 1;
}
namespace [[gnu::aligned(8)]] Cxx11GnuAlignedNs {
  int v = 2;
}

static_assert(alignof(FwdS) == 16);
static_assert(alignof(AlignedClass) == 32);
static_assert(alignof(AlignedUnion) == 16);
static_assert(alignof(Members) == 16);
static_assert(alignof(TypeOp) == alignof(double));
static_assert(alignof(PackAligned<char, double>) == alignof(double));
static_assert(alignof(DepAligned<16>) == 16);
static_assert(alignof(DepAligned<32>) == 32);

int main() {
  alignas(16) int local = 7;
  Pair p{10, 20};
  alignas(16) auto [a, b] = p;
  int sum = 0;
  if (alignas(16) int cond = 1) {
    sum += (reinterpret_cast<std::uintptr_t>(&cond) % 16 == 0) ? 1 : 0;
  }
  int arr[2] = {1, 2};
  for (alignas(16) int x : arr) {
    sum += (reinterpret_cast<std::uintptr_t>(&x) % 16 == 0) ? x : 0;
  }
  bool ok =
      reinterpret_cast<std::uintptr_t>(&g_var) % 16 == 0 &&
      reinterpret_cast<std::uintptr_t>(&g_static) % 32 == 0 &&
      reinterpret_cast<std::uintptr_t>(&g_extern) % 16 == 0 &&
      reinterpret_cast<std::uintptr_t>(&g_tls) % 16 == 0 &&
      reinterpret_cast<std::uintptr_t>(&g_vtempl<char>) % 32 == 0 &&
      reinterpret_cast<std::uintptr_t>(&Members::sm) % 32 == 0 &&
      reinterpret_cast<std::uintptr_t>(&local) % 16 == 0 &&
      dep_local<32>() == 32 &&
      (a + b == 30) &&
      (sum == 4) &&
      (GnuAlignedNs::v + Cxx11GnuAlignedNs::v == 3);
  if (!ok) {
    return 1;
  }
  std::puts("ok");
  return 0;
}
