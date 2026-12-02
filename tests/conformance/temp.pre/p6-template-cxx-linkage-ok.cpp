// [temp.pre]/6 valid twin of p6-template-c-linkage.cpp: templates in an
// `extern "C++"` block inside `extern "C"` (as libstdc++ wraps its
// headers; <cstdio> included inside `extern "C"`, <vector> inside
// `extern "C++"` within it), in a namespace first defined inside
// `extern "C"` and reopened outside it, an explicit instantiation, a
// member of a class template defined out of line, a concept and a
// generic lambda in `extern "C"`, and an `extern "C"` function in a
// template's namespace are not templates with C language linkage.
//@ std: c++20
//@ expect: run
extern "C" {
#include <cstdio>
}
extern "C" {
extern "C++" {
#include <vector>
template <class T> int twice(T t) { return int(t) * 2; }
}
}
#include <map>
extern "C" { namespace N { int cfn(int x) { return x + 1; } } }
namespace N { template <class T> T id(T t) { return t; } }
template <class T> struct Q { int g(); };
extern "C" { template <class T> int Q<T>::g() { return 3; } }
extern "C" { template struct Q<long>; }
extern "C" { template <class T> concept K = sizeof(T) > 0; }
extern "C" int lam() {
  auto l = []<class T>(T x) { return x + 1; };
  auto m = [](auto x) { return x + 2; };
  return l(1) + m(1);
}
int main() {
  std::vector<int> v{1, 2, 3};
  std::map<int, int> m{{1, 2}};
  static_assert(K<int>);
  int r = twice(v.size()) + m[1] + N::cfn(1) + N::id(4) + Q<long>().g() + lam();
  std::printf("%d\n", r);
  return r == 6 + 2 + 2 + 4 + 3 + 5 ? 0 : 1;
}
