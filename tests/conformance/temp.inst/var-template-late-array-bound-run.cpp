// [temp.inst]/7,9 and [dcl.array]/7: a reference that needs a complete
// array type can instantiate the definition even when an earlier reference
// already formed the specialization's declaration. WP-4021.
//@ expect: run
//@ strict-diags
//@ xfail(kiln): WP-4021, a cached specialization keeps its unknown bound after the definition

template<class T> extern T tx[];
int *saved = tx<int>;
static_assert(__is_same(decltype(tx<int>), int[]));
template<class T> T tx[] = {5, 6};
static_assert(sizeof(tx<int>) == 2 * sizeof(int));
static_assert(sizeof(tx<long>) == 2 * sizeof(long));

int main() {
  return saved[0] != 5 || saved[1] != 6;
}
