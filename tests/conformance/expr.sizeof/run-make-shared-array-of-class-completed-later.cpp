// [expr.sizeof]/2, [util.smartptr.shared.create]: `make_shared<S[][4]>` asks
// for room for all its elements when a constant expression named the type
// `S[4]` while `S` was incomplete (`sizeof(S[4])` was 0 then, and the
// elements were written past the allocation).
//@ std: c++20
//@ expect: run
//@ stdout: enough enough enough 7
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <new>
std::size_t asked;
void *operator new(std::size_t n) {
  asked += n;
  return std::malloc(n < 65536 ? 65536 : n);
}
void operator delete(void *p) noexcept { std::free(p); }
void operator delete(void *p, std::size_t) noexcept { std::free(p); }
struct S;
constexpr S (*null)[4] = nullptr;
struct S { long v[2] = {7, 7}; };
const char *check(std::size_t elements) {
  const char *r = asked >= elements * 16 ? "enough" : "too little";
  asked = 0;
  return r;
}
int main() {
  asked = 0;
  auto a = std::make_shared<S[][4]>(100);
  const char *ra = check(400);
  auto b = std::allocate_shared<S[5][4]>(std::allocator<S>());
  const char *rb = check(20);
  auto c = std::make_shared_for_overwrite<S[][4]>(9);
  const char *rc = check(36);
  std::printf("%s %s %s %ld\n", ra, rb, rc, a[99][3].v[1]);
}
