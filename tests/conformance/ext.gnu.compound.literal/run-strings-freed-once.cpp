// `(std::string){conv}` freed its memory twice, and the strings of
// a discarded `(std::string[2]){"a", "b"}` leaked (WP-6319).
//@ expect: run
//@ std: c++17
//@ stdout: 120 0
//@ stdout: 0
#include <cstdio>
#include <cstdlib>
#include <new>
#include <string>
static int live;
void *operator new(std::size_t n) {
  ++live;
  if (void *p = std::malloc(n)) return p;
  throw std::bad_alloc();
}
void operator delete(void *p) noexcept {
  if (p) --live;
  std::free(p);
}
void operator delete(void *p, std::size_t) noexcept { operator delete(p); }
struct K {
  operator std::string() const { return std::string(60, 'a'); }
};
static std::size_t size(std::string s) { return s.size(); }
int main() {
  std::size_t n = size((std::string){K()});
  {
    const std::string &r = (std::string){K()};
    n += r.size();
  }
  std::printf("%d %d\n", int(n), live);
  for (int i = 0; i < 1000; i++) (std::string[1]){(std::string){std::string(1000, 'a')}};
  for (int i = 0; i < 1000; i++) (std::string[2]){std::string(1000, 'a'), K()};
  std::printf("%d\n", live);
}
