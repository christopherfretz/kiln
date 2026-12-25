// p3-member-qualifier-array-element-class-pch-run.cpp with the templates in a module
// (WP-6189). The arrays are inline: clang 19 rejects a definition of a static data member
// outside its class template in a module ("in the global module follows declaration").
//@ module: member_qualifier_array_element_class=Inputs/member_qualifier_array_element_class.cppm
//@ std: c++20
//@ expect: run
//@ stdout: 22 2
import member_qualifier_array_element_class;
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 2; } };
struct X : B1, B2 { struct N { using B = B2; }; };
int main() { printf("%d %d\n", Twice<X>().f(), qualified<X>()); }
