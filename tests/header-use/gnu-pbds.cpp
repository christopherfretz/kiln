// A program that uses <ext/pb_ds/assoc_container.hpp> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 5 1
//@ stdout: 1 3
#include <cstdio>
#include <ext/pb_ds/assoc_container.hpp>
#include <ext/pb_ds/tree_policy.hpp>
#include <ext/pb_ds/priority_queue.hpp>

int main() {
  __gnu_pbds::tree<int, __gnu_pbds::null_type, std::less<int>, __gnu_pbds::rb_tree_tag,
                   __gnu_pbds::tree_order_statistics_node_update>
      t;
  t.insert(5);
  t.insert(3);
  printf("%d %zu\n", *t.find_by_order(1), t.order_of_key(4));
  __gnu_pbds::gp_hash_table<int, int> h;
  h[3] = 4;
  __gnu_pbds::priority_queue<int> q;
  q.push(3);
  printf("%zu %d\n", h.size(), q.top());
}
