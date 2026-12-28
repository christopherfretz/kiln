// A program that uses <codecvt> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 2 233
#include <cstdio>
#include <codecvt>
#include <locale>
#include <string>
int main() {
  std::wstring_convert<std::codecvt_utf8<wchar_t>> c;
  auto s = c.to_bytes(L"\u00e9");
  printf("%zu %d\n", s.size(), (int)c.from_bytes(s)[0]);
}
