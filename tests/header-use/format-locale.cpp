// A program that uses <format> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1.234.567 1.234,5 ja abc.def
#include <cstdio>
#include <format>
#include <locale>
#include <string>
int main() {
  struct P : std::numpunct<char> {
    char do_thousands_sep() const override { return '.'; }
    std::string do_grouping() const override { return "\3"; }
    char do_decimal_point() const override { return ','; }
    std::string do_truename() const override { return "ja"; }
  };
  std::locale l(std::locale::classic(), new P);
  puts(std::format(l, "{:L} {:L} {:L} {:Lx}", 1234567, 1234.5, true, 0xabcdef).c_str());
}
