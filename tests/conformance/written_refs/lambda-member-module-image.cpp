// [expr.prim.lambda], [expr.prim.lambda.closure], [class.static.data],
// [module.interface], spec/modules.md §11.11 "Forms carried by WP-5041",
// spec/ast.md §18.10.2: lambda-initialized static data members of
// specializations the module interface instantiates (`G<int>`, `G<char>`)
// and a namespace-scope inline variable's lambda a member calls. The
// declaration image carries the members, so the importer's 'lam' names
// G<int>::lam and its call operator's specialization, and the lambda
// bodies' rows the unit made are the unit's, not made again
// (lambda-member-module-replay.cpp has the same golden).
//@ module: lambda_member_mod=Inputs/lambda_member_mod.cppm
//@ two-step
//@ written-refs: lambda-member-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import lambda_member_mod;
int a = G<int>::lam(1) + G<char>::lam(2L) + G<int>::plain(1) + G<char>::dep('a');
int b = G<int>::vl<long>(1) + nl(1) + C<int>::call() + module_use();
