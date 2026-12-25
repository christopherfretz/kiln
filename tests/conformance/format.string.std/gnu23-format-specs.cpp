// A program that uses <format> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout-file: Inputs/gnu23-format-specs.stdout
#include <cstdio>
#include <format>
#include <string>
#include <iterator>
#include <vector>
#include <string_view>
struct M {
  int x;
};
template <class C> struct std::formatter<M, C> {
  bool pc = false;
  constexpr auto parse(auto &c) {
    auto i = c.begin();
    if (i != c.end() && *i == '%') {
      pc = true;
      ++i;
    }
    return i;
  }
  template <class X> auto format(const M &m, X &c) const {
    return std::format_to(c.out(), "<{}{}>", m.x, pc ? "%" : "");
  }
};
int main() {
  puts(std::format("{:*^9}|{:+d}|{:#010b}|{:o}|{:X}|{:c}|{:>{}}|{:.{}f}", "mid", 5, 5, 8, 255, 65,
                   'r', 4, 1.23456, 2)
           .c_str());
  puts(std::format("{0} {1} {0} {{}} {2:s} {3:?<3}", 1, "a", false, 'q').c_str());
  puts(std::format("{:a} {:A} {:e} {:G} {:g} {:.3} {:#} {}", 1.0, 0.5, 12345.678, 1e-10, 1e20,
                   3.14159, 1.0, 1.0f / 3)
           .c_str());
  puts(std::format("{} {} {}", 1.0 / 0.0, -0.0, (void *)0).c_str());
  std::string o;
  std::format_to(std::back_inserter(o), "{:L}", 1234567);
  char b[8];
  auto r = std::format_to_n(b, 7, "{}{}", "abcdef", 123);
  *r.out = 0;
  printf("%s %s %ld %zu\n", o.c_str(), b, (long)r.size, std::formatted_size("{:5}", 1));
  int i = 3;
  std::string_view v = "vv";
  puts(std::vformat("{1}{0}", std::make_format_args(i, v)).c_str());
  puts(std::format("{:>6.2s}|{:06}|{:<06}|{:^+7}|", std::string("xyz"), -42, 1, 2).c_str());
  auto w = std::format(L"{:>5}{:.1f}", L"q", 2.25);
  for (wchar_t c : w)
    putchar((char)c);
  puts("");
  for (auto f : {"{", "{:d}", "{5}", "{:.}"})
    try {
      puts(std::vformat(f, std::make_format_args(v)).c_str());
    } catch (std::format_error &e) {
      puts(e.what());
    }
  puts(std::format("{} {} {}", (unsigned char)200, (short)-3, 9223372036854775807LL).c_str());
  puts(std::format("{:%}", M{4}).c_str());
}
