// lambda-member-module-image.cpp's unit replayed by the importer
// (WP-5041, spec/ast.md §18.10.2): the importer records the unit's rows
// by parsing it; the same golden (the two files keep their code on the
// same lines).
//
//
//
//
//
//@ module: lambda_member_mod=Inputs/lambda_member_mod.cppm
//@ written-refs: lambda-member-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
//
import lambda_member_mod;
int a = G<int>::lam(1) + G<char>::lam(2L) + G<int>::plain(1) + G<char>::dep('a');
int b = G<int>::vl<long>(1) + nl(1) + C<int>::call() + module_use();
