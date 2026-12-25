// A program that uses <string> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: <<h 31 1 2 1 2
//@ stdout: 8 1
#include <cstdio>
#include <string>
#include <memory_resource>
int main() {
  using namespace std::literals;
  std::string s = "hello";
  s.replace(1, 2, "EY");
  s.insert(0, 2, '<');
  s += std::to_string(42) + "z"s;
  auto n = std::stoi("0x1f", nullptr, 16);
  std::u16string u = u"ab";
  std::u8string u8 = u8"c";
  s.resize_and_overwrite(4, [](char *, size_t k) { return k - 1; });
  printf("%s %d %d %zu %d %d\n", s.c_str(), n, (int)s.contains('h'), u.size(),
         (int)s.starts_with("<<"), (int)std::stod("2.5"));
  std::wstring w = std::to_wstring(2.5);
  std::pmr::string ps("abc");
  printf("%zu %zu\n", w.size(),
         std::hash<std::pmr::string>()(ps) == std::hash<std::string>()("abc") ? 1ul : 0ul);
}
