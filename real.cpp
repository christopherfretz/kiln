#include <initializer_list>
#include <memory>
#include <cstdio>
struct Node { int v; };
int count(std::initializer_list<std::shared_ptr<Node>> l) { int s = 0; for (auto &p : l) s += p->v; return s; }
std::shared_ptr<Node> &a();
template <class T> int total() { return count({a(), a()}); }
int main() { return total<int>() - 6; }
std::shared_ptr<Node> &a() { static auto *p = new std::shared_ptr<Node>(new Node{3}); return *p; }
