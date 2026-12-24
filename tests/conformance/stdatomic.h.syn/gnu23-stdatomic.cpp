// A program that uses <stdatomic.h> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 8 9 1 0 2
#include <cstdio>
#include <stdatomic.h>
int main() {
  atomic_int a = 3;
  atomic_fetch_add(&a, 2);
  _Atomic(long) l = 4;
  atomic_store_explicit(&l, 9, memory_order_release);
  int e = 5;
  bool b = atomic_compare_exchange_strong(&a, &e, 8);
  atomic_flag f = ATOMIC_FLAG_INIT;
  bool t = atomic_flag_test_and_set(&f);
  atomic_thread_fence(memory_order_seq_cst);
  printf("%d %ld %d %d %d\n", atomic_load(&a), (long)atomic_load(&l), (int)b, (int)t,
         ATOMIC_INT_LOCK_FREE);
}
