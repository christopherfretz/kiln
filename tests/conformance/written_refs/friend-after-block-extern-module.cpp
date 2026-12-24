// The friend of a class template in an importer is not the function that a
// module's exported function declares at block scope ([basic.link]/8): no row
// names that one (spec/ast.md §18.4). WP-5751.
//@ std: c++20
//@ module: fabe=Inputs/friend-after-block-extern.cppm
//@ written-refs: friend-after-block-extern-module.refs
import fabe;
template <class T> struct S { friend int h(int); friend int h(int) noexcept(false); };
S<int> s;
