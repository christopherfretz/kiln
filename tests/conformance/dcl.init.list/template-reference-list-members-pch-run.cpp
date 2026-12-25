// `template-reference-list-members-run.cpp` with the patterns in a precompiled header (WP-6583).
//@ expect: run
//@ std: c++20
//@ args: -w
//@ pch: Inputs/template-reference-list-members-templates.h
//@ stdout: 11111
extern "C" int printf(const char *, ...);
int main() { printf("%d%d%d%d%d\n", variable<int>(), similar<int>(), same<int>(), nested<int>(), one_level<int>()); }
