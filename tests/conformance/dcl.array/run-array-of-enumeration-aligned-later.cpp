// [dcl.array]/1: an array type is checked where it is written. The definition
// of its element enumeration may raise the alignment above the size after that:
// the instantiation of a template that names the array is still valid, with a
// variable, a dependent and a deduced bound, in a new-expression, and through an
// alias template (it was rejected, "size of array element ..."), and each array
// keeps its size, in emitted code too: `sizeof(E[n][2])` was 24 for `n` = 3
// (WP-6345).
//@ std: c++20
//@ expect: run
//@ stdout: variable bound 3 1 3 1
//@ stdout: dependent bound 4 3 12 4 6
//@ stdout: deduced 2 2
//@ stdout: arrays of arrays 6 6 6 2
//@ stdout: member 2 2 6
//@ stdout: one size 2 2 3 2 2 24
//@ stdout: two rows apart 2
//@ stdout: new 3 4 5 4 6
//@ stdout: known bound 8
//@ stdout: arrays of arrays apart 8
//@ stdout: array typedef with an attribute 12
extern "C" int printf(const char *, ...);
enum E : char;
template <class T> int variable(int n) { return sizeof(E[n]); }
template <class T> int variable_align(int n) { return alignof(E[n]); }
template <class T> int variable_local(int n) { E a[n]; return sizeof(a); }
template <class T> int variable_new(int n) { E *p = new E[n]; delete[] p; return 1; }
unsigned long bytes;
void *operator new[](decltype(sizeof(0)) n, unsigned long &size) { size = n; return nullptr; }
template <int N> int new_value() { new (bytes) E[N]; return bytes; }
template <class T> int new_type() { new (bytes) E[sizeof(T)]; return bytes; }
template <class T> int new_list(int n) { delete[] new E[n]{}; return n; }
auto new_lambda = [](auto n) { new (bytes) E[n]; return (int)bytes; };
template <class T> int new_rows(int n) { new (bytes) E[n][2]; return bytes; }
template <class T> int of_type() { return sizeof(E[sizeof(T)]); }
template <int N> int of_value() { return sizeof(E[N]); }
template <class T> int both(int n) { return sizeof(E[n * sizeof(T)]); }
template <class T> using Alias = E[sizeof(T)];
template <int N> int nested() { return sizeof(E[N][2]); }
template <int N> int deduced(E (*)[N]) { return N; }
template <int N> int deduced(E (&)[N]) { return N; }
typedef E Pair[2];
extern Pair pair;
int rows(int n) { return sizeof(E[n][2]); }
inline int rows_inline(int n) { E a[n][2]; return sizeof(a); }
template <class T> int rows_template(int n) { return sizeof(E[n][2]); }
int step(Pair *p) { return (char *)(p + 1) - (char *)p; }
struct Rows { Pair rows[4]; };
template <class T> int rows_apart(int n, void *p) { typedef E Table[n][2]; Table *t = (Table *)p; return t + 2 - t; }
char storage[48];
template <class T> int known_bound() { return sizeof(E[sizeof(sizeof(T))]); }
typedef E Table[2][3];
int tables_apart(Table *p, int n) { Table *q = p + n; return q - p; }
typedef E Four[4] __attribute__((may_alias));
template <int N> int with_attribute() { return sizeof(Four[N]); }
template <class T> struct Member { static E a[sizeof(T) * 2]; E own[sizeof(T) * 2][3]; };
enum __attribute__((aligned(8))) E : char { X };
int main() {
  printf("variable bound %d %d %d %d\n", variable<int>(3), variable_align<int>(3), variable_local<int>(3), variable_new<int>(3));
  printf("dependent bound %d %d %d %d %d\n", of_type<int>(), of_value<3>(), both<int>(3), (int)sizeof(Alias<int>), nested<3>());
  static_assert(sizeof(Alias<int>) == 4 && sizeof(Pair) == 2);
  printf("deduced %d %d\n", deduced((Pair *)nullptr), deduced(*(Pair *)storage));
  printf("arrays of arrays %d %d %d %d\n", rows(3), rows_inline(3), rows_template<int>(3), step((Pair *)storage));
  printf("member %d %d %d\n", (int)sizeof(Member<char>::a), (int)sizeof(pair), (int)sizeof(Member<char>::own));
  printf("one size %d %d %d %d %d %d\n", (int)sizeof(Pair), step((Pair *)storage), (int)((Pair *)(storage + 6) - (Pair *)storage),
         (int)__builtin_offsetof(Rows, rows[1]), (int)((char *)&((Rows *)storage)->rows[1] - storage), (int)((Pair *)(storage + 48) - (Pair *)storage));
  printf("two rows apart %d\n", rows_apart<int>(3, storage));
  printf("new %d %d %d %d %d\n", new_value<3>(), new_type<int>(), new_list<int>(5), new_lambda(4), new_rows<int>(3));
  printf("known bound %d\n", known_bound<int>());
  printf("arrays of arrays apart %d\n", tables_apart((Table *)storage, 8));
  printf("array typedef with an attribute %d\n", with_attribute<3>());
}
