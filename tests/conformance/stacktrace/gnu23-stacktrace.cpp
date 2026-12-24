// A program that uses <stacktrace> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC -Wl,--whole-archive,-lstdc++exp,--no-whole-archive
//@ stdout: 1 0
//@ stdout: 1 0
//@ stdout: 1
//@ stdout: 1
//@ stdout: 1 1 1
//@ stdout: 1
//@ stdout: 1 1
//@ stdout: oor
//@ stdout: 1
#include <cstdio>
#include <stacktrace>
#include <string>
#include <sstream>
#include <memory_resource>
#include <algorithm>
#include <unordered_set>
[[gnu::noinline]] std::stacktrace g(int n) {
  if (n) {
    auto r = g(n - 1);
    asm volatile("");
    return r;
  }
  return std::stacktrace::current();
}
int main() {
  auto s = g(3);
  printf("%d %d\n", (int)(s.size() > 0), (int)s.empty());
  auto t = g(3);
  std::string a = std::to_string(s);
  std::ostringstream o;
  o << s;
  printf("%d %d\n", (int)(a == o.str()), (int)a.empty());
  int n = 0;
  for (const std::stacktrace_entry &e : s) {
    n += (bool)e;
    (void)e.description();
    (void)e.source_file();
    (void)e.source_line();
    (void)e.native_handle();
  }
  // The trace of GCC 13 and 14 holds one entry that tests false, that of GCC 16 none.
  printf("%d\n", (int)(n > 0 && n + 1 >= (int)s.size()));
  printf("%d\n", (int)(g(1).size() + 2 == s.size()));
  auto u = s;
  printf("%d %d %d\n", (int)(u == s), (int)((u <=> s) == 0),
         (int)(std::hash<std::stacktrace>()(u) == std::hash<std::stacktrace>()(s)));
  std::pmr::stacktrace q = std::pmr::stacktrace::current();
  printf("%d\n", (int)(q.max_size() > 0));
  std::unordered_set<std::stacktrace_entry> h(s.begin(), s.end());
  printf("%d %d\n", (int)(h.size() > 0), (int)std::stacktrace::current(0, 1).size());
  swap(u, t);
  try {
    (void)s.at(100000);
  } catch (std::out_of_range &) {
    puts("oor");
  }
  printf("%d\n", (int)(*s.rbegin() == s[s.size() - 1]));
  (void)std::to_string(s[0]);
}
