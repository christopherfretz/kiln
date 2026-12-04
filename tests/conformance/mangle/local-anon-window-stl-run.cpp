// Mangling / link-and-run conformance (WP-4263 Stage 2, row 18 / a14):
// STL instantiation (`std::vector`, `std::sort`, `std::make_unique`) on a
// class local to `L::g()` inside a function template. Exact symbol-set parity
// against clang 19 and clang 22 (103 `Ut_`, 4 `1L`) is also checked by
// `crates/kiln_driver/tests/local_anon_mangle.rs`.
//@ expect: run
//@ std: c++20

#include <algorithm>
#include <memory>
#include <vector>

template <class T>
int rec() {
  typedef struct {
    int g() {
      struct N {
        int v;
        bool operator<(const N &o) const { return v < o.v; }
      };
      std::vector<N> vec;
      vec.push_back(N{3});
      vec.push_back(N{1});
      vec.push_back(N{2});
      std::sort(vec.begin(), vec.end());
      auto p = std::make_unique<N>(vec[0]);
      return p->v;
    }
  } L;
  L l;
  return l.g();
}

int main() { return rec<int>() - 1; }
