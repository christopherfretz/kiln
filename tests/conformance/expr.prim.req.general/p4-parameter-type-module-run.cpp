// The parameter types of requires-expressions exported by a module are
// checked and adjusted in the module and in its importer alike (WP-6276).
//@ expect: run
//@ std: c++20
//@ module: req_param=Inputs/p4-parameter-type.cppm
//@ stdout: any any object
extern "C" int printf(const char *, ...);
import req_param;
static_assert(!header_void && header_array && header_outer);
static_assert(!Param<void> && !Param<const void> && Param<void *>);
static_assert(Is<int[3], int *> && Is<int(), int (*)()> && !Bare<int, void> && Bare<int>);
static_assert(!Outer<int>::both<void> && !Outer<void>::both<int> && Outer<int[2]>::both<int[2]>);
int main() {
  void *p = nullptr;
  int i = 0;
  printf("%s %s %s\n", in_header(p), kind(p), kind(&i));
}
