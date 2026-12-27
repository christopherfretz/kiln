// A program that uses <iomanip> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ****ff1.23"a\"b"123true x y 120
#include <cstdio>
#include <iomanip>
#include <sstream>
#include <locale>
int main() {
  std::ostringstream o;
  o << std::setw(6) << std::setfill('*') << std::hex << 255 << std::setprecision(3) << 1.23456
    << std::quoted("a\"b") << std::put_money(123) << std::boolalpha << true;
  std::istringstream i("\"x y\" 2020");
  std::string s;
  std::tm t{};
  i >> std::quoted(s) >> std::get_time(&t, "%Y");
  printf("%s %s %d\n", o.str().c_str(), s.c_str(), t.tm_year);
}
