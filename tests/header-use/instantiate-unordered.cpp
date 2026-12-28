// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <unordered_map>
#include <unordered_set>
template class std::unordered_map<int, int>;
template class std::unordered_multimap<int, int>;
template class std::unordered_set<int>;
template class std::unordered_multiset<int>;
int main() { puts("ok"); }
