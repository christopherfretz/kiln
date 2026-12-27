// A program that uses <filesystem> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: .c 1
#include <cstdio>
#include <filesystem>

int main() {
  printf("%s %d\n", std::filesystem::path("/a/b.c").extension().c_str(),
         (int)std::filesystem::exists("/"));
}
