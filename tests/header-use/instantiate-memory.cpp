// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <memory>
#include <memory_resource>
#include <scoped_allocator>
template class std::unique_ptr<int>;
template class std::unique_ptr<int[]>;
template class std::shared_ptr<int>;
template class std::shared_ptr<int[]>;
template class std::weak_ptr<int>;
template class std::allocator<int>;
template class std::pmr::polymorphic_allocator<int>;
template class std::scoped_allocator_adaptor<std::allocator<int>>;
int main() { puts("ok"); }
