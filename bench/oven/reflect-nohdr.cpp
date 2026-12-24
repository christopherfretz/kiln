//@ args: -fconstexpr-steps=100000000 -freflection
// Reflection queries inside constant evaluation, without a library header
// (docs/VALIDATION.md "Constant-evaluation guard"): the metafunctions are
// declared here as <meta> declares them.

namespace std {
using size_t = decltype(sizeof 0);
namespace meta {
using info = decltype(^^int);
consteval bool is_type(info);
consteval bool is_public(info);
consteval info type_of(info);
consteval info parent_of(info);
consteval info dealias(info);
consteval size_t size_of(info);
}  // namespace meta
}  // namespace std

struct S {
  int a;
  const long b;
};
using T = S;

consteval int run(int n) {
  int s = 0;
  for (int i = 0; i < n; ++i) {
    std::meta::info r = i % 2 ? ^^S::a : ^^S::b;
    if (std::meta::is_type(r)) ++s;
    if (std::meta::parent_of(r) == std::meta::dealias(^^T)) s += 2;
    s += (int)std::meta::size_of(std::meta::type_of(r));
    if (std::meta::is_public(r)) ++s;
  }
  return s;
}

static_assert(run(20000) == 180000);

int main() {}
