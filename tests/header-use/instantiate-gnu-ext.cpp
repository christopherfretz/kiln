// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <ext/hash_map>
#include <ext/slist>
#include <ext/rope>
#include <ext/vstring.h>
#include <debug/vector>
#include <debug/map>
#include <debug/unordered_map>
#include <debug/list>
#include <debug/string>
#include <debug/forward_list>
#include <tr1/functional>
#include <tr1/memory>
#include <tr1/unordered_map>
#include <tr1/array>
template class __gnu_cxx::hash_map<int, int>;
template class __gnu_cxx::slist<int>;
template class __gnu_cxx::rope<char>;
template class __gnu_cxx::__versa_string<char>;
template class __gnu_debug::vector<int>;
template class __gnu_debug::map<int, int>;
template class __gnu_debug::unordered_map<int, int>;
template class __gnu_debug::list<int>;
template class __gnu_debug::basic_string<char>;
template class __gnu_debug::forward_list<int>;
template class std::tr1::function<int(int)>;
template class std::tr1::shared_ptr<int>;
template class std::tr1::unordered_map<int, int>;
template class std::tr1::array<int, 3>;
int main() { puts("ok"); }
