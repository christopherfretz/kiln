// A program that uses <experimental/filesystem> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC -Wl,--whole-archive,-lstdc++exp,--no-whole-archive
//@ stdout: .txt x.txt 1
#include <cstdio>
#include <experimental/filesystem>
int main() {
  namespace f = std::experimental::filesystem;
  f::path a = "/usr/lib/../x.txt";
  int n = 0;
  for (auto &e : f::directory_iterator("/usr"))
    n += f::is_directory(e.status());
  printf("%s %s %d\n", a.extension().c_str(), a.filename().c_str(), n > 0);
}
