// A program that uses <spanstream> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: hi   12ff 9
//@ stdout: HO   12ff 2
//@ stdout: HO 12
//@ stdout: 30
//@ stdout: 42
//@ stdout: HO
//@ stdout: 3
//@ stdout: 3
//@ stdout: 0
#include <cstdio>
#include <spanstream>
#include <string>
#include <span>
#include <iomanip>
int main() {
  char b[32]{};
  std::ospanstream o(b);
  o << "hi" << ' ' << std::setw(4) << 12 << std::hex << 255;
  printf("%.*s %zu\n", (int)o.span().size(), o.span().data(), o.span().size());
  o.seekp(0);
  o << "HO";
  printf("%s %ld\n", b, (long)o.tellp());
  std::ispanstream i{std::span<const char>(b)};
  std::string s;
  int n;
  i >> s >> n;
  printf("%s %d\n", s.c_str(), n);
  std::ispanstream j(std::string_view("5 6"));
  int x, y;
  j >> x >> y;
  printf("%d\n", x * y);
  char c[8];
  std::spanstream io(c);
  io << "42 ";
  int z;
  io >> z;
  printf("%d\n", z);
  io.span(std::span<char>(b));
  io.clear();
  io >> s;
  printf("%s\n", s.c_str());
  std::ospanstream small(std::span<char>(c, 2));
  small << "abc";
  printf("%d\n", (int)small.bad() + 2 * (int)small.fail());
  wchar_t w[8];
  std::wospanstream wo(w);
  wo << L"ab" << 3;
  printf("%zu\n", wo.span().size());
  std::ospanstream mv(std::move(o));
  std::spanbuf p1(b), p2(c);
  swap(p1, p2);
  printf("%zu\n", p2.span().size());
}
