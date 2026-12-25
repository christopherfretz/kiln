// A program that uses <system_error> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: q: No such file or directory
//@ stdout: 1 1
#include <cstdio>
#include <system_error>
int main() {
  std::error_code e = std::make_error_code(std::errc::no_such_file_or_directory);
  std::system_error x(e, "q");
  puts(x.what());
  printf("%d %d\n", (int)(e == std::errc::no_such_file_or_directory),
         (int)(e <=> std::error_code() != 0));
}
