// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <vector>
#include <string>
#include <deque>
#include <list>
#include <forward_list>
#include <map>
#include <set>
#include <stack>
#include <queue>
#include <array>
#include <span>
#include <bitset>
#include <valarray>
#include <memory_resource>
template class std::vector<int>;
template class std::vector<bool>;
template class std::vector<std::string>;
template class std::deque<int>;
template class std::list<int>;
template class std::forward_list<int>;
template class std::map<int, int>;
template class std::multimap<int, int>;
template class std::set<int>;
template class std::multiset<int>;
template class std::stack<int>;
template class std::queue<int>;
template class std::priority_queue<int>;
template class std::array<int, 3>;
template class std::array<int, 0>;
template class std::span<int>;
template class std::span<const int, 3>;
template class std::bitset<65>;
template class std::valarray<int>;
template class std::vector<int, std::pmr::polymorphic_allocator<int>>;
int main() { puts("ok"); }
