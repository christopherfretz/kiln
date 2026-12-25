// The parameter types of requires-expressions in a precompiled header are
// checked and adjusted in the header and in its user alike (WP-6276).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/p4_parameter_type.h
//@ stdout: any any object
extern "C" int printf(const char *, ...);
static_assert(!header_void && header_array && header_outer);
static_assert(!Param<void> && !Param<const void> && Param<void *>);
static_assert(Is<int[3], int *> && Is<int(), int (*)()> && !Bare<int, void> && Bare<int>);
static_assert(!Outer<int>::both<void> && !Outer<void>::both<int> && Outer<int[2]>::both<int[2]>);
int main() {
  void *p = nullptr;
  int i = 0;
  printf("%s %s %s\n", in_header(p), kind(p), kind(&i));
}
