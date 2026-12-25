// `template-reference-list-members-run.cpp` with the patterns in a module (WP-6583).
//@ module: template_reference_list_members=Inputs/template_reference_list_members.cppm
//@ std: c++20
//@ args: -w
//@ expect: run
//@ stdout: 11111
import template_reference_list_members;
extern "C" int printf(const char *, ...);
int main() { printf("%d%d%d%d%d\n", variable<int>(), similar<int>(), same<int>(), nested<int>(), one_level<int>()); }
