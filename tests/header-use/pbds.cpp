// A program that uses <ext/pb_ds/assoc_container.hpp> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 5 2
//@ stdout: 4 2
//@ stdout: 2
//@ stdout: 8
//@ stdout: 117
//@ stdout: 4
#include <cstdio>
#include <ext/pb_ds/assoc_container.hpp>
#include <ext/pb_ds/priority_queue.hpp>
#include <ext/pb_ds/tag_and_trait.hpp>
#include <string>
#include <functional>
int main() {
  using namespace __gnu_pbds;
  tree<int, null_type, std::less<int>, rb_tree_tag, tree_order_statistics_node_update> t;
  for (int i : {5, 1, 9})
    t.insert(i);
  printf("%d %zu\n", *t.find_by_order(1), t.order_of_key(9));
  gp_hash_table<int, int> g;
  g[3] = 4;
  cc_hash_table<int, int> c;
  c[1] = 2;
  printf("%d %d\n", g[3], c[1]);
  trie<std::string, null_type, trie_string_access_traits<>, pat_trie_tag,
       trie_prefix_search_node_update>
      r;
  r.insert("ab");
  r.insert("ac");
  r.insert("b");
  auto q = r.prefix_range("a");
  printf("%d\n", (int)std::distance(q.first, q.second));
  __gnu_pbds::priority_queue<int, std::less<int>, pairing_heap_tag> h;
  auto it = h.push(3);
  h.push(5);
  h.modify(it, 8);
  printf("%d\n", h.top());
  tree<int, int, std::less<int>, splay_tree_tag> s;
  s[2] = 3;
  tree<int, int, std::less<int>, ov_tree_tag> o;
  o.insert({1, 2});
  list_update<int, int> l;
  l[1] = 7;
  printf("%zu%zu%d\n", s.size(), o.size(), l[1]);
  __gnu_pbds::priority_queue<int, std::less<int>, thin_heap_tag> h2, h3;
  h2.push(1);
  h3.push(4);
  h2.join(h3);
  printf("%d\n", h2.top());
}
