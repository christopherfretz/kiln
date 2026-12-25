// A program that uses <cstdlib> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 2000 1 97 1 12 1 0
#include <cstdio>
#include <cstdlib>
#include <ctime>
#include <cwchar>
#include <cuchar>
#include <cctype>
#include <cinttypes>
#include <cwctype>
#include <cfenv>
#include <cstring>
#include <climits>
#include <cfloat>
#include <cstdint>
#include <cassert>
#include <cerrno>
#include <csignal>
#include <csetjmp>
#include <clocale>
#include <cstdarg>
#include <cstddef>
int main() {
  div_t d = std::div(7, 2);
  std::tm t{};
  t.tm_year = 100;
  char b[32];
  std::strftime(b, 32, "%Y", &t);
  wchar_t w[8];
  std::swprintf(w, 8, L"%d", 3);
  char32_t u;
  std::mbstate_t st{};
  std::mbrtoc32(&u, "a", 1, &st);
  printf("%d %s %d %d %d %ld %d %d\n", d.quot, b, (int)std::wcslen(w), (int)u,
         std::isalpha('a') != 0, (long)std::strtoimax("12", nullptr, 10),
         (int)std::iswdigit(L'1') != 0, std::fegetround());
}
